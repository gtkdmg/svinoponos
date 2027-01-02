//! Те же проверки, что tests/test_core.py и tests/test_features.py в Python-версии.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Once;

use svinoponos::config::{self, Config, Region};
use svinoponos::markers::{self, Filter, Marker, Types};
use svinoponos::navigation::{PlayerPose, Router, bearing, relative_angle, shortest_turn};
use svinoponos::planner::{LAYER_PENALTY, plan_route, prune_surplus};
use svinoponos::profile::Profile;
use svinoponos::{exploration, glossary};

static INIT: Once = Once::new();

fn home() -> PathBuf {
    INIT.call_once(|| {
        let d = std::env::temp_dir().join(format!("svinoponos-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        // SAFETY: вызывается один раз до любых обращений к окружению из тестов
        unsafe { std::env::set_var("SVINOPONOS_HOME", &d) };
    });
    PathBuf::from(std::env::var("SVINOPONOS_HOME").unwrap())
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn mk(id: i64, x: f64, y: f64) -> Marker {
    Marker::simple(id, x, y, 2, "surface", "verified", "Луг")
}

fn mkl(id: i64, x: f64, y: f64, layer: &str, status: &str) -> Marker {
    Marker::simple(id, x, y, 2, layer, status, "Луг")
}

#[test]
fn region_scaling() {
    let r = Region::new(35, 1044, 175, 36);
    assert_eq!(r.scaled(0, 0, 1920, 1080), (35, 1044, 175, 36));
    assert_eq!(r.scaled(100, 50, 2560, 1440), (147, 1442, 233, 48));
    assert_eq!(r.scaled(0, 0, 2560, 1080).0, 35);
}

#[test]
fn config_roundtrip_and_defaults() {
    let dir = home().join("cfg1");
    std::fs::create_dir_all(&dir).unwrap();
    let mut c = Config::open(dir.join("config.json"));
    c.set_minimap_circle(200.0, 150.0, 70.0).unwrap();
    let c2 = Config::open(c.path.clone());
    assert_eq!(c2.minimap_circle(), (200.0, 150.0, 70.0));
    let (reg, gx, gy, r) = c2.minimap_capture();
    assert_eq!((gx, gy, r), (88.0, 88.0, 70.0));
    assert_eq!(reg.w, 176);
    assert!(c2.presets().iter().any(|(n, _)| n == config::EFFICIENT));
    assert_eq!(c2.nav()["route_mode"], "plan");
    assert_eq!(c2.data["marker_style"]["mode"], "icons");
    // старый файл без новых ключей всё равно загружается и дополняется
    let mut c3 = Config::open(c.path.clone());
    c3.data["presets"].as_object_mut().unwrap().shift_remove(config::EFFICIENT);
    c3.data.as_object_mut().unwrap().shift_remove("marker_style");
    c3.save().unwrap();
    let c4 = Config::open(c.path.clone());
    assert!(c4.presets().iter().any(|(n, _)| n == config::EFFICIENT));
    assert_eq!(c4.data["marker_style"]["mode"], "icons");
    // Сохранённый выбор пользователя 2.1.8 важнее нового значения по умолчанию.
    let mut old = c4;
    old.data["marker_style"]["mode"] = serde_json::json!("circles");
    old.save().unwrap();
    assert_eq!(Config::open(old.path).data["marker_style"]["mode"], "circles");
}

#[test]
fn minimap_keeps_first_choice_and_legacy_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let mut cfg = Config::open(path.clone());
    assert_eq!(cfg.data["minimap_overlay"]["enabled"], true);
    assert_eq!(cfg.data["minimap_overlay"]["show_target_line"], true);
    cfg.data["minimap_overlay"]["show_target_line"] = false.into();
    cfg.save().unwrap();
    let saved = Config::open(path.clone());
    assert_eq!(saved.data["minimap_overlay"]["show_target_line"], false);
    assert_eq!(saved.data["minimap_overlay"]["enabled"], true);
    cfg.data["minimap_overlay"]["enabled"] = false.into();
    cfg.save().unwrap();
    let saved = Config::open(path.clone());
    assert_eq!(saved.data["minimap_overlay"]["enabled"], false);
    assert_eq!(saved.data["minimap_overlay"]["show_target_line"], false);

    for old in [r#"{"minimap_overlay":{"enabled":false}}"#,
                r#"{"mm_default_on":false,"minimap_overlay":{"enabled":false}}"#] {
        std::fs::write(&path, old).unwrap();
        let cfg = Config::open(path.clone());
        assert_eq!(cfg.data["minimap_overlay"]["enabled"], false);
        assert_eq!(cfg.data["minimap_overlay"]["show_target_line"], true);
        cfg.save().unwrap();
        assert_eq!(Config::open(path.clone()).data["minimap_overlay"]["enabled"], false);
    }
}

#[test]
fn migrate_portable_218_profiles_map_and_custom_settings() {
    use std::fs;
    use svinoponos::paths;
    let root = tempfile::tempdir().unwrap();
    let old = root.path().join("SvinoPonos-2.1.8/data");
    let new = root.path().join(concat!("SvinoPonos-", env!("CARGO_PKG_VERSION"), "/data"));
    let legacy = root.path().join("legacy");
    for dir in ["profiles/backups", "map"] {
        fs::create_dir_all(old.join(dir)).unwrap();
    }
    let config = serde_json::json!({
        "language": "en", "last_profile": "1234567890",
        "data_file": old.join("markers_merged.csv"), "hotkeys": {"collect": "Ctrl+Shift+K"},
        "presets": {"Свои цели": [5, 16]}, "minimap_overlay": {"enabled": false},
        "navigation": {"preset": "Свои цели", "layer": "surface", "hidden": {"ids":[22], "types":[121]}},
        "updates": {"check": false}, "overlay": {"details": {"chest": {"enabled": false}}}
    });
    let journal = "\u{feff}".to_owned() + r#"{"states":{"12":"collected","13":"review"},"settings":{"mine":1}}"#;
    fs::write(old.join("config.json"), config.to_string()).unwrap();
    fs::write(old.join("profiles/1234567890.json"), &journal).unwrap();
    fs::write(old.join("profiles/backups/1234567890-20000101-000000.json"), &journal).unwrap();
    fs::write(old.join("profiles/local.json"), r#"{"states":{"27":"postponed"}}"#).unwrap();
    fs::write(old.join("markers_merged.csv"), "my base").unwrap();
    fs::write(old.join("map/6_4.webp"), "my tile").unwrap();
    let moved = paths::migrate_from(&old, &legacy, &new);
    assert!(moved.errors.is_empty(), "{:?}", moved.errors);
    let cfg = Config::open(new.join("config.json"));
    for key in ["language", "last_profile", "hotkeys", "presets", "minimap_overlay", "navigation", "updates", "overlay"] {
        if let Some(values) = config[key].as_object() {
            for (field, value) in values {
                assert_eq!(&cfg.data[key][field], value, "{key}.{field}");
            }
        } else {
            assert_eq!(cfg.data[key], config[key]);
        }
    }
    assert_eq!(PathBuf::from(cfg.data["data_file"].as_str().unwrap()), new.join("markers_merged.csv"));
    assert!(cfg.hidden_targets().ids.contains(&22));
    assert!(cfg.hidden_targets().types.contains(&121));
    let profiles = new.join("profiles");
    let mut main = Profile::open("1234567890", Some(profiles.clone())).unwrap();
    assert_eq!(main.status(12), "collected");
    assert_eq!(main.status(13), "review");
    assert_eq!(main.settings["mine"], 1);
    assert_eq!(Profile::open("local", Some(profiles)).unwrap().status(27), "postponed");
    let backup = main.backups().pop().unwrap();
    main.set_status(12, "remaining", true).unwrap();
    main.restore(&backup).unwrap();
    assert_eq!(main.status(12), "collected");
    assert_eq!(fs::read_to_string(old.join("profiles/1234567890.json")).unwrap(), journal);
    assert_eq!(fs::read_to_string(old.join("config.json")).unwrap(), config.to_string());
    assert_eq!(fs::read_to_string(new.join("map/6_4.webp")).unwrap(), "my tile");
}

#[test]
fn config_reads_python_file() {
    // файл, записанный Python-версией: пользовательские значения сохраняются
    let dir = home().join("cfg2");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("config.json");
    std::fs::write(&p, r#"{"hotkeys": {"collect": "Ctrl+Shift+K"}, "presets": {"Мой": [2]}, "capture": {"interval_ms": 250}}"#).unwrap();
    let c = Config::open(p);
    assert_eq!(c.data["hotkeys"]["collect"], "Ctrl+Shift+K");
    assert_eq!(c.data["hotkeys"]["startstop"], "Ctrl+Alt+F7");
    assert_eq!(c.data["capture"]["interval_ms"], 40); // старое значение поправлено, как в Python
    let names: Vec<String> = c.presets().into_iter().map(|(n, _)| n).collect();
    assert_eq!(names[0], "Мой");
    assert!(names.contains(&"Сундуки".to_string()));
}

#[test]
fn utf8_bom_keeps_existing_windows_settings() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("config.json");
    std::fs::write(&p, "\u{feff}{\"hotkeys\":{\"collect\":\"Shift+F6\"},\"language\":\"en\"}").unwrap();
    let settings = Config::open(p.clone());
    assert_eq!(settings.data["language"], "en");
    assert_eq!(settings.data["hotkeys"]["collect"], "Shift+F6");
    assert!(!p.with_extension("broken.json").exists());
}

#[test]
fn custom_targets_share_progress() {
    let dir = home().join("custom_targets");
    let path = dir.join("config.json");
    let mut cfg = Config::open(path.clone());
    cfg.save_targets(Some(&[2, 121].into()), &Default::default()).unwrap();
    let mut cfg = Config::open(path.clone());
    assert_eq!(cfg.nav()["preset"], config::CUSTOM);
    let mut profile = Profile::open("4000000000", Some(dir)).unwrap();
    let points = [Marker::simple(42, 0., 0., 2, "surface", "confirmed", ""),
                  Marker::simple(43, 1., 1., 121, "surface", "confirmed", "")];
    let remaining = |cfg: &Config, profile: &Profile, name: &str| {
        let ids = cfg.presets().into_iter().find(|(n, _)| n == name).unwrap().1.unwrap();
        let filter = Filter { types: Types::Only(ids.into_iter().collect()), ..Default::default() };
        markers::filter_markers(&points, &filter).iter()
            .filter(|m| profile.status(m.id) == "remaining").map(|m| m.id).collect::<Vec<_>>()
    };
    assert_eq!(remaining(&cfg, &profile, "Сундуки"), [42]);
    assert_eq!(remaining(&cfg, &profile, config::EFFICIENT), [42]);
    profile.set_status(42, "collected", true).unwrap();
    assert!(remaining(&cfg, &profile, config::EFFICIENT).is_empty());
    assert_eq!(remaining(&cfg, &profile, config::CUSTOM), [43]);
    profile.undo();
    assert_eq!(remaining(&cfg, &profile, config::CUSTOM), [42, 43]);
    let hidden = config::HiddenTargets { ids: [42].into(), types: [121].into() };
    cfg.save_targets(None, &hidden).unwrap();
    let saved = Config::open(path.clone()).hidden_targets();
    assert!(points.iter().all(|m| saved.contains(m)));
    cfg.save_targets(Some(&Default::default()), &Default::default()).unwrap();
    assert!(remaining(&Config::open(path), &profile, config::CUSTOM).is_empty());
}

#[test]
fn profile_undo_backup() {
    let dir = home().join("prof");
    let mut p = Profile::open("4000000000", Some(dir.clone())).unwrap();
    assert!(p.set_status(5, "collected", true).unwrap() && p.status(5) == "collected");
    p.set_status(7, "postponed", true).unwrap();
    p.undo();
    assert_eq!(p.status(7), "remaining");
    p.redo();
    assert_eq!(p.status(7), "postponed");
    let b = p.backup().unwrap();
    assert!(b.exists());
    let p2 = Profile::open("4000000000", Some(dir.clone())).unwrap();
    assert_eq!(p2.status(5), "collected");
    assert!(Profile::open("123", Some(dir.clone())).is_err());
    // массовый перенос не понижает взятые
    let mut p3 = Profile::open("4000000000", Some(dir)).unwrap();
    let n = p3.apply_many(&[(5, "postponed".into()), (9, "collected".into())], "test").unwrap();
    assert_eq!(n, 1);
    assert_eq!(p3.status(5), "collected");
}

#[test]
fn profile_reads_python_file() {
    let dir = home().join("prof_py");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("4000000001.json"), r#"{"format": "svinoponos-clone/1", "uid": "4000000001",
        "states": {"12": "collected", "13": "remaining", "14": "bogus", "15": "review"},
        "history": [{"id": 12, "from": "remaining", "to": "collected", "at": "2026-12-19T10:00:00"}],
        "settings": {"x": 1}}"#).unwrap();
    let p = Profile::open("4000000001", Some(dir)).unwrap();
    assert_eq!(p.status(12), "collected");
    assert_eq!(p.status(13), "remaining");
    assert_eq!(p.status(14), "remaining");
    assert_eq!(p.status(15), "review");
    assert_eq!(p.history.len(), 1);
    assert_eq!(p.settings["x"], 1);
}

#[test]
fn router_hold_and_lock() {
    let (a, b) = (mk(1, 0.0, 0.0), mk(2, 100.0, 0.0));
    let ab = [a.clone(), b.clone()];
    let none = HashSet::new();
    let mut r = Router::new(Some(150.0));
    assert_eq!(r.pick(&ab, Some(&PlayerPose::at(10.0, 0.0)), &none).unwrap().id, 1);
    assert_eq!(r.pick(&ab, Some(&PlayerPose::at(90.0, 0.0)), &none).unwrap().id, 1);
    assert_eq!(r.pick(&ab, Some(&PlayerPose::at(200.0, 0.0)), &none).unwrap().id, 2);
    r.lock(Some(a.clone()));
    assert_eq!(r.pick(&ab, Some(&PlayerPose::at(100.0, 0.0)), &none).unwrap().id, 1);
    let post1: HashSet<i64> = [1].into();
    assert_eq!(r.pick(&ab, Some(&PlayerPose::at(10.0, 0.0)), &post1).unwrap().id, 1);
    r.unlock();
    assert_eq!(r.pick(&ab, Some(&PlayerPose::at(10.0, 0.0)), &post1).unwrap().id, 2);
}

#[test]
fn router_follows_plan_not_nearest() {
    let (a, b, c) = (mk(1, 0.0, 0.0), mk(2, 1000.0, 0.0), mk(3, 10.0, 0.0));
    let none = HashSet::new();
    let pose = PlayerPose::at(5.0, 0.0);
    let mut r = Router::new(Some(150.0));
    r.mode = "plan".into();
    r.set_plan(&[a.clone(), b.clone(), c.clone()]);
    assert_eq!(r.pick(&[a.clone(), b.clone(), c.clone()], Some(&pose), &none).unwrap().id, 1);
    assert_eq!(r.pick(&[b.clone(), c.clone()], Some(&pose), &none).unwrap().id, 2);
    assert_eq!(r.pick(&[b.clone(), c.clone()], Some(&pose), &[2].into()).unwrap().id, 3);
    let all = [a.clone(), b.clone(), c.clone()];
    let q: Vec<i64> = r.queue(&all, Some(&pose), &none, 200).iter().map(|m| m.id).collect();
    assert_eq!(q, vec![1, 2, 3]);
    r.mode = "nearest".into();
    assert_eq!(r.pick(&[b.clone(), c.clone()], Some(&pose), &none).unwrap().id, 3);
    r.mode = "plan".into();
    let d = mk(4, 7.0, 0.0);
    assert_eq!(r.pick(&[d, b], Some(&pose), &none).unwrap().id, 2);
}

#[test]
fn angles() {
    assert_eq!(bearing(0.0, 0.0, 0.0, -10.0), 0.0);
    assert_eq!(bearing(0.0, 0.0, 10.0, 0.0), 90.0);
    assert_eq!(bearing(0.0, 0.0, 0.0, 10.0), 180.0);
    assert_eq!(relative_angle(90.0, Some(90.0)), 0.0);
    assert_eq!(relative_angle(10.0, Some(350.0)), 20.0);
    assert_eq!(shortest_turn(350.0, 10.0), 20.0);
    assert_eq!(shortest_turn(10.0, 350.0), -20.0);
}

#[test]
fn glossary_names() {
    assert_eq!(glossary::district_ru("Луг"), "Мэдоу");
    assert_eq!(glossary::district_ru("Boutique"), "Модный квартал");
    assert_eq!(glossary::type_ru("Fine Chest", ""), "Изысканный сундук");
    assert_eq!(glossary::group_of(2), "chest");
    assert_eq!(glossary::group_of(99999), "other");
}

#[test]
fn hint_and_code() {
    assert_eq!(markers::clean_hint("{'en': 'Safe', 'ru': 'Сейф'}"), "Сейф");
    assert_eq!(markers::clean_hint("{'en': 'Window, 2468'}"), "Window, 2468");
    assert_eq!(markers::extract_code("door code 1234 here", 2).as_deref(), Some("1234"));
    assert_eq!(markers::extract_code("Window ..., 2468", 5).as_deref(), Some("2468"));
    assert_eq!(markers::extract_code("Window ..., 2468", 2), None);
}

#[test]
fn real_base() {
    // Из markers_cleaned.csv версии d31554b взяты все строки без подсказок и заметок.
    let cleaned = root().join("rust/tests/data/markers_cleaned.csv");
    let (raw, w) = markers::load_markers_raw(&cleaned).expect("нужна историческая база tests/data/markers_cleaned.csv");
    assert!(w.is_empty(), "{w:?}");
    assert_eq!(raw.len(), 1034);
    assert!(raw.iter().all(|m| !m.extra.contains_key("sources")));
    assert_eq!(raw.iter().filter(|m| m.layer == "sewer").count(), 100);
    let (ms, pairs) = markers::dedupe(raw);
    assert!(pairs.is_empty(), "старая база без колонки sources не должна меняться");
    assert_eq!(ms.len(), 1034);
    let f = Filter { types: Types::Only([1, 2, 3, 4, 16].into()), layer: Some("sewer".into()), ..Default::default() };
    let chests = markers::filter_markers(&ms, &f);
    assert_eq!(chests.len(), 60);
    assert!(chests.iter().all(|m| m.layer == "sewer" && matches!(m.type_id, 2..=4)));
}

// ---------------------------------------------------------------- планировщик

struct Lcg(u64);
impl Lcg {
    fn f(&mut self, hi: f64) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64 * hi
    }
}

fn path_len(order: &[Marker], start: Option<(f64, f64)>) -> f64 {
    let mut pts: Vec<(f64, f64)> = start.into_iter().collect();
    pts.extend(order.iter().map(|m| (m.x, m.y)));
    pts.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum()
}

fn permutations(v: &mut Vec<Marker>, k: usize, start: (f64, f64), best: &mut f64) {
    if k == v.len() {
        *best = best.min(path_len(v, Some(start)));
        return;
    }
    for i in k..v.len() {
        v.swap(k, i);
        permutations(v, k + 1, start, best);
        v.swap(k, i);
    }
}

#[test]
fn plan_matches_bruteforce_on_small_sets() {
    let mut rnd = Lcg(7);
    for _ in 0..6 {
        let mut ms: Vec<Marker> = (1..8).map(|i| mk(i, rnd.f(1000.0), rnd.f(1000.0))).collect();
        let start = (rnd.f(1000.0), rnd.f(1000.0));
        let mut best = f64::INFINITY;
        permutations(&mut ms, 0, start, &mut best);
        let got = path_len(&plan_route(&ms, Some(start), "surface", LAYER_PENALTY, 4.0).order, Some(start));
        assert!(got <= best * 1.03 + 1e-6, "{got} {best}");
    }
}

#[test]
fn plan_covers_every_point_once_and_beats_greedy() {
    let mut rnd = Lcg(3);
    let ms: Vec<Marker> = (1..400).map(|i| mk(i, rnd.f(6000.0), rnd.f(4000.0))).collect();
    let plan = plan_route(&ms, Some((3000.0, 2000.0)), "surface", LAYER_PENALTY, 2.0);
    let mut ids: Vec<i64> = plan.order.iter().map(|m| m.id).collect();
    ids.sort();
    assert_eq!(ids, (1..400).collect::<Vec<_>>());
    assert!(plan.length <= plan.greedy_length + 1e-6 && plan.saving() > 0.05);
    assert!(plan.seconds < 5.0);
}

#[test]
fn plan_edge_cases() {
    assert!(plan_route(&[], None, "surface", LAYER_PENALTY, 4.0).order.is_empty());
    let one = plan_route(&[mk(1, 5.0, 5.0)], None, "surface", LAYER_PENALTY, 4.0);
    assert_eq!(one.order.iter().map(|m| m.id).collect::<Vec<_>>(), vec![1]);
    let line: Vec<Marker> = [5, 1, 4, 2, 3].iter().map(|&i| mk(i, i as f64 * 100.0, 0.0)).collect();
    let got: Vec<i64> = plan_route(&line, None, "surface", LAYER_PENALTY, 4.0).order.iter().map(|m| m.id).collect();
    assert!(got == vec![1, 2, 3, 4, 5] || got == vec![5, 4, 3, 2, 1], "{got:?}");
}

#[test]
fn plan_keeps_layers_together() {
    let ms: Vec<Marker> = (1..11)
        .map(|i| mkl(i, i as f64 * 10.0, 0.0, if i % 2 == 1 { "sewer" } else { "surface" }, "verified"))
        .collect();
    let order = plan_route(&ms, Some((0.0, 0.0)), "surface", LAYER_PENALTY, 4.0).order;
    let switches = order.windows(2).filter(|w| w[0].layer != w[1].layer).count();
    assert!(switches <= 1);
}

#[test]
fn prune_surplus_prefers_trusted_and_close() {
    let c = vec![mkl(1, 0.0, 0.0, "surface", "verified"), mkl(2, 10.0, 0.0, "surface", "verified"),
                 mkl(3, 5000.0, 0.0, "surface", "verified"), mkl(4, 5.0, 5.0, "surface", "disputed")];
    let kept: HashSet<i64> = prune_surplus(&c, 2).iter().map(|m| m.id).collect();
    assert_eq!(kept, [1, 2].into());
    assert!(prune_surplus(&c, 0).is_empty());
    assert_eq!(prune_surplus(&c, 10).len(), 4);
}

#[test]
fn exploration_targets_match_sources_without_changing_saved_ids() {
    let root = root().join("rust");
    let csv = root.join("data/bundled/markers_merged.csv");
    let (rows, warnings) = markers::load_markers_raw(&csv).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let tracker = std::fs::read_to_string(root.join("tests/data/importer/tracker_2026-12.json")).unwrap();
    let raw = serde_json::from_str(&tracker).unwrap();
    let points = svinoponos::importer::tracker_points(&raw, false, &mut Default::default());
    let row = |id| rows.iter().find(|m| m.id == id).unwrap();
    for id in [2263, 2269, 2280, 2281, 2289, 2300, 2301, 2302, 2303, 3250] {
        let m = row(id);
        let p = points.iter().find(|p| p.sid == m.extra["tracker_id"]).unwrap();
        assert!(matches!(p.type_id, 7 | 9 | 10 | 48) && m.dist2d(p.x, p.y) < 20.);
        assert_eq!((m.type_id, &m.type_ru, &m.type_en), (p.type_id, &p.type_ru, &p.type_en), "#{id}");
    }
    // У этих двух записей категории трекера расходятся с типом на карте источника.
    for (id, tracker_type, wiki, kind, en) in [
        (2278, 7, "5000011121001", 10, "Grid Shutdown"),
        (2304, 9, "5000011224601", 48, "Spinotrode Reactivation"),
    ] {
        let m = row(id);
        let p = points.iter().find(|p| p.sid == m.extra["tracker_id"]).unwrap();
        assert_eq!(p.type_id, tracker_type);
        assert_eq!((m.extra["wiki_id"].as_str(), m.type_id, m.type_en.as_str()), (wiki, kind, en));
    }
    assert_eq!((row(2078).extra["wiki_id"].as_str(), row(2078).district.as_str()), ("103067", "Феликс"));
    for (id, name, floor) in [
        (2593, "North Church Quarter", "sewer-church-north"), (2594, "North Church Quarter", "sewer-church-north"),
        (2595, "North Church Quarter", "sewer-church-north"), (2610, "South Church Quarter", "sewer-church-south"),
        (2667, "Meadow", "sewer-park"), (2669, "Meadow", "sewer-park"),
        (3247, "Central Toroid", "sewer-four-crowns-1"), (3395, "Central Toroid", "sewer-four-crowns-1"),
    ] {
        let m = row(id);
        let p = points.iter().find(|p| p.sid == m.extra["tracker_id"]).unwrap();
        assert_eq!(p.sewer_floor, floor);
        assert_eq!(m.layer, "sewer");
        assert_eq!(glossary::district_en(&m.district), name);
        assert_eq!(m.type_id, p.type_id);
    }
    // Вся последовательность посылок от запада до южной Аднотации.
    for id in 25..=32 {
        assert_eq!(row(id).extra["wiki_id"], (100025 + id).to_string());
        assert_eq!(glossary::district_en(&row(id).district), "Finance Quarter");
    }
    assert_eq!(row(2548).status, svinoponos::importer::REMOVED_ON_TRACKER);
}

#[test]
fn existing_exploration_csv_keeps_user_data_and_unrelated_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("markers_merged.csv");
    let original = concat!(
        "id,x,y,z,zone,type_id,type_ru,status,hint,note,type_en,layer,sources,gg_id,wiki_id,street,tracker_id\n",
        "2300,3098.8,2619.8,0,Первая корона,6,Загадка,verified,Моя подсказка,Пометка,Puzzles (Mini Enigma),surface,tracker;silverpalace.gg;wiki,t11244601,5000011244601,Four Crowns Street,2300\n",
        "32,3798.1,3110.5,0,Центральный тороид,17,Посылка,verified,,,Lost Packages,surface,tracker;silverpalace.gg;wiki,100057,100057,Four Crowns Street,32\n",
        "2610,5061.2,2430,-1,Канализация · Бутик,2,Обычный сундук,verified,,,Basic Chest,sewer,tracker;silverpalace.gg;wiki,109059,6000000002610,Dayfair Way,2610\n",
        "3395,3072.5,2652.3,-1,Канализация · Первая корона,3,Богатый сундук,verified,,,Fine Chest,sewer,tracker;silverpalace.gg;wiki,111060,111060,Four Crowns Street,3395\n",
        "2301,10,12,0,Первая корона,6,Своя точка,verified,,,Custom,surface,local,,,,2301\n",
        "2302,100,115,0,Первая корона,6,Своя точка,verified,,,Custom,surface,tracker,,99999,,201\n"
    );
    std::fs::write(&path, original).unwrap();
    let (m, w) = markers::load_markers(&path).unwrap();
    assert!(w.is_empty());
    assert_eq!(m.len(), 6);
    assert_eq!((m[0].id, m[0].type_id, m[0].x), (2300, 48, 3098.8));
    assert_eq!((&*m[0].hint, &*m[0].note), ("Моя подсказка", "Пометка"));
    assert_eq!(m[1].district, "Финансовый квартал");
    assert_eq!(m[2].zone, "Канализация · Южный церковный квартал");
    assert_eq!(m[3].district, "Центральный тороид");
    assert!(m[4..].iter().all(|r| r.type_id == 6 && r.type_ru == "Своя точка"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
}

#[test]
fn quota_active_drops_points_the_game_does_not_ask_for() {
    home();
    let (ms, _) = markers::load_markers(&root().join("rust").join("data").join("bundled").join("markers_merged.csv")).unwrap();
    let f = Filter {
        types: Types::Only(config::FULL_TYPES.into_iter().collect()),
        statuses: Some(["verified", "community", "waiting", "site"].map(String::from).into()),
        ..Default::default()
    };
    let pool: Vec<Marker> = markers::filter_markers(&ms, &f).into_iter().cloned().collect();
    let need = exploration::quota_active(&ms, |_| "remaining".into(), glossary::district_en, &pool);
    assert_eq!(need.len(), 1021);
    let grids: Vec<_> = need.iter().filter(|m| m.type_id == 10).collect();
    assert_eq!(grids.len(), 34);
    assert!(grids.iter().all(|m| m.status == "verified"));
    assert_eq!(need.iter().filter(|m| m.type_id == 101 && m.layer == "surface").count(), 20);
    let sewer_chests = |district: &str| need.iter().filter(|m| m.layer == "sewer" && m.district == district
        && matches!(m.type_id, 2 | 3 | 4 | 16)).map(|m| m.id).collect::<HashSet<_>>();
    assert_eq!(sewer_chests("Луг"), [2666, 2667, 2668, 2669].into());
    assert_eq!(sewer_chests("Северный церковный квартал").len(), 5);
    assert_eq!(sewer_chests("Южный церковный квартал").len(), 6);
    assert_eq!(sewer_chests("Центральный тороид").len(), 45);
    assert!(sewer_chests("Набережная").is_empty());
    let data = exploration::load();
    let types: std::collections::HashMap<_, _> = exploration::kind_type().into_iter().collect();
    let mut counts = std::collections::HashMap::new();
    for m in &need {
        *counts.entry((m.type_id, glossary::district_en(&m.district))).or_insert(0i64) += 1;
    }
    for (kind, row) in &data {
        for district in exploration::districts_en() {
            let actual = counts.remove(&(types[kind], district.clone())).unwrap_or(0);
            assert_eq!(actual, row.per_district.get(&district).copied().unwrap_or(0), "{kind} / {district}");
        }
    }
    assert!(counts.is_empty());
    let total = data.iter().find(|(k, _)| k == "basic-chest").unwrap().1.per_district["Riverside"] as usize;
    let group: Vec<&Marker> = pool.iter().filter(|m| m.type_id == 2 && glossary::district_en(&m.district) == "Riverside").collect();
    assert!(group.len() >= total);
    let done: HashSet<i64> = group[..total].iter().map(|m| m.id).collect();
    let st = |i: i64| if done.contains(&i) { "collected".to_string() } else { "remaining".to_string() };
    let active: Vec<Marker> = pool.iter().filter(|m| st(m.id) == "remaining").cloned().collect();
    let left = exploration::quota_active(&ms, st, glossary::district_en, &active);
    assert!(!left.iter().any(|m| m.type_id == 2 && glossary::district_en(&m.district) == "Riverside"));
}

// ---------------------------------------------------------------- дубли базы (docs/duplicates_report.md)

fn src_marker(id: i64, x: f64, y: f64, t: i64, layer: &str, srcs: &str) -> Marker {
    let mut m = Marker::simple(id, x, y, t, layer, if srcs.contains("tracker") { "verified" } else { "site" }, "Луг");
    m.extra.insert("sources".into(), srcs.into());
    if !srcs.contains("tracker") && !srcs.contains("wiki") {
        m.note = "слой не указан в источнике".into();
    }
    m
}

#[test]
fn dedupe_rules() {
    let ms = vec![
        // трекер + сайты в 5 ед. — один противник
        src_marker(10, 100.0, 100.0, 15, "surface", "tracker"),
        src_marker(4000, 104.0, 103.0, 15, "surface", "silverpalace.gg;wiki"),
        // одна и та же точка у обоих: общий источник wiki — значит, wiki сама перечисляет две точки
        src_marker(11, 300.0, 300.0, 3, "sewer", "tracker;wiki"),
        src_marker(4001, 305.0, 300.0, 3, "surface", "silverpalace.gg;wiki"),
        // разные типы рядом — не трогаем
        src_marker(12, 500.0, 500.0, 2, "surface", "tracker"),
        src_marker(4002, 500.5, 500.0, 3, "surface", "silverpalace.gg;wiki"),
        // разный слой: вики знает слой — не склеиваем; только gg (слоя нет) — склеиваем
        src_marker(13, 700.0, 700.0, 12, "sewer", "tracker"),
        src_marker(4003, 703.0, 700.0, 12, "surface", "wiki"),
        src_marker(14, 900.0, 900.0, 50, "sewer", "tracker"),
        src_marker(4004, 903.0, 900.0, 50, "surface", "silverpalace.gg"),
        // два трекера и два сайта в ряд: пары один-к-одному с минимальной суммой
        src_marker(20, 1046.0, 703.4, 2, "surface", "tracker"),
        src_marker(21, 1053.5, 702.9, 2, "surface", "tracker"),
        src_marker(4005, 1049.0, 703.0, 2, "surface", "silverpalace.gg;wiki"),
        src_marker(4006, 1043.1, 704.8, 2, "surface", "silverpalace.gg;wiki"),
        // сундук «на одном месте» дважды (обе записи с сайтов)
        src_marker(30, 1500.0, 1500.0, 3, "surface", "tracker;silverpalace.gg;wiki"),
        src_marker(4007, 1500.0, 1500.5, 3, "surface", "silverpalace.gg;wiki"),
    ];
    let (out, pairs) = markers::dedupe(ms);
    let ids: HashSet<i64> = out.iter().map(|m| m.id).collect();
    let mut p = pairs.clone();
    p.sort();
    assert_eq!(p, vec![(10, 4000), (14, 4004), (20, 4006), (21, 4005), (30, 4007)]);
    for keep in [11, 4001, 12, 4002, 13, 4003] {
        assert!(ids.contains(&keep), "#{keep} не должен склеиваться");
    }
    let m10 = out.iter().find(|m| m.id == 10).unwrap();
    assert_eq!(m10.extra["sources"], "tracker;silverpalace.gg;wiki");
    assert_eq!((m10.x, m10.status.as_str()), (100.0, "verified"));
    assert_eq!(out.iter().find(|m| m.id == 14).unwrap().layer, "sewer");
}

#[test]
fn dedupe_real_base() {
    let (raw, _) = markers::load_markers_raw(&root().join("rust").join("data").join("bundled").join("markers_merged.csv")).unwrap();
    let (ms, pairs) = markers::dedupe(raw);
    let al = markers::alias_map(&pairs);
    // пары «трекер + сайты» и «на одном месте»: 1662 -> 1566 записей (база 2.1.5)
    assert_eq!((pairs.len(), ms.len()), (96, 1566));
    let ids: HashSet<i64> = ms.iter().map(|m| m.id).collect();
    // реальные пары из базы: (оставлен, убран)
    for (kept, dropped) in [(3717, 4128), (2521, 4167), (3389, 4125), (2398, 4159), (2821, 4201), (3034, 3764),
                            (3193, 3763), (3712, 4163), (1930, 4196), (2038, 4158), (2946, 4185), (2843, 3790), (2844, 3787), (2575, 3777), (3782, 4269), (3783, 4270)] {
        assert!(ids.contains(&kept) && !ids.contains(&dropped), "#{kept} / #{dropped}");
        assert_eq!(al.get(&dropped), Some(&kept));
    }
    // настоящие соседи остаются: обычный и богатый сундук в 0.9 ед., разные слухи на одном месте,
    // две разные точки спинотрода, сундуки на разных слоях, которые вики перечисляет отдельно
    for keep in [3768, 3769, 3880, 3881, 2271, 4174, 2593, 3793, 3347, 4249] {
        assert!(ids.contains(&keep), "#{keep}");
    }
    // слой берётся у записи, где он известен: два богатых сундука канализации (вики: этаж канализации)
    let m = ms.iter().find(|m| m.id == 3782).unwrap();
    assert_eq!((m.layer.as_str(), m.type_id), ("sewer", 3));
    let m = ms.iter().find(|m| m.id == 3717).unwrap();
    assert_eq!((m.extra["gg_id"].as_str(), m.extra["sources"].as_str()), ("t11210901", "tracker;silverpalace.gg;wiki"));
    // Состав базы после склейки. Число целей маршрута проверяем отдельно по каждому району.
    let count = |t: i64| ms.iter().filter(|m| m.type_id == t).count();
    assert_eq!(count(15), 13); // противники: было 17, у life 12 (ещё одна пара дальше 16 ед.)
    // 34 подтверждённых отключения сети и четыре запасные записи из вторичных источников.
    assert_eq!(count(10), 38);
    assert_eq!(ms.iter().filter(|m| m.type_id == 10 && m.status == "verified").count(), 34);
    assert_eq!(ms.iter().filter(|m| m.type_id == 10 && m.status == "site").count(), 4);
    assert_eq!(count(53), 7); // реставрация руин: было 10, у life 7
    assert_eq!(count(50), 6); // коллективные кошмары: было 10, у life 6
    assert_eq!(count(102), 129); // слухи не трогаем: 129 = life
    assert_eq!(count(5), 34); // сейфы: было 47, у life 30 (13 пар с тем же кодом сейфа)
    // отметки убранных id не теряются
    let st = |id: i64| if id == 4128 { "collected".to_string() } else if id == 3790 { "postponed".into() } else { "remaining".into() };
    let mut ch = markers::carry_statuses(&al, st);
    ch.sort();
    assert_eq!(ch, vec![(2843, "postponed".to_string()), (3717, "collected".to_string())]);
}

#[test]
fn legacy_csv_without_sources_keeps_neighbours_and_layers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("markers_cleaned.csv");
    std::fs::write(&path, "id,x,y,z,zone,type_id\n1,150,200,0,Луг,2\n2,153,201,0,Луг,2\n3,150,200,-5,Зал,2\n").unwrap();
    let (ms, warnings) = markers::load_markers(&path).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(ms.len(), 3);
    let f = Filter { types: Types::Only([2].into()), layer: Some("sewer".into()), ..Default::default() };
    let sewer = markers::filter_markers(&ms, &f);
    assert_eq!(sewer.iter().map(|m| m.id).collect::<Vec<_>>(), [3]);
}

#[test]
fn arrow_look_config_roundtrip_and_legacy() {
    use svinoponos::ui::overlay::{ArrowLook, ArrowStyle};
    // старые настройки «сверху + 120 px» — центр стрелки 120 + 32 px от верха при 1080p
    let old = serde_json::json!({"enabled": true, "anchor": "top", "offset_y": 120, "opacity": 0.92});
    let l = ArrowLook::from_cfg(&old);
    assert_eq!(l.style, ArrowStyle::Full);
    assert!((l.pos.1 - 152.0 / 1080.0).abs() < 1e-3, "{:?}", l.pos);
    assert_eq!(l.size(), egui::vec2(320.0, 64.0));
    // новые: стиль, цвет, размер, место
    let mut cfg = serde_json::json!({});
    let mut n = l;
    n.style = ArrowStyle::Chevron;
    n.scale = 1.5;
    n.color = egui::Color32::from_rgb(80, 220, 140);
    n.pos = (0.5, 0.36);
    n.write(&mut cfg);
    let back = ArrowLook::from_cfg(&cfg);
    assert_eq!(back.style, ArrowStyle::Chevron);
    assert_eq!(back.color, egui::Color32::from_rgb(80, 220, 140));
    assert!((back.scale - 1.5).abs() < 1e-6 && (back.pos.1 - 0.36).abs() < 1e-6);
    assert_eq!(cfg["color"], "#50dc8c");
}

#[test]
fn bundled_data_unpacks_on_a_new_computer() {
    // пустая папка приложения (как на новом компьютере): точки и карта берутся из exe
    let home = home();
    let _ = std::fs::remove_file(home.join("markers_merged.csv"));
    let _ = std::fs::remove_dir_all(home.join("map"));
    let done = svinoponos::paths::ensure_bundled_data();
    assert!(home.join("markers_merged.csv").is_file(), "{done:?}");
    assert_eq!(std::fs::read_dir(home.join("map")).unwrap().count(), 24);
    let (m, _) = svinoponos::markers::load_markers(&home.join("markers_merged.csv")).unwrap();
    assert!(m.len() > 1200, "{}", m.len());
    // второй запуск ничего не перезаписывает
    assert!(svinoponos::paths::ensure_bundled_data().is_empty());
}

/// Раздел конфига, который должен быть объектом, а в файле стал числом (правили руками), —
/// программа берёт его по умолчанию, а не падает при запуске.
#[test]
fn config_with_broken_section_does_not_crash() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("config.json");
    std::fs::write(&p, r#"{"navigation": 5, "regions": "x"}"#).unwrap();
    let c = Config::open(p.clone());
    assert!(!c.nav().is_empty());
    assert!(c.region("minimap").is_some());
    // исправленный файл сохранён
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    assert!(saved["navigation"].is_object());
}

/// Надёжная запись: временный файл не остаётся, содержимое целиком.
#[test]
fn atomic_write_and_unique_backup_names() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.json");
    svinoponos::paths::write_atomic(&p, b"one").unwrap();
    svinoponos::paths::write_atomic(&p, b"two").unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"two");
    assert!(!d.path().join("a.json.tmp").exists());

    // две копии за одну секунду не затирают друг друга
    let b = d.path().join("base.bak-20261222-101010.csv");
    assert_eq!(svinoponos::paths::unique_path(b.clone()), b);
    std::fs::write(&b, b"1").unwrap();
    assert_eq!(svinoponos::paths::unique_path(b.clone()), d.path().join("base.bak-20261222-101010_2.csv"));
    let m = d.path().join("map.bak-20261222-101010");
    std::fs::create_dir(&m).unwrap();
    assert_eq!(svinoponos::paths::unique_path(m), d.path().join("map.bak-20261222-101010_2"));
}

