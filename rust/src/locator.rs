//! Позиция игрока и курс камеры по мини-карте — без OpenCV.
//!
//! В Python-версии это SIFT + RANSAC. Здесь проще и быстрее, потому что два из четырёх неизвестных уже есть:
//!   * масштаб мини-карты зависит от слоя (на поверхности ≈1,369 ед. карты на пиксель при 1080p);
//!   * курс камеры с точностью до 90° даёт кольцо компаса (compass.rs).
//! Остаётся найти сдвиг: круг мини-карты поворачивается в ориентацию карты и ищется на эталонной карте
//! нормированной корреляцией (как cv2.TM_CCOEFF_NORMED с маской) — грубо на сильно уменьшенной карте,
//! затем точнее вокруг лучших мест. Из четырёх вариантов курса берётся тот, что совпал лучше всего.
//! После первой привязки поиск идёт только вокруг прошлой позиции.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use crate::compass;
use crate::frame::{Frame, Gray};
use crate::maplayout::MapLayout;
use crate::navigation::PlayerPose;

pub use crate::maplayout::TILE;
pub const MAP_PER_PX: f32 = 1.369;

/// Подложка города и тёмный пол близки по яркости. Ограничиваем также
/// яркость всплывающих значков, которые не являются частью плана тоннелей.
pub(crate) fn wall_strength(v: f32) -> f32 {
    v.clamp(56., 184.) - 56.
}

/// радиус локального поиска вокруг прошлой позиции, ед. карты
pub const LOCAL_RADIUS: f32 = 450.0;
/// ниже этой корреляции совпадение не принимается
pub const MIN_SCORE: f32 = 0.40;
/// наименьший разброс яркости участка карты (и мини-карты), при котором сравнение имеет смысл
const MIN_STD: f64 = 4.0;
/// совпадение, после которого другие варианты курса при локальном поиске не проверяются
const GOOD_SCORE: f32 = 0.6;
/// сколько лучших мест грубого поиска по всей карте уточняется (на каждый вариант курса)
const GLOBAL_KEEP: usize = 6;
/// Поиск по всей карте принимается, только если место однозначное: совпадение не ниже GLOBAL_MIN
/// и на GLOBAL_MARGIN лучше любого другого места. По двум записям в игре: верные находки — запас ≥0.16,
/// ложные (здания со своей схемой, перекрытая мини-карта, экран загрузки) — запас ≤0.04.
pub(crate) const GLOBAL_MIN: f32 = 0.5;
const GLOBAL_MARGIN: f32 = 0.10;
/// Рядом с прошлой позицией хватает меньшего запаса (верные находки в записях — от 0.26).
const LOCAL_MARGIN: f32 = 0.15;

/// Лучшее совпадение в другом месте (дальше SECOND_DIST от лучшего).
fn runner_up(reference: &Reference, all: &[(f32, f32, f32)], b: (f32, f32, f32, f32), zoom: f32) -> f32 {
    let d = SECOND_DIST / zoom.max(1.);
    all.iter().filter(|c| reference.distant((c.1,c.2), (b.1,b.2), d))
        .map(|c| c.0).fold(0.0, f32::max)
}
/// кандидаты ближе этого считаются тем же местом
const SECOND_DIST: f32 = 150.0;
const LEVELS: [usize; 5] = [2, 4, 8, 16, 32];
/// Поиск меньше этого числа позиций идёт в текущем потоке, больше — частями в пуле (pool.rs).
const POOL_MIN_POSITIONS: usize = 2000;

/// Круг мини-карты внутри захваченной области, в пикселях эталона 1920×1080.
#[derive(Debug, Clone, Copy)]
pub struct Geometry {
    pub cx: f32,
    pub cy: f32,
    /// рабочий радиус (без кольца с буквами)
    pub radius: f32,
    /// стрелка игрока в центре
    pub center_mask: f32,
}

impl Default for Geometry {
    fn default() -> Self {
        Geometry { cx: 190.0, cy: 142.0, radius: 74.0, center_mask: 16.0 }
    }
}

#[derive(Debug, Clone)]
pub struct LocateResult {
    pub pose: Option<PlayerPose>,
    pub status: String,
    pub score: f32,
    /// лучшее совпадение в другом месте (дальше SECOND_DIST) — для проверки однозначности
    pub second: f32,
    /// позиция найдена поиском по всей карте, а не рядом с прошлой
    pub global: bool,
    pub ms: f64,
    /// значки кольца видны (мини-карта на экране)
    pub ring_visible: bool,
}

/// Эталонная карта в нескольких уменьшениях.
#[derive(Clone)]
pub struct Reference {
    levels: Arc<[(usize, Gray)]>,
    // Контуры подземной схемы для крупного масштаба мини-карты (шаг 2 и 4).
    pub(crate) walls: Option<Arc<[Gray; 2]>>,
    layout: MapLayout,
    // Для канализации ограничиваем поиск до отбора лучших кандидатов,
    // иначе похожие коридоры других районов вытесняют нужный из списка.
    pub(crate) tunnels: Option<Vec<[f32; 4]>>,
    pub(crate) passages: Option<Arc<image::GrayImage>>,
}

