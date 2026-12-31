//! Наложения поверх игры (как overlay.py и minimap_overlay.py):
//! - «стрелка»: карточка цели с направлением, расстоянием и настраиваемыми подробностями;
//! - поверх игровой мини-карты — метки и направление к текущей цели.
//! Оба окна прозрачны для мыши, не берут фокус и сами не попадают в захват экрана.
//! Показываются только после «Старт» и пока игра в фокусе.
//!
//! Окна рисуются сами по себе (deferred viewport): главное окно лишь кладёт в `Stage`, что показывать, а замеры
//! позиции и курса приходят туда прямо из потока чтения экрана. Поэтому 60 кадров в секунду при повороте не
//! заставляют перерисовывать всё главное окно.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use egui::{Color32, Pos2, Shape, Stroke, ViewportBuilder, ViewportId, pos2, vec2};

use super::theme::{self, color};
use crate::glossary;
use crate::locator::MAP_PER_PX;
use crate::track::Track;
use crate::markers::Marker;
use crate::navigation::shortest_turn;
use crate::winapi::{self, GameWindow};

pub const ARROW_TITLE: &str = "SvinoPonos · arrow";
pub const MM_TITLE: &str = "SvinoPonos · minimap";

/// Стиль стрелки поверх игры.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArrowStyle {
    /// таблетка: стрелка, расстояние, название точки и код сейфа
    Full,
    /// маленькая таблетка: стрелка и расстояние
    Compact,
    /// только стрелка и расстояние под ней, без подложки
    Chevron,
}

impl ArrowStyle {
    pub const ALL: [ArrowStyle; 3] = [ArrowStyle::Full, ArrowStyle::Compact, ArrowStyle::Chevron];
    pub fn key(self) -> &'static str {
        match self {
            ArrowStyle::Full => "full",
            ArrowStyle::Compact => "compact",
            ArrowStyle::Chevron => "chevron",
        }
    }
    pub fn from_key(k: &str) -> ArrowStyle {
        match k {
            "compact" => ArrowStyle::Compact,
            "chevron" => ArrowStyle::Chevron,
            _ => ArrowStyle::Full,
        }
    }
    /// размер при масштабе 1, точки
    fn base(self) -> (f32, f32) {
        match self {
            ArrowStyle::Full => (320.0, 64.0),
            ArrowStyle::Compact => (176.0, 56.0),
            ArrowStyle::Chevron => (120.0, 118.0),
        }
    }
}

pub const ARROW_GROUPS: [&str; 8] = ["chest", "safe", "puzzle", "mail", "shop", "combat", "lore", "other"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrowDetails {
    pub enabled: bool,
    pub name: bool,
    pub area: bool,
    pub hint: bool,
    pub number: bool,
}

impl ArrowDetails {
    fn read(cfg: &serde_json::Value, group: &str) -> Self {
        let fields = &cfg["details"][group];
        Self {
            enabled: fields["enabled"].as_bool().unwrap_or(true),
            name: fields["name"].as_bool().unwrap_or(true),
            area: fields["area"].as_bool().unwrap_or(true),
            hint: fields["hint"].as_bool().unwrap_or(true),
            number: fields["number"].as_bool().unwrap_or(false),
        }
    }
}

/// Внешний вид и место стрелки (раздел «overlay» настроек).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArrowLook {
    pub style: ArrowStyle,
    pub chevron: bool,
    pub details: [ArrowDetails; ARROW_GROUPS.len()],
    pub color: Color32,
    pub scale: f32,
    pub opacity: f32,
    /// центр стрелки в долях окна игры (0..1)
    pub pos: (f32, f32),
}

pub const ARROW_DEFAULT_COLOR: Color32 = Color32::from_rgb(255, 137, 177);

impl ArrowLook {
    pub fn from_cfg(cfg: &serde_json::Value) -> ArrowLook {
        let style = ArrowStyle::from_key(cfg["style"].as_str().unwrap_or("full"));
        let color = cfg["color"].as_str().and_then(parse_hex).unwrap_or(ARROW_DEFAULT_COLOR);
        let scale = cfg["scale"].as_f64().unwrap_or(1.0).clamp(0.5, 2.5) as f32;
        let opacity = cfg["opacity"].as_f64().unwrap_or(0.92).clamp(0.2, 1.0) as f32;
        // старые настройки: «сверху/снизу + отступ в пикселях» при 1080p
        let pos = match (cfg["pos_x"].as_f64(), cfg["pos_y"].as_f64()) {
            (Some(x), Some(y)) => (x as f32, y as f32),
            _ => {
                let off = cfg["offset_y"].as_f64().unwrap_or(120.0) as f32;
                let h = style.base().1 * scale;
                let y = if cfg["anchor"].as_str() == Some("bottom") { 1080.0 - off - h / 2.0 } else { off + h / 2.0 };
                (0.5, y / 1080.0)
            }
        };
        let chevron = cfg["shape"].as_str().map_or(style == ArrowStyle::Chevron, |v| v == "chevron");
        let details = ARROW_GROUPS.map(|group| ArrowDetails::read(cfg, group));
        ArrowLook { style, chevron, details, color, scale, opacity, pos: (pos.0.clamp(0.0, 1.0), pos.1.clamp(0.0, 1.0)) }
    }

    pub fn write(&self, cfg: &mut serde_json::Value) {
        cfg["style"] = serde_json::json!(self.style.key());
        cfg["shape"] = serde_json::json!(if self.chevron { "chevron" } else { "pointer" });
        if !cfg["details"].is_object() {
            cfg["details"] = serde_json::json!({});
        }
        for (group, fields) in ARROW_GROUPS.iter().zip(self.details) {
            let slot = &mut cfg["details"][*group];
            if !slot.is_object() {
                *slot = serde_json::json!({});
            }
            slot["enabled"] = fields.enabled.into();
            slot["name"] = fields.name.into();
            slot["area"] = fields.area.into();
            slot["hint"] = fields.hint.into();
            slot["number"] = fields.number.into();
        }
        cfg["color"] = serde_json::json!(to_hex(self.color));
        cfg["scale"] = serde_json::json!((self.scale * 100.0).round() / 100.0);
        cfg["opacity"] = serde_json::json!((self.opacity * 100.0).round() / 100.0);
        cfg["pos_x"] = serde_json::json!((self.pos.0 * 1000.0).round() / 1000.0);
        cfg["pos_y"] = serde_json::json!((self.pos.1 * 1000.0).round() / 1000.0);
    }

