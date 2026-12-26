//! Короткие анимации главного окна: плавные числа, сдвиг выделения, отклик на нажатие.
//!
//! Правила: длительность 0,08–0,25 с, конечное состояние доступно сразу (анимация ничего не ждёт), первый показ —
//! без движения. Выключаются целиком: настройка `interface.animations`, а если её нет — «Эффекты анимации» Windows.
//! Перерисовка запрашивается только на время движения, поэтому в покое окно ничего не стоит.
//! В окнах поверх игры не используются.

use std::hash::Hash;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Color32, Context, FontId, Id, Pos2, Rect, Response, vec2};

static ON: AtomicBool = AtomicBool::new(true);

/// Нажатие кнопки.
pub const PRESS: f32 = 0.08;
/// Наведение, переезд выделения.
pub const FAST: f32 = 0.16;
/// Числа, полоски, смена карточки, полёт карты.
pub const SLOW: f32 = 0.24;

pub fn set_enabled(ctx: &Context, on: bool) {
    ON.store(on, Ordering::Relaxed);
    let time = if on { 0.1 } else { 0.0 };
    ctx.all_styles_mut(|s| s.animation_time = time);
}

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Быстрое начало, мягкая остановка.
pub fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Доля пройденного времени 0…1 (при нулевой длительности — сразу 1).
pub fn phase(now: f64, start: f64, dur: f32) -> f32 {
    if dur <= 0.0 { 1.0 } else { (((now - start) / dur as f64) as f32).clamp(0.0, 1.0) }
}

/// Переход числа: откуда, куда и когда начался.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tween {
    pub from: f32,
    pub to: f32,
    pub start: f64,
}

impl Tween {
    pub fn rest(v: f32) -> Tween {
        Tween { from: v, to: v, start: f64::NEG_INFINITY }
    }

    pub fn at(&self, now: f64, dur: f32) -> f32 {
        self.from + (self.to - self.from) * ease(phase(now, self.start, dur))
    }

    /// Новая цель: движение продолжается с того места, где значение сейчас.
    pub fn retarget(&mut self, to: f32, now: f64, dur: f32) {
        if self.to != to {
            *self = Tween { from: self.at(now, dur), to, start: now };
        }
    }
}

fn now(ctx: &Context) -> f64 {
    ctx.input(|i| i.time)
}

/// Значение, которое плавно догоняет `target`.
pub fn value(ctx: &Context, id: Id, target: f32, dur: f32) -> f32 {
    if !enabled() {
        ctx.data_mut(|d| d.insert_temp(id, Tween::rest(target)));
        return target;
    }
    let now = now(ctx);
    let mut tw = ctx.data(|d| d.get_temp::<Tween>(id)).unwrap_or(Tween::rest(target));
    tw.retarget(target, now, dur);
    ctx.data_mut(|d| d.insert_temp(id, tw));
    if phase(now, tw.start, dur) < 1.0 {
        ctx.request_repaint();
    }
    tw.at(now, dur)
}

/// Сколько прошло после смены `key`: 0 — только что сменился, 1 — в покое. Возвращает и прежний ключ.
pub fn since_change<K: Clone + PartialEq + Send + Sync + 'static>(ctx: &Context, id: Id, key: K, dur: f32) -> (f32, K) {
    let now = now(ctx);
    let (cur, prev, start) = ctx.data(|d| d.get_temp::<(K, K, f64)>(id)).unwrap_or((key.clone(), key.clone(), f64::NEG_INFINITY));
    let st = if cur == key { (cur, prev, start) } else { (key, cur, now) };
    let t = if enabled() { phase(now, st.2, dur) } else { 1.0 };
    let prev = st.1.clone();
    ctx.data_mut(|d| d.insert_temp(id, st));
    if t < 1.0 {
        ctx.request_repaint();
    }
    (t, prev)
}

/// Всплеск 0 → 1 → 0 за время перехода.
pub fn bump(t: f32) -> f32 {
    (t.clamp(0.0, 1.0) * std::f32::consts::PI).sin()
}

