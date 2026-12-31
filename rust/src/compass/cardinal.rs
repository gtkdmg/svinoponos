//! Фаза кольца повторяется через 90°. В однообразных тоннелях независимо
//! определяем четверть оборота по порядку четырёх букв на ободе.
use crate::frame::Gray;

// Упрощённые очертания N, E, S, W в сетке 7 на 8. Буквы вращаются с ободом.
const LETTERS: [[u8; 8]; 4] = [
    [
        0b1100001, 0b1110001, 0b1111001, 0b1101101, 0b1001111, 0b1000111, 0b1000011, 0b1000001,
    ],
    [
        0b1111110, 0b1100010, 0b1100000, 0b1111100, 0b1100000, 0b1100000, 0b1100010, 0b1111110,
    ],
    [
        0b0111100, 0b1100110, 0b1100000, 0b0111000, 0b0011100, 0b0000110, 0b1100110, 0b0111100,
    ],
    [
        0b1001001, 0b1001001, 0b1101101, 0b1111101, 0b1111111, 0b0110110, 0b0110110, 0b0100010,
    ],
];

fn letters(gray: &Gray, cx: f32, cy: f32, scale: f32, angle: f32) -> Option<[f32; 4]> {
    let (sn, cs) = angle.to_radians().sin_cos();
    // Образец в локальных осях значка с допуском ±2 пикселя на центр и радиус.
    let mut tile = [[0.; 11]; 12];
    for (y, row) in tile.iter_mut().enumerate() {
        for (x, v) in row.iter_mut().enumerate() {
            let (u, w) = ((x as f32 - 5.) * scale, (y as f32 - 84.5) * scale);
            *v = gray.sample(cx + cs * u - sn * w, cy + sn * u + cs * w)?;
        }
    }
    let mut best = [0f32; 4];
    for y in 0..5 {
        for x in 0..5 {
            let (mut sum, mut sq) = (0., 0.);
            let mut ink = [0.; 4];
            for j in 0..8 {
                for i in 0..7 {
                    let p = tile[y + j][x + i];
                    sum += p;
                    sq += p * p;
                    for k in 0..4 {
                        ink[k] += p * ((LETTERS[k][j] >> (6 - i)) & 1) as f32;
                    }
                }
            }
            let var = sq - sum * sum / 56.;
            if var < 56. * 8. * 8. {
                continue;
            }
            for k in 0..4 {
                let n = LETTERS[k].iter().map(|v| v.count_ones()).sum::<u32>() as f32;
                let corr = (ink[k] - sum * n / 56.) / (var * n * (1. - n / 56.)).sqrt();
                best[k] = best[k].max(corr);
            }
        }
    }
    Some(best)
}

/// Одной буквы мало. Требуем согласия всего кольца и отрыва от другого варианта.
pub(crate) fn bearing(gray: &Gray, cx: f32, cy: f32, scale: f32, phase: (f32, f32)) -> Option<f32> {
    if phase.1 < super::RING_VISIBLE || scale < 0.55 {
        return None;
    }
    let mut badges = [[0.; 4]; 4];
    for (i, b) in badges.iter_mut().enumerate() {
        *b = letters(gray, cx, cy, scale, phase.0 + 90. * i as f32)?;
    }
    let courses = super::candidates(phase.0);
    let mut scores = courses.map(|h| (0f32, h));
    for (i, score) in scores.iter_mut().enumerate() {
        score.0 = (0..4).map(|j| badges[(i + j) % 4][j]).sum::<f32>() / 4.;
    }
    scores.sort_by(|a, b| b.0.total_cmp(&a.0));
    (scores[0].0 >= 0.44 && scores[0].0 - scores[1].0 >= 0.11).then_some(scores[0].1)
}
