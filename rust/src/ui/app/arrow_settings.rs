//! Стрелка «Ночного атласа». Предпросмотр работает без захвата игры и без записей в профиль.

use egui::{Align2, Color32, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

use super::App;
use crate::ui::overlay::{self, ARROW_GROUPS, ArrowInfo, ArrowLook, ArrowStyle};
use crate::ui::theme::{self, Kind, color, font, space};
use crate::{glossary, t, tf};

const PLACES: [(&str, &str, f32, f32); 4] = [
    ("Над игроком", "Above player", 0.5, 0.36),
    ("Вверху", "Top", 0.5, 0.14),
    ("Под игроком", "Below player", 0.5, 0.72),
    ("Внизу", "Bottom", 0.5, 0.88),
];

const SWATCHES: [Color32; 8] = [
    overlay::ARROW_DEFAULT_COLOR,
    Color32::from_rgb(255, 79, 146),
    Color32::from_rgb(247, 166, 216),
    Color32::from_rgb(201, 145, 255),
    Color32::from_rgb(127, 204, 255),
    Color32::from_rgb(112, 222, 184),
    Color32::from_rgb(242, 193, 78),
    Color32::from_rgb(245, 245, 245),
];

#[derive(Default, Clone, Copy)]
struct Preview {
    group: usize,
    page: usize,
}

fn group_label(group: &str) -> String {
    match group {
        "shop" => t!("Магазины", "Shops").into(),
        _ => glossary::group_name(group),
    }
}

fn sample(group: usize, show_codes: bool) -> ArrowInfo {
    let key = ARROW_GROUPS[group];
    // Примеры намеренно не зависят от текущего маршрута, профиля и импортированных подсказок.
    let (name, hint, angle, distance, id) = match key {
        "chest" => (t!("Изысканный сундук", "Fine chest"), t!("Во дворе, слева от лестницы.", "In the yard, left of the stairs."), 42., 84, 1740),
        "safe" => (t!("Сейф", "Safe"), t!("За фонтаном.", "Behind the fountain."), -38., 51, 1051),
        "puzzle" => (t!("Ловушка энергии", "Energy trap"), t!("На углу у фонаря.", "At the corner by the lamp."), 112., 126, 2947),
        "mail" => (t!("Почтовый ящик", "Postbox"), t!("У главного входа.", "By the main entrance."), 160., 152, 352),
        "shop" => (t!("Магазин", "Shop"), t!("На первом этаже.", "On the first floor."), -77., 315, 4047),
        "combat" => (t!("Сильный противник", "Elite enemy"), t!("В центре площади.", "In the middle of the square."), 81., 107, 3389),
        "lore" => (t!("Документ", "Document"), t!("На столе у окна.", "On the desk by the window."), 18., 40, 274),
        _ => (t!("Метка", "Marker"), t!("Справа от арки.", "To the right of the arch."), -140., 68, 1602),
    };
    ArrowInfo {
        group: key.into(),
        title: name.into(),
        hint: hint.into(),
        number: format!("#{id}"),
        code: if key == "safe" && show_codes { "4612".into() } else { String::new() },
        area: t!("Феликс · Поверхность", "Felix · Surface").into(),
        angle: Some(angle),
        distance: tf!("{distance} ед.", "{distance} units"),
        has_heading: true,
        ..Default::default()
    }
}

/// Небольшая иллюстрация вместо фона игры. Не читает экран и не требует текстур.
fn skyline(p: &egui::Painter, rect: Rect) {
    let p = p.with_clip_rect(p.clip_rect().intersect(rect));
    let rgb = Color32::from_rgb;
    let at = |x: f32, y: f32| rect.min + vec2(rect.width() * x, rect.height() * y);
    let mut mesh = egui::Mesh::default();
    let stops = [(0., rgb(34, 26, 61)), (0.54, rgb(177, 92, 136)), (0.74, rgb(255, 165, 129)), (1., rgb(42, 28, 68))];
    for (i, (y, c)) in stops.into_iter().enumerate() {
        mesh.colored_vertex(at(0., y), c);
        mesh.colored_vertex(at(1., y), c);
        if i > 0 {
            let b = (i as u32 - 1) * 2;
            mesh.add_triangle(b, b + 1, b + 2);
            mesh.add_triangle(b + 1, b + 3, b + 2);
        }
    }
    p.add(Shape::mesh(mesh));
    for i in 1..34 {
        let point = at(((i * 23) % 61) as f32 / 60., ((i * 41) % 36) as f32 / 100.);
        p.circle_filled(point, if i % 4 == 0 { 1.1 } else { 0.65 }, Color32::from_white_alpha(132));
    }
    p.circle_filled(at(0.74, 0.41), rect.height() * 0.20, Color32::from_rgba_unmultiplied(255, 190, 142, 45));
    p.circle_filled(at(0.74, 0.41), rect.height() * 0.15, rgb(255, 207, 168));
    for i in 0..26 {
        let x = i as f32 / 26.;
        let y = 0.5 + (i * 29 % 19) as f32 / 100.;
        let fill = if i % 3 == 0 { rgb(94, 54, 100) } else { rgb(72, 43, 89) };
        p.rect_filled(Rect::from_min_max(at(x, y), at(x + 0.04, 0.79)), 0., fill);
        p.add(Shape::convex_polygon(vec![at(x, y), at(x + 0.02, y - 0.065), at(x + 0.04, y)], fill, Stroke::NONE));
        if i % 2 == 0 {
            p.rect_filled(Rect::from_min_max(at(x + 0.01, y + 0.025), at(x + 0.018, y + 0.055)), 0., rgb(250, 180, 135));
        }
    }
    let dark = rgb(37, 27, 60);
    for (x, y) in [(0.08, 0.28), (0.16, 0.48), (0.87, 0.42), (0.95, 0.24)] {
        p.rect_filled(Rect::from_min_max(at(x - 0.032, y + 0.12), at(x + 0.032, 1.)), 1., dark);
        p.add(Shape::convex_polygon(vec![at(x - 0.038, y + 0.125), at(x, y - 0.14), at(x + 0.038, y + 0.125)], dark, Stroke::NONE));
        for d in [-0.017, 0., 0.017] {
            let a = at(x + d, y + 0.16);
            p.line_segment([a, a + vec2(0., rect.height() * 0.06)], Stroke::new(2., rgb(247, 180, 129)));
        }
    }
    let gold = rgb(253, 190, 134);
    // Башня с часами и подсвеченные пролёты моста.
    let clock = at(0.95, 0.38);
    let radius = rect.width().min(rect.height()) * 0.039;
    p.circle(clock, radius, dark, Stroke::new(1.5, rgb(194, 135, 158)));
    for i in 0..12 {
        let dir = egui::Vec2::angled(i as f32 * std::f32::consts::TAU / 12.);
        p.line_segment([clock + dir * radius * 0.74, clock + dir * radius * 0.90], Stroke::new(1., gold));
    }
    for dir in [vec2(0.23, -0.64), vec2(-0.46, -0.29)] {
        p.line_segment([clock, clock + dir * radius], Stroke::new(1.5, gold));
    }
    p.circle_filled(clock, 1.8, gold);
    let trim = rgb(68, 42, 83);
    p.rect_filled(Rect::from_min_max(at(0., 0.704), at(1., 0.764)), 0., dark);
    for i in 0..58 {
        let x = i as f32 / 58.;
        p.line_segment([at(x, 0.71), at(x, 0.745)], Stroke::new(2., trim));
    }
    for i in 0..5 {
        let x = 0.1 + i as f32 * 0.2;
        p.line_segment([at(x, 0.667), at(x, 0.714)], Stroke::new(2., dark));
        p.circle_filled(at(x, 0.678), 8., Color32::from_rgba_unmultiplied(251, 175, 125, 44));
        p.circle_filled(at(x, 0.678), 2.6, gold);
    }
    for i in 0..3 {
        let x = i as f32 / 3.;
        let arch = |j: usize| {
            let a = std::f32::consts::PI * j as f32 / 36.;
            at(x + (1. - a.cos() * 0.94) / 6., 0.93 - 0.157 * a.sin())
        };
        for j in 0..36 {
            let l = arch(j);
            let r = arch(j + 1);
            p.add(Shape::convex_polygon(vec![pos2(l.x, at(0., 0.757).y), pos2(r.x, at(0., 0.757).y), r, l], dark, Stroke::NONE));
            p.line_segment([l, r], Stroke::new(2., trim));
        }
        p.rect_filled(Rect::from_min_max(at(x - 0.011, 0.74), at(x + 0.011, 0.93)), 1., dark);
    }
    for i in 0..20 {
        let q = at(0.67 + ((i * 11) % 19) as f32 * 0.009, 0.8 + i as f32 * 0.01);
        p.line_segment([q, q + vec2(6. + (i % 5) as f32 * 3., 0.)], Stroke::new(1., Color32::from_rgba_unmultiplied(255, 177, 156, 95)));
    }
    let bar = Rect::from_min_max(pos2(rect.left() + 6., rect.bottom() - 36.), rect.max - vec2(6., 2.));
    p.rect(bar, 10, Color32::from_rgba_unmultiplied(22, 19, 32, 211), Stroke::new(1., Color32::from_white_alpha(34)), StrokeKind::Inside);
    // Радиус углов совпадает с соседними карточками.
    p.rect_stroke(rect.expand(6.), 18, Stroke::new(6., color::BG), StrokeKind::Inside);
}

fn preview(ui: &mut Ui, panel: &mut Preview, look: ArrowLook, enabled: bool, show_codes: bool, compact: bool) {
    let h = if compact { 154.0 } else { 382.0 };
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    skyline(ui.painter(), r);
    let info = sample(panel.group, show_codes);
    let size = look.size_for(&info);
    let mut shown = look;
    shown.scale *= ((r.width() - 12.) / size.x).min((h - 43.) / size.y).min(1.);
    let rect = Rect::from_center_size(r.center() - vec2(0., 15.), shown.size_for(&info));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    overlay::paint_arrow(&mut child, &info, info.angle.unwrap_or_default(), &shown);
    let y = r.bottom() - 19.;
    let name = if enabled {
        t!("Предпросмотр", "Preview")
    } else {
        t!("Пример · стрелка выключена", "Preview · arrow off")
    };
    let p = ui.painter();
    p.text(pos2(r.left() + 12., y), Align2::LEFT_CENTER, name, theme::semibold(font::SMALL), Color32::WHITE);
    let count = ARROW_GROUPS.len();
    p.text(pos2(r.right() - 58., y), Align2::CENTER_CENTER, format!("{} / {}", panel.group + 1, count), theme::semibold(12.), Color32::WHITE);
    for (right, x, tooltip) in [
        (false, r.right() - 94., t!("Предыдущая категория", "Previous category")),
        (true, r.right() - 22., t!("Следующая категория", "Next category")),
    ] {
        let area = Rect::from_center_size(pos2(x, y), vec2(31., 30.));
        let resp = ui.interact(area, ui.scope_id().with(("arrow-example", right)), Sense::click()).on_hover_text(tooltip);
        let d = if right { 1. } else { -1. };
        p.circle_filled(area.center(), 13., if resp.hovered() { color::ACTION } else { Color32::from_black_alpha(105) });
        p.add(Shape::line(vec![pos2(x - 2. * d, y - 4.), pos2(x + 2. * d, y), pos2(x - 2. * d, y + 4.)], Stroke::new(1.65, Color32::WHITE)));
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            panel.group = (panel.group + if right { 1 } else { count - 1 }) % count;
            ui.ctx().request_repaint();
        }
    }
}

