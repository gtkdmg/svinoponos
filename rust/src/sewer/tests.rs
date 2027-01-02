use super::*;
use crate::locator::{Geometry, MAP_PER_PX};

// Отдельно от эталона вырезаем круг из исходной картинки и поворачиваем на курс.
fn shot(floor: usize, x: f64, y: f64, angle: f32) -> Gray {
    scaled_shot(floor, x, y, angle, 1.)
}

fn scaled_shot(floor: usize, x: f64, y: f64, angle: f32, zoom: f32) -> Gray {
    let floor = &FLOORS[floor];
    sample_floor(floor, &floor.image(), x, y, angle, zoom)
}

fn sample_floor(
    floor: &Floor,
    img: &image::RgbaImage,
    x: f64,
    y: f64,
    angle: f32,
    zoom: f32,
) -> Gray {
    let [l, t, r, b] = floor.bounds;
    let mut g = Gray::new(184, 184);
    let (sn, cs) = angle.to_radians().sin_cos();
    for j in 0..g.h {
        for i in 0..g.w {
            let (dx, dy) = (
                (i as f32 - 92.) * MAP_PER_PX / zoom,
                (j as f32 - 92.) * MAP_PER_PX / zoom,
            );
            let u = ((x - l + (dx * cs - dy * sn) as f64) * img.width() as f64 / (r - l)).floor();
            let v = ((y - t + (dx * sn + dy * cs) as f64) * img.height() as f64 / (b - t)).floor();
            if u >= 0. && v >= 0. && u < img.width() as f64 && v < img.height() as f64 {
                let [c, _, _, a] = img.get_pixel(u as u32, v as u32).0;
                g.data[j * g.w + i] = 18. + c as f32 * a as f32 / 320.;
            }
        }
    }
    g
}

fn frame(loc: &mut Tracker, img: &Gray, angle: f32) -> LocateResult {
    loc.locate(img, (-angle, 1.), 92., 92., 1.)
}

fn city_sample(city: &Reference, x: f32, y: f32) -> Gray {
    city_frame(city, x, y, 0.)
}

fn city_frame(city: &Reference, x: f32, y: f32, h: f32) -> Gray {
    let (sn, cs) = h.to_radians().sin_cos();
    let mut g = Gray::new(184, 184);
    for j in 0..184 {
        for i in 0..184 {
            g.data[j * 184 + i] = city
                .level(2)
                .sample(
                    (x + ((i as f32 - 92.) * cs - (j as f32 - 92.) * sn) * MAP_PER_PX) / 2. - 0.5,
                    (y + ((i as f32 - 92.) * sn + (j as f32 - 92.) * cs) * MAP_PER_PX) / 2. - 0.5,
                )
                .unwrap();
        }
    }
    g
}

#[test]
fn transition_across_floors_and_back() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bundled/map");
    let city = Reference::load(&dir).unwrap();
    let surface = city_sample(&city, 3010., 2200.);
    let north = city_sample(&city, 4662.5, 1280.6);
    let mut loc = Tracker::new(
        Locator::new(city, Geometry::default()),
        Offset(1024., 1024.),
    );
    assert_eq!(frame(&mut loc, &surface, 0.).pose.unwrap().layer, "surface");
    // Районы разделены сотнями единиц. При телепортации мини-карта
    // пропадает, после загрузки одного совпадения недостаточно.
    for (i, x, y) in [
        (0, 2690., 3027.),
        (1, 2778., 2891.),
        (2, 2792., 2823.),
        (3, 2782., 2737.),
        (4, 4037., 2430.),
        (5, 4744., 905.),
        (6, 2497., 656.),
    ] {
        let g = shot(i, x, y, 28.);
        loc.minimap_hidden(std::time::Duration::from_secs(2));
        assert!(frame(&mut loc, &g, 28.).pose.is_none());
        let mid = frame(&mut loc, &g, 28.);
        let found = if mid.pose.is_some() {
            mid
        } else {
            frame(&mut loc, &g, 28.)
        };
        let p = found
            .pose
            .as_ref()
            .unwrap_or_else(|| panic!("floor {i} {found:?}"));
        assert_eq!(p.floor, Some(i));
        assert!((p.x - x - 1024.).hypot(p.y - y - 1024.) < 5.);
        assert_eq!(p.heading, Some(28.));
    }
    loc.minimap_hidden(std::time::Duration::from_secs(2));
    assert!(frame(&mut loc, &surface, 0.).pose.is_none());
    assert!(frame(&mut loc, &surface, 0.).pose.is_none());
    assert_eq!(frame(&mut loc, &surface, 0.).pose.unwrap().layer, "surface");

    // Обычный спуск и выход без телепортации по координатам
    // из журнала у северной лестницы. Сама картинка получена из схемы.
    loc.shift = Offset::default();
    loc.last = None;
    loc.reset();
    let p = frame(&mut loc, &north, 0.).pose.unwrap();
    assert!(p.floor.is_none() && loc.at_entry());
    let g = shot(5, 4664., 1280., 1.);
    assert!(frame(&mut loc, &g, 1.).pose.is_none());
    let lock = frame(&mut loc, &g, 1.);
    let p = lock
        .pose
        .as_ref()
        .unwrap_or_else(|| panic!("north {lock:?}"));
    assert_eq!((p.floor, p.source.as_str()), (Some(5), "minimap"));
    assert!(distance(p, &PlayerPose::at(4664., 1280.)) < 5.);
    for (y, h) in [
        (1270., 22.),
        (1250., 70.),
        (1235., 117.),
        (1257., 203.),
        (1277., 180.),
    ] {
        let r = frame(&mut loc, &shot(5, 4664., y, h), h);
        let p = r
            .pose
            .as_ref()
            .unwrap_or_else(|| panic!("corridor y={y} {r:?}"));
        assert_eq!(p.floor, Some(5));
        assert!((p.x - 4664.).hypot(p.y - y) < 6., "{p:?}");
    }
    assert!(frame(&mut loc, &north, 0.).pose.is_none());
    assert_eq!(frame(&mut loc, &north, 0.).pose.unwrap().layer, "surface");
}

fn tunnel_tracker() -> Tracker {
    let city = Reference::from_half(
        MapLayout {
            cols: 1,
            rows: 1,
            tile: 512,
        },
        Gray::new(256, 256),
    );
    Tracker::new(Locator::new(city, Geometry::default()), Offset::default())
}

#[test]
fn existing_city_frame_stays_on_surface_in_auto_mode() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let screen = Frame::load(&dir.join("../docs/test_screenshot.png")).unwrap();
    let s = (screen.w as f32 / 1920.).min(screen.h as f32 / 1080.);
    let geometry = Geometry::default();
    let gray = Gray::from_frame(&screen);
    let phase = crate::compass::phase(&gray, geometry.cx * s, geometry.cy * s, s);
    let city = Reference::load(&dir.join("data/bundled/map")).unwrap();
    let mut t = Tracker::new(Locator::new(city, geometry), Offset::default());
    for _ in 0..2 {
        let result = t.locate(&gray, phase, geometry.cx, geometry.cy, s);
        let p = result.pose.as_ref().unwrap_or_else(|| panic!("{result:?}"));
        assert_eq!((p.floor, p.layer.as_str()), (None, "surface"));
        assert!((p.x - 1917.).hypot(p.y - 3193.) < 8., "{p:?}");
        assert!(crate::navigation::shortest_turn(p.heading.unwrap(), 249.7).abs() < 3.);
    }
}

