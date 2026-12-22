//! Плавное слежение за курсом камеры и позицией между замерами.
//!
//! Замер приходит 20–50 раз в секунду и всегда чуть устаревший: кадр снят раньше, чем посчитан. Простое
//! сглаживание «догнать последний замер» поэтому вечно отстаёт. Здесь по замерам и времени их СЪЁМКИ ведётся
//! скорость (альфа-бета фильтр), а картинка тянется к предсказанному положению как груз на пружине с
//! критическим затуханием: её собственная скорость меняется без скачков, поэтому разброс замеров не виден как
//! рывки. Отставание пружины восполняет упреждение, ограниченное `lead` — чтобы не улетать при остановке.
//!
//! Время — в секундах от любого общего начала, чтобы всё проверялось без часов.

use crate::navigation::shortest_turn;

#[derive(Clone, Copy, Debug)]
pub struct Tuning {
    /// доля поправки к значению по новому замеру
    pub alpha: f64,
    /// доля поправки к скорости
    pub beta: f64,
    /// насколько вперёд предсказывать, с
    pub lead: f64,
    /// жёсткость пружины, 1/с: больше — точнее, меньше — плавнее
    pub omega: f64,
    /// какую долю отставания пружины восполнять упреждением
    pub comp: f64,
    /// скорость меньше этой — шум, а не движение
    pub dead: f64,
    /// скачок больше этого (плюс `max_speed` за время между замерами) — новое место, а не движение
    pub jump: f64,
    pub max_speed: f64,
}

/// Курс, градусы. Подобрано на модели поворотов мышью при 25 замерах в секунду: и точнее «догнать последний замер»,
/// и вчетверо меньше рывков (тест `heading_is_smoother_and_closer_than_plain_smoothing`).
pub const HEADING: Tuning = Tuning { alpha: 0.85, beta: 0.7, lead: 0.12, omega: 34.0, comp: 0.6, dead: 4.0, jump: 40.0, max_speed: 1500.0 };
/// Позиция, ед. карты: замеры реже и шумнее, поэтому поправки мягче.
pub const POSITION: Tuning = Tuning { alpha: 0.45, beta: 0.1, lead: 0.25, omega: 16.0, comp: 0.7, dead: 4.0, jump: 25.0, max_speed: 900.0 };

/// Задержка самого показа: кадр появится на экране не сразу.
const SHOW_DELAY: f64 = 0.008;
/// Шаг расчёта пружины.
const STEP: f64 = 0.004;

/// Пауза между замерами, после которой скорость неизвестна.
const GAP: f64 = 0.6;

#[derive(Clone, Copy, Debug)]
pub struct Track {
    k: Tuning,
    angle: bool,
    /// значение и скорость на момент `at` последнего замера
    x: f64,
    v: f64,
    at: Option<f64>,
    /// что сейчас на экране, с какой скоростью движется и когда посчитано
    shown: f64,
    vel: f64,
    drawn: Option<f64>,
}

impl Track {
    pub fn heading() -> Track {
        Track { k: HEADING, angle: true, x: 0.0, v: 0.0, at: None, shown: 0.0, vel: 0.0, drawn: None }
    }

    pub fn position() -> Track {
        Track { k: POSITION, angle: false, x: 0.0, v: 0.0, at: None, shown: 0.0, vel: 0.0, drawn: None }
    }

    fn diff(&self, from: f64, to: f64) -> f64 {
        if self.angle { shortest_turn(from, to) } else { to - from }
    }

    fn wrap(&self, v: f64) -> f64 {
        if self.angle { v.rem_euclid(360.0) } else { v }
    }

    pub fn ready(&self) -> bool {
        self.at.is_some()
    }