    /// размер окна стрелки, точки
    pub fn size(&self) -> egui::Vec2 {
        let (w, h) = self.style.base();
        vec2((w * self.scale).ceil(), (h * self.scale).ceil())
    }

    fn fields(&self, info: &ArrowInfo) -> ArrowDetails {
        let i = ARROW_GROUPS.iter().position(|group| *group == info.group)
            .unwrap_or(ARROW_GROUPS.len() - 1);
        self.details[i]
    }

    /// Старый размер используется для миграции привязки. Для карточки оставляем
    /// место под текст, а при отключённых подробностях — только под расстояние.
    pub fn size_for(&self, info: &ArrowInfo) -> egui::Vec2 {
        if self.style != ArrowStyle::Full || info.angle.is_none() || !info.paused.is_empty() {
            return self.size();
        }
        let f = self.fields(info);
        if !f.enabled || !(f.name || f.area || f.hint || f.number || !info.code.is_empty()) {
            return vec2(176.0, 56.0) * self.scale;
        }
        vec2(320.0, 94.0) * self.scale
    }
}

pub fn parse_hex(s: &str) -> Option<Color32> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

pub fn to_hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// Что показывает стрелка.
#[derive(Clone, Default)]
pub struct ArrowInfo {
    /// угол к цели относительно камеры, градусы; None — нет цели
    pub angle: Option<f64>,
    pub has_heading: bool,
    /// направление на цель от севера, градусы
    pub bearing: Option<f64>,
    pub stale: bool,
    pub distance: String,
    pub title: String,
    pub group: String,
    pub area: String,
    pub number: String,
    pub hint: String,
    pub badge: String,
    pub code: String,
    pub paused: String,
}

impl ArrowInfo {
    pub fn for_marker(m: &Marker, show_code: bool) -> Self {
        let group = match m.type_id {
            121 | 122 => "shop".to_string(),
            _ => glossary::group_of(m.type_id),
        };
        let mut hint = m.hint.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(code) = m.code.as_deref().filter(|s| !s.is_empty()) {
            // Если показ кодов выключен, не выдаём их через исходную подсказку.
            if hint == code || !show_code && hint.contains(code) {
                hint.clear();
            }
        }
        let area = if m.district.is_empty() {
            m.layer_name()
        } else {
            format!("{} · {}", glossary::district_name(&m.district), m.layer_name())
        };
        Self {
            title: glossary::type_name(&m.type_en, &m.type_ru),
            number: format!("#{}", m.id),
            badge: glossary::place_badge_name(&m.hint, &m.layer),
            code: if show_code { m.code.clone().unwrap_or_default() } else { String::new() },
            group, area, hint,
            ..Self::default()
        }
    }
}

/// Как часто перерисовывать наложения: быстрый поворот или полёт, спокойный шаг; стоя — только по новому замеру.
const FRAME_FAST: Duration = Duration::from_millis(16);
const FRAME_SLOW: Duration = Duration::from_millis(33);
/// Скорость картинки (пикселей мини-карты в секунду), с которой нужны частые кадры.
const FAST_PX: f64 = 40.0;

/// Угол настоящей мини-карты. Пружина стрелки при резком развороте отстаёт
/// от компаса. Меткам сразу отдаём новый угол, а между замерами учитываем
/// только короткое продолжение равномерного поворота.
#[derive(Default)]
struct MarkerHeading {
    last: Option<(f64, f64)>,
    speed: f64,
    lead: f64,
}

impl MarkerHeading {
    fn measure(&mut self, h: f64, at: f64) {
        if let Some((prev, time)) = self.last {
            let dt = at - time;
            if dt < 0.0 || (dt == 0.0 && prev == h) {
                return;
            }
            let turn = shortest_turn(prev, h);
            let speed = if dt > 0.001 && dt <= 0.12 && (1.0..40.0).contains(&turn.abs()) {
                turn / dt
            } else {
                0.0
            };
            self.lead = if (speed - self.speed).abs() <= 0.5 * speed.abs() { speed } else { 0.0 };
            self.speed = speed;
        }
        self.last = Some((h, at));
    }

    fn angle(&self, now: f64) -> f64 {
        let Some((h, at)) = self.last else { return 0.0 };
        let age = (now - at).max(0.0);
        let lead = (self.lead * age.min(0.04)).clamp(-8.0, 8.0);
        // Если следующего кадра нет, не сохраняем упреждение.
        (h + lead * ((0.10 - age) / 0.05).clamp(0.0, 1.0)).rem_euclid(360.0)
    }
}

/// Где игрок и куда смотрит — с предсказанием между замерами (см. track).
struct Smooth {
    x: Track,
    y: Track,
    heading: Track,
    marker_heading: MarkerHeading,
    zoom: f32,
    fix_at: Option<Instant>,
}

impl Default for Smooth {
    fn default() -> Self {
        Smooth { x: Track::position(), y: Track::position(), heading: Track::heading(),
                 marker_heading: MarkerHeading::default(), zoom: 1.0, fix_at: None }
    }
}

impl Smooth {
    fn measure_heading(&mut self, h: f64, at: f64) {
        self.heading.measure(h, at);
        self.marker_heading.measure(h, at);
    }

    fn fresh(&self, now: Instant) -> bool {
        self.fix_at.is_some_and(|at| now.saturating_duration_since(at) <= Duration::from_secs(2))
    }

    fn ready(&self, now: Instant) -> bool {
        self.fresh(now) && self.x.ready() && self.heading.ready()
    }
}

/// Что показывает стрелка сейчас.
struct ArrowShow {
    info: ArrowInfo,
    look: ArrowLook,
    /// доля пути к направлению на цель за 1/60 с (настройка smoothing)
    smoothing: f64,
}

/// Что показывает круг мини-карты сейчас.
struct MapShow {
    scene: SceneData,
    /// ед. карты на точку окна и радиус круга в точках
    k: f64,
    r: f32,
}

/// Общее состояние наложений: пишут главное окно и поток чтения экрана, читают окна наложений.
pub struct Stage {
    epoch: Instant,
    mm: Smooth,
    floor: Option<usize>,
    /// направление на цель меняется медленно и сглаживается отдельно от поворота камеры
    bearing: Option<f64>,
    arrow_angle: f64,
    arrow_drawn: Instant,
    arrow: Option<ArrowShow>,
    map: Option<MapShow>,
    /// окно спит и ждёт замера: (стрелка, мини-карта)
    asleep: [bool; 2],
}