/// Нелепый размер карты с сайта (миллиарды тайлов) отбрасывается, а не вешает проверку карты.
#[test]
fn absurd_tracker_map_size_is_rejected() {
    use svinoponos::importer::tracker_map;
    let ok = serde_json::json!({"map": {"width": 6144, "height": 4096, "tileSize": 1024, "tiles": "/t/{x}_{y}.webp"}});
    let t = tracker_map(&ok).unwrap();
    assert_eq!((t.width, t.height, t.tile), (6144.0, 4096.0, 1024));
    for bad in [
        serde_json::json!({"map": {"width": 1e9, "height": 4096, "tileSize": 1024}}),
        serde_json::json!({"map": {"width": 6144, "height": 4096, "tileSize": 1}}),
        serde_json::json!({"map": {"width": -1, "height": 4096, "tileSize": 1024}}),
        serde_json::json!({"map": {"width": 6144, "height": 4096, "tileSize": 0}}),
    ] {
        assert!(tracker_map(&bad).is_none(), "{bad}");
    }
}

/// Две копии профиля за одну секунду: вторая не затирает первую и в списке идёт первой (новая).
#[test]
fn two_backups_in_one_second_keep_order() {
    let d = tempfile::tempdir().unwrap();
    let mut p = Profile::open("4000000000", Some(d.path().to_path_buf())).unwrap();
    p.set_status(1, "collected", true).unwrap();
    let a = p.backup().unwrap();
    p.set_status(2, "collected", true).unwrap();
    let b = p.backup().unwrap();
    assert_ne!(a, b);
    let list = p.backups();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0], b, "{list:?}");
}