    /// Новый замер `z`, снятый в момент `at`.
    pub fn measure(&mut self, z: f64, at: f64) {
        let Some(last) = self.at else {
            (self.x, self.v, self.at, self.shown) = (z, 0.0, Some(at), z);
            return;
        };
        let dt = at - last;
        if dt <= 0.001 {
            return; // тот же кадр
        }
        let pred = self.x + self.v * dt;
        let r = self.diff(pred, z);
        if dt > GAP || r.abs() > self.k.jump + self.k.max_speed * dt {
            (self.x, self.v) = (z, 0.0);
            if !self.angle && self.diff(self.shown, z).abs() > self.k.jump * 8.0 {
                (self.shown, self.vel) = (z, 0.0); // перенос в другое место карты — без проезда через весь город
            }
        } else {
            self.x = self.wrap(pred + self.k.alpha * r);
            self.v = (self.v + self.k.beta * r / dt).clamp(-self.k.max_speed, self.k.max_speed);
        }
        self.at = Some(at);
    }

    /// Скорость, если это движение, а не шум и не давний замер.
    pub fn speed(&self, now: f64) -> f64 {
        let fresh = self.at.is_some_and(|t| now - t <= GAP);
        if fresh && self.v.abs() > self.k.dead { self.v } else { 0.0 }
    }

    /// Положение для кадра, который рисуется в момент `now`.
    pub fn step(&mut self, now: f64) -> f64 {
        let Some(at) = self.at else { return self.shown };
        let dt = self.drawn.map_or(0.0, |t| now - t).clamp(0.0, 0.25);
        self.drawn = Some(now);
        let w = self.k.omega;
        let lead = (now - at + SHOW_DELAY + self.k.comp * 2.0 / w).clamp(0.0, self.k.lead);
        let goal = self.x + self.speed(now) * lead;
        let n = (dt / STEP).ceil();
        for _ in 0..n as usize {
            let h = dt / n;
            self.vel += (w * w * self.diff(self.shown, goal) - 2.0 * w * self.vel) * h;
            self.shown = self.wrap(self.shown + self.vel * h);
        }
        self.shown
    }

    /// Скорость картинки.
    pub fn moving(&self) -> f64 {
        self.vel.abs()
    }

    /// Насколько экран ещё не дошёл до последнего замера.
    pub fn behind(&self) -> f64 {
        self.diff(self.shown, self.x).abs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Простой повторяемый генератор 0..1.
    fn rnd(s: &mut u64) -> f64 {
        *s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*s >> 33) as f64 / (1u64 << 31) as f64
    }

    /// Повороты камеры рывками (шаг 1 мс): паузы и скорости до 320 °/с.
    fn camera(ms: usize) -> Vec<f64> {
        let (mut s, mut a, mut v, mut goal, mut left) = (7u64, 350.0, 0.0, 0.0, 0.0);
        (0..ms).map(|_| {
            if left <= 0.0 {
                left = 120.0 + 780.0 * rnd(&mut s);
                goal = if rnd(&mut s) < 0.4 { 0.0 } else { (40.0 + 280.0 * rnd(&mut s)) * if rnd(&mut s) < 0.5 { 1.0 } else { -1.0 } };
            }
            left -= 1.0;
            v += (goal - v) / 35.0;
            a += v / 1000.0;
            a
        }).collect()
    }

    /// Ошибка (средняя квадратичная, °) и рывки (лишнее изменение скорости от кадра к кадру, °/с).
    fn score(truth: &[f64], draw: usize, mut feed: impl FnMut(f64, f64), mut show: impl FnMut(f64, f64) -> f64) -> (f64, f64) {
        let (mut s, mut e, mut j, mut n) = (3u64, 0.0, 0.0, 0.0);
        let mut past: Vec<(f64, f64)> = vec![];
        for t in 20..truth.len() - 40 {
            if t % 40 == 9 {
                // кадр на экране старше метки времени на случайные 0–9 мс, курс — с шагом 0,5°
                let z = truth[t - 9 - (rnd(&mut s) * 9.0) as usize] + (rnd(&mut s) - 0.5) * 0.4;
                feed(((z * 2.0).round() / 2.0).rem_euclid(360.0), (t - 9) as f64 / 1000.0);
            }
            if t % draw == 0 {
                let y = show(t as f64 / 1000.0, draw as f64 / 1000.0);
                e += shortest_turn(truth[t].rem_euclid(360.0), y).powi(2);
                past.push((y, truth[t].rem_euclid(360.0)));
                if let [.., a, b, c] = past[..] {
                    let acc = |a, b, c| (shortest_turn(b, c) - shortest_turn(a, b)) * 1000.0 / draw as f64;
                    j += (acc(a.0, b.0, c.0) - acc(a.1, b.1, c.1)).powi(2);
                }
                n += 1.0;
            }
        }
        ((e / n).sqrt(), (j / n).sqrt())
    }

