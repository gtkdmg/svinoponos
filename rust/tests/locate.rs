//! Позиция по мини-карте на настоящих скриншотах (сверено с SIFT-привязкой Python-версии) и автоотметка.

use std::path::PathBuf;

use svinoponos::autocollect::{AutoCollector, Context, Decision};
use svinoponos::config::{Config, defaults};
use svinoponos::frame::Frame;
use svinoponos::glossary;
use svinoponos::locator::{Geometry, Locator, Reference};
use svinoponos::markers::Marker;
use svinoponos::navigation::PlayerPose;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn frame(p: &std::path::Path) -> Frame {
    Frame::load(p).unwrap_or_else(|e| panic!("нужен тестовый кадр {}: {e}", p.display()))
}

fn locate(file: &str, lookup: bool) -> (f64, f64, f64) {
    let shot = frame(&root().join(file));
    let cfg = Config::open(std::env::temp_dir().join(format!("svp-loc-{}.json", std::process::id())));
    let (reg, gx, gy, gr) = cfg.minimap_capture();
    let s = (shot.w as f64 / 1920.0).min(shot.h as f64 / 1080.0);
    let (x, y, w, h) = reg.scaled(0, 0, shot.w as i64, shot.h as i64);
    let crop = shot.crop(x as usize, y as usize, (x + w) as usize, (y + h) as usize);
    let mut loc = Locator::new(Reference::load(&root().join("rust").join("data").join("bundled").join("map")).unwrap(), Geometry { radius: gr as f32, ..Default::default() });
    let r = loc.locate(&crop, gx as f32, gy as f32, s as f32, None);
    let p1 = r.pose.expect("позиция найдена");
    if lookup {
        let r2 = loc.locate(&crop, gx as f32, gy as f32, s as f32, None);
        let p2 = r2.pose.expect("локальный поиск");
        assert!((p1.x - p2.x).abs() < 3.0 && (p1.y - p2.y).abs() < 3.0);
    }
    (p1.x, p1.y, p1.heading.unwrap())
}

fn near(got: (f64, f64, f64), want: (f64, f64, f64)) {
    let d = (got.0 - want.0).hypot(got.1 - want.1);
    let dh = svinoponos::navigation::shortest_turn(got.2, want.2).abs();
    assert!(d < 8.0 && dh < 3.0, "получено {got:?}, ожидалось {want:?}");
}

#[test]
fn minimap_positions_match_python_sift() {
    near(locate("docs/test_screenshot.png", true), (1917.0, 3193.0, 249.7));
}

#[test]
#[ignore = "нужны все пять внешних кадров docs/screens/1.png … 5.png"]
fn extra_minimap_positions_match_python_sift() {
    for i in 1..=5 {
        near(locate(&format!("docs/screens/{i}.png"), i == 1), (2413.0, 1983.0, 64.4));
    }
}

#[test]
#[ignore = "нужны три внешних кадра мини-карты из docs/screens/rec"]
fn recorded_frames_match_python_sift() {
    // контрольные кадры (JPEG), на которых старая версия путала место с однотонными участками карты
    for (f, want) in [
        ("minimap-street", (5107.3, 1589.7, 356.5)),
        ("minimap-before-highlight", (5003.5, 1548.1, 1.4)),
        ("minimap-square", (2147.8, 1800.5, 212.9)),
    ] {
        near(locate(&format!("docs/screens/rec/{f}.jpg"), false), want);
    }
}

#[test]
#[ignore = "нужна пара кадров слежения из docs/screens/rec"]
fn tracking_finds_hard_frame() {
    // мини-карту почти целиком закрывает подсвеченное здание: по всей карте не найти, но рядом с прошлой
    // позицией (кадр 10 секунд назад, ~100 ед.) — находится, как в игре
    let dir = root().join("docs/screens/rec");
    let (a, b) = (dir.join("minimap-before-highlight.jpg"), dir.join("minimap-highlight.jpg"));
    let cfg = Config::open(std::env::temp_dir().join(format!("svp-trk-{}.json", std::process::id())));
    let (reg, gx, gy, gr) = cfg.minimap_capture();
    let mut loc = Locator::new(Reference::load(&root().join("rust").join("data").join("bundled").join("map")).unwrap(), Geometry { radius: gr as f32, ..Default::default() });
    for (p, global, want) in [(a, true, (5003.5, 1548.1, 1.4)), (b, false, (5015.9, 1454.6, 335.7))] {
        let shot = frame(&p);
        let (x, y, w, h) = reg.scaled(0, 0, shot.w as i64, shot.h as i64);
        let crop = shot.crop(x as usize, y as usize, (x + w) as usize, (y + h) as usize);
        let r = loc.locate(&crop, gx as f32, gy as f32, 1.0, None);
        assert_eq!(r.global, global, "после первой привязки нужен локальный поиск");
        let pos = r.pose.expect("нужны обе позиции для проверки слежения");
        near((pos.x, pos.y, pos.heading.unwrap()), want);
    }
}

