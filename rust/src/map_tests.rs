//! Контрольные кадры из ресурсов проекта. Только для тестов, без чтения экрана и записи изображений.

use std::path::Path;
use std::sync::LazyLock;

use crate::frame::{Frame, Gray};
use crate::locator::{Geometry, LocateResult, Locator, Reference};
use crate::maplayout::{self, MapLayout};
use crate::navigation::shortest_turn;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

pub(crate) fn screen() -> &'static Frame {
    static SHOT: LazyLock<Frame> = LazyLock::new(|| {
        Frame::load(&Path::new(ROOT).join("../docs/test_screenshot.png")).expect("нужен docs/test_screenshot.png")
    });
    &SHOT
}

pub(crate) fn city() -> Reference {
    static CITY: LazyLock<Reference> = LazyLock::new(|| {
        Reference::load(&Path::new(ROOT).join("data/bundled/map")).expect("нужны тайлы города")
    });
    CITY.clone()
}

// Для рендеринга берём исходные тайлы без уменьшения, независимо от пирамиды поиска.
fn pixels() -> &'static Gray {
    static MAP: LazyLock<Gray> = LazyLock::new(|| {
        maplayout::assemble_gray(&Path::new(ROOT).join("data/bundled/map")).expect("нет исходной карты").1
    });
    &MAP
}

// На контрольном кадре камера смотрит на 249,7°. Поворачиваем только кольцо с буквами,
// чтобы курс находился самим компасом, а не передавался в поиск готовым числом.
pub(crate) fn with_compass(terrain: &Gray, heading: f32) -> Frame {
    static RING: LazyLock<Gray> = LazyLock::new(|| Gray::from_frame(&screen().crop(98, 50, 282, 234)));
    let (sn, cs) = (heading - 249.7).to_radians().sin_cos();
    let mut out = Frame::new(184, 184);
    for (i, pixel) in out.data.chunks_exact_mut(3).enumerate() {
        let (x, y) = ((i % 184) as f32 - 92., (i / 184) as f32 - 92.);
        let r = x.hypot(y);
        let v = if r >= 70. {
            RING.sample(92. + cs * x - sn * y, 92. + sn * x + cs * y).unwrap_or(0.)
        } else if r <= 14. {
            RING.data[i]
        } else {
            terrain.data[i]
        };
        pixel.fill(v.round() as u8);
    }
    out
}

fn minimap(x: f32, y: f32, heading: f32) -> Frame {
    let mut terrain = Gray::new(184, 184);
    let (sn, cs) = heading.to_radians().sin_cos();
    for (i, value) in terrain.data.iter_mut().enumerate() {
        let (u, v) = ((i % 184) as f32 - 92., (i / 184) as f32 - 92.);
        *value = pixels().sample(x + 1.369 * (cs * u - sn * v), y + 1.369 * (sn * u + cs * v)).unwrap();
    }
    with_compass(&terrain, heading)
}

fn check(r: &LocateResult, x: f64, y: f64, heading: f64) {
    let p = r.pose.as_ref().unwrap_or_else(|| panic!("нет позиции ({x}, {y}): {r:?}"));
    assert!(r.ring_visible && (p.x - x).hypot(p.y - y) < 8., "{r:?}");
    assert!(shortest_turn(p.heading.unwrap(), heading).abs() < 3., "{r:?}");
}

#[test]
fn same_city_point_at_five_resolutions() {
    let crop = minimap(2413., 1983., 64.4);
    let mut loc = Locator::new(city(), Geometry::default());
    for height in [720, 900, 1080, 1440, 2160] {
        let s = height as f32 / 1080.;
        let side = (184. * s).round() as usize;
        let f = crop.resize(side, side);
        loc.reset();
        for global in [true, false] {
            let r = loc.locate(&f, 92., 92., s, None);
            check(&r, 2413., 1983., 64.4);
            assert_eq!(r.global, global, "{height}p");
        }
    }
}

