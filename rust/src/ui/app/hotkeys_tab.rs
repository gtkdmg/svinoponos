//! Вкладка «Горячие клавиши» (как hotkeys_tab.py): у каждой команды своё сочетание, меняется нажатием.
//! Ловится любая клавиша (и одна F1–F24 без Ctrl/Alt) и средняя/боковые кнопки мыши.

use egui::{Align2, Id, Key, PointerButton, Rect, RichText, Sense, Ui, pos2, vec2};
use serde_json::json;

use super::App;
use crate::hotkeys::{self, COMMANDS};
use crate::ui::theme::{self, Kind, color, icon, space};
use crate::{t, tf};

/// Имя клавиши egui → имя, которое понимает hotkeys::normalize.
fn key_name(k: Key) -> Option<String> {
    // egui называет эти клавиши "Minus", "Period" и т. д., а для
    // регистрации Windows нужны символы на клавишах без Shift.
    let name = match k {
        Key::Escape => return None,
        Key::Minus => "-",
        Key::Equals | Key::Plus => "=",
        Key::OpenBracket | Key::OpenCurlyBracket => "[",
        Key::CloseBracket | Key::CloseCurlyBracket => "]",
        Key::Semicolon | Key::Colon => ";",
        Key::Quote => "'",
        Key::Backslash | Key::Pipe => "\\",
        Key::Slash | Key::Questionmark => "/",
        Key::Comma | Key::Period | Key::Backtick => k.symbol_or_name(),
        _ => k.name(),
    };
    Some(name.to_owned())
}

fn prefix(m: egui::Modifiers) -> String {
    let mut s = String::new();
    if m.ctrl {
        s.push_str("Ctrl+");
    }
    if m.alt {
        s.push_str("Alt+");
    }
    if m.shift {
        s.push_str("Shift+");
    }
    if m.mac_cmd {
        s.push_str("Win+");
    }
    s
}

fn pending_id() -> Id {
    Id::unique("key-candidate")
}

/// Один и тот же контроль при записи с клавиатуры и при сбросе отдельной команды.
fn validate(hotkeys: &serde_json::Value, key: &str, text: &str) -> Result<String, String> {
    let norm = hotkeys::normalize(text)?;
    if let Some((other, _)) = hotkeys::effective(hotkeys).iter().find(|(k, v)| k != key && *v == norm) {
        let name = COMMANDS.iter().find(|c| c.key == other).map_or("", |c| c.name());
        return Err(tf!("{norm} уже занято командой «{name}»", "{norm} is already used by “{name}”"));
    }
    Ok(norm)
}

