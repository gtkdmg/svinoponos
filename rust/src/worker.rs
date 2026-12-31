//! Фоновое чтение экрана тремя независимыми потоками (как в Python-версии, с исправлениями из профилирования):
//!   * позиция: мини-карта ~25 раз в секунду, курс по кольцу каждый кадр, привязка по улицам, когда картинка
//!     изменилась (или раз в секунду); плавность между замерами — дело показа (см. track);
//!   * награды: дешёвое сравнение кадров ~10 раз в секунду, OCR только по новой строке; результат OCR
//!     обрабатывается сразу, как только готов (без ожидания следующего шага цикла);
//!   * UID: раз в 2 секунды, после подтверждения — раз в 20 секунд.
//! Когда окно игры не активно — пауза. Кадры живут только в памяти.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::collect::{ChangeGate, reward_lines};
use crate::config::Region;
use crate::frame::{Frame, Gray};
use crate::locator::Locator;
use crate::navigation::{PlayerPose, shortest_turn};
use crate::ocr::Ocr;
use crate::perf::{self, STATS};
use crate::winapi::{self, GameWindow, Grabber};
use crate::{GAME_PROCESS, compass};

/// сколько раз пробуем взять позицию с экрана карты за одно открытие и как часто
const MAP_TRIES: u32 = 4;
const MAP_RETRY_PERIOD: f64 = 0.8;
/// Попытка по экрану карты стоит ~0,3 с на 4 потоках, а удачны из них единицы (журнал игры: 11 из ~1460):
/// мини-карта пропадает и в меню, диалогах, роликах. Поэтому первая попытка — только когда мини-карты
/// нет дольше MAP_FIRST_AFTER (на экране карты игрок стоит секунды), и не больше MAP_MAX_FAILS
/// неудачных попыток за одно скрытие.
const MAP_FIRST_AFTER: f64 = 0.4;
const MAP_MAX_FAILS: u32 = 2;
/// Видимость мини-карты меняется, только если новое состояние держится столько кадров подряд
/// (одиночный кадр с меньшей/большей корреляцией кольца не сбрасывает попытки по экрану карты).
const VISIBLE_FRAMES: u32 = 2;
pub const REWARD_PERIOD: Duration = Duration::from_millis(100);
pub const IDLE_PERIOD: Duration = Duration::from_millis(120);
/// Игрок стоит, но мини-карта видна: чаще, чем IDLE_PERIOD, иначе начало поворота заметно запаздывает.
pub const STILL_PERIOD: Duration = Duration::from_millis(80);
pub const IDLE_AFTER: f64 = 0.6;
pub const SIGNATURE: usize = 48;
pub const MOVED_DIFF: f32 = 2.0;
pub const FIX_MAX_AGE: f64 = 1.0;
pub const RETRY_AFTER_MISS: f64 = 0.25;
/// Наибольшая пауза между попытками привязки после промахов подряд (0,25 → 0,5 → 1 → 2 с).
pub const RETRY_MAX: f64 = 2.0;
/// Картинка мини-карты «сильно изменилась» (вышли из здания, загрузилась новая местность): средняя
/// разница радиального профиля яркости, уровней 0..255. Профиль не зависит от поворота камеры.
pub const STRONG_CHANGE: f32 = 8.0;
pub const HIDDEN_GRACE: f64 = 1.5;
/// пауза после «пустого» чтения уведомления (в Python было 0,6 с)
pub const EMPTY_QUIET: f64 = 0.2;
/// Пустое чтение полосы — перечитать ту же рамку ещё раз через эти паузы. Одиночное уведомление
/// (посылка) даёт мало новых ярких точек: детектор срабатывает один раз, на появлении значка, когда
/// текст ещё не проявился, и потом молчит — строка уже на экране и больше не меняется.
/// Сцена движется (полёт, бег с поворотом камеры): детектор новых строк молчит, поэтому колонку
/// уведомлений читаем по таймеру — не чаще этого — и только её верх, где появляются награды.
pub const MOTION_SCAN_EVERY: Duration = Duration::from_millis(600);
pub const MOTION_SCAN_H: usize = 640;
/// метка задания «чтение в движении» вместо номера строки
const SCAN_ROW: usize = usize::MAX;
pub const RECHECK_AFTER: [Duration; 3] = [Duration::from_millis(250), Duration::from_millis(450), Duration::from_millis(700)];