impl Reference {
    /// Собирает эталон из тайлов {col}_{row}.webp|png|jpg — сколько их есть (карта растёт с обновлениями игры).
    pub fn load(tiles: &Path) -> Result<Reference, String> {
        let Some((layout, full)) = crate::maplayout::assemble_gray(tiles) else {
            return Err(crate::tf!("нет тайлов эталонной карты в {}", "no reference map tiles in {}", tiles.display()));
        };
        Ok(Self::from_half(layout, full.downscale(2)))
    }

    pub(crate) fn from_half(layout: MapLayout, mut prev: Gray) -> Self {
        let mut levels = Vec::new();
        levels.push((2, prev.clone()));
        for &l in &LEVELS[1..] {
            prev = prev.downscale(2);
            levels.push((l, prev.clone()));
        }
        Reference { levels: levels.into(), layout, tunnels: None, passages: None, walls: None }
    }

    /// Сетка тайлов, из которой собран эталон.
    pub fn layout(&self) -> MapLayout {
        self.layout
    }

    /// Альфа схемы отделяет проходы от пустот, в том числе внутри габаритов этажа.
    pub(crate) fn on_map(&self, x: f32, y: f32) -> bool {
        self.passages.as_ref().is_none_or(|a| {
            x >= 0. && y >= 0. && a.get_pixel_checked((x * 0.5) as u32, (y * 0.5) as u32)
                .is_some_and(|p| p.0[0] >= 128)
        })
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.in_region(x, y) && self.on_map(x, y)
    }

    pub(crate) fn in_region(&self, x: f32, y: f32) -> bool {
        self.layout.contains(x as f64, y as f64) && self.tunnels.as_ref().is_none_or(|areas| {
            areas.iter().any(|&[l, t, r, b]| x >= l && y >= t && x <= r && y <= b)
        })
    }

    pub(crate) fn distant(&self, a: (f32,f32), b: (f32,f32), min: f32) -> bool {
        (a.0 - b.0).hypot(a.1 - b.1) > min
            && !(self.tunnels.is_some() && crate::sewer::same_position(a, b, min))
    }

    fn match_image(&self, l: usize, zoom: f32) -> &Gray {
        if zoom > 2. && let Some(walls) = &self.walls {
            match l {
                2 => return &walls[0],
                4 => return &walls[1],
                _ => {}
            }
        }
        self.level(l)
    }

    pub(crate) fn level(&self, l: usize) -> &Gray {
        &self.levels.iter().find(|(k, _)| *k == l).unwrap().1
    }
}

/// Шаблон: круг мини-карты, повёрнутый в ориентацию карты, в масштабе уровня L.
struct Template {
    r: usize,
    /// (dx, dy, значение минус среднее)
    pts: Vec<(i32, i32, f32)>,
    tnorm: f32,
    /// те же точки отрезками строк для карты шириной `width`: (сдвиг от центра в массиве карты,
    /// начало в `vals`, длина). Порядок точек тот же, что в `pts`, поэтому суммы в `ncc` бит-в-бит
    /// такие же, как при обходе по точкам.
    runs: Vec<(isize, usize, usize)>,
    vals: Vec<f32>,
    width: usize,
}

impl Template {
    fn new(r: usize, pts: Vec<(i32, i32, f32)>, tnorm: f32, width: usize) -> Template {
        let mut runs: Vec<(isize, usize, usize)> = Vec::new();
        let mut vals = Vec::with_capacity(pts.len());
        let mut last: Option<(i32, i32)> = None;
        for &(dx, dy, v) in &pts {
            if last == Some((dx - 1, dy)) {
                runs.last_mut().unwrap().2 += 1;
            } else {
                runs.push((dy as isize * width as isize + dx as isize, vals.len(), 1));
            }
            vals.push(v);
            last = Some((dx, dy));
        }
        Template { r, pts, tnorm, runs, vals, width }
    }
}

/// Шаблоны одного вызова `locate`: один и тот же (курс, уровень) нужен и поиску, и уточнению каждого
/// кандидата — строим один раз.
struct Templates<'a> {
    zoom: f32,
    gray: &'a Gray,
    cx: f32,
    cy: f32,
    s: f32,
    center_mask: f32,
    cover_light: Option<f32>,
    items: Vec<((u32, usize), Option<Arc<Template>>)>,
}

impl Templates<'_> {
    fn get(&mut self, heading: f32, l: usize, g: &Geometry, width: usize) -> Option<Arc<Template>> {
        let key = (heading.to_bits(), l);
        if let Some((_, t)) = self.items.iter().find(|(k, _)| *k == key) {
            return t.clone();
        }
        // Зум схемы меняет число единиц карты в пикселе, но не положение
        // компаса, маски центральной стрелки или границы круга в окне.
        let view = Geometry {
            radius: (g.radius - 2.) / self.zoom + 2.,
            center_mask: (self.center_mask + 2.) / self.zoom - 2.,
            ..*g
        };
        let t = template(self.gray, (self.cx, self.cy), self.s * self.zoom, heading, l, &view, width, self.cover_light).map(Arc::new);
        self.items.push((key, t.clone()));
        t
    }
}

