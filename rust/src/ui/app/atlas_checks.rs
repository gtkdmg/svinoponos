//! Проверяем настоящий ввод egui без окна игры и без доступа к рабочему профилю.
use super::*;
use egui::{Event as Input, Pos2, RawInput, Rect, pos2};

fn render(app: &mut App, ctx: &egui::Context, events: Vec<Input>, size: [f32; 2]) -> Vec<egui::epaint::ClippedShape> {
    render_scaled(app, ctx, events, size, 1.)
}

fn render_scaled(app: &mut App, ctx: &egui::Context, events: Vec<Input>, size: [f32; 2], dpi: f32) -> Vec<egui::epaint::ClippedShape> {
    let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size.into())), events, ..Default::default() };
    input.viewports.get_mut(&input.viewport_id).unwrap().native_pixels_per_point = Some(dpi);
    let mut out = ctx.run_ui(input, |ui| {
        app.refresh();
        app.atlas_window(ui);
        app.dialogs(ui.ctx());
        app.map_wizard_window(ui.ctx());
    });
    out.textures_delta.clear();
    out.shapes
}

/// Проверяем текст в видимой части окна. egui рисует и за границей прокрутки.
fn visible_label(app: &mut App, ctx: &egui::Context, size: [f32; 2], label: &str) -> Pos2 {
    for _ in 0..3 {
        render(app, ctx, vec![], size);
    }
    label_center(&render(app, ctx, vec![], size), size, label)
}

fn label_center(shapes: &[egui::epaint::ClippedShape], size: [f32; 2], label: &str) -> Pos2 {
    let screen = Rect::from_min_size(Pos2::ZERO, size.into());
    for shape in shapes {
        if let egui::Shape::Text(text) = &shape.shape
            && text.galley.text() == label
        {
            let bounds = text.visual_bounding_rect();
            assert!(screen.intersect(shape.clip_rect).contains_rect(bounds), "{label}: {bounds:?}, {:?}", shape.clip_rect);
            return bounds.center();
        }
    }
    panic!("Нет надписи «{label}» в окне {size:?}");
}

fn click(app: &mut App, ctx: &egui::Context, pos: Pos2, size: [f32; 2]) {
    // Два кадра учитывают изменение геометрии панели или модального окна.
    for _ in 0..2 {
        render(app, ctx, vec![Input::PointerMoved(pos)], size);
    }
    for pressed in [true, false] {
        render(app, ctx, vec![Input::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }], size);
    }
    render(app, ctx, vec![], size);
}

fn click_label(app: &mut App, ctx: &egui::Context, size: [f32; 2], label: &str) {
    let at = visible_label(app, ctx, size, label);
    click(app, ctx, at, size);
}