#[test]
fn cold_start_all_tunnels() {
    let mut loc = tunnel_tracker();
    let mut missed = Vec::new();
    for (i, x, y) in [
        (0, 2690., 3027.),
        (1, 2778., 2891.),
        (2, 2792., 2823.),
        (3, 2782., 2737.),
        (4, 4037., 2430.),
        (5, 4744., 905.),
        (6, 2497., 656.),
        (5, 4664., 1280.),
    ] {
        loc.last = None;
        loc.reset();
        let g = shot(i, x, y, 28.);
        let r = frame(&mut loc, &g, 28.);
        if !r
            .pose
            .as_ref()
            .is_some_and(|p| p.floor == Some(i) && (p.x - x).hypot(p.y - y) < 6.)
        {
            missed.push((i, r));
        }
    }
    assert!(missed.is_empty(), "{missed:?}");
}

#[test]
fn rejects_observed_jumps_at_church_entrance() {
    let mut t = tunnel_tracker();
    // Только x/y из тестового журнала, без UID или кадров экрана. В исходном
    // журнале не было оценки. Даже максимальная не должна легализовать скачок.
    for (start, false_poses) in [
        (
            (4659.9, 1279.7),
            &[
                (5040.4, 981.1),
                (5171.3, 984.5),
                (5171.6, 984.7),
                (5179., 988.1),
                (5181., 988.1),
                (5082.4, 964.1),
                (3064.1, 2454.5),
            ][..],
        ),
        (
            (4664.3, 1276.8),
            &[
                (5093.3, 963.3),
                (5093.3, 963.3),
                (5093.1, 963.5),
                (5093.7, 962.9),
            ][..],
        ),
    ] {
        let start = PlayerPose::at(start.0, start.1);
        t.accept(&start, 0.9);
        assert!(t.at_entry());
        assert_eq!(t.regions().len(), 1);
        // Alt+Tab и краткое исчезновение компаса не дают разрешения на телепорт.
        t.reset();
        t.minimap_hidden(std::time::Duration::from_millis(300));
        assert!(!t.can_relocate);
        for &(x, y) in false_poses {
            t.last_fix = std::time::Instant::now() - std::time::Duration::from_millis(602);
            assert!(!t.confirm(&PlayerPose::at(x, y), 1., 0.));
            t.misses += 1;
            t.reseed();
            assert_eq!(t.position(), Some(&start));
        }
        let mut dest = PlayerPose::at(4664., 1271.);
        dest.layer = "sewer".into();
        dest.floor = Some(5);
        assert!(!t.confirm(&dest, 0.42, 0.));
        assert!(!t.confirming());
        assert!(!t.confirm(&dest, 0.76, 0.23));
        assert!(t.confirm(&dest, 0.76, 0.23));
        t.accept(&dest, 0.76);
        t.misses = 12;
        t.last_fix -= std::time::Duration::from_secs(10);
        assert!(t.retry_delay(2.) < 0.65);
        // Идём в том же тоннеле, но за время разрыва успели пройти 240 ед.
        // Даже здесь не принимаем улицу, чужой район или неоднозначный кадр.
        let mut further = dest.clone();
        further.y -= 240.;
        // В этой части схемы коридор уходит к востоку. На x=4664 уже пустота.
        further.x = 4688.;
        for _ in 0..4 {
            assert!(!t.confirm(&PlayerPose::at(5093.3, 963.3), 1., 0.));
            let mut other = further.clone();
            other.floor = Some(4);
            assert!(!t.confirm(&other, 1., 0.));
            assert!(!t.confirm(&further, 0.81, 0.70));
        }
        assert!(!t.confirm(&further, 0.88, 0.31));
        assert!(!t.confirm(&further, 0.90, 0.33));
        assert!(t.confirm(&further, 0.86, 0.37));
    }

    // Проверяем и весь поиск после разрыва, включая расширение границ.
    let g = shot(5, 4744., 905., 28.);
    t.reset();
    t.misses = 9;
    t.last_fix = std::time::Instant::now() - std::time::Duration::from_secs(13);
    assert!(frame(&mut t, &g, 28.).pose.is_none());
    assert!(frame(&mut t, &g, 28.).pose.is_none());
    let found = frame(&mut t, &g, 28.);
    let p = found
        .pose
        .as_ref()
        .unwrap_or_else(|| panic!("long gap: {found:?}"));
    assert_eq!(p.floor, Some(5));
    assert!((p.x - 4744.).hypot(p.y - 905.) < 6.);
}

#[test]
fn manual_floor_bounds_the_search_instead_of_just_changing_display() {
    let mut loc = tunnel_tracker();
    for i in [1, 2, 3, 0] {
        let n = i as u8 + 1;
        let cfg = serde_json::json!({"navigation":{"follow_layer":false,"layer":"sewer","sewer_level":n}});
        loc.set_mode(Mode::from_config(&cfg));
        let g = shot(i, 2778., 2891., 23.);
        let r = frame(&mut loc, &g, 23.);
        let r = if r.pose.is_some() {
            r
        } else {
            frame(&mut loc, &g, 23.)
        };
        let p = r
            .pose
            .as_ref()
            .unwrap_or_else(|| panic!("manual {i} {r:?}"));
        assert_eq!(p.floor, Some(i));
        assert!((p.x - 2778.).hypot(p.y - 2891.) < 6.);
        let refs = loc.below.reference.tunnels.as_ref().unwrap();
        assert_eq!(refs.len(), 1);
    }
    loc.set_mode(Mode::Surface);
    loc.reset();
    assert!(loc.can_relocate);
    let g = shot(0, 2778., 2891., 23.);
    for _ in 0..3 {
        let r = frame(&mut loc, &g, 23.);
        assert!(r.pose.is_none());
        assert!(!r.status.contains("улиц"));
    }
    assert_eq!(
        Mode::from_config(&serde_json::json!({"navigation":{"layer":"surface"}})),
        Mode::Auto
    );
    assert_eq!(
        Mode::from_config(&serde_json::json!({"navigation":{"layer":"sewer","follow_layer":true}})),
        Mode::Auto
    );
    assert!(loc.set_mode(Mode::Auto));
    assert!(frame(&mut loc, &g, 23.).pose.is_some());
}

#[test]
fn large_map_recovers_a_pinned_floor_after_a_missed_entrance() {
    let mut t = tunnel_tracker();
    let (x, y) = (2778., 2891.);
    let mut f = Frame::new(960, 540);
    let [l, top, r, b] = FLOORS[1].bounds;
    let source = FLOORS[1].image();
    for j in 0..f.h {
        for i in 0..f.w {
            // Экран карты при масштабе 0,75 ед. на пиксель 1080p.
            let u = (x + (i as f64 - 480.) * 1.5 - l) / (r - l);
            let v = (y + (j as f64 - 270.) * 1.5 - top) / (b - top);
            if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                let [c, _, _, a] = source
                    .get_pixel(
                        (u * source.width() as f64) as u32,
                        (v * source.height() as f64) as u32,
                    )
                    .0;
                let n = 3 * (j * f.w + i);
                f.data[n..n + 3].fill(12 + (c as u32 * a as u32 / 300) as u8);
            }
        }
    }
    t.accept(&PlayerPose::at(4664., 1280.), 0.9);
    t.set_mode(Mode::Sewer(2));
    t.reset();
    let (pose, score) = t.fullmap(&f).expect("map at Four Crowns");
    assert_eq!(pose.floor, Some(1));
    assert!((pose.x - x).hypot(pose.y - y) < 7., "{pose:?} {score}");
    assert_eq!(pose.source, "fullmap");
    t.accept(&pose, score);
    assert!(!t.can_relocate && !t.confirming());
    let r = frame(&mut t, &shot(1, x, y, 75.), 75.);
    assert_eq!(r.pose.unwrap().floor, Some(1));
}