impl Stage {
    fn secs(&self, t: Instant) -> f64 {
        t.saturating_duration_since(self.epoch).as_secs_f64()
    }

    /// Через сколько нужен следующий кадр; None — ничего не движется, разбудит новый замер.
    fn next_frame(&self) -> Option<Duration> {
        let s = &self.mm;
        let turn = s.heading.moving();
        let run = s.x.moving().hypot(s.y.moving()) / MAP_PER_PX as f64;
        if turn > 6.0 || s.heading.behind() > 1.0 || run > FAST_PX {
            Some(FRAME_FAST)
        } else if turn > 1.0 || run > 1.0 || s.x.behind().hypot(s.y.behind()) > 1.5 {
            Some(FRAME_SLOW)
        } else {
            None
        }
    }

    /// Сдвинуть всё к моменту `now` — из любого окна: второе может быть выключено.
    fn advance(&mut self, now: f64) -> (f64, f64, f64) {
        (self.mm.x.step(now), self.mm.y.step(now), self.mm.heading.step(now))
    }

    fn marker_pose(&mut self, now: f64) -> (f64, f64, f64) {
        let (x, y, _) = self.advance(now);
        (x, y, self.mm.marker_heading.angle(now))
    }

    /// Угол стрелки на экране для кадра сейчас.
    fn arrow_step(&mut self) -> f64 {
        let dt = self.arrow_drawn.elapsed().as_secs_f64().min(0.25);
        self.arrow_drawn = Instant::now();
        let (_, _, heading) = self.advance(self.secs(self.arrow_drawn));
        let Some(a) = &self.arrow else { return self.arrow_angle };
        let k = 1.0 - (1.0 - a.smoothing).powf(dt * 60.0);
        if let Some(angle) = a.info.angle {
            match a.info.bearing.filter(|_| a.info.has_heading && self.mm.heading.ready()) {
                Some(b) => {
                    let cur = self.bearing.unwrap_or(b);
                    let cur = (cur + shortest_turn(cur, b) * k).rem_euclid(360.0);
                    self.bearing = Some(cur);
                    self.arrow_angle = (cur - heading).rem_euclid(360.0);
                }
                None => self.arrow_angle = (self.arrow_angle + shortest_turn(self.arrow_angle, angle) * k).rem_euclid(360.0),
            }
        }
        self.arrow_angle
    }
}

/// Вход для потока чтения экрана: замеры идут в наложения, минуя главное окно.
#[derive(Clone)]
pub struct Feed(Arc<Mutex<Stage>>);

fn lock(m: &Mutex<Stage>) -> MutexGuard<'_, Stage> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Feed {
    /// Пока открыта M или идёт загрузка, точки старой позиции недействительны.
    pub fn hide_minimap(&self, ctx: &egui::Context) {
        let mut g = lock(&self.0);
        g.mm.fix_at = None;
        g.map = None;
        drop(g);
        ctx.request_repaint_of(mm_id());
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }

    /// Привязка по мини-карте. Время относится к кадру, а не к окончанию поиска.
    pub fn pose(&self, ctx: &egui::Context, pose: &crate::navigation::PlayerPose, captured: Instant) {
        let mut g = lock(&self.0);
        // При смене этажа, масштаба или после загрузки не переносим на
        // первый кадр скорость и список меток с прежней мини-карты.
        let reset = pose.floor != g.floor || pose.minimap_zoom != g.mm.zoom || !g.mm.fresh(captured);
        if reset {
            g.floor = pose.floor;
            g.mm = Smooth::default();
            g.mm.zoom = pose.minimap_zoom;
            g.bearing = None;
            g.map = None;
            g.arrow = None;
        }
        let at = g.secs(captured);
        g.mm.x.measure(pose.x, at);
        g.mm.y.measure(pose.y, at);
        g.mm.fix_at = Some(captured);
        if let Some(h) = pose.heading {
            g.mm.measure_heading(h, at);
        }
        self.wake(ctx, g);
        if reset {
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    }

    /// Курс по кольцу компаса — приходит каждый кадр.
    pub fn heading(&self, ctx: &egui::Context, h: f64, captured: Instant) {
        let mut g = lock(&self.0);
        let at = g.secs(captured);
        g.mm.measure_heading(h, at);
        self.wake(ctx, g);
    }

    /// Разбудить спящие окна, если новый замер сдвинул картинку.
    fn wake(&self, ctx: &egui::Context, mut g: MutexGuard<'_, Stage>) {
        let s = &g.mm;
        if s.heading.behind() < 0.6 && s.x.behind().hypot(s.y.behind()) < 1.5 {
            return;
        }
        let asleep = std::mem::take(&mut g.asleep);
        drop(g); // egui зовём без своей блокировки
        for (on, id) in asleep.into_iter().zip([arrow_id(), mm_id()]) {
            if on {
                ctx.request_repaint_of(id);
            }
        }
    }
}

fn arrow_id() -> ViewportId {
    ViewportId::from_hash_of("arrow")
}

fn mm_id() -> ViewportId {
    ViewportId::from_hash_of("minimap")
}

pub struct Overlays {
    stage: Arc<Mutex<Stage>>,
    protected: Vec<&'static str>,
    /// окна, раз созданные, не закрываются до выхода: закрытие окна Windows сопровождает активацией
    /// главного окна — оно выскакивало поверх игры при открытии карты. Ненужное окно просто пустое.
    arrow_at: Option<egui::Rect>,
    mm_at: Option<egui::Rect>,
    /// окно и показано ли оно сейчас: пустое наложение прячем целиком, иначе Windows оставляет на экране его след
    hwnds: Vec<(&'static str, isize, bool)>,
    /// размер окна стрелки, при котором стили наложения применены последний раз (winit мог их сбросить)
    arrow_applied: Option<egui::Vec2>,
}

impl Default for Overlays {
    fn default() -> Self {
        let now = Instant::now();
        let stage = Stage { epoch: now, mm: Smooth::default(), floor: None, bearing: None, arrow_angle: 0.0, arrow_drawn: now, arrow: None, map: None, asleep: [false; 2] };
        Overlays { stage: Arc::new(Mutex::new(stage)), protected: vec![], arrow_at: None, mm_at: None, hwnds: vec![], arrow_applied: None }
    }
}

/// То же, что MinimapScene, но во владении: живёт между кадрами главного окна.
pub struct SceneData {
    pub minimap_zoom: f32,
    pub show_target_line: bool,
    pub markers: Arc<Vec<Marker>>,
    pub state: Arc<HashMap<i64, String>>,
    pub target: Option<Marker>,
    pub floor: Option<usize>,
    /// Центр и радиус мини-карты в пикселях окна игры при 1920×1080.
    pub circle: (f64, f64, f64),
    pub style: super::markerstyle::MarkerStyle,
}

impl SceneData {
    pub(super) fn view(&self) -> MinimapScene<'_> {
        MinimapScene {
            markers: &self.markers, state: &self.state, target: self.target.as_ref(),
            show_target_line: self.show_target_line, style: &self.style,
        }
    }
}

