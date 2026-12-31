//! Каталог не зависит от текущего маршрута. Фильтры и вид списка живут только в окне.
use super::super::{
    Tab, matches_query,
    target_settings::{CATEGORIES, TargetSettings, category, category_name},
};
use super::{App, Dialog};
use crate::ui::{
    map,
    theme::{self, Kind, color, icon, space},
};
use crate::{glossary, importer::REMOVED_ON_TRACKER, markers::Marker, t};
use egui::{Align2, Color32, Id, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

#[derive(Clone, Default, PartialEq)]
struct Catalog {
    category: usize,
    status: usize,
    query: String,
    tiles: bool,
}

enum Action {
    Locate,
    Visibility,
    Collect,
}

fn status_labels() -> [&'static str; 6] {
    [
        t!("Любой статус", "Any status"),
        t!("Осталось", "Left"),
        t!("Взято", "Collected"),
        t!("Скрыто", "Hidden"),
        t!("Отложено", "Postponed"),
        t!("На проверке", "Under review"),
    ]
}

fn status_index(status: &str, hidden: bool) -> usize {
    if hidden {
        return 3;
    }
    match status {
        "collected" => 2,
        "postponed" => 4,
        "review" => 5,
        _ => 1,
    }
}

fn category_title(i: usize) -> String {
    if i == 0 { t!("Все категории", "All categories").into() } else { category_name(CATEGORIES[i - 1]) }
}

impl App {
    pub(in crate::ui::app) fn open_marker_style(&mut self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(Id::unique("catalog-style"), self.tab));
        self.tab = Tab::Markers;
    }

    pub(in crate::ui::app) fn markers_tab(&mut self, ui: &mut Ui) {
        let palette = Id::unique("catalog-style");
        if let Some(origin) = ui.ctx().data(|d| d.get_temp::<Tab>(palette)) {
            let back = match origin {
                Tab::Map => t!("К карте", "Back to map"),
                Tab::Settings => t!("К настройкам", "Back to settings"),
                _ => t!("К маркерам", "Back to markers"),
            };
            if theme::button_icon(ui, Kind::Secondary, icon::ARROW_U_UP_LEFT, back, None).clicked() {
                ui.ctx().data_mut(|d| d.remove::<Tab>(palette));
                self.tab = origin;
            }
            ui.add_space(space::SM);
            self.marker_style_page(ui);
            return;
        }
        let w = ui.available_width();
        let narrow = w < 530.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(RichText::new(t!("Маркеры", "Markers")).font(theme::semibold(if narrow { 19.0 } else { 24.0 })));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::button_icon(
                    ui,
                    Kind::Primary,
                    icon::SLIDERS_HORIZONTAL,
                    t!("Выбрать цели", "Choose targets"),
                    Some(if narrow { 135.0 } else { 155.0 }),
                )
                .clicked()
                {
                    self.dialog = Some(Dialog::Targets(TargetSettings::new(&self.cfg)));
                }
                let progress = t!("Прогресс", "Progress");
                let stats = if narrow {
                    theme::icon_button(ui, icon::CHART_BAR, None)
                } else {
                    theme::button_icon(ui, Kind::Secondary, icon::CHART_BAR, progress, None)
                };
                if stats.on_hover_text(progress).clicked() {
                    self.dialog = Some(Dialog::Progress);
                }
                if theme::icon_button(ui, icon::PALETTE, None).on_hover_text(t!("Вид маркеров", "Marker style")).clicked() {
                    self.open_marker_style(ui.ctx());
                }
            });
        });
        ui.add_space(if narrow { 4.0 } else { space::SM });
        let id = Id::unique("marker-catalog");
        let mut filter = ui.ctx().data(|d| d.get_temp::<Catalog>(id)).unwrap_or_default();
        let previous = filter.clone();
        let sidebar = w >= 780.0;
        filter.controls(ui, sidebar);
        ui.add_space(if narrow { 2.0 } else { space::MD });
        let mut counts = [0; CATEGORIES.len() + 1];
        // Типов на карте значительно меньше, чем точек.
        let mut groups = std::collections::HashMap::new();
        let rows: Vec<_> = self
            .markers
            .iter()
            .filter(|m| m.status != REMOVED_ON_TRACKER)
            .map(|m| {
                let index = *groups
                    .entry(m.type_id)
                    .or_insert_with(|| CATEGORIES.iter().position(|g| *g == category(m.type_id)).unwrap_or(CATEGORIES.len() - 1) + 1);
                counts[0] += 1;
                counts[index] += 1;
                (m, index)
            })
            .collect();
        let mut hidden = self.cfg.hidden_targets();
        let mut action = None;
        ui.horizontal_top(|ui| {
            if sidebar {
                ui.vertical(|ui| {
                    ui.set_width(224.0);
                    egui::ScrollArea::vertical().id_salt("categories").show(ui, |ui| filter.categories(ui, counts));
                });
                ui.add_space(space::MD);
            }
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                let q = filter.query.trim().to_lowercase();
                let results: Vec<_> = rows
                    .iter()
                    .filter_map(|&(m, index)| {
                        if filter.category != 0 && filter.category != index {
                            return None;
                        }
                        let state = self.profile.status(m.id);
                        let status = status_index(state, hidden.contains(m));
                        if filter.status != 0 && filter.status != status {
                            return None;
                        }
                        if !q.is_empty()
                            && !matches_query(m, &q)
                            && !category_title(index).to_lowercase().contains(&q)
                            && !m.layer_name().to_lowercase().contains(&q)
                        {
                            return None;
                        }
                        Some((m, state, status))
                    })
                    .collect();
                if results.is_empty() {
                    ui.add_space(30.0);
                    ui.vertical_centered(|ui| {
                        ui.label(theme::muted(t!("Метки не найдены", "No matches")));
                        if theme::button(ui, Kind::Secondary, t!("Сбросить фильтры", "Reset filters"), None).clicked() {
                            filter = Catalog { tiles: filter.tiles, ..Default::default() };
                        }
                    });
                    return;
                }
                let columns = if filter.tiles { ((ui.available_width() / 184.0) as usize).clamp(2, 5) } else { 1 };
                let height = if filter.tiles { 184.0 } else { 55.0 };
                let mut scroll = egui::ScrollArea::vertical().id_salt("catalog-items").auto_shrink([false, false]);
                if filter != previous {
                    scroll = scroll.vertical_scroll_offset(0.0);
                }
                scroll.show_rows(ui, height, results.len().div_ceil(columns), |ui, range| {
                    let width = (ui.available_width() - 10.0 * (columns - 1) as f32 - 6.0) / columns as f32;
                    for r in range {
                        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                        for c in 0..columns {
                            let Some(&(m, state, status)) = results.get(r * columns + c) else { break };
                            let rect = Rect::from_min_size(line.min + vec2(c as f32 * (width + 10.0), 0.0), vec2(width, height));
                            if let Some(a) = self.catalog_item(ui, rect, m, state, status, filter.tiles) {
                                action = Some((a, m.clone()));
                            }
                        }
                    }
                });
            });
        });
        ui.ctx().data_mut(|d| d.insert_temp(id, filter));
        if let Some((a, m)) = action {
            match a {
                Action::Locate => {
                    self.tab = Tab::Map;
                    self.expanded = false;
                    self.next_open = false;
                    if self.pool.iter().any(|v| v.id == m.id) {
                        self.focus_target(m);
                    } else {
                        self.preview_marker = Some(m.id);
                        self.map.focus(m.x, m.y, 1.4);
                    }
                }
                Action::Collect => {
                    let status = if self.profile.status(m.id) == "collected" { "remaining" } else { "collected" };
                    self.mark(m.id, status);
                }
                Action::Visibility => {
                    if !hidden.contains(&m) {
                        hidden.ids.insert(m.id);
                    } else {
                        super::super::target_settings::restore_one(&mut hidden, &self.markers, &m);
                    }
                    self.apply_targets(None, &hidden);
                }
            }
        }
    }

    fn catalog_item(&self, ui: &mut Ui, rect: Rect, m: &Marker, state: &str, status: usize, tiles: bool) -> Option<Action> {
        let name = glossary::type_name(&m.type_en, &m.type_ru);
        let label = status_labels()[status];
        let ink = if status == 3 || status == 1 { color::TEXT_MUTED } else { theme::status_color(state) };
        let narrow = rect.width() < 448.0;
        let id = ui.scope_id().with(("catalog-item", m.id));
        let p = ui.painter();
        let hit = if tiles {
            p.rect(rect, 12, color::SURFACE, Stroke::new(1.0, color::BORDER), egui::StrokeKind::Inside);
            let map_rect = Rect::from_min_size(rect.min + vec2(1.0, 1.0), vec2(rect.width() - 2.0, 77.0));
            if let Some((tex, bounds)) = self.map.texture(self.map.marker_floor(m, self.map.level)) {
                let size = bounds.size();
                let uv = Rect::from_center_size(
                    pos2((m.x as f32 - bounds.left()) / size.x, (m.y as f32 - bounds.top()) / size.y),
                    vec2(map_rect.width() / size.x, map_rect.height() / size.y) * 1.6,
                );
                let corners = egui::CornerRadius { nw: 11, ne: 11, sw: 0, se: 0 };
                p.add(egui::epaint::RectShape::filled(map_rect, corners, Color32::WHITE).with_texture(tex, uv));
            }
            let stamp = Rect::from_min_size(map_rect.min + vec2(6.0, 5.0), vec2(theme::text_width(ui, label, theme::regular(11.0)) + 14.0, 19.0));
            p.rect_filled(stamp, 6, color::BG.gamma_multiply(0.92));
            p.text(stamp.center(), Align2::CENTER_CENTER, label, theme::regular(11.0), ink);
            map::paint_task_badge(p, map_rect.center() + vec2(0.0, 7.0), 34.0, m.type_id);
            Rect::from_min_max(rect.min, rect.max - vec2(0.0, 43.0))
        } else {
            p.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, color::BORDER));
            map::paint_task_badge(p, rect.left_center() + vec2(18.0, 0.0), 31.0, m.type_id);
            if !narrow {
                p.text(rect.right_center() - vec2(204.0, 0.0), Align2::LEFT_CENTER, label, theme::regular(12.0), ink);
            }
            Rect::from_min_max(rect.min, rect.max - vec2(114.0, 0.0))
        };
        let response =
            ui.interact(hit, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_ui(|ui| map::marker_tooltip(ui, m, state, self.show_codes()));
        let district = glossary::district_name(&m.district);
        let detail = if narrow && !tiles { format!("#{} · {label}", m.id) } else { format!("#{} · {district}", m.id) };
        let (x, y, width) = if tiles {
            (rect.left() + 10.0, rect.top() + 95.0, rect.width() - 20.0)
        } else {
            (rect.left() + 43.0, rect.top() + 17.0, rect.width() - if narrow { 161.0 } else { 257.0 })
        };
        let title_font = theme::semibold(14.0);
        p.text(
            pos2(x, y),
            Align2::LEFT_CENTER,
            theme::fit_text(ui, &name, title_font.clone(), width),
            title_font,
            if response.hovered() { color::ACTION_TEXT } else { color::TEXT },
        );
        p.text(
            pos2(x, y + 20.0),
            Align2::LEFT_CENTER,
            theme::fit_text(ui, &detail, theme::regular(12.0), width),
            theme::regular(12.0),
            if narrow && !tiles && status != 1 { ink } else { color::TEXT_MUTED },
        );
        let collected = state == "collected";
        let buttons = [
            (icon::MAP_TRIFOLD, t!("Показать на карте", "Show on map"), Action::Locate),
            (
                if status == 3 { icon::EYE } else { icon::EYE_SLASH },
                if status == 3 { t!("Вернуть на карту", "Show again") } else { t!("Скрыть везде", "Hide everywhere") },
                Action::Visibility,
            ),
            (
                if collected { icon::ARROW_U_UP_LEFT } else { icon::CHECK },
                if collected {
                    t!("Вернуть в маршрут", "Mark as remaining")
                } else {
                    t!("Отметить взятым", "Mark as collected")
                },
                Action::Collect,
            ),
        ];
        for (i, (symbol, hint, act)) in buttons.into_iter().enumerate() {
            let cx = if tiles && i == 0 { rect.left() + 24.0 } else { rect.right() - (if tiles { 24.0 } else { 16.0 }) - 37.0 * (2 - i) as f32 };
            let cy = if tiles { rect.bottom() - 26.0 } else { rect.center().y };
            let r = Rect::from_center_size(pos2(cx, cy), vec2(32.0, 32.0));
            let resp = ui.interact(r, id.with(i), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint);
            let selected = i == 2 && collected;
            p.rect_filled(
                r,
                9,
                if resp.hovered() {
                    color::SURFACE_HOVER
                } else if selected {
                    theme::tint(color::ACTION, 0.15)
                } else {
                    color::CONTROL
                },
            );
            p.text(r.center(), Align2::CENTER_CENTER, symbol, theme::regular(17.0), if selected { color::ACTION_TEXT } else { color::TEXT });
            if resp.clicked() {
                return Some(act);
            }
        }
        response.clicked().then_some(Action::Locate)
    }
}

