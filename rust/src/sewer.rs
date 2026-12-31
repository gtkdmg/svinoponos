//! Схемы этажей Silver Palace Tracker. Границы и ID из map.underground и markers[].level
//! https://silverpalacetracker.com/api/map/silvernia/markers.json (подложка fd484710).
//! В памяти распознавания этажи разнесены, в интерфейсе — в координатах города.
mod motion;
use crate::frame::{Frame, Gray};
use crate::locator::{LocateResult, Locator, Minimap, Reference};
use crate::maplayout::MapLayout;
use crate::markers::Marker;
use crate::navigation::PlayerPose;
use std::{path::Path, sync::LazyLock};

#[derive(serde::Deserialize)]
pub struct Floor {
    pub slug: String,
    pub bounds: [f64; 4],
    pub level: u8,
    markers: Vec<i64>,
}
pub static FLOORS: LazyLock<Vec<Floor>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/sewer/levels.json")).expect("sewer levels")
});

// Отступ до соседней схемы больше диаметра игровой мини-карты.
const ORIGINS: [(usize, usize); 7] = [
    (128, 128),
    (1952, 128),
    (128, 1952),
    (1952, 1952),
    (3776, 1952),
    (3776, 128),
    (128, 3776),
];
const SIDE: usize = 4480;

// На уровне канализации при 1080p один пиксель мини-карты равен ~0,364 ед.
// карты. Ползунок приближения большой карты на это соотношение не влияет.
const TUNNEL_ZOOM: f32 = crate::locator::MAP_PER_PX / 0.364;
// Уверенная привязка к схеме без известного входа и масштаба.
const STRONG_GLOBAL_MATCH: f32 = 0.88;

impl Floor {
    pub fn image(&self) -> image::RgbaImage {
        macro_rules! webp {
            ($($name:literal),*) => {match self.slug.as_str() {
                $($name => include_bytes!(concat!("../data/sewer/", $name, ".webp")).as_slice(),)*
                _ => unreachable!("unknown bundled floor"),
            }};
        }
        let bytes = webp!(
            "sewer-four-crowns-1",
            "sewer-four-crowns-2",
            "sewer-four-crowns-3",
            "sewer-four-crowns-4",
            "sewer-church-south",
            "sewer-church-north",
            "sewer-park"
        );
        image::load_from_memory(bytes)
            .expect("bundled sewer image")
            .into_rgba8()
    }

    pub fn crowns(&self) -> bool {
        self.slug.starts_with("sewer-four-crowns-")
    }
}

#[derive(Clone, Copy, Default)]
pub struct Offset(pub f64, pub f64);

impl Offset {
    pub fn read(dir: &Path) -> Self {
        let Some(v) = std::fs::read(dir.join(crate::maplayout::MAP_JSON))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        else {
            return Self::default();
        };
        let mut shift = Self::default();
        for s in v["shifts"].as_array().into_iter().flatten() {
            shift.0 += s["dx"].as_f64().unwrap_or(0.);
            shift.1 += s["dy"].as_f64().unwrap_or(0.);
        }
        shift
    }

    pub fn bounds(self, i: usize) -> [f64; 4] {
        let [l, t, r, b] = FLOORS[i].bounds;
        [l + self.0, t + self.1, r + self.0, b + self.1]
    }

    pub fn floor(self, m: &Marker) -> Option<usize> {
        if m.layer != "sewer" {
            return None;
        }
        if let Some(slug) = m.extra.get("sewer_floor")
            && let Some(i) = FLOORS.iter().position(|f| f.slug == *slug)
        {
            return Some(i);
        }
        if let Some(id) = m.extra.get("tracker_id").and_then(|s| s.parse().ok())
            && let Some(i) = FLOORS
                .iter()
                .position(|f| f.markers.binary_search(&id).is_ok())
        {
            return Some(i);
        }
        // Старые записи из wiki иногда не имеют ID трекера. Не угадываем этаж
        // по ближайшему входу там, где несколько схем накладываются друг на друга.
        let mut found = None;
        for i in 0..FLOORS.len() {
            let [l, t, r, b] = self.bounds(i);
            if (l..=r).contains(&m.x) && (t..=b).contains(&m.y) {
                if found.is_some() {
                    return None;
                }
                found = Some(i);
            }
        }
        found
    }

    /// Без точного номера оставляем метку в пределах её подземного района.
    pub fn on_floor(self, marker: &Marker, i: usize) -> bool {
        if marker.layer != "sewer" {
            return false;
        }
        if let Some(floor) = self.floor(marker) {
            return i == floor;
        }
        let [l, t, r, b] = self.bounds(i);
        (l..=r).contains(&marker.x) && (t..=b).contains(&marker.y)
    }

    fn world(self, x: f64, y: f64) -> Option<(usize, f64, f64)> {
        for (i, (u, v)) in ORIGINS.into_iter().enumerate() {
            let [l, t, r, b] = self.bounds(i);
            let (mx, my) = (x - u as f64 + l, y - v as f64 + t);
            if (l..=r).contains(&mx) && (t..=b).contains(&my) {
                return Some((i, mx, my));
            }
        }
        None
    }
}

// На четырёх схемах центра большая часть проходов совпадает. Другое
// изображение тех же координат не является вторым кандидатом позиции.
pub(crate) fn same_position(a: (f32, f32), b: (f32, f32), radius: f32) -> bool {
    let at = |(x, y): (f32, f32)| Offset::default().world(x as f64, y as f64);
    matches!((at(a),at(b)),(Some((i,x,y)),Some((j,u,v))) if i!=j && FLOORS[i].crowns() && FLOORS[j].crowns() && (x-u).hypot(y-v)<=radius as f64)
}

pub(crate) fn central_floor(x: f64, y: f64) -> Option<usize> {
    let (i, _, _) = Offset::default().world(x, y)?;
    FLOORS[i].crowns().then_some(i)
}