#[derive(Clone, Copy)]
struct Cover {
    inner: f32,
    radius: f32,
    light: f32,
}

const COVER_TOLERANCE: f32 = 6.;

/// Светлая заливка вокруг игрока бывает похожа на целый квартал в другом районе.
/// Проверяем восемь лучей за пределами стрелки. У обычного кадра чаще всего
/// хватает первой пробы. Радиус маски остаётся в пикселях 1080p.
fn covered_center(gray: &Gray, cx: f32, cy: f32, s: f32, g: Geometry) -> Option<Cover> {
    let start = g.radius * 0.4;
    if start <= g.center_mask + 2. { return None; }
    let level = gray.sample(cx + start * s, cy)?;
    if level < 128. { return None; }
    let mut edges = [start; 8];
    for (i, edge) in edges.iter_mut().enumerate() {
        let (sn, cs) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
        let flat = |r: f32| gray.sample(cx + cs * r * s, cy + sn * r * s).is_some_and(|v| (v - level).abs() <= COVER_TOLERANCE);
        if !flat(start) || !flat((start + g.center_mask) * 0.5) { return None; }
        for step in 1..=12 {
            let r = start + g.radius * (step as f32 / 20.);
            if !flat(r) { break; }
            *edge = r;
        }
    }
    // Светлая улица может продолжать заливку вдоль одного луча. Берём верхнюю медиану,
    // чтобы такая улица не скрыла всю оставшуюся часть карты.
    edges.sort_unstable_by(f32::total_cmp);
    // Однородный кадр может довести все лучи до кольца. Оставляем внешнее
    // кольцо шаблону, иначе в нём не останется ни одной точки.
    let radius = edges[edges.len() / 2].min(g.radius * 0.75);
    Some(Cover { inner: edges[0].min(radius), radius, light: level })
}

fn template(gray: &Gray, (cx, cy): (f32, f32), s: f32, heading: f32, l: usize, g: &Geometry, width: usize, cover_light: Option<f32>) -> Option<Template> {
    let r_map = (g.radius - 2.0) * MAP_PER_PX;
    let r = (r_map / l as f32) as usize;
    let (sn, cs) = heading.to_radians().sin_cos();
    let mut raw = Vec::new();
    for v in 0..=2 * r {
        for u in 0..=2 * r {
            let (dx, dy) = ((u as f32 - r as f32) * l as f32, (v as f32 - r as f32) * l as f32);
            // вектор карты → пиксели мини-карты: поворот на −курс и деление на масштаб
            let mx = (cs * dx + sn * dy) / MAP_PER_PX;
            let my = (-sn * dx + cs * dy) / MAP_PER_PX;
            let rr = mx.hypot(my);
            if rr > g.radius - 2.0 || rr < g.center_mask + 2.0 {
                continue;
            }
            if let Some(val) = gray.sample(cx + mx * s, cy + my * s) {
                // Углы заливки выступают за круглую маску. Не вырезаем улицу
                // такой же яркости, если на краю маски заливка уже закончилась.
                if let Some(light) = cover_light && (val - light).abs() <= COVER_TOLERANCE {
                    let edge = s * g.center_mask / rr;
                    if gray.sample(cx + mx * edge, cy + my * edge).is_some_and(|v| (v - light).abs() <= COVER_TOLERANCE) {
                        continue;
                    }
                }
                // Грубая карта усреднена блоками 16×16. Если центр закрыт, одиночная
                // проба на узкой улице может исключить нужный квартал до уточнения.
                // Берём сетку 3×3 вдоль осей карты, пропуская заливку и края круга.
                let mut value = val;
                if l == 16 && let Some(light) = cover_light {
                    let d = l as f32 / (3. * MAP_PER_PX);
                    let mut n = 1.;
                    for (u, v) in [(-d, -d), (0., -d), (d, -d), (-d, 0.), (d, 0.), (-d, d), (0., d), (d, d)] {
                        let (x, y) = (mx + cs * u + sn * v, my - sn * u + cs * v);
                        let r = x.hypot(y);
                        if r < g.center_mask + 2. || r > g.radius - 2. { continue; }
                        if let Some(v) = gray.sample(cx + x * s, cy + y * s) && (v - light).abs() > COVER_TOLERANCE {
                            value += v;
                            n += 1.;
                        }
                    }
                    value /= n;
                }
                raw.push((u as i32 - r as i32, v as i32 - r as i32, value));
            }
        }
    }
    if raw.len() < 30 {
        return None;
    }
    let mean = raw.iter().map(|p| p.2).sum::<f32>() / raw.len() as f32;
    let pts: Vec<(i32, i32, f32)> = raw.into_iter().map(|(x, y, v)| (x, y, v - mean)).collect();
    let tnorm = pts.iter().map(|p| p.2 * p.2).sum::<f32>();
    (tnorm as f64 > pts.len() as f64 * MIN_STD * MIN_STD).then(|| Template::new(r, pts, tnorm, width))
}