fn clean_app(test: &str, demo_pose: Option<(f64, f64, f64)>) -> Option<(App, egui::Context)> {
    // Не меняем окружение процесса, в котором параллельно идут остальные тесты.
    if std::env::var_os("SVINOPONOS_UI_CHILD").is_none() {
        let home = tempfile::tempdir().unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("ui::app::atlas_checks::{test}"), "--nocapture"])
            .env("SVINOPONOS_UI_CHILD", home.path())
            .env("SVINOPONOS_HOME", home.path())
            .env_remove("SVINOPONOS_LANG")
            .output()
            .unwrap();
        assert!(
            result.status.success() && home.path().join("config.json").is_file(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return None;
    }
    let sandbox = PathBuf::from(std::env::var_os("SVINOPONOS_UI_CHILD").unwrap());
    assert_eq!(paths::app_dir(), sandbox);
    assert!(!sandbox.join("profiles").exists() && !sandbox.join("config.json").exists());
    std::fs::write(sandbox.join("config.json"), r#"{"language":"ru","navigation":{"route_mode":"nearest"}}"#).unwrap();
    Some(open_test_app(demo_pose))
}

fn open_test_app(demo_pose: Option<(f64, f64, f64)>) -> (App, egui::Context) {
    let sandbox = PathBuf::from(std::env::var_os("SVINOPONOS_UI_CHILD").unwrap());
    assert_eq!(paths::app_dir(), sandbox);
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let app = App::new(
        &cc,
        Options {
            screenshot: Some(sandbox.join("unused.png")),
            demo_pose,
            overlay_preview: false,
            start: false,
            tab: None,
            calib_image: None,
        },
    );
    (app, ctx)
}

#[test]
fn atlas_interactions_in_clean_profile() {
    let Some((mut app, ctx)) = clean_app("atlas_interactions_in_clean_profile", Some((3010., 2200., 30.))) else { return };
    let sandbox = paths::app_dir();
    let small = [400., 540.];
    render(&mut app, &ctx, vec![], small);
    let id = app.target.as_ref().unwrap().id;
    assert_eq!(app.st(id), "remaining");
    assert!(app.map_points().len() > 60);
    let preview = |app: &App| {
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, [1100., 700.].into())), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| app.preview_overlays(ui.ctx()));
        out.textures_delta.clear();
        let ring = out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Circle(c) if c.stroke.color == color::TARGET));
        let line = out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Vec(dashes)
            if matches!(dashes.first(), Some(egui::Shape::LineSegment { stroke, .. }) if stroke.color == color::TARGET)));
        (ring, line)
    };
    // Первый кадр области измеряет её размер.
    preview(&app);
    assert_eq!(preview(&app), (true, true));
    app.toggle_cfg("minimap_overlay");
    assert_eq!(preview(&app), (false, false));
    app.toggle_cfg("minimap_overlay");
    click(&mut app, &ctx, pos2(285., 510.), small);
    assert!(app.next_open);
    visible_label(&mut app, &ctx, small, "Очередь маршрута");
    // Щелчок рядом с очередью поверх «Взято» закрывает только очередь.
    click(&mut app, &ctx, pos2(80., 525.), small);
    assert!(!app.next_open);
    assert_eq!(app.st(id), "remaining");
    click(&mut app, &ctx, pos2(80., 510.), small);
    assert_eq!(app.st(id), "collected");
    app.set_nav("preset", json!("Все награды"));
    app.refresh();
    assert!(app.pool.iter().any(|m| m.id == id && app.st(id) == "collected"));
    app.set_nav("show_collected", json!(false));
    app.refresh();
    assert!(!app.map_points().iter().any(|m| m.id == id));
    app.set_nav("show_collected", json!(true));
    app.refresh();
    assert!(app.map_points().iter().any(|m| m.id == id));
    app.set_nav("show_collected", json!(false));
    app.refresh();
    click(&mut app, &ctx, pos2(368., 510.), small);
    assert_eq!(app.st(id), "remaining");
    assert_eq!(app.preset(), "Все награды");
    let current = app.target.clone().unwrap();
    click(&mut app, &ctx, pos2(215., 510.), small);
    assert!(app.cfg.hidden_targets().contains(&current));
    assert!(app.routes.iter().all(|r| !app.pool_for(&r.name, &app.cfg.hidden_targets()).iter().any(|m| m.id == current.id)));
    assert_eq!(app.st(current.id), "remaining");
    click(&mut app, &ctx, pos2(81., 330.), small);
    assert!(matches!(app.dialog, Some(Dialog::Targets(_))));
    app.dialog = None;
    click(&mut app, &ctx, pos2(372., 115.), small);
    assert!(app.expanded);
    app.choose_targets();
    visible_label(&mut app, &ctx, small, "Скрыть везде");
    for pressed in [true, false] {
        render(&mut app, &ctx, vec![Input::Key {
            key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Default::default(),
        }], small);
    }
    assert!(app.dialog.is_none());
    assert!(app.expanded);
    click(&mut app, &ctx, pos2(372., 115.), small);
    assert!(!app.expanded);
    click(&mut app, &ctx, pos2(240., 68.), small);
    assert!(app.tab == Tab::Hotkeys);
    click(&mut app, &ctx, pos2(272., 207.), small);
    assert_eq!(app.hk_capture, Some("collect"));
    app.hk_capture = None;
    click(&mut app, &ctx, pos2(343., 68.), small);
    assert!(app.tab == Tab::Settings);
    let wide = [1100., 760.];
    let before = app.cfg_on("overlay");
    assert!(app.settings == settings::Page::Minimap);
    assert!(app.show_target_line());
    click_label(&mut app, &ctx, small, "Пунктир до цели");
    let saved = Config::open(sandbox.join("config.json"));
    assert_eq!(saved.data["minimap_overlay"]["show_target_line"], false);
    assert_eq!(saved.data["minimap_overlay"]["enabled"], true);
    assert_eq!(app.cfg_on("overlay"), before);
    preview(&app);
    assert_eq!(preview(&app), (true, false));
    visible_label(&mut app, &ctx, wide, "Метки без пунктира");
    click_label(&mut app, &ctx, wide, "Показывать метки");
    assert!(!app.cfg_on("minimap_overlay"));
    click_label(&mut app, &ctx, wide, "Пунктир до цели");
    assert!(!app.show_target_line());
    click_label(&mut app, &ctx, wide, "Показывать метки");
    assert!(app.cfg_on("minimap_overlay") && !app.show_target_line());
    click_label(&mut app, &ctx, wide, "Пунктир до цели");
    assert!(app.show_target_line());
    preview(&app);
    assert_eq!(preview(&app), (true, true));
    visible_label(&mut app, &ctx, wide, "Метки и пунктир до цели");
    // Обе настройки доступны без прокрутки, в том числе при системном масштабировании.
    for lang in ["ru", "en"] {
        i18n::set(lang);
        for size in [small, [728., 540.], [1004., 540.], wide] {
            app.game_above = size[0] == 1004.;
            for dpi in [1., 1.25, 1.5] {
                render_scaled(&mut app, &ctx, vec![], size, dpi);
                let shapes = render_scaled(&mut app, &ctx, vec![], size, dpi);
                for text in [t!("Мини-карта", "Minimap"), t!("Стрелка", "Arrow"), t!("Маршрут", "Route"),
                             t!("Интерфейс", "Interface"), t!("Профиль", "Profile"), t!("Показывать метки", "Show markers"),
                             t!("Пунктир до цели", "Dotted line to target")] {
                    label_center(&shapes, size, text);
                }
            }
        }
    }
    i18n::set("ru");
    click_label(&mut app, &ctx, wide, "Вид маркеров");
    assert!(app.tab == Tab::Markers);
    click_label(&mut app, &ctx, wide, "К настройкам");
    assert!(app.tab == Tab::Settings && app.settings == settings::Page::Minimap);
    // Если сохранение заблокировано, настройка в окне не должна расходиться с файлом.
    let blocked = app.cfg.path.with_extension("json.tmp");
    std::fs::create_dir(&blocked).unwrap();
    click_label(&mut app, &ctx, wide, "Пунктир до цели");
    assert!(app.show_target_line() && app.cfg_on("minimap_overlay"));
    assert!(app.toast.as_ref().unwrap().text.contains("Не удалось сохранить настройки"));
    std::fs::remove_dir(&blocked).unwrap();
    for (size, page, label) in [
        (small, "Маршрут", "Порядок обхода"), (wide, "Профиль", "Карта и база точек"),
        (small, "Интерфейс", "Плавные анимации"), (wide, "Мини-карта", "Пунктир до цели"),
    ] {
        click_label(&mut app, &ctx, size, page);
        visible_label(&mut app, &ctx, size, label);
    }
    click_label(&mut app, &ctx, wide, "Стрелка");
    click_label(&mut app, &ctx, wide, "Стрелка поверх игры");
    assert_ne!(app.cfg_on("overlay"), before);
    click_label(&mut app, &ctx, wide, "Сведения о сундуке");
    let saved = Config::open(sandbox.join("config.json"));
    assert_eq!(saved.data["overlay"]["details"]["chest"]["enabled"], false);
    assert_eq!(saved.data["overlay"]["details"]["puzzle"]["enabled"], true);
    click(&mut app, &ctx, pos2(389., 34.), wide);
    assert!(app.tab == Tab::Map);
    click(&mut app, &ctx, pos2(82., 720.), wide);
    assert!(matches!(app.dialog, Some(Dialog::Targets(_))));
    app.dialog = None;

    for size in [small, wide] {
        app.game_above = true;
        visible_label(&mut app, &ctx, size, "Перезапустить от администратора");
        let choose = visible_label(&mut app, &ctx, size, "Выбрать цели");
        click(&mut app, &ctx, choose, size);
        assert!(matches!(app.dialog, Some(Dialog::Targets(_))));
        app.dialog = None;
        app.game_above = false;

        app.dialog = Some(Dialog::UpdateAsk);
        visible_label(&mut app, &ctx, size, "Обновить");
        app.dialog = None;
        app.open_map_wizard();
        visible_label(&mut app, &ctx, size, "Проверить кэш");

        // Короткое сообщение о проверке не должно ограничивать высоту результата.
        let (tx, rx) = channel();
        app.mapwiz = Some(map_wizard::MapWiz::Checking(rx, Instant::now()));
        for _ in 0..4 {
            render(&mut app, &ctx, vec![], size);
        }
        tx.send(crate::mapupdate::check_in(&[], &sandbox)).unwrap();
        let close = visible_label(&mut app, &ctx, size, "Закрыть");
        click(&mut app, &ctx, close, size);
        assert!(app.mapwiz.is_none());
    }

    // Само восстановление уже создаёт копию. Интерфейс не должен делать вторую.
    let saved = app.profile.backup().unwrap();
    let list = app.profile.backups();
    let count = list.len();
    let previous = app.st(id).to_owned();
    app.mark(id, "postponed");
    assert_eq!(app.st(id), "postponed");
    app.dialog = Some(Dialog::Restore(list));
    let entry = visible_label(&mut app, &ctx, wide, saved.file_name().unwrap().to_str().unwrap());
    click(&mut app, &ctx, entry, wide);
    assert_eq!(app.st(id), previous);
    assert_eq!(app.profile.backups().len(), count + 1);

    app.dialog = Some(Dialog::Paste(String::new()));
    visible_label(&mut app, &ctx, small, "Дальше");
    click(&mut app, &ctx, pos2(5., 5.), small);
    assert!(app.dialog.is_none());

    // Разбираем события рабочего потока с одной и той же позицией в городе
    // и под ним. Смена слоя не должна зависеть от перемещения по X/Y.
    let nav = app.cfg.nav().clone();
    let saved_progress = app.profile.states.clone();
    let mut player = PlayerPose::at(2760., 2840.);
    player.source = "minimap".into();
    player.heading = Some(30.);
    for floor in [None, Some(0), Some(1), Some(2), Some(3), None] {
        player.floor = floor;
        player.layer = if floor.is_some() { "sewer" } else { "surface" }.into();
        let now = Instant::now();
        app.on_event(Event::Pose(player.clone(), 0.94, now));
        render(&mut app, &ctx, vec![], small);
        assert_eq!(app.map.level, floor.map_or(0, |i| crate::sewer::FLOORS[i].level));
        assert_eq!(app.nav_str("layer"), player.layer);
        assert!(!app.pool.is_empty());
        assert!(app.pool.iter().all(|m| m.layer == player.layer));
        if let Some(i) = floor {
            assert!(app.pool.iter().all(|m| app.map.shift.on_floor(m, i)));
        }
        assert!(app.pool.iter().all(|m| app.map.shift.floor(m)
            .is_none_or(|i| !crate::sewer::FLOORS[i].crowns() || Some(i) == floor)));
        assert_eq!(app.trail.len(), 1);
        assert_eq!(app.cfg.nav(), &nav);
        assert_eq!(app.profile.states, saved_progress);
    }

    // Во время перехода и относительного движения автосбор приостановлен.
    // Награда из этой паузы не должна попасть к первой новой позиции.
    let mut tunnel = player.clone();
    tunnel.layer = "sewer".into();
    tunnel.floor = Some(5);
    tunnel.source = "relative".into();
    (tunnel.x, tunnel.y) = (4664., 1278.);
    app.on_event(Event::State("uncertain_layer", String::new()));
    assert!(app.live.uncertain_layer && app.trail.is_empty() && app.live.last_fix.is_none());
    app.on_event(Event::Pose(tunnel.clone(), 0., Instant::now()));
    render(&mut app, &ctx, vec![], small);
    assert!(app.live.uncertain_layer && app.trail.is_empty() && app.live.last_fix.is_none());
    assert_eq!(app.map.level, 1);
    assert!(!app.pool.is_empty() && app.pool.iter().all(|m| app.map.shift.on_floor(m, 5)));
    let m = app.pool.iter().find(|m| app.st(m.id) == "remaining").unwrap();
    (tunnel.x, tunnel.y) = (m.x, m.y);
    app.on_event(Event::Pose(tunnel.clone(), 0., Instant::now()));
    let detected = Instant::now();
    app.on_reward(vec!["Награда".into()], detected);
    assert_eq!(app.profile.states, saved_progress);
    tunnel.source = "minimap".into();
    let fix = detected + std::time::Duration::from_micros(1);
    let reward = vec!["Награда".to_string()];
    let cx = Context { markers: &app.pool, status: &|id| app.st(id), pose: &tunnel,
        fix_age: 0., cfg: &app.cfg.data, current: app.target.as_ref() };
    assert!(app.auto.pick(&cx, &reward).is_some());
    app.on_event(Event::Pose(tunnel, 0.94, fix));
    assert!(!app.live.uncertain_layer && app.trail.len() == 1);
    assert_eq!(app.live.ignore_rewards_before, Some(fix));
    app.on_reward(reward, detected);
    assert_eq!(app.profile.states, saved_progress);
    app.on_event(Event::Pose(player.clone(), 0.94, Instant::now()));
    assert_eq!(app.cfg.nav(), &nav);

    // При автоопределении нового UID старые диалоги уже неприменимы.
    app.dialog = Some(Dialog::Restore(app.profile.backups()));
    app.on_event(Event::Uid("1234567890".into()));
    assert!(app.dialog.is_none() && app.trail.is_empty() && app.profile.states.is_empty());
    app.dialog = Some(Dialog::Paste("5".into()));
    app.on_event(Event::Uid(LOCAL_UID.to_owned()));
    assert!(app.dialog.is_none());
    assert_eq!(app.profile.states, saved_progress);

    // Выбор слоя вручную закрепляет карту. Автосмену можно вернуть из того же меню.
    render(&mut app, &ctx, vec![], small);
    let layer_control = pos2(190., 115.);
    click(&mut app, &ctx, layer_control, small);
    let sewer = visible_label(&mut app, &ctx, small, "Канализация");
    click(&mut app, &ctx, sewer, small);
    assert!(!app.follow_layer());
    assert_eq!(app.nav_str("layer"), "sewer");
    app.on_event(Event::Pose(player.clone(), 0.94, Instant::now()));
    assert_eq!(app.nav_str("layer"), "sewer");
    click(&mut app, &ctx, layer_control, small);
    let follow = visible_label(&mut app, &ctx, small, "Автосмена слоя");
    click(&mut app, &ctx, follow, small);
    assert!(app.follow_layer());
    assert_eq!(app.nav_str("layer"), "surface");
    assert_eq!(app.profile.states, saved_progress);

    app.game_above = true;
    for lang in ["ru", "en"] {
        i18n::set(lang);
        let collect = theme::with_icon(icon::CHECK, t!("Взято", "Collected"));
        for dpi in [1., 1.25, 1.5] {
            for size in [small, [839., 540.], [840., 540.], wide] {
                for _ in 0..2 {
                    render_scaled(&mut app, &ctx, vec![], size, dpi);
                }
                let shapes = render_scaled(&mut app, &ctx, vec![], size, dpi);
                assert_eq!(ctx.pixels_per_point(), dpi);
                label_center(&shapes, size, t!("Перезапустить от администратора", "Restart as administrator"));
                label_center(&shapes, size, t!("Выбрать цели", "Choose targets"));
                label_center(&shapes, size, &collect);
            }
        }
    }
    i18n::set("ru");
    app.set_nav("district", json!("test:empty"));
    let adjust = visible_label(&mut app, &ctx, wide, "Настроить цели");
    click(&mut app, &ctx, adjust, wide);
    assert!(matches!(app.dialog, Some(Dialog::Targets(_))));
    app.dialog = None;

    // Если запись журнала заблокирована, не закрепляем уже взятую цель
    // и не выдаём неудачную отмену за успешную.
    app.switch_profile("9876543210");
    app.mark(id, "collected");
    assert_eq!(app.st(id), "collected");
    let blocked = app.profile.path.with_extension("json.tmp");
    std::fs::create_dir(&blocked).unwrap();
    let target = app.target.as_ref().map(|m| m.id);
    app.uncollect(Some(id));
    assert!(!app.router.locked);
    assert_eq!(app.target.as_ref().map(|m| m.id), target);
    app.undo();
    assert_eq!(app.st(id), "collected");
    assert!(app.toast.as_ref().unwrap().text.contains("Не удалось отменить"));
    std::fs::remove_dir(&blocked).unwrap();
    app.undo();
    assert_eq!(app.st(id), "remaining");
}