#[test]
fn zoom_recovery_at_the_north_entrance() {
    let mut t = tunnel_tracker();
    for zoom in [0.82, 1.2, 0.67, 1.42] {
        let mut start = PlayerPose::at(4659.9, 1279.7);
        start.heading = Some(1.);
        t.accept(&start, 0.95);
        let mut img = scaled_shot(5, 4664., 1272., 25., zoom);
        // Приглушённая схема с двумя контрастными значками.
        for (n, v) in img.data.iter_mut().enumerate() {
            let (x, y) = ((n % 184) as i32, (n / 184) as i32);
            *v = if (x - 102).pow(2) + (y - 46).pow(2) < 16
                || (x - 61).pow(2) + (y - 95).pow(2) < 16
            {
                245.
            } else {
                22. + *v * 0.65 + (n % 11) as f32 * 0.45
            };
        }
        let mut result = frame(&mut t, &img, 25.);
        for _ in 0..5 {
            if result.pose.is_some() {
                break;
            }
            result = frame(&mut t, &img, 25.);
        }
        let p = result
            .pose
            .as_ref()
            .unwrap_or_else(|| panic!("zoom={zoom}: {result:?}"));
        assert_eq!(p.floor, Some(5), "zoom={zoom}: {result:?}");
        assert!(
            (p.x - 4664.).hypot(p.y - 1272.) < 7.,
            "zoom={zoom}: {result:?}"
        );
        assert_eq!(p.minimap_zoom, zoom, "{result:?}");
        assert_eq!(frame(&mut t, &img, 25.).pose.unwrap().minimap_zoom, zoom);
    }
}

#[test]
fn short_motion_estimate_never_replaces_a_confirmed_anchor() {
    let mut t = tunnel_tracker();
    let mut start = PlayerPose::at(4664., 1278.);
    start.heading = Some(12.);
    let a = scaled_shot(5, 4664., 1278., 12., TUNNEL_ZOOM);
    let b = scaled_shot(5, 4664., 1270., 27., TUNNEL_ZOOM);
    t.accept(&start, 0.92);
    let mut next = t.last_fix;
    let mut observe = |t: &mut Tracker, gray: &Gray, h: f32| {
        next += std::time::Duration::from_millis(80);
        t.estimate_motion(
            Minimap {
                gray,
                center: (92., 92.),
                phase: (-h, 1.),
                bearing: None,
                scale: 1.,
            },
            next,
        )
    };
    t.misses = 3;
    assert!(observe(&mut t, &a, 12.).is_none());
    assert!(observe(&mut t, &a, 12.).is_none());
    let est = observe(&mut t, &b, 27.).expect("moving down the stairs");
    assert_eq!((est.floor, est.source.as_str()), (Some(5), "relative"));
    assert!((est.x - 4664.).hypot(est.y - 1270.) < 3., "{est:?}");
    assert_eq!(t.last.as_ref(), Some(&start));
    assert!(t.uncertain_layer());
    t.last_fix -= std::time::Duration::from_secs(16);
    assert!(observe(&mut t, &a, 12.).is_none());
    assert!(t.patch.is_none());
    t.set_mode(Mode::Surface);
    assert_eq!(t.position(), Some(&start));
    assert!(observe(&mut t, &a, 12.).is_none());
}

#[test]
fn oriented_motion_rejects_blank_frames_and_tracks_turns() {
    let t = std::time::Instant::now();
    let patch = |gray: &Gray, h: f32, ms| {
        let view = Minimap {
            gray,
            center: (92., 92.),
            scale: 1.,
            phase: (-h, 1.),
            bearing: None,
        };
        motion::Patch::read(view, 74., h, 1., t + std::time::Duration::from_millis(ms))
    };
    let a = patch(&shot(5, 4744., 905., 28.), 28., 0);
    let turn = shot(5, 4752., 909., 50.);
    let b = patch(&turn, 50., 100);
    assert!(patch(&turn, 50., 750).movement(&a).is_none());
    let (x, y, q) = b.movement(&a).expect("translation");
    assert!((x - 8.).hypot(y - 4.) < 2.5, "{x} {y} {q}");
    let empty = patch(&Gray::new(184, 184), 28., 0);
    assert!(empty.movement(&empty).is_none());
    assert!(a.movement(&empty).is_none());
}

fn south(x: f64, y: f64, heading: f64, zoom: f32) -> PlayerPose {
    let mut p = PlayerPose::at(x, y);
    p.layer = "sewer".into();
    p.floor = Some(4);
    p.source = "minimap".into();
    p.heading = Some(heading);
    p.minimap_zoom = zoom;
    p
}

#[test]
fn south_log_rejects_void_jumps_zoom_and_compass_flips() {
    let mut t = tunnel_tracker();
    // Южный вход. Уверенность сопоставления
    // и координаты относятся к гипотезам трекера, а не к истине в игре.
    let mut entry = PlayerPose::at(4283.8, 2283.1);
    entry.heading = Some(125.);
    t.accept(&entry, 0.876);
    t.last_fix -= std::time::Duration::from_millis(1478);
    let other_room = south(4163.8, 2336.3, 86., 1.);
    for _ in 0..3 {
        assert!(
            !t.confirm(&other_room, 0.603, 0.409),
            "скачок ко второй лестнице"
        );
    }
    let anchor = south(4280., 2284.9, 85., 1.);
    t.accept(&anchor, 0.89);
    for (x, y) in [
        (4169.8, 2279.6),
        (4199.3, 2277.2),
        (4258.6, 2246.5),
        (4283.2, 2234.3),
        (4324.6, 2224.5),
        (4397.4, 2212.1),
    ] {
        let q = south(x, y, 85., 1.);
        let packed = t.shift.packed(&q, 4);
        assert!(
            !t.below.reference.contains(packed.x as f32, packed.y as f32),
            "{x} {y}"
        );
        for _ in 0..4 {
            assert!(!t.confirm(&q, 0.98, 0.));
        }
    }
    for _ in 0..4 {
        assert!(!t.confirm(&south(4281., 2285., 85., 1.42), 0.598, 0.));
    }
    assert_eq!(t.position(), Some(&anchor));
    let room = south(4287.9, 2520.1, 28., 1.42);
    t.accept(&room, 0.87);
    t.last_fix -= std::time::Duration::from_millis(402);
    for _ in 0..4 {
        assert!(!t.confirm(&south(4337.9, 2508.1, 208., 1.42), 0.477, 0.));
        assert!(!t.confirm(&south(4288., 2519., 208., 1.42), 0.483, 0.));
    }
    assert!(!t.confirm(&south(4288., 2519., 208., 1.42), 0.86, 0.28));
    assert!(t.confirm(&south(4288., 2519., 208., 1.42), 0.89, 0.27));
    let mut map = south(4330.2, 2333., 208., 1.);
    map.source = "fullmap".into();
    t.accept(&map, 0.575);
    t.reset();
    t.minimap_hidden(std::time::Duration::from_millis(1350));
    assert!(!t.can_relocate);
    t.estimate = Some(south(4282.5, 2501.4, 174.5, 1.));
    t.misses = 73;
    t.last_fix -= std::time::Duration::from_secs(13);
    assert!(!t.confirm(&south(4332.1, 2482.7, 174.5, 1.), 0.418, 0.));
}

