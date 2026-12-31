//! Настройки Ночного атласа.
use super::*;
use crate::ui::{overlay, theme::radius};
use egui::{Align2, Rect, Sense, Stroke, Ui, pos2};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Page {
    Minimap,
    Arrow,
    Route,
    Interface,
    Profile,
}

fn section(ui: &mut Ui, glyph: &str, title: &str, content: impl FnOnce(&mut Ui)) {
    theme::card_frame().fill(color::SURFACE).inner_margin(space::LG as i8).show(ui, |ui| {
        ui.set_width(ui.available_width());
        theme::dialog_title(ui, glyph, title, color::ACTION_TEXT);
        content(ui);
    });
    ui.add_space(space::SM);
}

fn note(ui: &mut Ui, text: &str) {
    ui.with_layout(Layout::top_down(Align::Min), |ui| {
        ui.add(egui::Label::new(theme::muted(text).size(font::BODY)).wrap());
    });
}

fn action(ui: &mut Ui, glyph: &str, text: &str) -> bool {
    theme::button_icon(ui, Kind::Secondary, glyph, text, Some(ui.available_width())).clicked()
}

/// На широком экране у разделов есть пояснения. В узком окне оставляем все пять названий в одной строке.
fn navigation(ui: &mut Ui, current: &mut Page, sidebar: bool) {
    let pages = [
        (Page::Minimap, icon::COMPASS, t!("Мини-карта", "Minimap"), t!("Метки и пунктир", "Markers and line")),
        (Page::Arrow, icon::NAVIGATION_ARROW, t!("Стрелка", "Arrow"), t!("Вид и положение", "Style and position")),
        (Page::Route, icon::PATH, t!("Маршрут", "Route"), t!("Цели и автосбор", "Targets and auto-mark")),
        (Page::Interface, icon::GEAR, t!("Интерфейс", "Interface"), t!("Язык и обновления", "Language and updates")),
        (Page::Profile, icon::USER_CIRCLE, t!("Профиль", "Profile"), t!("Отметки и данные", "Progress and data")),
    ];
    let width = ui.available_width();
    let font = theme::semibold(if sidebar { font::TITLE } else if width < 480. { font::SMALL } else { font::BODY });
    let labels = pages.map(|(_, _, label, _)| theme::text_width(ui, label, font.clone()));
    let pad = ((width - labels.iter().sum::<f32>() - space::XS * 4.) / 5.).min(space::XL * 2.);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(space::XS, space::XS);
        for ((page, glyph, title, hint), label_w) in pages.into_iter().zip(labels) {
            let size = if sidebar { vec2(width, size::ROW_H * 2.) } else { vec2(label_w + pad, size::CONTROL_H) };
            let (r, response) = ui.allocate_exact_size(size, Sense::click());
            if response.clicked() {
                *current = page;
            }
            let selected = *current == page;
            let p = ui.painter();
            if selected || response.hovered() {
                p.rect_filled(r, radius::MD, if selected { color::SELECT } else { color::CONTROL });
            }
            let ink = if selected { color::ACTION_TEXT } else if sidebar || response.hovered() { color::TEXT } else { color::TEXT_MUTED };
            if sidebar {
                let start = r.left_center() + vec2(space::MD, 0.);
                p.text(start, Align2::LEFT_CENTER, glyph, theme::regular(font::DISPLAY + space::XS), ink);
                let x = start.x + size::CONTROL_H;
                p.text(pos2(x, start.y - 10.), Align2::LEFT_CENTER, title, font.clone(), ink);
                p.text(pos2(x, start.y + 10.), Align2::LEFT_CENTER, hint, theme::regular(font::SMALL), color::TEXT_MUTED);
            } else {
                p.text(r.center(), Align2::CENTER_CENTER, title, font.clone(), ink);
            }
            response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
    });
}