fn slider(ui: &mut Ui, label: &str, v: &mut f32, lo: f32, hi: f32) -> bool {
    ui.horizontal(|ui| {
        let width = ui.available_width();
        let lw = if width < 325. { 103. } else { 115. };
        ui.add_sized(vec2(lw, 20.), egui::Label::new(egui::RichText::new(label).size(13.)));
        ui.spacing_mut().slider_width = (ui.available_width() - 61.).max(60.);
        ui.visuals_mut().selection.bg_fill = color::ACTION;
        ui.visuals_mut().widgets.inactive.fg_stroke.color = color::TEXT;
        ui.visuals_mut().handle_shape = egui::style::HandleShape::Circle;
        ui.spacing_mut().interact_size.y = 30.;
        let slider = egui::Slider::new(v, lo..=hi)
            .custom_formatter(|n, _| format!("{:.0}%", n * 100.))
            .custom_parser(|t| t.trim_end_matches('%').trim().parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| n / 100.));
        let r = ui.add(slider);
        r.drag_stopped() || (r.changed() && !r.dragged())
    })
    .inner
}

fn shape(ui: &mut Ui, look: &mut ArrowLook) -> bool {
    let mut save = false;
    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.scope(|ui| {
            let styles = [(t!("Подробная", "Detailed"), None), (t!("Краткая", "Compact"), None), (t!("Без фона", "Floating"), None)];
            let sel = ArrowStyle::ALL.iter().position(|s| *s == look.style).unwrap_or(0);
            if let Some(i) = theme::segmented(ui, &styles, sel, true) {
                look.style = ArrowStyle::ALL[i];
            }
            ui.horizontal(|ui| {
                ui.label(theme::muted(t!("Форма", "Shape")));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let shapes = [t!("Указатель", "Pointer"), t!("Шеврон", "Chevron")];
                    egui::ComboBox::from_id_salt("arrowShape").width(140.).selected_text(shapes[usize::from(look.chevron)]).show_ui(ui, |ui| {
                        ui.selectable_value(&mut look.chevron, false, shapes[0]);
                        ui.selectable_value(&mut look.chevron, true, shapes[1]);
                    });
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                ui.label(theme::muted(t!("Цвет", "Colour")));
                for c in SWATCHES {
                    let (r, resp) = ui.allocate_exact_size(vec2(23., 27.), Sense::click());
                    let on = look.color == c;
                    ui.painter().circle(r.center(), 10., c, Stroke::new(1., if on { color::TEXT } else { color::BORDER }));
                    if on {
                        let o = r.center();
                        ui.painter()
                            .add(Shape::line(vec![o + vec2(-4., 0.), o + vec2(-1., 3.), o + vec2(5., -3.)], Stroke::new(1.8, Color32::BLACK)));
                    }
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(overlay::to_hex(c)).clicked() {
                        look.color = c;
                    }
                }
                let mut rgb = [look.color.r(), look.color.g(), look.color.b()];
                if ui.color_edit_button_srgb(&mut rgb).on_hover_text(t!("Свой цвет", "Custom colour")).changed() {
                    look.color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                }
            });
            save |= slider(ui, t!("Размер", "Size"), &mut look.scale, 0.5, 2.5);
            save |= slider(ui, t!("Непрозрачность", "Opacity"), &mut look.opacity, 0.2, 1.);
        });
    });
    save
}

