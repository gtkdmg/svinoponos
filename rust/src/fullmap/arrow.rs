//! На сдвинутой карте M центр экрана не указывает на игрока.
//! Ищем золотой шеврон с ромбом. При неоднозначности не выбираем наугад.
use crate::frame::Frame;

fn gold([r, g, b]: [u8; 3]) -> bool {
    r > 200
        && g > 165
        && r >= g
        && r - g < 50
        && g.saturating_sub(b) > 30
        && r.saturating_sub(b) > 50
}

// В локальных координатах y направлен к острию. Два крыла и ромб в вырезе.
fn inside(x: f32, y: f32) -> bool {
    let u = x.abs();
    (y >= -9. && u <= (14. - y) * 0.46 && u >= (7. - y) * 0.46) || (u * 2.1 + (y + 6.).abs() <= 8.5)
}

fn fit(points: &[(f32, f32)], ui: f32) -> Option<(f32, f32, f32, f32)> {
    let n = points.len() as f32;
    let area = n / (ui * ui);
    if !(125.0..=320.0).contains(&area) {
        return None;
    }
    let cx = points.iter().map(|p| p.0).sum::<f32>() / n;
    let cy = points.iter().map(|p| p.1).sum::<f32>() / n;
    let offsets: Vec<_> = points
        .iter()
        .map(|&(x, y)| ((x - cx) / ui, (y - cy) / ui))
        .collect();
    if offsets.iter().any(|(x, y)| x * x + y * y > 18. * 18.) {
        return None;
    }
    let mut best = (0., cx, cy, 0.);
    for angle in (0..360).step_by(5) {
        let (sn, cs) = (angle as f32).to_radians().sin_cos();
        // Центр тяжести шеврона смещён к крыльям, особенно при малом UI.
        for shift in [0., 1., 2.] {
            let hits = offsets
                .iter()
                .filter(|&&(x, y)| inside(cs * x + sn * y, sn * x - cs * y - shift))
                .count();
            let q = 2. * hits as f32 / (n + 203. * ui * ui);
            if q > best.0 {
                best = (q, cx + sn * shift * ui, cy - cs * shift * ui, angle as f32);
            }
        }
    }
    (best.0 >= 0.71).then_some(best)
}

pub(super) enum Detection {
    Missing,
    Player(f32, f32, f32),
    Ambiguous,
}

pub(super) fn find(screen: &Frame, ui: f32) -> Detection {
    if ui < 0.4 {
        return Detection::Missing;
    }
    let (w, h) = (screen.w, screen.h);
    let edge = (100. * ui) as usize;
    let mut mask = vec![false; w * h];
    let mut seeds = Vec::new();
    for y in edge..h - edge {
        for x in edge..w - edge {
            if gold(screen.px(x, y)) {
                mask[y * w + x] = true;
                seeds.push((x, y));
                if seeds.len() > w * h / 80 {
                    return Detection::Ambiguous;
                }
            }
        }
    }
    let gap = (3. * ui).ceil() as usize;
    let mut stack = Vec::new();
    let mut points = Vec::new();
    let mut found = Detection::Missing;
    for (x, y) in seeds {
        if !mask[y * w + x] {
            continue;
        }
        mask[y * w + x] = false;
        stack.push((x, y));
        points.clear();
        while let Some((x, y)) = stack.pop() {
            points.push((x as f32, y as f32));
            for j in y - gap..=y + gap {
                for i in x - gap..=x + gap {
                    if mask[j * w + i] {
                        mask[j * w + i] = false;
                        stack.push((i, j));
                    }
                }
            }
        }
        if let Some((_, cx, cy, h)) = fit(&points, ui) {
            if !matches!(found, Detection::Missing) {
                return Detection::Ambiguous;
            }
            found = Detection::Player(cx, cy, h);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguish_arrow_from_gold_icons_and_ambiguous_markers() {
        let mut screen = Frame::new(960, 540);
        let paint = |screen: &mut Frame, cx: i32, cy: i32, arrow: bool| {
            for dy in -8..=8 {
                for dx in -8..=8 {
                    let hit = if arrow {
                        inside(-2. * dy as f32, 2. * dx as f32)
                    } else {
                        dx * dx + dy * dy <= 16
                    };
                    if hit {
                        let idx = ((cy + dy) as usize * screen.w + (cx + dx) as usize) * 3;
                        screen.data[idx..idx + 3].copy_from_slice(&[248, 231, 167]);
                    }
                }
            }
        };
        paint(&mut screen, 280, 280, false);
        assert!(matches!(find(&screen, 0.5), Detection::Missing));
        paint(&mut screen, 700, 260, true);
        let Detection::Player(x, y, h) = find(&screen, 0.5) else {
            panic!("Стрелка")
        };
        assert!((x - 700.).hypot(y - 260.) < 1. && (h - 90.).abs() < 10.);
        paint(&mut screen, 440, 300, true);
        assert!(matches!(find(&screen, 0.5), Detection::Ambiguous));
    }
}
