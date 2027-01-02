//! Ночной атлас. Общее состояние окна, навигация и обмен данными с игрой.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use egui::{Align, Color32, Layout, RichText, vec2};
use serde_json::{Value, json};

use super::anim;
use super::map::{MapView, Scene};
use super::overlay::{ArrowInfo, MinimapScene, Overlays, SceneData};
use super::theme::{self, Kind, color, font, icon, size, space};
use crate::autocollect::{AutoCollector, Context, Decision};
use crate::config::{Config, EFFICIENT, UNCONFIRMED, UNCONFIRMED_STATUSES};
use crate::importer::REMOVED_ON_TRACKER;
use crate::exploration;
use crate::glossary;
use crate::hotkeys;
use crate::locator::{Geometry, Locator, Reference};
use crate::markers::{self, Filter, Marker, Types};
use crate::navigation::{PlayerPose, Router, bearing, relative_angle};
use crate::paths;
use crate::planner::{self, Plan};
use crate::profile::{self, Profile};
use crate::winapi::{self, GameWindow};
use crate::GAME_PROCESS;
use crate::i18n::{self, tr};
use crate::{t, tf};
use crate::worker::{Event, Worker};

mod atlas;
#[cfg(test)]
mod atlas_checks;
mod settings;
mod arrow_settings;
mod target_settings;
mod calibration;
mod hotkeys_tab;
mod map_wizard;
mod markers_tab;
mod updates;

use markers_tab::Dialog;
use super::markerstyle::MarkerStyle;

/// сколько секунд позиций держим и насколько назад от появления награды ищем точку
const TRAIL_SECS: f64 = 3.0;
const REWARD_LOOKBACK: f64 = 2.0;

// Верхняя граница обычного шага на поверхности у Tracker::plausible — 159 ед.
// Меньшие перемещения и само открытие M не меняют начало обхода.
const ROUTE_JUMP: f64 = 160.0;
// Сколько неподтверждённый скачок держит цель и план у прежней позиции,
// пока вместо привязок приходят только оценки по смещению.
const JUMP_HOLD: std::time::Duration = std::time::Duration::from_secs(2);

const LOCAL_UID: &str = "local";

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Map,
    Markers,
    Hotkeys,
    Settings,
    Calibration,
}

#[derive(Clone, Copy, PartialEq)]
enum QueueView {
    Remaining,
    Postponed,
    Review,
    Collected,
}

impl QueueView {
    const ALL: [QueueView; 4] = [QueueView::Remaining, QueueView::Postponed, QueueView::Review, QueueView::Collected];
    fn title(self) -> &'static str {
        match self {
            QueueView::Remaining => t!("Осталось", "Left"),
            QueueView::Postponed => t!("Отложено", "Postponed"),
            QueueView::Review => t!("Проверка", "Review"),
            QueueView::Collected => t!("Взято", "Collected"),
        }
    }
    fn state(self) -> &'static str {
        match self {
            QueueView::Remaining => "remaining",
            QueueView::Postponed => "postponed",
            QueueView::Review => "review",
            QueueView::Collected => "collected",
        }
    }
}

/// Готовый список точек и при каких условиях он собран.
struct Listed {
    rev: u64,
    target: Option<i64>,
    at: Instant,
    list: std::sync::Arc<Vec<Marker>>,
}

/// Сколько живёт собранный список: порядок зависит и от позиции, а она меняется каждый кадр.
const LIST_TTL: std::time::Duration = std::time::Duration::from_millis(250);

/// Как часто проверять, не запущена ли игра от администратора.
const ADMIN_CHECK: std::time::Duration = std::time::Duration::from_secs(4);

/// Сколько секунд видно уведомление; с кнопкой «Отменить» — дольше, чтобы успеть нажать.
const TOAST_SECS: f32 = 4.0;
const TOAST_UNDO_SECS: f32 = 6.0;

/// Уведомление внизу окна: последнее сообщение, у отметки — с кнопкой «Отменить».
struct Toast {
    text: String,
    icon: &'static str,
    color: Color32,
    undo: bool,
    at: Instant,
}

#[derive(Default)]
struct RouteProgress {
    done: i64,
    total: i64,
    missing: bool,
}

struct RouteCard {
    name: String,
    left: usize,
    total: usize,
}

enum Engine {
    Off,
    Starting(Receiver<Result<Reference, String>>),
    On(Worker),
}

/// Что показывает верхняя панель про чтение экрана.
#[derive(Default)]
struct Live {
    game: Option<bool>,
    minimap: Option<bool>,
    last_fix: Option<Instant>,
    uncertain_layer: bool,
    /// OCR может завершиться после перехода на другой этаж или смены UID.
    ignore_rewards_before: Option<Instant>,
    note: String,
}

pub struct Options {
    /// снимок окна в файл через N кадров и выход (для проверки вида без экрана)
    pub screenshot: Option<PathBuf>,
    /// показать цель/позицию для снимка
    pub demo_pose: Option<(f64, f64, f64)>,
    /// нарисовать наложения прямо в окне (проверка вида без игры)
    pub overlay_preview: bool,
    /// сразу включить чтение экрана (после перезапуска от администратора)
    pub start: bool,
    /// открыть вкладку: map | markers | hotkeys
    pub tab: Option<String>,
    /// кадр для калибровки (проверка вида)
    pub calib_image: Option<PathBuf>,
}