#[test]
fn no_minimap_no_position() {
    let p = root().join("docs/test_screenshot.png");
    let shot = frame(&p);
    let crop = shot.crop(900, 400, 1084, 584); // середина экрана, мини-карты там нет
    let mut loc = Locator::new(Reference::load(&root().join("rust").join("data").join("bundled").join("map")).unwrap(), Geometry::default());
    let r = loc.locate(&crop, 92.0, 92.0, 1.0, None);
    assert!(r.pose.is_none() && !r.ring_visible, "{:?}", r.status);
}

#[test]
fn locate_check_rejects_missing_or_unusable_frames() {
    let dir = tempfile::tempdir().unwrap();
    for p in [dir.path().join("absent.png"), root().join("rust/tests/data/reward_strip.png")] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_svinoponos-locate"))
            .arg(root().join("rust/data/bundled/map")).arg("--check").arg(&p).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "ошибочный контрольный кадр {}", p.display());
        assert!(String::from_utf8_lossy(&out.stderr).contains("[FAIL]"));
    }
}

#[test]
fn level_of_hints() {
    assert_eq!(glossary::level_of("chest on the roof of the bank", "surface"), "elevated");
    assert_eq!(glossary::level_of("second floor, behind the bar", "surface"), "elevated");
    assert_eq!(glossary::level_of("1st floor of the cafe", "surface"), "indoor");
    assert_eq!(glossary::level_of("Under the bridge.", "surface"), "ground");
    assert_eq!(glossary::level_of("whatever", "sewer"), "underground");
}

#[test]
fn autocollect_marks_nearest_and_skips_repeat() {
    let cfg = defaults();
    let mut a = Marker::simple(1, 100.0, 100.0, 2, "surface", "verified", "Луг");
    let mut b = Marker::simple(2, 108.0, 100.0, 2, "surface", "verified", "Луг");
    b.hint = "on the roof".into(); // ближе по прямой не важно: на крыше менее вероятно
    a.hint = String::new();
    let far = Marker::simple(3, 400.0, 400.0, 2, "surface", "verified", "Луг");
    let ms = vec![b, a, far];
    let st = |_id: i64| "remaining".to_string();
    let mut pose = PlayerPose::at(104.0, 100.0);
    pose.source = "minimap".into();
    let mut ac = AutoCollector::default();
    let cx = Context { markers: &ms, status: &st, pose: &pose, fix_age: 0.1, cfg: &cfg, current: None };
    match ac.decide(&cx, &["x1000".to_string()]) {
        Decision::Mark { id, .. } => assert_eq!(id, 1),
        d => panic!("{d:?}"),
    }
    // то же уведомление ещё раз на том же месте — пропуск
    assert!(matches!(ac.decide(&cx, &["x1000".to_string()]), Decision::Skip(_)));
    // далеко от точек — отметки нет
    let mut ac2 = AutoCollector::default();
    let p2 = PlayerPose::at(1000.0, 1000.0);
    let cx2 = Context { markers: &ms, status: &st, pose: &p2, fix_age: 0.1, cfg: &cfg, current: None };
    assert!(matches!(ac2.decide(&cx2, &["x10".to_string()]), Decision::Skip(_)));
}

fn crop_of(p: &std::path::Path) -> (Frame, f32, f32, f32) {
    let cfg = Config::open(std::env::temp_dir().join(format!("svp-amb-{}.json", std::process::id())));
    let (reg, gx, gy, gr) = cfg.minimap_capture();
    let shot = frame(p);
    let (x, y, w, h) = reg.scaled(0, 0, shot.w as i64, shot.h as i64);
    (shot.crop(x as usize, y as usize, (x + w) as usize, (y + h) as usize), gx as f32, gy as f32, gr as f32)
}

