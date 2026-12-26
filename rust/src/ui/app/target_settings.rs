use std::collections::{BTreeMap, BTreeSet};

use super::App;
use crate::config::{Config, CUSTOM, HiddenTargets};
use crate::{glossary, importer::REMOVED_ON_TRACKER, t, tf};
use crate::ui::theme::{self, Kind, color, icon, space};

pub(super) struct TargetSettings {
    custom: BTreeSet<i64>,
    hidden: HiddenTargets,
    global: bool,
    activate: bool,
}

impl TargetSettings {
    pub(super) fn new(cfg: &Config) -> Self {
        let custom = cfg.presets().into_iter().find(|(name, _)| name == CUSTOM)
            .and_then(|(_, ids)| ids).unwrap_or_default();
        Self { custom, hidden: cfg.hidden_targets(), global: false, activate: false }
    }
}

impl App {
    pub(super) fn apply_targets(&mut self, custom: Option<&BTreeSet<i64>>, hidden: &HiddenTargets) -> bool {
        if let Err(e) = self.cfg.save_targets(custom, hidden) {
            self.say(tf!("Не удалось сохранить цели: {e}", "Could not save targets: {e}"));
            return false;
        }
        self.plan_job = None;
        self.plan_sig = None;
        self.plan = None;
        self.router.set_plan(&[]);
        self.router.unlock();
        self.dirty = true;
        true
    }

    pub(super) fn target_settings(&mut self, ui: &mut egui::Ui, draft: &mut TargetSettings, keep: &mut bool) {
        ui.set_width(420.0);
        theme::dialog_title(ui, icon::GEAR, t!("Выбрать цели", "Choose targets"), color::PLAYER);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut draft.global, false, t!("Свои цели", "Custom targets"));
            ui.selectable_value(&mut draft.global, true, t!("Скрыть во всех маршрутах", "Hide on all routes"));
        });
        let global = draft.global;
        ui.label(theme::muted(if global {
            t!("Отмеченные типы и точки будут скрыты. Прогресс сохранится.", "Checked types and points will be hidden. Progress is preserved.")
        } else {
            t!("Осталось / всего по всей карте без скрытых точек.", "Left / total across the map excluding hidden points.")
        }));

        let mut types = BTreeMap::new();
        for m in self.markers.iter().filter(|m| m.status != REMOVED_ON_TRACKER) {
            if !global && draft.hidden.contains(m) { continue; }
            let (_, left, total) = types.entry(m.type_id).or_insert((m, 0usize, 0usize));
            *total += 1;
            if matches!(self.profile.status(m.id), "remaining" | "postponed") {
                *left += 1;
            }
        }
        let selected = if global { &mut draft.hidden.types } else { &mut draft.custom };
        let before = selected.clone();
        ui.horizontal(|ui| {
            if !global && theme::button(ui, Kind::Secondary, t!("Выбрать все", "Select all"), None).clicked() {
                selected.extend(types.keys().copied());
            }
            let clear = if global { t!("Вернуть все", "Restore all") } else { t!("Снять все", "Clear all") };
            if theme::button(ui, Kind::Secondary, clear, None).clicked() {
                selected.clear();
                if global { draft.hidden.ids.clear(); }
            }
        });
        ui.separator();
        let mut groups = BTreeMap::new();
        for id in types.keys() {
            groups.entry(glossary::group_of(*id)).or_insert_with(Vec::new).push(*id);
        }
        egui::ScrollArea::vertical().id_salt(("targets", global)).max_height(ui.ctx().content_rect().height() * 0.44).show(ui, |ui| {
            if global && !draft.hidden.ids.is_empty() {
                ui.strong(t!("Скрытые точки", "Hidden points"));
                draft.hidden.ids.retain(|id| {
                    let name = self.markers.iter().find(|m| m.id == *id)
                        .map(|m| glossary::type_name(&m.type_en, &m.type_ru)).unwrap_or_default();
                    !ui.button(tf!("Вернуть #{id}  {name}", "Restore #{id}  {name}")).clicked()
                });
                ui.separator();
            }
            if global { ui.strong(t!("Скрыть по типу", "Hide by type")); }
            for group in ["chest", "puzzle", "safe", "combat", "mail", "lore", "other"] {
                let Some(ids) = groups.get(group) else { continue };
                let rows = |ui: &mut egui::Ui, selected: &mut BTreeSet<i64>| {
                    for id in ids {
                        let (m, left, total) = types[id];
                        let name = glossary::type_name(&m.type_en, &m.type_ru);
                        let mut on = selected.contains(id);
                        if ui.checkbox(&mut on, format!("{name}   {left}/{total}")).changed() {
                            if on { selected.insert(*id); } else { selected.remove(id); }
                        }
                    }
                };
                if ids.len() == 1 || group == "other" {
                    rows(ui, selected);
                    continue;
                }
                let count = ids.iter().filter(|id| selected.contains(*id)).count();
                let mut all = count == ids.len();
                let left: usize = ids.iter().map(|id| types[id].1).sum();
                let total: usize = ids.iter().map(|id| types[id].2).sum();
                ui.horizontal_top(|ui| {
                    let partial = count > 0 && !all;
                    if ui.add(egui::Checkbox::without_text(&mut all).indeterminate(partial)).changed() {
                        if all { selected.extend(ids); } else { selected.retain(|id| !ids.contains(id)); }
                    }
                    let name = glossary::group_name(group);
                    egui::CollapsingHeader::new(format!("{name}   {left}/{total}"))
                        .id_salt(group).show(ui, |ui| rows(ui, selected));
                });
            }
        });
        draft.activate |= !global && before != *selected;
        ui.separator();
        ui.add_space(space::XS);
        ui.horizontal(|ui| {
            if theme::button(ui, Kind::Secondary, t!("Отмена", "Cancel"), None).clicked() {
                *keep = false;
            }
            if theme::button(ui, Kind::Primary, t!("Применить", "Apply"), None).clicked() {
                let custom = (!global || draft.activate).then_some(&draft.custom);
                *keep = !self.apply_targets(custom, &draft.hidden);
            }
        });
    }
}