pub struct App {
    cfg: Config,
    markers: Vec<Marker>,
    data_file: String,
    /// полный путь открытой базы (основа для «Обновить точки из кэша браузеров»)
    data_path: Option<PathBuf>,
    profile: Profile,
    profiles: Vec<String>,
    tab: Tab,
    settings: settings::Page,
    expanded: bool,
    preview_marker: Option<i64>,
    map: MapView,
    router: Router,
    plan: Option<Plan>,
    // Смена старта делает недействительным и ответ, который ещё считает планировщик.
    plan_start_rev: u64,
    // Старт маршрута уже взят по настоящей привязке на текущем слое.
    plan_anchored: bool,
    // Пока дальний скачок не подтверждён, выбираем цель и строим план от прежней позиции.
    jump_from: Option<(PlayerPose, Instant)>,
    plan_sig: Option<String>,
    plan_job: Option<(String, Receiver<Plan>)>,
    pose: Option<PlayerPose>,
    /// позиции за последние секунды: награда читается с задержкой, а в полёте игрок уже далеко от точки
    trail: std::collections::VecDeque<(Instant, PlayerPose)>,
    target: Option<Marker>,
    search: String,
    queue_view: QueueView,
    routes: Vec<RouteCard>,
    category_count: usize,
    route_progress: RouteProgress,
    pool: Vec<Marker>,
    state: std::sync::Arc<HashMap<i64, String>>,
    dirty: bool,
    engine: Engine,
    live: Live,
    auto: AutoCollector,
    hk_rx: Receiver<i32>,
    hk_tx: std::sync::mpsc::Sender<i32>,
    hk: Option<winapi::HotkeyListener>,
    hk_check: Instant,
    overlays: Overlays,
    hk_capture: Option<&'static str>,
    style: MarkerStyle,
    dialog: Option<Dialog>,
    /// шаг мастера первого запуска
    wizard: Option<usize>,
    /// мастер первого запуска ждёт ответа на вопрос о проверке обновлений
    wizard_pending: bool,
    /// мастер «Обновить карту с трекера»
    mapwiz: Option<map_wizard::MapWiz>,
    calib: Option<calibration::Calib>,
    hk_msg: (String, bool),
    game_win: Option<GameWindow>,
    pose_log: Instant,
    toast: Option<Toast>,
    /// игра запущена от администратора, а программа нет — клавиши в игре не сработают
    game_above: bool,
    game_above_check: Option<Instant>,
    game_above_hidden: bool,
    /// открыто окно очереди маршрута
    next_open: bool,
    /// счётчик изменений точек, отметок, фильтров и плана — по нему устаревают `lists`
    rev: u64,
    lists: std::cell::RefCell<HashMap<&'static str, Listed>>,
    frames: u32,
    opts: Options,
    shot_sent: bool,
    /// обновление с GitHub (согласие, проверка, установка)
    upd: updates::Updates,
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

impl App {
    pub fn new(cc: &eframe::CreationContext, opts: Options) -> App {
        theme::apply(&cc.egui_ctx);
        let cfg = Config::open_default();
        i18n::set_from_config(&cfg.data);
        // новый компьютер: база точек и карта — из exe
        for what in paths::ensure_bundled_data() {
            crate::perf::log(&format!("распакованы встроенные данные: {what}"));
        }
        let csv = cfg.data.get("data_file").and_then(Value::as_str).map(PathBuf::from).filter(|p| p.is_file())
            .or_else(|| paths::find_data_file("markers_merged.csv"))
            .or_else(|| paths::find_data_file("markers_cleaned.csv"));
        let (markers, data_file) = match csv.as_ref().map(|p| markers::load_markers(p)) {
            Some(Ok((m, _))) => (m, csv.as_ref().unwrap().file_name().unwrap().to_string_lossy().to_string()),
            Some(Err(e)) => (vec![], tf!("ошибка базы: {e}", "database error: {e}")),
            None => (vec![], t!("база точек не найдена", "markers database not found").into()),
        };
        let uid = cfg.data.get("last_profile").and_then(Value::as_str).unwrap_or(LOCAL_UID).to_string();
        let profile = Profile::open(&uid, None).or_else(|_| Profile::open(LOCAL_UID, None)).expect("профиль");
        let tiles = paths::map_tiles_dir();
        let hold = cfg.nav().get("hold_distance").and_then(Value::as_f64);
        let mut router = Router::new(hold);
        router.mode = cfg.nav().get("route_mode").and_then(Value::as_str).unwrap_or("plan").to_string();

        let (hk_tx, hk_rx) = channel();
        let mut app = App {
            profiles: profile::known_profiles(None),
            cfg,
            markers,
            data_path: csv.clone().filter(|p| p.is_file()),
            data_file,
            profile,
            tab: Tab::Map,
            settings: settings::Page::Minimap,
            expanded: false,
            preview_marker: None,
            map: MapView::new(tiles),
            router,
            plan: None,
            plan_start_rev: 0,
            plan_anchored: false,
            jump_from: None,
            plan_sig: None,
            plan_job: None,
            pose: None,
            trail: std::collections::VecDeque::new(),
            target: None,
            search: String::new(),
            queue_view: QueueView::Remaining,
            routes: vec![],
            category_count: 0,
            route_progress: RouteProgress::default(),
            pool: vec![],
            state: Default::default(),
            dirty: true,
            engine: Engine::Off,
            live: Live::default(),
            auto: AutoCollector::default(),
            hk_rx,
            hk_tx,
            hk: None,
            hk_check: Instant::now() - std::time::Duration::from_secs(5),
            overlays: Overlays::default(),
            hk_capture: None,
            style: MarkerStyle::from_config(&serde_json::Value::Null),
            dialog: None,
            wizard: None,
            wizard_pending: false,
            mapwiz: None,
            calib: None,
            hk_msg: (String::new(), true),
            game_win: None,
            pose_log: Instant::now(),
            toast: None,
            game_above: false,
            game_above_check: None,
            game_above_hidden: false,
            next_open: false,
            rev: 0,
            lists: Default::default(),
            frames: 0,
            opts,
            shot_sent: false,
            upd: Default::default(),
        };
        // на снимке — конечный вид, без середины движения
        anim::set_enabled(&cc.egui_ctx, app.animations_on() && app.opts.screenshot.is_none());
        app.style = MarkerStyle::from_config(&app.cfg.data["marker_style"]);
        // данные переехали из %LOCALAPPDATA% в data рядом с программой — сообщаем, как и о распаковке
        if let Some(m) = paths::migration() {
            crate::perf::log(&format!("данные перенесены: {} -> {}, файлов {}", m.from.display(), m.to.display(), m.copied));
            for e in &m.errors {
                crate::perf::log(&format!("перенос данных, ошибка: {e}"));
            }
            app.say(if m.errors.is_empty() {
                tf!("Данные перенесены в {} (файлов: {})", "Data moved to {} ({} files)", m.to.display(), m.copied)
            } else {
                tf!("Данные перенесены в {} не полностью, ошибок: {} — см. журнал", "Data moved to {} with {} errors, see the log",
                    m.to.display(), m.errors.len())
            });
        }
        // мастер — только при первом запуске и после вопроса о проверке обновлений (см. updates_ui)
        if !app.cfg.data["wizard_done"].as_bool().unwrap_or(false) && app.opts.screenshot.is_none() {
            app.wizard_pending = true;
        }
        app.tab = match app.opts.tab.as_deref() {
            Some("markers") => Tab::Markers,
            Some("hotkeys") => Tab::Hotkeys,
            Some("calibration") => Tab::Calibration,
            Some("wizard") => {
                app.wizard = Some(0);
                Tab::Map
            }
            Some("progress") => {
                app.dialog = Some(Dialog::Progress);
                Tab::Map
            }
            Some("settings" | "minimap") => Tab::Settings,
            Some("arrow" | "interface" | "route" | "profile") => {
                app.settings = match app.opts.tab.as_deref() {
                    Some("arrow") => settings::Page::Arrow,
                    Some("interface") => settings::Page::Interface,
                    Some("route") => settings::Page::Route,
                    _ => settings::Page::Profile,
                };
                Tab::Settings
            }
            Some("targets") => { app.choose_targets(); Tab::Map }
            Some("queue") => { app.next_open = true; Tab::Map }
            Some("mapwiz") => {
                app.mapwiz = Some(map_wizard::MapWiz::Intro);
                Tab::Map
            }
            Some("mapwiz-markers") => {
                app.mapwiz = Some(map_wizard::MapWiz::Markers);
                Tab::Map
            }
            Some("mapwiz-guide") => {
                app.mapwiz = Some(map_wizard::MapWiz::MarkersGuide(map_wizard::Browser::OperaGx));
                Tab::Map
            }
            Some("mapwiz-check") => {
                app.mapwiz = Some(map_wizard::MapWiz::Checked(crate::mapupdate::check(&paths::map_tiles_dir())));
                Tab::Map
            }
            Some("toast") => {
                app.toast_mark(app.markers.first().map_or(1, |m| m.id), "collected");
                Tab::Map
            }
            Some("admin") => {
                app.game_above = true;
                Tab::Map
            }
            Some("about") => {
                app.dialog = Some(Dialog::About);
                Tab::Map
            }
            Some("update") => {
                app.dialog = Some(Dialog::UpdateAsk);
                Tab::Map
            }
            Some("update-run") => {
                app.start_update();
                Tab::Map
            }
            _ => Tab::Map,
        };
        if let Some((x, y, h)) = app.opts.demo_pose {
            let mut p = PlayerPose::at(x, y);
            p.heading = Some(h);
            if app.level() > 0 {
                p.layer = "sewer".into();
                p.floor = crate::sewer::FLOORS.iter().enumerate().position(|(i, f)| {
                    let [l, t, r, b] = app.map.shift.bounds(i);
                    (l..=r).contains(&x) && (t..=b).contains(&y) && f.level == app.level()
                });
            }
            app.pose = Some(p);
        }
        if !app.markers.is_empty() {
            let (mut lo, mut hi) = (egui::pos2(f32::MAX, f32::MAX), egui::pos2(f32::MIN, f32::MIN));
            for m in &app.markers {
                lo = lo.min(egui::pos2(m.x as f32, m.y as f32));
                hi = hi.max(egui::pos2(m.x as f32, m.y as f32));
            }
            app.map.bounds = Some(egui::Rect::from_min_max(lo, hi));
        }
        if !app.profiles.contains(&app.profile.uid) {
            app.profiles.insert(0, app.profile.uid.clone());
        }
        app.carry_duplicates();
        app
    }

    // ------------------------------------------------------------ данные
    // Автоматический слой существует только при привязке. В config остаётся
    // прежний ручной выбор пользователя, включая «Оба слоя».
    fn follow_layer(&self) -> bool {
        self.cfg.nav().get("follow_layer").and_then(Value::as_bool).unwrap_or(true)
    }

    fn tracked(&self) -> Option<&PlayerPose> {
        self.pose.as_ref().filter(|p| matches!(p.source.as_str(), "minimap" | "fullmap" | "relative"))
    }

    fn level(&self) -> u8 {
        if self.nav_str("layer") != "sewer" {return 0}
        if self.follow_layer() && let Some(i) = self.tracked().and_then(|p| p.floor) {
            return crate::sewer::FLOORS[i].level;
        }
        self.cfg.nav().get("sewer_level").and_then(Value::as_u64).unwrap_or(1).clamp(1, 4) as u8
    }

    fn nav_str(&self, k: &str) -> String {
        if k == "layer" && self.follow_layer() && let Some(p) = self.tracked() {
            return p.layer.clone();
        }
        self.cfg.nav().get(k).map(s).unwrap_or_default()
    }

    fn preset(&self) -> String {
        let p = self.nav_str("preset");
        if p.is_empty() { "Сундуки".into() } else { p }
    }

    fn show_collected(&self) -> bool {
        self.cfg.nav().get("show_collected").and_then(Value::as_bool).unwrap_or(false)
    }

    fn show_codes(&self) -> bool {
        self.cfg.nav().get("show_codes").and_then(Value::as_bool).unwrap_or(true)
    }