impl App {
    /// До подтверждения сочетание хранится в окне. Системный обработчик в это время выключен.
    pub(super) fn capture_hotkey(&mut self, ctx: &egui::Context) {
        let Some(cmd) = self.hk_capture else { return };
        let pending = ctx.data(|d| d.get_temp::<String>(pending_id())).unwrap_or_default();
        let input = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } => Some(key_name(*key).map(|n| prefix(*modifiers) + &n)),
                egui::Event::PointerButton { button, pressed: true, modifiers, .. } => match button {
                    PointerButton::Extra1 => Some(Some(prefix(*modifiers) + "Mouse4")),
                    PointerButton::Extra2 => Some(Some(prefix(*modifiers) + "Mouse5")),
                    PointerButton::Middle => Some(Some(prefix(*modifiers) + "MouseMiddle")),
                    _ => None,
                },
                _ => None,
            })
        });
        if let Some(stroke) = input {
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_))));
            match stroke {
                None => self.hk_capture = None,
                Some(text) if text == "Enter" && !pending.is_empty() => {
                    if validate(&self.cfg.data["hotkeys"], cmd, &pending).is_ok() {
                        self.hk_capture = None;
                        self.apply_hotkey(cmd, &pending);
                    }
                }
                Some(text) => {
                    ctx.data_mut(|d| d.insert_temp(pending_id(), text));
                }
            }
        }
    }

    fn apply_hotkey(&mut self, key: &str, text: &str) {
        let title = COMMANDS.iter().find(|c| c.key == key).map_or("", |c| c.name());
        let norm = match validate(&self.cfg.data["hotkeys"], key, text) {
            Ok(value) => value,
            Err(e) => {
                self.hk_msg = (e, false);
                return;
            }
        };
        self.cfg.data["hotkeys"][key] = json!(norm);
        let _ = self.cfg.save();
        self.hk_msg = (tf!("«{title}»: {norm}", "“{title}”: {norm}"), true);
        self.restart_hotkeys();
    }

    /// Перезанять клавиши с новыми сочетаниями (на следующем кадре).
    pub(super) fn restart_hotkeys(&mut self) {
        if let Some(mut h) = self.hk.take() {
            h.stop();
        }
        self.hk_check = std::time::Instant::now() - std::time::Duration::from_secs(5);
    }

    fn hk_state(&self, key: &str, value: &str) -> (&'static str, egui::Color32) {
        if !cfg!(windows) {
            return (t!("Только в Windows", "Windows only"), color::TEXT_MUTED);
        }
        match &self.hk {
            // «включится, когда игра в фокусе» сказано один раз над списком
            None => ("", color::TEXT_MUTED),
            Some(h) if h.failed.iter().any(|f| f == value) => {
                (t!("✗ сочетание не распознано — выберите другое", "✗ combination not recognised: pick another"), color::BAD)
            }
            Some(h) if h.polled.contains(&hotkeys::hk_id(key)) && !hotkeys::has_mouse(value) => {
                (t!("✓ работает · эту клавишу видит и другая программа", "✓ works · another program also sees this key"), color::WARN)
            }
            Some(_) => (t!("✓ работает", "✓ works"), color::OK),
        }
    }

    pub(super) fn hotkeys_tab(&mut self, ui: &mut Ui) {
        let compact = ui.available_width() < 552.0;
        let wide = ui.available_width() >= 825.0;
        let eff = hotkeys::effective(&self.cfg.data["hotkeys"]);
        let mut active = ui.ctx().data(|d| d.get_temp::<usize>(Id::unique("keyboard-preview"))).unwrap_or(0);
        let mut enabled = self.cfg.data["hotkeys"]["enabled"].as_bool().unwrap_or(true);
        let mut only = self.cfg.data["hotkeys"]["only_in_game"].as_bool().unwrap_or(true);
        ui.horizontal(|ui| {
            ui.label(RichText::new(t!("Горячие клавиши", "Hotkeys")).font(theme::semibold(if compact { 19.0 } else { 24.0 })));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::button_icon(ui, Kind::Secondary, icon::ARROW_COUNTER_CLOCKWISE, t!("Сбросить", "Reset all"), Some(113.0)).clicked()
                {
                    for c in COMMANDS {
                        self.cfg.data["hotkeys"][c.key] = json!(c.default);
                    }
                    let _ = self.cfg.save();
                    self.hk_msg = (t!("Стандартные сочетания восстановлены", "Default shortcuts restored").into(), true);
                    self.restart_hotkeys();
                }
            });
        });
        ui.add_space(if compact { 3.0 } else { space::MD });
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let w = ui.available_width() - 5.0;
            let panel = if wide { (w * 0.55).min(735.0) } else { w };
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                ui.vertical(|ui| {
                    ui.set_width(panel);
                    theme::panel_frame().inner_margin(egui::Margin::same(if compact { 10 } else { 16 })).show(ui, |ui| {
                        ui.set_width(panel - if compact { 22.0 } else { 34.0 });
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if theme::switch(ui, &mut enabled, t!("Использовать сочетания", "Enable hotkeys")).changed() {
                            self.cfg.data["hotkeys"]["enabled"] = json!(enabled);
                            let _ = self.cfg.save();
                            self.restart_hotkeys();
                        }
                        for (i, c) in COMMANDS.iter().enumerate() {
                            let value = eff.iter().find(|(key, _)| key == c.key).map_or(c.default, |(_, v)| v.as_str());
                            let (st, ink) = self.hk_state(c.key, value);
                            let row_h = if compact { 39.0 } else { 57.0 };
                            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
                            let id = ui.scope_id().with(("bind", c.key));
                            let reset_w = if value == c.default { 0.0 } else { 31.0 };
                            let hit = Rect::from_min_max(r.min, r.max - vec2(reset_w, 0.0));
                            let response = ui.interact(hit, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                            if response.hovered() || response.has_focus() {
                                active = i;
                            }
                            let p = ui.painter();
                            p.hline(r.x_range(), r.top(), egui::Stroke::new(1.0, color::BORDER));
                            let glyph =
                                [icon::CHECK, icon::TIMER, icon::X, icon::PLAY, icon::NAVIGATION_ARROW, icon::MAP_TRIFOLD, icon::ARROW_U_UP_LEFT][i];
                            let hot = response.hovered() || response.has_focus();
                            let glyph_ink = if ink == color::BAD || ink == color::WARN {
                                ink
                            } else if hot {
                                color::ACTION_TEXT
                            } else {
                                color::TEXT_MUTED
                            };
                            p.text(r.left_center() + vec2(11.0, 0.0), Align2::CENTER_CENTER, glyph, theme::regular(18.0), glyph_ink);
                            let caps = draw_caps(ui, hit, value, hot, compact);
                            let font = theme::semibold(if compact { 13.0 } else { 14.0 });
                            p.text(
                                r.left_center() + vec2(30.0, 0.0),
                                Align2::LEFT_CENTER,
                                theme::fit_text(ui, c.name(), font.clone(), caps - r.left() - 35.0),
                                font,
                                if hot { color::ACTION_TEXT } else { color::TEXT },
                            );
                            let response = response.on_hover_ui(|ui| {
                                ui.label(c.about());
                                ui.label(theme::muted(hotkeys::display(value)));
                                if !st.is_empty() {
                                    ui.label(RichText::new(st).color(ink));
                                }
                                if hotkeys::is_bare(value) && !hotkeys::has_mouse(value) {
                                    ui.label(
                                        RichText::new(t!(
                                            "Игра не получит эту клавишу, пока сочетание активно",
                                            "The game will not get this key while the hotkey is active"
                                        ))
                                        .color(color::WARN),
                                    );
                                }
                            });
                            if response.clicked() {
                                self.hk_capture = Some(c.key);
                                ui.ctx().data_mut(|d| d.insert_temp(pending_id(), String::new()));
                                self.hk_msg.0.clear();
                                self.restart_hotkeys();
                            }
                            if reset_w > 0.0 {
                                let reset = Rect::from_center_size(r.right_center() - vec2(13.0, 0.0), vec2(26.0, 29.0));
                                let resp = ui
                                    .interact(reset, id.with("reset"), Sense::click())
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(tf!("Вернуть {}", "Restore {}", c.default));
                                p.text(
                                    reset.center(),
                                    Align2::CENTER_CENTER,
                                    icon::ARROW_COUNTER_CLOCKWISE,
                                    theme::regular(16.0),
                                    if resp.hovered() { color::ACTION_TEXT } else { color::TEXT_MUTED },
                                );
                                if resp.clicked() {
                                    self.apply_hotkey(c.key, c.default);
                                }
                            }
                        }
                        ui.add_space(space::XS);
                        if theme::switch(ui, &mut only, t!("Только в активном окне игры", "Only when the game is focused"))
                            .on_hover_text(t!("В других окнах клавиши останутся свободны", "Keys stay free in other apps"))
                            .changed()
                        {
                            self.cfg.data["hotkeys"]["only_in_game"] = json!(only);
                            let _ = self.cfg.save();
                            self.restart_hotkeys();
                        }
                        if !self.hk_msg.0.is_empty() {
                            ui.label(RichText::new(&self.hk_msg.0).color(if self.hk_msg.1 { color::OK } else { color::BAD }));
                        }
                    });
                });
                if wide {
                    let cmd = &COMMANDS[active];
                    let value = eff.iter().find(|(key, _)| key == cmd.key).map_or(cmd.default, |(_, v)| v.as_str());
                    ui.vertical(|ui| {
                        ui.set_width((w - panel - 18.0).min(570.0));
                        keyboard(ui, cmd.name(), value);
                        ui.add_space(space::SM);
                        ui.label(RichText::new(cmd.about()).font(theme::semibold(14.0)));
                        let (st, ink) = self.hk_state(cmd.key, value);
                        if !st.is_empty() {
                            ui.label(RichText::new(st).color(ink));
                        }
                        ui.label(theme::muted(t!(
                            "Нажмите сочетание, чтобы изменить его. Можно использовать клавиши F1–F24, боковые кнопки мыши или колёсико.",
                            "Click a shortcut to change it. F1–F24, side buttons and middle mouse clicks are supported."
                        )));
                        ui.label(theme::muted(t!(
                            "Активную клавишу получит приложение. Нажатия мыши также дойдут до игры.",
                            "The app receives registered keys. The game also receives mouse clicks."
                        )));
                    });
                }
            });
            if !wide {
                ui.label(theme::muted(t!("Нажмите сочетание, чтобы изменить его.", "Click a shortcut to change it.")));
            }
        });
        ui.ctx().data_mut(|d| d.insert_temp(Id::unique("keyboard-preview"), active));
        if let Some(key) = self.hk_capture {
            let c = COMMANDS.iter().find(|c| c.key == key).unwrap();
            let current = eff.iter().find(|(k, _)| k == key).map_or(c.default, |(_, v)| v.as_str());
            let pending = ui.ctx().data(|d| d.get_temp::<String>(pending_id())).unwrap_or_default();
            let result = validate(&self.cfg.data["hotkeys"], key, &pending);
            let allowed = result.as_ref().is_ok_and(|v| v != current);
            let modal = egui::Modal::new(Id::unique("key-dialog")).frame(theme::dialog_frame()).show(ui.ctx(), |ui| {
                ui.set_width((ui.ctx().content_rect().width() - 68.0).min(365.0));
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(c.name()).font(theme::semibold(19.0)));
                    ui.label(theme::muted(c.about()));
                    ui.add_space(12.0);
                    let caption = if pending.is_empty() { current } else { &pending };
                    ui.label(RichText::new(hotkeys::display(caption)).font(theme::semibold(18.0)).color(color::ACTION_TEXT));
                    ui.add_space(10.0);
                    if pending.is_empty() {
                        ui.label(t!("Нажмите новое сочетание клавиш или боковую кнопку мыши", "Press new keys or a mouse button"));
                    } else if let Err(msg) = result {
                        ui.label(RichText::new(msg).color(color::BAD));
                    } else if !allowed {
                        ui.label(theme::muted(t!("Текущее сочетание", "Current shortcut")));
                    } else {
                        ui.label(theme::muted(t!("Enter — сохранить, Esc — отменить", "Enter to save, Esc to cancel")));
                    }
                });
                ui.add_space(space::SM);
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - ui.spacing().item_spacing.x) * 0.5;
                    if theme::button(ui, Kind::Secondary, t!("Отмена", "Cancel"), Some(w)).clicked() {
                        self.hk_capture = None;
                    }
                    ui.add_enabled_ui(allowed, |ui| {
                        if theme::button(ui, Kind::Primary, t!("Сохранить", "Save"), Some(w)).clicked() {
                            self.apply_hotkey(key, &pending);
                            self.hk_capture = None;
                        }
                    });
                });
            });
            if modal.should_close() {
                self.hk_capture = None;
            }
        }
    }
}