/// Данные для круга над мини-картой.
pub struct MinimapScene<'a> {
    pub markers: &'a [Marker],
    pub state: &'a HashMap<i64, String>,
    pub target: Option<&'a Marker>,
    pub show_target_line: bool,
    pub style: &'a super::markerstyle::MarkerStyle,
}

impl Overlays {
    pub fn feed(&self) -> Feed {
        Feed(self.stage.clone())
    }

    pub fn reset(&mut self) {
        let mut g = lock(&self.stage);
        g.mm = Smooth::default();
        g.bearing = None;
    }

    fn protect(&mut self, title: &'static str) {
        if self.protected.contains(&title) {
            return;
        }
        if let Some(h) = winapi::own_window_by_title(title) {
            if !winapi::make_overlay(h) {
                crate::perf::log("наложение не скрыто от захвата экрана (нужна Windows 10 2004 или новее)");
            }
            self.protected.push(title);
            self.hwnds.push((title, h, true));
        }
    }

    /// Пустое наложение прячем (без закрытия и без смены фокуса), нужное — показываем.
    fn set_shown(&mut self, ctx: &egui::Context, title: &'static str, id: ViewportId, show: bool) {
        if let Some(e) = self.hwnds.iter_mut().find(|e| e.0 == title) {
            if e.2 != show {
                winapi::show_no_activate(e.1, show);
                e.2 = show;
                ctx.request_repaint_of(id);
            }
        } else {
            // окно ещё создаётся: стили наложения нужно применить сразу, не дожидаясь обычного кадра
            ctx.request_repaint_after(Duration::from_millis(5));
        }
    }

    /// Вызывать каждый кадр главного окна: обновить содержимое и место; рисуют себя окна сами.
    pub fn show(&mut self, ctx: &egui::Context, game: Option<&GameWindow>, arrow: Option<(ArrowInfo, &serde_json::Value)>, mm: Option<SceneData>) {
        let ppp = ctx.pixels_per_point();
        let scale = game.map_or(1.0, |g| (g.w as f32 / 1920.0).min(g.h as f32 / 1080.0));
        let arrow = arrow.zip(game).map(|((info, cfg), game)| {
            let mut look = ArrowLook::from_cfg(cfg);
            let px = look.size_for(&info) * ppp;
            // Ограничиваем только видимый размер, сохраняя пользовательский масштаб.
            let win = vec2(game.w.max(1) as f32, game.h.max(1) as f32);
            look.scale *= (win.x / px.x).min(win.y / px.y).min(1.0);
            let sz = (look.size_for(&info) * ppp).min(win);
            let gx = game.x as f32 + game.w as f32 * look.pos.0 - sz.x / 2.0;
            let gy = game.y as f32 + game.h as f32 * look.pos.1 - sz.y / 2.0;
            // целиком внутри окна игры
            let x = gx.clamp(game.x as f32, game.x as f32 + (win.x - sz.x).max(0.0));
            let y = gy.clamp(game.y as f32, game.y as f32 + (win.y - sz.y).max(0.0));
            self.arrow_at = Some(egui::Rect::from_min_size(pos2(x / ppp, y / ppp), sz / ppp));
            ArrowShow { info, look, smoothing: cfg["smoothing"].as_f64().unwrap_or(0.25).clamp(0.01, 1.0) }
        });
        // круг над мини-картой
        let map = mm.zip(game).map(|(scene, game)| {
            let (cx, cy, r) = scene.circle;
            let radius = r as f32 * scale;
            let size = (2.0 * radius + 4.0).ceil();
            let x = game.x as f32 + cx as f32 * scale - size / 2.0;
            let y = game.y as f32 + cy as f32 * scale - size / 2.0;
            self.mm_at = Some(egui::Rect::from_min_size(pos2(x / ppp, y / ppp), vec2(size / ppp, size / ppp)));
            let k = MAP_PER_PX as f64 / (scale * scene.minimap_zoom) as f64; // ед. карты на экранный пиксель
            MapShow { scene, k: k * ppp as f64, r: radius / ppp }
        });
        let (arrow_on, map_on, repaint) = {
            let mut g = lock(&self.stage);
            let ready = g.mm.ready(Instant::now());
            let map = map.filter(|m| m.scene.floor == g.floor && m.scene.minimap_zoom == g.mm.zoom);
            (g.arrow, g.map) = (arrow, map);
            // спящие окна всё же обновляем вместе с главным: расстояние, цель, точки
            (g.arrow.is_some(), g.map.is_some() && ready, std::mem::take(&mut g.asleep))
        };
        if let Some(at) = self.arrow_at {
            let stage = self.stage.clone();
            ctx.show_viewport_deferred(arrow_id(), overlay_builder(ARROW_TITLE, at), move |ui, _| draw_arrow(ui, &stage));
            self.protect(ARROW_TITLE);
            if self.arrow_applied != Some(at.size()) {
                // стиль или размер стрелки поменялись: окно пересоздаёт рамку — снова убираем её
                if let Some(e) = self.hwnds.iter().find(|e| e.0 == ARROW_TITLE) {
                    if self.arrow_applied.is_some() {
                        winapi::make_overlay(e.1);
                    }
                    self.arrow_applied = Some(at.size());
                }
            }
            self.set_shown(ctx, ARROW_TITLE, arrow_id(), arrow_on);
        }
        if let Some(at) = self.mm_at {
            let stage = self.stage.clone();
            ctx.show_viewport_deferred(mm_id(), overlay_builder(MM_TITLE, at), move |ui, _| draw_minimap(ui, &stage));
            self.protect(MM_TITLE);
            self.set_shown(ctx, MM_TITLE, mm_id(), map_on);
        }
        for (on, id) in repaint.into_iter().zip([arrow_id(), mm_id()]) {
            if on {
                ctx.request_repaint_of(id);
            }
        }
    }
}

