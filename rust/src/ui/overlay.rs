//! Наложения поверх игры (как overlay.py и minimap_overlay.py):
//! - «стрелка»: таблетка с шевроном к цели, расстоянием, названием и кодом сейфа;
//! - «мини-карта»: круг ровно над мини-картой игры, повёрнутый как камера, — полупрозрачная карта,
//!   точки маршрута, цель и линия к ней; цель за краем — стрелка на ободе.
//! Оба окна прозрачны для мыши, не берут фокус и сами не попадают в захват экрана.
//! Показываются только после «Старт» и пока игра в фокусе.
//!
//! Окна рисуются сами по себе (deferred viewport): главное окно лишь кладёт в `Stage`, что показывать, а замеры
//! позиции и курса приходят туда прямо из потока чтения экрана. Поэтому 60 кадров в секунду при повороте не
//! заставляют перерисовывать всё главное окно.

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

/// Внешний вид и место стрелки (раздел «overlay» настроек).
#[derive(Clone, Copy, Debug)]
pub struct ArrowLook {
    pub style: ArrowStyle,
    pub color: Color32,
    pub scale: f32,
    pub opacity: f32,
    /// центр стрелки в долях окна игры (0..1)
    pub pos: (f32, f32),
}

pub const ARROW_DEFAULT_COLOR: Color32 = color::TARGET;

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
        ArrowLook { style, color, scale, opacity, pos: (pos.0.clamp(0.0, 1.0), pos.1.clamp(0.0, 1.0)) }
    }

    pub fn write(&self, cfg: &mut serde_json::Value) {
        cfg["style"] = serde_json::json!(self.style.key());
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
    pub badge: String,
    pub code: String,
    pub paused: String,
}

/// Как часто перерисовывать наложения: быстрый поворот или полёт, спокойный шаг; стоя — только по новому замеру.
const FRAME_FAST: Duration = Duration::from_millis(16);
const FRAME_SLOW: Duration = Duration::from_millis(33);
/// Скорость картинки (пикселей мини-карты в секунду), с которой нужны частые кадры.
const FAST_PX: f64 = 40.0;

/// Где игрок и куда смотрит — с предсказанием между замерами (см. track).
struct Smooth {
    x: Track,
    y: Track,
    heading: Track,
    fix_at: Option<Instant>,
}

impl Default for Smooth {
    fn default() -> Self {
        Smooth { x: Track::position(), y: Track::position(), heading: Track::heading(), fix_at: None }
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
    /// Привязка по улицам; `captured` — когда снят кадр мини-карты.
    pub fn pose(&self, ctx: &egui::Context, x: f64, y: f64, heading: Option<f64>, captured: Instant) {
        let mut g = lock(&self.0);
        let at = g.secs(captured);
        g.mm.x.measure(x, at);
        g.mm.y.measure(y, at);
        g.mm.fix_at = Some(Instant::now());
        if let Some(h) = heading {
            g.mm.heading.measure(h, at);
        }
        self.wake(ctx, g);
    }

    /// Курс по кольцу компаса — приходит каждый кадр.
    pub fn heading(&self, ctx: &egui::Context, h: f64, captured: Instant) {
        let mut g = lock(&self.0);
        let at = g.secs(captured);
        g.mm.heading.measure(h, at);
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
        let stage = Stage { epoch: now, mm: Smooth::default(), bearing: None, arrow_angle: 0.0, arrow_drawn: now, arrow: None, map: None, asleep: [false; 2] };
        Overlays { stage: Arc::new(Mutex::new(stage)), protected: vec![], arrow_at: None, mm_at: None, hwnds: vec![], arrow_applied: None }
    }
}

/// То же, что MinimapScene, но во владении: живёт между кадрами главного окна.
pub struct SceneData {
    pub markers: Arc<Vec<Marker>>,
    pub collected: Arc<Vec<Marker>>,
    pub target: Option<Marker>,
    pub show_codes: bool,
    pub map_tex: Option<egui::TextureId>,
    pub map_size: (f64, f64),
    pub map_opacity: f32,
    pub circle: (f64, f64, f64),
    pub style: super::markerstyle::MarkerStyle,
}

impl SceneData {
    fn view(&self) -> MinimapScene<'_> {
        MinimapScene { markers: &self.markers, collected: &self.collected, target: self.target.as_ref(), show_codes: self.show_codes, map_tex: self.map_tex,
                       map_size: self.map_size, map_opacity: self.map_opacity, circle: self.circle, style: &self.style }
    }
}