    #[test]
    fn heading_is_smoother_and_closer_than_plain_smoothing() {
        let truth = camera(20_000);
        let tr = std::cell::RefCell::new(Track::heading());
        let new = score(&truth, 17, |z, t| tr.borrow_mut().measure(z, t), |t, _| tr.borrow_mut().step(t));
        // как в 2.1.6: те же 25 замеров, 28 кадров в секунду, «догнать последний замер»
        let (th, y) = (std::cell::Cell::new(None::<f64>), std::cell::Cell::new(0.0));
        let old = score(&truth, 35, |z, _| th.set(Some(z)), |_, dt| {
            if let Some(h) = th.get() {
                y.set((y.get() + shortest_turn(y.get(), h) * (1.0 - 0.3f64.powf(dt * 30.0))).rem_euclid(360.0));
            }
            y.get()
        });
        println!("курс: ошибка было {:.2}°, стало {:.2}°; рывки было {:.1}, стало {:.1}", old.0, new.0, old.1, new.1);
        assert!(new.0 < old.0 * 0.7, "ошибка {} против {}", new.0, old.0);
        assert!(new.1 < old.1 * 0.5, "рывки {} против {}", new.1, old.1);
    }

    #[test]
    fn standing_still_does_not_tremble() {
        let (mut h, mut p, mut s) = (Track::heading(), Track::position(), 5u64);
        let (mut hs, mut ps) = (vec![], vec![]);
        for i in 0..400 {
            let t = i as f64 * 0.02;
            h.measure(90.0 + if rnd(&mut s) < 0.5 { 0.0 } else { 0.5 }, t);
            if i % 2 == 0 {
                p.measure(1000.0 + rnd(&mut s) - 0.5, t);
            }
            let (a, b) = (h.step(t), p.step(t));
            if i > 50 {
                hs.push(a);
                ps.push(b);
            }
        }
        let span = |v: &[f64]| v.iter().cloned().fold(f64::MIN, f64::max) - v.iter().cloned().fold(f64::MAX, f64::min);
        assert!(span(&hs) <= 1.0, "курс дрожит на {}", span(&hs));
        assert!(span(&ps) <= 1.2, "позиция дрожит на {}", span(&ps));
    }

    #[test]
    fn steady_motion_has_no_lag_and_stop_does_not_overshoot_far() {
        let mut p = Track::position();
        let mut last = 0.0;
        for i in 0..200 {
            let t = i as f64 * 0.02;
            if i % 2 == 0 {
                p.measure(100.0 * t, t);
            }
            last = p.step(t) - 100.0 * t;
        }
        assert!(last.abs() < 6.0, "отставание {last}");
        // замеры пропали: дальше, чем на lead, вперёд не уходим, потом возвращаемся к последнему замеру
        let at = 100.0 * 198.0 * 0.02;
        let far = (200..400).map(|i| p.step(i as f64 * 0.02) - at).fold(f64::MIN, f64::max);
        assert!(far < 100.0 * POSITION.lead + 4.0, "улетели на {far}");
        assert!((p.step(9.0) - at).abs() < 1.0);
    }

    #[test]
    fn turn_through_north_and_new_place() {
        let mut h = Track::heading();
        for i in 0..20 {
            h.measure((350.0 + i as f64).rem_euclid(360.0), i as f64 * 0.02);
            h.step(i as f64 * 0.02);
        }
        assert!(shortest_turn(h.shown, 9.0).abs() < 6.0, "{}", h.shown);
        // уточнённый курс (другая четверть) — сразу новое значение без ложной скорости
        h.measure(100.0, 0.4);
        assert_eq!((h.x, h.v), (100.0, 0.0));
    }
}