/// Назначить следующий кадр окна или уснуть до нового замера.
fn schedule(ui: &egui::Ui, g: &mut Stage, slot: usize, shown: bool) {
    match g.next_frame() {
        Some(d) if shown => ui.ctx().request_repaint_after(d),
        _ => g.asleep[slot] = shown,
    }
}

fn draw_arrow(ui: &mut egui::Ui, stage: &Mutex<Stage>) {
    let t = Instant::now();
    let mut g = lock(stage);
    let angle = g.arrow_step();
    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
        if let Some(a) = &g.arrow {
            paint_arrow(ui, &a.info, angle, &a.look);
        }
    });
    let shown = g.arrow.is_some();
    schedule(ui, &mut g, 0, shown);
    crate::perf::STATS.add("стрелка·кадр", t.elapsed().as_secs_f64() * 1000.0);
}

fn draw_minimap(ui: &mut egui::Ui, stage: &Mutex<Stage>) {
    let t = Instant::now();
    let mut g = lock(stage);
    let now = g.secs(t);
    let (x, y, h) = g.marker_pose(now);
    let ready = g.mm.ready(t);
    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
        if let Some(m) = g.map.as_ref().filter(|_| ready) {
            paint_minimap(ui, &m.scene.view(), x, y, h, m.k, m.r);
        }
    });
    let shown = g.map.is_some() && ready;
    schedule(ui, &mut g, 1, shown);
    crate::perf::STATS.add("мини-карта·кадр", t.elapsed().as_secs_f64() * 1000.0);
}

fn overlay_builder(title: &str, at: egui::Rect) -> ViewportBuilder {
    ViewportBuilder::default()
        .with_title(title)
        .with_position(at.min)
        .with_inner_size(at.size())
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_taskbar(false)
        .with_active(false)
        .with_mouse_passthrough(true)
        .with_window_level(egui::WindowLevel::AlwaysOnTop)
}

/// Угол в градусах по часовой стрелке от вертикали. Для карточки и игрового окна
/// применяется одна и та же геометрия, включая обводку на контрастном фоне.
pub fn paint_pointer(p: &egui::Painter, center: Pos2, size: f32, angle: f64, look: &ArrowLook) {
    let (sn, cs) = (angle as f32).to_radians().sin_cos();
    let rot = |x: f32, y: f32| center + vec2(x * cs - y * sn, x * sn + y * cs) * size;
    let points = if look.chevron {
        vec![rot(0., -0.39), rot(0.42, 0.06), rot(0.28, 0.24),
             rot(0., -0.045), rot(-0.28, 0.24), rot(-0.42, 0.06)]
    } else {
        vec![rot(0., -0.46), rot(0.36, 0.33), rot(0., 0.18), rot(-0.36, 0.33)]
    };
    let thickness = (size * 0.055).max(1.0);
    let alpha = |c: Color32| c.gamma_multiply(look.opacity);
    p.add(Shape::closed_line(points.clone(), Stroke::new(thickness * 1.8, alpha(Color32::from_black_alpha(140)))));
    let mut mesh = egui::Mesh::default();
    for v in &points {
        mesh.colored_vertex(*v, alpha(look.color));
    }
    if look.chevron {
        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3, 0, 3, 4, 0, 4, 5]);
    } else {
        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    }
    p.add(Shape::mesh(mesh));
    p.add(Shape::closed_line(points, Stroke::new(thickness, alpha(Color32::WHITE))));
}

fn draw_detail(ui: &egui::Ui, at: Pos2, text: &str, width: f32, font: egui::FontId, ink: Color32) {
    // Исходный текст импортированных подсказок иногда занимает несколько абзацев.
    let short: String = text.chars().take(64).collect();
    let shown = theme::fit_text(ui, &short, font.clone(), width);
    ui.painter().text(at, egui::Align2::LEFT_CENTER, shown, font, ink);
}

fn paint_details(ui: &egui::Ui, info: &ArrowInfo, look: &ArrowLook, origin: Pos2) {
    let prefs = look.fields(info);
    let s = look.scale;
    let a = |c: Color32| c.gamma_multiply(look.opacity);
    let name = prefs.name && !info.title.is_empty();
    let mut meta = vec![];
    if prefs.area && !info.area.is_empty() { meta.push(info.area.as_str()); }
    if prefs.number && !info.number.is_empty() { meta.push(info.number.as_str()); }
    let location = meta.join(" · ");
    let mut hints = vec![];
    if !info.code.is_empty() {
        hints.push(crate::tf!("Код {}", "Code {}", info.code));
    }
    if prefs.hint {
        if !info.badge.is_empty() && !info.hint.contains(&info.badge) {
            hints.push(info.badge.clone());
        }
        if !info.hint.is_empty() && (info.code.is_empty() || !info.hint.contains(&info.code)) {
            hints.push(info.hint.clone());
        }
    }
    let hint = hints.join(" · ");
    let lines = u8::from(name) + u8::from(!location.is_empty()) + u8::from(!hint.is_empty());
    let mut y = 47.0 - (lines as f32 - 1.0) * 11.5;
    if name {
        let mut painter = ui.painter().clone();
        painter.set_opacity(look.opacity);
        super::map::paint_badge(&painter, origin + vec2(27.0, y) * s, 26.0 * s, &info.group);
        draw_detail(ui, origin + vec2(47.0, y) * s, &info.title, 182.0*s, theme::semibold(14.0*s), a(color::TEXT));
        y += 24.0;
    }
    if !location.is_empty() {
        draw_detail(ui, origin + vec2(15.0, y)*s, &location, 214.0*s, theme::regular(12.0*s), a(Color32::from_rgb(202,194,211)));
        y += 22.0;
    }
    if !hint.is_empty() {
        let ink = if !info.code.is_empty() { look.color } else { color::TEXT };
        draw_detail(ui, origin + vec2(15.0, y)*s, &hint, 214.0*s, theme::regular(13.0*s), a(ink));
    }
}