/// Корреляция шаблона с картой, центр шаблона в пикселе (x, y) уровня.
/// Обход по отрезкам строк (`Template::runs`): те же точки в том же порядке, что и раньше по одной,
/// поэтому результат бит-в-бит прежний (проверяет тест `ncc_runs_match_pointwise`), но без пересчёта
/// индекса на каждую точку.
#[inline]
fn ncc(img: &Gray, t: &Template, x: i32, y: i32) -> f32 {
    debug_assert_eq!(img.w, t.width);
    // суммы в f64: в f32 на однотонных местах (вода, край карты) дисперсия теряется в округлении,
    // и корреляция выходит больше единицы
    let (mut s1, mut s2, mut st) = (0.0f64, 0.0f64, 0.0f64);
    let base = y as isize * img.w as isize + x as isize;
    for &(off, start, len) in &t.runs {
        let i = (base + off) as usize;
        for (&v, &tv) in img.data[i..i + len].iter().zip(&t.vals[start..start + len]) {
            let v = v as f64;
            s1 += v;
            s2 += v * v;
            st += tv as f64 * v;
        }
    }
    let n = t.pts.len() as f64;
    let var = s2 - s1 * s1 / n;
    // однотонное место (разброс яркости меньше ~4 уровней) ничего не говорит о положении
    if var <= n * MIN_STD * MIN_STD { -1.0 } else { (st / (var * t.tnorm as f64).sqrt()).clamp(-1.0, 1.0) as f32 }
}

/// Лучшие места в прямоугольнике центров [x0, x1] × [y0, y1] (с подавлением соседей).
fn search(img: &Gray, t: &Template, x0: i32, y0: i32, x1: i32, y1: i32, keep: usize) -> Vec<(f32, i32, i32)> {
    search_masked(img, t, [x0, y0, x1, y1], keep, |_, _| true)
}

fn search_masked(img: &Gray, t: &Template, [x0,y0,x1,y1]: [i32;4], keep: usize,
    allowed: impl Fn(i32,i32) -> bool + Sync) -> Vec<(f32, i32, i32)> {
    let r = t.r as i32;
    let (x0, y0) = (x0.max(r), y0.max(r));
    let (x1, y1) = (x1.min(img.w as i32 - 1 - r), y1.min(img.h as i32 - 1 - r));
    if x0 > x1 || y0 > y1 {
        return vec![];
    }
    let rows: Vec<i32> = (y0..=y1).collect();
    let scan = |part: &[i32]| {
        let mut v = Vec::with_capacity(part.len() * (x1 - x0 + 1) as usize);
        for &y in part {
            for x in x0..=x1 {
                if allowed(x, y) {
                    v.push((ncc(img, t, x, y), x, y));
                }
            }
        }
        v
    };
    // мелкий поиск (уточнение 7×7) — здесь же: запуск потоков стоил дороже самого поиска;
    // крупный — частями в постоянном пуле. Порядок строк тот же, поэтому и результат тот же.
    let positions = rows.len() * (x1 - x0 + 1) as usize;
    let mut all: Vec<(f32, i32, i32)> = if positions < POOL_MIN_POSITIONS {
        scan(&rows)
    } else {
        let chunk = rows.len().div_ceil(crate::pool::parts()).max(1);
        let parts: Vec<&[i32]> = rows.chunks(chunk).collect();
        crate::pool::run(parts.len(), &|i| scan(parts[i])).into_iter().flatten().collect()
    };
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<(f32, i32, i32)> = Vec::new();
    let sep = (r / 2).max(2);
    for c in all {
        if out.iter().all(|o| (o.1 - c.1).abs() > sep || (o.2 - c.2).abs() > sep) {
            out.push(c);
            if out.len() >= keep {
                break;
            }
        }
    }
    out
}

/// Поправка до долей пикселя по параболе через три точки.
fn subpixel(img: &Gray, t: &Template, x: i32, y: i32) -> (f32, f32) {
    let r = t.r as i32;
    let ok = |xx: i32, yy: i32| xx >= r && yy >= r && xx < img.w as i32 - r && yy < img.h as i32 - r;
    let fit = |a: f32, b: f32, c: f32| {
        let d = a - 2.0 * b + c;
        if d.abs() < 1e-6 { 0.0 } else { (0.5 * (a - c) / d).clamp(-0.5, 0.5) }
    };
    let c = ncc(img, t, x, y);
    let fx = if ok(x - 1, y) && ok(x + 1, y) { fit(ncc(img, t, x - 1, y), c, ncc(img, t, x + 1, y)) } else { 0.0 };
    let fy = if ok(x, y - 1) && ok(x, y + 1) { fit(ncc(img, t, x, y - 1), c, ncc(img, t, x, y + 1)) } else { 0.0 };
    (x as f32 + fx, y as f32 + fy)
}