#[test]
fn jpeg_minimaps_find_three_city_landmarks() {
    let mut loc = Locator::new(city(), Geometry::default());
    for (x, y, h) in [(5107.3, 1589.7, 356.5), (5003.5, 1548.1, 1.4), (2147.8, 1800.5, 212.9)] {
        let mut jpg = Vec::new();
        let f = minimap(x, y, h);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 68)
            .encode(&f.data, 184, 184, image::ExtendedColorType::Rgb8).unwrap();
        let f = Frame::from_rgb(184, 184, image::load_from_memory(&jpg).unwrap().into_rgb8().into_raw());
        loc.reset();
        let r = loc.locate(&f, 92., 92., 1., None);
        check(&r, x as f64, y as f64, h as f64);
        assert!(r.global);
    }
}

fn highlighted(frame: &Frame, half_width: usize, light: u8) -> Frame {
    let mut f = frame.clone();
    for y in 93 - half_width..91 + half_width {
        let center = (y * f.w + 92) * 3;
        f.data[center - 3 * half_width..center + 3 * half_width].fill(light);
    }
    f
}

#[test]
fn tracking_recovers_occluded_neighbour() {
    let mut loc = Locator::new(city(), Geometry::default());
    let previous = minimap(5003.5, 1548.1, 1.4);
    let clear = minimap(5015.9, 1454.6, 335.7);
    // Заливка перекрывает центр. До исправления при яркости 195 находилась точка (1363, 837).
    for (light, side) in [(195, 184), (175, 123), (220, 245)] {
        let covered = highlighted(&clear, 37, light).resize(side, side);
        let s = side as f32 / 184.;
        loc.reset();
        // Без прошлой позиции глобальный поиск идёт с увеличенной маской центра.
        let cold = loc.locate(&covered, 92., 92., s, None);
        assert!(cold.global, "{cold:?}");
        check(&cold, 5015.9, 1454.6, 335.7);
        loc.reset();
        let back = loc.locate(&previous, 92., 92., 1., None);
        check(&back, 5003.5, 1548.1, 1.4);
        assert!(back.global);
        let tracked = loc.locate(&covered, 92., 92., s, None);
        check(&tracked, 5015.9, 1454.6, 335.7);
        assert!(!tracked.global);
        check(&loc.locate(&clear, 92., 92., 1., None), 5015.9, 1454.6, 335.7);
    }
}

#[test]
fn cold_search_recovers_streets_around_a_wide_highlight() {
    // На грубом уровне одиночные пробы пропускали эти кварталы.
    for (x, y, h, w, light) in [
        (3023.9, 2164.5, 326.5, 44, 220), (4008.3, 1148.5, 3.3, 50, 195),
        (5168.3, 1444.7, 70.3, 55, 175),
    ] {
        let covered = highlighted(&minimap(x, y, h), w, light);
        let mut loc = Locator::new(city(), Geometry::default());
        let first = loc.locate(&covered, 92., 92., 1., None);
        assert!(first.global, "{first:?}");
        check(&first, x.into(), y.into(), h.into());
    }
}

#[test]
fn wide_highlight_does_not_move_the_player_to_another_district() {
    // На этих участках заливку можно принять за другой район или схему канализации.
    // Проверяем и поиск по городу, и результат, который получит окно в авторежиме.
    let read = |tracker: &mut crate::sewer::Tracker, f: &Frame| {
        let g = Gray::from_frame(f);
        let phase = crate::compass::phase(&g, 92., 92., 1.);
        tracker.locate(&g, phase, 92., 92., 1.)
    };
    for (x, y, h, w, light) in [
        (4172.4, 837.2, 197., 55, 175), (4172.4, 837.2, 197., 54, 145),
        (4172.4, 837.2, 197., 60, 145), (2716.3, 1087.9, 102.6, 55, 175),
        (3230.5, 2205.7, 1.2, 50, 195),
        (5003.5, 1548.1, 1.4, 37, 195), (5003.5, 1548.1, 1.4, 37, 220),
        (4302., 2750.5, 182.9, 37, 195), (3478.8, 2268.4, 265.4, 55, 175),
    ] {
        let clear = minimap(x, y, h);
        let covered = highlighted(&clear, w, light);
        let mut loc = Locator::new(city(), Geometry::default());
        let mut tracker = crate::sewer::Tracker::new(Locator::new(city(), Geometry::default()), Default::default());
        for r in [loc.locate(&covered, 92., 92., 1., None), read(&mut tracker, &covered)] {
            assert!(r.ring_visible, "{r:?}");
            // При нехватке деталей допустим пропуск. Если позиция есть, она обязана быть верной.
            if let Some(p) = &r.pose {
                check(&r, x.into(), y.into(), h.into());
                assert!(p.floor.is_none() && p.layer == "surface", "{r:?}");
            }
        }
        check(&read(&mut tracker, &clear), x.into(), y.into(), h.into());
    }
}