// Для пары достаточно вырезки с кольцом компаса в эталонном масштабе.
// У старых полноразмерных образцов сохраняем положение и масштаб мини-карты.
fn sample_minimap(game: Frame) -> (Frame, f32) {
    if (game.w, game.h) == (184, 184) {
        return (game, 1.);
    }
    let s = (game.w as f32 / 1920.).min(game.h as f32 / 1080.);
    let patch = game.crop(98, 50, 282, 234);
    assert_eq!((patch.w, patch.h), (184, 184), "Нужна мини-карта 184×184 или кадр игры 1920×1080");
    (patch, s)
}

#[test]
fn cropped_minimap_matches_anonymized_game_frame() {
    let mini = crate::map_tests::with_compass(&scaled_shot(4, 4312.4, 2383., 174.5, 3.76), 174.5);
    let game = mini.pad(50, 1080 - 234, 98, 1920 - 282, [0; 3]);
    let (crop, scale) = sample_minimap(game);
    let (part, part_scale) = sample_minimap(mini);
    assert_eq!(scale, 1.);
    assert_eq!(scale, part_scale);
    assert!(crop == part, "Вырезка должна совпадать с областью мини-карты без изменения пикселей");
}

#[test]
#[ignore = "нужны внешние кадры SVINOPONOS_TEST_MINIMAP и SVINOPONOS_TEST_MAP из южного зала"]
fn south_map_and_minimap_same_location() {
    // Внешняя пара из южного зала. Файлы пользователя не входят в дистрибутив.
    let mini = std::env::var_os("SVINOPONOS_TEST_MINIMAP").expect("нужен кадр SVINOPONOS_TEST_MINIMAP");
    let big = std::env::var_os("SVINOPONOS_TEST_MAP").expect("нужен кадр SVINOPONOS_TEST_MAP");
    let game = Frame::load(Path::new(&mini)).unwrap();
    check_south_maps(game, Frame::load(Path::new(&big)).unwrap());
}

#[test]
fn south_hall_from_floor_tiles() {
    let mini = crate::map_tests::with_compass(&scaled_shot(4, 4312.4, 2383., 174.5, 3.76), 174.5);
    let big = floor_map(4, (4312.4, 2383.), (960., 540.), 185., 1080);
    check_south_maps(mini, big);
}

// Одинаковые требования к данным из схемы и к отдельно предоставленной записи.
fn check_south_maps(game: Frame, screen: Frame) {
    let (small, s) = sample_minimap(game);
    let gray = Gray::from_frame(&small);
    let phase = crate::compass::phase(&gray, 92. * s, 92. * s, s);
    let cardinal =
        crate::compass::bearing(&gray, 92. * s, 92. * s, s, phase).expect("Четыре буквы компаса");
    assert!(crate::navigation::shortest_turn(cardinal as f64, 174.5).abs() < 2.);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bundled/map");
    let mut t = Tracker::new(
        Locator::new(Reference::load(&dir).unwrap(), Geometry::default()),
        Offset::default(),
    );
    let raw = crate::fullmap::locate(&t.below.reference, &screen);
    eprintln!("Южный зал: компас {phase:?}, карта {raw:?}");
    let locate = |t: &mut Tracker| t.locate(&gray, phase, 92., 92., s);
    let cold = locate(&mut t);
    eprintln!("Первичный поиск {cold:?}");
    let map = t.fullmap(&screen);
    eprintln!("Карта M {map:?}");
    let (p, score) = map.expect("Большая карта");
    assert_eq!(p.floor, Some(4));
    assert!((p.x - 4312.4).hypot(p.y - 2383.0) < 2.8, "{p:?}");
    assert!((raw.unwrap().scale - 0.417).abs() < 0.01);
    assert!(crate::navigation::shortest_turn(p.heading.unwrap(), 185.).abs() < 10.);
    t.accept(&p, score);
    let after = locate(&mut t);
    eprintln!("После M {after:?}");
    for result in [cold, after] {
        let q = result.pose.expect("Мини-карта");
        assert_eq!(q.floor, Some(4));
        assert_eq!(q.source, "minimap");
        assert!(distance(&p, &q) < 3.);
        assert!((q.minimap_zoom - 3.76).abs() < 0.1);
        assert!(crate::navigation::shortest_turn(q.heading.unwrap(), 174.5).abs() < 2.);
    }
    for height in [720, 900, 1440] {
        let ui = height as f32 / 1080.;
        let side = (184. * ui).round() as usize;
        let gray = Gray::from_frame(&small.resize(side, side));
        let phase = crate::compass::phase(&gray, 92. * ui, 92. * ui, ui);
        let r = t.locate(&gray, phase, 92., 92., ui);
        eprintln!("Мини-карта {height}p: {r:?}");
        let q = r.pose.expect("Привязка после изменения размера");
        assert_eq!(q.floor, Some(4));
        assert!(distance(&p, &q) < 3.);
        assert!(crate::navigation::shortest_turn(q.heading.unwrap(), 174.5).abs() < 2.);
        let big = screen.resize(height * 16 / 9, height);
        let m = crate::fullmap::locate(&t.below.reference, &big).expect("Масштаб карты M");
        let expected = t.shift.packed(&p, 4);
        eprintln!("Большая карта {height}p: {m:?}");
        assert!(m.accepted() && m.heading.is_some());
        assert!((m.x - expected.x).hypot(m.y - expected.y) < 3.);
    }
}

#[test]
fn south_descent_and_walk_to_the_hall() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bundled/map");
    let city = Reference::load(&dir).unwrap();
    let outside = city_sample(&city, 4283.8, 2283.1);
    let mut t = Tracker::new(Locator::new(city, Geometry::default()), Offset::default());
    let mut entry = PlayerPose::at(4283.8, 2283.1);
    entry.heading = Some(100.);
    let floor = &FLOORS[4];
    let img = floor.image();
    let mut path = vec![(4280., 2285., 90.); 3];
    path.extend((1..=11).map(|n| (4280. + 4. * n as f64, 2285., 90.)));
    path.extend((1..=19).map(|n| (4324., 2285. + 4. * n as f64, 178.)));
    path.extend((1..=6).map(|n| (4324. - 2. * n as f64, 2361. + 3.7 * n as f64, 211.)));
    path.extend((1..=11).map(|n| (4312., 2383. + 4. * n as f64, 174.5)));
    for noise in [false, true] {
        t.accept(&entry, 0.92);
        let mut locks = 0;
        let mut absolute = 0;
        let mut bad = Vec::new();
        for (idx, &(x, y, h)) in path.iter().enumerate() {
            let mut gray =
                sample_floor(floor, &img, x, y, h, if noise { 3.70 } else { TUNNEL_ZOOM });
            if noise {
                for (n, v) in gray.data.iter_mut().enumerate() {
                    let (u, w) = ((n % 184) as i32, (n / 184) as i32);
                    *v = if (u - 120).pow(2) + (w - 61).pow(2) < 36 {
                        238.
                    } else {
                        0.86 * *v + 14. + ((idx + 7 * n) % 14) as f32
                    };
                }
            }
            let r = t.locate_view(Minimap {
                gray: &gray,
                center: (92., 92.),
                scale: 1.,
                phase: (-h, 0.85),
                bearing: if noise && idx % 7 == 5 { None } else { Some(h) },
            });
            if let Some(p) = r.pose {
                if p.source == "minimap" {
                    absolute += 1;
                }
                let d = (p.x - x).hypot(p.y - y);
                if d > 5.
                    || p.floor != Some(4)
                    || (p.minimap_zoom - TUNNEL_ZOOM).abs() > 0.1
                    || !t.on_floor(&p)
                {
                    bad.push((idx, x, y, p.x, p.y, r.score));
                }
                locks += 1;
            }
        }
        eprintln!(
            "Южный проход, помехи={noise}, найдено {locks}/{}, по карте {absolute}, отклонения {bad:?}",
            path.len()
        );
        assert!(bad.is_empty() && locks >= path.len() * 9 / 10 && absolute >= path.len() * 4 / 5);
    }
    // Имитируем обратный путь к тому же люку и выход на поверхность.
    for &(x, y, angle) in path.iter().rev() {
        let h = (angle + 180.).rem_euclid(360.);
        let gray = sample_floor(floor, &img, x, y, h, TUNNEL_ZOOM);
        let r = t.locate_view(Minimap {
            gray: &gray,
            center: (92., 92.),
            scale: 1.,
            phase: (-h, 0.85),
            bearing: Some(h),
        });
        if let Some(p) = r.pose {
            assert!(
                p.floor == Some(4) && (p.x - x).hypot(p.y - y) < 6.,
                "{x} {y} {p:?}"
            );
        }
    }
    assert!(frame(&mut t, &outside, 0.).pose.is_none());
    let surface = frame(&mut t, &outside, 0.)
        .pose
        .expect("Выход на поверхность");
    assert!(surface.floor.is_none() && distance(&surface, &entry) < 5.);
}