#[derive(Clone, Copy)]
pub(crate) struct Minimap<'a> {
    pub gray: &'a Gray,
    pub phase: (f32, f32),
    pub bearing: Option<f32>,
    pub center: (f32, f32),
    pub scale: f32,
}

impl Minimap<'_> {
    pub(crate) fn center_covered(self, geometry: Geometry) -> bool {
        let (x, y) = self.center;
        covered_center(self.gray, x * self.scale, y * self.scale, self.scale, geometry).is_some()
    }
}

pub struct Locator {
    pub reference: Reference,
    pub geometry: Geometry,
    last: Option<PlayerPose>,
    misses: u32,
}

impl Locator {
    pub fn new(reference: Reference, geometry: Geometry) -> Locator {
        Locator { reference, geometry, last: None, misses: 0 }
    }

    pub fn reset(&mut self) {
        self.last = None;
        self.misses = 0;
    }

    /// Внешний фильтр отверг позицию. Следующий поиск нельзя привязывать к выбросу.
    pub(crate) fn seed(&mut self, pose: Option<PlayerPose>) {
        self.last = pose;
        self.misses = 0;
    }

    /// Уточнение кандидата (центр в пикселях уровня `from`) на уровнях мельче, до L=2.
    fn refine(&self, tpl: &mut Templates, heading: f32, from: usize, x: i32, y: i32) -> Option<(f32, f32, f32)> {
        let (mut x, mut y, mut l) = (x, y, from);
        let mut score = -1.0;
        while l > 2 {
            let nl = l / 2;
            let t = tpl.get(heading, nl, &self.geometry, self.reference.level(nl).w)?;
            let (nx, ny) = (((x as f32 + 0.5) * 2.0 - 0.5).round() as i32, ((y as f32 + 0.5) * 2.0 - 0.5).round() as i32);
            let best = search_masked(self.reference.match_image(nl, tpl.zoom), &t, [nx - 3, ny - 3, nx + 3, ny + 3], 1,
                |x,y| nl != 2 || self.reference.on_map(2. * x as f32 + 1., 2. * y as f32 + 1.));
            let b = best.first()?;
            (score, x, y, l) = (b.0, b.1, b.2, nl);
        }
        let t = tpl.get(heading, 2, &self.geometry, self.reference.level(2).w)?;
        let (fx, fy) = subpixel(self.reference.match_image(2, tpl.zoom), &t, x, y);
        let (u,v) = ((fx + 0.5) * 2.0, (fy + 0.5) * 2.0);
        if !self.reference.on_map(u, v) {
            return Some((score, 2. * x as f32 + 1., 2. * y as f32 + 1.));
        }
        Some((score, u, v))
    }

    /// minimap — захват области мини-карты; cx, cy — центр круга в ней (пиксели эталона 1080p);
    /// s = min(W/1920, H/1080) окна игры; hint — известная позиция (например, «Я здесь»).
    pub fn locate(&mut self, minimap: &Frame, cx: f32, cy: f32, s: f32, hint: Option<&PlayerPose>) -> LocateResult {
        let gray = Gray::from_frame(minimap);
        let phase = compass::phase(&gray, cx * s, cy * s, s);
        self.locate_prepared(&gray, phase, cx, cy, s, hint)
    }

    /// То же, что `locate`, но яркость кадра и фаза компаса уже посчитаны (поток позиции считает их
    /// каждый кадр сам: `Gray::from_frame(minimap)` и `compass::phase(&gray, cx·s, cy·s, s)`).
    pub fn locate_prepared(&mut self, gray: &Gray, phase: (f32, f32), cx: f32, cy: f32, s: f32, hint: Option<&PlayerPose>)
                           -> LocateResult {
        self.locate_view(Minimap { gray, phase, bearing: None, center: (cx, cy), scale: s }, hint, 1., false)
    }

