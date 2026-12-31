use std::collections::{BTreeMap, BTreeSet};

use super::App;
use crate::config::{CUSTOM, Config, HiddenTargets};
use crate::ui::theme::{self, Kind, color, icon};
use crate::{glossary, importer::REMOVED_ON_TRACKER, t, tf};

use crate::markers::Marker;
use crate::ui::map;
use egui::{Align2, Rect, Sense, Ui, pos2, vec2};

pub(super) const CATEGORIES: [&str; 8] = ["chest", "puzzle", "safe", "mail", "shop", "combat", "lore", "other"];

pub(super) fn category(id: i64) -> &'static str {
    if matches!(id, 121 | 122) {
        return "shop";
    }
    let group = glossary::group_of(id);
    CATEGORIES.into_iter().find(|g| *g == group).unwrap_or("other")
}

pub(super) fn category_name(group: &str) -> String {
    match group {
        "shop" => t!("Магазины", "Shops").into(),
        "lore" => t!("Документы и поручения", "Documents and errands").into(),
        _ => glossary::group_name(group),
    }
}

/// Вернуть только эту точку, даже если был скрыт весь тип.
pub(super) fn restore_one(hidden: &mut HiddenTargets, markers: &[Marker], m: &Marker) {
    if hidden.types.remove(&m.type_id) {
        hidden.ids.extend(markers.iter().filter(|item| item.type_id == m.type_id).map(|item| item.id));
    }
    hidden.ids.remove(&m.id);
}

pub(super) struct TargetSettings {
    custom: BTreeSet<i64>,
    hidden: HiddenTargets,
    view: usize,
    expanded: BTreeSet<&'static str>,
    activate: bool,
}

impl TargetSettings {
    pub(super) fn new(cfg: &Config) -> Self {
        let custom = cfg.presets().into_iter().find(|(name, _)| name == CUSTOM).and_then(|(_, ids)| ids).unwrap_or_default();
        Self { custom, hidden: cfg.hidden_targets(), view: 0, expanded: BTreeSet::new(), activate: false }
    }
}

impl App {
    pub(super) fn apply_targets(&mut self, custom: Option<&BTreeSet<i64>>, hidden: &HiddenTargets) -> bool {
        if let Err(e) = self.cfg.save_targets(custom, hidden) {
            self.say(tf!("Не удалось сохранить цели: {e}", "Could not save targets: {e}"));
            return false;
        }
        self.preview_marker = None;
        self.plan_job = None;
        self.plan_sig = None;
        self.plan = None;
        self.router.set_plan(&[]);
        self.router.unlock();
        self.dirty = true;
        true
    }