fn details(ui: &mut Ui, panel: &mut Preview, look: &mut ArrowLook) {
    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        let detailed = look.style == ArrowStyle::Full;

        ui.scope(|ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(26., 26.), Sense::hover());
                crate::ui::map::paint_badge(ui.painter(), r.center(), 26., ARROW_GROUPS[panel.group]);
                egui::ComboBox::from_id_salt("arrowDetailGroup")
                    .selected_text(group_label(ARROW_GROUPS[panel.group]))
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for (i, name) in ARROW_GROUPS.iter().enumerate() {
                            ui.selectable_value(&mut panel.group, i, group_label(name));
                        }
                    });
            });
            if !detailed {
                ui.label(theme::muted(t!("Для сведений о цели выберите подробную карточку.", "Choose Detailed to show marker information.")));
                if theme::button(ui, Kind::Secondary, t!("Включить подробную карточку", "Use detailed card"), None).clicked()
                {
                    look.style = ArrowStyle::Full;
                }
                return;
            }
            let f = &mut look.details[panel.group];
            let title = if panel.group == 0 {
                t!("Сведения о сундуке", "Chest details")
            } else {
                t!("Сведения о метке", "Marker details")
            };
            theme::switch(ui, &mut f.enabled, title);
            ui.add_enabled_ui(f.enabled, |ui| {
                ui.visuals_mut().selection.stroke.color = color::ACTION;
                ui.spacing_mut().interact_size.y = 30.;
                ui.columns(2, |columns| {
                    columns[0].checkbox(&mut f.name, if panel.group == 0 { t!("Тип сундука", "Chest type") } else { t!("Тип метки", "Marker type") });
                    columns[0].checkbox(&mut f.hint, t!("Где искать", "Where to look"));
                    columns[1].checkbox(&mut f.area, t!("Район и слой", "District and layer"));
                    columns[1].checkbox(&mut f.number, t!("Номер метки", "Marker ID"));
                });
            });
        });
    });
}