#[test]
fn relative_path_stops_at_the_edge_before_another_passage() {
    let t = tunnel_tracker();
    let mut start = south(4326., 2354., 270., TUNNEL_ZOOM);
    let next = south(4270., 2354., 270., TUNNEL_ZOOM);
    assert!(t.on_floor(&start) && t.on_floor(&next));
    assert!(t.advance(&mut start, -56., 0.));
    assert!(
        t.on_floor(&start) && start.x > 4296. && start.x < 4306.,
        "{start:?}"
    );
    let old = start.clone();
    assert!(t.advance(&mut start, -4., 6.));
    assert!(start.y > old.y + 5. && t.on_floor(&start));
}

// Карта M с заданным положением стрелки на экране и независимым от камеры направлением.
fn floor_map(index: usize, (mx, my): (f64, f64), (cx, cy): (f64, f64), heading: f64, height: usize) -> Frame {
    let mut f = Frame::new(height * 16 / 9, height);
    let scale = 1080. / height as f64;
    let (sn, cs) = heading.to_radians().sin_cos();
    let floor = &FLOORS[index];
    let [l, top, r, b] = floor.bounds;
    let src = floor.image();
    for y in 0..f.h {
        for x in 0..f.w {
            let (dx, dy) = ((x as f64 - cx) * scale, (y as f64 - cy) * scale);
            let u = (mx + dx * 0.417 - l) / (r - l);
            let v = (my + dy * 0.417 - top) / (b - top);
            let idx = (y * f.w + x) * 3;
            let bg = 26 + ((x / 20 + y / 20) % 5) as u8;
            f.data[idx..idx + 3].fill(bg);
            if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                let [c, _, _, a] = src
                    .get_pixel(
                        (u * src.width() as f64) as u32,
                        (v * src.height() as f64) as u32,
                    )
                    .0;
                if a > 120 {
                    f.data[idx..idx + 3].fill(c)
                }
            }
            let (dx, dy) = (cs * dx + sn * dy, sn * dx - cs * dy);
            let wing = dy >= -9. && (7.0..=14.).contains(&(dy + dx.abs() * 2.15));
            if wing || dx.abs() * 2. + (dy + 6.).abs() < 8. {
                f.data[idx..idx + 3].copy_from_slice(&[248, 231, 167]);
            }
        }
    }
    f
}

#[test]
fn shifted_map_marks_the_player_not_the_middle_of_the_floor() {
    let mut t = tunnel_tracker();
    let (mx, my) = (4312.4, 2383.1);
    let f = floor_map(4, (mx, my), (872., 303.), 180., 720);
    t.set_mode(Mode::Sewer(1));
    let (p, q) = t.fullmap(&f).expect("Стрелка смещена относительно центра");
    assert_eq!(p.floor, Some(4));
    assert!(
        p.heading.is_some() && (p.x - mx).hypot(p.y - my) < 3.,
        "{p:?} {q}"
    );
    assert!((p.minimap_zoom - TUNNEL_ZOOM).abs() < 0.01);
    t.accept(&p, q);
    t.reset();
    t.minimap_hidden(std::time::Duration::from_millis(1200));
    let g = scaled_shot(4, mx, my, 174., TUNNEL_ZOOM);
    let next = frame(&mut t, &g, 174.).pose.unwrap();
    assert!(distance(&p, &next) < 3. && next.floor == p.floor);
}

#[test]
fn map_anchor_survives_missing_landmarks_and_an_old_zoom_echo() {
    let mut tracker = tunnel_tracker();
    let mut fixed = south(4312.2, 2383., 185., TUNNEL_ZOOM);
    fixed.source = "fullmap".into();
    tracker.accept(&fixed, 0.86);
    tracker.reset();
    let plain = Gray::new(184, 184);
    for _ in 0..6 {
        assert!(frame(&mut tracker, &plain, 174.).pose.is_none());
        assert_eq!(tracker.position(), Some(&fixed));
    }
    let patch = scaled_shot(4, 4312.4, 2383.3, 174., 3.76);
    let confirmed = frame(&mut tracker, &patch, 174.).pose.unwrap();
    assert!(distance(&confirmed, &fixed) < 2.);
    tracker.misses = 12;
    for _ in 0..4 {
        assert!(!tracker.confirm(&south(4312., 2383., 174., 1.42), 0.94, 0.23));
    }
    assert_eq!(tracker.position(), Some(&confirmed));
    let mut reversed = confirmed.clone();
    reversed.heading = Some(354.);
    assert!(!tracker.confirm(&reversed, 0.96, 0.15));
    assert!(tracker.confirm(&confirmed, 0.92, 0.17));
    assert!(!tracker.confirming());
    tracker.estimate = Some(confirmed.clone());
    tracker.estimate_at = Some(std::time::Instant::now());
    tracker.last_fix -= std::time::Duration::from_secs(13);
    for _ in 0..4 {
        assert!(!tracker.confirm(&south(4326., 2286., 174., TUNNEL_ZOOM), 0.9, 0.23));
    }
}

fn crowns(floor: usize, x: f64, y: f64, angle: f64) -> PlayerPose {
    let mut p = south(x, y, angle, TUNNEL_ZOOM);
    p.floor = Some(floor);
    p
}

#[test]
#[ignore = "нужна внешняя пара SVINOPONOS_TEST_CROWNS_MAP и SVINOPONOS_TEST_CROWNS_MINI"]
fn crowns_real_room_matches_both_maps() {
    let big = std::env::var_os("SVINOPONOS_TEST_CROWNS_MAP").expect("нужен кадр SVINOPONOS_TEST_CROWNS_MAP");
    let small = std::env::var_os("SVINOPONOS_TEST_CROWNS_MINI").expect("нужен кадр SVINOPONOS_TEST_CROWNS_MINI");
    let screen = Frame::load(Path::new(&big)).unwrap();
    let game = Frame::load(Path::new(&small)).unwrap();
    check_crowns_maps(game, screen);
}

#[test]
fn crowns_room_from_floor_tiles() {
    let mini = crate::map_tests::with_compass(&scaled_shot(0, 3420.2, 2299.8, 285.5, 3.76), 285.5);
    let big = floor_map(0, (3420.2, 2299.8), (960., 540.), 320., 1080);
    check_crowns_maps(mini, big);
}