// У прямой цепочки однозначно известен порядок от каждого конца.
fn route_app(test: &str) -> Option<App> {
    let (mut app, _) = clean_app(test, None)?;
    app.markers = (1..=3).map(|i| Marker::simple(i, 1000. * i as f64, 2000., 2, "surface", "verified", "Луг")).collect();
    app.refresh();
    Some(app)
}

fn position(app: &mut App, x: f64) {
    let mut p = PlayerPose::at(x, 2000.);
    p.source = "minimap".into();
    app.on_event(Event::Pose(p, 0.95, Instant::now()));
}

// Далёкий скачок засчитывается, когда его подтверждает и следующий кадр.
fn teleport(app: &mut App, x: f64) {
    position(app, x);
    position(app, x);
}

fn wait_for_route(app: &mut App) {
    let start = Instant::now();
    loop {
        app.poll_plan();
        app.refresh();
        if app.plan_job.is_none() { break }
        assert!(start.elapsed().as_secs() < 5, "Планировщик не ответил");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn check_route(app: &mut App, expected: &[i64]) {
    wait_for_route(app);
    if app.router.mode == "plan" && !expected.is_empty() {
        assert!(app.router.planned(), "Выбран порядок по расстоянию вместо плана");
    }
    let ids: Vec<_> = app.target.iter().chain(&app.next_stops(10)).map(|m| m.id).collect();
    assert_eq!(ids, expected);
}

#[test]
fn route_starts_at_first_fix_instead_of_pre_start_order() {
    let Some(mut app) = route_app("route_starts_at_first_fix_instead_of_pre_start_order") else { return };
    app.set_route_mode("plan");
    check_route(&mut app, &[1, 2, 3]);
    position(&mut app, 2995.);
    check_route(&mut app, &[3, 2, 1]);
}

#[test]
fn route_after_same_layer_teleport_ignores_old_plan() {
    let Some(mut app) = route_app("route_after_same_layer_teleport_ignores_old_plan") else { return };
    position(&mut app, 1005.);
    app.set_route_mode("plan");
    check_route(&mut app, &[1, 2, 3]);
    app.on_event(Event::MinimapVisible(false));
    app.on_event(Event::MinimapVisible(true));
    teleport(&mut app, 2995.);
    check_route(&mut app, &[3, 2, 1]);
    // Телепорт при ещё не прочитанном ответе планировщика.
    assert!(app.apply_targets(None, &Default::default()));
    app.refresh();
    assert!(app.plan_job.is_some());
    teleport(&mut app, 1005.);
    check_route(&mut app, &[1, 2, 3]);
}

#[test]
fn route_ignores_a_single_far_fix() {
    let Some(mut app) = route_app("route_ignores_a_single_far_fix") else { return };
    position(&mut app, 1005.);
    app.set_route_mode("plan");
    check_route(&mut app, &[1, 2, 3]);
    let start = app.plan_start_rev;
    // Ошибочная привязка в другом конце цепочки и возврат на следующем кадре.
    position(&mut app, 2995.);
    position(&mut app, 1010.);
    assert_eq!(app.plan_start_rev, start);
    check_route(&mut app, &[1, 2, 3]);
}

#[test]
fn nearest_ignores_a_single_far_fix() {
    let Some(mut app) = route_app("nearest_ignores_a_single_far_fix") else { return };
    // Обе точки попадают в радиус удержания после возврата. Если отдать
    // промежуточный кадр автовыбору, он надолго оставит цель №2 вместо №1.
    app.markers[1].x = 1100.;
    app.dirty = true;
    app.refresh();
    position(&mut app, 1005.);
    check_route(&mut app, &[1, 2, 3]);
    let start = app.plan_start_rev;
    position(&mut app, 1250.);
    assert_eq!(app.target.as_ref().unwrap().id, 1);
    app.dirty = true;
    app.refresh();
    assert_eq!(app.target.as_ref().unwrap().id, 1);
    position(&mut app, 1005.);
    position(&mut app, 1001.);
    check_route(&mut app, &[1, 2, 3]);
    assert_eq!(app.plan_start_rev, start);
    teleport(&mut app, 1250.);
    check_route(&mut app, &[2, 1, 3]);
    assert_eq!(app.plan_start_rev, start + 1);
}

#[test]
fn floor_change_keeps_only_eligible_pins_and_filters() {
    let Some(mut app) = route_app("floor_change_keeps_only_eligible_pins_and_filters") else { return };
    // У старых меток без номера этажа могут совпадать области двух схем.
    let point = |id, x| Marker::simple(id, x, 2300., 2, "sewer", "verified", "Луг");
    let shared = point(5, 2600.);
    let mut second = point(6, 2500.);
    second.extra.insert("sewer_floor".into(), crate::sewer::FLOORS[1].slug.clone());
    app.markers.extend([point(4, 2400.), shared.clone(), second.clone(), point(7, 2405.),
        Marker::simple(8, 2406., 2300., 2, "sewer", "verified", "Порт")]);
    app.set_nav("follow_layer", json!(true));
    app.set_nav("district", json!("Луг"));
    let mut hidden = crate::config::HiddenTargets::default();
    hidden.ids.insert(7);
    assert!(app.apply_targets(None, &hidden));
    let enter = |app: &mut App, floor| {
        let mut p = PlayerPose::at(2405., 2300.);
        p.source = "minimap".into();
        p.layer = "sewer".into();
        p.floor = Some(floor);
        app.on_event(Event::Pose(p, 0.95, Instant::now()));
    };
    enter(&mut app, 0);
    check_route(&mut app, &[4, 5]);
    app.focus_target(shared);
    enter(&mut app, 1);
    assert!(app.router.locked, "Сброшена доступная на обоих этажах цель");
    check_route(&mut app, &[5, 4, 6]);
    app.focus_target(second);
    enter(&mut app, 0);
    assert!(!app.router.locked, "Осталась цель с другого этажа");
    check_route(&mut app, &[4, 5]);
    position(&mut app, 1005.);
    check_route(&mut app, &[1, 2, 3]);
    assert_eq!(app.nav_str("district"), "Луг");
    assert!(app.cfg.hidden_targets().ids.contains(&7));
}

#[test]
fn layer_change_starts_plan_only_once() {
    let Some(mut app) = route_app("layer_change_starts_plan_only_once") else { return };
    let mut below = PlayerPose::at(4664., 1278.);
    below.source = "minimap".into();
    below.layer = "sewer".into();
    below.floor = Some(5);
    app.on_event(Event::Pose(below, 0.95, Instant::now()));
    app.set_route_mode("plan");
    let start = app.plan_start_rev;
    position(&mut app, 2995.);
    check_route(&mut app, &[3, 2, 1]);
    assert_eq!(app.plan_start_rev, start + 1);
    // Повтор того же кадра после выхода не должен отменить готовый план.
    position(&mut app, 2995.);
    assert_eq!(app.plan_start_rev, start + 1);
    assert!(app.plan_job.is_none());
    check_route(&mut app, &[3, 2, 1]);
}

#[test]
fn fullmap_confirms_a_pending_jump_immediately() {
    let Some(mut app) = route_app("fullmap_confirms_a_pending_jump_immediately") else { return };
    position(&mut app, 1005.);
    app.set_route_mode("plan");
    check_route(&mut app, &[1, 2, 3]);
    let start = app.plan_start_rev;
    position(&mut app, 2005.);
    let mut map = PlayerPose::at(2995., 2000.);
    map.source = "fullmap".into();
    app.on_event(Event::Pose(map, 0.96, Instant::now()));
    check_route(&mut app, &[3, 2, 1]);
    position(&mut app, 2995.);
    assert_eq!(app.plan_start_rev, start + 1);
}

#[test]
fn estimates_do_not_hold_a_pending_jump_forever() {
    let Some(mut app) = route_app("estimates_do_not_hold_a_pending_jump_forever") else { return };
    position(&mut app, 1005.);
    app.set_route_mode("plan");
    check_route(&mut app, &[1, 2, 3]);
    let start = app.plan_start_rev;
    // Настоящий дальний переход, после которого мини-карта долго не распознаётся.
    // Оценки по смещению в игре бывают только в тоннелях; здесь проверяется сама логика окна.
    let t0 = Instant::now();
    let mut fix = PlayerPose::at(2995., 2000.);
    fix.source = "minimap".into();
    app.on_event(Event::Pose(fix, 0.95, t0));
    for i in 1..=5u32 {
        let mut estimate = PlayerPose::at(2995. - i as f64, 2000.);
        estimate.source = "relative".into();
        app.on_event(Event::Pose(estimate, 0., t0 + std::time::Duration::from_millis(500) * i));
    }
    assert!(app.jump_from.is_none());
    assert_eq!(app.plan_start_rev, start + 1);
    check_route(&mut app, &[3, 2, 1]);
}

#[test]
fn route_starts_at_first_fix_after_relative_estimate() {
    let Some(mut app) = route_app("route_starts_at_first_fix_after_relative_estimate") else { return };
    position(&mut app, 1005.);
    app.set_route_mode("plan");
    check_route(&mut app, &[1, 2, 3]);
    // Так позицию сбрасывает смена слоя в set_nav, пока чтение экрана продолжается.
    app.pose = None;
    let mut estimate = PlayerPose::at(2990., 2000.);
    estimate.source = "relative".into();
    app.on_event(Event::Pose(estimate, 0., Instant::now()));
    position(&mut app, 2995.);
    check_route(&mut app, &[3, 2, 1]);
}

#[test]
fn first_fix_far_from_estimate_does_not_restart_plan_twice() {
    let Some(mut app) = route_app("first_fix_far_from_estimate_does_not_restart_plan_twice") else { return };
    app.set_route_mode("plan");
    let mut estimate = PlayerPose::at(1005., 2000.);
    estimate.source = "relative".into();
    app.on_event(Event::Pose(estimate, 0., Instant::now()));
    let start = app.plan_start_rev;
    position(&mut app, 2995.);
    check_route(&mut app, &[3, 2, 1]);
    position(&mut app, 2995.);
    assert_eq!(app.plan_start_rev, start + 1);
    assert!(app.plan_job.is_none());
}

#[test]
fn route_keeps_pin_until_that_target_changes() {
    let Some(mut app) = route_app("route_keeps_pin_until_that_target_changes") else { return };
    app.focus_target(app.markers[1].clone());
    position(&mut app, 1005.);
    check_route(&mut app, &[2, 1, 3]);
    position(&mut app, 2995.);
    check_route(&mut app, &[2, 3, 1]);
    app.mark(1, "collected");
    check_route(&mut app, &[2, 3]);
    assert!(app.router.locked);
    app.mark(2, "postponed");
    check_route(&mut app, &[3, 2]);
    assert!(!app.router.locked);
    app.mark(3, "review");
    check_route(&mut app, &[2]);
    app.mark(2, "collected");
    check_route(&mut app, &[]);
    app.uncollect(Some(1));
    check_route(&mut app, &[1]);
}

#[test]
fn route_mode_switch_uses_current_position_but_walking_does_not_replan() {
    let Some(mut app) = route_app("route_mode_switch_uses_current_position_but_walking_does_not_replan") else { return };
    position(&mut app, 1005.);
    app.set_route_mode("plan");
    check_route(&mut app, &[1, 2, 3]);
    let revision = app.rev;
    app.on_event(Event::MinimapVisible(false));
    let mut map = PlayerPose::at(1006., 2000.);
    map.source = "fullmap".into();
    app.on_event(Event::Pose(map, 0.96, Instant::now()));
    app.on_event(Event::MinimapVisible(true));
    for x in (1010..=2010).step_by(20) { position(&mut app, x as f64) }
    check_route(&mut app, &[1, 2, 3]);
    assert_eq!(app.rev, revision);
    app.set_route_mode("nearest");
    for x in (2030..=2990).step_by(20) { position(&mut app, x as f64) }
    check_route(&mut app, &[3, 2, 1]);
    app.set_route_mode("plan");
    check_route(&mut app, &[3, 2, 1]);
}

#[test]
fn route_can_postpone_a_target_before_tracking() {
    let Some(mut app) = route_app("route_can_postpone_a_target_before_tracking") else { return };
    app.mark(1, "postponed");
    check_route(&mut app, &[2, 3, 1]);
    app.undo();
    position(&mut app, 1005.);
    check_route(&mut app, &[1, 2, 3]);
}

#[test]
fn progress_does_not_round_to_empty_or_completed() {
    for (n, text) in [(0, "0%"), (1, "<1%"), (207, "50%"), (413, ">99%"), (414, "100%")] {
        assert_eq!(theme::progress_percent(n as f32 / 414.), text);
    }
}

#[test]
fn safe_code_preference_also_covers_tooltip_hints() {
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let mut m = Marker::simple(91, 0., 0., 5, "surface", "verified", "");
    m.code = Some("4612".into());
    let tooltip = |m: &Marker, codes| {
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            crate::ui::map::marker_tooltip(ui, m, "remaining", codes);
        });
        out.textures_delta.clear();
        out.shapes.into_iter().filter_map(|shape| match shape.shape {
            egui::Shape::Text(text) => Some(text.galley.text().to_string()),
            _ => None,
        }).collect::<Vec<_>>().join(" ")
    };
    m.hint = "Код 4612".into();
    assert!(!tooltip(&m, false).contains("4612"));
    assert!(tooltip(&m, true).contains("4612"));
    m.hint = "За дверью".into();
    assert!(tooltip(&m, false).contains("За дверью"));
}

