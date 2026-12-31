//! Короткие разрывы привязки в тоннелях. Сравниваем не два кадра экрана,
//! а только кольцо карты без стрелки, развёрнутое на север. Относительный
//! сдвиг не является подтверждением позиции и не участвует в автосборе.
use crate::locator::{MAP_PER_PX, Minimap};
use std::time::{Duration, Instant};

const N: usize = 49;
const HALF: i32 = (N / 2) as i32;
const REACH: i32 = 7;
const MAX_GAP: Duration = Duration::from_millis(650);

pub(super) struct Patch {
    pixels: Vec<f32>,
    at: Instant,
    step: f32,
}

impl Patch {
    pub(super) fn read(
        view: Minimap<'_>,
        radius: f32,
        heading: f32,
        zoom: f32,
        at: Instant,
    ) -> Self {
        let Minimap {
            gray: img,
            center,
            scale: ui_scale,
            ..
        } = view;
        let (sn, cs) = heading.to_radians().sin_cos();
        let pitch = (radius - 6.) / HALF as f32;
        let mut pixels = vec![f32::NAN; N * N];
        for y in -HALF..=HALF {
            for x in -HALF..=HALF {
                let (dx, dy) = (x as f32 * pitch, y as f32 * pitch);
                let r = dx * dx + dy * dy;
                if r < 20. * 20. || r > (radius - 6.).powi(2) {
                    continue;
                }
                let u = (center.0 + cs * dx + sn * dy) * ui_scale;
                let v = (center.1 - sn * dx + cs * dy) * ui_scale;
                if let Some(g) = img.sample(u, v) {
                    // Мигающие белые значки иначе могут двигать всю схему.
                    pixels[(y + HALF) as usize * N + (x + HALF) as usize] = g.min(155.);
                }
            }
        }
        Self {
            pixels,
            at,
            step: pitch * MAP_PER_PX / zoom,
        }
    }

    fn score(&self, old: &Self, dx: i32, dy: i32) -> f32 {
        let mut sum = [0f64; 6];
        let (l, r) = (0.max(-dx) as usize, (N as i32).min(N as i32 - dx) as usize);
        for y in 0.max(-dy)..(N as i32).min(N as i32 - dy) {
            let row = y as usize * N;
            let p = ((y + dy) as usize * N) as i32 + dx;
            let a = &self.pixels[row + l..row + r];
            let b = &old.pixels[(p + l as i32) as usize..(p + r as i32) as usize];
            for (&a, &b) in a.iter().zip(b) {
                if !a.is_finite() || !b.is_finite() {
                    continue;
                }
                let (a, b) = (a as f64, b as f64);
                sum[0] += a;
                sum[1] += b;
                sum[2] += a * a;
                sum[3] += b * b;
                sum[4] += a * b;
                sum[5] += 1.;
            }
        }
        let [a, b, aa, bb, ab, n] = sum;
        if n < 650. {
            return -1.;
        }
        let (va, vb) = (aa - a * a / n, bb - b * b / n);
        if va < 16. * n || vb < 16. * n {
            return -1.;
        }
        ((ab - a * b / n) / (va * vb).sqrt()) as f32
    }

    pub(super) fn movement(&self, old: &Self) -> Option<(f64, f64, f32)> {
        if self.at.saturating_duration_since(old.at) > MAX_GAP || self.step != old.step {
            return None;
        }
        // При увеличении 3,76 один отсчёт здесь равен примерно одной
        // единице карты. Расширяем окно на случай бега или пропуска кадра.
        let reach = if self.step < 2. { 12 } else { REACH };
        let mut best = (-1., 0, 0);
        let mut scores = Vec::with_capacity(((reach * 2 + 1).pow(2)) as usize);
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let q = self.score(old, dx, dy);
                scores.push((q, dx, dy));
                if q > best.0 {
                    best = (q, dx, dy);
                }
            }
        }
        let (q, dx, dy) = best;
        if q < 0.68
            || dx.abs() == reach
            || dy.abs() == reach
            || scores
                .iter()
                .any(|&(s, x, y)| (x - dx).abs().max((y - dy).abs()) > 2 && s > q - 0.055)
        {
            return None;
        }
        let fit = |a: f32, b: f32| {
            let curvature = 2. * q - a - b;
            if curvature < 1e-4 {
                0.
            } else {
                ((b - a) / (2. * curvature)).clamp(-0.5, 0.5)
            }
        };
        let delta = |x: i32, y: i32, offset: i32| {
            let correction = fit(
                self.score(old, dx - x, dy - y),
                self.score(old, dx + x, dy + y),
            );
            let pixels = offset as f32 + correction;
            if pixels.abs() < 0.12 {
                0.
            } else {
                (pixels * self.step) as f64
            }
        };
        Some((delta(1, 0, dx), delta(0, 1, dy), q))
    }
}