    /// Цепочка «каждый раз к ближайшей» от цели: для линии маршрута в режиме «Ближайшая точка».
    fn nearest_chain(&self, n: usize) -> Vec<Marker> {
        let Some(first) = self.target.clone() else { return vec![] };
        let postponed = self.postponed();
        let mut left: Vec<Marker> = self.active().into_iter().filter(|m| m.id != first.id && !postponed.contains(&m.id)).collect();
        let mut out = vec![first];
        while out.len() < n && !left.is_empty() {
            let last = out.last().unwrap();
            let (i, _) = left.iter().enumerate()
                .map(|(i, m)| (i, m.dist2d(last.x, last.y)))
                .min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            out.push(left.swap_remove(i));
        }
        out
    }

    fn map_points(&self) -> std::sync::Arc<Vec<Marker>> {
        // взятые скрываются переключателем «Показывать взятые» (в очереди «Взято» они остаются)
        // слой карты: «Оба» — все точки; иначе только выбранный слой (текущая цель видна всегда)
        let layer = self.nav_str("layer");
        let keep_collected = self.show_collected();
        let target_id = self.target.as_ref().map(|m| m.id);
        self.listed("map-points", |a| {
            a.pool
                .iter()
                .filter(|m| layer.is_empty() || m.layer == layer || Some(m.id) == target_id)
                .filter(|m| keep_collected || a.state.get(&m.id).map(String::as_str) != Some("collected"))
                .cloned()
                .collect()
        })
    }

    /// «Эффективный» (порядок от планировщика) или «Ближайшая точка»; ближайшая не ждёт планировщик.
    fn set_route_mode(&mut self, mode: &str) {
        if self.router.mode == mode {
            return;
        }
        self.router.mode = mode.to_string();
        self.router.lock(None);
        self.plan_start_rev += 1;
        self.set_nav("route_mode", json!(mode));
        self.say(if mode == "nearest" { t!("Порядок: всегда к ближайшей точке", "Order: always the nearest point").into() }
                 else { t!("Порядок: эффективный маршрут", "Order: efficient route").into() });
        self.refresh();
    }

    /// Отметки убранных дублей базы переносятся на оставленные записи (после загрузки базы и смены профиля).
    fn carry_duplicates(&mut self) {
        let ch = markers::carry_statuses(&markers::aliases(), |id| self.profile.status(id).to_string());
        if !ch.is_empty() {
            match self.profile.apply_many(&ch, "base duplicates") {
                Ok(n) => crate::perf::log(&format!("дубли базы: перенесено отметок {n}")),
                Err(e) => crate::perf::log(&format!("дубли базы: отметки не перенесены: {e}")),
            }
            self.dirty = true;
        }
    }

    fn set_nav(&mut self, k: &str, v: Value) {
        self.preview_marker = None;
        let _ = self.cfg.set_nav(k, v);
        if matches!(k, "layer" | "follow_layer" | "sewer_level") {
            let mode = crate::sewer::Mode::from_config(&self.cfg.data);
            if let Engine::On(w) = &self.engine {
                w.set_tracking_mode(mode);
                if self.tracked().is_some_and(|p| !mode.allows(p.floor)) {
                    self.pose = None;
                    self.jump_from = None;
                    self.live.last_fix = None;
                    self.trail.clear();
                    self.overlays.reset();
                    self.live.ignore_rewards_before = Some(Instant::now());
                }
            }
        }
        self.dirty = true;
    }

    fn st(&self, id: i64) -> String {
        self.profile.status(id).to_string()
    }

    /// До первой привязки «Эффективный способ» показывает оба слоя,
    /// если пользователь не закрепил конкретный слой вручную.
    fn pool_for(&self, preset: &str, hidden: &crate::config::HiddenTargets) -> Vec<Marker> {
        let types = self.cfg.presets().into_iter().find(|(n, _)| n == preset).and_then(|(_, t)| t);
        let efficient = preset == EFFICIENT;
        let district = self.nav_str("district");
        let layer = self.nav_str("layer");
        // «Неподтверждённые» — только спорные и пропавшие с трекера; в остальных маршрутах пропавших нет никогда
        let statuses: HashSet<String> = if preset == UNCONFIRMED {
            UNCONFIRMED_STATUSES.iter().map(|s| s.to_string()).collect()
        } else {
            let mut s: HashSet<String> = self.cfg.nav().get("statuses").and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
            if s.is_empty() {
                // пустой фильтр значит «любой статус» — кроме пропавших
                s = markers::KNOWN_STATUSES.iter().map(|s| s.to_string()).collect();
            }
            s.remove(REMOVED_ON_TRACKER);
            s
        };
        let following = self.follow_layer() && self.tracked().is_some();
        let level = self.level();
        let all_layers = layer.is_empty() || (efficient && self.follow_layer() && !following && level == 0);
        let f = Filter {
            types: Types::from_preset(types.map(|s| s.into_iter().collect::<Vec<_>>()).as_deref()),
            districts: (!district.is_empty()).then(|| [district].into()),
            layer: (!efficient && !all_layers).then(|| layer.clone()),
            statuses: Some(statuses),
            id_query: None,
        };
        let mut base = markers::filter_markers(self.markers.iter().filter(|m| !hidden.contains(m)), &f);
        if efficient {
            // Сначала общий маршрут. Иначе каждый этаж заново расходует лимит всего района.
            base.retain(|m| exploration::counts_on_layer(m));
            let st = |id: i64| self.st(id);
            let active: Vec<_> = base.iter().copied().filter(|m| matches!(st(m.id).as_str(), "remaining" | "postponed"))
                .cloned().collect();
            let keep: HashSet<_> = exploration::quota_active(&self.markers, st, glossary::district_en, &active)
                .into_iter().map(|m| m.id).collect();
            base.retain(|m| (all_layers || m.layer == layer) && (keep.contains(&m.id) || matches!(st(m.id).as_str(), "collected" | "review")));
        }
        let underground = self.tracked().filter(|_| following || level != 0).and_then(|p| p.floor)
            .filter(|&i| crate::sewer::Mode::from_config(&self.cfg.data).allows(Some(i)));
        base.into_iter().filter(|m| {
            if let Some(i) = underground {
                return self.map.shift.on_floor(m, i);
            }
            level == 0 || self.map.shift.floor(m).is_none_or(|i| crate::sewer::FLOORS[i].level == level)
        }).cloned().collect()
    }

    fn refresh(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        self.rev += 1;
        self.state = self.markers.iter().map(|m| (m.id, self.st(m.id))).collect::<HashMap<_, _>>().into();
        let mut names: Vec<String> = self.cfg.presets().into_iter().map(|(n, _)| n).collect();
        if let Some(i) = names.iter().position(|n| n == crate::config::CUSTOM) {
            let custom = names.remove(i);
            names.insert(0, custom);
        }
        if let Some(i) = names.iter().position(|n| n == EFFICIENT) {
            let e = names.remove(i);
            names.insert(0, e);
        }
        let hidden = self.cfg.hidden_targets();
        self.routes = names
            .into_iter()
            .map(|name| {
                let pool = self.pool_for(&name, &hidden);
                let left = pool.iter().filter(|m| matches!(self.state[&m.id].as_str(), "remaining" | "postponed")).count();
                RouteCard { total: pool.len(), left, name }
            })
            .collect();
        self.pool = self.pool_for(&self.preset(), &hidden);
        let types: HashSet<_> = self.pool.iter().map(|m| m.type_id).collect();
        self.category_count = types.into_iter().map(target_settings::category).collect::<HashSet<_>>().len();
        // В эффективном маршруте очередь зависит от фильтров, а исследование — от всего журнала.
        self.route_progress = if self.preset() == EFFICIENT {
            let district = glossary::district_en(&self.nav_str("district"));
            let rows = exploration::progress(&self.markers, |id| self.state[&id].clone(), glossary::district_en);
            let mut result = RouteProgress::default();
            for (name, row) in rows {
                if !district.is_empty() && name != district {
                    continue;
                }
                for (_, [done, total, have]) in row {
                    result.done += done;
                    result.total += total;
                    result.missing |= have < total;
                }
            }
            result
        } else {
            RouteProgress {
                done: self.pool.iter().filter(|m| self.state[&m.id] == "collected").count() as i64,
                total: self.pool.len() as i64,
                missing: false,
            }
        };
        self.ensure_plan();
        self.retarget();
    }

    /// Список точек для показа. Собирать его каждый кадр дорого (копии и сортировка сотен точек), поэтому он
    /// обновляется, когда что-то изменилось, и не реже раза в LIST_TTL.
    fn listed(&self, slot: &'static str, build: impl FnOnce(&App) -> Vec<Marker>) -> std::sync::Arc<Vec<Marker>> {
        let target = self.target.as_ref().map(|m| m.id);
        if let Some(l) = self.lists.borrow().get(slot) {
            if l.rev == self.rev && l.target == target && l.at.elapsed() < LIST_TTL {
                return l.list.clone();
            }
        }
        let list = std::sync::Arc::new(build(self));
        self.lists.borrow_mut().insert(slot, Listed { rev: self.rev, target, at: Instant::now(), list: list.clone() });
        list
    }