#[test]
fn clipped_labels_fit_unicode_prefix_and_ellipsis() {
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let mut out = ctx.run_ui(RawInput::default(), |ui| {
        let font = theme::regular(13.);
        let width = |text| theme::text_width(ui, text, font.clone());
        let fit = |text, limit| theme::fit_text(ui, text, font.clone(), limit);
        assert_eq!(fit("Карта", width("Карта")), "Карта");
        assert_eq!(fit("Северный район", 0.), "");
        assert_eq!(fit("Северный район", width("…")), "…");
        let long = "Северный район ".repeat(64);
        assert_eq!(fit(&long, width("Север…")), "Север…");
    });
    out.textures_delta.clear();
}

#[test]
fn panels_leave_room_for_map_controls() {
    for width in [400., 462., 720., 839., 840., 1024., 1480.] {
        for (height, banner) in [(540., 0.), (540., 90.), (540., 120.), (580., 0.), (680., 0.), (900., 0.)] {
            let small = atlas::compact(width);
            let area = Rect::from_min_max(
                pos2(0., banner + if small { 88. } else { size::TOPBAR_H }),
                pos2(if small { width } else { width - atlas::side_width(width) }, if small { height - atlas::DOCK_H } else { height }),
            );
            let reserved = atlas::Controls::new(area).reserved(true);
            for (i, r) in reserved.iter().enumerate() {
                assert!(area.contains_rect(*r));
                assert!(reserved[i + 1..].iter().all(|other| !other.shrink(0.1).intersects(*r)));
            }
        }
    }
}