fn check_crowns_maps(game: Frame, screen: Frame) {
    let (patch, s) = sample_minimap(game);
    let g = Gray::from_frame(&patch);
    let phase = crate::compass::phase(&g, 92. * s, 92. * s, s);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bundled/map");
    let mut t = Tracker::new(
        Locator::new(Reference::load(&dir).unwrap(), Geometry::default()),
        Offset::default(),
    );
    let locate = |t: &mut Tracker| t.locate(&g, phase, 92., 92., s);
    let cold = locate(&mut t);
    eprintln!("Зал, старт {cold:?}");
    let anchor = crowns(0, 3420.2, 2299.8, 285.5);
    t.accept(&anchor, 0.638);
    let tracking = locate(&mut t);
    eprintln!("Зал, по соседству {tracking:?}");
    let m = t.fullmap(&screen);
    eprintln!("Зал, M {m:?}");
    let raw = crate::fullmap::locate(&t.below.reference, &screen);
    eprintln!("Зал, сопоставление {raw:?}");
    let (map, score) = m.expect("Большая карта, круглый зал");
    assert_eq!(map.floor, Some(0), "Игрок остаётся на уровне 1");
    assert!(distance(&map, &anchor) < 3.);
    t.accept(&map, score);
    let next = locate(&mut t);
    eprintln!("Зал, после М {next:?}");
    // Долгий просмотр карты сам по себе не означает выход на улицу.
    t.accept(&map, score);
    t.last_fix -= std::time::Duration::from_secs(12);
    t.minimap_hidden(std::time::Duration::from_secs(14));
    let stayed = locate(&mut t).pose.expect("Зал после долгого просмотра M");
    assert_eq!(stayed.floor, Some(0));
    assert!(distance(&stayed, &map) < 2.5);
    // Поворачиваем исходную мини-карту с кольцом в памяти. Стрелка игрока
    // в центре остаётся неподвижной, как при развороте камеры в игре.
    for delta in [90f32, 270., 180., 0.] {
        let mut rotated = Gray::new(g.w, g.h);
        let (sn, cs) = delta.to_radians().sin_cos();
        for y in 0..g.h {
            for x in 0..g.w {
                let (u, v) = (x as f32 - 92., y as f32 - 92.);
                rotated.data[y * g.w + x] = if u.hypot(v) < 15. {
                    g.data[y * g.w + x]
                } else {
                    g.sample(92. + u * cs - v * sn, 92. + v * cs + u * sn)
                        .unwrap_or(0.)
                };
            }
        }
        let ring = crate::compass::phase(&rotated, 92. * s, 92. * s, s);
        let h = crate::compass::bearing(&rotated, 92. * s, 92. * s, s, ring)
            .expect("Буквы после поворота");
        assert!(crate::navigation::shortest_turn(h as f64, 285.5 + delta as f64).abs() < 2.);
        // Резкий разворот может требовать второго кадра для проверки координат.
        let mut r = t.locate(&rotated, ring, 92., 92., s);
        if r.pose.as_ref().is_none_or(|p| p.source == "relative") {
            r = t.locate(&rotated, ring, 92., 92., s);
        }
        let q = r
            .pose
            .unwrap_or_else(|| panic!("Зал потерян после поворота на {delta}"));
        assert_eq!(q.floor, Some(0));
        assert!(distance(&q, &map) < 3.);
        assert!(crate::navigation::shortest_turn(q.heading.unwrap(), h as f64).abs() < 2.);
    }
    for r in [cold, tracking, next] {
        let p = r.pose.as_ref().unwrap_or_else(|| panic!("{r:?}"));
        assert!(
            p.floor == Some(0) && p.source == "minimap" && distance(p, &map) < 2.5,
            "{p:?}"
        );
        assert!(crate::navigation::shortest_turn(p.heading.unwrap(), 285.5).abs() < 2.);
        assert!((p.minimap_zoom - 3.76).abs() < 0.1);
    }
    assert!(crate::navigation::shortest_turn(map.heading.unwrap(), 320.).abs() < 5.);
    let raw = raw.unwrap();
    assert!(raw.accepted() && (raw.scale - 0.417).abs() < 0.01);
    let aligned = screen.pad(0, 0, 3, 0, [0; 3]);
    for h in [720, 900, 1080, 1440] {
        let ui = h as f32 / 1080.;
        let side = (184. * ui).round() as usize;
        let gray = Gray::from_frame(&patch.resize(side, side));
        let phase = crate::compass::phase(&gray, 92. * ui, 92. * ui, ui);
        let big = aligned.resize(h * 16 / 9, h);
        t.last = None;
        t.reset();
        let r = t.locate(&gray, phase, 92., 92., ui);
        let full = t.fullmap(&big);
        eprintln!("Зал {h}p {r:?} M {full:?}");
        let p = r.pose.expect("Первичная привязка после изменения размера");
        assert_eq!(p.floor, Some(0));
        assert!(distance(&p, &anchor) < 2.5);
        assert!(crate::navigation::shortest_turn(p.heading.unwrap(), 285.5).abs() < 3.);
        let (q, _) = full.expect("Стрелка на карте изменённого размера");
        assert!(q.floor == Some(0) && distance(&p, &q) < 3.);
    }
    t.last = None;
    t.reset();
    let (first, _) = t.fullmap(&screen).expect("Старт с карты М");
    assert_eq!(first.floor, Some(0));
    assert!(distance(&first, &anchor) < 3.);
    t.set_mode(Mode::Sewer(4));
    let pinned = locate(&mut t).pose.unwrap();
    assert_eq!(pinned.floor, Some(3));
    t.set_mode(Mode::Auto);
    assert_eq!(locate(&mut t).pose.unwrap().floor, Some(3));
    assert_eq!(t.fullmap(&screen).unwrap().0.floor, Some(3));
}

#[test]
fn crowns_keeps_confirmed_floor_in_a_shared_passage() {
    let mut t = tunnel_tracker();
    t.accept(&crowns(0, 3410.1, 2357.5, 359.5), 0.652);
    assert!(!t.confirm(&crowns(3, 3410., 2356., 359.5), 0.733, 0.));
    assert!(
        !t.confirm(&crowns(3, 3410.1, 2354.1, 359.5), 0.719, 0.),
        "Яркость общей лестницы не меняет этаж"
    );
    let mut anchor = crowns(0, 3408.4, 2340.1, 1.);
    anchor.source = "fullmap".into();
    t.accept(&anchor, 0.864);
    let step = crowns(0, 3410., 2340., 1.);
    assert!(t.confirm(&step, 0.607, 0.), "Ближняя точка сразу после M");
    t.accept(&step, 0.607);
    t.estimate = Some(crowns(0, 3408.4, 2330., 2.5));
    t.estimate.as_mut().unwrap().source = "relative".into();
    assert!(
        t.confirm(&crowns(0, 3409., 2329., 2.5), 0.556, 0.),
        "Уточнение относительного шага"
    );
    t.misses = 17;
    let mut old_zoom = crowns(0, 3409., 2329., 2.5);
    old_zoom.minimap_zoom = 1.;
    for _ in 0..3 {
        assert!(
            !t.confirm(&old_zoom, 0.95, 0.),
            "Относительный шаг не снимает калибровку мини-карты"
        );
    }
}