/// Рисуем колпачки справа налево, оставляя названию команды место слева.
fn draw_caps(ui: &Ui, rect: Rect, value: &str, hot: bool, compact: bool) -> f32 {
    let mut x = rect.right() - 2.0;
    let font = theme::semibold(if compact { 11.0 } else { 12.0 });
    let width = |text: &str| (theme::text_width(ui, text, font.clone()) + if compact { 14.0 } else { 19.0 }).max(28.0);
    let max = (rect.width() - 137.0).max(105.0);
    let total: f32 = value.split('+').map(|s| width(s) + 4.0).sum();
    let parts = if total > max { vec![value] } else { value.split('+').collect::<Vec<_>>() };
    for text in parts.iter().rev() {
        let w = width(text).min(max);
        let r = Rect::from_center_size(pos2(x - w / 2.0, rect.center().y), vec2(w, 28.0));
        keycap(ui, r, text, hot, font.clone());
        x -= w + 4.0;
    }
    x
}

fn keycap(ui: &Ui, r: Rect, text: &str, lit: bool, font: egui::FontId) {
    let p = ui.painter();
    p.rect_filled(r.translate(vec2(0.0, 2.0)), 7, if lit { theme::tint(color::ACTION, 0.55) } else { color::BORDER_STRONG });
    p.rect_filled(r, 7, if lit { color::ACTION } else { color::TRACK });
    p.text(
        r.center(),
        Align2::CENTER_CENTER,
        theme::fit_text(ui, text, font.clone(), r.width() - 4.0),
        font,
        if lit { color::ACTION_INK } else { color::TEXT },
    );
}