#[test]
fn incomplete_exploration_does_not_finish_a_city_without_rumors() {
    let Some((mut app, _)) = clean_app("incomplete_exploration_does_not_finish_a_city_without_rumors", None) else { return };
    app.set_nav("preset", json!(EFFICIENT));
    app.set_nav("follow_layer", json!(false));
    app.set_nav("layer", json!(""));
    app.refresh();
    for m in app.active().iter().filter(|m| m.type_id != 102) {
        app.profile.states.insert(m.id, "collected".into());
    }
    let mut table: serde_json::Value = serde_json::from_str(include_str!("../../../data/exploration_default.json")).unwrap();
    let data = &mut table["default"];
    let full = data["streetside-gossip"].clone();
    data.as_object_mut().unwrap().remove("streetside-gossip");
    for missing_row in [true, false] {
        if !missing_row {
            data["streetside-gossip"] = full.clone();
            data["streetside-gossip"][2].as_object_mut().unwrap().remove("Riverside");
        }
        let file = paths::app_dir().join("exploration.json");
        let bytes = serde_json::to_vec(&data).unwrap();
        paths::write_atomic(&file, &bytes).unwrap();
        app.dirty = true;
        app.refresh();
        assert_eq!((app.route_progress.done, app.route_progress.total), (892, 1021));
        let remaining = app.active();
        assert_eq!(remaining.len(), 129);
        assert!(remaining.iter().all(|m| m.type_id == 102));
        assert_eq!(std::fs::read(file).unwrap(), bytes);
    }
}