#[test]
fn minimap_recovers_after_missing_frames_at_changed_scale() {
    let (crop, gx, gy, gr) = crop_of(&root().join("docs/test_screenshot.png"));
    let reference = Reference::load(&root().join("rust/data/bundled/map")).unwrap();
    let mut loc = Locator::new(reference, Geometry { radius: gr, ..Default::default() });
    for s in [1.0f32, 1.5, 1.0] {
        let visible = crop.resize((crop.w as f32 * s) as usize, (crop.h as f32 * s) as usize);
        for global in [true, false] {
            let r = loc.locate(&visible, gx, gy, s, None);
            let p = r.pose.expect("после загрузки видимая мини-карта снова даёт позицию");
            assert!(r.ring_visible);
            assert_eq!(r.global, global, "масштаб {s}");
            near((p.x, p.y, p.heading.unwrap()), (1917.0, 3193.0, 249.7));
        }
        let blank = Frame::new(visible.w, visible.h);
        for _ in 0..5 {
            let r = loc.locate(&blank, gx, gy, s, None);
            assert!(r.pose.is_none() && !r.ring_visible, "прежняя позиция не должна выдаваться за свежую");
        }
    }
}

#[test]
#[ignore = "нужны кадры у входа и в здании из docs/screens/rec"]
fn ambiguous_minimap_gives_no_position() {
    // в здании мини-карта показывает свою схему — совпадения есть, но такие же
    // почти везде, позиции быть не должно
    let dir = root().join("docs/screens/rec");
    let files = ["building-inside"].map(|f| dir.join(format!("{f}.jpg")));
    let reference = Reference::load(&root().join("rust").join("data").join("bundled").join("map")).unwrap();
    let mut loc = Locator::new(reference, Geometry::default());
    for p in &files {
        let (crop, gx, gy, gr) = crop_of(p);
        loc.geometry.radius = gr;
        loc.reset();
        let r = loc.locate(&crop, gx, gy, 1.0, None);
        assert!(r.pose.is_none(), "{}: {:?} {}", p.display(), r.pose, r.status);
    }
    // и при слежении: снаружи у входа позиция есть, внутри здания — пропадает, а не прыгает
    let (crop, gx, gy, _) = crop_of(&dir.join("building-entrance.jpg"));
    loc.reset();
    let p = loc.locate(&crop, gx, gy, 1.0, None).pose.expect("у входа");
    near((p.x, p.y, p.heading.unwrap()), (4078.7, 982.9, p.heading.unwrap()));
    let (crop, gx, gy, _) = crop_of(&files[0]);
    let r = loc.locate(&crop, gx, gy, 1.0, None);
    assert!(r.pose.is_none(), "в здании: {:?}", r.pose);
}

#[test]
#[ignore = "нужны пять контрольных кадров большой карты и загрузки из docs/screens/rec"]
fn fullmap_screen_gives_position() {
    // экран большой карты (M) с разным приближением и с открытой панелью места; эталон — Python (SIFT)
    let dir = root().join("docs/screens/rec");
    let cases = [
        ("map-normal", Some((2798.4, 1939.6))), // обычное приближение
        ("map-distant", Some((2708.4, 820.1))),  // сильно отдалено
        ("map-sidebar", Some((4596.6, 1031.3))), // справа панель описания места
        ("outside-game", None),                   // рабочий стол
        ("loading", None),                   // экран загрузки
    ];
    let reference = Reference::load(&root().join("rust").join("data").join("bundled").join("map")).unwrap();
    for (f, want) in cases {
        let shot = frame(&dir.join(format!("{f}.jpg")));
        let fix = svinoponos::fullmap::locate(&reference, &shot).filter(|r| r.accepted());
        match (want, fix) {
            (Some((x, y)), Some(r)) => assert!((r.x - x).hypot(r.y - y) < 8.0, "{f}: {r:?}"),
            (None, None) => {}
            (w, r) => panic!("{f}: ожидалось {w:?}, получено {r:?}"),
        }
    }
}