#[test]
fn restore_oldest_at_limit_keeps_source_and_one_rollback_copy() {
    use svinoponos::profile::MAX_BACKUPS;
    let dir = tempfile::tempdir().unwrap();
    let mut p = Profile::open("local", Some(dir.path().to_path_buf())).unwrap();
    p.set_status(5, "collected", true).unwrap();
    let copies = dir.path().join("backups");
    std::fs::create_dir_all(&copies).unwrap();
    for i in 0..MAX_BACKUPS {
        std::fs::copy(&p.path, copies.join(format!("local-20000101-0000{i:02}.json"))).unwrap();
    }
    let before = p.backups();
    let selected = before.last().unwrap();
    p.set_status(5, "review", true).unwrap();
    p.restore(selected).unwrap();
    assert_eq!(p.status(5), "collected");
    assert_eq!(Profile::open("local", Some(dir.path().to_path_buf())).unwrap().status(5), "collected");
    assert!(selected.is_file());
    let after = p.backups();
    assert_eq!(after.len(), MAX_BACKUPS);
    assert_eq!(after.iter().filter(|f| !before.contains(f)).count(), 1);
    p.restore(&after[0]).unwrap();
    assert_eq!(p.status(5), "review");
}

#[test]
fn restore_rechecks_current_uid_before_replacing_or_rotating() {
    let t = tempfile::tempdir().unwrap();
    let mut a = Profile::open("1234567890", Some(t.path().to_path_buf())).unwrap();
    let mut b = Profile::open("1234567891", Some(t.path().to_path_buf())).unwrap();
    a.set_status(1, "collected", true).unwrap();
    b.set_status(7, "review", true).unwrap();
    let backup = a.backup().unwrap();
    let previous = std::fs::read(&b.path).unwrap();
    assert!(b.restore(&backup).is_err());
    assert_eq!(b.status(7), "review");
    assert!(b.backups().is_empty());
    assert_eq!(std::fs::read(&b.path).unwrap(), previous);
    for old in [r#"{"uid":1234567891,"states":{"3":"postponed"}}"#, r#"{"states":{"3":"postponed"}}"#] {
        let legacy = t.path().join("legacy.json");
        std::fs::write(&legacy, old).unwrap();
        b.restore(&legacy).unwrap();
        assert_eq!(b.status(3), "postponed");
    }
}