#[test]
fn efficient_route_covers_city_and_preserves_partial_progress() {
    let Some((mut app, ctx)) = clean_app("efficient_route_covers_city_and_preserves_partial_progress", None) else { return };
    let size = [1180., 820.];
    app.set_nav("preset", json!(EFFICIENT));
    app.set_nav("follow_layer", json!(false));
    app.set_nav("layer", json!(""));
    app.refresh();
    let tally = |app: &App| {
        let rows = exploration::progress(&app.markers, |id| app.st(id), glossary::district_en);
        assert_eq!(rows.len(), 12);
        rows.values().flatten().fold((0, 0), |(done, need), (_, v)| (done + v[0], need + v[1]))
    };
    assert_eq!(tally(&app), (0, 1021));
    // Подземные точки перемещения есть на карте, но не заменяют 20 наземных в исследовании.
    let below = app.markers.iter().filter(|m| m.type_id == 101 && m.layer == "sewer").map(|m| m.id).collect::<Vec<_>>();
    assert_eq!(below.len(), 15);
    for id in below {
        app.profile.states.insert(id, "collected".into());
    }
    app.dirty = true;
    app.refresh();
    assert_eq!(tally(&app), (0, 1021));
    assert_eq!(app.active().len(), 1021);
    app.profile.states.clear();
    app.dirty = true;
    app.refresh();
    let first = app.active();
    assert_eq!(first.len(), 1021);
    assert_eq!(first.iter().map(|m| m.id).collect::<HashSet<_>>().len(), 1021);
    assert_eq!(first.iter().filter(|m| m.type_id == 102).count(), 129);
    assert!(first.iter().all(|m| m.status != REMOVED_ON_TRACKER));
    for id in [32, 2300, 2301, 2302, 2610, 3395] {
        assert!(first.iter().any(|m| m.id == id), "В маршруте нет #{id}");
    }
    // При пересчёте могут смениться конкретные цели, но не число недостающих отметок.
    for m in first.iter().step_by(2) {
        app.profile.states.insert(m.id, "collected".into());
    }
    app.dirty = true;
    app.refresh();
    assert_eq!(tally(&app), (511, 1021));
    assert_eq!(app.active().len(), 510);
    for m in app.active() {
        app.profile.states.insert(m.id, "collected".into());
    }
    app.dirty = true;
    app.refresh();
    assert_eq!(tally(&app), (1021, 1021));
    assert!(app.active().is_empty() && app.target.is_none());
    visible_label(&mut app, &ctx, size, "Всё собрано");
    visible_label(&mut app, &ctx, size, "100%");
    // Остался один слух, скрытый вручную. Пустая очередь ещё не означает 100%.
    app.profile.states.remove(&3879);
    let hidden = crate::config::HiddenTargets { ids: [3879].into(), ..Default::default() };
    assert!(app.apply_targets(None, &hidden));
    app.refresh();
    assert_eq!(tally(&app), (1020, 1021));
    assert!(app.active().is_empty() && app.target.is_none());
    visible_label(&mut app, &ctx, size, ">99%");
    visible_label(&mut app, &ctx, size, "Исследование не завершено");
    visible_label(&mut app, &ctx, size, "Город · 1020 из 1021");
    click_label(&mut app, &ctx, size, "Прогресс исследования");
    assert!(matches!(app.dialog, Some(Dialog::Progress)));
    visible_label(&mut app, &ctx, size, "Весь город: 1020 из 1021 (99.9%)");
    app.dialog = None;
    for size in [size, [400., 540.]] {
        visible_label(&mut app, &ctx, size, "Исследование не завершено");
        let shapes = render(&mut app, &ctx, vec![], size);
        assert!(!shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t)
            if matches!(t.galley.text(), "Всё собрано" | "100%"))));
    }
    assert!(app.apply_targets(None, &Default::default()));
    app.refresh();
    assert_eq!(app.active().iter().map(|m| m.id).collect::<Vec<_>>(), [3879]);
}