/// Данные для круга над мини-картой.
pub struct MinimapScene<'a> {
    pub markers: &'a [Marker],
    /// уже взятые точки (пусто, если «Показывать взятые» выключено) — рисуются бледно
    pub collected: &'a [Marker],
    pub target: Option<&'a Marker>,
    pub show_codes: bool,
    pub map_tex: Option<egui::TextureId>,
    /// размер карты (ед. карты), на которую натянута подложка map_tex
    pub map_size: (f64, f64),
    pub map_opacity: f32,
    /// центр и радиус круга мини-карты в пикселях окна игры при 1920×1080
    pub circle: (f64, f64, f64),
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
            let look = ArrowLook::from_cfg(cfg);
            let sz = look.size() * ppp;
            let gx = game.x as f32 + game.w as f32 * look.pos.0 - sz.x / 2.0;
            let gy = game.y as f32 + game.h as f32 * look.pos.1 - sz.y / 2.0;
            // целиком внутри окна игры
            let x = gx.clamp(game.x as f32, (game.x + game.w) as f32 - sz.x);
            let y = gy.clamp(game.y as f32, (game.y + game.h) as f32 - sz.y);
            self.arrow_at = Some(egui::Rect::from_min_size(pos2(x / ppp, y / ppp), look.size()));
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
            let k = MAP_PER_PX as f64 / scale as f64; // ед. карты на экранный пиксель
            MapShow { scene, k: k * ppp as f64, r: radius / ppp }
        });
        let (arrow_on, map_on, repaint) = {
            let mut g = lock(&self.stage);
            let ready = g.mm.x.ready() && g.mm.heading.ready();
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
    let (x, y, h) = g.advance(now);
    let ready = g.mm.x.ready() && g.mm.heading.ready();
    let stale = g.mm.fix_at.is_none_or(|t| t.elapsed().as_secs_f64() > 2.0);
    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
        if let Some(m) = g.map.as_ref().filter(|_| ready) {
            paint_minimap(ui, &m.scene.view(), x, y, h, m.k, m.r, stale);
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

/// Стрелка к цели в выбранном стиле; рисуется от левого верхнего угла `ui`, размер — `look.size()`.
pub fn paint_arrow(ui: &mut egui::Ui, info: &ArrowInfo, angle: f64, look: &ArrowLook) {
    let o = ui.max_rect().min;
    let s = look.scale;
    let p = ui.painter();
    let a = |c: Color32| c.gamma_multiply(look.opacity);
    let size = look.size();
    let live = info.has_heading && !info.stale;
    let col = if live { look.color } else { color::TEXT_MUTED };
    let no_target = !info.paused.is_empty() || info.angle.is_none();
    let note = if info.paused.is_empty() { crate::t!("Нет цели", "No target").to_string() } else { info.paused.clone() };
    let dist = format!("{}{}", if info.stale { "≈ " } else { "" }, info.distance);
    // шеврон с тёмной обводкой: центр, радиус
    let chevron = |c: Pos2, rr: f32, fill: Color32, outline: f32| {
        let (sn, cs) = (angle as f32).to_radians().sin_cos();
        let rot = |x: f32, y: f32| c + vec2(x * cs - y * sn, x * sn + y * cs);
        let pts = vec![rot(0.0, -rr), rot(rr * 0.66, rr * 0.62), rot(0.0, rr * 0.26), rot(-rr * 0.66, rr * 0.62)];
        // невыпуклый шеврон — двумя треугольниками
        p.add(Shape::convex_polygon(vec![pts[0], pts[1], pts[2]], fill, Stroke::NONE));
        p.add(Shape::convex_polygon(vec![pts[0], pts[2], pts[3]], fill, Stroke::NONE));
        p.add(Shape::closed_line(pts, Stroke::new(outline, a(Color32::from_black_alpha(190)))));
    };
    match look.style {
        ArrowStyle::Full | ArrowStyle::Compact => {
            let rect = egui::Rect::from_min_size(o, size).shrink(1.0);
            let h = size.y;
            p.rect(rect, egui::CornerRadius::same((h / 2.0).min(127.0) as u8), a(color::HEADER.gamma_multiply(0.88)),
                   Stroke::new(1.0, a(look.color.gamma_multiply(0.5))), egui::StrokeKind::Inside);
            if no_target {
                p.text(rect.center(), egui::Align2::CENTER_CENTER, note, theme::regular(13.0 * s), a(color::TEXT_MUTED));
                return;
            }
            let c = o + vec2(h / 2.0, h / 2.0);
            let rr = h / 2.0 - 8.0 * s;
            p.circle_filled(c, rr, a(col.gamma_multiply(0.16)));
            chevron(c, rr - 4.0 * s, a(col), 1.2 * s);
            let x0 = h + 2.0 * s;
            if look.style == ArrowStyle::Compact {
                p.text(o + vec2(x0, h / 2.0), egui::Align2::LEFT_CENTER, dist, theme::semibold(21.0 * s), a(color::TEXT));
                return;
            }
            let right = size.x - 16.0 * s;
            p.text(o + vec2(x0, 21.0 * s), egui::Align2::LEFT_CENTER, dist, theme::semibold(22.0 * s), a(color::TEXT));
            if !info.code.is_empty() {
                let g = p.layout_no_wrap(info.code.clone(), egui::FontId::monospace(14.0 * s), look.color);
                let cw = g.size().x + 14.0 * s;
                let chip = egui::Rect::from_min_size(o + vec2(right - cw, 11.0 * s), vec2(cw, 20.0 * s));
                p.rect_filled(chip, 7.0 * s, a(look.color.gamma_multiply(0.2)));
                p.galley(chip.center() - g.size() / 2.0, g, a(look.color));
            }
            let line = if info.badge.is_empty() { info.title.clone() } else { format!("{}  ·  {}", info.badge, info.title) };
            let fnt = theme::semibold(12.0 * s);
            let line = theme::fit_text(ui, &line, fnt.clone(), right - x0);
            p.text(o + vec2(x0, 45.0 * s), egui::Align2::LEFT_CENTER, line, fnt, a(if info.stale { color::TEXT_MUTED } else { look.color }));
        }
        ArrowStyle::Chevron => {
            let c = o + vec2(size.x / 2.0, 44.0 * s);
            // текст с тенью — читается на любом фоне
            let shadow_text = |at: Pos2, t: &str, f: egui::FontId, ink: Color32| {
                for d in [vec2(1.5, 1.5), vec2(-1.0, 1.0), vec2(1.0, -1.0)] {
                    p.text(at + d * s, egui::Align2::CENTER_CENTER, t, f.clone(), a(Color32::from_black_alpha(200)));
                }
                p.text(at, egui::Align2::CENTER_CENTER, t, f, a(ink));
            };
            if no_target {
                shadow_text(o + size / 2.0, &note, theme::semibold(13.0 * s), color::TEXT_MUTED);
                return;
            }
            chevron(c, 38.0 * s, a(col), 2.4 * s);
            shadow_text(o + vec2(size.x / 2.0, 100.0 * s), &dist, theme::semibold(20.0 * s), color::TEXT);
        }
    }
}

pub fn paint_minimap(ui: &mut egui::Ui, scene: &MinimapScene, px: f64, py: f64, heading: f64, k: f64, r: f32, stale: bool) {
    let c = ui.max_rect().center();
    let p = ui.painter();
    let (sn, cs) = (-heading).to_radians().sin_cos();
    // экран → карта и обратно (карта повёрнута на −курс, масштаб 1/k)
    let to_screen = |mx: f64, my: f64| -> Pos2 {
        let (dx, dy) = ((mx - px) / k, (my - py) / k);
        c + vec2((dx * cs - dy * sn) as f32, (dx * sn + dy * cs) as f32)
    };
    let to_map = |q: Pos2| -> (f64, f64) {
        let (dx, dy) = ((q.x - c.x) as f64, (q.y - c.y) as f64);
        // обратный поворот
        (px + (dx * cs + dy * sn) * k, py + (-dx * sn + dy * cs) * k)
    };
    // подложка: веер треугольников по кругу — заодно и обрезка по кругу
    if let (Some(tex), true) = (scene.map_tex, scene.map_opacity > 0.0) {
        let tint = Color32::WHITE.gamma_multiply(scene.map_opacity * if stale { 0.4 } else { 1.0 });
        let mut mesh = egui::Mesh::with_texture(tex);
        let n = 72;
        let uv = |q: Pos2| {
            let (mx, my) = to_map(q);
            pos2((mx / scene.map_size.0) as f32, (my / scene.map_size.1) as f32)
        };
        mesh.colored_vertex(c, tint);
        mesh.vertices[0].uv = uv(c);
        for i in 0..=n {
            let t = i as f32 / n as f32 * std::f32::consts::TAU;
            let q = c + vec2(t.cos(), t.sin()) * r;
            mesh.vertices.push(egui::epaint::Vertex { pos: q, uv: uv(q), color: tint });
            if i > 0 {
                mesh.add_triangle(0, i as u32, i as u32 + 1);
            }
        }
        p.add(Shape::mesh(mesh));
    }
    let reach = r as f64 * k * 1.05;
    let faded = super::markerstyle::dim_for("collected", false);
    for m in scene.collected {
        if (m.x - px).abs() > reach || (m.y - py).abs() > reach {
            continue;
        }
        let q = to_screen(m.x, m.y);
        if q.distance(c) > r - 3.0 {
            continue;
        }
        let col = scene.style.color(&glossary::group_of(m.type_id));
        if scene.style.icons {
            let side = (13.0 * scene.style.size).max(10.0);
            super::markerstyle::draw_icon_dim(p, q, side, m.type_id, col, None, faded);
        } else {
            p.circle(q, 3.4 * scene.style.size, super::markerstyle::dim(col, faded), Stroke::new(1.2, Color32::from_black_alpha(200)));
        }
    }
    for m in scene.markers {
        if (m.x - px).abs() > reach || (m.y - py).abs() > reach {
            continue;
        }
        let q = to_screen(m.x, m.y);
        if q.distance(c) > r - 3.0 {
            continue;
        }
        let col = scene.style.color(&glossary::group_of(m.type_id));
        let off = if scene.style.icons {
            let side = (15.0 * scene.style.size).max(12.0);
            super::markerstyle::draw_icon(p, q, side, m.type_id, col, None);
            side / 2.0 + 2.0
        } else {
            let rr = 4.2 * scene.style.size;
            p.circle(q, rr, col, Stroke::new(1.5, Color32::from_black_alpha(220)));
            rr + 2.0
        };
        if scene.show_codes {
            if let Some(code) = &m.code {
                p.text(q + vec2(off, -off + 1.0), egui::Align2::LEFT_BOTTOM, code, theme::semibold(10.0), color::TARGET);
            }
        }
    }
    if let Some(t) = scene.target {
        let q = to_screen(t.x, t.y);
        let d = q.distance(c);
        if d <= r - 8.0 {
            p.add(Shape::dashed_line(&[c, q], Stroke::new(2.2, color::TARGET), 6.0, 4.0));
            p.circle_stroke(q, 9.0, Stroke::new(2.6, color::TARGET));
        } else {
            let u = (q - c) / d;
            let edge = c + u * (r - 10.0);
            p.add(Shape::dashed_line(&[c, edge], Stroke::new(2.2, color::TARGET), 6.0, 4.0));
            let ang = u.x.atan2(-u.y);
            let (s2, c2) = ang.sin_cos();
            let rot = |x: f32, y: f32| edge + vec2(x * c2 - y * s2, x * s2 + y * c2);
            p.add(Shape::convex_polygon(vec![rot(0.0, -9.0), rot(7.0, 5.0), rot(-7.0, 5.0)], color::TARGET,
                                        Stroke::new(1.5, Color32::from_black_alpha(220))));
        }
    }
    p.circle_stroke(c, r - 1.0, Stroke::new(2.0, Color32::from_rgba_unmultiplied(212, 178, 106, if stale { 60 } else { 140 })));
}