    /// Первые `n` точек очереди маршрута.
    fn queue_list(&self, slot: &'static str, n: usize) -> std::sync::Arc<Vec<Marker>> {
        self.listed(slot, |a| a.router.queue(&a.active(), a.pose.as_ref(), &a.postponed(), n).into_iter().cloned().collect())
    }

    /// Остановки после текущей цели, в порядке обхода.
    fn next_stops(&self, n: usize) -> Vec<Marker> {
        let id = self.target.as_ref().map(|m| m.id);
        let active = self.active();
        self.router.queue(&active, self.pose.as_ref(), &self.postponed(), n + 1).into_iter().filter(|m| Some(m.id) != id).take(n).cloned().collect()
    }

    fn active(&self) -> Vec<Marker> {
        self.pool.iter().filter(|m| matches!(self.state.get(&m.id).map(String::as_str), Some("remaining" | "postponed"))).cloned().collect()
    }

    fn postponed(&self) -> HashSet<i64> {
        self.pool.iter().filter(|m| self.state.get(&m.id).map(String::as_str) == Some("postponed")).map(|m| m.id).collect()
    }

    fn route_key(&self) -> String {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        for m in &self.pool {
            (m.id, m.x.to_bits(), m.y.to_bits(), &m.layer).hash(&mut h);
        }
        format!("{}|{}|{}|{}|{}|{}|{}", self.preset(), self.nav_str("district"), self.nav_str("layer"),
                self.level(), self.profile.uid, h.finish(), self.plan_start_rev)
    }

    /// Порядок обхода строится в фоне; пока его нет — к ближайшей.
    fn ensure_plan(&mut self) {
        if self.router.mode != "plan" {
            return;
        }
        let active = self.active();
        let sig = self.route_key();
        if self.plan_sig.as_deref() != Some(&sig) {
            self.router.set_plan(&[]);
            self.plan = None;
        }
        let missing = self.plan_sig.as_deref() != Some(&sig) || active.iter().any(|m| !self.router.rank.contains_key(&m.id));
        if missing && self.plan_job.is_none() && !active.is_empty() {
            let pose = self.jump_from.as_ref().map(|(p, _)| p).or(self.pose.as_ref());
            let start = pose.map(|p| (p.x, p.y));
            let layer = pose.map(|p| p.layer.clone())
                .unwrap_or_else(|| if self.level() > 0 { "sewer".into() } else { "surface".into() });
            let (tx, rx) = channel();
            std::thread::Builder::new().name("plan".into()).spawn(move || {
                // до 3 с полной загрузки одного ядра — пусть уступает игре
                winapi::lower_thread_priority(-1);
                let _ = tx.send(planner::plan_route(&active, start, &layer, 600.0, 3.0));
            }).ok();
            self.plan_job = Some((sig, rx));
        }
    }

    fn poll_plan(&mut self) {
        let Some((sig, rx)) = &self.plan_job else { return };
        let plan = match rx.try_recv() {
            Ok(plan) => plan,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.plan_job = None;
                self.say(t!("Маршрут не рассчитан. Показываю ближайшие точки.", "Route unavailable. Showing nearby points.").into());
                return;
            }
        };
        if self.dirty || self.router.mode != "plan" || sig != &self.route_key() {
            self.plan_job = None;
            self.dirty = true;
        } else {
            self.router.set_plan(&plan.order);
            self.rev += 1;
            self.plan_sig = Some(sig.clone());
            self.plan = Some(plan);
            self.plan_job = None;
            self.retarget();
        }
    }

    fn retarget(&mut self) {
        // выбранная вручную взятая точка держится целью, пока её не вернут или не выберут другую
        if self.router.locked && self.router.current.as_ref().is_some_and(|c| self.st(c.id) == "collected" && self.pool.iter().any(|m| m.id == c.id)) {
            self.target = self.router.current.clone();
            return;
        }
        let active = self.active();
        let pose = self.jump_from.as_ref().map(|(p, _)| p).or(self.pose.as_ref());
        self.target = self.router.pick(&active, pose, &self.postponed());
    }

    fn mark(&mut self, id: i64, status: &str) {
        self.preview_marker = None;
        match self.profile.set_status(id, status, true) {
            Ok(true) => {
                crate::perf::log(&format!("mark #{id} {status}"));
                self.toast_mark(id, status);
                if self.router.current.as_ref().is_some_and(|m| m.id == id) {
                    self.router.lock(None);
                }
                self.dirty = true;
            }
            Ok(false) => {}
            Err(e) => self.say(tf!("Не сохранил отметку: {e}", "Could not save the mark: {e}")),
        }
    }

    /// Последняя отметка «взято», которая всё ещё взята.
    fn last_collected(&self) -> Option<i64> {
        self.profile.history.iter().rev().filter(|h| h["to"].as_str() == Some("collected")).filter_map(|h| h["id"].as_i64()).find(|id| self.st(*id) == "collected")
    }

    /// Вернуть точку из «взято» в «осталось» и сделать её целью.
    fn uncollect(&mut self, id: Option<i64>) {
        let Some(id) = id else {
            self.say(t!("Нет взятых точек, которые можно вернуть", "No collected points to return").to_string());
            return;
        };
        if self.st(id) != "collected" {
            return;
        }
        self.mark(id, "remaining");
        if self.st(id) == "remaining"
            && let Some(m) = self.markers.iter().find(|m| m.id == id).cloned()
        {
            self.router.lock(Some(m.clone()));
            self.target = Some(m);
        }
    }

    fn undo(&mut self) {
        if let Some(ch) = self.profile.undo() {
            self.say(tf!("Отменено: #{} снова «{}»", "Undone: #{} is back to “{}”", ch.marker_id, profile::status_name(&ch.old)));
            self.dirty = true;
        } else if self.profile.can_undo() {
            // При сбое записи последнее действие остаётся в стеке для повтора.
            self.say(t!("Не удалось отменить отметку. Проверьте доступ к журналу и повторите.",
                        "Could not undo the mark. Check write access to your progress file and try again.").into());
        }
    }

    fn say(&mut self, text: String) {
        self.toast = Some(Toast { text, icon: icon::INFO, color: color::PLAYER, undo: false, at: Instant::now() });
    }

    /// Уведомление об отметке: значок и цвет состояния, рядом «Отменить».
    fn toast_mark(&mut self, id: i64, status: &str) {
        let name = self.markers.iter().find(|m| m.id == id).map(|m| glossary::type_name(&m.type_en, &m.type_ru)).unwrap_or_default();
        self.toast = Some(Toast {
            text: format!("#{id} {name}: {}", profile::status_name(status)),
            icon: match status {
                "collected" => icon::CHECK_CIRCLE,
                "postponed" => icon::TIMER,
                "review" => icon::QUESTION,
                _ => icon::ARROW_COUNTER_CLOCKWISE,
            },
            color: if status == "remaining" { color::INFO } else { theme::status_color(status) },
            undo: true,
            at: Instant::now(),
        });
    }

    /// Плавные анимации: своя настройка, а пока её нет — как в Windows («Эффекты анимации»).
    fn animations_on(&self) -> bool {
        self.cfg.data["interface"]["animations"].as_bool().unwrap_or_else(winapi::animations_enabled)
    }