#[test]
fn efficient_district_keeps_the_other_layer_and_reports_missing_data() {
    let Some((mut app, ctx)) = clean_app("efficient_district_keeps_the_other_layer_and_reports_missing_data", None) else { return };
    let size = [1180., 820.];
    app.set_nav("preset", json!(EFFICIENT));
    app.set_nav("district", json!("Южный церковный квартал"));
    app.set_nav("follow_layer", json!(false));
    app.set_nav("layer", json!(""));
    app.refresh();
    assert_eq!(app.active().len(), 99);
    for m in app.active() {
        assert_eq!(m.district, "Южный церковный квартал");
        if m.id != 2610 {
            app.profile.states.insert(m.id, "collected".into());
        }
    }
    app.set_nav("layer", json!("surface"));
    app.refresh();
    assert!(app.active().is_empty());
    visible_label(&mut app, &ctx, size, "Район · 98 из 99");
    visible_label(&mut app, &ctx, size, "Исследование не завершено");
    visible_label(&mut app, &ctx, size, "Проверьте слой и фильтры целей");
    app.set_nav("layer", json!("sewer"));
    app.set_nav("sewer_level", json!(1));
    app.refresh();
    assert_eq!(app.active().iter().map(|m| m.id).collect::<Vec<_>>(), [2610]);
    assert_eq!(app.target.as_ref().map(|m| m.id), Some(2610));
    app.mark(2610, "collected");
    app.refresh();
    visible_label(&mut app, &ctx, size, "Район · 99 из 99");
    visible_label(&mut app, &ctx, size, "Всё собрано");
    app.undo();
    app.refresh();
    assert_eq!(app.target.as_ref().map(|m| m.id), Some(2610));
    app.markers.retain(|m| m.id != 2610);
    app.dirty = true;
    app.refresh();
    assert!(app.active().is_empty());
    visible_label(&mut app, &ctx, size, "Исследование не завершено");
    visible_label(&mut app, &ctx, size, "В базе не хватает точек");
}