    pub(crate) fn locate_view(&mut self, view: Minimap<'_>, hint: Option<&PlayerPose>, zoom: f32, nearby_only: bool) -> LocateResult {
        let t0 = Instant::now();
        let Minimap { gray, phase: (ang, ring), center: (cx, cy), scale: s, .. } = view;
        let mut filtered;
        let (gray, div) = if ring >= compass::RING_VISIBLE && zoom > 2. && self.reference.walls.is_some() {
            // Пиксель эталона при этом увеличении занимает несколько пикселей
            // экрана. Сглаживаем, чтобы не пропустить стену между отсчётами.
            let div = ((s * zoom).round() as usize).clamp(1, 8).min(gray.w.min(gray.h).max(1));
            filtered = gray.clone();
            for p in &mut filtered.data { *p = wall_strength(*p); }
            if div > 1 { filtered = filtered.downscale(div); }
            (&filtered, div as f32)
        } else { (gray, 1.) };
        let center = |c: f32| if div == 1. { c * s } else { (c * s + 0.5) / div - 0.5 };
        let mut diag = (0.0f32, false);
        let done = |me: &mut Locator, pose: Option<PlayerPose>, status: String, score: f32, vis: bool, diag: (f32, bool)| {
            if pose.is_some() {
                me.misses = 0;
                me.last = pose.clone();
            } else {
                me.misses += 1;
            }
            LocateResult { pose, status, score, second: diag.0, global: diag.1, ms: t0.elapsed().as_secs_f64() * 1000.0, ring_visible: vis }
        };
        if ring < compass::RING_VISIBLE {
            return done(self, None, crate::t!("Мини-карты не видно", "Minimap not visible").into(), ring, false, diag);
        }
        // В тоннелях светлые области принадлежат самой схеме. На поверхности
        // при известной позиции достаточно локального поиска с круглой маской.
        let cover = if self.reference.tunnels.is_none() {
            covered_center(gray, center(cx), center(cy), s, self.geometry)
        } else { None };
        let prev = hint.cloned().or_else(|| self.last.clone()).filter(|_| self.misses < 4);
        // Для первого поиска важна каждая видимая улица. Закрываем круг
        // до ближайшего края, за ним отсеиваем продолжение заливки по яркости.
        let (center_mask, cover_light) = match cover {
            Some(c) if prev.is_none() => (c.inner, Some(c.light)),
            Some(c) => (c.radius, None),
            None => (self.geometry.center_mask, None),
        };
        let mut tpl = Templates {
            gray, cx: center(cx), cy: center(cy), s: s / div, zoom,
            center_mask, cover_light, items: Vec::new(),
        };
        let cands = compass::candidates(ang);
        let bearing = view.bearing.filter(|_| self.reference.tunnels.is_some());

        let mut best: Option<(f32, f32, f32, f32)> = None; // score, x, y, heading
        let mut all: Vec<(f32, f32, f32)> = Vec::new(); // все уточнённые кандидаты: score, x, y
        fn consider(best: &mut Option<(f32, f32, f32, f32)>, all: &mut Vec<(f32, f32, f32)>, r: Option<(f32, f32, f32)>, h: f32) {
            if let Some((sc, x, y)) = r {
                all.push((sc, x, y));
                if best.is_none_or(|b| sc > b.0) {
                    *best = Some((sc, x, y, h));
                }
            }
        }
        if let Some(p) = &prev {
            // На улице сначала проверяем угол по буквам компаса. Если буквы
            // не видны или не совпали с дорогами, остаются прежние варианты.
            let hs: Vec<f32> = match (bearing, view.bearing.map(f64::from).or(p.heading)) {
                (Some(h), _) => vec![h],
                (None, Some(h)) => {
                    let first = compass::nearest(&cands, h as f32);
                    std::iter::once(first).chain(cands.iter().copied().filter(|c| *c != first)).collect()
                }
                (None, None) => cands.to_vec(),
            };
            let l = if zoom > 2. { 4 } else { 8 };
            let anchor = (p.x, p.y);
            // За лестницей контуры новой схемы могут совсем не совпадать со старой.
            // Проверяем то же небольшое окно на разрешённых этажах до отбора лучшего места.
            let floors = if zoom > 2. && self.reference.tunnels.is_some() {
                crate::sewer::projections(p.x as f32, p.y as f32).map(|a| a.map(|(u, v)| (u as f64, v as f64)))
            } else { None };
            let centers = floors.as_ref().map_or(std::slice::from_ref(&anchor), |a| a.as_slice());
            for h in hs {
                let Some(t) = tpl.get(h, l, &self.geometry, self.reference.level(l).w) else { continue };
                let radius = if zoom > 2. { 28. } else if self.reference.tunnels.is_some() { 56. } else if nearby_only { 160. } else { LOCAL_RADIUS };
                let rad = (radius / l as f32) as i32;
                let img = self.reference.match_image(l, zoom);
                let occupancy = self.reference.level(l);
                for &(u, v) in centers {
                    if floors.is_some() && !self.reference.in_region(u as f32, v as f32) { continue; }
                    let (px, py) = ((u / l as f64) as i32, (v / l as f64) as i32);
                    for c in search_masked(img, &t, [px - rad, py - rad, px + rad, py + rad], if zoom > 2. { 5 } else { 2 },
                        |x,y| self.reference.tunnels.is_none() || occupancy.at(x as usize, y as usize) > 6.) {
                        let result = self.refine(&mut tpl, h, l, c.1, c.2);
                        consider(&mut best, &mut all, result.filter(|r| self.reference.contains(r.1, r.2)), h);
                    }
                }
                // После поворота камеры >45° ближайший по компасу курс может
                // давать убедительное, но далёкое совпадение в соседнем тоннеле.
                if best.is_some_and(|b| b.0 >= GOOD_SCORE && (self.reference.tunnels.is_none()
                    || (b.0 >= 0.82 && (b.1 - p.x as f32).hypot(b.2 - p.y as f32) < 36.))) {
                    break;
                }
            }
        }
        let local_found = best.is_some_and(|b| b.0 >= MIN_SCORE && b.0 - runner_up(&self.reference, &all, b, zoom) >= LOCAL_MARGIN);
        if !local_found && !nearby_only && (cover.is_none() || prev.is_none()) {
            diag.1 = true;
            let tg = Instant::now();
            // При увеличенной схеме шаг 16 оставил бы лишь несколько точек шаблона.
            let l = if zoom > 2. { 4 } else { 16 };
            for h in cands.into_iter().filter(|&h| bearing.is_none_or(|b| h == b)) {
                let img = self.reference.match_image(l, zoom);
                let occupancy = self.reference.level(l);
                let Some(t) = tpl.get(h, l, &self.geometry, img.w) else { continue };
                let candidates = if let Some(areas) = &self.reference.tunnels {
                    let mut candidates = Vec::new();
                    for &[x0, y0, x1, y1] in areas {
                        let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(|v| (v / l as f32) as i32);
                        // В узких коридорах нужен шаг 4 ед. Отсеиваем пустые клетки
                        // до корреляции, не теряя проходы на грубом уровне.
                        candidates.extend(search_masked(img, &t, [x0, y0, x1, y1], GLOBAL_KEEP,
                            |x,y| zoom <= 2. || occupancy.at(x as usize, y as usize) > 6.));
                    }
                    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
                    candidates.truncate(GLOBAL_KEEP * 2);
                    candidates
                } else {
                    search(img, &t, 0, 0, img.w as i32, img.h as i32, GLOBAL_KEEP)
                };
                for c in candidates {
                    let result = self.refine(&mut tpl, h, l, c.1, c.2);
                    consider(&mut best, &mut all, result.filter(|r| self.reference.contains(r.1, r.2)), h);
                }
            }
            crate::perf::STATS.add("привязка·глобальная", tg.elapsed().as_secs_f64() * 1000.0);
        }
        if let Some(b) = best {
            diag.0 = runner_up(&self.reference, &all, b, zoom);
        }
        let unambiguous = if diag.1 && cover.is_some() {
            // При перекрытом центре остаётся узкая полоса улиц. Без прежней
            // позиции нужны и сильное совпадение, и уверенный отрыв от второго места.
            best.is_some_and(|b| b.0 >= GOOD_SCORE && b.0 - diag.0 >= LOCAL_MARGIN)
        } else if diag.1 {
            best.is_some_and(|b| b.0 >= GLOBAL_MIN && b.0 - diag.0 >= GLOBAL_MARGIN)
        } else {
            local_found
        };
        match best {
            Some((sc, x, y, h)) if sc >= MIN_SCORE && unambiguous && self.reference.contains(x, y) => {
                // Сравниваем этажи и при локальном поиске. Без этого прошлый
                // этаж мог удерживать привязку даже после спуска на следующий.
                let mut pos = (x, y);
                if self.reference.tunnels.is_some()
                    && let Some(points) = crate::sewer::projections(x, y)
                    && let Some(t) = tpl.get(h, 2, &self.geometry, self.reference.level(2).w)
                {
                    let img = self.reference.match_image(2, zoom);
                    let scores = points.map(|(u, v)| {
                        if !self.reference.contains(u, v) { return f32::NEG_INFINITY; }
                        let (x, y) = ((u / 2.) as i32, (v / 2.) as i32);
                        search(img, &t, x, y, x, y, 1).first().map_or(-1., |s| s.0)
                    });
                    // Одинаковые туннели дают почти равные оценки. Сохраняем
                    // прошлый этаж, пока в кадре не появятся отличия.
                    let mut k = prev.as_ref().and_then(|p| {
                        crate::sewer::central_floor(p.x, p.y)
                    }).unwrap_or(0);
                    for i in 0..points.len() {
                        if scores[i] > scores[k] + 0.004 {
                            k = i;
                        }
                    }
                    pos = points[k];
                }
                let mut pose = PlayerPose::at(pos.0 as f64, pos.1 as f64);
                pose.heading = Some(h as f64);
                pose.source = "minimap".into();
                pose.minimap_zoom = zoom;
                pose.confidence = ((sc - MIN_SCORE) / (1.0 - MIN_SCORE)).clamp(0.0, 1.0) as f64;
                done(self, Some(pose), crate::tf!("По мини-карте · совпадение {sc:.2}", "From the minimap · match {sc:.2}"), sc, true, diag)
            }
            other => {
                let sc = other.map_or(0.0, |b| b.0);
                done(self, None, crate::t!("Ищу совпадение улиц…", "Matching streets…").into(), sc, true, diag)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Прежний ncc — по одной точке, с индексом на каждую. Эталон для нового обхода по отрезкам.
    fn ncc_pointwise(img: &Gray, t: &Template, x: i32, y: i32) -> f32 {
        let (mut s1, mut s2, mut st) = (0.0f64, 0.0f64, 0.0f64);
        for &(dx, dy, tv) in &t.pts {
            let v = img.data[(y + dy) as usize * img.w + (x + dx) as usize] as f64;
            s1 += v;
            s2 += v * v;
            st += tv as f64 * v;
        }
        let n = t.pts.len() as f64;
        let var = s2 - s1 * s1 / n;
        if var <= n * MIN_STD * MIN_STD { -1.0 } else { (st / (var * t.tnorm as f64).sqrt()).clamp(-1.0, 1.0) as f32 }
    }

    /// Прежний search: тот же обход, без потоков (порядок строк тот же, что был у потоков по частям).
    fn search_pointwise(img: &Gray, t: &Template, x0: i32, y0: i32, x1: i32, y1: i32, keep: usize) -> Vec<(f32, i32, i32)> {
        let r = t.r as i32;
        let (x0, y0) = (x0.max(r), y0.max(r));
        let (x1, y1) = (x1.min(img.w as i32 - 1 - r), y1.min(img.h as i32 - 1 - r));
        let mut all = vec![];
        for y in y0..=y1 {
            for x in x0..=x1 {
                all.push((ncc_pointwise(img, t, x, y), x, y));
            }
        }
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut out: Vec<(f32, i32, i32)> = Vec::new();
        let sep = (r / 2).max(2);
        for c in all {
            if out.iter().all(|o| (o.1 - c.1).abs() > sep || (o.2 - c.2).abs() > sep) {
                out.push(c);
                if out.len() >= keep {
                    break;
                }
            }
        }
        out
    }

    fn fixture() -> (Reference, Gray, f32, f32) {
        let shot = crate::map_tests::screen();
        // область мини-карты по умолчанию (cx 190, cy 142, r 74, запас 18), скриншот 1919×1079 → s≈1
        let crop = shot.crop(98, 50, 282, 234);
        (crate::map_tests::city(), Gray::from_frame(&crop), 92.0, 92.0)
    }

    #[test]
    fn ncc_runs_match_pointwise() {
        let (reference, gray, cx, cy) = fixture();
        let g = Geometry::default();
        let (ang, _) = compass::phase(&gray, cx, cy, 1.0);
        let mut checked = 0;
        for h in compass::candidates(ang) {
            for l in [2, 4, 8, 16] {
                let img = reference.level(l);
                let Some(t) = template(&gray, (cx, cy), 1.0, h, l, &g, img.w, None) else { continue };
                let r = t.r as i32;
                let step = (img.w as i32 / 37).max(1);
                for y in (r..img.h as i32 - r).step_by(step as usize) {
                    for x in (r..img.w as i32 - r).step_by(step as usize) {
                        assert_eq!(ncc(img, &t, x, y).to_bits(), ncc_pointwise(img, &t, x, y).to_bits(), "L{l} h{h} ({x},{y})");
                        checked += 1;
                    }
                }
                // крайние допустимые позиции
                for (x, y) in [(r, r), (img.w as i32 - 1 - r, img.h as i32 - 1 - r), (r, img.h as i32 - 1 - r)] {
                    assert_eq!(ncc(img, &t, x, y).to_bits(), ncc_pointwise(img, &t, x, y).to_bits());
                }
            }
        }
        assert!(checked > 1000);
    }

    #[test]
    fn search_matches_pointwise() {
        let (reference, gray, cx, cy) = fixture();
        let g = Geometry::default();
        let (ang, _) = compass::phase(&gray, cx, cy, 1.0);
        for h in compass::candidates(ang) {
            // по всей карте на 1/16 (крупный поиск — в пуле), рядом с позицией на 1/8 и 7×7 на 1/2
            let img = reference.level(16);
            let t = template(&gray, (cx, cy), 1.0, h, 16, &g, img.w, None).unwrap();
            assert_eq!(search(img, &t, 0, 0, img.w as i32, img.h as i32, GLOBAL_KEEP),
                       search_pointwise(img, &t, 0, 0, img.w as i32, img.h as i32, GLOBAL_KEEP));
            let img = reference.level(8);
            let t = template(&gray, (cx, cy), 1.0, h, 8, &g, img.w, None).unwrap();
            assert_eq!(search(img, &t, 240 - 56, 400 - 56, 240 + 56, 400 + 56, 2), search_pointwise(img, &t, 240 - 56, 400 - 56, 240 + 56, 400 + 56, 2));
            let img = reference.level(2);
            let t = template(&gray, (cx, cy), 1.0, h, 2, &g, img.w, None).unwrap();
            assert_eq!(search(img, &t, 956, 1593, 962, 1599, 1), search_pointwise(img, &t, 956, 1593, 962, 1599, 1));
        }
    }

    #[test]
    fn uniform_cover_keeps_outer_ring_for_template() {
        // Все восемь лучей доходят до кольца, но маска не должна закрыть весь круг.
        let mut gray = Gray::new(184, 184);
        gray.data.fill(200.);
        let g = Geometry::default();
        let cover = covered_center(&gray, 92., 92., 1., g).expect("заливка не найдена");
        assert!(cover.radius <= g.radius * 0.75, "{}", cover.radius);
    }
}
