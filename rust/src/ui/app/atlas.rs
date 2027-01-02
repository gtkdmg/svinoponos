//! Адаптивная карта с закреплённой карточкой текущей цели.
use super::*;
use egui::{Align2, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2};

pub(super) const DOCK_H: f32 = 184.0;
pub(super) fn compact(width: f32) -> bool {
    width < 840.0
}
pub(super) fn side_width(width: f32) -> f32 {
    (width * 0.29).clamp(300.0, 356.0)
}

fn box_at(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

fn region(ui: &mut Ui, id: &str, area: Rect) -> Ui {
    let mut child = ui.new_child(UiBuilder::new().id_salt(id).max_rect(area).layout(Layout::top_down(Align::Min)));
    child.set_clip_rect(area.intersect(ui.clip_rect()));
    child
}

fn hit(ui: &mut Ui, rect: Rect, id: &str) -> Response {
    ui.interact(rect, ui.scope_id().with(id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn pad(ui: &mut Ui, r: Rect, id: &str, glyph: &str, text: &str, active: bool) -> Response {
    let res = hit(ui, r, id);
    let p = ui.painter();
    let bg = if res.hovered() {
        color::SURFACE_HOVER
    } else if active {
        theme::tint(color::ACTION, 0.16)
    } else {
        color::CONTROL
    };
    let ink = if active { color::ACTION_TEXT } else { color::TEXT };
    p.rect_filled(r, 10, bg);
    let f = if text.is_empty() { theme::semibold(13.) } else { theme::shrink_font(ui, text, theme::semibold(13.), r.width() - 30., 11.) };
    let x = r.center().x - if text.is_empty() { 0.0 } else { (theme::text_width(ui, text, f.clone()) + 7.0) * 0.5 };
    p.text(pos2(x, r.center().y), Align2::CENTER_CENTER, glyph, theme::regular(17.0), ink);
    if !text.is_empty() {
        p.text(pos2(x + 15.0, r.center().y), Align2::LEFT_CENTER, text, f, ink);
    }
    res
}

impl App {
    pub(super) fn atlas_window(&mut self, ui: &mut Ui) {
        let win = ui.ctx().content_rect();
        let small = compact(win.width());
        // Проверяем до построения меню: Escape мог закрыть его уже на этом кадре.
        if self.tab == Tab::Map && self.expanded && !self.next_open
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.memory(|m| m.top_modal_layer().is_none())
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.expanded = false;
        }
        let h = if small { 88.0 } else { size::TOPBAR_H };
        egui::Panel::top("top")
            .show_separator_line(false)
            .resizable(false)
            .exact_size(h)
            .frame(egui::Frame::new().fill(color::HEADER))
            .show(ui, |ui| self.header(ui, small));
        self.admin_banner(ui);
        if self.tab != Tab::Hotkeys {
            self.hk_capture = None;
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(color::BG)).show(ui, |ui| {
            let full = ui.available_rect_before_wrap();
            match self.tab {
                Tab::Map => {
                    let mut area = full;
                    if !self.expanded {
                        let mut deck = full;
                        if small {
                            deck.min.y = full.bottom() - DOCK_H;
                            area.max.y = deck.top();
                        } else {
                            deck.min.x = full.right() - side_width(full.width());
                            area.max.x = deck.left();
                        }
                        ui.painter().rect_filled(deck, 0, color::SURFACE);
                        self.deck(&mut region(ui, "route-deck", deck), small);
                    }
                    self.map_panel(&mut region(ui, "map", area));
                    if self.next_open {
                        self.queue_window(ui.ctx());
                    }
                }
                _ => {
                    let margin = if win.width() < 640.0 { 12.0 } else { 24.0 };
                    let mut panel = region(ui, "page", full.shrink(margin));
                    match self.tab {
                        Tab::Settings => self.settings_tab(&mut panel),
                        Tab::Markers => self.markers_tab(&mut panel),
                        Tab::Hotkeys => self.hotkeys_tab(&mut panel),
                        Tab::Calibration => {
                            if self.calib.is_none() {
                                self.calib = Some(calibration::Calib::new(self));
                            }
                            self.calibration_tab(&mut panel);
                        }
                        _ => {}
                    }
                }
            }
        });
    }

    fn header(&mut self, ui: &mut Ui, small: bool) {
        let rect = ui.max_rect();
        let cy = rect.top() + if small { 24.0 } else { 34.0 };
        let left = rect.left() + if small { 13.0 } else { 19.0 };
        let d = if small { 28.0 } else { 34.0 };
        let brand = Rect::from_center_size(pos2(left + d * 0.5, cy), vec2(d, d));
        let p = ui.painter().clone();
        crate::ui::logo::paint(&p, brand);
        let name =
            p.text(pos2(brand.right() + 7.0, cy), Align2::LEFT_CENTER, "SvinoPonos", theme::semibold(if small { 16.0 } else { 19.0 }), color::TEXT);
        if rect.width() > 422.0 {
            p.text(pos2(name.right() + 6.0, cy + 1.0), Align2::LEFT_CENTER, env!("CARGO_PKG_VERSION"), theme::regular(11.0), color::TEXT_MUTED);
        }
        let (glyph, label, on) = match self.engine {
            Engine::Off => (icon::PLAY, t!("Старт", "Start"), false),
            Engine::Starting(_) => (icon::HOURGLASS_MEDIUM, t!("Запуск", "Starting"), true),
            Engine::On(_) => (icon::PAUSE, t!("Пауза", "Pause"), true),
        };
        let w = if small { 80.0 } else { 90.0 };
        let r = box_at(rect.right() - w - if small { 12.0 } else { 18.0 }, cy - 17.0, w, 34.0);
        if pad(ui, r, "start", glyph, label, !on)
            .on_hover_text(tf!("Чтение экрана игры · {}", "Read the game screen · {}", self.hotkey_text("startstop")))
            .clicked()
        {
            self.toggle_engine();
        }
        let online = on && self.live.game == Some(true);
        let status = if online {
            t!("В игре", "In game")
        } else if on {
            t!("Поиск игры", "Waiting")
        } else {
            t!("Пауза", "Paused")
        };
        let status_r = box_at(r.left() - 91.0, cy - 15.0, 86.0, 30.0);
        let res = hit(ui, status_r, "live");
        let right = status_r.right() - 9.0;
        let fg = if online {
            color::OK
        } else if on {
            color::WARN
        } else {
            color::TEXT_SUBTLE
        };
        let label =
            p.text(pos2(right, cy), Align2::RIGHT_CENTER, status, theme::regular(12.0), if res.hovered() { color::TEXT } else { color::TEXT_MUTED });
        p.circle_filled(pos2(label.left() - 11.0, cy), 3.5, fg);
        res.clone().on_hover_text(t!("Состояние игры, профиль и позиция", "Game, profile and position"));
        egui::Popup::menu(&res).show(|ui| {
            ui.set_width(268.0);
            for (tone, text, hint) in self.status_pills() {
                ui.colored_label(tone.fg, text).on_hover_text(hint);
            }
            if !self.live.note.is_empty() {
                ui.label(&self.live.note);
            }
            ui.separator();
            self.profile_select(ui);
            for (key, label) in
                [("overlay", t!("Стрелка поверх игры", "In-game arrow")), ("minimap_overlay", t!("Метки на мини-карте", "Minimap markers"))]
            {
                let mut on = self.cfg_on(key);
                if theme::switch(ui, &mut on, label).changed() {
                    self.toggle_cfg(key);
                }
            }
            self.auto_switch(ui);
            ui.separator();
            if ui.button(t!("Прогресс по районам", "District progress")).clicked() {
                self.dialog = Some(Dialog::Progress);
            }
        });
        p.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, color::BORDER));
        let tabs = [
            (Tab::Map, icon::MAP_TRIFOLD, t!("Карта", "Map")),
            (Tab::Markers, icon::MAP_PIN, t!("Маркеры", "Markers")),
            (Tab::Hotkeys, icon::KEYBOARD, t!("Клавиши", "Hotkeys")),
            (Tab::Settings, icon::GEAR, t!("Настройки", "Settings")),
        ];
        let slot = if small { (rect.width() - 12.0) / 4.0 } else { ((rect.width() - 400.0) / 4.0).min(116.0) };
        let y = if small { rect.top() + 48.0 } else { rect.top() };
        for (i, (tab, ic, title)) in tabs.into_iter().enumerate() {
            let tr = box_at(rect.center().x + (i as f32 - 2.0) * slot, y, slot, rect.bottom() - y);
            let resp = hit(ui, tr, title);
            let selected = self.tab == tab || (self.tab == Tab::Calibration && tab == Tab::Settings);
            let ink = if selected {
                color::ACTION
            } else if resp.hovered() {
                color::TEXT
            } else {
                color::TEXT_MUTED
            };
            let f = theme::semibold(if small { 12.0 } else { 14.0 });
            let tw = theme::text_width(ui, title, f.clone());
            let x = tr.center().x - (tw + if small { 21.0 } else { 26.0 }) * 0.5;
            p.text(pos2(x, tr.center().y), Align2::LEFT_CENTER, ic, theme::regular(if small { 15.0 } else { 18.0 }), ink);
            p.text(pos2(2.0 * tr.center().x - x, tr.center().y), Align2::RIGHT_CENTER, title, f, ink);
            if selected {
                p.rect_filled(box_at(tr.left() + 9.0, tr.bottom() - 3.0, slot - 18.0, 3.0), 2, color::ACTION);
            }
            if resp.clicked() {
                self.tab = tab;
                self.preview_marker = None;
            }
        }
    }

    pub(super) fn choose_targets(&mut self) {
        self.dialog = Some(Dialog::Targets(target_settings::TargetSettings::new(&self.cfg)));
    }

    pub(super) fn focus_target(&mut self, m: Marker) {
        self.preview_marker = None;
        self.map.focus(m.x, m.y, 1.2);
        self.router.lock(Some(m.clone()));
        self.target = Some(m);
    }

    fn open_queue(&mut self) {
        // После последней цели, проверки или смены маршрута вкладка «Осталось»
        // может быть пустой. Открываем первую группу с реальными точками.
        self.queue_view = QueueView::ALL.into_iter()
            .find(|view| self.pool.iter().any(|m| self.state.get(&m.id).is_some_and(|s| s == view.state())))
            .unwrap_or(QueueView::Remaining);
        self.search.clear();
        self.next_open = true;
    }

    fn queue_window(&mut self, ctx: &egui::Context) {
        let win = ctx.content_rect().size();
        // Вне очереди остаются активные кнопки отметок. Щелчок по фону
        // должен только закрывать очередь, даже при изменении размера окна.
        let modal = egui::Modal::new(egui::Id::unique("atlas-queue")).frame(theme::dialog_frame());
        let response = modal.show(ctx, |ui| {
            ui.set_width((win.x - 66.).min(520.));
            ui.set_height((win.y - 100.).min(560.));
            ui.horizontal(|ui| {
                ui.label(RichText::new(t!("Очередь маршрута", "Route queue")).font(theme::semibold(font::DISPLAY)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::icon_button(ui, icon::X, None).on_hover_text(t!("Закрыть", "Close")).clicked() {
                        self.next_open = false;
                    }
                });
            });
            self.queue_contents(ui);
        });
        if response.should_close() {
            self.next_open = false;
        }
    }
}

/// Единая геометрия для отрисовки и исключения щелчков по маркерам под кнопками.
pub(super) struct Controls {
    area: Rect,
    district: Rect,
    layer: Rect,
    expand: Rect,
    actions: [Rect; 3],
    choose: Rect,
    eye: Rect,
}

impl Controls {
    pub(super) fn new(area: Rect) -> Self {
        let small = area.width() < 570.0 || area.height() < 390.0;
        let gap = if small { 10.0 } else { 16.0 };
        let x = area.left() + gap;
        let y = area.top() + gap;
        let end = area.right() - gap;
        // Уместить колонку из четырёх кнопок при дополнительной строке в баннере.
        let h = if small { ((area.height() - gap * 2. - 8.) / 4.).clamp(26., 33.) } else { 38. };
        let bottom = area.bottom() - gap;
        let w = if small { 113.0 } else { 151.0 };
        let choose = box_at(x, bottom - h - 3.0, if small { 158.0 } else { 178.0 }, h + 3.0);
        let yc = (bottom - 3.0 * h - 48.0).max(y + h + 8.0);
        Self {
            area,
            district: box_at(x, y, w, h),
            layer: box_at(x + w + 7.0, y, w + 5.0, h),
            expand: box_at(end - h, y, h, h),
            actions: std::array::from_fn(|i| box_at(end - h, yc + h * i as f32, h, h)),
            eye: box_at(choose.right() + 8.0, bottom - h - 1.5, h, h),
            choose,
        }
    }
    fn scale_area(&self) -> Rect {
        box_at(self.expand.right() - 96., self.choose.center().y - 13., 102., 26.)
    }

    fn note_area(&self) -> Rect {
        Rect::from_min_max(self.eye.right_top() + vec2(10., 0.), pos2(self.scale_area().left() - 6., self.eye.bottom()))
    }

    pub(super) fn reserved(&self, show_note: bool) -> Vec<Rect> {
        let mut list = vec![self.district, self.layer, self.expand, self.choose, self.eye];
        list.extend(self.actions);
        let scale = self.scale_area();
        if self.actions[2].bottom() < scale.top() && scale.left() > self.eye.right() {
            list.push(scale);
        }
        if show_note && self.area.width() > 610. {
            list.push(self.note_area());
        }
        list
    }
}

fn selector(ui: &mut Ui, r: Rect, id: &str, ic: &str, label: &str) -> Response {
    let res = hit(ui, r, id);
    let p = ui.painter();
    let wide = r.height() > 35.0;
    p.rect(r, 10, if res.hovered() { color::SURFACE_HOVER } else { color::HEADER }, Stroke::new(1., color::BORDER_STRONG), StrokeKind::Inside);
    let x = r.left() + if wide { 32.0 } else { 8.0 };
    if wide {
        p.text(pos2(r.left() + 17.0, r.center().y), Align2::CENTER_CENTER, ic, theme::regular(17.0), color::TEXT);
    }
    let font = theme::semibold(if wide { 13.0 } else { 12.0 });
    let name = theme::fit_text(ui, label, font.clone(), r.right() - x - 22.0);
    p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, name, font, color::TEXT);
    p.text(pos2(r.right() - 13.0, r.center().y), Align2::CENTER_CENTER, icon::CARET_DOWN, theme::regular(11.0), color::TEXT_MUTED);
    res.on_hover_text(label)
}