fn position(ui: &mut Ui, look: &mut ArrowLook, group: usize) -> bool {
    let mut save = false;
    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.scope(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 87.), Sense::hover());
            let screen = Rect::from_center_size(r.center(), vec2(151., 85.));
            let resp = ui.interact(screen, ui.scope_id().with("position-screen"), Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::Crosshair)
                .on_hover_text(t!("Перетащите карточку в нужное место экрана", "Drag the card to its position on screen"));
            if (resp.dragged() || resp.clicked())
                && let Some(pt) = resp.interact_pointer_pos()
            {
                look.pos = (((pt.x - screen.min.x) / screen.width()).clamp(0., 1.), ((pt.y - screen.min.y) / screen.height()).clamp(0., 1.));
            }
            save |= resp.drag_stopped() || resp.clicked();
            let p = ui.painter();
            p.rect(screen, 6., color::BG, Stroke::new(1., color::BORDER_STRONG), StrokeKind::Inside);
            let player = screen.center() + vec2(0., 8.);
            p.circle_filled(player, 3., color::TEXT_MUTED);
            p.text(player + vec2(0., 10.), Align2::CENTER_CENTER, t!("игрок", "player"), theme::regular(10.), color::TEXT_MUTED);
            let size = look.size_for(&sample(group, false)) * (screen.width() / 1920.);
            let x = (screen.left() + screen.width() * look.pos.0).clamp(screen.left() + size.x / 2., screen.right() - size.x / 2.);
            let y = (screen.top() + screen.height() * look.pos.1).clamp(screen.top() + size.y / 2., screen.bottom() - size.y / 2.);
            p.rect(Rect::from_center_size(pos2(x, y), size), 2., look.color.gamma_multiply(0.3), Stroke::new(1., look.color), StrokeKind::Inside);
            ui.horizontal_wrapped(|ui| {
                for (ru, en, x, y) in PLACES {
                    let on = (look.pos.0 - x).abs() < 0.005 && (look.pos.1 - y).abs() < 0.005;
                    if ui.selectable_label(on, if crate::i18n::is_en() { en } else { ru }).clicked() {
                        look.pos = (x, y);
                    }
                }
            });
            save |= slider(ui, t!("По горизонтали", "Horizontal"), &mut look.pos.0, 0., 1.);
            save |= slider(ui, t!("По вертикали", "Vertical"), &mut look.pos.1, 0., 1.);
        });
    });
    save
}