#[derive(Debug, Clone)]
pub enum Event {
    Focus(Option<GameWindow>),
    Uid(String),
    UidUnreadable,
    /// позиция, совпадение и время снятия кадра (по нему автоотметка сопоставляет позиции с
    /// уведомлениями: окно программы в фоне может обрабатывать события с опозданием)
    Pose(PlayerPose, f32, Instant),
    /// курс по кольцу компаса и время снятия кадра
    Heading(f64, Instant),
    MinimapVisible(bool),
    /// строки-награды, когда заметили новую строку, когда закончили OCR
    Reward { lines: Vec<String>, detected: Instant, read: Instant },
    State(&'static str, String),
    Perf(String),
}

struct Shared {
    running: AtomicBool,
    win: Mutex<Option<GameWindow>>,
    hud_hidden: AtomicBool,
    mode: Mutex<crate::sewer::Mode>,
}

pub struct Worker {
    pub events: Receiver<Event>,
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

/// Отправитель событий: в очередь главному окну и сразу — в `sink`.
#[derive(Clone)]
struct Events {
    tx: Sender<Event>,
    sink: Arc<dyn Fn(&Event) + Send + Sync>,
}

impl Events {
    fn send(&self, e: Event) -> Result<(), std::sync::mpsc::SendError<Event>> {
        let copy = e.clone();
        let r = self.tx.send(e);
        (self.sink)(&copy);
        r
    }
}

fn region_of(cfg: &Value, path: &[&str]) -> Option<Region> {
    let mut v = cfg;
    for p in path {
        v = &v[*p];
    }
    let g = |k: &str| v.get(k).and_then(Value::as_f64).map(|f| f as i64);
    Some(Region::new(g("x")?, g("y")?, g("w")?, g("h")?))
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

impl Worker {
    /// cfg — снимок config.json; locator — с загруженной эталонной картой.
    pub fn start(cfg: Value, locator: Locator) -> Worker {
        Worker::start_with(cfg, locator, |_| {})
    }

    /// То же; `sink` видит каждое событие сразу, в потоке чтения, — чтобы наложения не ждали главного окна.
    pub fn start_with(cfg: Value, locator: Locator, sink: impl Fn(&Event) + Send + Sync + 'static) -> Worker {
        let (tx, rx) = channel();
        let tx = Events { tx, sink: Arc::new(sink) };
        let shared = Arc::new(Shared { running: AtomicBool::new(true), win: Mutex::new(None), hud_hidden: AtomicBool::new(false),
            mode: Mutex::new(crate::sewer::Mode::from_config(&cfg)) });
        let mut threads = Vec::new();
        {
            let (s, t, c) = (shared.clone(), tx.clone(), cfg.clone());
            threads.push(std::thread::Builder::new().name("position".into()).spawn(move || position_loop(s, t, c, locator)).unwrap());
        }
        {
            let (s, t, c) = (shared.clone(), tx.clone(), cfg.clone());
            threads.push(std::thread::Builder::new().name("rewards".into()).spawn(move || reward_loop(s, t, c)).unwrap());
        }
        {
            let (s, t, c) = (shared.clone(), tx, cfg);
            threads.push(std::thread::Builder::new().name("uid".into()).spawn(move || uid_loop(s, t, c)).unwrap());
        }
        Worker { events: rx, shared, threads }
    }

    pub fn set_tracking_mode(&self, mode: crate::sewer::Mode) {
        *self.shared.mode.lock().unwrap() = mode;
    }

    pub fn stop(&mut self) {
        self.shared.running.store(false, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}

// ---------------------------------------------------------------------------- позиция

fn signature(gray: &Gray, cx: f32, cy: f32, r: f32) -> Vec<f32> {
    // миниатюра круга без центра с персонажем: изменилась — нужна привязка
    let n = SIGNATURE;
    let mut out = Vec::with_capacity(n * n);
    let c = n as f32 / 2.0;
    for v in 0..n {
        for u in 0..n {
            let (du, dv) = ((u as f32 + 0.5 - c) / c, (v as f32 + 0.5 - c) / c);
            let rr = du.hypot(dv);
            if !(0.28..=0.95).contains(&rr) {
                continue;
            }
            out.push(gray.sample(cx + du * r, cy + dv * r).unwrap_or(0.0));
        }
    }
    out
}

/// Средняя яркость круга мини-карты по 8 кольцам (без центра со стрелкой) — не меняется при повороте камеры.
pub fn radial_profile(gray: &Gray, cx: f32, cy: f32, r: f32) -> [f32; 8] {
    let mut out = [0.0f32; 8];
    for (k, o) in out.iter_mut().enumerate() {
        let rr = r * (0.28 + 0.67 * (k as f32 + 0.5) / 8.0);
        let mut sum = 0.0;
        for a in 0..32 {
            let (sn, cs) = (a as f32 * std::f32::consts::TAU / 32.0).sin_cos();
            sum += gray.sample(cx + rr * cs, cy + rr * sn).unwrap_or(0.0);
        }
        *o = sum / 32.0;
    }
    out
}

/// Пауза перед новой попыткой привязки после промахов подряд: 0,25 → 0,5 → 1 → 2 с. Пока позиция
/// потеряна (в здании, мини-карта перекрыта), каждая попытка — поиск по всей карте (~0,1 с CPU),
/// раньше он шёл 4 раза в секунду. Сбрасывается удачей или сильным изменением картинки.
#[derive(Default, Debug)]
pub struct MissBackoff {
    streak: u32,
    profile: Option<[f32; 8]>,
}

impl MissBackoff {
    /// Сколько секунд ждать после последней попытки.
    pub fn delay(&self) -> f64 {
        match self.streak {
            0 => 0.0,
            n => (RETRY_AFTER_MISS * f64::from(1u32 << (n - 1).min(3))).min(RETRY_MAX),
        }
    }

    pub fn hit(&mut self) {
        self.streak = 0;
        self.profile = None;
    }

    pub fn miss(&mut self, profile: [f32; 8]) {
        self.streak += 1;
        self.profile = Some(profile);
    }

    /// Картинка сильно изменилась с последнего промаха — снова короткая пауза.
    pub fn observe(&mut self, profile: &[f32; 8]) {
        if let Some(p) = &self.profile {
            let d = p.iter().zip(profile).map(|(a, b)| (a - b).abs()).sum::<f32>() / 8.0;
            if d > STRONG_CHANGE && self.streak > 1 {
                self.streak = 1;
                self.profile = Some(*profile);
            }
        }
    }
}

fn compass_heading(phase: f32, bearing: Option<f32>, last: Option<f64>) -> Option<f64> {
    bearing.map(f64::from).or_else(|| last.map(|h| compass::nearest(&compass::candidates(phase), h as f32) as f64))
}

fn position_loop(sh: Arc<Shared>, tx: Events, cfg: Value, mut loc: Locator) {
    winapi::lower_thread_priority(-1);
    let mut grabber = Grabber::new();
    let base = Duration::from_millis(cfg["capture"]["interval_ms"].as_u64().unwrap_or(40).max(16));
    let circle = &cfg["minimap_circle"];
    let (ccx, ccy, cr) = (
        circle["cx"].as_f64().unwrap_or(190.0) as f32,
        circle["cy"].as_f64().unwrap_or(142.0) as f32,
        circle["r"].as_f64().unwrap_or(74.0) as f32,
    );
    let pad = 18.0;
    let (x0, y0) = ((ccx - cr - pad).max(0.0) as i64, (ccy - cr - pad).max(0.0) as i64);
    let size = (2.0 * (cr + pad)) as i64;
    let region = Region::new(x0, y0, size, size);
    let (gx, gy) = (ccx - x0 as f32, ccy - y0 as f32);
    loc.geometry.radius = cr;
    let mut loc = crate::sewer::Tracker::new(loc, crate::sewer::Offset::read(&crate::paths::map_tiles_dir()));

    let mut focused: Option<bool> = None;
    let mut mm_visible: Option<bool> = None;
    let mut hidden_since: Option<Instant> = None;
    let mut last_sig: Option<Vec<f32>> = None;
    let mut last_fix_at: Option<Instant> = None;
    let mut last_fix_ok = false;
    let mut last_activity = Instant::now();
    let mut heading: Option<f64> = None;
    // экран большой карты (M): позиция берётся один раз за открытие, если две попытки подряд согласны
    let mut map_done = false;
    let mut map_prev: Option<(f64, f64, Option<usize>)> = None;
    let mut map_tries = 0u32;
    let mut map_fails = 0u32;
    let mut map_last: Option<Instant> = None;
    let mut vis_pending = 0u32;
    let mut backoff = MissBackoff::default();

    while sh.running.load(Ordering::Relaxed) {
        let t0 = Instant::now();
        let mode = *sh.mode.lock().unwrap();
        if loc.set_mode(mode) {
            last_sig = None;
            last_fix_at = None;
            last_fix_ok = false;
            backoff = MissBackoff::default();
            (map_done, map_prev, map_tries, map_fails, map_last) = (false, None, 0, 0, None);
        }
        let win = winapi::foreground_game_window(GAME_PROCESS);
        *sh.win.lock().unwrap() = win;
        if Some(win.is_some()) != focused {
            focused = Some(win.is_some());
            perf::log(if win.is_some() { "tracking focus=game" } else { "tracking focus=paused" });
            let _ = tx.send(Event::Focus(win));
            if win.is_none() {
                let _ = tx.send(Event::State("paused", crate::t!("Пауза: окно игры не активно", "Paused: the game window is not active").into()));
                loc.reset();
                last_fix_at = None;
                last_fix_ok = false;
                (map_done, map_prev, map_tries, map_fails, map_last) = (false, None, 0, 0, None);
                backoff = MissBackoff::default();
                mm_visible = None;
                hidden_since = None;
                sh.hud_hidden.store(false, Ordering::Relaxed);
            }
        }
        let Some(w) = win else {
            std::thread::sleep(Duration::from_millis(300));
            continue;
        };
        let s = ((w.w as f64 / 1920.0).min(w.h as f64 / 1080.0)) as f32;
        let tg = Instant::now();
        let Some(shot) = grabber.grab(&region, &w) else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let captured = tg;
        STATS.add("мини-карта·захват", ms(tg));
        let gray = Gray::from_frame(&shot);
        let (cxs, cys) = (gx * s, gy * s);
        let tc = Instant::now();
        let (ang, ring) = compass::phase(&gray, cxs, cys, s);
        STATS.add("компас", ms(tc));
        let raw_visible = ring >= compass::RING_VISIBLE;
        // новое состояние видимости принимается, когда продержалось VISIBLE_FRAMES кадров подряд
        if mm_visible.is_some_and(|v| v != raw_visible) {
            vis_pending += 1;
        } else {
            vis_pending = 0;
        }
        if mm_visible.is_none() || vis_pending >= VISIBLE_FRAMES {
            vis_pending = 0;
            mm_visible = Some(raw_visible);
            let visible = raw_visible;
            let _ = tx.send(Event::MinimapVisible(visible));
            if visible {
                // Точка, распознанная на M, могла быть местом отправления:
                // между M и возвратом компаса проходит загрузка телепорта.
                if let Some(t) = hidden_since {
                    loc.minimap_hidden(t.elapsed());
                }
                last_sig = None;
                last_fix_at = None;
                hidden_since = None;
                (map_done, map_prev, map_tries, map_fails, map_last) = (false, None, 0, 0, None);
                backoff = MissBackoff::default();
                sh.hud_hidden.store(false, Ordering::Relaxed);
            } else {
                loc.reset();
                if loc.uncertain_layer() {
                    let _ = tx.send(Event::State("uncertain_layer", crate::t!("Мини-карты не видно", "Minimap not visible").into()));
                }
                hidden_since = Some(Instant::now());
            }
        }
        if mm_visible == Some(false) && hidden_since.is_some_and(|t| t.elapsed().as_secs_f64() > HIDDEN_GRACE) {
            sh.hud_hidden.store(true, Ordering::Relaxed);
        }
        // кадр, где видимость только меняется (ещё не подтверждена), пропускаем
        let visible = mm_visible == Some(true) && raw_visible;
        let hidden = mm_visible == Some(false) && !raw_visible;
        if visible {
            // На улице кольцо тоже повторяется каждые 90°. Когда буквы
            // различимы, они важнее ближайшего к прошлому угла.
            let bearing = compass::bearing(&gray, cxs, cys, s, (ang, ring));
            let h_now = compass_heading(ang, bearing, heading);
            let sig = signature(&gray, cxs, cys, cr * s);
            let changed = last_sig.as_ref().is_none_or(|p| {
                p.len() != sig.len() || p.iter().zip(&sig).map(|(a, b)| (a - b).abs()).sum::<f32>() / sig.len() as f32 > MOVED_DIFF
            });
            if changed || matches!((heading, h_now), (Some(a), Some(b)) if shortest_turn(a, b).abs() > 0.6) {
                last_activity = Instant::now();
            }
            let age = last_fix_at.map_or(f64::INFINITY, |t| t.elapsed().as_secs_f64());
            // Сразу подтверждаем переход следующим кадром. Промах без движения
            // повторяем по таймеру, иначе у лестницы до повтора проходила секунда.
            let mut due = changed || age >= FIX_MAX_AGE || loc.confirming() || !last_fix_ok;
            let profile = if last_fix_ok { None } else { Some(radial_profile(&gray, cxs, cys, cr * s)) };
            if let Some(p) = &profile {
                backoff.observe(p);
                if !loc.confirming() && age < loc.retry_delay(backoff.delay()) {
                    due = false;
                }
            }
            // При развороте не задерживаем метки до конца поиска позиции.
            // Слабое чтение кольца сначала проверяем по самой карте.
            let early = bearing.filter(|&b| heading.is_some_and(|h| shortest_turn(h, b as f64).abs() > 3.0));
            if let Some(h) = early {
                let _ = tx.send(Event::Heading(h as f64, captured));
            }
            let mut fixed = false;
            if due {
                last_fix_at = Some(Instant::now());
                let tl = Instant::now();
                // яркость и фаза компаса этого кадра уже посчитаны выше — не считать второй раз
                let res = loc.locate_view(crate::locator::Minimap {
                    gray: &gray, phase: (ang, ring), bearing, center: (gx, gy), scale: s,
                });
                STATS.add("привязка", ms(tl));
                // Во время расчёта пользователь мог закрепить другой этаж.
                // Старый результат не отправляем ни карте, ни наложениям.
                if mode != *sh.mode.lock().unwrap() { continue; }
                last_fix_ok = res.pose.as_ref().is_some_and(|p| p.source != "relative");
                if last_fix_ok {
                    backoff.hit();
                } else {
                    backoff.miss(profile.unwrap_or_else(|| radial_profile(&gray, cxs, cys, cr * s)));
                }
                last_sig = Some(sig);
                if let Some(p) = res.pose {
                    heading = p.heading;
                    let _ = tx.send(Event::Pose(p, res.score, captured));
                    let _ = tx.send(Event::State("tracking", res.status));
                    fixed = true;
                } else {
                    let key = if loc.uncertain_layer() { "uncertain_layer" } else { "no_pose" };
                    let _ = tx.send(Event::State(key, res.status));
                }
            }
            if !fixed {
                if let Some(h) = h_now {
                    heading = Some(h);
                    if early.is_none() {
                        let _ = tx.send(Event::Heading(h, captured));
                    }
                }
            }
        }
        let hidden_long = hidden_since.is_some_and(|t| t.elapsed().as_secs_f64() >= MAP_FIRST_AFTER);
        if hidden && hidden_long && !map_done && map_tries < MAP_TRIES && map_fails < MAP_MAX_FAILS
            && map_last.is_none_or(|t| t.elapsed().as_secs_f64() >= MAP_RETRY_PERIOD) {
            // мини-карты нет: возможно, открыт экран карты — он даёт точную позицию
            map_last = Some(Instant::now());
            map_tries += 1;
            if let Some(screen) = grabber.grab_rect(w.x as i32, w.y as i32, w.w as i32, w.h as i32) {
                let tm = Instant::now();
                let shot_at = tm;
                let fix = loc.fullmap(&screen);
                if mode != *sh.mode.lock().unwrap() { continue; }
                if fix.is_none() { map_prev = None; }
                STATS.add("карта·привязка", ms(tm));
                if let Some((mut pose, score)) = fix {
                    let (x, y, floor) = (pose.x, pose.y, pose.floor);
                    if map_prev.is_some_and(|(px, py, prev)| prev == floor && (x - px).abs() + (y - py).abs() < 25.0) {
                        // На M стрелка показывает персонажа. При небольшом угле
                        // между ним и камерой сохраняем курс компаса для навигации.
                        if pose.heading.is_none() || matches!((heading, pose.heading), (Some(h), Some(a)) if shortest_turn(h, a).abs() < 45.) {
                            pose.heading = heading;
                        }
                        heading = pose.heading;
                        loc.accept(&pose, score);
                        map_done = true;
                        let _ = tx.send(Event::Pose(pose, score, shot_at));
                        let _ = tx.send(Event::State("tracking", crate::tf!("Позиция взята с экрана карты · совпадение {score:.2}", "Position taken from the map screen · match {score:.2}")));
                    }
                    map_prev = Some((x, y, floor));
                } else {
                    map_fails += 1;
                }
            }
            if !map_done {
                let _ = tx.send(Event::State("no_pose", crate::t!("Мини-карты не видно — откройте карту (M), чтобы уточнить позицию", "Minimap not visible: open the map (M) to refine the position").into()));
            }
        }
        if let Some(line) = STATS.maybe_report() {
            let _ = tx.send(Event::Perf(line));
        }
        let idle = last_activity.elapsed().as_secs_f64() > IDLE_AFTER;
        let period = if mm_visible != Some(true) { IDLE_PERIOD } else if idle { STILL_PERIOD.max(base) } else { base };
        if let Some(rest) = period.checked_sub(t0.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}

// ---------------------------------------------------------------------------- награды

struct Job {
    strip: Frame,
    detected: Instant,
    key: (usize, usize),
    /// откуда вырезана полоса — для повторного чтения
    turn: usize,
    bx: (usize, usize, usize, usize),
    /// сколько повторов уже было
    tries: usize,
}

/// Ответ OCR с данными задания (без самой картинки).
struct Done {
    lines: Result<Vec<String>, String>,
    detected: Instant,
    read: Instant,
    key: (usize, usize),
    turn: usize,
    bx: (usize, usize, usize, usize),
    tries: usize,
}

fn reward_loop(sh: Arc<Shared>, tx: Events, cfg: Value) {
    winapi::lower_thread_priority(-1);
    let regions: Vec<Region> = cfg["autocollect"]["regions"]
        .as_array()
        .map(|a| a.iter().filter_map(|r| region_of(r, &[])).collect())
        .unwrap_or_default();
    let enabled = cfg["autocollect"]["enabled"].as_bool().unwrap_or(true);
    // OCR — в своём потоке; ответ будит этот цикл сразу
    let (job_tx, job_rx) = channel::<Job>();
    let (res_tx, res_rx) = channel::<Done>();
    let ocr_thread = std::thread::Builder::new()
        .name("reward-ocr".into())
        .spawn(move || {
            winapi::lower_thread_priority(-2);
            let ocr = match Ocr::new(perf::ocr_threads()) {
                Ok(o) => o,
                Err(e) => {
                    perf::log(&format!("Награды: OCR недоступен: {e}"));
                    return;
                }
            };
            while let Ok(job) = job_rx.recv() {
                let t = Instant::now();
                let r = ocr.read_reward_strip(&job.strip);
                STATS.add("награды·OCR", ms(t));
                let _ = res_tx.send(Done {
                    lines: r,
                    detected: job.detected,
                    read: Instant::now(),
                    key: job.key,
                    turn: job.turn,
                    bx: job.bx,
                    tries: job.tries,
                });
            }
        })
        .unwrap();

    // свой захватчик на каждую область: области разного размера (560×850 и 1070×162), и общий
    // захватчик 10 раз в секунду заново создавал картинку и буфер ~1,9 МБ под каждую
    let mut grabbers: Vec<Grabber> = regions.iter().map(|_| Grabber::new()).collect();
    let mut gate = ChangeGate::default();
    let mut noisy: std::collections::HashMap<(usize, usize), (u32, Instant)> = std::collections::HashMap::new();
    let mut busy = false;
    let mut queued: Option<Job> = None;
    let mut quiet_until = Instant::now();
    // повторное чтение рамки после пустого ответа: (когда, задание без картинки)
    let mut recheck: Option<(Instant, (usize, usize), usize, (usize, usize, usize, usize), usize, Instant)> = None;
    let mut turn = 0usize;
    let mut next_tick = Instant::now();
    let mut motion_scan_at = Instant::now();

    while sh.running.load(Ordering::Relaxed) {
        // ждём до следующего шага, но просыпаемся сразу, если OCR закончил
        let wait = next_tick.saturating_duration_since(Instant::now());
        match res_rx.recv_timeout(wait) {
            Ok(Done { lines: r, detected, read, key, turn: jt, bx, tries }) => {
                busy = false;
                match r {
                    Ok(lines) => {
                        let rewards = reward_lines(&lines);
                        if key.1 == SCAN_ROW {
                            // чтение в движении: пустое — не шум и без повторов, в лог только находки
                            if !rewards.is_empty() {
                                perf::log(&format!("Награды: OCR в движении {:.0} мс → {:?}", (read - detected).as_secs_f64() * 1000.0, lines));
                                let _ = tx.send(Event::Reward { lines: rewards, detected, read });
                            }
                            if let Some(j) = queued.take() {
                                if job_tx.send(j).is_ok() {
                                    busy = true;
                                }
                            }
                            continue;
                        }
                        perf::log(&format!(
                            "Награды: OCR {:.0} мс{} → {:?}",
                            (read - detected).as_secs_f64() * 1000.0,
                            if tries > 0 { format!(" (повтор {tries})") } else { String::new() },
                            lines
                        ));
                        if rewards.is_empty() {
                            quiet_until = Instant::now() + Duration::from_secs_f64(EMPTY_QUIET);
                            if tries < RECHECK_AFTER.len() {
                                // текст мог ещё не проявиться — перечитать ту же рамку чуть позже
                                recheck = Some((Instant::now() + RECHECK_AFTER[tries], key, jt, bx, tries + 1, detected));
                            } else {
                                let e = noisy.entry(key).or_insert((0, Instant::now()));
                                e.0 += 1;
                                if e.0 >= 2 {
                                    // полоса дважды пустая — там мигает интерфейс, а не награды
                                    e.1 = Instant::now() + Duration::from_secs(12);
                                }
                            }
                        } else {
                            noisy.remove(&key);
                            recheck = None;
                            let _ = tx.send(Event::Reward { lines: rewards, detected, read });
                        }
                    }
                    Err(e) => perf::log(&format!("Ошибка чтения наград: {e}")),
                }
                if let Some(j) = queued.take() {
                    if job_tx.send(j).is_ok() {
                        busy = true;
                    }
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => {
                // OCR не запустился: следим дальше редко, чтобы не крутить цикл впустую
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        next_tick = Instant::now() + REWARD_PERIOD;
        // окно проверяем здесь же: общий снимок от потока позиции может отстать на шаг, и тогда
        // в OCR попадает чужое окно (консоль, оверлей видеокарты)
        let win = winapi::foreground_game_window(GAME_PROCESS).filter(|_| sh.win.lock().unwrap().is_some());
        let Some(w) = win.filter(|_| enabled && !sh.hud_hidden.load(Ordering::Relaxed) && !regions.is_empty()) else {
            gate.reset();
            recheck = None;
            next_tick = Instant::now() + Duration::from_millis(300);
            continue;
        };
        turn = (turn + 1) % regions.len();
        let tg = Instant::now();
        let Some(frame) = grabbers[turn].grab(&regions[turn], &w) else { continue };
        STATS.add("награды·захват", ms(tg));
        if let Some((x0, y0, x1, y1)) = gate.check(turn, &frame) {
            if Instant::now() >= quiet_until {
                let key = (turn, (y0 + y1) / 2 / 48);
                if noisy.get(&key).is_some_and(|n| n.1 > Instant::now()) {
                    STATS.count("награды·шум-пропуск");
                } else {
                    let bx = (x0, y0, x1, y1);
                    queued = Some(Job { strip: frame.crop(x0, y0, x1, y1), detected: Instant::now(), key, turn, bx, tries: 0 });
                }
            }
        }
        if queued.is_none() && !busy && gate.moving && Instant::now() >= motion_scan_at && Instant::now() >= quiet_until {
            motion_scan_at = Instant::now() + MOTION_SCAN_EVERY;
            STATS.count("награды·в движении");
            let h = frame.h.min(MOTION_SCAN_H);
            let bx = (0, 0, frame.w, h);
            queued = Some(Job { strip: frame.crop(0, 0, frame.w, h), detected: Instant::now(), key: (turn, SCAN_ROW), turn, bx, tries: RECHECK_AFTER.len() });
        }
        // повтор пустого чтения: свежий снимок той же области, та же рамка; новое срабатывание детектора важнее
        if queued.is_none() && !busy && recheck.is_some_and(|r| Instant::now() >= r.0) {
            let (_, key, rt, bx, tries, detected) = recheck.take().unwrap();
            let fr = if rt == turn { Some(frame) } else { grabbers[rt].grab(&regions[rt], &w) };
            if let Some(fr) = fr.filter(|f| bx.2 <= f.w && bx.3 <= f.h) {
                STATS.count("награды·повтор");
                queued = Some(Job { strip: fr.crop(bx.0, bx.1, bx.2, bx.3), detected, key, turn: rt, bx, tries });
            }
        }
        if !busy {
            if let Some(j) = queued.take() {
                if job_tx.send(j).is_ok() {
                    busy = true;
                }
            }
        }
    }
    drop(job_tx);
    let _ = ocr_thread.join();
}

// ---------------------------------------------------------------------------- UID

/// Сколько одинаковых прочтений UID нужно, чтобы переключиться на него. Для UID без профиля —
/// больше (`ocr.uid_confirmations_new`, по умолчанию 5): распознаватель меняет похожие буквы на
/// цифры (O→0, l→1, S→5…), и шум изредка даёт правдоподобный, но чужой UID; двух прочтений
/// хватало, чтобы молча переключиться на пустой профиль и писать отметки туда. Новый игрок
/// переключится чуть позже (5 прочтений раз в 2 с), знакомый UID — как раньше.
pub fn uid_confirmations(cfg: &Value, known: bool) -> u32 {
    let need = cfg["ocr"]["uid_confirmations"].as_u64().unwrap_or(2).max(1) as u32;
    if known {
        need
    } else {
        need.max(cfg["ocr"]["uid_confirmations_new"].as_u64().unwrap_or(5) as u32)
    }
}

fn uid_loop(sh: Arc<Shared>, tx: Events, cfg: Value) {
    winapi::lower_thread_priority(-2);
    let region = region_of(&cfg, &["regions", "uid"]).unwrap_or(Region::new(35, 1044, 175, 36));
    let mut known: std::collections::HashSet<String> = crate::profile::known_profiles(None).into_iter().collect();
    let interval = cfg["capture"]["uid_interval_ms"].as_f64().unwrap_or(2000.0) / 1000.0;
    let ocr = match Ocr::new(1) {
        Ok(o) => o,
        Err(e) => {
            let _ = tx.send(Event::State("ocr_error", e));
            return;
        }
    };
    let mut grabber = Grabber::new();
    let (mut candidate, mut streak): (Option<String>, u32) = (None, 0);
    // UID подтверждён и отправлен: дальше читаем реже
    let mut confirmed = false;
    let mut last_at: Option<Instant> = None;
    while sh.running.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
        let win = *sh.win.lock().unwrap();
        let Some(w) = win else { continue };
        let every = if confirmed { interval.max(20.0) } else { interval };
        if last_at.is_some_and(|t| t.elapsed().as_secs_f64() < every) {
            continue;
        }
        last_at = Some(Instant::now());
        let Some(f) = grabber.grab(&region, &w) else { continue };
        let t = Instant::now();
        let uid = ocr.read_uid(&f).ok().flatten();
        STATS.add("UID·OCR", ms(t));
        match uid {
            Some(u) => {
                if candidate.as_deref() == Some(&u) {
                    streak += 1;
                } else {
                    candidate = Some(u.clone());
                    streak = 1;
                    confirmed = false;
                }
                if !confirmed && streak >= uid_confirmations(&cfg, known.contains(&u)) {
                    confirmed = true;
                    known.insert(u.clone());
                    let _ = tx.send(Event::Uid(u));
                }
            }
            None => {
                candidate = None;
                streak = 0;
                confirmed = false;
                let _ = tx.send(Event::UidUnreadable);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compass_letters_resolve_fast_turns_even_on_surface() {
        for (last, next) in [(0., 115.), (115., 285.), (25., 205.), (350., 5.)] {
            let phase = (-next as f32).rem_euclid(90.);
            assert_eq!(compass_heading(phase, Some(next), Some(last)), Some(next as f64));
        }
        // На нечитаемом компасе сохраняем выбор ближайшей четверти.
        assert_eq!(compass_heading(85., None, Some(350.)), Some(5.));
        assert_eq!(compass_heading(85., None, None), None);
    }

    #[test]
    fn backoff_doubles_and_resets() {
        let mut b = MissBackoff::default();
        assert_eq!(b.delay(), 0.0);
        let p = [100.0f32; 8];
        let mut seen = vec![];
        for _ in 0..6 {
            b.miss(p);
            seen.push(b.delay());
        }
        assert_eq!(seen, vec![0.25, 0.5, 1.0, 2.0, 2.0, 2.0]);
        // небольшая разница (поворот камеры, шум) — пауза та же
        b.observe(&[104.0; 8]);
        assert_eq!(b.delay(), 2.0);
        // вышли из здания: картинка другая — снова 0,25 с
        b.observe(&[140.0; 8]);
        assert_eq!(b.delay(), 0.25);
        b.miss(p);
        assert_eq!(b.delay(), 0.5);
        b.hit();
        assert_eq!(b.delay(), 0.0);
    }

    #[test]
    fn radial_profile_ignores_rotation() {
        let shot = crate::map_tests::screen();
        let g = Gray::from_frame(&shot.crop(98, 50, 282, 234));
        let a = radial_profile(&g, 92.0, 92.0, 74.0);
        // тот же круг, повёрнутый на 37°
        let (sn, cs) = 37f32.to_radians().sin_cos();
        let mut r = Gray::new(g.w, g.h);
        for y in 0..g.h {
            for x in 0..g.w {
                let (dx, dy) = (x as f32 - 92.0, y as f32 - 92.0);
                r.data[y * g.w + x] = g.sample(92.0 + cs * dx - sn * dy, 92.0 + sn * dx + cs * dy).unwrap_or(0.0);
            }
        }
        let b = radial_profile(&r, 92.0, 92.0, 74.0);
        let d = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum::<f32>() / 8.0;
        assert!(d < STRONG_CHANGE / 2.0, "поворот изменил профиль на {d}");
    }
}