#[test]
fn efficient_route_is_the_same_on_both_layers_and_separate_floors() {
    let Some((mut app, ctx)) = clean_app("efficient_route_is_the_same_on_both_layers_and_separate_floors", None) else { return };
    let size = [1240., 850.];
    app.set_nav("preset", json!(EFFICIENT));
    app.set_nav("follow_layer", json!(true));
    app.set_nav("layer", json!("surface"));
    app.refresh();
    let ids = |rows: &[Marker]| rows.iter().map(|m| m.id).collect::<HashSet<_>>();
    let route = ids(&app.active());
    assert_eq!(route.len(), 1021);
    click_label(&mut app, &ctx, size, "Поверхность");
    click_label(&mut app, &ctx, size, "Оба слоя");
    app.refresh();
    assert!(!app.follow_layer());
    assert_eq!(ids(&app.map_points()), route);
    let surface: HashSet<_> = app.active().iter().filter(|m| m.layer == "surface").map(|m| m.id).collect();
    app.set_nav("layer", json!("surface"));
    app.refresh();
    let mut visible = ids(&app.map_points());
    assert_eq!(visible.len(), surface.len());
    assert_eq!(visible, surface);
    assert!(visible.contains(&32) && !visible.contains(&2610));
    app.set_nav("layer", json!("sewer"));
    for level in 1..=4 {
        app.set_nav("sewer_level", json!(level));
        app.refresh();
        let floor = ids(&app.map_points());
        assert_eq!(floor, ids(&app.active()));
        assert!(floor.is_subset(&route));
        assert_eq!(floor.contains(&3395), level == 1);
        assert_eq!(floor.contains(&2610), level == 1);
        visible.extend(floor);
    }
    assert_eq!(visible, route);

    // Сбор на каждом слое не должен заменять оставшиеся цели точками на пройденном слое.
    for order in [[0, 1, 2, 3, 4], [4, 3, 2, 1, 0]] {
        app.profile.states.clear();
        let mut visited = HashSet::new();
        for level in order {
            app.set_nav("layer", json!(if level == 0 { "surface" } else { "sewer" }));
            app.set_nav("sewer_level", json!(level.max(1)));
            app.refresh();
            for m in app.active() {
                assert!(route.contains(&m.id) && visited.insert(m.id), "#{} на слое {level}", m.id);
                app.profile.states.insert(m.id, "collected".into());
            }
        }
        app.set_nav("layer", json!(""));
        app.refresh();
        assert_eq!(visited.len(), 1021);
        assert!(app.active().is_empty());
        assert_eq!((app.route_progress.done, app.route_progress.total), (1021, 1021));
    }
}

#[test]
fn efficient_route_resumes_from_saved_marks_and_finishes_in_the_ui() {
    let Some((mut app, ctx)) = clean_app("efficient_route_resumes_from_saved_marks_and_finishes_in_the_ui", None) else { return };
    let size = [1180., 820.];
    assert!(app.profile.states.is_empty() && app.profile.history.is_empty());
    click_label(&mut app, &ctx, size, "Сундуки");
    click_label(&mut app, &ctx, size, EFFICIENT);
    visible_label(&mut app, &ctx, size, "Город · 0 из 1021");
    let route = app.active();
    assert_eq!(route.len(), 1021);
    let last = [32, 2610, 3395, 3879]; // посылка, два подземных сундука и уличный слух
    assert!(last.iter().all(|id| route.iter().any(|m| m.id == *id)));

    // Записываем журнал тем же способом, что и при переносе отметок. Два разных
    // состояния в нём не должны засчитываться как собранные после перезапуска.
    let taken: Vec<_> = route.iter().filter(|m| !last.contains(&m.id)).take(511).map(|m| (m.id, "collected".to_string())).collect();
    assert_eq!(app.profile.apply_many(&taken, "тест").unwrap(), 511);
    app.mark(2610, "postponed");
    app.mark(3879, "review");
    let saved = app.profile.states.clone();
    drop(app);

    let (mut app, ctx) = open_test_app(None);
    visible_label(&mut app, &ctx, size, "Город · 511 из 1021");
    assert_eq!(app.preset(), EFFICIENT);
    assert_eq!(app.profile.states, saved);
    let queue = app.queue_list("resume", 1021);
    assert_eq!(queue.len(), 509);
    assert_eq!(queue.last().unwrap().id, 2610);
    assert_eq!(queue.iter().map(|m| m.id).collect::<HashSet<_>>().len(), queue.len());
    assert!(queue.iter().all(|m| !matches!(app.profile.status(m.id), "collected" | "review")));

    let more: Vec<_> = queue.iter().filter(|m| !last.contains(&m.id)).map(|m| (m.id, "collected".to_string())).collect();
    assert_eq!(app.profile.apply_many(&more, "тест").unwrap(), 506);
    app.mark(3879, "collected");
    app.set_route_mode("plan");
    wait_for_route(&mut app);
    drop(app);

    let (mut app, ctx) = open_test_app(None);
    wait_for_route(&mut app);
    visible_label(&mut app, &ctx, size, "Город · 1018 из 1021");
    assert!(app.router.planned());
    let queue = app.queue_list("resume", 1021);
    assert_eq!(queue.len(), 3);
    assert_eq!(queue.iter().map(|m| m.id).collect::<HashSet<_>>(), [32, 2610, 3395].into());
    assert_eq!(queue.last().unwrap().id, 2610);
    let collect = theme::with_icon(icon::CHECK, "Взято");
    for (i, m) in queue.iter().enumerate() {
        assert_eq!(app.target.as_ref().unwrap().id, m.id);
        assert_eq!(app.route_progress.done, 1018 + i as i64);
        click_label(&mut app, &ctx, size, &collect);
        assert_eq!(app.profile.status(m.id), "collected");
    }
    visible_label(&mut app, &ctx, size, "100%");
    visible_label(&mut app, &ctx, size, "Всё собрано");
    assert!(app.active().is_empty() && app.target.is_none());
    app.undo();
    visible_label(&mut app, &ctx, size, "Город · 1020 из 1021");
    assert_eq!(app.profile.status(2610), "postponed");
    assert_eq!(app.target.as_ref().unwrap().id, 2610);
    click_label(&mut app, &ctx, size, &collect);
    drop(app);

    let (mut app, ctx) = open_test_app(None);
    visible_label(&mut app, &ctx, size, "Город · 1021 из 1021");
    assert!(app.active().is_empty() && app.target.is_none());
    assert!(app.profile.states.values().all(|s| s == "collected"));
}