// Улица у северной лестницы под широкой заливкой; компас и стрелка видны.
fn covered_street() -> (Frame, Frame) {
    let clear = minimap(4116.2, 2556.2, 261.6);
    let mut covered = highlighted(&clear, 57, 172);
    for (i, pixel) in covered.data.chunks_exact_mut(3).enumerate() {
        let r = ((i % 184) as f32 - 92.).hypot((i / 184) as f32 - 92.);
        if r <= 14. || r >= 70. { pixel.copy_from_slice(&clear.data[3 * i..3 * i + 3]); }
    }
    (clear, covered)
}

#[test]
fn a_covered_street_is_not_a_cold_start_in_the_sewer() {
    // При 720p широкая заливка с видимыми компасом и стрелкой давала слабое
    // совпадение со схемой у северной лестницы, когда улиц ещё не видно.
    let (clear, covered) = covered_street();
    let mut tracker = crate::sewer::Tracker::new(Locator::new(city(), Geometry::default()), Default::default());
    let s = 123. / 184.;
    let mut read = |f: &Frame| {
        let g = Gray::from_frame(&f.resize(123, 123));
        let phase = crate::compass::phase(&g, 92. * s, 92. * s, s);
        tracker.locate(&g, phase, 92., 92., s)
    };
    let cold = read(&covered);
    assert!(cold.ring_visible && cold.pose.is_none(), "{cold:?}");
    let recovered = read(&clear);
    check(&recovered, 4116.2, 2556.2, 261.6);
    assert!(recovered.pose.unwrap().floor.is_none());
}

#[test]
fn a_covered_street_after_teleport_does_not_move_to_the_sewer() {
    // Тот же кадр, что и при холодном старте, но после известной уличной позиции
    // и загрузки: этаж снова неизвестен, хотя прошлая позиция сохранена.
    let (clear, covered) = covered_street();
    let mut tracker = crate::sewer::Tracker::new(Locator::new(city(), Geometry::default()), Default::default());
    let s = 123. / 184.;
    let read = |tracker: &mut crate::sewer::Tracker, f: &Frame| {
        let g = Gray::from_frame(&f.resize(123, 123));
        let phase = crate::compass::phase(&g, 92. * s, 92. * s, s);
        tracker.locate(&g, phase, 92., 92., s)
    };
    check(&read(&mut tracker, &minimap(2147.8, 1800.5, 212.9)), 2147.8, 1800.5, 212.9);
    tracker.minimap_hidden(std::time::Duration::from_secs(3));
    for _ in 0..4 {
        let r = read(&mut tracker, &covered);
        assert!(r.ring_visible && r.pose.as_ref().is_none_or(|p| p.floor.is_none()), "{r:?}");
    }
    // Новая позиция после загрузки подтверждается за несколько кадров.
    for _ in 0..2 { read(&mut tracker, &clear); }
    let recovered = read(&mut tracker, &clear);
    check(&recovered, 4116.2, 2556.2, 261.6);
    assert!(recovered.pose.unwrap().floor.is_none());
}