impl App {
    pub(super) fn profile_select(&mut self, ui: &mut Ui) {
        let cur = self.profile.uid.clone();
        let mut pick = None;
        egui::ComboBox::from_id_salt("profile")
            .selected_text(theme::with_icon(icon::USER_CIRCLE, &profile_title(&cur)))
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for u in &self.profiles {
                    if ui.selectable_label(*u == cur, profile_title(u)).clicked() {
                        pick = Some(u.clone());
                    }
                }
            });
        if let Some(u) = pick {
            self.switch_profile(&u);
        }
    }

    pub(super) fn auto_switch(&mut self, ui: &mut Ui) {
        let mut auto = self.cfg.data["autocollect"]["enabled"].as_bool().unwrap_or(true);
        if theme::switch(ui, &mut auto, t!("Автосбор", "Auto-mark"))
            .on_hover_text(t!("Отмечать точку взятой по уведомлению о награде", "Mark a point as collected when the reward appears"))
            .changed()
        {
            self.cfg.data["autocollect"]["enabled"] = json!(auto);
            let _ = self.cfg.save();
        }
    }

    pub(super) fn settings_tab(&mut self, ui: &mut Ui) {
        let width = ui.available_width().min(1180.);
        // При системном предупреждении над вкладкой все разделы должны остаться в пределах окна.
        let sidebar = width >= 956. && ui.available_height() >= 370.;
        let area = ui.available_rect_before_wrap();
        let area = Rect::from_center_size(area.center(), vec2(width, area.height()));
        let mut page = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let ui = &mut page;
        ui.horizontal(|ui| {
            ui.label(RichText::new(t!("Настройки", "Settings")).font(theme::semibold(if width < 570. { 20. } else { 24. })));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::button_icon(ui, Kind::Secondary, icon::MAP_TRIFOLD, t!("К карте", "Map"), None).clicked() {
                    self.tab = Tab::Map;
                }
            });
        });
        if sidebar {
            ui.add_space(space::SM);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = space::XL;
                ui.allocate_ui_with_layout(vec2(208., ui.available_height()), Layout::top_down(Align::Min), |ui| {
                    navigation(ui, &mut self.settings, true);
                });
                ui.vertical(|ui| self.settings_content(ui));
            });
        } else {
            ui.horizontal(|ui| navigation(ui, &mut self.settings, false));
            ui.add_space(space::XS);
            self.settings_content(ui);
        }
    }

    fn settings_content(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.x = space::SM;
        if self.settings == Page::Arrow {
            self.arrow_settings_page(ui);
            return;
        }
        let wide = ui.available_width() >= 680.;
        egui::ScrollArea::vertical().id_salt(("settings", self.settings as u8, wide)).auto_shrink([false, false]).show(ui, |ui| {
            let mut part = |ui: &mut Ui, second| match self.settings {
                Page::Minimap => self.minimap_settings(ui, wide, second),
                Page::Route => self.route_settings(ui, second),
                Page::Interface => self.interface_settings(ui, second),
                Page::Profile => self.profile_settings(ui, second),
                Page::Arrow => unreachable!(),
            };
            if wide {
                ui.spacing_mut().item_spacing.x = space::LG;
                ui.columns(2, |columns| {
                    part(&mut columns[0], false);
                    part(&mut columns[1], true);
                });
            } else {
                part(ui, false);
                part(ui, true);
            }
        });
    }

    fn minimap_switches(&mut self, ui: &mut Ui) {
        let mut markers = self.cfg_on("minimap_overlay");
        if theme::switch(ui, &mut markers, t!("Показывать метки", "Show markers")).changed() {
            self.set_overlay_option("minimap_overlay", "enabled", markers);
        }
        let key = self.hotkey_text("minimap");
        if !key.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::muted(t!("Клавиши", "Hotkey")).size(font::SMALL));
                theme::kbd(ui, &key, color::TEXT_MUTED);
            });
        }
        theme::divider(ui);
        ui.add_enabled_ui(self.cfg_on("minimap_overlay"), |ui| {
            let mut line = self.show_target_line();
            if theme::switch(ui, &mut line, t!("Пунктир до цели", "Dotted line to target")).changed() {
                self.set_overlay_option("minimap_overlay", "show_target_line", line);
            }
        });
    }

    fn minimap_settings(&mut self, ui: &mut Ui, wide: bool, second: bool) {
        if second {
            if wide {
                section(ui, icon::EYE, t!("Предпросмотр", "Preview"), |ui| {
                    self.minimap_example(ui, (ui.available_width() - space::XL).min(300.));
                    ui.vertical_centered(|ui| {
                        ui.label(theme::muted(if !self.cfg_on("minimap_overlay") {
                            t!("Метки выключены", "Markers off")
                        } else if self.show_target_line() {
                            t!("Метки и пунктир до цели", "Markers and target line")
                        } else {
                            t!("Метки без пунктира", "Markers without the line")
                        }));
                    });
                });
            }
            return;
        }
        section(ui, icon::COMPASS, t!("Мини-карта в игре", "In-game minimap"), |ui| {
            if wide {
                self.minimap_switches(ui);
            } else {
                // В небольшом окне результат переключения виден без прокрутки.
                ui.horizontal_top(|ui| {
                    let diameter = (ui.available_width() * 0.36).min(152.);
                    let w = ui.available_width() - diameter - ui.spacing().item_spacing.x;
                    ui.allocate_ui_with_layout(vec2(w, diameter), Layout::top_down(Align::Min), |ui| self.minimap_switches(ui));
                    self.minimap_example(ui, diameter);
                });
            }
            note(ui, if self.cfg_on("minimap_overlay") {
                t!("Без линии метки и указатель на цель останутся видны.", "Hiding the line keeps markers and the target pointer visible.")
            } else {
                t!("Включите метки, чтобы настроить пунктир.", "Turn on markers to adjust the line.")
            });
        });
        section(ui, icon::SLIDERS_HORIZONTAL, t!("Вид и калибровка", "Style and calibration"), |ui| {
            if action(ui, icon::PALETTE, t!("Вид маркеров", "Marker style")) {
                self.open_marker_style(ui.ctx());
            }
            note(ui, t!("Значки, размер и цвета общие для обеих карт.", "Both maps use the same icons, size and colors."));
            theme::divider(ui);
            if action(ui, icon::CROSSHAIR, t!("Калибровка областей экрана", "Calibrate screen areas")) {
                self.open_calibration();
            }
            note(ui, t!("Если метки смещены, уточните центр и радиус мини-карты.", "If markers are offset, adjust the minimap center and radius."));
        });
    }

    /// Изолированный пример в настройках. Поверх игры рисуются только метки и направление.
    fn minimap_example(&self, ui: &mut Ui, diameter: f32) {
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), diameter + space::SM), Sense::hover());
        let c = area.center();
        let r = diameter * 0.5;
        let rect = Rect::from_center_size(c, egui::Vec2::splat(diameter));
        let p = ui.painter().clone();
        p.circle_filled(c, r, color::MAP_EMPTY);
        if let Some((tex, _)) = self.map.texture(None) {
            let uv = Rect::from_center_size(pos2(0.52, 0.54), egui::Vec2::splat(320.) / self.map.size());
            egui::Image::new((tex, self.map.size())).uv(uv).corner_radius(r as u8).paint_at(ui, rect);
        }
        p.circle(c, r, color::BG.gamma_multiply(0.25), Stroke::new(2., color::BORDER_STRONG));
        if self.cfg_on("minimap_overlay") {
            let sample = |id, x, y, kind| Marker::simple(id, x, y, kind, "surface", "verified", "");
            let markers = [sample(1, -0.52, -0.34, 5), sample(2, -0.24, 0.56, 17), sample(3, 0.51, 0.31, 7)];
            let target = sample(4, 1.6, -1.2, 2);
            let scene = MinimapScene {
                markers: &markers, state: &HashMap::new(), target: Some(&target),
                show_target_line: self.show_target_line(), style: &self.style,
            };
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            overlay::paint_minimap(&mut child, &scene, 0., 0., 0., 1. / r as f64, r);
        }
        p.add(egui::Shape::convex_polygon(vec![c + vec2(0., -9.), c + vec2(7., 6.), c + vec2(-7., 6.)],
            color::TEXT, Stroke::new(1.5, color::BG)));
    }

    fn route_settings(&mut self, ui: &mut Ui, second: bool) {
        if second {
            section(ui, icon::MAP_TRIFOLD, t!("Маршруты", "Routes"), |ui| {
                let mut pick = None;
                let selected = self.preset();
                for r in &self.routes {
                    let frac = 1. - r.left as f32 / r.total.max(1) as f32;
                    let sub = tf!("Осталось {} из {}", "{} of {} left", r.left, r.total);
                    if theme::route_card(ui, &tr(&r.name), &sub, if r.total == 0 { 0. } else { frac }, r.name == selected).clicked() {
                        pick = Some(r.name.clone());
                    }
                }
                if let Some(name) = pick {
                    self.set_nav("preset", json!(name));
                }
            });
            return;
        }
        section(ui, icon::PATH, t!("Порядок обхода", "Route order"), |ui| {
            let nearest = usize::from(self.router.mode == "nearest");
            let modes = [(t!("По маршруту", "By route"), None), (t!("К ближайшей", "Nearest"), None)];
            if let Some(i) = theme::segmented(ui, &modes, nearest, true) {
                self.set_route_mode(["plan", "nearest"][i]);
            }
            note(ui, if self.router.mode == "nearest" {
                t!("Следующая цель — ближайшая доступная точка.", "The next target is the closest available marker.")
            } else {
                t!("Порядок точек подбирается для сокращения пути.", "The app orders the markers to shorten the whole route.")
            });
            self.plan_note(ui);
            if theme::button_icon(ui, Kind::Primary, icon::SLIDERS_HORIZONTAL, t!("Выбрать цели", "Choose targets"), Some(ui.available_width())).clicked() {
                self.choose_targets();
            }
        });
        section(ui, icon::MAP_PIN, t!("Сбор и отметки", "Collection and markers"), |ui| {
            self.auto_switch(ui);
            note(ui, t!("Отмечать точку взятой при появлении награды.", "Mark a point as collected when the reward appears."));
            theme::divider(ui);
            let mut collected = self.show_collected();
            if theme::switch(ui, &mut collected, t!("Показывать взятые", "Show collected")).changed() {
                self.set_nav("show_collected", json!(collected));
            }
            let mut codes = self.show_codes();
            if theme::switch(ui, &mut codes, t!("Коды сейфов на карте", "Safe codes on the map")).changed() {
                self.set_nav("show_codes", json!(codes));
            }
        });
    }

    fn interface_settings(&mut self, ui: &mut Ui, second: bool) {
        if second {
            section(ui, icon::INFO, t!("Приложение", "Application"), |ui| {
                self.updates_menu(ui);
                if action(ui, icon::INFO, t!("О программе", "About")) {
                    self.dialog = Some(Dialog::About);
                }
            });
            return;
        }
        section(ui, icon::PALETTE, t!("Язык и оформление", "Language and appearance"), |ui| {
            egui::ComboBox::from_id_salt("language")
                .width(ui.available_width())
                .selected_text(format!("Language / Язык   ·   {}",
                    i18n::LANGS.into_iter().find(|(k, _)| *k == i18n::lang()).map_or("Auto", |(_, name)| name)))
                .show_ui(ui, |ui| {
                    for (code, label) in i18n::LANGS {
                        if ui.selectable_label(i18n::lang() == code, label).clicked() {
                            self.set_language(code);
                        }
                    }
                });
            let mut smooth = self.animations_on();
            if theme::switch(ui, &mut smooth, t!("Плавные анимации", "Smooth animations")).changed() {
                self.cfg.data["interface"]["animations"] = json!(smooth);
                let _ = self.cfg.save();
                anim::set_enabled(ui.ctx(), smooth);
            }
            if action(ui, icon::MAP_PIN, t!("Вид маркеров", "Marker style")) {
                self.open_marker_style(ui.ctx());
            }
        });
        section(ui, icon::CROSSHAIR, t!("Распознавание экрана", "Screen detection"), |ui| {
            if action(ui, icon::CROSSHAIR, t!("Калибровка областей экрана", "Calibrate screen areas")) {
                self.open_calibration();
            }
            if action(ui, icon::MAGIC_WAND, t!("Мастер первого запуска", "First-run wizard")) {
                self.wizard = Some(0);
            }
        });
    }

    fn profile_settings(&mut self, ui: &mut Ui, second: bool) {
        if second {
            section(ui, icon::DATABASE, t!("Карта и база точек", "Map and marker data"), |ui| {
                ui.label(theme::muted(tf!("{} · {} точек", "{} · {} markers", self.data_file, self.markers.len())));
                self.data_actions(ui);
            });
            return;
        }
        section(ui, icon::USER_CIRCLE, t!("Активный профиль", "Current profile"), |ui| {
            self.profile_select(ui);
            note(ui, t!("В игре профиль определяется по UID.", "In the game, your UID selects the profile."));
            if action(ui, icon::CHART_BAR, t!("Прогресс исследования города", "City exploration progress")) {
                self.dialog = Some(Dialog::Progress);
            }
        });
        section(ui, icon::CLOCK_COUNTER_CLOCKWISE, t!("Отметки и копии", "Progress and backups"), |ui| self.profile_actions(ui));
    }
}