/// Стрелка к цели в выбранном стиле, от левого верхнего угла ui.
pub fn paint_arrow(ui: &mut egui::Ui, info: &ArrowInfo, angle: f64, look: &ArrowLook) {
    let o = ui.max_rect().min;
    let s = look.scale;
    let p = ui.painter();
    let a = |c: Color32| c.gamma_multiply(look.opacity);
    let size = look.size_for(info);
    let live = info.has_heading && !info.stale;
    let col = if live { look.color } else { color::TEXT_MUTED };
    let pointer_look = ArrowLook { color: col, ..*look };
    let no_target = !info.paused.is_empty() || info.angle.is_none();
    let note = if info.paused.is_empty() { crate::t!("Нет цели", "No target") } else { &info.paused };
    let dist = format!("{}{}", if info.stale { "≈ " } else { "" }, info.distance);
    let shadow_text = |at: Pos2, text: &str, font: egui::FontId| {
        for d in [vec2(1.5, 1.5), vec2(-1.0, 1.0), vec2(1.0, -1.0)] {
            p.text(at + d*s, egui::Align2::CENTER_CENTER, text, font.clone(), a(Color32::from_black_alpha(200)));
        }
        p.text(at, egui::Align2::CENTER_CENTER, text, font, a(color::TEXT));
    };
    if look.style == ArrowStyle::Chevron {
        if no_target {
            let text = theme::fit_text(ui, note, theme::semibold(13.0*s), size.x-4.0*s);
            shadow_text(o + size/2.0, &text, theme::semibold(13.0*s));
        } else {
            paint_pointer(p, o + vec2(size.x/2.0, 44.0*s), 80.0*s, angle, &pointer_look);
            let font = theme::shrink_font(ui, &dist, theme::semibold(20.0*s), size.x-4.0*s, 10.0*s);
            shadow_text(o + vec2(size.x/2.0, 100.0*s), &dist, font);
        }
        return;
    }
    let rect = egui::Rect::from_min_size(o, size).shrink(1.0);
    p.rect(rect, 14.0*s, a(Color32::from_rgb(25, 22, 33)),
           Stroke::new(1.0, a(Color32::from_white_alpha(48))), egui::StrokeKind::Inside);
    if no_target {
        let font = theme::regular(13.0*s);
        let line = theme::fit_text(ui, note, font.clone(), rect.width() - 18.0*s);
        p.text(rect.center(), egui::Align2::CENTER_CENTER, line, font, a(color::TEXT_MUTED));
    } else if size.x < 250.0*s {
        paint_pointer(p, o + vec2(30.0, 28.0)*s, 42.0*s, angle, &pointer_look);
        let f = theme::shrink_font(ui, &dist, theme::semibold(20.0*s), 105.0*s, 11.0*s);
        p.text(o + vec2(60.0, 28.0)*s, egui::Align2::LEFT_CENTER, dist, f, a(color::TEXT));
    } else {
        paint_details(ui, info, look, o);
        p.line_segment([o + vec2(238., 14.)*s, o + vec2(238., 80.)*s], Stroke::new(s, a(Color32::from_white_alpha(40))));
        paint_pointer(p, o + vec2(278.0, 35.0)*s, 46.0*s, angle, &pointer_look);
        let f = theme::shrink_font(ui, &dist, theme::semibold(15.0*s), 74.0*s, 9.0*s);
        p.text(o + vec2(278., 70.)*s, egui::Align2::CENTER_CENTER, dist, f, a(col));
    }
}

/// Карту, обод и указатель игрока уже выводит игра.
pub fn paint_minimap(ui: &mut egui::Ui, scene: &MinimapScene, px: f64, py: f64, heading: f64, k: f64, r: f32) {
    let c = ui.max_rect().center();
    let p = ui.painter();
    let (sn, cs) = (-heading).to_radians().sin_cos();
    let reach = r as f64 * k;
    // Пунктир лежит под всеми значками, включая попутные точки.
    let route = scene.target.filter(|_| scene.show_target_line).map(|_| p.add(Shape::Noop));
    let draw = |m: &Marker, target: bool, collected_pass: bool| {
        let (dx, dy) = (m.x - px, m.y - py);
        if !target && (dx.abs() > reach || dy.abs() > reach) {
            return;
        }
        let state = scene.state.get(&m.id).map(String::as_str).unwrap_or("remaining");
        let collected = state == "collected";
        if !target && collected != collected_pass {
            return;
        }
        let mut q = c + vec2(((dx * cs - dy * sn) / k) as f32, ((dx * sn + dy * cs) / k) as f32);
        let size = scene.style.size;
        let side = if collected { (13.0 * size).max(10.0) } else { (15.0 * size).max(12.0) };
        let radius = if scene.style.icons { side / 2.0 } else if collected { 3.4 * size } else { 4.2 * size };
        let halo = (radius + 2.0).max(8.0);
        // Не перекрываем деления компаса, в том числе при увеличенных значках.
        let extent = if target { halo + 1.3 } else { radius + 1.0 };
        let distance = q.distance(c);
        let mut end = q;
        if distance + extent > r {
            if !target || r <= extent + 8.0 {
                return;
            }
            let dir = (q - c).normalized();
            let tip = c + dir * (r - 1.);
            let base = tip - dir * 6.;
            let wing = dir.rot90() * 4.;
            p.add(Shape::convex_polygon(vec![tip, base + wing, base - wing], color::TARGET, Stroke::NONE));
            q = c + dir * (r - extent - 8.);
            end = base;
        }
        if target && distance > halo && let Some(index) = route {
            p.set(index, Shape::dashed_line(&[c, end], Stroke::new(2.2, color::TARGET), 6., 4.));
        }
        if scene.style.icons {
            super::map::paint_symbol(p, q, side, m, scene.style, state, false);
        } else {
            super::map::paint_dot(p, q, radius, m, scene.style, state);
        }
        if target {
            p.circle_stroke(q, halo, Stroke::new(2.0, color::TARGET));
        }
    };
    // Сначала взятые, чтобы их галочки не закрывали доступные точки.
    for collected in [true, false] {
        for m in scene.markers {
            if scene.target.is_none_or(|t| t.id != m.id) {
                draw(m, false, collected);
            }
        }
    }
    if let Some(t) = scene.target {
        draw(t, true, false);
    }
}

#[cfg(test)]
mod details_tests {
    use super::*;