impl Catalog {
    fn controls(&mut self, ui: &mut Ui, sidebar: bool) {
        let w = ui.available_width();
        let search = |ui: &mut Ui, query: &mut String| {
            ui.scope(|ui| {
                ui.set_width(if w < 620.0 {
                    w
                } else if sidebar {
                    w - 262.0
                } else {
                    w - 418.0
                });
                theme::search_field(ui, query, t!("Название, район или номер", "Name, district or number"));
            });
        };
        if w < 620.0 {
            search(ui, &mut self.query);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().interact_size.y = 34.0;
            if w >= 620.0 {
                search(ui, &mut self.query);
            }
            let combo = if w < 620.0 { ((w - 96.0) * 0.5).min(180.0) } else { 150.0 };
            if !sidebar {
                egui::ComboBox::from_id_salt("marker-group").width(combo).truncate().selected_text(category_title(self.category)).show_ui(ui, |ui| {
                    for i in 0..=CATEGORIES.len() {
                        ui.selectable_value(&mut self.category, i, category_title(i));
                    }
                });
            }
            egui::ComboBox::from_id_salt("marker-status").width(combo).truncate().selected_text(status_labels()[self.status]).show_ui(ui, |ui| {
                for (i, label) in status_labels().into_iter().enumerate() {
                    ui.selectable_value(&mut self.status, i, label);
                }
            });
            if theme::icon_button(ui, icon::LIST, Some(!self.tiles)).on_hover_text(t!("Список", "List")).clicked() {
                self.tiles = false;
            }
            if theme::icon_button(ui, icon::SQUARES_FOUR, Some(self.tiles)).on_hover_text(t!("Карточки", "Cards")).clicked() {
                self.tiles = true;
            }
        });
    }

    fn categories(&mut self, ui: &mut Ui, counts: [usize; CATEGORIES.len() + 1]) {
        for (i, n) in counts.into_iter().enumerate() {
            let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                self.category = i;
            }
            let p = ui.painter();
            let on = self.category == i;
            if on || response.hovered() {
                p.rect_filled(r, 10, if on { color::CONTROL } else { color::SURFACE });
            }
            let center = r.left_center() + vec2(20.0, 0.0);
            if i == 0 {
                p.text(center, Align2::CENTER_CENTER, icon::STACK, theme::regular(19.0), color::ACTION_TEXT);
            } else {
                map::paint_badge(p, center, 23.0, CATEGORIES[i - 1]);
            }
            let title = category_title(i);
            let f = theme::regular(13.0);
            let label = theme::fit_text(ui, &title, f.clone(), r.width() - 83.0);
            if label != title {
                response.on_hover_text(title);
            }
            p.text(
                r.left_center() + vec2(40.0, 0.0),
                Align2::LEFT_CENTER,
                label,
                f,
                if on { color::TEXT } else { color::TEXT_MUTED },
            );
            p.text(r.right_center() - vec2(9.0, 0.0), Align2::RIGHT_CENTER, n.to_string(), theme::regular(12.0), color::TEXT_SUBTLE);
        }
    }
}