pub(crate) fn projections(x: f32, y: f32) -> Option<[(f32, f32); 4]> {
    let (i, _, _) = Offset::default().world(x as f64, y as f64)?;
    if !FLOORS[i].crowns() {
        return None;
    }
    Some(std::array::from_fn(|j| {
        (
            x - ORIGINS[i].0 as f32 + ORIGINS[j].0 as f32,
            y - ORIGINS[i].1 as f32 + ORIGINS[j].1 as f32,
        )
    }))
}

fn underground() -> Reference {
    // Все экземпляры работают с одними и теми же растрами, но область
    // поиска у каждого своя. Не декодируем схемы заново при перезапуске.
    static ATLAS: LazyLock<Reference> = LazyLock::new(build_atlas);
    ATLAS.clone()
}

fn build_atlas() -> Reference {
    let mut walls = Gray::new(SIDE / 2, SIDE / 2);
    let mut half = Gray::new(SIDE / 2, SIDE / 2);
    let mut passages = image::GrayImage::new(half.w as u32, half.h as u32);
    for (f, (u, v)) in FLOORS.iter().zip(ORIGINS) {
        let [l, t, r, b] = f.bounds;
        let (w, h) = (
            ((r - l) / 2.).round() as usize,
            ((b - t) / 2.).round() as usize,
        );
        let src = f.image();
        // Маску строим из непрозрачности, независимо от яркости пола и стен.
        let alpha = image::GrayImage::from_fn(w as u32, h as u32, |x, y| {
            let sx = (2 * x + 1) * src.width() / (2 * w as u32);
            let sy = (2 * y + 1) * src.height() / (2 * h as u32);
            image::Luma([src.get_pixel(sx, sy).0[3]])
        });
        image::imageops::replace(&mut passages, &alpha, (u / 2) as i64, (v / 2) as i64);
        let gray = image::GrayImage::from_fn(src.width(), src.height(), |x, y| {
            let [r, g, b, a] = src.get_pixel(x, y).0;
            let l = (77 * r as u32 + 150 * g as u32 + 29 * b as u32) * a as u32;
            image::Luma([(l / (256 * 255)) as u8])
        });
        let place = |input: &image::GrayImage, layer: &mut Gray| {
            let img = image::imageops::resize(
                input,
                w as u32,
                h as u32,
                image::imageops::FilterType::Triangle,
            );
            for (row, ys) in img.as_raw().chunks_exact(w).enumerate() {
                let p = (v / 2 + row) * layer.w + u / 2;
                for (dst, src) in layer.data[p..p + w].iter_mut().zip(ys) {
                    *dst = *src as f32;
                }
            }
        };
        place(&gray, &mut half);
        // На месте прозрачности в игре виден город. Убираем его яркость
        // до уменьшения, иначе узкая светлая стена сливается с фоном.
        let mut outlines = gray;
        for c in outlines.as_mut() {
            *c = crate::locator::wall_strength(*c as f32) as u8;
        }
        place(&outlines, &mut walls);
    }
    let mut r = Reference::from_half(
        MapLayout {
            cols: 1,
            rows: 1,
            tile: SIDE,
        },
        half,
    );
    r.tunnels = Some(Offset::default().regions(Mode::Auto, None));
    r.passages = Some(passages.into());
    let coarse = walls.downscale(2);
    r.walls = Some([walls, coarse].into());
    r
}

// Входы категории 47 из той же версии трекера, что и схемы. Координаты
// в системе карты до расширений (как и Floor::bounds).
const ENTRANCES: [(f64, f64); 12] = [
    (2348.8, 661.3),
    (3002.8, 919.7),
    (3429.1, 956.8),
    (4280., 2284.9),
    (3946., 2430.8),
    (4660., 901.3),
    (4846., 594.9),
    (4664.5, 1284.7),
    (2692., 3229.8),
    (2626., 2955.8),
    (2036.5, 2661.9),
    (3433., 2370.4),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Auto,
    Surface,
    Sewer(u8),
}

impl Mode {
    pub fn from_config(cfg: &serde_json::Value) -> Self {
        let nav = &cfg["navigation"];
        if nav["follow_layer"].as_bool() != Some(false) {
            return Self::Auto;
        }
        match nav["layer"].as_str() {
            Some("surface") => Self::Surface,
            Some("sewer") => {
                Self::Sewer(nav["sewer_level"].as_u64().unwrap_or(1).clamp(1, 4) as u8)
            }
            _ => Self::Auto, // «Оба слоя» не ограничивают распознавание.
        }
    }

    pub fn allows(self, floor: Option<usize>) -> bool {
        match self {
            Self::Auto => true,
            Self::Surface => floor.is_none(),
            Self::Sewer(level) => floor.is_some_and(|i| FLOORS[i].level == level),
        }
    }
}

fn distance(a: &PlayerPose, b: &PlayerPose) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn name(floor: Option<usize>) -> &'static str {
    floor.map_or("surface", |i| FLOORS[i].slug.as_str())
}