/// Наведение 0…1.
pub fn hover(ctx: &Context, resp: &Response, on: bool) -> f32 {
    ctx.animate_bool_with_time(resp.id.with("hover"), on, if enabled() { FAST } else { 0.0 })
}

/// Прямоугольник кнопки: пока её держат нажатой, он чуть меньше. Область нажатия не меняется.
pub fn pressed(ctx: &Context, resp: &Response, rect: Rect) -> Rect {
    let t = ctx.animate_bool_with_time(resp.id.with("press"), enabled() && resp.is_pointer_button_down_on(), if enabled() { PRESS } else { 0.0 });
    rect.shrink2(vec2((rect.width() * 0.02).min(3.0), 1.5) * t)
}

/// Число по центру `center`: при смене старое уезжает, новое встаёт на его место (больше — снизу, меньше — сверху).
pub fn rolling_number(ui: &egui::Ui, salt: impl Hash + std::fmt::Debug, center: Pos2, n: usize, font: FontId, color: Color32) {
    let (t, prev) = since_change(ui.ctx(), ui.scope_id().with(salt), n, SLOW);
    let k = ease(t);
    let h = font.size * 1.2;
    let dir = if n >= prev { 1.0 } else { -1.0 };
    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(Rect::from_center_size(center, vec2(400.0, h))));
    if k < 1.0 {
        p.text(center - vec2(0.0, dir * h * k), egui::Align2::CENTER_CENTER, prev.to_string(), font.clone(), color.gamma_multiply(1.0 - k));
    }
    p.text(center + vec2(0.0, dir * h * (1.0 - k)), egui::Align2::CENTER_CENTER, n.to_string(), font, color.gamma_multiply(k.max(0.05)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tween_reaches_target_and_continues_from_current_value() {
        let mut t = Tween::rest(0.0);
        assert_eq!(t.at(5.0, 0.2), 0.0);
        t.retarget(10.0, 5.0, 0.2);
        assert_eq!(t.at(5.0, 0.2), 0.0);
        assert_eq!(t.at(5.2, 0.2), 10.0);
        // прервали на полпути — без скачка
        let mid = t.at(5.1, 0.2);
        assert!(mid > 5.0 && mid < 10.0);
        t.retarget(0.0, 5.1, 0.2);
        assert!((t.at(5.1, 0.2) - mid).abs() < 1e-4);
        assert_eq!(t.at(9.0, 0.2), 0.0);
    }

    /// В окне: первый показ без движения, смена значения идёт плавно и заканчивается, дальше перерисовки не нужны.
    #[test]
    fn value_settles_and_stops_repainting() {
        let ctx = Context::default();
        let id = Id::unique("anim-test");
        let frame = |time: f64, target: f32| {
            let mut got = 0.0;
            let mut out = ctx.run_ui(egui::RawInput { time: Some(time), ..Default::default() }, |ui| got = value(ui.ctx(), id, target, SLOW));
            // Тест выполняет кадр без рендерера, поэтому отбрасываем обновления текстур.
            out.textures_delta.clear();
            (got, out.viewport_output[&egui::ViewportId::ROOT].repaint_delay.is_zero())
        };
        for i in 0..5 {
            frame(i as f64 * 0.01, 0.2);
        }
        assert_eq!(frame(1.0, 0.2), (0.2, false));
        assert_eq!(frame(2.0, 0.8), (0.2, true));
        let (mid, busy) = frame(2.1, 0.8);
        assert!(mid > 0.2 && mid < 0.8 && busy);
        frame(2.5, 0.8);
        frame(2.6, 0.8);
        assert_eq!(frame(2.7, 0.8), (0.8, false));
    }

    #[test]
    fn zero_duration_is_instant() {
        let mut t = Tween::rest(1.0);
        t.retarget(2.0, 3.0, 0.0);
        assert_eq!(t.at(3.0, 0.0), 2.0);
    }
}