    #[test]
    fn per_category_details_roundtrip_with_legacy_options() {
        let mut cfg = serde_json::json!({"smoothing": 0.4, "style": "full", "enabled": false});
        let mut look = ArrowLook::from_cfg(&cfg);
        let chest = ArrowInfo { angle: Some(42.), group: "chest".into(), title: "Chest".into(), ..Default::default() };
        let puzzle = ArrowInfo { angle: Some(42.), group: "puzzle".into(), title: "Puzzle".into(), ..Default::default() };
        look.details[0].enabled=false;
        look.details[0].number=true;
        look.chevron=true;
        look.write(&mut cfg);
        let read=ArrowLook::from_cfg(&cfg);
        assert!(read.chevron);
        assert!(read.fields(&chest).number);
        assert!(!read.fields(&puzzle).number);
        assert!(read.size_for(&chest).x < read.size_for(&puzzle).x);
        assert_eq!(cfg["smoothing"],0.4);
        assert_eq!(cfg["enabled"],false);
    }
}

#[cfg(test)]
mod minimap_tests {
    use super::*;

    fn rendered(markers: &[Marker], target: Option<&Marker>, heading: f64, k: f64) -> Vec<Shape> {
        styled(markers, target, heading, k, &HashMap::new(), "circles", true)
    }