impl Offset {
    fn entrance(self, p: &PlayerPose) -> Option<(f64, f64)> {
        ENTRANCES
            .iter()
            .map(|&(x, y)| {
                let (x, y) = (x + self.0, y + self.1);
                ((x - p.x).hypot(y - p.y), x, y)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .filter(|q| q.0 <= 78.)
            .map(|(_, x, y)| (x, y))
    }

    fn packed(self, p: &PlayerPose, i: usize) -> PlayerPose {
        let [l, t, _, _] = self.bounds(i);
        let mut packed = p.clone();
        packed.x = p.x - l + ORIGINS[i].0 as f64;
        packed.y = p.y - t + ORIGINS[i].1 as f64;
        packed
    }

    fn regions(self, mode: Mode, near: Option<(f64, f64, f64)>) -> Vec<[f32; 4]> {
        let mut areas = Vec::new();
        for (i, (u, v)) in ORIGINS.into_iter().enumerate() {
            if !mode.allows(Some(i)) {
                continue;
            }
            let [l, t, r, b] = self.bounds(i);
            let [x0, y0, x1, y1] = if let Some((x, y, d)) = near {
                [
                    (x - d).max(l),
                    (y - d).max(t),
                    (x + d).min(r),
                    (y + d).min(b),
                ]
            } else {
                [l, t, r, b]
            };
            if x0 < x1 && y0 < y1 {
                areas.push([
                    (u as f64 + x0 - l) as f32,
                    (v as f64 + y0 - t) as f32,
                    (u as f64 + x1 - l) as f32,
                    (v as f64 + y1 - t) as f32,
                ]);
            }
        }
        areas
    }
}

struct Pending {
    pose: PlayerPose,
    count: u8,
    since: std::time::Instant,
}

pub struct Tracker {
    city: Locator,
    below: Locator,
    shift: Offset,
    mode: Mode,
    // Последняя абсолютная привязка и короткая оценка движения имеют разный
    // уровень доверия. Оценка никогда не сдвигает время последней привязки.
    last: Option<PlayerPose>,
    estimate: Option<PlayerPose>,
    patch: Option<motion::Patch>,
    can_relocate: bool,
    relocate_on_miss: bool,
    pending: Option<Pending>,
    misses: u32,
    last_fix: std::time::Instant,
    estimate_at: Option<std::time::Instant>,
    last_report: Option<std::time::Instant>,
}

impl Tracker {
    pub fn new(city: Locator, shift: Offset) -> Self {
        let below = Locator::new(underground(), city.geometry);
        Self {
            city,
            below,
            shift,
            mode: Mode::Auto,
            last: None,
            estimate: None,
            patch: None,
            can_relocate: false,
            relocate_on_miss: false,
            pending: None,
            misses: 0,
            last_fix: std::time::Instant::now(),
            estimate_at: None,
            last_report: None,
        }
    }

    pub fn set_mode(&mut self, mode: Mode) -> bool {
        if self.mode == mode {
            return false;
        }
        self.mode = mode;
        self.estimate = None;
        self.estimate_at = None;
        self.reset();
        crate::perf::log(&format!("tracking mode={mode:?}"));
        true
    }

    // При ручном выборе другого района старый слой не должен удерживать
    // поиск вокруг себя, даже после возврата из окна настроек.
    fn manual_relocation(&self) -> bool {
        self.last.as_ref().is_some_and(|p| {
            !self.mode.allows(p.floor)
                && (self.nearby_floor(p).is_none() || (p.floor.is_none() && self.gate().is_none()))
        })
    }

    pub fn reset(&mut self) {
        // Возврат из настроек не должен забывать вход у последней позиции.
        self.pending = None;
        self.misses = 0;
        self.patch = None;
        self.can_relocate = self.manual_relocation();
        self.relocate_on_miss = false;
        self.reseed();
    }

    // При телепортации мини-карта надолго исчезает. Краткое перекрытие
    // кольца и потеря фокуса не открывают поиск по всему городу.
    pub fn minimap_hidden(&mut self, duration: std::time::Duration) {
        self.reset();
        if duration < std::time::Duration::from_secs(1) {
            return;
        }
        self.estimate = None;
        self.estimate_at = None;
        // Если M только что закрыли, сначала даём шанс привязаться к её
        // координатам. Долгая загрузка после M сразу открывает всю карту.
        self.relocate_on_miss = !self.can_relocate
            && self.last.as_ref().is_some_and(|p| p.source == "fullmap")
            && self.last_fix.elapsed() < std::time::Duration::from_secs(3);
        self.can_relocate = !self.relocate_on_miss;
        self.reseed();
        crate::perf::log(&format!(
            "tracking resume hidden_ms={} fix_age_ms={} search={}",
            duration.as_millis(),
            self.last_fix.elapsed().as_millis(),
            if self.can_relocate {
                "global"
            } else {
                "map_first"
            }
        ));
    }

    fn position(&self) -> Option<&PlayerPose> {
        self.estimate.as_ref().or(self.last.as_ref())
    }

    fn nearby_floor(&self, pose: &PlayerPose) -> Option<usize> {
        FLOORS.iter().enumerate().position(|(i, _)| {
            let [l, t, r, b] = self.shift.bounds(i);
            self.mode.allows(Some(i)) && (l..=r).contains(&pose.x) && (t..=b).contains(&pose.y)
        })
    }

    fn reseed(&mut self) {
        // У лестницы обе карты привязаны к одним мировым координатам.
        // Переход не требует полного поиска среди всех зданий города.
        // После загрузки близкая к старой точке улица не должна
        // вытеснять точное совпадение в другом районе.
        self.city.seed(if self.can_relocate {
            None
        } else {
            self.position().cloned()
        });
        let hint = self.position().and_then(|p| {
            let i = p.floor.filter(|_| self.mode.allows(p.floor)).or_else(|| {
                if self.gate().is_some() || matches!(self.mode, Mode::Sewer(_)) {
                    self.nearby_floor(p)
                } else {
                    None
                }
            })?;
            Some(self.shift.packed(p, i))
        });
        self.below.seed(if self.can_relocate { None } else { hint });
    }

    fn active(&self) -> Option<usize> {
        self.position().and_then(|p| p.floor)
    }

    fn gate(&self) -> Option<(f64, f64)> {
        self.position().and_then(|p| self.shift.entrance(p))
    }

    // Радиус поиска соседних схем шире, чем зона самого перехода.
    fn near_exit(&self, p: &PlayerPose) -> bool {
        self.shift
            .entrance(p)
            .is_some_and(|(x, y)| (p.x - x).hypot(p.y - y) <= 28.)
    }

    fn at_entry(&self) -> bool {
        self.last
            .as_ref()
            .is_some_and(|p| p.floor.is_none() && self.near_exit(p))
    }

    // После долгого разрыва игрок мог пройти дальше локального радиуса.
    // Расширяем только поиск тоннелей. В городе ложный повтор у входа
    // не становится допустимым от того, что прошло много времени.
    fn tunnel_reach(&self) -> f64 {
        14. + 36. * self.last_fix.elapsed().as_secs_f64().min(50.)
    }

    fn can_resume_tunnel(&self, last: &PlayerPose, next: &PlayerPose) -> bool {
        if self.misses < 3
            || self.last_fix.elapsed().as_secs_f32() < 0.55
            || (last.source == "fullmap" && self.last_fix.elapsed().as_secs_f32() < 2.)
            || distance(last, next) > self.tunnel_reach()
            || self
                .estimate
                .as_ref()
                .zip(self.estimate_at)
                .is_some_and(|(p, at)| distance(p, next) > 14. + 36. * at.elapsed().as_secs_f64())
        {
            return false;
        }
        let zone = self.active().or_else(|| {
            if self.at_entry() {
                self.nearby_floor(last)
            } else {
                None
            }
        });
        matches!((zone, next.floor), (Some(a), Some(b))
            if a == b || (FLOORS[a].crowns() && FLOORS[b].crowns()))
    }

    fn regions(&self) -> Vec<[f32; 4]> {
        let reach = if self.misses >= 3 {
            self.tunnel_reach()
        } else {
            0.
        };
        let near = if self.can_relocate
            || self
                .pending
                .as_ref()
                .is_some_and(|v| !self.plausible(&v.pose))
        {
            None
        } else if let Some(p) = self.position().filter(|p| p.floor.is_some()) {
            Some((p.x, p.y, reach.max(145. + 36. * self.misses.min(5) as f64)))
        } else {
            self.gate()
                .map(|(x, y)| (x, y, reach.max(175. + 30. * self.misses.min(5) as f64)))
        };
        let areas = self.shift.regions(self.mode, near);
        if areas.is_empty() && matches!(self.mode, Mode::Sewer(_)) {
            self.shift.regions(self.mode, None)
        } else {
            areas
        }
    }

    fn should_compare(&self, r: &LocateResult) -> bool {
        r.pose.as_ref().is_none_or(|p| !self.plausible(p))
            || r.score < 0.58
            || r.global
            || self.misses > 0
    }

    fn plausible(&self, p: &PlayerPose) -> bool {
        self.position().is_none_or(|last| {
            if p.floor.is_some() || last.floor.is_some() || self.at_entry() {
                // После серии относительных шагов ограничиваем именно очередной
                // шаг, а не расстояние за всё время с последней абсолютной точки.
                let dt = self
                    .estimate_at
                    .unwrap_or(self.last_fix)
                    .elapsed()
                    .as_secs_f64();
                let allowance = if last.minimap_zoom > 2. { 8. } else { 24. };
                return distance(last, p) <= (allowance + 38. * dt).min(30.);
            }
            distance(last, p) <= 42. + 65. * self.last_fix.elapsed().as_secs_f64().min(1.8)
        })
    }

    fn on_floor(&self, p: &PlayerPose) -> bool {
        let Some(i) = p.floor else { return true };
        let packed = self.shift.packed(p, i);
        self.below
            .reference
            .on_map(packed.x as f32, packed.y as f32)
            && self
                .shift
                .world(packed.x, packed.y)
                .is_some_and(|(j, _, _)| i == j)
    }

    // У Четырёх корон несколько планов с общими лестницами и залами.
    // Сравниваем область мини-карты на двух схемах. Если заметно отличается
    // меньше 2 % отсчётов, остаёмся на прежнем этаже (при старте на первом).
    // Отличия от сжатия WebP в общей части не доказывают смену этажа.
    fn stable_floor(&self, p: &PlayerPose, i: usize) -> usize {
        if self.mode != Mode::Auto || !FLOORS[i].crowns() || p.minimap_zoom <= 2. {
            return i;
        }
        let previous = self.active().filter(|&k| FLOORS[k].crowns()).unwrap_or(0);
        if i == previous {
            return i;
        }
        let a = self.shift.packed(p, i);
        let b = self.shift.packed(p, previous);
        let atlas = &self.below.reference;
        if !atlas.on_map(a.x as f32, a.y as f32) || !atlas.on_map(b.x as f32, b.y as f32) {
            return i;
        }
        let r =
            ((self.below.geometry.radius - 2.) * crate::locator::MAP_PER_PX / p.minimap_zoom / 2.)
                .round()
                .clamp(1., 60.) as i32;
        let img = atlas.level(2);
        let sample = |q: &PlayerPose, dx: i32, dy: i32| {
            img.at(
                ((q.x * 0.5) as i32 + dx) as usize,
                ((q.y * 0.5) as i32 + dy) as usize,
            )
        };
        let mut different = 0;
        let mut total = 0;
        for y in -r..=r {
            for x in -r..=r {
                if x * x + y * y > r * r {
                    continue;
                }
                total += 1;
                if (sample(&a, x, y) - sample(&b, x, y)).abs() > 32. {
                    different += 1
                }
            }
        }
        if different * 50 < total { previous } else { i }
    }

    fn detailed_minimap(&self) -> bool {
        !self.can_relocate
            && self
                .last
                .as_ref()
                .is_some_and(|p| p.floor.is_some() && p.source == "minimap" && p.minimap_zoom > 2.)
    }

    fn changed_zoom(a: &PlayerPose, b: &PlayerPose) -> bool {
        a.floor.is_some()
            && a.floor == b.floor
            && (a.minimap_zoom / b.minimap_zoom - 1.).abs() > 0.12
    }

    fn turned(a: &PlayerPose, b: &PlayerPose) -> bool {
        matches!((a.heading,b.heading),(Some(x),Some(y)) if crate::navigation::shortest_turn(x,y).abs()>65.)
    }

    /// Не отдаём единичный скачок интерфейсу и автосбору. Реальный телепорт
    /// можно подтвердить серией сильных совпадений либо по большой карте.
    fn confirm(&mut self, p: &PlayerPose, score: f32, second: f32) -> bool {
        if !self.mode.allows(p.floor)
            || !self.on_floor(p)
            || p.floor
                .is_some_and(|i| score < 0.54 || self.stable_floor(p, i) != i)
        {
            self.pending = None;
            return false;
        }
        let Some(last) = self.last.as_ref() else {
            return p.floor.is_none() || (score >= 0.69 && score - second >= 0.12);
        };
        let far = !self.plausible(p);
        let transition = last.floor != p.floor;
        let current = self.position().unwrap();
        // Из-под полупрозрачной схемы на несколько кадров проступает
        // улица. Вдали от люка повтор того же фона ещё не означает выход.
        let outside_exit = self.mode == Mode::Auto
            && last.floor.is_some()
            && p.floor.is_none()
            && !(far && self.can_relocate)
            && !self.near_exit(current)
            && !self.near_exit(p);
        let zoom = Self::changed_zoom(current, p);
        let turn = p.floor.is_some() && Self::turned(current, p);
        // Подтверждённая детальная схема не превращается в уличный
        // масштаб из-за серии похожих стен. Сброс возможен при переходе.
        if p.floor.is_some() && p.minimap_zoom < 2. && self.detailed_minimap() {
            self.pending = None;
            return false;
        }
        // Близкая поправка к M или шагу оптического потока должна пройти
        // даже в коридоре без резких деталей. Для поворота и другой комнаты
        // прежние строгие пороги остаются в силе.
        let close = p.floor.is_some()
            && p.floor == current.floor
            && !zoom
            && !turn
            && distance(current, p) <= 4.
            && score - second >= 0.15;
        let uncertain =
            zoom || turn || (!close && (current.source == "relative" || last.source == "fullmap"));
        if (outside_exit && (score < 0.80 || score - second < 0.16))
            || (transition && score < 0.62)
            || (uncertain && (score < 0.68 || score - second < 0.12))
            || (zoom && score < 0.78)
        {
            self.pending = None;
            return false;
        }
        let reversed = turn
            && matches!((current.heading,p.heading),(Some(a),Some(b))
            if crate::navigation::shortest_turn(a,b).abs()>135.);
        let verify = reversed || ((turn || zoom) && (score < 0.92 || score - second < 0.2));
        if !transition && !far && !verify {
            self.pending = None;
            return true;
        }
        let required = if far {
            // У входа ложная привязка к одному и тому же зданию держится
            // несколько секунд. Количество повторов не делает её достоверной.
            // Ограничение не относится к ходьбе по улице прочь от люка: последняя точка у входа,
            // новая — тоже на улице, вне зоны входа и в пределах обычного хода за прошедшее
            // время. Иначе после короткой потери мини-карты все верные уличные привязки
            // отклонялись бы, и позиция «уходила» под землю. Такой ход по-прежнему требует
            // трёх уверенных совпадений подряд.
            let street_walk = last.floor.is_none()
                && p.floor.is_none()
                && !self.near_exit(p)
                && distance(last, p) <= 42. + 65. * self.last_fix.elapsed().as_secs_f64().min(1.8);
            let guarded = !self.can_relocate && (self.at_entry() || last.floor.is_some()) && !street_walk;
            if score < 0.70
                || score - second < 0.16
                || (guarded && !self.can_resume_tunnel(last, p))
            {
                self.pending = None;
                return false;
            }
            3
        } else {
            2
        };
        let previous = self.pending.as_ref().filter(|q| {
            q.pose.floor == p.floor
                && distance(&q.pose, p) <= if p.floor.is_some() { 14. } else { 36. }
                && !Self::changed_zoom(&q.pose, p)
                && (p.floor.is_none() || !Self::turned(&q.pose, p))
        });
        let count = previous.map_or(1, |q| q.count.saturating_add(1));
        let since = previous.map_or_else(std::time::Instant::now, |q| q.since);
        self.pending = Some(Pending {
            pose: p.clone(),
            count,
            since,
        });
        count >= required
            && (!outside_exit
                || (count >= 4 && since.elapsed() >= std::time::Duration::from_secs(1)))
    }

    pub fn accept(&mut self, p: &PlayerPose, score: f32) {
        if self.last.is_none()
            || self.estimate.is_some()
            || self.active() != p.floor
            || p.source == "fullmap"
            || self.position().is_some_and(|q| Self::changed_zoom(q, p))
            || !self.plausible(p)
        {
            crate::perf::log(&format!(
                "tracking accepted from={} to={} level={} x={:.1} y={:.1} score={:.3} source={} zoom={:.2}",
                if self.last.is_none() {
                    "unknown"
                } else {
                    name(self.active())
                },
                name(p.floor),
                p.floor.map_or(0, |i| FLOORS[i].level),
                p.x,
                p.y,
                score,
                p.source,
                p.minimap_zoom
            ));
        }
        if p.source == "fullmap" || self.position().is_some_and(|q| Self::changed_zoom(q, p)) {
            self.patch = None;
        }
        self.estimate = None;
        self.estimate_at = None;
        self.can_relocate = false;
        self.relocate_on_miss = false;
        self.last = Some(p.clone());
        self.last_fix = std::time::Instant::now();
        self.pending = None;
        self.misses = 0;
        self.reseed();
    }

    // Проверяем весь отрезок. При небольшом поперечном дрейфе продолжаем
    // вдоль границы, но не переносим игрока на другую сторону пустоты.
    fn advance(&self, pose: &mut PlayerPose, dx: f64, dy: f64) -> bool {
        if !self.on_floor(pose) {
            return false;
        }
        let steps = dx.hypot(dy).ceil().max(1.) as usize;
        let (u, v) = (dx / steps as f64, dy / steps as f64);
        let mut next = pose.clone();
        let start = (pose.x, pose.y);
        for _ in 0..steps {
            let mut moved = false;
            for (sx, sy) in [(u, v), (u, 0.), (0., v)] {
                if sx == 0. && sy == 0. {
                    continue;
                }
                next.x = pose.x + sx;
                next.y = pose.y + sy;
                if self.on_floor(&next) {
                    (pose.x, pose.y) = (next.x, next.y);
                    moved = true;
                    break;
                }
            }
            if !moved {
                break;
            }
        }
        dx.hypot(dy) < 0.1 || (pose.x - start.0).hypot(pose.y - start.1) > 0.1
    }

    fn estimate_motion(
        &mut self,
        view: Minimap<'_>,
        captured: std::time::Instant,
    ) -> Option<PlayerPose> {
        let phase = view.phase;
        if self.mode == Mode::Surface
            || phase.1 < crate::compass::RING_VISIBLE
            || captured
                .saturating_duration_since(self.last_fix)
                .as_secs_f32()
                > 15.
            || self.can_relocate
            || self.relocate_on_miss
            || (self.active().is_none() && !self.at_entry())
        {
            self.patch = None;
            return None;
        }
        let mut pose = self.position()?.clone();
        // До первой подземной привязки координаты ещё уличные, но кольцо
        // уже показывает схему. Не умножаем шаги по ней на масштаб улицы.
        if pose.floor.is_none() && self.misses > 0 {
            pose.minimap_zoom = TUNNEL_ZOOM;
        }
        let heading = view.bearing.or_else(|| {
            Some(crate::compass::nearest(
                &crate::compass::candidates(phase.0),
                pose.heading? as f32,
            ))
        })?;
        let patch = motion::Patch::read(
            view,
            self.below.geometry.radius,
            heading,
            pose.minimap_zoom,
            captured,
        );
        let old = self.patch.replace(patch)?;
        if self.misses == 0 || self.pending.is_some() {
            return None;
        }
        let (dx, dy, _) = self.patch.as_ref()?.movement(&old)?;
        // Смена слоя только при непрерывной видимости компаса, у самого
        // входа и после нескольких неудач распознавания улиц.
        let i = if let Some(i) = pose.floor {
            i
        } else {
            if self.misses < 3 || dx.hypot(dy) < 0.6 {
                return None;
            }
            self.nearby_floor(&pose)?
        };
        if !self.mode.allows(Some(i)) {
            return None;
        }
        pose.floor = Some(i);
        pose.layer = "sewer".into();
        pose.source = "relative".into();
        pose.confidence = 0.;
        pose.heading = Some(heading as f64);
        if !self.on_floor(&pose) && self.active().is_none() {
            (pose.x, pose.y) = self.gate()?;
        }
        if !self.advance(&mut pose, dx, dy) || distance(self.last.as_ref()?, &pose) > 230. {
            return None;
        }
        if self.estimate.is_none() {
            crate::perf::log(&format!(
                "tracking relative zone={} x={:.1} y={:.1} autocollect=off",
                name(Some(i)),
                pose.x,
                pose.y
            ));
        }
        self.estimate = Some(pose.clone());
        self.estimate_at = Some(captured);
        self.reseed();
        Some(pose)
    }

    fn rank(&self, r: &LocateResult) -> f32 {
        r.pose.as_ref().map_or(-2. + 0.25 * r.score, |p| {
            let jump_penalty = if self.can_relocate || self.plausible(p) {
                0.
            } else {
                1.1
            };
            let continuity = if p.floor.is_some() == self.active().is_some() && self.last.is_some()
            {
                0.045
            } else {
                0.
            };
            r.score + continuity - jump_penalty
        })
    }

    fn match_floor(&mut self, view: Minimap<'_>, zoom: f32, local: bool) -> LocateResult {
        let mut r = self.below.locate_view(view, None, zoom, local);
        if let Some(p) = &mut r.pose {
            if let Some((i, x, y)) = self
                .shift
                .world(p.x, p.y)
                .filter(|(i, _, _)| self.mode.allows(Some(*i)))
            {
                p.x = x;
                p.y = y;
                p.layer = "sewer".into();
                let i = self.stable_floor(p, i);
                p.floor = Some(i);
                let level = FLOORS[i].level;
                r.status = crate::tf!("Канализация · этаж {level}", "Sewers · level {level}");
            } else {
                r.pose = None;
            }
        }
        r
    }

    fn search_below(&mut self, view: Minimap<'_>, retry: bool) -> (LocateResult, f32) {
        self.below.reference.tunnels = Some(self.regions());
        // При длинном разрыве похожий коридор у старой позиции может
        // каждый раз выигрывать локально. Дадим поискать по всему району.
        if self.can_relocate || (self.misses >= 3 && self.estimate.is_none()) {
            self.below.seed(None);
        }
        let locked = self
            .position()
            .filter(|p| p.floor.is_some() && !self.can_relocate);
        let zoom = self
            .pending
            .as_ref()
            .map(|v| &v.pose)
            .filter(|p| p.floor.is_some())
            .or(locked)
            .map_or(TUNNEL_ZOOM, |p| p.minimap_zoom);
        let entry = self.active().is_none() && self.gate().is_some() && !self.can_relocate;
        let local = (entry || locked.is_some()) && self.misses < 3;
        let calibrated = locked.is_some_and(|p| p.source == "minimap" || p.source == "relative");
        let detailed = self.detailed_minimap();
        let mut best = self.match_floor(view, zoom, local);
        let mut probe = zoom;
        if !best.ring_visible
            || (best.pose.is_some() && best.score >= if local { 0.82 } else { STRONG_GLOBAL_MATCH })
            || detailed
            || (calibrated && self.misses < 4)
        {
            return (best, probe);
        }

        // Дальний поиск по старому масштабу оставляем для других схем и
        // версий игры. Единичный слабый ответ не сбрасывает калибровку.
        let alternatives = [TUNNEL_ZOOM, 1., 0.82, 1.2, 0.67, 1.42];
        for (i, alt) in alternatives.into_iter().filter(|&z| z != zoom).enumerate() {
            if !(entry && self.misses <= 1) && i != 0 && (!retry || i != self.misses as usize % 5) {
                continue;
            }
            self.reseed();
            let extra = self.match_floor(view, alt, local);
            probe = alt;
            if extra.pose.is_some()
                && extra.score >= 0.66
                && self.rank(&extra) > self.rank(&best) + 0.025
            {
                best = extra;
                if best.score >= 0.85 {
                    break;
                }
            }
        }
        let tested = best.pose.as_ref().map_or(probe, |p| p.minimap_zoom);
        (best, tested)
    }

    pub fn locate(
        &mut self,
        gray: &Gray,
        phase: (f32, f32),
        cx: f32,
        cy: f32,
        s: f32,
    ) -> LocateResult {
        let bearing = crate::compass::bearing(gray, cx * s, cy * s, s, phase);
        self.locate_view(Minimap {
            gray,
            phase,
            bearing,
            center: (cx, cy),
            scale: s,
        })
    }

    pub(crate) fn locate_view(&mut self, view: Minimap<'_>) -> LocateResult {
        let t0 = std::time::Instant::now();
        let phase = view.phase;
        let gate = self.gate();
        let underground = self.active().is_some();
        let forced = matches!(self.mode, Mode::Sewer(_));
        let nearby_only = !self.can_relocate && (underground || self.at_entry());
        if !nearby_only && self.misses >= 4 {
            self.city.seed(None);
        }
        let mut city = None;
        let mut below = None;
        let mut probe = 1.;
        if !forced && (!underground || self.mode == Mode::Surface) {
            city = Some(self.city.locate_view(view, None, 1., nearby_only));
        }
        if self.mode != Mode::Surface
            && (forced
                || underground
                || gate.is_some()
                || city.as_ref().is_some_and(|r| self.should_compare(r)))
        {
            let retry = (self.misses > 0 || forced || underground || gate.is_some())
                && city.as_ref().is_none_or(|r| self.should_compare(r));
            let (r, z) = self.search_below(view, retry);
            below = Some(r);
            probe = z;
        }
        if self.mode == Mode::Auto
            && underground
            && (self.position().is_some_and(|p| self.near_exit(p))
                || below.as_ref().is_some_and(|r| self.should_compare(r)))
        {
            city = Some(self.city.locate_view(view, None, 1., nearby_only));
        }
        let diag =
            |r: &Option<LocateResult>| r.as_ref().map_or((-1., -1.), |v| (v.score, v.second));
        let (city_score, city_next) = diag(&city);
        let (sewer_score, sewer_next) = diag(&below);
        let mut res = match (city, below) {
            (Some(a), Some(b)) => {
                // На старте светлая заливка улицы похожа на стены тоннеля.
                // Без известного этажа (старт или поиск по всей карте после
                // загрузки) не даём слабому совпадению под землёй победить даже
                // тогда, когда город пока не удалось распознать.
                let weak_under_cover = (self.last.is_none() || self.can_relocate)
                    && b.pose.is_some()
                    && b.score < STRONG_GLOBAL_MATCH
                    && view.center_covered(self.city.geometry);
                if !weak_under_cover && self.rank(&b) > self.rank(&a) {
                    b
                } else {
                    a
                }
            }
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => unreachable!(),
        };
        let mut reason = "no_match";
        let mut rejected = None;
        if let Some(p) = &res.pose {
            if self.confirm(p, res.score, res.second) {
                self.accept(p, res.score);
                reason = "locked";
            } else {
                reason = if !self.on_floor(p) {
                    "outside_floor"
                } else if self.can_relocate && self.pending.is_some() {
                    "confirm_relocation"
                } else if !self.plausible(p) {
                    "jump"
                } else if self.position().is_some_and(|q| Self::changed_zoom(q, p)) {
                    "check_zoom"
                } else if self
                    .position()
                    .is_some_and(|q| p.floor.is_some() && Self::turned(q, p))
                {
                    "check_heading"
                } else if self.pending.is_some() {
                    "confirm_layer"
                } else {
                    "weak_layer"
                };
                rejected = res.pose.take();
            }
        } else {
            self.pending = None;
        }
        if res.pose.is_none() {
            self.misses = self.misses.saturating_add(1);
            // Первые кадры после загрузки часто пустые. Продолжаем
            // глобальный поиск до подтверждения, не возвращаемся на старый этаж.
            if self.relocate_on_miss && self.misses >= 2 && self.pending.is_none() {
                self.can_relocate = true;
                self.relocate_on_miss = false;
                crate::perf::log("tracking resume search=global after_map_misses");
            }
            self.reseed();
            res.status = if !res.ring_visible {
                crate::t!("Мини-карты не видно", "Minimap not visible").into()
            } else if self.pending.is_some() {
                crate::t!("Проверяю новую позицию…", "Confirming new position…").into()
            } else if self.misses >= 5 {
                crate::t!(
                    "Позиция потеряна · откройте карту (M)",
                    "Position lost · open the map (M)"
                )
                .into()
            } else if forced || underground || (gate.is_some() && self.mode == Mode::Auto) {
                crate::t!("Уточняю позицию у прохода…", "Checking tunnel position…").into()
            } else {
                crate::t!("Уточняю позицию…", "Locating player…").into()
            };
        }
        if let Some(p) = self.estimate_motion(view, t0) {
            reason = "relative";
            res.pose = Some(p);
            res.score = 0.;
            res.status = crate::t!(
                "Канализация · примерная позиция · M для уточнения",
                "Sewers · estimated position · open M to refine"
            )
            .into();
        }
        res.ms = t0.elapsed().as_secs_f64() * 1000.;
        if self.misses == 1
            || self
                .last_report
                .is_none_or(|t| t.elapsed().as_secs_f32() >= 1.)
        {
            self.last_report = Some(t0);
            let candidate = res.pose.as_ref().or(rejected.as_ref()).map_or_else(
                || "-".into(),
                |p| format!("{}@{:.0},{:.0}", name(p.floor), p.x, p.y),
            );
            let bearing = view.bearing.map_or(-1., |h| h);
            crate::perf::log(&format!(
                "tracking {reason} mode={:?} active={} candidate={candidate} gate={gate:?} city={city_score:.3}/{city_next:.3} sewer={sewer_score:.3}/{sewer_next:.3} probe={probe:.2} compass={bearing:.1} ring={:.2} misses={} ms={:.1}",
                self.mode,
                if self.last.is_none() {
                    "unknown"
                } else {
                    name(self.active())
                },
                phase.1,
                self.misses,
                res.ms
            ));
        }
        res
    }

    pub fn retry_delay(&self, normal: f64) -> f64 {
        // Частый глобальный поиск после загрузки — только на первые RELOCATE_FAST_MISSES
        // промахов (около 10 с). Дальше (например, в здании, где мини-карта не совпадает)
        // работает обычная задержка, иначе поиск по всему городу шёл бы 5–12 раз в секунду
        // без конца и занимал ядро процессора.
        if (self.can_relocate || self.relocate_on_miss) && self.misses <= RELOCATE_FAST_MISSES {
            return normal.min(if self.misses <= 6 { 0.08 } else { 0.18 });
        }
        if self.estimate.is_some() && self.last_fix.elapsed().as_secs_f32() <= 15. {
            return normal.min(0.12);
        }
        // Интервал между двумя кадрами должен оставаться короче MAX_GAP
        // всё время, пока ещё допустима оценка движения.
        let at_tunnel = self.gate().is_some() || self.active().is_some();
        if at_tunnel || (self.misses <= 6 && self.uncertain_layer()) {
            normal.min(0.18)
        } else {
            normal
        }
    }

    pub fn uncertain_layer(&self) -> bool {
        self.can_relocate
            || self.relocate_on_miss
            || self.active().is_some()
            || self.gate().is_some()
            || self.pending.is_some()
            || matches!(self.mode, Mode::Sewer(_))
    }

    pub fn confirming(&self) -> bool {
        self.pending.is_some()
    }

    pub fn fullmap(&mut self, screen: &Frame) -> Option<(PlayerPose, f32)> {
        self.below.reference.tunnels = Some(self.shift.regions(self.mode, None));
        let mut best: Option<(PlayerPose, f32)> = None;
        // На M под подземной схемой виден настоящий, но сдвинутый город.
        // После спуска доверяем ему только после подтверждения выхода
        // по мини-карте либо ручного выбора поверхности.
        let underground = self.active().is_some();
        let surface = self.mode == Mode::Surface || (self.mode == Mode::Auto && !underground);
        for below in [underground, !underground] {
            if (below && self.mode == Mode::Surface) || (!below && !surface) {
                continue;
            }
            let loc = if below { &self.below } else { &self.city };
            let Some(f) = crate::fullmap::locate(&loc.reference, screen).filter(|f| f.accepted())
            else {
                continue;
            };
            let mut pose = PlayerPose::at(f.x, f.y);
            if below {
                // При скрытой стрелке центр схемы может быть далеко от героя.
                // Допускаем старый центрированный вид только при ясном совпадении.
                if f.heading.is_none() && f.score < 0.72 {
                    continue;
                }
                let Some((i, x, y)) = self
                    .shift
                    .world(f.x, f.y)
                    .filter(|(i, _, _)| self.mode.allows(Some(*i)))
                else {
                    continue;
                };
                pose.x = x;
                pose.y = y;
                pose.minimap_zoom = TUNNEL_ZOOM;
                pose.floor = Some(self.stable_floor(&pose, i));
                pose.layer = "sewer".into();
                pose.heading = f.heading;
                if f.heading.is_none() && !self.can_relocate && !self.plausible(&pose) {
                    continue;
                }
                pose.minimap_zoom = self
                    .position()
                    .filter(|p| {
                        p.floor == pose.floor
                            && p.source == "minimap"
                            && distance(p, &pose) < 10.
                            && self.misses == 0
                    })
                    .map_or(TUNNEL_ZOOM, |p| p.minimap_zoom);
            }
            pose.source = "fullmap".into();
            pose.confidence = 0.8;
            // Если при старте распознана сама схема со стрелкой, город под
            // ней не должен выигрывать из-за большего числа деталей. Только пока
            // позиция неизвестна (старт или поиск по всей карте после загрузки):
            // на известной улице более слабое совпадение схемы не должно
            // перебивать уверенное совпадение города.
            let unknown = self.last.is_none() || self.can_relocate;
            let marked_plan = unknown && below && f.heading.is_some() && f.score >= 0.67;
            if marked_plan || best.as_ref().is_none_or(|(_, score)| f.score > *score) {
                best = Some((pose, f.score));
            }
        }
        best
    }
}

/// Сколько промахов подряд после загрузки поиск идёт с короткой задержкой (см. `retry_delay`).
pub const RELOCATE_FAST_MISSES: u32 = 40;

#[cfg(test)]
mod tests;