#[test]
fn failed_initial_read_cannot_overwrite_files_after_access_returns() {
    use std::fs;
    let d = tempfile::tempdir().unwrap();
    let cfg = d.path().join("config.json");
    let journal = d.path().join("local.json");
    // Файлы недоступны при первом чтении, но позднее снова доступны для записи.
    fs::create_dir(&cfg).unwrap();
    fs::create_dir(&journal).unwrap();
    let mut c = Config::open(cfg.clone());
    let mut p = Profile::open("local", Some(d.path().to_owned())).unwrap();
    fs::remove_dir(&cfg).unwrap();
    fs::remove_dir(&journal).unwrap();
    let settings = r#"{"language":"en"}"#;
    let progress = r#"{"states":{"17":"collected"}}"#;
    fs::write(&cfg, settings).unwrap();
    fs::write(&journal, progress).unwrap();
    assert!(c.save().is_err());
    assert!(p.set_status(18, "review", true).is_err());
    assert_eq!(fs::read_to_string(&cfg).unwrap(), settings);
    assert_eq!(fs::read_to_string(&journal).unwrap(), progress);
    c.load();
    p.load();
    assert_eq!(c.data["language"], "en");
    assert_eq!(p.status(17), "collected");
    c.save().unwrap();
    p.set_status(18, "review", true).unwrap();
}