impl App {
    pub(super) fn map_note_visible(&self) -> bool {
        matches!(self.engine, Engine::On(_)) && !self.live.note.is_empty()
    }

    fn select_layer(&mut self, layer: &str, level: u8) {
        self.cfg.data["navigation"]["follow_layer"] = json!(false);
        if layer == "sewer" { self.cfg.data["navigation"]["sewer_level"] = json!(level); }
        self.set_nav("layer", json!(layer));
        self.router.lock(None);
        self.map.reset_framing();
    }

    pub(super) fn map_controls(&mut self, ui: &mut Ui, c: &Controls) {
        let district = self.nav_str("district");
        let all = t!("Все районы", "All districts");
        let shown = if district.is_empty() { all.to_string() } else { glossary::district_name(&district) };
        let d = selector(ui, c.district, "district", icon::MAP_PIN, &shown);
        egui::Popup::menu(&d).show(|ui| {
            ui.set_width(220.);
            let districts: std::collections::BTreeSet<_> =
                self.markers.iter().filter(|m| !m.district.is_empty()).map(|m| m.district.clone()).collect();
            let mut pick = None;
            egui::ScrollArea::vertical().max_height(310.).show(ui, |ui| {
                if ui.selectable_label(district.is_empty(), all).clicked() {
                    pick = Some(String::new());
                }
                for name in districts {
                    if ui.selectable_label(district == name, glossary::district_name(&name)).clicked() {
                        pick = Some(name);
                    }
                }
            });
            if let Some(pick) = pick {
                self.set_nav("district", json!(pick));
            }
        });
        let layer = self.nav_str("layer");
        let layers = [("surface", t!("Поверхность", "Surface")), ("sewer", t!("Канализация", "Sewers")), ("", t!("Оба слоя", "Both layers"))];
        let title = layers.iter().find(|(k, _)| *k == layer).unwrap_or(&layers[2]).1;
        let level = self.level();
        let title = if level > 0 { tf!("Этаж {level}", "Sewer · {level}") } else { title.to_string() };
        let l = selector(ui, c.layer, "layer", icon::STACK, &title);
        egui::Popup::menu(&l).show(|ui| {
            ui.set_width(230.);
            let mut follow = self.follow_layer();
            if theme::switch(ui, &mut follow, t!("Автосмена слоя", "Auto-switch layer")).changed() {
                self.cfg.data["navigation"]["layer"] = json!(layer);
                if level > 0 { self.cfg.data["navigation"]["sewer_level"] = json!(level); }
                self.set_nav("follow_layer", json!(follow));
                self.router.lock(None);
                self.map.reset_framing();
            }
            ui.label(theme::muted(t!("При ручном выборе автосмена слоя отключается.", "Picking a layer turns off automatic switching.")).size(font::SMALL));
            for (key, label) in layers {
                if ui.selectable_label(key == layer, label).clicked() {
                    self.select_layer(key, level.max(1));
                }
            }
            if layer == "sewer" {
                ui.label(theme::muted(t!("Этаж в Центральном тороиде", "Four Crowns level")));
                ui.horizontal(|ui| {
                    for n in 1..=4 {
                        if ui.selectable_label(level == n, format!("  {n}  ")).clicked() {
                            self.select_layer("sewer", n);
                        }
                    }
                });
            }
            if self.preset() == EFFICIENT && !layer.is_empty() {
                ui.label(theme::muted(t!("Прогресс учитывает и поверхность, и канализацию.", "Progress counts both surface and sewer targets.")));
            }
            ui.separator();
            let mut codes = self.show_codes();
            if theme::switch(ui, &mut codes, t!("Коды сейфов", "Safe codes")).changed() {
                self.set_nav("show_codes", json!(codes));
            }
            if ui.button(t!("Вид маркеров…", "Marker style…")).clicked() {
                self.open_marker_style(ui.ctx());
            }
        });
        if pad(ui, c.expand, "expand", if self.expanded { icon::CORNERS_IN } else { icon::CORNERS_OUT }, "", self.expanded)
            .on_hover_text(if self.expanded {
                t!("Вернуть панель маршрута", "Show route panel")
            } else {
                t!("Развернуть карту", "Expand map")
            })
            .clicked()
        {
            self.expanded = !self.expanded;
        }
        let p = ui.painter().clone();
        p.rect(c.actions[0].union(c.actions[2]), 10, color::HEADER, Stroke::new(1., color::BORDER_STRONG), StrokeKind::Inside);
        for (i, (ic, hint)) in [
            (icon::PLUS, t!("Приблизить", "Zoom in")),
            (icon::MINUS, t!("Отдалить", "Zoom out")),
            (icon::GPS_FIX, t!("К игроку или цели · правая кнопка — вся карта", "Center on player or target · right-click to fit map")),
        ]
        .into_iter()
        .enumerate()
        {
            let r = c.actions[i];
            let b = hit(ui, r, ic).on_hover_text(hint);
            if b.hovered() {
                p.rect_filled(r.shrink(1.), 8, color::SURFACE_HOVER);
            }
            if i > 0 {
                p.hline(r.shrink(4.).x_range(), r.top(), Stroke::new(1., color::BORDER_STRONG));
            }
            p.text(r.center(), Align2::CENTER_CENTER, ic, theme::regular(18.), color::TEXT);
            if b.clicked() {
                match i {
                    0 => self.map.zoom_by(1.3),
                    1 => self.map.zoom_by(1. / 1.3),
                    _ => {
                        if let Some((x, y)) = self.pose.as_ref().map(|v| (v.x, v.y)).or_else(|| self.target.as_ref().map(|v| (v.x, v.y))) {
                            self.map.focus(x, y, 1.25);
                        } else {
                            self.map.fit(c.area);
                        }
                    }
                }
            }
            if i == 2 && b.secondary_clicked() {
                self.map.fit(c.area);
            }
        }
        let r = c.choose;
        let select = hit(ui, r, "targets");
        p.rect_filled(r, 10, if select.hovered() { color::ACTION_HOVER } else { color::ACTION });
        let y = r.center().y;
        p.text(pos2(r.left() + 20., y), Align2::CENTER_CENTER, icon::SLIDERS_HORIZONTAL, theme::regular(17.), color::ACTION_INK);
        p.text(
            pos2(r.left() + 35., y),
            Align2::LEFT_CENTER,
            t!("Выбрать цели", "Choose targets"),
            theme::semibold(if r.width() < 170. { 12.5 } else { 14. }),
            color::ACTION_INK,
        );
        let count = self.category_count;
        let chip = Rect::from_center_size(pos2(r.right() - 21., y), vec2(24., 21.));
        p.rect_filled(chip, 6, Color32::from_black_alpha(27));
        p.text(chip.center(), Align2::CENTER_CENTER, count.to_string(), theme::semibold(12.), color::ACTION_INK);
        if select
            .on_hover_text(t!(
                "Выбор типов и скрытых меток. Число показывает категории на маршруте.",
                "Choose types and hidden markers. The number counts categories on this route."
            ))
            .clicked()
        {
            self.choose_targets();
        }
        let taken = self.show_collected();
        if pad(ui, c.eye, "taken", if taken { icon::EYE } else { icon::EYE_SLASH }, "", taken)
            .on_hover_text(if taken {
                t!("Скрыть взятые", "Hide collected")
            } else {
                t!("Показать взятые", "Show collected")
            })
            .clicked()
        {
            self.set_nav("show_collected", json!(!taken));
        }

        let z = self.map.zoom.max(0.001);
        let unit = [5., 10., 20., 25., 50., 100., 200., 500., 1000., 2000., 5000., 10000., 20000.]
            .into_iter().rev().find(|u| u * z <= 90.).unwrap_or(5.);
        let scale = box_at(c.expand.right() - unit * z, c.choose.center().y - 8., unit * z, 16.);
        if c.actions[2].bottom() < scale.top() - 5. && scale.left() > c.eye.right() + 5. {
            p.rect_filled(scale.expand2(vec2(6., 5.)), 7, Color32::from_rgba_unmultiplied(19, 17, 25, 196));
            let stroke = Stroke::new(1., Color32::from_white_alpha(165));
            p.line_segment([scale.left_top(), scale.left_bottom()], stroke);
            p.line_segment([scale.right_top(), scale.right_bottom()], stroke);
            p.line_segment([scale.left_bottom(), scale.right_bottom()], stroke);
            p.text(scale.center() - vec2(0., 2.), Align2::CENTER_CENTER, tf!("{unit} ед.", "{unit} u"), theme::semibold(11.), color::TEXT);
        }
        if self.map_note_visible() && c.area.width() > 610. {
            let bounds = c.note_area();
            let line = theme::fit_text(ui, &self.live.note, theme::regular(12.), bounds.width() - 24.);
            p.rect_filled(bounds, 9, color::HEADER);
            if line != self.live.note {
                ui.interact(bounds, ui.scope_id().with("live-note"), Sense::hover()).on_hover_text(&self.live.note);
            }
            p.text(bounds.center(), Align2::CENTER_CENTER, line, theme::regular(12.), color::TEXT_MUTED);
        }
    }
}