#[test]
fn automatic_tracking_keeps_the_street_when_one_ray_is_too_bright() {
    let clear = minimap(2147.8, 1800.5, 212.9);
    let mut t = crate::sewer::Tracker::new(Locator::new(city(), Geometry::default()), Default::default());
    // Улица на юго-западе продолжает заливку почти до самого кольца компаса.
    for f in [&clear, &highlighted(&clear, 40, 145), &highlighted(&clear, 44, 145), &clear] {
        let g = Gray::from_frame(f);
        let phase = crate::compass::phase(&g, 92., 92., 1.);
        let r = t.locate(&g, phase, 92., 92., 1.);
        check(&r, 2147.8, 1800.5, 212.9);
        let p = r.pose.unwrap();
        assert!(p.floor.is_none() && p.layer == "surface" && p.source == "minimap");
    }
}

#[test]
fn a_small_highlight_does_not_block_initial_location() {
    let mut loc = Locator::new(city(), Geometry::default());
    let mut f = minimap(2413., 1983., 64.4);
    for y in 80..104 {
        for x in 80..104 {
            let i = 3 * (y * 184 + x);
            f.data[i..i + 3].fill(220);
        }
    }
    let first = loc.locate(&f, 92., 92., 1., None);
    check(&first, 2413., 1983., 64.4);
    assert!(first.global);
}

#[test]
fn identical_blocks_are_ambiguous_even_after_a_known_entrance() {
    // Два одинаковых квартала по обе стороны от уникального входа. Оба доступны локальному поиску.
    let mut half = Gray::new(512, 512);
    for (cx, x, y) in [(128, 2413., 1983.), (256, 4078.7, 982.9), (384, 2413., 1983.)] {
        for j in 0..112 {
            for i in 0..112 {
                half.data[(200 + j) * 512 + cx + i - 56] =
                    pixels().sample(x + 2. * (i as f32 - 55.5), y + 2. * (j as f32 - 55.5)).unwrap();
            }
        }
    }
    let reference = Reference::from_half(MapLayout { cols: 1, rows: 1, tile: 1024 }, half);
    let mut loc = Locator::new(reference, Geometry::default());
    let outside = minimap(4078.7, 982.9, 64.4);
    let inside = minimap(2413., 1983., 64.4);
    for warm in [false, true] {
        loc.reset();
        if warm {
            check(&loc.locate(&outside, 92., 92., 1., None), 512., 512., 64.4);
        }
        let r = loc.locate(&inside, 92., 92., 1., None);
        assert!(r.ring_visible && r.pose.is_none(), "{r:?}");
        assert!(r.score > 0.6 && (r.score - r.second).abs() < 0.05, "{r:?}");
    }
}

#[test]
fn full_map_handles_zoom_side_panel_and_non_map_screens() {
    let reference = city();
    let mut f = Frame::new(1280, 720);
    for (x, y, scale, panel) in [(2798.4, 1939.6, 1., false), (2708.4, 820.1, 2.3, false), (4596.6, 1031.3, 0.8, true)] {
        for (i, p) in f.data.chunks_exact_mut(3).enumerate() {
            let (u, v) = ((i % f.w) as f32 * 1.5, (i / f.w) as f32 * 1.5);
            if panel && u >= 1330. {
                p.fill(if v % 50. < 7. { 190 } else { 28 });
            } else {
                p.fill(pixels().sample(x + (u - 960.) * scale, y + (v - 540.) * scale).unwrap_or(0.) as u8);
            }
        }
        let m = crate::fullmap::locate(&reference, &f).expect("видна карта города");
        assert!(m.accepted() && (m.x - x as f64).hypot(m.y - y as f64) < 8., "{m:?}");
        assert!((m.scale - scale).abs() < 0.05, "{m:?}");
    }
    // Однотонная загрузка и контрастный узор, не связанный с картой.
    f.data.fill(12);
    assert!(crate::fullmap::locate(&reference, &f).is_none());
    for (i, p) in f.data.chunks_exact_mut(3).enumerate() {
        p.fill(if (i % f.w / 48 + i / f.w / 36) % 2 == 0 { 175 } else { 35 });
    }
    assert!(!crate::fullmap::locate(&reference, &f).is_some_and(|m| m.accepted()));
}