#[test]
fn crowns_short_surface_flash_away_from_exit_does_not_switch_layers() {
    let mut t = tunnel_tracker();
    let mut a = crowns(0, 3408.4, 2340.1, 1.);
    a.source = "fullmap".into();
    t.accept(&a, 0.864);
    t.last_fix -= std::time::Duration::from_secs(10);
    t.misses = 61;
    let mut est = crowns(0, 3425.7, 2321.1, 0.5);
    est.source = "relative".into();
    t.estimate = Some(est.clone());
    for (x, y, score) in [
        (3428., 2323., 0.716),
        (3430.9, 2322.3, 0.928),
        (3429.1, 2322.2, 0.935),
    ] {
        assert!(
            !t.confirm(&PlayerPose::at(x, y), score, 0.),
            "Ложный выход в середине тоннеля"
        );
    }
    assert_eq!(t.position(), Some(&est));
    t.last_fix -= std::time::Duration::from_secs(148);
    assert!(
        t.retry_delay(2.) < 0.3,
        "Поиск у прохода не должен засыпать после Alt+Tab"
    );
}

#[test]
fn crowns_sustained_exit_and_explicit_surface_still_work() {
    let mut t = tunnel_tracker();
    let last = crowns(0, 3425.7, 2321.1, 0.5);
    t.accept(&last, 0.91);
    let street = PlayerPose::at(3430.9, 2322.3);
    for _ in 0..6 {
        assert!(!t.confirm(&street, 0.92, 0.12));
    }
    t.pending.as_mut().unwrap().since -= std::time::Duration::from_millis(1100);
    assert!(t.confirm(&street, 0.92, 0.12));
    t.set_mode(Mode::Surface);
    assert!(!t.confirm(&street, 0.92, 0.12));
    assert!(t.confirm(&street, 0.92, 0.12));
}

#[test]
fn crowns_walk_from_entrance_to_round_room() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bundled/map");
    let city = Reference::load(&dir).unwrap();
    let street = city_sample(&city, 3433., 2370.4);
    let flash = city_sample(&city, 3430.9, 2322.3);
    let mut t = Tracker::new(Locator::new(city, Geometry::default()), Offset::default());
    let floor = &FLOORS[0];
    let img = floor.image();
    // Синтетический маршрут по исходной схеме через известные точки
    // журнала. Одна проба с изменённым масштабом, шумом и значком.
    let mut path = vec![(3432., 2370., 270.); 3];
    path.extend((1..=7).map(|n| (3432. - 3. * n as f64, 2370., 270.)));
    path.extend((1..=15).map(|n| (3410., 2370. - 3. * n as f64, 359.5)));
    path.extend((1..=7).map(|n| (3410. + 3. * n as f64, 2324., 1.)));
    path.extend((1..=6).map(|n| (3430., 2324. - 3. * n as f64, 0.5)));
    path.extend((1..=4).map(|n| (3430. - 2.4 * n as f64, 2306. - 1.5 * n as f64, 324.)));
    path.extend((0..=12).map(|n| (3420.4, 2300., (285.5 + 30. * n as f32) % 360.)));
    for noise in [false, true] {
        t.accept(&PlayerPose::at(3433., 2370.4), 0.95);
        let mut absolute = 0;
        let mut found = 0;
        let mut bad = Vec::new();
        for (idx, &(x, y, h)) in path.iter().enumerate() {
            if idx == 31 {
                for _ in 0..3 {
                    let r = frame(&mut t, &flash, 0.);
                    assert!(r.pose.is_none_or(|p| p.floor == Some(0)));
                    assert_eq!(t.active(), Some(0));
                }
            }
            let mut g = sample_floor(floor, &img, x, y, h, if noise { 3.71 } else { TUNNEL_ZOOM });
            if noise {
                for (n, v) in g.data.iter_mut().enumerate() {
                    let (u, w) = ((n % 184) as i32, (n / 184) as i32);
                    *v = if (u - 120).pow(2) + (w - 61).pow(2) < 36 {
                        238.
                    } else {
                        0.86 * *v + 14. + ((idx + 7 * n) % 14) as f32
                    };
                }
            }
            let res = t.locate_view(Minimap {
                gray: &g,
                center: (92., 92.),
                scale: 1.,
                phase: (-h, 0.65),
                bearing: if noise && idx % 7 == 5 { None } else { Some(h) },
            });
            if let Some(p) = res.pose {
                let d = (p.x - x).hypot(p.y - y);
                found += 1;
                if p.source == "minimap" {
                    absolute += 1;
                }
                if d > 5.
                    || p.floor != Some(0)
                    || (p.minimap_zoom - TUNNEL_ZOOM).abs() > 0.1
                    || !t.on_floor(&p)
                {
                    bad.push((idx, x, y, p.x, p.y, p.floor, p.minimap_zoom, res.score));
                }
            }
        }
        eprintln!(
            "Проход к залу, помехи={noise}, найдено {found}/{}, по карте {absolute}, отклонения {bad:?}",
            path.len()
        );
        assert!(bad.is_empty() && found >= path.len() * 9 / 10 && absolute >= path.len() * 4 / 5);
    }
    let exit = crowns(0, 3432., 2370., 270.);
    t.accept(&exit, 0.93);
    assert!(frame(&mut t, &street, 0.).pose.is_none());
    let outside = frame(&mut t, &street, 0.).pose.expect("Выход у люка");
    assert!(outside.floor.is_none() && distance(&outside, &exit) < 5.);
}