    /// Уведомление внизу окна, на любой вкладке. Пока на нём курсор, оно не исчезает.
    fn show_toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = &mut self.toast else { return };
        let life = if toast.undo { TOAST_UNDO_SECS } else { TOAST_SECS };
        let age = toast.at.elapsed().as_secs_f32();
        if age >= life && self.opts.screenshot.is_none() {
            self.toast = None;
            return;
        }
        let k = if anim::enabled() { anim::ease(age / anim::SLOW).min(((life - age) / anim::FAST).clamp(0.0, 1.0)) } else { 1.0 };
        let mut undo = false;
        let bounds = ctx.content_rect();
        let (x, y, width) = if self.tab == Tab::Map {
            let side = if !self.expanded && !atlas::compact(bounds.width()) { atlas::side_width(bounds.width()) } else { 0.0 };
            let y = if !self.expanded && atlas::compact(bounds.width()) { atlas::DOCK_H } else { 0.0 };
            (-side * 0.5, y + 72.0, bounds.width() - side)
        } else { (0.0, 24.0, bounds.width()) };
        let max = (width - if toast.undo { 190.0 } else { 86.0 }).clamp(92.0, 580.0);
        let area = egui::Area::new(egui::Id::unique("toast")).order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, vec2(x, -y + 10.0 * (1.0 - k)))
            .show(ctx, |ui| {
                ui.multiply_opacity(k);
                theme::toast_frame(toast.color).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = space::SM;
                        ui.label(RichText::new(toast.icon).font(theme::regular(font::ICON + 2.0)).color(toast.color));
                        let f = theme::semibold(font::BODY);
                        let text = theme::fit_text(ui, &toast.text, f.clone(), max);
                        let r = ui.label(RichText::new(&text).font(f).color(color::TEXT));
                        if text != toast.text {
                            r.on_hover_text(&toast.text);
                        }
                        if toast.undo {
                            undo = theme::link_button(ui, icon::ARROW_U_UP_LEFT, t!("Отменить", "Undo"), color::ACTION_TEXT).on_hover_text("Ctrl+Z").clicked();
                        }
                    });
                });
            });
        if ctx.pointer_hover_pos().is_some_and(|p| area.response.rect.contains(p)) {
            toast.at = toast.at.max(Instant::now() - std::time::Duration::from_secs_f32(anim::SLOW));
        }
        if k < 1.0 {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f32((life - age - anim::FAST).clamp(0.01, life)));
        }
        if undo {
            self.undo();
        }
    }

    fn switch_profile(&mut self, uid: &str) {
        if uid == self.profile.uid {
            return;
        }
        if let Ok(p) = Profile::open(uid, None) {
            self.preview_marker = None;
            if matches!(self.dialog, Some(Dialog::Restore(_) | Dialog::Paste(_) | Dialog::Import { .. })) {
                self.dialog = None;
            }
            self.trail.clear();
            self.auto = AutoCollector::default();
            self.live.ignore_rewards_before = Some(Instant::now());
            self.profile = p;
            self.router.lock(None);
            self.cfg.data["last_profile"] = json!(uid);
            let _ = self.cfg.save();
            if !self.profiles.iter().any(|u| u == uid) {
                self.profiles.push(uid.to_string());
            }
            self.say(tf!("Профиль: {}", "Profile: {}", profile_title(uid)));
            self.carry_duplicates();
            self.dirty = true;
        }
    }

    // ------------------------------------------------------------ чтение экрана
    fn toggle_engine(&mut self) {
        match std::mem::replace(&mut self.engine, Engine::Off) {
            Engine::Off => {
                let tiles = paths::map_tiles_dir();
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let _ = tx.send(Reference::load(&tiles));
                });
                self.engine = Engine::Starting(rx);
                self.say(t!("Запускаю чтение экрана…", "Starting screen reading…").into());
            }
            Engine::Starting(_) => {}
            Engine::On(w) => {
                // остановка ждёт потоки — не в потоке окна
                std::thread::spawn(move || drop(w));
                self.live = Live::default();
                self.trail.clear();
                self.pose = None;
                self.jump_from = None;
                self.overlays.reset();
                self.dirty = true;
                self.say(t!("Чтение экрана остановлено", "Screen reading stopped").into());
            }
        }
    }

    /// Перезапустить чтение экрана, если оно включено (новая карта — новый эталон).
    pub(super) fn restart_engine_if_on(&mut self) {
        if !matches!(self.engine, Engine::Off) {
            self.toggle_engine();
            self.toggle_engine();
        }
    }

    fn poll_engine(&mut self, ctx: &egui::Context) {
        if let Engine::Starting(rx) = &self.engine {
            match rx.try_recv() {
                Ok(Ok(reference)) => {
                    // позиция и курс — прямо в наложения; главное окно будим только ради того, что ждать не должно
                    let (c, feed) = (ctx.clone(), self.overlays.feed());
                    let sink = move |e: &Event| match e {
                        Event::Pose(p, _, captured) if matches!(p.source.as_str(), "minimap" | "relative") => feed.pose(&c, p, *captured),
                        Event::Heading(h, captured) => feed.heading(&c, *h, *captured),
                        Event::Focus(None) | Event::MinimapVisible(false) => feed.hide_minimap(&c),
                        Event::Reward { .. } | Event::Focus(_) | Event::MinimapVisible(_) | Event::Uid(_) => c.request_repaint_of(egui::ViewportId::ROOT),
                        _ => {}
                    };
                    self.engine = Engine::On(Worker::start_with(self.cfg.data.clone(), Locator::new(reference, Geometry::default()), sink));
                    self.say(t!("Чтение экрана включено — переключитесь в игру", "Screen reading is on: switch to the game").into());
                }
                Ok(Err(e)) => {
                    self.engine = Engine::Off;
                    self.say(tf!("Не запустилось: {e}", "Could not start: {e}"));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.engine = Engine::Off;
                    self.say(t!("Не удалось загрузить карту", "Failed to load the map").into());
                }
            }
        }
        let mut events = vec![];
        if let Engine::On(w) = &self.engine {
            while let Ok(e) = w.events.try_recv() {
                events.push(e);
            }
            // в игре главное окно только обновляет цель и расстояние: наложения рисуются сами, срочное будит sink
            let idle = if self.live.game == Some(true) { 200 } else { 120 };
            ctx.request_repaint_after(std::time::Duration::from_millis(idle));
        }
        for e in events {
            self.on_event(e);
        }
    }

    fn on_event(&mut self, e: Event) {
        match e {
            Event::Focus(w) => {
                self.live.game = Some(w.is_some());
                if w.is_some() {
                    self.game_win = w;
                }
            }
            Event::Uid(u) => self.switch_profile(&u),
            Event::UidUnreadable => {}
            Event::Pose(p, score, captured) => {
                // В очереди ещё может быть кадр, полученный до ручной смены слоя.
                if matches!(self.engine, Engine::On(_)) && !crate::sewer::Mode::from_config(&self.cfg.data).allows(p.floor) {
                    return;
                }
                let transition = self.pose.as_ref().is_none_or(|q| q.layer != p.layer || q.floor != p.floor);
                let step = self.pose.as_ref().map_or(0., |q| (q.x - p.x).hypot(q.y - p.y));
                let estimated = p.source == "relative";
                if transition {
                    // Оценка по смещению не задаёт старт: его возьмёт первая привязка.
                    self.plan_anchored = false;
                    self.jump_from = None;
                }
                // Одиночная ошибочная привязка и возврат с неё не должны дважды
                // сбрасывать маршрут. Скачок засчитываем, только если следующий
                // кадр остался вдали от прежнего места. Экрану карты верим сразу.
                // На новом слое первая привязка сама задаёт старт. Не оставляем
                // скачок с прежнего слоя для повторного пересчёта на следующем кадре.
                // Оценки по смещению ведутся от новой привязки и скачок не подтверждают.
                // Если настоящей привязки нет дольше JUMP_HOLD, решаем по последней оценке,
                // чтобы цель и план не оставались у прежней позиции весь путь по тоннелю.
                let expired = estimated && self.jump_from.as_ref()
                    .is_some_and(|(_, at)| captured.saturating_duration_since(*at) >= JUMP_HOLD);
                let jumped = (!estimated || expired) && self.plan_anchored && match self.jump_from.take() {
                    Some((from, _)) => (from.x - p.x).hypot(from.y - p.y) >= ROUTE_JUMP,
                    None if step >= ROUTE_JUMP && p.source != "fullmap" => {
                        self.jump_from = self.pose.clone().map(|q| (q, captured));
                        false
                    }
                    None => step >= ROUTE_JUMP,
                };
                let new_start = (!estimated && !self.plan_anchored) || jumped;
                if new_start {
                    self.plan_anchored = true;
                    self.plan_start_rev += 1;
                    // Не удерживать прежнюю автоматическую цель в новом районе.
                    // Закреплённую проверит retarget по обновлённому списку.
                    if !self.router.locked { self.router.lock(None); }
                }
                if transition {
                    self.trail.clear();
                    if self.follow_layer() || self.nav_str("layer") == "sewer" {
                        self.preview_marker = None;
                        // У старых меток без этажа область может быть общей для двух схем.
                        // После смены пула retarget сам снимет недоступное закрепление.
                        if self.pose.is_some() && !self.router.locked { self.router.lock(None); }
                        self.map.reset_framing();
                        self.dirty = true;
                    }
                }
                // Смещение по двум кадрам помогает пройти коридор, но не
                // доказывает местоположение сундука.
                if estimated || self.live.uncertain_layer || (transition && self.tracked().is_some()) {
                    self.live.ignore_rewards_before = Some(self.live.ignore_rewards_before.map_or(captured, |t| t.max(captured)));
                }
                self.live.uncertain_layer = estimated;
                if estimated {
                    self.trail.clear();
                } else {
                    crate::autocollect::push_trail(&mut self.trail, captured, p.clone(), TRAIL_SECS);
                }
                if p.source == "fullmap" {
                    self.say(tf!("Позиция взята с экрана карты: {:.0}, {:.0}", "Position taken from the map screen: {:.0}, {:.0}", p.x, p.y));
                }
                if transition || self.pose_log.elapsed().as_millis() >= 250 || p.source == "fullmap" {
                    self.pose_log = Instant::now();
                    let floor = p.floor.map(|i| &crate::sewer::FLOORS[i]);
                    crate::perf::log(&format!("pose {:.1} {:.1} {:.1} {} layer={} level={} zone={} score={score:.3} zoom={:.2}",
                        p.x, p.y, p.heading.unwrap_or(-1.0), p.source, p.layer, floor.map_or(0, |f| f.level),
                        floor.map_or("city", |f| f.slug.as_str()), p.minimap_zoom));
                }
                self.live.last_fix = (!estimated).then_some(captured);
                self.pose = Some(p);
                // Сначала сменить пул целей, затем выбирать цель. В этой же
                // пачке событий может идти уведомление о награде.
                if new_start || (transition && (self.follow_layer() || self.nav_str("layer") == "sewer")) {
                    self.dirty = true;
                    self.refresh();
                } else if transition || step > 2.0 {
                    self.retarget();
                }
            }
            Event::Heading(h, _) => {
                if let Some(p) = self.pose.as_mut() {
                    p.heading = Some(h);
                }
            }
            Event::MinimapVisible(v) => self.live.minimap = Some(v),
            Event::State(key, text) => {
                if key == "uncertain_layer" {
                    self.trail.clear();
                    self.live.uncertain_layer = true;
                    self.live.last_fix = None;
                }
                self.live.note = text;
            }
            Event::Perf(_) => {} // поток сам пишет в журнал
            Event::Reward { lines, detected, .. } => self.on_reward(lines, detected),
        }
    }

    fn on_reward(&mut self, lines: Vec<String>, detected: Instant) {
        let enabled = self.cfg.data["autocollect"]["enabled"].as_bool().unwrap_or(true);
        let Some(cur) = self.pose.clone() else { return };
        if !enabled || self.live.uncertain_layer || self.live.ignore_rewards_before.is_some_and(|t| detected < t) {
            return;
        }
        let mut state = (*self.state).clone();
        let hidden = self.cfg.hidden_targets();
        for m in self.markers.iter().filter(|m| {
            hidden.contains(m) || cur.floor.is_some_and(|i| !self.map.shift.on_floor(m, i))
        }) {
            state.insert(m.id, "hidden".into());
        }
        let st = move |id: i64| state.get(&id).cloned().unwrap_or_else(|| "remaining".into());
        let fix_age = self.live.last_fix.map_or(f64::INFINITY, |t| t.elapsed().as_secs_f64());
        // сначала текущая позиция, потом — где игрок был, когда уведомление появилось и чуть раньше
        let since = detected.checked_sub(std::time::Duration::from_secs_f64(REWARD_LOOKBACK)).unwrap_or(detected);
        let mut poses = vec![cur.clone()];
        poses.extend(self.trail.iter().rev().filter(|(t, _)| *t >= since).map(|(_, p)| p.clone()));
        // берём позицию, где подходящая точка была ближе всего: в полёте это момент подбора,
        // а не место, куда игрок долетел, пока читалось уведомление (там может стоять чужой сундук)
        let p = poses
            .into_iter()
            .filter_map(|p| {
                let cx = Context { markers: &self.markers, status: &st, pose: &p, fix_age, cfg: &self.cfg.data, current: self.target.as_ref() };
                let d = self.auto.pick(&cx, &lines).map(|(d, _)| d);
                d.map(|d| (d, p))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(cur, |(_, p)| p);
        let cx = Context { markers: &self.markers, status: &st, pose: &p, fix_age, cfg: &self.cfg.data, current: self.target.as_ref() };
        match self.auto.decide(&cx, &lines) {
            Decision::Mark { id, distance, indoor } => {
                crate::perf::log(&format!("auto #{id} {distance:.0} ед.{}", if indoor { " (в здании)" } else { "" }));
                self.mark(id, "collected")
            }
            Decision::Skip(why) => crate::perf::log(&format!("auto skip: {why}")),
        }
    }

    fn on_hotkey(&mut self, id: i32) {
        let Some(cmd) = hotkeys::by_id(id) else { return };
        crate::perf::log(&format!("hotkey {}", cmd.key));
        let target = self.target.as_ref().map(|m| m.id);
        match (cmd.key, target) {
            ("collect", Some(t)) => self.mark(t, "collected"),
            ("postpone", Some(t)) => self.mark(t, "postponed"),
            ("review", Some(t)) => self.mark(t, "review"),
            ("startstop", _) => self.toggle_engine(),
            ("arrow", _) => self.toggle_cfg("overlay"),
            ("minimap", _) => self.toggle_cfg("minimap_overlay"),
            ("uncollect", _) => {
                let id = self.target.as_ref().map(|m| m.id).filter(|id| self.st(*id) == "collected").or_else(|| self.last_collected());
                self.uncollect(id);
            }
            _ => {}
        }
    }

    fn cfg_on(&self, section: &str) -> bool {
        self.cfg.data[section]["enabled"].as_bool().unwrap_or(false)
    }

    fn show_target_line(&self) -> bool {
        self.cfg.data["minimap_overlay"]["show_target_line"].as_bool().unwrap_or(true)
    }

    fn toggle_cfg(&mut self, section: &str) {
        self.set_overlay_option(section, "enabled", !self.cfg_on(section));
    }

    fn set_overlay_option(&mut self, section: &str, key: &str, on: bool) {
        let old = self.cfg.data[section][key].take();
        self.cfg.data[section][key] = json!(on);
        if let Err(e) = self.cfg.save() {
            self.cfg.data[section][key] = old;
            self.say(tf!("Не удалось сохранить настройки: {e}", "Could not save settings: {e}"));
        }
    }

    /// Клавиши занимаются в системе, только пока нужны: по умолчанию — пока в фокусе игра
    /// (так одиночные клавиши не перехватываются в чате и браузере).
    fn sync_hotkeys(&mut self, ctx: &egui::Context) {
        if self.hk_check.elapsed().as_millis() < 300 {
            return;
        }
        self.hk_check = Instant::now();
        let only_game = self.cfg.data["hotkeys"]["only_in_game"].as_bool().unwrap_or(true);
        let want = self.hk_capture.is_none() && self.opts.screenshot.is_none()
            && self.cfg.data["hotkeys"]["enabled"].as_bool().unwrap_or(true)
            && (!only_game || winapi::foreground_game_window(GAME_PROCESS).is_some());
        if want == self.hk.is_some() {
            return;
        }
        if let Some(mut h) = self.hk.take() {
            h.stop();
        }
        if want {
            let eff = hotkeys::effective(&self.cfg.data["hotkeys"]);
            let tx = self.hk_tx.clone();
            let c = ctx.clone();
            let h = winapi::HotkeyListener::start(eff.iter().map(|(k, v)| (hotkeys::hk_id(k), v.clone())).collect(), move |id| {
                let _ = tx.send(id);
                c.request_repaint();
            });
            if !h.failed.is_empty() {
                self.say(tf!("Горячие клавиши заняты другой программой: {}", "Hotkeys used by another program: {}", h.failed.join(", ")));
            }
            self.hk = Some(h);
        }
    }

    /// Игра с правами администратора, а мы без них: Windows скрывает от нас нажатия. Проверяем изредка —
    /// игру могли запустить позже или перезапустить иначе.
    fn check_game_above(&mut self, ctx: &egui::Context) {
        if self.opts.screenshot.is_some() {
            return;
        }
        if self.game_above_check.is_none_or(|t| t.elapsed() >= ADMIN_CHECK) {
            self.game_above_check = Some(Instant::now());
            let now = winapi::game_above_us(GAME_PROCESS) == Some(true);
            if now != self.game_above {
                self.game_above = now;
                self.game_above_hidden = false;
                if now {
                    crate::perf::log("игра запущена от администратора, программа — нет: горячие клавиши в игре не сработают");
                }
            }
        }
        ctx.request_repaint_after(ADMIN_CHECK);
    }

    /// Полоса под шапкой: почему не работают клавиши и кнопка перезапуска.
    fn admin_banner(&mut self, ui: &mut egui::Ui) {
        if !self.game_above || self.game_above_hidden {
            return;
        }
        let tone = theme::tone(color::WARN);
        egui::Panel::top("admin").show_separator_line(false).resizable(false)
            .frame(egui::Frame::new().fill(tone.fill).inner_margin(egui::Margin::symmetric(space::LG as i8, 7)))
            .show(ui, |ui| {
                let compact = ui.available_width() < 640.0;
                let restart = |ui: &mut egui::Ui| {
                    let width = compact.then(|| ui.available_width());
                    theme::button_icon(ui, Kind::Secondary, icon::SHIELD_CHECK,
                        t!("Перезапустить от администратора", "Restart as administrator"), width)
                        .on_hover_text(t!("Windows спросит разрешение. Отметки и настройки сохранены",
                                          "Windows will ask for permission. Your marks and settings are saved"))
                        .clicked()
                };
                let mut clicked = false;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::SHIELD_WARNING).font(theme::regular(font::ICON + 3.0)).color(color::WARN));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::icon_button(ui, icon::X, None).on_hover_text(t!("Скрыть", "Hide")).clicked() {
                            self.game_above_hidden = true;
                        }
                        if !compact {
                            clicked = restart(ui);
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            let text = t!("Игра запущена от администратора. Горячие клавиши в игре не сработают.",
                                          "The game is running as administrator. In-game hotkeys won’t work.");
                            ui.add(egui::Label::new(RichText::new(text).color(color::TEXT)).wrap());
                        });
                    });
                });
                if compact {
                    clicked = restart(ui);
                }
                if clicked {
                    self.restart_elevated(ui.ctx());
                }
            });
    }

    fn restart_elevated(&mut self, ctx: &egui::Context) {
        let home = std::env::var("SVINOPONOS_HOME").ok();
        let args = winapi::elevated_args(home.as_deref(), !matches!(self.engine, Engine::Off));
        match winapi::start_elevated(&args) {
            // новая копия подождёт, пока эта закроется (см. single_instance)
            Ok(true) => {
                crate::perf::log("перезапуск от администратора");
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
            }
            Ok(false) => self.say(t!("Перезапуск отменён: разрешение не дано", "Restart cancelled: permission was not given").into()),
            Err(e) => self.say(tf!("Не удалось перезапустить: {e}", "Could not restart: {e}")),
        }
    }

    fn arrow_info(&self) -> ArrowInfo {
        let Some(m) = &self.target else { return ArrowInfo::default() };
        let mut info = ArrowInfo::for_marker(m, self.show_codes());
        match &self.pose {
            Some(p) => {
                info.bearing = Some(bearing(p.x, p.y, m.x, m.y));
                info.angle = Some(relative_angle(bearing(p.x, p.y, m.x, m.y), p.heading));
                info.has_heading = p.heading.is_some();
                info.stale = self.live.last_fix.is_none_or(|t| t.elapsed().as_secs_f64() > 3.0);
                info.distance = tf!("{:.0} ед.", "{:.0} units", m.dist2d(p.x, p.y));
                if p.source == "relative" {
                    info.distance.insert(0, '≈');
                }
            }
            None => info.paused = t!("Позиция неизвестна — откройте карту (M)", "Position unknown: open the map (M)").into(),
        }
        info
    }

    fn minimap_scene(&self, pose: &PlayerPose) -> SceneData {
        SceneData {
            minimap_zoom: pose.minimap_zoom,
            show_target_line: self.show_target_line(),
            markers: self.map_points(),
            state: self.state.clone(),
            target: self.target.clone(),
            floor: pose.floor,
            circle: self.cfg.minimap_circle(),
            style: self.style.clone(),
        }
    }

    fn preview_overlays(&self, ctx: &egui::Context) {
        let Some(p) = &self.pose else { return };
        if self.cfg_on("overlay") {
            let info = self.arrow_info();
            let look = super::overlay::ArrowLook::from_cfg(&self.cfg.data["overlay"]);
            egui::Area::new(egui::Id::unique("pv_arrow")).fixed_pos(egui::pos2(560.0, 80.0)).order(egui::Order::Foreground).show(ctx, |ui| {
                let (_, _) = ui.allocate_exact_size(look.size_for(&info), egui::Sense::hover());
                super::overlay::paint_arrow(ui, &info, info.angle.unwrap_or(0.0), &look);
            });
        }
        if !self.cfg_on("minimap_overlay") {
            return;
        }
        let scene = self.minimap_scene(p);
        let radius = scene.circle.2 as f32;
        egui::Area::new(egui::Id::unique("pv_mm")).fixed_pos(egui::pos2(320.0, 100.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(radius * 2.0 + 4.0), egui::Sense::hover());
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            super::overlay::paint_minimap(&mut child, &scene.view(), p.x, p.y, p.heading.unwrap_or(0.0), (crate::locator::MAP_PER_PX / p.minimap_zoom) as f64, radius);
        });
    }

    fn show_overlays(&mut self, ctx: &egui::Context) {
        if self.opts.overlay_preview {
            return self.preview_overlays(ctx);
        }
        let running = matches!(self.engine, Engine::On(_)) && self.live.game == Some(true);
        let win = self.game_win.filter(|_| running);
        let arrow_on = win.is_some() && self.cfg_on("overlay");
        let mm_on = win.is_some() && self.cfg_on("minimap_overlay") && self.live.minimap != Some(false);
        let arrow_cfg = self.cfg.data["overlay"].clone();
        let scene = self.pose.as_ref().filter(|p| mm_on && matches!(p.source.as_str(), "minimap" | "relative"))
            .map(|p| self.minimap_scene(p));
        let arrow = arrow_on.then(|| (self.arrow_info(), &arrow_cfg));
        self.overlays.show(ctx, win.as_ref(), arrow, scene);
    }

    fn hotkey_text(&self, key: &str) -> String {
        hotkeys::effective(&self.cfg.data["hotkeys"]).into_iter().find(|(k, _)| k == key).map(|(_, v)| hotkeys::display(&v)).unwrap_or_default()
    }

    // ------------------------------------------------------------ окно
    /// Шапка: слева логотип, версия и профиль; по центру вкладки; справа состояние, наложения, «Старт» и меню.
    /// При узком окне чипы состояния сжимаются до точек, затем вкладки — до значков (ничего не перекрывается).
    /// Чипы состояния: игра, UID, позиция (тон + слово).
    fn status_pills(&self) -> Vec<(theme::Tone, String, &'static str)> {
        let off = !matches!(self.engine, Engine::On(_));
        let (pt, ps) = match (&self.pose, self.live.last_fix) {
            (Some(p), _) if p.source == "relative" => (theme::tone(color::WARN), t!("Позиция: примерно", "Position: estimated")),
            (Some(_), Some(t)) if t.elapsed().as_secs_f64() < 3.0 => (theme::tone(color::OK), t!("Позиция: есть", "Position: yes")),
            (Some(_), _) => (theme::tone(color::WARN), t!("Позиция: давно", "Position: stale")),
            _ => (theme::tone_off(), t!("Позиция: нет", "Position: none")),
        };
        let (ut, us) = if self.profile.uid == LOCAL_UID { (theme::tone_off(), t!("UID: нет", "UID: none").to_string()) } else { (theme::tone(color::OK), format!("UID {}", self.profile.uid)) };
        let (gt, gs) = match (off, self.live.game) {
            (true, _) => (theme::tone_off(), t!("Игра: выкл", "Game: off")),
            (false, Some(true)) => (theme::tone(color::OK), t!("Игра: в фокусе", "Game: in focus")),
            (false, _) => (theme::tone(color::WARN), t!("Игра: не в фокусе", "Game: not in focus")),
        };
        vec![
            (gt, gs.to_string(), t!("Чтение экрана работает, только пока окно игры активно", "Screen reading works only while the game window is active")),
            (ut, us, t!("Профиль выбирается по UID в углу экрана игры", "The profile is picked by the UID in the corner of the game screen")),
            (pt, ps.to_string(), t!("Где вы на карте — по мини-карте или экрану карты (M)", "Where you are, from the minimap or the map screen (M)")),
        ]
    }

    /// Строка о плане обхода под переключателем порядка.
    fn plan_note(&self, ui: &mut egui::Ui) {
        match (&self.plan, &self.plan_job) {
            (Some(p), _) if self.router.mode != "nearest" => {
                let mut s = tf!("{} точек · ≈ {:.1} тыс. ед.", "{} markers · ≈ {:.1}k units", p.order.len(), p.length / 1000.0);
                if p.saving() > 0.01 {
                    s.push_str(&tf!(" · −{:.0}%", " · −{:.0}%", p.saving() * 100.0));
                }
                ui.label(theme::muted(s).size(font::SMALL)).on_hover_text(t!("План обхода: точек, длина пути и насколько он короче обхода «к ближайшей»", "Route plan: markers, path length and how much shorter it is than “nearest first”"));
            }
            (None, Some(_)) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(theme::muted(t!("Строю порядок обхода…", "Building the route order…")).size(font::SMALL));
                });
            }
            _ => {}
        }
    }

    fn queue_contents(&mut self, ui: &mut egui::Ui) {
        // те же цвета состояний, что у точек на карте
        let tones = [color::INFO, theme::status_color("postponed"), theme::status_color("review"), theme::status_color("collected")];
        let counts: Vec<(&str, usize, Color32)> = QueueView::ALL.iter().zip(tones).map(|(v, c)| {
            let n = self.pool.iter().filter(|m| self.state.get(&m.id).map(String::as_str) == Some(v.state())).count();
            (v.title(), n, c)
        }).collect();
        let sel = QueueView::ALL.iter().position(|v| *v == self.queue_view).unwrap_or(0);
        if let Some(i) = theme::counter_tiles(ui, &counts, sel, size::TILE_H) {
            self.queue_view = QueueView::ALL[i];
        }
        theme::search_field(ui, &mut self.search, t!("Поиск: #2401, код, район, подсказка", "Search: #2401, code, district, hint"));
        let ordered = (self.queue_view == QueueView::Remaining)
            .then(|| self.queue_list("queue", self.pool.len()));
        let source: &[Marker] = ordered.as_ref().map_or(self.pool.as_slice(), |queue| queue.as_slice());
        let want = self.queue_view.state();
        let q = self.search.trim().to_lowercase();
        let list: Vec<_> = source.iter().filter(|m| {
            self.state.get(&m.id).is_some_and(|s| s == want) && (q.is_empty() || matches_query(m, &q))
        }).collect();
        if list.is_empty() {
            ui.add_space(space::SM);
            ui.vertical_centered(|ui| ui.label(theme::muted(if q.is_empty() { t!("Здесь пока пусто", "Nothing here yet") } else { t!("Ничего не найдено", "No matches") }).size(font::SMALL)));
        }
        let tid = self.target.as_ref().map(|m| m.id);
        let mut pick = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, size::ROW_H, list.len(), |ui, range| {
            for &m in &list[range] {
                let sel = Some(m.id) == tid;
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), size::ROW_H), egui::Sense::click());
                if sel || resp.hovered() {
                    ui.painter().rect_filled(rect, theme::radius::SM, if sel { theme::tint(color::TARGET, 0.10) } else { color::SURFACE_RAISED });
                }
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let p = ui.painter();
                let y = rect.center().y;
                super::map::paint_task_badge(p, egui::pos2(rect.left() + 14.0, y), 24.0, m.type_id);
                let id = format!("#{}", m.id);
                let idf = theme::semibold(font::BODY);
                p.text(egui::pos2(rect.left() + 32.0, y), egui::Align2::LEFT_CENTER, &id, idf.clone(), if sel { color::TARGET } else { color::TEXT });
                let right = if let Some(pose) = &self.pose {
                    format!("{:.0}", m.dist2d(pose.x, pose.y))
                } else if m.layer == "sewer" {
                    t!("канализация", "sewer").to_string()
                } else {
                    String::new()
                };
                let rw = if right.is_empty() { 0.0 } else { theme::text_width(ui, &right, theme::regular(font::SMALL)) + space::SM };
                let x = rect.left() + 32.0 + theme::text_width(ui, &id, idf).max(40.0) + space::SM;
                let name = theme::fit_text(ui, &glossary::type_name(&m.type_en, &m.type_ru), theme::regular(font::BODY), rect.right() - 8.0 - rw - x);
                p.text(egui::pos2(x, y), egui::Align2::LEFT_CENTER, name, theme::regular(font::BODY), color::TEXT.gamma_multiply(0.88));
                if !right.is_empty() {
                    p.text(egui::pos2(rect.right() - 8.0, y), egui::Align2::RIGHT_CENTER, right, theme::regular(font::SMALL), color::TEXT_SUBTLE);
                }
                if resp.clicked() {
                    pick = Some(m.clone());
                }
                resp.on_hover_ui(|ui| super::map::marker_tooltip(ui, m, self.state.get(&m.id).map(String::as_str).unwrap_or("remaining"), self.show_codes()));
            }
        });
        if let Some(m) = pick {
            self.focus_target(m);
            self.next_open = false;
        }
    }

    fn map_panel(&mut self, ui: &mut egui::Ui) {
        let route = if self.router.mode == "nearest" {
            // «Ближайшая точка»: линия только через ближайшие остановки цепочкой, без всего плана
            self.listed("map-chain", |a| a.nearest_chain(super::map::NEAR_STOPS))
        } else {
            self.queue_list("map", super::map::NEAR_STOPS * 40)
        };
        let show_codes = self.show_codes();
        let shown = self.map_points();
        let mut shown = shown;
        if let Some(id) = self.preview_marker
            && !shown.iter().any(|m| m.id == id)
            && let Some(m) = self.markers.iter().find(|m| m.id == id) {
            std::sync::Arc::make_mut(&mut shown).push(m.clone());
        }
        let area = ui.available_rect_before_wrap();
        let controls = atlas::Controls::new(area);
        self.map.reserved = controls.reserved(self.map_note_visible());
        let preview = self.preview_marker.and_then(|id| self.markers.iter().find(|m| m.id == id));
        let mut level = self.level();
        if let Some(m) = preview.or(self.target.as_ref().filter(|_| self.router.locked || self.nav_str("layer").is_empty())) {
            level = if m.layer == "sewer" {
                self.map.marker_floor(m, level).map_or(level.max(1), |i| crate::sewer::FLOORS[i].level)
            } else { 0 };
        }
        self.map.level = level;
        let scene = Scene {
            markers: &shown, state: &self.state, route: if preview.is_some() { &[] } else { &route },
            target: preview.or(self.target.as_ref()), pose: if preview.is_some() { None } else { self.pose.as_ref() },
            show_codes, style: &self.style,
        };
        let out = self.map.show(ui, &scene);
        if let Some(id) = out.clicked
            && let Some(m) = self.pool.iter().find(|m| m.id == id).cloned() {
            self.preview_marker = None;
            self.router.lock(Some(m.clone()));
            self.target = Some(m);
        }
        self.map_controls(ui, &controls);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frames += 1;
        let _frame_timer = FrameTimer(Instant::now());
        self.capture_hotkey(&ctx);
        while let Ok(id) = self.hk_rx.try_recv() {
            self.on_hotkey(id);
        }
        // Ctrl+Z в поле ввода (поиск и т. п.) — отмена текста, а не последней отметки в профиле
        if !ctx.text_edit_focused() && ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Z)) {
            self.undo();
        }
        if std::mem::take(&mut self.opts.start) {
            self.toggle_engine();
        }
        self.check_game_above(&ctx);
        self.sync_hotkeys(&ctx);
        self.poll_engine(&ctx);
        self.poll_plan();
        self.map.poll(&ctx);
        self.refresh();
        if self.plan_job.is_some() || self.map.loading() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }

        self.atlas_window(ui);
        self.show_toast(&ctx);
        self.show_overlays(&ctx);
        self.dialogs(&ctx);
        self.wizard_window(&ctx);
        self.map_wizard_window(&ctx);
        self.updates_ui(&ctx);

        if let Some(path) = self.opts.screenshot.clone() {
            // снимок, когда подложка загрузилась и план построен
            if !self.shot_sent && self.frames > 5 && !self.map.loading() && self.plan_job.is_none() && !matches!(self.dialog, Some(Dialog::Updating(..))) {
                self.shot_sent = true;
                let c = ctx.clone();
                ctx.request_screenshot(move |img| {
                    let [w, h] = img.resolution();
                    let mut buf = image::RgbaImage::new(w as u32, h as u32);
                    for (i, p) in img.pixels().iter().enumerate() {
                        buf.put_pixel((i % w) as u32, (i / w) as u32, image::Rgba(p.to_array()));
                    }
                    let _ = buf.save(&path);
                    c.send_viewport_cmd(egui::ViewportCommand::Close);
                });
            }
            ctx.request_repaint();
        }
    }

    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        // прозрачный фон нужен окнам-наложениям; главное окно целиком закрашено панелями
        [0.0, 0.0, 0.0, 0.0]
    }
}

fn profile_title(uid: &str) -> String {
    if uid == LOCAL_UID { t!("Без UID (локальный)", "No UID (local)").into() } else { format!("UID {uid}") }
}

fn matches_query(m: &Marker, q: &str) -> bool {
    let id = q.trim_start_matches('#');
    if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
        return m.id.to_string().starts_with(id) || m.code.as_deref() == Some(id);
    }
    [m.district.to_lowercase(), glossary::district_ru(&m.district).to_lowercase(), glossary::district_en(&m.district).to_lowercase(),
     m.hint.to_lowercase(), m.note.to_lowercase(), glossary::type_ru(&m.type_en, &m.type_ru).to_lowercase(), m.type_en.to_lowercase()]
        .iter()
        .any(|f| f.contains(q))
}

/// Время построения кадра главного окна (вместе с наложениями) — в отчёт perf как «кадр окна».
struct FrameTimer(Instant);

impl Drop for FrameTimer {
    fn drop(&mut self) {
        crate::perf::STATS.add("кадр окна", self.0.elapsed().as_secs_f64() * 1000.0);
    }
}