impl App {
    fn deck(&mut self, ui: &mut Ui, small: bool) {
        let outer = ui.max_rect();
        let margin = if small { 14. } else { 18. };
        let r = outer.shrink2(vec2(margin, if small { 10. } else { 16. }));
        let (x, y, w) = (r.left(), r.top(), r.width());
        let tall = r.height() > 550.;
        let preset = self.preset();
        let name = tr(&preset);
        let RouteProgress { done, total, .. } = self.route_progress;
        let frac = done as f32 / total.max(1) as f32;
        let left = self.routes.iter().find(|route| route.name == preset).map_or(0, |route| route.left);
        let p = ui.painter().clone();
        let nearest = self.router.mode == "nearest";
        let order = if nearest { t!("К ближайшей", "Nearest") } else { t!("По маршруту", "By route") };
        let mode_w = 112.;
        let taken = tf!("{done} из {total}", "{done} of {total}");
        let stats_width = if small { theme::text_width(ui, &taken, theme::regular(12.)) + 12. } else { 0. };
        let wf = theme::semibold(14.);
        let tw = (w - mode_w - stats_width - 10.).min(theme::text_width(ui, &name, wf.clone()) + 20.);
        let title = box_at(x, y, tw, 30.);
        let resp = hit(ui, title, "preset").on_hover_text(&name);
        let label = theme::fit_text(ui, &name, wf.clone(), tw - 18.);
        let t = p.text(title.left_center(), Align2::LEFT_CENTER, label, wf, if resp.hovered() { color::ACTION } else { color::TEXT });
        p.text(t.right_center() + vec2(10., 0.), Align2::CENTER_CENTER, icon::CARET_DOWN, theme::regular(11.), color::TEXT_MUTED);
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_width(286.);
            let mut selected = None;
            egui::ScrollArea::vertical().max_height(350.).show(ui, |ui| {
                for route in &self.routes {
                    let name = tr(&route.name);
                    let details = if route.name == EFFICIENT {
                        tf!("В очереди с учётом фильтров — {}", "In the filtered queue — {}", route.left)
                    } else {
                        tf!("Осталось {} из {}", "{} of {} left", route.left, route.total)
                    };
                    if ui.selectable_label(route.name == preset, &name).on_hover_text(details).clicked() {
                        selected = Some(route.name.clone());
                    }
                }
            });
            if let Some(name) = selected {
                self.set_nav("preset", json!(name));
            }
        });
        let mode = box_at(if small { title.right() + 8. } else { r.right() - mode_w }, y, mode_w, 30.);
        let button = pad(ui, mode, "mode", icon::PATH, order, false);
        egui::Popup::menu(&button).show(|ui| {
            ui.set_width(237.);
            for (v, label) in [("plan", t!("Эффективный маршрут", "Efficient route")), ("nearest", t!("К ближайшей точке", "Nearest point"))]
            {
                if ui.selectable_label(self.router.mode == v, label).clicked() {
                    self.set_route_mode(v);
                }
            }
            self.plan_note(ui);
            if self.router.locked && ui.button(t!("Снять закрепление", "Unpin target")).clicked() {
                self.router.unlock();
                self.retarget();
            }
        });
        let bar_y = y + if small { 36. } else { 65. };
        if small {
            p.text(pos2(r.right(), y + 15.), Align2::RIGHT_CENTER, taken, theme::regular(12.), color::TEXT_MUTED);
        } else {
            let label = if preset != EFFICIENT {
                tf!("Собрано {taken}", "Collected {taken}")
            } else if self.nav_str("district").is_empty() {
                tf!("Город · {taken}", "City · {taken}")
            } else {
                tf!("Район · {taken}", "District · {taken}")
            };
            p.text(pos2(x, y + 47.), Align2::LEFT_CENTER, label, theme::regular(13.), color::TEXT_MUTED);
            p.text(pos2(r.right(), y + 47.), Align2::RIGHT_CENTER, theme::progress_percent(frac), theme::semibold(13.), color::ACTION);
        }
        let bar = box_at(x, bar_y, w, if small { 4. } else { 5. });
        p.rect_filled(bar, 3, color::TRACK);
        if frac > 0. {
            p.rect_filled(box_at(x, bar_y, (w * frac).max(4.), bar.height()), 3, color::ACTION);
        }
        if hit(ui, bar.expand(5.), "progress").on_hover_text(t!("Исследование города по районам", "Exploration by district")).clicked()
        {
            self.dialog = Some(Dialog::Progress);
        }
        let card = if small {
            box_at(x, bar.bottom() + 4., w, r.bottom() - bar.bottom() - 4.)
        } else {
            box_at(x, bar.bottom() + if tall { 18. } else { 11. }, w, if tall { 236. } else { 212. })
        };
        self.now_card(ui, card, small, left);
        if small {
            return;
        }
        let foot = box_at(x, r.bottom() - 34., w, 34.);
        p.hline(foot.x_range(), foot.top() - 9., Stroke::new(1., color::BORDER));
        let mut row = region(ui, "automatic", box_at(x, foot.top() + 3., w - 110., 30.));
        self.auto_switch(&mut row);
        self.undo_button(ui, box_at(foot.right() - 106., foot.top(), 106., 34.), false);
        if left == 0 {
            return;
        }
        let head = box_at(x, card.bottom() + if tall { 16. } else { 6. }, w, 31.);
        p.text(head.left_center(), Align2::LEFT_CENTER, t!("Дальше", "Next up"), theme::semibold(16.), color::TEXT);
        let resp = hit(ui, head, "next");
        p.text(
            head.right_center(),
            Align2::RIGHT_CENTER,
            format!("{}   {}", tf!("Все {left}", "All {left}"), icon::CARET_RIGHT),
            theme::semibold(13.),
            if resp.hovered() { color::ACTION } else { color::TEXT_MUTED },
        );
        if resp.clicked() {
            self.open_queue();
        }
        let avail = foot.top() - head.bottom() - 13.;
        let row_h = if avail >= 132. { 46. } else { 37. };
        let max = ((avail + 1.) / row_h).floor().clamp(0., 3.) as usize;
        let next = self.listed("up-next", |a| a.next_stops(3));
        for (i, m) in next.iter().take(max).enumerate() {
            let row = box_at(x, head.bottom() + row_h * i as f32, w, row_h);
            let response = hit(ui, row, &format!("stop-{i}"));
            if response.hovered() {
                p.rect_filled(row, 9, color::SURFACE_HOVER);
            }
            let cy = row.center().y;
            crate::ui::map::paint_task_badge(&p, pos2(x + 17., cy), 32., m.type_id);
            let dist = self.pose.as_ref().map_or_else(|| format!("#{}", m.id), |v| tf!("{:.0} ед.", "{:.0} u", m.dist2d(v.x, v.y)));
            let dr = p.text(row.right_center(), Align2::RIGHT_CENTER, dist, theme::regular(12.), color::TEXT_MUTED);
            let f = theme::semibold(13.5);
            let name = theme::fit_text(ui, &glossary::type_name(&m.type_en, &m.type_ru), f.clone(), dr.left() - x - 50.);
            p.text(pos2(x + 43., cy), Align2::LEFT_CENTER, name, f, color::TEXT);
            if response.clicked() {
                self.focus_target(m.clone());
            }
            response.on_hover_ui(|ui| crate::ui::map::marker_tooltip(ui, m, &self.st(m.id), self.show_codes()));
        }
    }

    fn undo_button(&mut self, ui: &mut Ui, r: Rect, small: bool) {
        let can = self.profile.can_undo();
        let b = if can { hit(ui, r, "undo") } else { ui.interact(r, ui.scope_id().with("undo"), Sense::hover()) };
        let ink = if !can {
            color::TEXT_DISABLED
        } else if b.hovered() {
            color::ACTION
        } else {
            color::TEXT_MUTED
        };
        let p = ui.painter();
        let x = if small { r.center().x } else { r.left() + 16. };
        p.text(pos2(x, r.center().y), Align2::CENTER_CENTER, icon::ARROW_U_UP_LEFT, theme::regular(17.), ink);
        if !small {
            p.text(r.right_center(), Align2::RIGHT_CENTER, t!("Отменить", "Undo"), theme::semibold(13.), ink);
        }
        let hint = if can { t!("Отменить отметку · Ctrl+Z", "Undo mark · Ctrl+Z") } else { t!("Пока нечего отменять", "Nothing to undo yet") };
        if b.on_hover_text(hint).clicked() && can {
            self.undo();
        }
    }

    fn now_card(&mut self, ui: &mut Ui, card: Rect, small: bool, left: usize) {
        let target = self.target.clone();
        let p = ui.painter().clone();
        if !small {
            let fill = theme::tint(color::ACTION, 0.096);
            p.rect(card, 14, fill, Stroke::new(1., theme::tint(color::ACTION, 0.24)), StrokeKind::Inside);
        }
        let inner = if small { card } else { card.shrink2(vec2(15., 12.)) };
        let (x, y, w) = (inner.left(), inner.top(), inner.width());
        let action_y = inner.bottom() - if small { 40. } else { 76. };
        let info = box_at(x, y, w, action_y - y - 3.);
        let (a, _) = anim::since_change(ui.ctx(), egui::Id::unique("target-card"), target.as_ref().map(|m| m.id), anim::SLOW);
        if let Some(m) = self.preview_marker.and_then(|id| self.markers.iter().find(|m| m.id == id)) {
            let name = format!("#{}  {}", m.id, glossary::type_name(&m.type_en, &m.type_ru));
            let f = theme::semibold(15.);
            p.text(info.center() - vec2(0., 12.), Align2::CENTER_CENTER, theme::fit_text(ui, &name, f.clone(), w), f, color::TEXT);
            p.text(
                info.center() + vec2(0., 12.),
                Align2::CENTER_CENTER,
                t!("Просмотр вне маршрута", "Preview outside the route"),
                theme::regular(13.),
                color::TEXT_MUTED,
            );
            if pad(ui, box_at(x, action_y, w, 39.), "back-route", icon::PATH, t!("К маршруту", "Back to route"), false).clicked() {
                self.preview_marker = None;
                if let Some(t) = &self.target {
                    self.map.focus(t.x, t.y, 1.2);
                }
            }
            return;
        }
        let Some(m) = target else {
            let RouteProgress { done, total, missing } = self.route_progress;
            let efficient = self.preset() == EFFICIENT;
            let unfinished = efficient && (total == 0 || done < total);
            let review = self.pool.iter().any(|m| self.st(m.id) == "review");
            let label = if review {
                t!("Остались метки для проверки", "Some markers need review")
            } else if unfinished {
                t!("Исследование не завершено", "Exploration incomplete")
            } else if !efficient && self.pool.is_empty() {
                t!("Нет целей. Измените фильтры.", "No targets. Change the filters.")
            } else {
                t!("Всё собрано", "Everything collected")
            };
            let hint = if missing || total == 0 {
                t!("В базе не хватает точек", "Some locations are missing from the database")
            } else {
                t!("Проверьте слой и фильтры целей", "Check the layer and target filters")
            };
            let explain = unfinished && !review && info.height() >= 44.;
            let at = info.center() - vec2(0., if explain { 12. } else { 0. });
            p.text(at, Align2::CENTER_CENTER, label, theme::semibold(14.), color::TEXT);
            if explain {
                let f = theme::regular(13.);
                p.text(at + vec2(0., 24.), Align2::CENTER_CENTER, theme::fit_text(ui, hint, f.clone(), w), f, color::TEXT_MUTED);
            }
            let action = box_at(x, action_y, if small { w - 50. } else { w }, 39.);
            if unfinished && !review {
                if pad(ui, action, "explore", icon::CHART_BAR, t!("Прогресс исследования", "Exploration progress"), false).clicked() {
                    self.dialog = Some(Dialog::Progress);
                }
            } else if self.pool.is_empty() {
                if pad(ui, action, "filters", icon::SLIDERS_HORIZONTAL, t!("Настроить цели", "Adjust targets"), false).clicked() {
                    self.choose_targets();
                }
            } else if pad(ui, action, "all", icon::LIST_BULLETS, t!("Очередь маршрута", "Route queue"), false).clicked() {
                self.open_queue();
            }
            if small {
                self.undo_button(ui, box_at(inner.right() - 40., action_y, 40., 38.), true);
            }
            return;
        };
        let status = self.st(m.id);
        let taken = status == "collected";
        let ic = if taken { icon::ARROW_COUNTER_CLOCKWISE } else { icon::CHECK };
        let label = if taken { t!("Вернуть", "Restore") } else { t!("Взято", "Collected") };
        let more = box_at(inner.right() - 27., y, 27., 25.);
        let mut heading = info;
        heading.max.x -= if small { 78. } else { 68. };
        let badge = if small { pos2(x + 20., info.center().y) } else { pos2(x + 14., y + 15.) };
        crate::ui::map::paint_task_badge(&p, badge, if small { 40. } else { 29. } + 4. * anim::bump(a), m.type_id);
        let now = if self.router.locked { t!("ЗАКРЕПЛЕНО", "PINNED") } else { t!("СЕЙЧАС", "NOW") };
        if !small {
            p.text(pos2(x + 36., y + 15.), Align2::LEFT_CENTER, now, theme::semibold(11.5), color::ACTION_TEXT);
            let mx = hit(ui, more, "more-target");
            p.text(
                more.center(),
                Align2::CENTER_CENTER,
                icon::DOTS_THREE,
                theme::regular(21.),
                if mx.hovered() { color::TEXT } else { color::TEXT_MUTED },
            );
            egui::Popup::menu(&mx).show(|ui| self.target_menu(ui, &m));
        }
        let text_x = if small { x + 51. } else { x };
        let title = glossary::type_name(&m.type_en, &m.type_ru);
        let max = heading.right() - text_x;
        let f = theme::shrink_font(ui, &title, theme::semibold(if small { 16. } else { 19. }), max, if small { 13. } else { 16. });
        let tx = if small { info.center().y - 11. } else { y + 46. };
        let mut lines = vec![title.clone()];
        if !small
            && theme::text_width(ui, &title, f.clone()) > max
            && let Some((first, rest)) = title.rsplit_once(' ')
        {
            lines = vec![first.to_string(), rest.to_string()];
        }
        for (i, line) in lines.iter().enumerate() {
            p.text(pos2(text_x, tx + i as f32 * 21.), Align2::LEFT_CENTER, theme::fit_text(ui, line, f.clone(), max), f.clone(), color::TEXT);
        }
        let arrow = self.arrow_info();
        let district = arrow.area;
        let hint = if !arrow.code.is_empty() {
            tf!("Код сейфа  {}", "Safe code  {}", arrow.code)
        } else if !arrow.hint.is_empty() {
            arrow.hint.clone()
        } else {
            district.clone()
        };
        let hint_y = if small { info.center().y + 12. } else { action_y - 17. };
        if !small && lines.len() == 1 && hint_y - tx > 41. {
            let meta = if hint == district { format!("#{}", m.id) } else { district.clone() };
            p.text(
                pos2(x, tx + 24.),
                Align2::LEFT_CENTER,
                theme::fit_text(ui, &meta, theme::regular(12.), max),
                theme::regular(12.),
                color::TEXT_MUTED,
            );
        }
        let hf = theme::regular(12.5);
        p.text(
            pos2(text_x, hint_y),
            Align2::LEFT_CENTER,
            theme::fit_text(ui, &hint, hf.clone(), if small { max } else { w }),
            hf,
            if !arrow.code.is_empty() { color::ACTION_TEXT } else { color::TEXT_MUTED },
        );
        let point = hit(ui, heading, "target");
        if point.clicked() {
            self.map.focus(m.x, m.y, 1.4);
        }
        point.context_menu(|ui| self.target_menu(ui, &m));
        point.on_hover_ui(|ui| {
            crate::ui::map::marker_tooltip(ui, &m, &status, self.show_codes());
            ui.label(theme::muted(t!("Щелчок — показать. Правая кнопка — действия.", "Click to locate. Right-click for actions.")));
        });
        let at = pos2(inner.right() - 31., if small { info.center().y - 8. } else { y + 47. });
        if !small {
            p.vline(heading.right() + 3., y + 25. ..=y + 83., Stroke::new(1., color::BORDER_STRONG));
        }
        // В режиме чтения показываем устаревшую позицию так же, как на игровой стрелке.
        let stale = arrow.stale && matches!(self.engine, Engine::On(_));
        if let Some(angle) = arrow.angle {
            let mut look = crate::ui::overlay::ArrowLook::from_cfg(&self.cfg.data["overlay"]);
            look.opacity = 1.;
            if stale || !arrow.has_heading {
                look.color = color::TEXT_MUTED;
            }
            crate::ui::overlay::paint_pointer(&p, at, if small { 33. } else { 38. }, angle, &look);
        } else {
            p.text(at, Align2::CENTER_CENTER, icon::COMPASS, theme::regular(30.), color::TEXT_MUTED);
        }
        let distance = if stale {
            format!("≈ {}", arrow.distance)
        } else if self.pose.is_some() {
            arrow.distance
        } else {
            format!("#{}", m.id)
        };
        let distance_font = theme::shrink_font(ui, &distance, theme::semibold(14.), 62., 10.);
        let ink = if stale { color::TEXT_MUTED } else { color::ACTION };
        p.text(at + vec2(0., if small { 26. } else { 31. }), Align2::CENTER_CENTER, distance, distance_font, ink);
        let ar = Rect::from_center_size(at + vec2(0., 9.), vec2(62., 62.));
        let nav = hit(ui, ar, "goto");
        if nav.clicked() {
            self.settings = settings::Page::Arrow;
            self.tab = Tab::Settings;
        }
        nav.on_hover_text(if self.pose.is_none() {
            t!("Нажмите «Старт» и откройте карту в игре (M), чтобы узнать направление.", "Press Start and open the game map (M) to get directions.")
        } else if stale {
            t!("Позиция устарела. Откройте карту в игре (M), чтобы её уточнить.", "Position is stale. Open the in-game map (M) to refresh it.")
        } else if !arrow.has_heading {
            t!("Курс неизвестен. Стрелка показывает направление относительно севера.", "Heading unknown. The arrow points relative to north.")
        } else {
            t!("Настройки стрелки", "Arrow settings")
        });
        let w_primary = if small { w - 235. } else { w };
        let r = box_at(x, action_y, w_primary, 40.);
        let btn = hit(ui, r, "collect");
        p.rect_filled(anim::pressed(ui.ctx(), &btn, r), 10, if btn.hovered() { color::ACTION_HOVER } else { color::ACTION });
        p.text(r.center(), Align2::CENTER_CENTER, theme::with_icon(ic, label), theme::semibold(15.), color::ACTION_INK);
        if btn.on_hover_text(self.hotkey_text(if taken { "uncollect" } else { "collect" })).clicked() {
            if taken {
                self.uncollect(Some(m.id));
            } else {
                self.mark(m.id, "collected");
            }
        }
        let sub_y = if small { action_y + 1. } else { action_y + 45. };
        let pw = if small { 36. } else { w * 0.47 };
        let a = box_at(if small { r.right() + 7. } else { x }, sub_y, pw, if small { 38. } else { 31. });
        let b = box_at(if small { a.right() + 6. } else { x + w * 0.47 }, a.top(), if small { 36. } else { w * 0.53 }, a.height());
        let postpone = t!("Отложить", "Postpone");
        let hide = t!("Скрыть везде", "Hide everywhere");
        let mut action = |rect: Rect, key: &str, icon: &str, text: &str| {
            if small {
                return pad(ui, rect, key, icon, "", false);
            }
            let response = hit(ui, rect, key);
            let f = theme::semibold(12.5);
            let title = theme::with_icon(icon, text);
            let font = theme::shrink_font(ui, &title, f, rect.width(), 11.);
            let (origin, anchor) =
                if key == "skip" { (rect.left_center(), Align2::LEFT_CENTER) } else { (rect.right_center(), Align2::RIGHT_CENTER) };
            p.text(origin, anchor, title, font, if response.hovered() { color::ACTION } else { color::TEXT });
            response
        };
        let skip = action(a, "skip", icon::CLOCK, postpone);
        let remove = action(b, "hide", icon::EYE_SLASH, hide);
        if skip.on_hover_text(format!("{} · {}", postpone, self.hotkey_text("postpone"))).clicked() {
            self.mark(m.id, "postponed");
        }
        if remove
            .on_hover_text(t!("Скрыть во всех маршрутах. Вернуть можно в «Выбрать цели».", "Hide on all routes. Restore in Choose targets."))
            .clicked()
        {
            let mut hidden = self.cfg.hidden_targets();
            hidden.ids.insert(m.id);
            self.apply_targets(None, &hidden);
        }
        if small {
            let next = box_at(b.right() + 6., a.top(), 106., 38.);
            let count = if left < 100 { tf!("Дальше {left}", "Next {left}") } else { t!("Дальше", "Next").to_owned() };
            if pad(ui, next, "queue", icon::LIST_BULLETS, &count, false).clicked() {
                self.open_queue();
            }
            self.undo_button(ui, box_at(inner.right() - 33., a.top(), 33., 38.), true);
        }
    }

    fn target_menu(&mut self, ui: &mut Ui, m: &Marker) {
        ui.set_width(223.);
        if ui.button(t!("На карте", "Show on map")).clicked() {
            self.map.focus(m.x, m.y, 1.4);
        }
        if ui.button(t!("Нет на месте", "Not there")).on_hover_text(self.hotkey_text("review")).clicked() {
            self.mark(m.id, "review");
        }
        if ui.button(t!("К маршруту", "Back to route")).clicked() {
            self.router.unlock();
            self.retarget();
        }
        if ui.button(t!("Очередь маршрута", "Route queue")).clicked() {
            self.open_queue();
        }
    }
}