#[test]
fn detailed_minimap_identifies_distinct_tunnels() {
    let mut t = tunnel_tracker();
    let mut failures = Vec::new();
    for (floor, x, y) in [
        (0, 3420.4, 2300.),
        (1, 2778., 2891.),
        (2, 2792., 2823.),
        (3, 2778., 2891.),
        (4, 4312.4, 2383.),
        (5, 4744., 905.),
        (6, 2497., 656.),
    ] {
        let img = FLOORS[floor].image();
        for angle in [28., 136., 270.] {
            t.last = None;
            t.reset();
            let g = sample_floor(&FLOORS[floor], &img, x, y, angle, TUNNEL_ZOOM);
            let r = t.locate_view(Minimap {
                gray: &g,
                center: (92., 92.),
                scale: 1.,
                phase: (-angle, 0.8),
                bearing: Some(angle),
            });
            let ok = r.pose.as_ref().is_some_and(|p| {
                p.floor == Some(floor)
                    && (p.x - x).hypot(p.y - y) < 4.
                    && p.heading == Some(angle as f64)
            });
            if !ok {
                failures.push((floor, angle, r));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn distinctive_stairs_can_change_the_confirmed_floor() {
    let mut t = tunnel_tracker();
    let (x, y, h) = (2778., 2891., 28.);
    t.accept(&crowns(0, x, y, h), 0.92);
    for i in [1, 3, 0] {
        let gray = scaled_shot(i, x, y, h as f32, TUNNEL_ZOOM);
        let view = Minimap {
            gray: &gray,
            center: (92., 92.),
            scale: 1.,
            phase: (-h as f32, 0.85),
            bearing: Some(h as f32),
        };
        let first = t.locate_view(view);
        assert!(
            first.pose.is_none(),
            "Смена только после подтверждения: {first:?}"
        );
        let second = t.locate_view(view);
        assert!(
            second
                .pose
                .as_ref()
                .is_some_and(|p| p.floor == Some(i) && (p.x - x).hypot(p.y - y) < 4.),
            "Этаж {i} {second:?}"
        );
    }
}

#[test]
fn city_map_background_cannot_replace_a_confirmed_tunnel() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bundled/map");
    let city = Reference::load(&dir).unwrap();
    let mut screen = Frame::new(960, 540);
    // Внешний ориентир из журнала, который в игре оставался за схемой.
    let bg = PlayerPose::at(3587., 2145.);
    for j in 0..screen.h {
        for i in 0..screen.w {
            let val = city
                .level(2)
                .sample(
                    (bg.x as f32 - 1.) * 0.5 + (i as f32 - 480.),
                    (bg.y as f32 - 1.) * 0.5 + (j as f32 - 270.),
                )
                .unwrap();
            let n = (j * screen.w + i) * 3;
            screen.data[n..n + 3].fill(val as u8);
        }
    }
    let mut t = Tracker::new(Locator::new(city, Geometry::default()), Offset::default());
    let surface = t.fullmap(&screen).expect("Холодный старт на поверхности").0;
    assert!(surface.floor.is_none() && distance(&surface, &bg) < 5.);
    let here = crowns(0, 3420.2, 2299.8, 285.5);
    t.accept(&here, 0.9);
    t.reset();
    assert!(
        t.fullmap(&screen).is_none(),
        "Подземная привязка не должна смещаться по фону"
    );
    t.set_mode(Mode::Surface);
    assert_eq!(t.fullmap(&screen).unwrap().0, surface);
}

#[test]
fn fast_surface_turns_do_not_move_the_player() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bundled/map");
    let city = Reference::load(&dir).unwrap();
    let mut loc = Locator::new(city, Geometry::default());
    let mut p = PlayerPose::at(4210.9, 2204.4);
    p.heading = Some(121.);
    loc.seed(Some(p.clone()));
    for angle in [301_f32, 91., 355., 5., 180., 180., 121.] {
        let gray = city_frame(&loc.reference, p.x as f32, p.y as f32, angle);
        let view = Minimap {
            gray: &gray,
            phase: ((-angle).rem_euclid(90.), 0.70),
            bearing: Some(angle),
            center: (92., 92.),
            scale: 1.,
        };
        let result = loc.locate_view(view, None, 1., false);
        let q = result.pose.expect("Улица при повороте камеры");
        assert_eq!(q.heading, Some(angle as f64));
        assert!(distance(&q, &p) < 4.);
    }
}

#[test]
fn teleport_from_crowns_after_map_does_not_require_second_loading_screen() {
    use std::time::Duration;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bundled/map");
    let city = Reference::load(&dir).unwrap();
    let mut t = Tracker::new(Locator::new(city, Geometry::default()), Offset::default());
    // Координаты, курс и интервал между M и возвратом компаса из журнала
    // Crowns. Изображения получены из тайлов, экран игры не нужен.
    let mut before = crowns(0, 3178.4, 2460.1, 276.5);
    before.source = "fullmap".into();
    let blank = Gray::new(184, 184);
    let angle = 121.;
    let path = [(4207., 2203.), (4209., 2203.7), (4210.9, 2204.4)];
    let samples = path.map(|(x, y)| city_frame(&t.city.reference, x, y, angle));
    for (gap, misses) in [(15534, 0), (15534, 8), (1500, 4), (1500, 0)] {
        t.accept(&before, 0.828);
        t.last_fix -= Duration::from_millis(gap);
        t.minimap_hidden(Duration::from_millis(gap + 1200));
        for _ in 0..misses {
            assert!(frame(&mut t, &blank, 41.).pose.is_none());
            assert_eq!(t.position(), Some(&before));
            assert!(t.retry_delay(crate::worker::RETRY_MAX) <= 0.18);
        }
        // Если M закрыли недавно, первые два несовпадения разрешают
        // поиск за пределами старого района без второго экрана загрузки.
        if gap == 1500 && misses == 0 {
            for _ in 0..2 {
                let r = t.locate_view(Minimap {
                    gray: &samples[0],
                    phase: ((-angle).rem_euclid(90.), 0.71),
                    bearing: Some(angle),
                    center: (92., 92.),
                    scale: 1.,
                });
                assert!(r.pose.is_none());
            }
            assert!(t.can_relocate);
        }
        for (i, g) in samples.iter().enumerate() {
            let r = t.locate_view(Minimap {
                gray: g,
                phase: ((-angle).rem_euclid(90.), 0.71),
                bearing: Some(angle),
                center: (92., 92.),
                scale: 1.,
            });
            if i < 2 {
                assert!(
                    r.pose.is_none() && t.confirming(),
                    "Должны проверять выход при {gap} мс и {misses} пустых кадрах: {r:?}"
                );
                assert_eq!(t.active(), Some(0));
            } else {
                let p = r
                    .pose
                    .as_ref()
                    .unwrap_or_else(|| panic!("Нет выхода после {misses} промахов: {r:?}"));
                assert_eq!(p.floor, None);
                assert_eq!(p.source, "minimap");
                assert!((p.x - 4210.9).hypot(p.y - 2204.4) < 4., "{p:?}");
                assert_eq!(p.heading, Some(121.));
                assert!(!t.can_relocate && !t.confirming());
            }
        }
    }
}

#[test]
fn teleport_guard_survives_map_close_without_fast_travel() {
    let mut t = tunnel_tracker();
    let mut here = crowns(0, 3420.4, 2300.1, 285.5);
    here.source = "fullmap".into();
    t.accept(&here, 0.83);
    t.minimap_hidden(std::time::Duration::from_millis(1300));
    assert!(!t.can_relocate);
    let gray = scaled_shot(0, 3420.4, 2300.1, 285.5, TUNNEL_ZOOM);
    let p = frame(&mut t, &gray, 285.5)
        .pose
        .expect("Продолжение после M");
    assert!(p.floor == Some(0) && distance(&p, &here) < 3.);
    let flash = PlayerPose::at(4210.9, 2204.4);
    for _ in 0..5 {
        assert!(!t.confirm(&flash, 0.93, 0.2));
    }
    t.minimap_hidden(std::time::Duration::from_millis(350));
    for _ in 0..5 {
        assert!(!t.confirm(&flash, 0.93, 0.2));
    }
    t.set_mode(Mode::Sewer(1));
    t.minimap_hidden(std::time::Duration::from_secs(16));
    for _ in 0..5 {
        assert!(!t.confirm(&flash, 0.99, 0.));
    }
}

/// Последняя привязка у люка, мини-карта ~3 с не совпадала, игрок ушёл по улице на 40 ед.
/// Верная уличная привязка вне зоны входа подтверждается тремя совпадениями подряд,
/// а не отклоняется как «ложный повтор у входа».
#[test]
fn street_walk_away_from_hatch_is_confirmed() {
    let mut t = tunnel_tracker();
    let start = PlayerPose::at(4659.9, 1279.7);
    t.accept(&start, 0.9);
    assert!(t.at_entry());
    t.last_fix = std::time::Instant::now() - std::time::Duration::from_secs(3);
    t.misses = 3;
    let street = PlayerPose::at(4659.9, 1239.7);
    assert!(!t.near_exit(&street), "точка теста должна быть вне зоны входа");
    assert!(!t.confirm(&street, 0.9, 0.1));
    assert!(!t.confirm(&street, 0.9, 0.1));
    assert!(t.confirm(&street, 0.9, 0.1));
    // слабое или неоднозначное совпадение по-прежнему не принимается
    t.pending = None;
    assert!(!t.confirm(&street, 0.65, 0.1));
    assert!(!t.confirm(&street, 0.9, 0.8));
}

/// После загрузки глобальный поиск идёт часто, но не бесконечно: после
/// RELOCATE_FAST_MISSES промахов — обычная задержка.
#[test]
fn fast_relocation_retries_are_bounded() {
    let mut t = tunnel_tracker();
    t.last = None;
    t.can_relocate = true;
    t.misses = 5;
    assert_eq!(t.retry_delay(2.), 0.08);
    t.misses = super::RELOCATE_FAST_MISSES;
    assert_eq!(t.retry_delay(2.), 0.18);
    t.misses = super::RELOCATE_FAST_MISSES + 1;
    assert_eq!(t.retry_delay(2.), 2.);
}