    pub(super) fn target_settings(&mut self, ui: &mut Ui, draft: &mut TargetSettings, keep: &mut bool) {
        let window = ui.ctx().content_rect().size();
        ui.set_width((window.x - 68.0).min(414.0));
        // Пустая вкладка «Скрытые» не должна ограничивать размер списка при возврате.
        ui.set_max_height(window.y - 72.0);
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal(|ui| {
            theme::dialog_title(ui, icon::SLIDERS_HORIZONTAL, t!("Выбрать цели", "Choose targets"), color::ACTION_TEXT);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::icon_button(ui, icon::X, None).on_hover_text(t!("Отмена", "Cancel")).clicked() {
                    *keep = false;
                }
            });
        });
        let sections = [(t!("В маршруте", "On route"), None), (t!("Скрыть везде", "Hide globally"), None), (t!("Скрытые", "Hidden"), None)];
        if let Some(i) = theme::segmented(ui, &sections, draft.view, true) {
            draft.view = i;
        }
        let global = draft.view == 1;
        if draft.view == 2 {
            ui.label(theme::muted(t!("Здесь можно вернуть отдельные метки.", "Restore individual markers here.")));
        } else {
            ui.label(theme::muted(if global {
                t!("Скрыть во всех маршрутах. Отметки сохранятся.", "Hide across all routes. Your progress is kept.")
            } else {
                t!("Свои цели · осталось / всего на карте", "Custom targets · left / total on the map")
            }));
        }
        let before = draft.custom.clone();
        let max_height = (window.y - 276.0).clamp(175.0, 450.0);
        egui::ScrollArea::vertical().id_salt(("targets", draft.view)).max_height(max_height).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if draft.view == 2 {
                let rows: Vec<_> = self.markers.iter().filter(|m| draft.hidden.contains(m)).collect();
                if rows.is_empty() {
                    ui.add_space(28.0);
                    ui.vertical_centered(|ui| ui.label(theme::muted(t!("Нет скрытых меток", "No hidden markers"))));
                    ui.add_space(28.0);
                }
                for m in rows {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - 7.0, 48.0), Sense::hover());
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    let p = ui.painter();
                    map::paint_task_badge(p, r.left_center() + vec2(16.0, 0.0), 28.0, m.type_id);
                    let name = glossary::type_name(&m.type_en, &m.type_ru);
                    let detail = format!("#{} · {}", m.id, glossary::district_name(&m.district));
                    for (text, y, font, ink) in
                        [(name, -9.0, theme::semibold(13.0), color::TEXT), (detail, 9.0, theme::regular(12.0), color::TEXT_MUTED)]
                    {
                        p.text(
                            r.left_center() + vec2(39.0, y),
                            Align2::LEFT_CENTER,
                            theme::fit_text(ui, &text, font.clone(), r.width() - 122.0),
                            font,
                            ink,
                        );
                    }
                    let button = Rect::from_center_size(r.right_center() - vec2(38.0, 0.0), vec2(74.0, 30.0));
                    let resp = ui.interact(button, ui.scope_id().with(m.id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    p.rect_filled(button, 8, if resp.hovered() { color::SURFACE_HOVER } else { color::CONTROL });
                    p.text(button.center(), Align2::CENTER_CENTER, t!("Вернуть", "Restore"), theme::regular(13.0), color::TEXT);
                    if resp.clicked() {
                        restore_one(&mut draft.hidden, &self.markers, m);
                    }
                }
                return;
            }
            let mut types = BTreeMap::new();
            for m in self.markers.iter().filter(|m| m.status != REMOVED_ON_TRACKER) {
                let (_, left, total) = types.entry(m.type_id).or_insert((m, 0usize, 0usize));
                if !global && draft.hidden.contains(m) {
                    continue;
                }
                *total += 1;
                if matches!(self.profile.status(m.id), "remaining" | "postponed") {
                    *left += 1;
                }
            }
            let selected = if global { &mut draft.hidden.types } else { &mut draft.custom };
            for group in CATEGORIES {
                let ids: Vec<_> = types.keys().copied().filter(|&id| category(id) == group).collect();
                if ids.is_empty() {
                    continue;
                }
                let count = ids.iter().filter(|id| selected.contains(id)).count();
                let left: usize = ids.iter().map(|id| types[id].1).sum();
                let total: usize = ids.iter().map(|id| types[id].2).sum();
                let open = draft.expanded.contains(group);
                let name = if ids.len() == 1 && group == "other" {
                    let m = types[&ids[0]].0;
                    glossary::type_name(&m.type_en, &m.type_ru)
                } else {
                    category_name(group)
                };
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - 7.0, 42.0), Sense::hover());
                let p = ui.painter();
                p.hline(r.x_range(), r.bottom(), egui::Stroke::new(1.0, color::BORDER));
                map::paint_badge(p, r.left_center() + vec2(16.0, 0.0), 27.0, group);
                let x = r.left() + 39.0;
                let y = r.center().y;
                let totals = if total == 0 { t!("Скрыто", "Hidden").to_string() } else { format!("{left}/{total}") };
                let font = theme::regular(12.0);
                let avail = r.right() - x - 59.0 - theme::text_width(ui, &totals, font.clone());
                let text = theme::fit_text(ui, &name, theme::semibold(13.0), avail - if ids.len() > 1 { 17.0 } else { 0.0 });
                let title = Rect::from_min_max(r.min, r.max - vec2(49.0, 0.0));
                let mut header =
                    ui.interact(title, ui.scope_id().with(("expand", group)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if text != name {
                    header = header.on_hover_text(name);
                }
                let bounds = p.text(
                    pos2(x, y),
                    Align2::LEFT_CENTER,
                    text,
                    theme::semibold(13.0),
                    if header.hovered() { color::ACTION_TEXT } else { color::TEXT },
                );
                if ids.len() > 1 {
                    p.text(
                        pos2(bounds.right() + 4.0, y),
                        Align2::LEFT_CENTER,
                        if open { icon::CARET_UP } else { icon::CARET_DOWN },
                        theme::regular(12.0),
                        color::TEXT_MUTED,
                    );
                    if header.clicked() {
                        if open {
                            draft.expanded.remove(group);
                        } else {
                            draft.expanded.insert(group);
                        }
                    }
                }
                p.text(pos2(r.right() - 50.0, y), Align2::RIGHT_CENTER, totals, font, color::TEXT_MUTED);
                let toggle = Rect::from_center_size(r.right_center() - vec2(19.0, 0.0), vec2(36.0, 20.0));
                let resp = ui
                    .interact(toggle.expand(5.0), ui.scope_id().with(("group", group)), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let partial = count > 0 && count < ids.len();
                let on = count == ids.len();
                p.rect_filled(
                    toggle,
                    10,
                    if total == 0 {
                        color::CONTROL
                    } else if on {
                        color::ACTION
                    } else if partial {
                        theme::tint(color::ACTION, 0.48)
                    } else {
                        color::TRACK
                    },
                );
                let t = ui.ctx().animate_bool(resp.id, on && total > 0);
                let knob = if partial && total > 0 { toggle.center() } else { toggle.left_center() + vec2(10.0 + t * 16.0, 0.0) };
                p.circle_filled(knob, 7.0, if on && total > 0 { color::ACTION_INK } else { color::TEXT_MUTED });
                if resp.clicked() || (ids.len() == 1 && header.clicked()) {
                    if total == 0 {
                        draft.view = 2;
                    } else if on {
                        selected.retain(|id| !ids.contains(id));
                    } else {
                        selected.extend(ids.iter().copied());
                    }
                }
                if ids.len() > 1 && open {
                    ui.indent(group, |ui| {
                        for id in ids {
                            let (m, left, total) = types[&id];
                            let name = glossary::type_name(&m.type_en, &m.type_ru);
                            let mut on = selected.contains(&id);
                            let label =
                                if total == 0 { format!("{name} · {}", t!("Скрыто", "Hidden")) } else { format!("{name}   {left}/{total}") };
                            if ui.add_enabled(total > 0, egui::Checkbox::new(&mut on, label)).changed() {
                                if on {
                                    selected.insert(id);
                                } else {
                                    selected.remove(&id);
                                }
                            }
                        }
                    });
                }
            }
        });
        ui.horizontal(|ui| {
            if draft.view == 0 && theme::link_button(ui, "", t!("Выбрать все", "Select all"), color::ACTION_TEXT).clicked() {
                draft.custom.extend(self.markers.iter().filter(|m| m.status != REMOVED_ON_TRACKER).map(|m| m.type_id));
            }
            let clear = match draft.view {
                0 => t!("Снять все", "Clear all"),
                1 => t!("Вернуть все типы", "Restore all types"),
                _ => t!("Вернуть все", "Restore all"),
            };
            if theme::link_button(ui, icon::ARROW_COUNTER_CLOCKWISE, clear, color::TEXT_MUTED).clicked() {
                match draft.view {
                    0 => draft.custom.clear(),
                    1 => draft.hidden.types.clear(),
                    _ => draft.hidden = HiddenTargets::default(),
                }
            }
        });
        draft.activate |= before != draft.custom;
        if theme::button_icon(ui, Kind::Primary, icon::CHECK, t!("Применить", "Apply"), Some(ui.available_width())).clicked() {
            let custom = (draft.view == 0 || draft.activate).then_some(&draft.custom);
            *keep = !self.apply_targets(custom, &draft.hidden);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restoring_one_keeps_siblings_hidden() {
        let marks: Vec<_> = [1, 2, 3].into_iter().map(|id| Marker::simple(id, 0.0, 0.0, 121, "surface", "site", "")).collect();
        let mut hidden = HiddenTargets { types: [121].into(), ids: [1, 4].into() };
        restore_one(&mut hidden, &marks, &marks[0]);
        assert!(!hidden.contains(&marks[0]));
        assert!(hidden.contains(&marks[1]));
        assert!(hidden.contains(&marks[2]));
        assert!(hidden.ids.contains(&4));
        assert_eq!(category(121), "shop");
    }
}