    fn styled(markers: &[Marker], target: Option<&Marker>, heading: f64, k: f64, state: &HashMap<i64, String>, mode: &str, show_target_line: bool) -> Vec<Shape> {
        let ctx = egui::Context::default();
        let style = super::super::markerstyle::MarkerStyle::from_config(&serde_json::json!({"mode":mode}));
        let scene = MinimapScene {
            markers,
            state,
            target,
            show_target_line,
            style: &style,
        };
        let rect = egui::Rect::from_min_size(Pos2::ZERO, vec2(152., 152.));
        let input = egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            paint_minimap(&mut child, &scene, 1000., 1000., heading, k, 74.);
        });
        out.textures_delta.clear();
        out.shapes
            .into_iter()
            .map(|v| v.shape)
            .filter(|s| !matches!(s, Shape::Noop))
            .collect()
    }

    #[test]
    fn route_only_to_current_target_without_background_or_border() {
        let outside = Marker::simple(1, 1400., 1000., 1, "surface", "verified", "");
        assert!(rendered(&[outside], None, 30., 1.).is_empty());
        let here = Marker::simple(2, 1020., 1000., 1, "surface", "verified", "");
        let shapes = rendered(std::slice::from_ref(&here), Some(&here), 0., 1.);
        assert_eq!(shapes.len(), 3, "Пунктир, цель и её выделение");
        assert!(matches!(&shapes[0], Shape::Vec(dashes) if dashes.len() == 2
            && matches!(&dashes[0], Shape::LineSegment { points, stroke }
                if *points == [pos2(76., 76.), pos2(82., 76.)] && stroke.color == color::TARGET)));
        assert!(
            shapes[1..]
                .iter()
                .all(|s| matches!(s,Shape::Circle(c) if c.center.distance(pos2(96.,76.))<0.1 && c.radius<13.))
        );
        assert_eq!(rendered(&[], Some(&here), 0., 1.).len(), 3);
        assert_eq!(rendered(std::slice::from_ref(&here), None, 0., 1.).len(), 1);
        let reached = Marker::simple(4, 1000., 1000., 1, "surface", "verified", "");
        assert_eq!(rendered(&[], Some(&reached), 0., 1.).len(), 2);
        let edge = Marker::simple(3, 1072., 1000., 1, "surface", "verified", "");
        assert!(rendered(&[edge], None, 0., 1.).is_empty());
    }

    #[test]
    fn nearby_points_after_sixty_stops_keep_state_and_order() {
        let mut points: Vec<_> = (1..=60).map(|id| Marker::simple(id, 1300., 1000., 2, "surface", "verified", "")).collect();
        points.push(Marker::simple(61, 1010., 1000., 2, "surface", "verified", ""));
        points.push(Marker::simple(62, 1010., 1000., 5, "surface", "verified", ""));
        let state = HashMap::from([(61, "review".into()), (62, "collected".into())]);
        let dots = styled(&points, None, 0., 1., &state, "circles", true);
        assert_eq!(dots.len(), 2);
        assert!(matches!(&dots[1], Shape::Circle(c) if c.fill == color::REVIEW));
        let icons = styled(&points, Some(&points[0]), 0., 1., &state, "icons", true);
        assert!(icons.iter().any(|s| matches!(s, Shape::Path(p) if p.fill == color::TARGET)));
        assert!(icons.iter().any(|s| matches!(s, Shape::Circle(c) if c.center == pos2(86., 76.))));
    }

    #[test]
    fn hiding_line_preserves_markers_target_ring_and_edge_pointer() {
        let other = Marker::simple(1, 980., 1010., 5, "surface", "verified", "");
        for mode in ["icons", "circles"] {
            for distance in [30., 120.] {
                let target = Marker::simple(2, 1000. + distance, 1000., 2, "surface", "verified", "");
                let paint = |line| styled(std::slice::from_ref(&other), Some(&target), 45., 1., &HashMap::new(), mode, line);
                let shown = paint(true);
                let hidden = paint(false);
                assert!(matches!(&shown[0], Shape::Vec(dashes) if !dashes.is_empty()));
                assert_eq!(&shown[1..], hidden.as_slice(), "Должен исчезать только пунктир");
                assert!(hidden.iter().any(|s| matches!(s, Shape::Circle(c) if c.stroke.color == color::TARGET)));
            }
        }
    }

    #[test]
    fn distant_target_tracks_heading_inside_compass() {
        for distance in [25., 55., 72.] {
            let target = Marker::simple(1, 1000. + distance, 1000., 1, "surface", "verified", "");
            for (heading, dir) in [(0., vec2(1., 0.)), (90., vec2(0., -1.))] {
                let shapes = rendered(std::slice::from_ref(&target), Some(&target), heading, 0.364);
                assert_eq!(shapes.len(), 4, "Пунктир, значок, выделение и указатель");
                let center = pos2(76., 76.);
                assert!(matches!(&shapes[0], Shape::Vec(dashes) if dashes.len() == 7
                    && matches!(&dashes[0], Shape::LineSegment { points, .. }
                        if points[0] == center && points[1].distance(center + dir * 6.) < 0.01)));
                assert!(shapes.iter().any(|s| matches!(s, Shape::Path(path)
                    if path.points.iter().all(|q| q.distance(center) <= 74.)
                    && path.points.contains(&(center + dir * 73.))
                    && path.points.contains(&(center + dir * 67. + dir.rot90() * 4.)))));
            }
        }
    }

    #[test]
    fn constant_turn_stops_or_reverses_without_drift() {
        let mut h = MarkerHeading::default();
        for (t, a) in [(0., 348.), (0.04, 358.), (0.08, 8.)] {
            h.measure(a, t);
        }
        assert!((h.angle(0.096) - 12.).abs() < 0.01);
        assert!((h.angle(0.30) - 8.).abs() < 0.01);
        h.measure(8., 0.12);
        assert_eq!(h.angle(0.14), 8.);
        h.measure(356., 0.16);
        assert_eq!(h.angle(0.17), 356.);
        h.measure(344., 0.20);
        assert!((h.angle(0.22) - 338.).abs() < 0.01);
        h.measure(357., 0.24);
        assert_eq!(h.angle(0.26), 357.);
        h.measure(10., 0.81);
        assert_eq!(h.angle(0.82), 10.);
    }

    #[test]
    fn minimap_redraws_after_loading_only_with_matching_scene() {
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        let mut overlays = Overlays::default();
        // Не ищем и не меняем настоящие окна Windows.
        overlays.protected.push(MM_TITLE);
        let feed = overlays.feed();
        let game = GameWindow { hwnd: 0, x: 0, y: 0, w: 1920, h: 1080 };
        let mut pose = crate::navigation::PlayerPose::at(1000., 1000.);
        pose.heading = Some(0.);
        pose.minimap_zoom = MAP_PER_PX / 0.364;
        let mut frame = |floor, zoom, x| {
            let scene = SceneData {
                floor, minimap_zoom: zoom, show_target_line: true, circle: (190., 142., 74.),
                markers: Arc::new(vec![Marker::simple(1, x, 1000., 2, "surface", "verified", "")]),
                state: Arc::default(), target: None,
                style: super::super::markerstyle::MarkerStyle::from_config(&serde_json::json!({"mode":"circles"})),
            };
            let mut scene = Some(scene);
            let mut root = ctx.run_ui(Default::default(), |ui| overlays.show(ui.ctx(), Some(&game), None, scene.take()));
            root.textures_delta.clear();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(152., 152.))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| draw_minimap(ui, &overlays.stage));
            out.textures_delta.clear();
            out.shapes.into_iter()
                .filter_map(|s| match s.shape { Shape::Circle(c) => Some(c.center), _ => None }).collect::<Vec<_>>()
        };
        let zoom = pose.minimap_zoom;
        feed.pose(&ctx, &pose, Instant::now());
        assert_eq!(frame(None, zoom, 1000.).len(), 1);
        feed.hide_minimap(&ctx);
        assert!(frame(None, zoom, 1000.).is_empty());
        feed.heading(&ctx, 90., Instant::now());
        assert!(frame(None, zoom, 1000.).is_empty());
        pose.x = 2000.;
        feed.pose(&ctx, &pose, Instant::now());
        assert!(frame(Some(0), zoom, 2007.28).is_empty());
        assert!(frame(None, zoom * 2., 2007.28).is_empty());
        let restored = frame(None, zoom, 2007.28);
        assert_eq!(restored.len(), 1);
        assert!(restored[0].distance(pos2(96., 76.)) < 0.1);
    }

    #[test]
    fn no_old_markers_during_map_loading_or_reacquisition() {
        let ctx = egui::Context::default();
        let overlays = Overlays::default();
        let feed = overlays.feed();
        let t = lock(&overlays.stage).epoch;
        let mut pose = crate::navigation::PlayerPose::at(3178.4, 2460.1);
        pose.floor = Some(0);
        pose.minimap_zoom = MAP_PER_PX / 0.364;
        pose.heading = Some(276.5);
        feed.pose(&ctx, &pose, t);
        assert!(lock(&overlays.stage).mm.ready(t));
        assert!(!lock(&overlays.stage).mm.ready(t + Duration::from_secs(3)));
        feed.hide_minimap(&ctx);
        let after = t + Duration::from_millis(500);
        feed.heading(&ctx, 121., after);
        assert!(!lock(&overlays.stage).mm.ready(after), "Одного компаса после M мало");
        pose.floor = None;
        pose.minimap_zoom = 1.;
        pose.x = 4210.9;
        pose.y = 2204.4;
        pose.heading = Some(121.);
        feed.pose(&ctx, &pose, after);
        let mut stage = lock(&overlays.stage);
        assert!(stage.mm.ready(after));
        assert_eq!(stage.marker_pose(0.51), (4210.9, 2204.4, 121.));
        drop(stage);
        feed.hide_minimap(&ctx);
        pose.x += 65.;
        pose.heading = Some(297.);
        feed.pose(&ctx, &pose, t + Duration::from_secs(1));
        assert_eq!(lock(&overlays.stage).marker_pose(1.01), (pose.x, pose.y, 297.));
    }

    #[test]
    fn sharp_camera_turns_keep_marker_on_the_compass() {
        let ctx = egui::Context::default();
        let overlay = Overlays::default();
        let feed = overlay.feed();
        let epoch = lock(&overlay.stage).epoch;
        let mut player = crate::navigation::PlayerPose::at(1000., 1000.);
        player.source = "minimap".into();
        player.heading = Some(0.);
        feed.pose(&ctx, &player, epoch);
        lock(&overlay.stage).advance(0.);
        for (i, angle) in [115., 285., 355., 5., 200., 200.].into_iter().enumerate() {
            let time = (i + 1) as f64 * 0.04;
            feed.heading(&ctx, angle, epoch + Duration::from_secs_f64(time));
            let (_, _, h) = lock(&overlay.stage).marker_pose(time + 0.008);
            assert!(shortest_turn(h, angle).abs() < 1., "Поворот {angle}, на мини-карте {h}");
            for k in [MAP_PER_PX as f64, 0.364] {
                let north = Marker::simple(1, 1000., 1000. - 32. * k, 1, "surface", "verified", "");
                let shapes = rendered(&[north], None, h, k);
                let (s, c) = angle.to_radians().sin_cos();
                let expected = pos2(76. - 32. * s as f32, 76. - 32. * c as f32);
                assert_eq!(shapes.len(), 1);
                assert!(
                    matches!(&shapes[0],Shape::Circle(p) if p.center.distance(expected)<0.6),
                    "Угол {angle}, k={k}"
                );
            }
        }
    }
}