fn keyboard(ui: &mut Ui, title: &str, value: &str) {
    theme::panel_frame().fill(theme::tint(color::ACTION, 0.06)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).font(theme::semibold(16.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(icon::KEYBOARD).font(theme::regular(22.0)).color(color::ACTION_TEXT));
            });
        });
        ui.add_space(space::MD);
        ui.spacing_mut().item_spacing.y = 6.0;
        let keys: Vec<_> = value.split('+').collect();
        let mut rows =
            vec!["F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 F11 F12", "1 2 3 4 5 6 7 8 9 0", "Q W E R T Y U I O P", "A S D F G H J K L", "Z X C V B N M"];
        let main = keys.last().copied().unwrap_or("");
        let extra = if rows.iter().any(|row| row.split_whitespace().any(|k| k == main)) {
            "Ctrl Alt Shift Win".to_string()
        } else {
            format!("Ctrl Alt Shift Win {main}")
        };
        rows.push(&extra);
        for (i, row) in rows.iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 29.0), Sense::hover());
            let letters: Vec<_> = row.split_whitespace().collect();
            let n = letters.len() as f32;
            let step = (r.width() / n).min(if i == 5 { 77.0 } else { 42.0 });
            for (j, k) in letters.iter().enumerate() {
                let center = r.center() + vec2(step * (j as f32 + 0.5 - n / 2.0), 0.0);
                let cap = Rect::from_center_size(center, vec2(step - 3.0, 28.0));
                keycap(ui, cap, k, keys.contains(k), theme::semibold(if step < 29.0 { 9.5 } else { 11.0 }));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_rejects_conflicts_before_saving() {
        let cfg = json!({"review":"Ctrl+F4"});
        assert!(validate(&cfg, "collect", "ctrl + F4").is_err());
        assert_eq!(validate(&cfg, "review", "Ctrl+F4").unwrap(), "Ctrl+F4");
        assert_eq!(validate(&cfg, "collect", "Mouse4").unwrap(), "Mouse4");
    }

    #[test]
    fn capture_uses_registerable_names_for_punctuation() {
        for (key, expected) in [
            (Key::Minus, "-"), (Key::Plus, "="), (Key::Comma, ","), (Key::Period, "."),
            (Key::Quote, "'"), (Key::Backslash, "\\"), (Key::Semicolon, ";"), (Key::Slash, "/"),
            (Key::OpenBracket, "["), (Key::CloseBracket, "]"), (Key::Backtick, "`"),
        ] {
            let name = key_name(key).unwrap();
            assert_eq!(name, expected);
            assert_eq!(hotkeys::normalize(&name).unwrap(), expected);
        }
        assert!(key_name(Key::Escape).is_none());
    }
}