#[test]
fn failed_write_keeps_progress_and_undo_stack_in_sync() {
    let t = tempfile::tempdir().unwrap();
    let mut p = Profile::open("local", Some(t.path().to_path_buf())).unwrap();
    p.set_status(1, "collected", true).unwrap();
    let blocked = p.path.with_extension("json.tmp");
    std::fs::create_dir(&blocked).unwrap();
    assert!(p.set_status(2, "review", true).is_err());
    assert_eq!(p.status(2), "remaining");
    assert!(p.undo().is_none());
    assert_eq!(p.status(1), "collected");
    assert_eq!(p.history.len(), 1);
    std::fs::remove_dir(&blocked).unwrap();
    assert_eq!(p.undo().unwrap().marker_id, 1);
    assert_eq!(p.status(1), "remaining");
    assert!(p.set_status(2, "review", true).unwrap());
    assert_eq!(Profile::open("local", Some(t.path().to_path_buf())).unwrap().status(2), "review");
}

#[test]
fn unreadable_backup_does_not_change_progress_or_rotate_copies() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Profile::open("local", Some(dir.path().to_path_buf())).unwrap();
    p.set_status(5, "postponed", true).unwrap();
    let original = std::fs::read(&p.path).unwrap();
    let bad = dir.path().join("bad.json");
    assert!(p.restore(&bad).is_err());
    for text in [
        "{", "{}", r#"{"states":{"5":"unknown"}}"#,
        r#"{"states":{"5":"collected","6":null}}"#,
        r#"{"states":{"broken":"review"}}"#,
    ] {
        std::fs::write(&bad, text).unwrap();
        assert!(p.restore(&bad).is_err(), "{text}");
    }
    assert_eq!(p.status(5), "postponed");
    assert_eq!(std::fs::read(&p.path).unwrap(), original);
    assert!(p.backups().is_empty());
}

#[test]
fn manually_copied_portable_config_uses_its_own_markers() {
    let tmp = tempfile::tempdir().unwrap();
    let previous = tmp.path().join("2.1.8/data");
    let current = tmp.path().join(concat!(env!("CARGO_PKG_VERSION"), "/data"));
    for d in [&previous, &current] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("markers_merged.csv"), "copy").unwrap();
    }
    let path = current.join("config.json");
    for name in ["markers_merged.csv", "external.csv"] {
        let external = previous.join(name);
        let cfg = serde_json::json!({"data_file": external});
        std::fs::write(&path, cfg.to_string()).unwrap();
        let expected = if name == "markers_merged.csv" { current.join(name) } else { external };
        assert_eq!(Config::open(path.clone()).data["data_file"], serde_json::json!(expected));
    }
}