impl App {
    pub(super) fn arrow_settings_page(&mut self, ui: &mut Ui) {
        let before = ArrowLook::from_cfg(&self.cfg.data["overlay"]);
        let mut look = before;
        let was_enabled = self.cfg_on("overlay");
        let mut enabled = was_enabled;
        let show_codes = self.cfg.nav().get("show_codes").and_then(serde_json::Value::as_bool).unwrap_or(true);
        let state = ui.scope_id().with("arrow-appearance");
        let mut panel = ui.ctx().data(|d| d.get_temp::<Preview>(state)).unwrap_or_default();
        let mut save = false;
        let compact = ui.available_width() < 708.;
        ui.horizontal(|ui| {
            let left = (ui.available_width() - 107.).max(160.);
            ui.allocate_ui_with_layout(vec2(left, 28.), egui::Layout::top_down(egui::Align::Min), |ui| {
                theme::switch(ui, &mut enabled, t!("Стрелка поверх игры", "In-game arrow"));
            });
            if theme::button(ui, Kind::Ghost, t!("Сбросить", "Reset"), Some(96.))
                .on_hover_text(t!("Сбросить настройки стрелки", "Reset arrow settings"))
                .clicked()
            {
                look = ArrowLook::from_cfg(&serde_json::json!({}));
                look.pos = (0.5, 0.14);
                save = true;
            }
        });
        // В низком окне с предупреждением о правах закреплённый образец
        // перекрывал почти всю область с настройками.
        let fold_preview = compact && ui.available_height() < 290.;
        if compact {
            if !fold_preview {
                preview(ui, &mut panel, look, enabled, show_codes, true);
            }
            let tabs = [(t!("Стрелка", "Arrow"), None), (t!("Подробности", "Details"), None), (t!("Положение", "Position"), None)];
            if let Some(i) = theme::segmented(ui, &tabs, panel.page, true) {
                panel.page = i;
            }
        }
        egui::ScrollArea::vertical().id_salt(("arrow-settings", compact, fold_preview, panel.page)).auto_shrink([false, true]).show(ui, |ui| {
            if compact {
                if fold_preview {
                    egui::CollapsingHeader::new(t!("Предпросмотр стрелки", "Arrow preview")).id_salt("preview").show(ui, |ui| {
                        preview(ui, &mut panel, look, enabled, show_codes, true);
                    });
                }
                match panel.page {
                    1 => details(ui, &mut panel, &mut look),
                    2 => save |= position(ui, &mut look, panel.group),
                    _ => save |= shape(ui, &mut look),
                }
            } else {
                ui.columns(2, |cols| {
                    let left = &mut cols[0];
                    save |= shape(left, &mut look);
                    left.add_space(space::XS);
                    details(left, &mut panel, &mut look);
                    let right = &mut cols[1];
                    preview(right, &mut panel, look, enabled, show_codes, false);
                    right.add_space(space::XS);
                    egui::CollapsingHeader::new(t!("Положение на экране", "Position on screen")).id_salt("arrow-pos").show(right, |ui| {
                        save |= position(ui, &mut look, panel.group);
                    });
                });
            }
        });
        ui.ctx().data_mut(|d| d.insert_temp(state, panel));
        if enabled != was_enabled {
            self.cfg.data["overlay"]["enabled"] = enabled.into();
            save = true;
        }
        if before != look {
            look.write(&mut self.cfg.data["overlay"]);
            ui.ctx().data_mut(|d| d.insert_temp(state.with("unsaved"), true));
            ui.ctx().request_repaint();
        }
        if !ui.input(|i| i.pointer.any_down()) {
            save |= ui.ctx().data_mut(|d| d.remove_temp::<bool>(state.with("unsaved"))).unwrap_or_default();
        }
        if save && let Err(e) = self.cfg.save() {
            self.say(tf!("Не удалось сохранить настройки стрелки: {e}", "Could not save arrow settings: {e}"));
        }
    }
}
