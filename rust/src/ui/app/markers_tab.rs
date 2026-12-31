//! Вкладка «Маркеры» (каталог, вид точек и цвета групп), настройки профиля (перенос отметок, копии журнала, база точек)
//! и окна: подтверждение переноса, вставка номеров, восстановление из копии, прогресс исследования.

mod catalog;

use std::path::PathBuf;

use egui::{Color32, RichText, vec2};
use serde_json::json;

use super::{App, LOCAL_UID};
use crate::exploration;
use crate::glossary;
use crate::marks_import::{self, MatchResult};
use crate::markers;
use crate::paths;
use crate::ui::markerstyle::{self, GROUPS};

/// Сайты карт, из кэша которых обновляется база: (имя источника в отчёте, страница, с которой браузер
/// кэширует нужные данные, что с неё берётся). silverpalace.gg сюда больше не входит: уже сведённые
/// с него данные в базе остаются.
pub(super) const MAP_SITES: [(&str, &str, &str, &str); 3] = [
    ("silverpalacetracker.com", "https://silverpalacetracker.com/en/map", "точки и сундуки (основная база)", "points and chests (the main database)"),
    ("silverpalacegame.wiki", "https://silverpalacegame.wiki/tools/interactive-map/", "этажи канализации и точки", "sewer floors and points"),
    ("silverpalace.life", "https://silverpalace.life/database/exploration/", "коды сейфов и таблица исследования", "safe codes and the exploration table"),
];

/// Три сайта ссылками: по нажатию нужная страница открывается в браузере по умолчанию.
pub(super) fn site_links(ui: &mut egui::Ui) {
    for (site, page, what_ru, what_en) in MAP_SITES {
        ui.horizontal_wrapped(|ui| {
            crate::ui::link(ui, site, page);
            ui.label(theme::muted(tf!("— {what_ru}", "— {what_en}")));
        });
    }
}
use crate::ui::theme::{self, Kind, color, font, icon, space};
use crate::importer;
use crate::i18n;
use crate::{t, tf};

pub(super) enum Dialog {
    Targets(super::target_settings::TargetSettings),
    Import { res: MatchResult, total: usize },
    Paste(String),
    Restore(Vec<PathBuf>),
    Progress,
    Info(String, String),
    /// «Обновить точки из кэша браузеров»: подтверждение, работа в фоне, итог
    UpdateAsk,
    Updating(std::sync::mpsc::Receiver<Result<importer::Report, String>>, std::time::Instant),
    UpdateDone { ok: bool, lines: Vec<String>, details: Vec<String> },
    /// «О программе»: версия, лицензия, что программа делает и чего не делает
    About,
}

impl App {
    fn save_style(&mut self) {
        self.cfg.data["marker_style"] = self.style.to_config();
        let _ = self.cfg.save();
    }

    fn marker_style_page(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // широкое окно: образец справа от настроек, узкое — под ними
            let wide = ui.available_width() >= 1180.0;
            if wide {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(700.0);
                        self.style_settings(ui);
                    });
                    ui.add_space(space::XL);
                    ui.vertical(|ui| {
                        ui.set_max_width(470.0);
                        self.style_preview(ui);
                    });
                });
            } else {
                ui.set_max_width(ui.available_width().min(760.0));
                self.style_settings(ui);
                ui.add_space(space::LG);
                self.style_preview(ui);
            }
        });
    }

    fn style_settings(&mut self, ui: &mut egui::Ui) {
        ui.scope(|ui| {
            theme::dialog_title(ui, icon::PALETTE, t!("Вид маркеров", "Marker style"), color::ACTION_TEXT);
            ui.add(egui::Label::new(theme::muted(
                t!("Как рисовать точки на карте программы и поверх мини-карты игры. Цвет задаётся для группы заданий; \
                    взятые точки бледнеют, отложенные и «на проверке» получают обводку.",
                   "How markers are drawn on the program map and over the game minimap. The color is set per task group; \
                    collected markers fade, postponed and “under review” ones get an outline."),
            )).wrap());
            ui.add_space(space::MD);
            theme::caption_icon(ui, icon::MAP_PIN, t!("Вид точек", "Marker look"));
            ui.scope(|ui| {
                ui.set_max_width(ui.available_width().min(420.0));
                if let Some(i) = theme::segmented(ui, &[(t!("Круги", "Circles"), None), (t!("Значки по виду задания", "Icons by task type"), None)], usize::from(self.style.icons), true) {
                    self.style.icons = i == 1;
                    self.save_style();
                }
            });
            ui.add_space(space::SM);
            ui.horizontal(|ui| {
                ui.label(t!("Размер", "Size"));
                let mut pct = (self.style.size * 100.0).round();
                let r = ui.add(egui::Slider::new(&mut pct, 60.0..=180.0).suffix("%").step_by(5.0).show_value(true));
                if r.changed() {
                    self.style.size = pct / 100.0;
                }
                if r.drag_stopped() || (r.changed() && !r.dragged()) {
                    self.save_style();
                }
            });
            ui.add_space(space::LG);
            ui.horizontal(|ui| {
                theme::caption_icon(ui, icon::PALETTE, t!("Цвета групп", "Group colors"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::link_button(ui, icon::ARROW_COUNTER_CLOCKWISE, t!("Сбросить всё", "Reset all"), color::TEXT_MUTED)
                        .on_hover_text(t!("Вид, размер и цвета — как после установки", "Look, size and colors as installed")).clicked() {
                        self.style = markerstyle::MarkerStyle::from_config(&serde_json::Value::Null);
                        self.save_style();
                    }
                });
            });
            for g in GROUPS {
                theme::card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(34.0, 34.0), egui::Sense::hover());
                        let col = self.style.color(g);
                        if self.style.icons {
                            markerstyle::draw_icon(ui.painter(), rect.center(), 28.0, markerstyle::sample_type(g), col, None);
                        } else {
                            ui.painter().circle(rect.center(), 9.0, col, egui::Stroke::new(1.4, Color32::from_black_alpha(170)));
                        }
                        let compact = ui.available_width() < 390.0;
                        ui.label(RichText::new(glossary::group_name(g)).font(theme::semibold(font::BODY)));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let custom = self.style.is_custom(g);
                            if ui.add_enabled(custom, egui::Button::new(theme::muted(if compact { icon::ARROW_COUNTER_CLOCKWISE } else { t!("Сбросить", "Reset") })).fill(Color32::TRANSPARENT)).on_hover_text(t!("Сбросить цвет", "Reset color")).clicked() {
                                self.style.set_color(g, markerstyle::default_color(g));
                                self.save_style();
                            }
                            let mut c = col;
                            let r = egui::widgets::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::Opaque);
                            if c != col {
                                self.style.set_color(g, c);
                            }
                            if r.changed() || (c != col && !r.is_pointer_button_down_on()) {
                                self.save_style();
                            }
                            if !compact { ui.label(theme::muted(markerstyle::hex(col)).size(font::SMALL)); }
                        });
                    });
                });
                ui.add_space(2.0);
            }
        });
    }

    /// Образец: как точка выглядит в каждом состоянии при выбранных виде, размере и цветах.
    fn style_preview(&self, ui: &mut egui::Ui) {
        theme::caption_icon(ui, icon::EYE, t!("Как это выглядит", "Preview"));
        theme::card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::horizontal().id_salt("preview").show(ui, |ui| {
            egui::Grid::new("style_preview").spacing(vec2(space::MD, space::XS)).min_col_width(58.0).show(ui, |ui| {
                ui.label("");
                for st in ["remaining", "postponed", "review", "collected"] {
                    ui.vertical_centered(|ui| ui.label(theme::muted(crate::profile::status_name(st)).size(font::SMALL)));
                }
                ui.end_row();
                for g in GROUPS {
                    ui.label(RichText::new(glossary::group_name(g)).size(font::SMALL));
                    for st in ["remaining", "postponed", "review", "collected"] {
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().max(58.0), 44.0), egui::Sense::hover());
                        crate::ui::map::paint_marker(ui.painter(), r.center(), markerstyle::sample_type(g), g, st, &self.style);
                    }
                    ui.end_row();
                }
            });
            });
        });
    }

    // ------------------------------------------------------------ настройки профиля
    pub(super) fn profile_actions(&mut self,ui:&mut egui::Ui) {
        if theme::button_icon(ui, Kind::Secondary, icon::FILE_ARROW_UP, t!("Перенести отметки из файла…", "Import progress from a file…"), Some(ui.available_width())).clicked() {
            if let Some(p) = rfd::FileDialog::new().set_title(t!("Файл с отметками", "Progress file"))
                .add_filter(t!("Файлы отметок", "Progress files"), &["json", "csv", "txt", "bak"]).add_filter(t!("Все файлы", "All files"), &["*"]).pick_file() {
                self.import_file(&p);
            }
        }
        if theme::button_icon(ui, Kind::Secondary, icon::CLIPBOARD_TEXT, t!("Вставить номера взятых точек…", "Paste collected marker IDs…"), Some(ui.available_width())).clicked() {
            self.dialog = Some(Dialog::Paste(String::new()));
        }
        theme::divider(ui);
        if theme::button_icon(ui, Kind::Secondary, icon::FLOPPY_DISK, t!("Создать копию журнала", "Back up progress"), Some(ui.available_width())).clicked() {
            match self.profile.backup() {
                Ok(p) => self.say(tf!("Копия журнала: {}", "Backup: {}", p.file_name().unwrap_or_default().to_string_lossy())),
                Err(e) => self.say(tf!("Копия не сделана: {e}", "Backup failed: {e}")),
            }
        }
        if theme::button_icon(ui, Kind::Secondary, icon::CLOCK_COUNTER_CLOCKWISE, t!("Восстановить из копии…", "Restore from backup…"), Some(ui.available_width())).clicked() {
            self.dialog = Some(Dialog::Restore(self.profile.backups()));
        }
    }

    pub(super) fn data_actions(&mut self, ui: &mut egui::Ui) {
        if theme::button_icon(ui, Kind::Secondary, icon::FILE_CSV, t!("Открыть другую базу точек…", "Open another markers file…"), Some(ui.available_width())).clicked() {
            if let Some(p) = rfd::FileDialog::new().set_title(t!("База точек", "Markers database")).add_filter("CSV", &["csv"]).pick_file() {
                self.open_data(&p);
            }
        }
        if theme::button_icon(ui, Kind::Secondary, icon::FOLDER_OPEN, t!("Открыть папку данных", "Open data folder"), Some(ui.available_width()))
            .on_hover_text(paths::app_dir().display().to_string())
            .clicked()
        {
            open_folder(&paths::app_dir());
        }
        theme::divider(ui);
        if theme::button_icon(ui, Kind::Secondary, icon::ARROWS_CLOCKWISE, t!("Обновить точки из кэша браузеров…", "Update points from browser cache…"), Some(ui.available_width())).clicked() {
            self.dialog = Some(Dialog::UpdateAsk);
        }
        if theme::button_icon(ui, Kind::Secondary, icon::MAP_TRIFOLD, t!("Обновить карту с трекера…", "Update the map from the tracker…"), Some(ui.available_width()))
            .on_hover_text(t!("Если карта города выросла: новая карта берётся из кэша браузера", "If the city map grew: the new map is taken from the browser cache"))
            .clicked()
        {
            self.open_map_wizard();
        }
    }

    pub(super) fn set_language(&mut self, code: &str) {
        self.cfg.data["language"] = json!(code);
        let _ = self.cfg.save();
        i18n::set(code);
        self.calib = None;
        self.hk_msg = (String::new(), true);
        self.dirty = true;
    }

    /// Обновление базы из кэша браузеров — в фоне: чтение кэша и сведение занимают секунды.
    pub(super) fn start_update(&mut self) {
        self.start_update_with(None);
    }

    /// То же, но с markers.json трекера, сохранённым пользователем (он важнее кэша).
    pub(super) fn start_update_with(&mut self, tracker_file: Option<PathBuf>) {
        let base = self.data_path.clone().or_else(|| paths::find_data_file("markers_merged.csv"));
        let Some(base) = base else {
            self.dialog = Some(Dialog::UpdateDone { ok: false, lines: vec![t!("Нет исходной базы точек.", "No base markers file.").into()], details: vec![] });
            return;
        };
        let out = paths::app_dir().join("markers_merged.csv");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new().name("update".into()).spawn(move || {
            let r = match tracker_file {
                None => importer::update_from_browser_cache(&base, &out),
                Some(f) => importer::update_from_browser_cache_with_file(&base, &out, f),
            };
            let _ = tx.send(r);
        }).ok();
        self.dialog = Some(Dialog::Updating(rx, std::time::Instant::now()));
    }

    fn update_finished(&mut self, r: Result<importer::Report, String>) -> Dialog {
        match r {
            Err(e) => Dialog::UpdateDone { ok: false, lines: vec![e], details: vec![] },
            Ok(rep) => {
                let mut lines = vec![t!("Найдено в кэше:", "Found in the cache:").to_string()];
                for f in &rep.sources {
                    let when: chrono::DateTime<chrono::Local> = f.modified.into();
                    let n = rep.points.get(&f.source).map(|n| tf!(", точек {n}", ", {n} points")).unwrap_or_default();
                    lines.push(tf!("  • {} — {}, {}{n}", "  • {}: {}, {}{n}", f.source, f.browser, when.format("%Y-%m-%d %H:%M")));
                }
                // чего не хватает и что из-за этого не обновилось
                for (site, page, lost_ru, lost_en) in MAP_SITES {
                    if !rep.sources.iter().any(|f| f.source == site) {
                        lines.push(tf!("  • {site} — нет в кэше: {lost_ru} не обновлены. Откройте {page} и повторите",
                                       "  • {site}: not in the cache, so {lost_en} were not updated. Open {page} and try again"));
                    }
                }
                lines.push(tf!("Совпало с базой: {}, добавлено: {}, изменено записей: {}",
                               "Matched: {}, added: {}, changed records: {}", rep.matched, rep.added, rep.changed));
                lines.push(tf!("Точек в базе: {} → {}", "Markers in the database: {} → {}", rep.base_count, rep.total));
                if let Some(b) = &rep.backup {
                    lines.push(tf!("Резервная копия прежней базы: {}", "Backup of the previous database: {}", b.display()));
                }
                if rep.exploration_saved {
                    lines.push(t!("Таблица «Исследование города» обновлена.", "The city exploration table was updated.").into());
                }
                for e in &rep.errors {
                    lines.push(tf!("Ошибка: {e}", "Error: {e}"));
                }
                let report = paths::app_dir().join("merge_report.txt");
                lines.push(tf!("Полный отчёт: {}", "Full report (in Russian): {}", report.display()));
                let out = paths::app_dir().join("markers_merged.csv");
                self.open_data(&out);
                Dialog::UpdateDone { ok: true, lines, details: rep.lines }
            }
        }
    }

    pub(super) fn open_data(&mut self, p: &std::path::Path) {
        match markers::load_markers(p) {
            Ok((m, warn)) => {
                self.preview_marker = None;
                self.markers = m;
                self.data_path = Some(p.to_path_buf());
                self.data_file = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                self.cfg.data["data_file"] = json!(p.to_string_lossy());
                let _ = self.cfg.save();
                self.plan_sig = None;
                self.router.lock(None);
                self.target = None;
                self.carry_duplicates();
                self.dirty = true;
                let warn = if warn.is_empty() { String::new() } else { tf!(", предупреждений {}", ", warnings {}", warn.len()) };
                self.say(tf!("База точек: {}, точек {}{}", "Markers database: {}, {} markers{}", self.data_file, self.markers.len(), warn));
            }
            Err(e) => self.dialog = Some(Dialog::Info(t!("База точек", "Markers database").into(), tf!("Не удалось открыть {}:\n{e}", "Could not open {}:\n{e}", p.display()))),
        }
    }

    pub(super) fn import_file(&mut self, p: &std::path::Path) {
        match marks_import::parse_file(p) {
            Ok((entries, src)) => self.start_import(entries, format!("{}: {}", i18n::tr(&src), p.file_name().unwrap_or_default().to_string_lossy())),
            Err(e) => self.dialog = Some(Dialog::Info(t!("Перенос отметок", "Import progress").into(), tf!("Не удалось прочитать {}:\n{e}", "Could not read {}:\n{e}", p.display()))),
        }
    }

    fn start_import(&mut self, entries: Vec<marks_import::Entry>, src: String) {
        let res = marks_import::match_entries(&entries, &self.markers, &src);
        if res.matched.is_empty() {
            self.dialog = Some(Dialog::Info(t!("Перенос отметок", "Import progress").into(),
                tf!("{src}\nЗаписей: {}. Ни одна не нашлась в базе точек.", "{src}\nEntries: {}. None were found in the markers database.", entries.len())));
        } else {
            self.dialog = Some(Dialog::Import { total: entries.len(), res });
        }
    }

    // ------------------------------------------------------------ окна
    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(mut dlg) = self.dialog.take() else { return };
        let mut keep = true;
        let mut next: Option<Dialog> = None;
        let modal = egui::Modal::new(egui::Id::unique("dialog")).frame(theme::dialog_frame());
        let resp = modal.show(ctx, |ui| {
            ui.set_max_width(ctx.content_rect().width() - 66.0);
            let scroll = !matches!(dlg, Dialog::Targets(_) | Dialog::Progress);
            let step = std::mem::discriminant(&dlg);
            let mut content = |ui: &mut egui::Ui| match &mut dlg {
                Dialog::Targets(types) => self.target_settings(ui, types, &mut keep),
                Dialog::Info(title, text) => {
                    ui.set_max_width(ui.available_width().min(460.0));
                    theme::dialog_title(ui, icon::INFO, title, color::PLAYER);
                    ui.add(egui::Label::new(text.as_str()).wrap());
                    ui.add_space(space::SM);
                    if theme::button(ui, Kind::Secondary, t!("Закрыть", "Close"), None).clicked() {
                        keep = false;
                    }
                }
                Dialog::UpdateAsk => {
                    ui.set_max_width(ui.available_width().min(520.0));
                    theme::dialog_title(ui, icon::CLOUD_ARROW_DOWN, t!("Обновить точки из кэша браузеров?", "Update points from browser cache?"), color::ACTION_TEXT);
                    ui.add(egui::Label::new(t!(
                        "SvinoPonos ничего не скачивает. В кэше браузера программа читает данные трёх сайтов ниже. \
                         У остальных записей проверяет только адрес.",
                        "SvinoPonos downloads nothing. It reads cached data from the three sites below and checks only the URLs of other entries.")).wrap());
                    ui.add_space(space::XS);
                    // напоминание: каждый сайт даёт своё, одного трекера мало
                    ui.label(egui::RichText::new(t!(
                        "Откройте все три ссылки в Chrome, Edge, Яндекс Браузере, Opera, Brave, Vivaldi или Firefox.",
                        "Open all three links in Chrome, Edge, Yandex Browser, Opera, Brave, Vivaldi or Firefox."
                    )).strong());
                    site_links(ui);
                    ui.add_space(space::XS);
                    ui.add(egui::Label::new(theme::muted(t!(
                        "Дождитесь загрузки всех карт. Перед обновлением программа сохранит копию базы.",
                        "Wait for all maps to load. The app will back up the database before updating."))).wrap());
                    ui.add_space(space::SM);
                    ui.horizontal(|ui| {
                        if theme::button(ui, Kind::Primary, t!("Обновить", "Update"), None).clicked() {
                            keep = false;
                            self.start_update();
                            next = self.dialog.take();
                        }
                        if theme::button(ui, Kind::Ghost, t!("Отмена", "Cancel"), None).clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Updating(rx, started) => {
                    ui.set_width(ui.available_width().min(420.0));
                    theme::dialog_title(ui, icon::ARROWS_CLOCKWISE, t!("Обновление точек", "Updating points"), color::ACTION_TEXT);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(tf!("Читаю кэш браузеров и свожу базу… {:.0} с", "Reading browser caches and merging… {:.0} s",
                                     started.elapsed().as_secs_f64()));
                    });
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                    match rx.try_recv() {
                        Ok(r) => {
                            keep = false;
                            next = Some(self.update_finished(r));
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            keep = false;
                            next = Some(Dialog::UpdateDone { ok: false, lines: vec![t!("Обновление прервалось.", "The update was interrupted.").into()], details: vec![] });
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    }
                }
                Dialog::UpdateDone { ok, lines, details } => {
                    ui.set_max_width(ui.available_width().min(620.0));
                    let title = if *ok { t!("Обновление готово", "Update finished") } else { t!("Обновление не удалось", "Update failed") };
                    theme::dialog_title(ui, if *ok { icon::CHECK_CIRCLE } else { icon::WARNING }, title, if *ok { color::OK } else { color::BAD });
                    for l in lines {
                        ui.add(egui::Label::new(l.as_str()).wrap());
                    }
                    if !details.is_empty() && !i18n::is_en() {
                        egui::CollapsingHeader::new("Подробный отчёт").show(ui, |ui| {
                            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                                for l in details {
                                    ui.label(theme::muted(l.as_str()).size(font::SMALL));
                                }
                            });
                        });
                    }
                    ui.add_space(space::SM);
                    if theme::button(ui, Kind::Secondary, t!("Закрыть", "Close"), None).clicked() {
                        keep = false;
                    }
                }
                Dialog::Import { res, total } => {
                    ui.set_max_width(ui.available_width().min(480.0));
                    theme::dialog_title(ui, icon::UPLOAD_SIMPLE, t!("Перенос отметок", "Import progress"), color::ACTION_TEXT);
                    let prof = if self.profile.uid == LOCAL_UID { t!("без UID", "no UID").to_string() } else { format!("UID {}", self.profile.uid) };
                    ui.add(egui::Label::new(tf!(
                        "{}\n\nЗаписей: {total}\nНайдено в базе: {}  (взято {}, отложено {}, на проверке {})\nНе найдено: {}\n\n\
                         Перенести в профиль {prof}? Перед переносом сделаю копию журнала; уже взятые точки не изменятся.",
                        "{}\n\nEntries: {total}\nFound in the database: {}  (collected {}, postponed {}, under review {})\nNot found: {}\n\n\
                         Import into profile {prof}? Your progress is backed up first; markers already collected stay as they are.",
                        res.source, res.matched.len(), res.count("collected"), res.count("postponed"), res.count("review"), res.unmatched.len()
                    )).wrap());
                    ui.add_space(space::SM);
                    ui.horizontal(|ui| {
                        if theme::button(ui, Kind::Primary, t!("Перенести", "Import"), None).clicked() {
                            let changes: Vec<(i64, String)> = res.matched.iter().map(|(k, v)| (*k, v.clone())).collect();
                            match self.profile.apply_many(&changes, &res.source) {
                                Ok(n) => self.say(tf!("Перенесено отметок: {n}", "Entries imported: {n}")),
                                Err(e) => self.say(tf!("Перенос не удался: {e}", "Import failed: {e}")),
                            }
                            self.router.lock(None);
                            self.dirty = true;
                            keep = false;
                        }
                        if theme::button(ui, Kind::Ghost, t!("Отмена", "Cancel"), None).clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Paste(text) => {
                    ui.set_width(ui.available_width().min(480.0));
                    theme::dialog_title(ui, icon::CLIPBOARD_TEXT, t!("Номера взятых точек", "Collected marker numbers"), color::ACTION_TEXT);
                    ui.label(theme::muted(t!("Номера через пробел, запятую или с новой строки (можно #2401, id silverpalace.gg или вики)",
                                             "Numbers separated by spaces, commas or new lines (#2401, silverpalace.gg or wiki ids are fine)")));
                    egui::ScrollArea::vertical().id_salt("paste-numbers").max_height(180.0).show(ui, |ui| {
                        ui.add(egui::TextEdit::multiline(text).desired_rows(8).desired_width(f32::INFINITY));
                    });
                    ui.horizontal(|ui| {
                        let proceed = ui.add_enabled_ui(!text.trim().is_empty(), |ui| {
                            theme::button(ui, Kind::Primary, t!("Дальше", "Next"), None).clicked()
                        });
                        if proceed.inner {
                            let (entries, src) = marks_import::parse_text(text, "");
                            keep = false;
                            self.start_import(entries, i18n::tr(&src));
                            next = self.dialog.take();
                        }
                        if theme::button(ui, Kind::Ghost, t!("Отмена", "Cancel"), None).clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Restore(list) => {
                    ui.set_max_width(ui.available_width().min(480.0));
                    theme::dialog_title(ui, icon::CLOCK_COUNTER_CLOCKWISE, t!("Восстановить из копии", "Restore from backup"), color::ACTION_TEXT);
                    if list.is_empty() {
                        ui.label(theme::muted(t!("Копий журнала пока нет.", "This profile has no backups yet.")));
                    }
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for p in list.iter().rev() {
                            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                            if ui.button(&name).on_hover_text(t!("Текущий журнал сначала будет скопирован", "The current progress is backed up first")).clicked() {
                                match self.profile.restore(p) {
                                    Ok(()) => self.say(tf!("Журнал восстановлен из {name}", "Progress restored from {name}")),
                                    Err(e) => self.say(tf!("Не восстановлен: {e}", "Not restored: {e}")),
                                }
                                self.dirty = true;
                                keep = false;
                            }
                        }
                    });
                    if theme::button(ui, Kind::Ghost, t!("Закрыть", "Close"), None).clicked() {
                        keep = false;
                    }
                }
                Dialog::Progress => {
                    self.progress_view(ui, &mut keep);
                }
                Dialog::About => {
                    about_view(ui, &mut keep);
                }
            };
            if scroll {
                theme::dialog_scroll(ui, step, content);
            } else {
                content(ui);
            }
        });
        // пока идёт обновление, окно не закрывается (иначе база перезапишется без перезагрузки)
        if resp.should_close() && !matches!(dlg, Dialog::Updating(..)) {
            keep = false;
        }
        if let Some(n) = next {
            self.dialog = Some(n);
        } else if keep {
            self.dialog = Some(dlg);
        }
    }

    fn progress_view(&mut self, ui: &mut egui::Ui, keep: &mut bool) {
        let w = (ui.ctx().content_rect().width() - 66.0).min(1180.0);
        ui.set_width(w);
        ui.set_max_height(ui.ctx().content_rect().height() - 72.0);
        theme::dialog_title(ui, icon::CHART_BAR, t!("Прогресс исследования города", "City exploration progress"), color::ACTION_TEXT);
        let compact = w < 920.0;
        let help = if compact {
            t!("Раскройте район, чтобы увидеть взятые и доступные цели. Оранжевым выделены категории с неполной базой точек.",
               "Expand a district to see collected and total targets. Orange means some locations are missing from the database.")
        } else {
            t!("Взято по вашему журналу / всего заданий в игре. Оранжевым выделены категории с неполной базой точек.",
               "Collected in your log / total tasks in the game. Orange means some locations are missing from the database.")
        };
        ui.add(egui::Label::new(theme::muted(help)).wrap());
        ui.add_space(space::SM);
        let data = exploration::progress(&self.markers, |id| self.profile.status(id).to_string(), glossary::district_en);
        let cell = |ui: &mut egui::Ui, v: [i64; 3], pct: bool| {
            let [done, total, have] = v;
            if total == 0 {
                ui.label(RichText::new("—").color(color::TEXT_DISABLED));
                return;
            }
            let mut t = format!("{done} / {total}");
            if pct {
                t.push_str(&format!("  {}", theme::progress_percent(done as f32 / total as f32)));
            }
            let c = if done >= total { color::OK } else if have < total { color::WARN } else { color::TEXT };
            let r = ui.label(RichText::new(t).color(c).size(font::SMALL));
            if have < total && done < total {
                r.on_hover_text(tf!("В базе точек только {have} из {total}", "The database has only {have} of {total}"));
            }
        };
        // На узком экране показываем раскрывающиеся районы вместо горизонтальной прокрутки.
        let bars = w >= 1120.0;
        let mut city: Vec<(String, [i64; 3])> = data.values().next()
            .map(|row| row.iter().map(|(facet, _)| (facet.clone(), [0i64; 3])).collect())
            .unwrap_or_default();
        for row in data.values() {
            for ((_, sum), (_, value)) in city.iter_mut().zip(row) {
                for k in 0..3 {
                    sum[k] += value[k];
                }
            }
        }
        let sum = |values: &[(String, [i64; 3])]| values.iter().fold((0, 0), |a, (_, v)| (a.0 + v[0], a.1 + v[1]));
        let (done, total) = sum(&city);
        theme::card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            if ui.ctx().content_rect().height() < 860.0 {
                // низкое окно: строки плотнее, чтобы заголовок и кнопки не уходили за край
                ui.spacing_mut().interact_size.y = 20.0;
            }
            if compact {
                let height = (ui.ctx().content_rect().height() - 342.).max(120.);
                egui::ScrollArea::vertical().id_salt("district-list").max_height(height).auto_shrink([false, false]).show(ui, |ui| {
                    let mut district = |title: String, values: &[(String, [i64; 3])]| {
                        let (n, limit) = sum(values);
                        let pct = theme::progress_percent(n as f32 / limit.max(1) as f32);
                        egui::CollapsingHeader::new(format!("{title}   ·   {n}/{limit}   {pct}"))
                            .id_salt(title)
                            .wrap_mode(egui::TextWrapMode::Wrap)
                            .show(ui, |ui| {
                                for (facet, v) in values {
                                    if v[1] == 0 { continue; }
                                    ui.horizontal(|ui| {
                                        ui.label(theme::muted(exploration::facet_name(facet)).size(font::SMALL));
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| cell(ui, *v, false));
                                    });
                                }
                            });
                    };
                    district(t!("Весь город", "Whole city").into(), &city);
                    for d in exploration::districts_en() {
                        district(glossary::district_name(&d), &data[&d]);
                    }
                });
                return;
            }
            egui::ScrollArea::both().id_salt("district-progress")
                .max_height((ui.ctx().content_rect().height() - 282.).max(120.)).show(ui, |ui| {
                egui::Grid::new("progress").striped(true).spacing(vec2(10.0, 8.0)).min_col_width(52.0).show(ui, |ui| {
                    ui.label("");
                    for (f, _) in &city {
                        // длинные названия — в две строки, как в Python-окне
                        let name = exploration::facet_name(f).replacen(' ', "\n", 1);
                        ui.label(RichText::new(name).font(theme::semibold(font::SMALL)).color(color::TEXT_MUTED));
                    }
                    ui.label(RichText::new(t!("Итого", "Total")).font(theme::semibold(font::SMALL)).color(color::TEXT_MUTED));
                    ui.end_row();
                    for d in exploration::districts_en() {
                        let row = &data[&d];
                        ui.label(glossary::district_name(&d));
                        for (_, v) in row {
                            cell(ui, *v, false);
                        }
                        let (done, total) = sum(row);
                        cell(ui, [done, total, total], true);
                        if bars {
                            total_bar(ui, done, total);
                        }
                        ui.end_row();
                    }
                    ui.label(RichText::new(t!("Весь город", "Whole city")).font(theme::semibold(font::BODY)));
                    for (_, v) in &city {
                        cell(ui, *v, false);
                    }
                    cell(ui, [done, total, total], true);
                    if bars {
                        total_bar(ui, done, total);
                    }
                    ui.end_row();
                });
            });
        });
        ui.add_space(space::SM);
        ui.horizontal_wrapped(|ui| {
            let pct = if total > 0 { 100.0 * done as f64 / total as f64 } else { 0.0 };
            ui.label(RichText::new(tf!("Весь город: {done} из {total} ({pct:.1}%)", "Whole city: {done} of {total} ({pct:.1}%)")).font(theme::semibold(16.0)).color(color::ACTION));
            if w < 640.0 { ui.end_row(); }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::button(ui, Kind::Secondary, t!("Закрыть", "Close"), None).clicked() {
                    *keep = false;
                }
                if theme::button(ui, Kind::Primary, t!("Эффективный способ", "Most efficient route"), Some(ui.available_width().min(220.0))).clicked() {
                    self.set_nav("preset", json!(crate::config::EFFICIENT));
                    self.tab = super::Tab::Map;
                    *keep = false;
                }
            });
        });
    }
}

/// Полоска «сколько собрано» в конце строки таблицы прогресса.
fn total_bar(ui: &mut egui::Ui, done: i64, total: i64) {
    let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
    ui.scope(|ui| {
        ui.set_width(130.0);
        theme::progress_bar(ui, frac, theme::progress_color(frac), 6.0);
    });
}

fn open_folder(p: &std::path::Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(p).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(p).spawn();
}

/// Страница исходного кода программы (публичный репозиторий).
const SOURCE_URL: &str = "https://github.com/gtkdmg/svinoponos";

/// «О программе»: бесплатная, открытый код, что читает и чего не делает, откуда точки, где данные.
fn about_view(ui: &mut egui::Ui, keep: &mut bool) {
    ui.set_max_width(ui.available_width().min(560.0));
    theme::dialog_title(ui, icon::INFO, &format!("SvinoPonos {}", env!("CARGO_PKG_VERSION")), color::ACTION_TEXT);
    ui.add(egui::Label::new(t!(
        "Бесплатный навигатор по точкам Silver Palace с открытым исходным кодом. Программа распространяется по лицензии MIT: \
         её можно бесплатно использовать, изменять и распространять. Ничего не продаётся, рекламы и сбора данных нет.",
        "A free, open-source navigator for Silver Palace markers. It is distributed under the MIT license: you may use, \
         change and share it for free. Nothing is sold, there are no ads and no data collection.")).wrap());
    ui.add_space(space::XS);
    ui.horizontal_wrapped(|ui| {
        ui.label(t!("Исходный код:", "Source code:"));
        crate::ui::link(ui, "github.com/gtkdmg/svinoponos", SOURCE_URL);
    });
    ui.add_space(space::SM);
    ui.label(RichText::new(t!("Что программа делает и чего не делает", "What the app does and does not do")).strong());
    for (ru, en) in [
        ("Смотрит только на изображение экрана: мини-карту, UID и уведомления о наградах.",
         "Looks only at the screen image: the minimap, the UID and reward notifications."),
        ("Не читает и не меняет память игры, не отправляет в игру нажатия и команды, не сохраняет кадры.",
         "Does not read or change game memory, sends no keys or commands to the game, and saves no frames."),
        ("Сама в интернет не ходит. Исключение — проверка обновлений на GitHub, и только если вы её разрешили.",
         "Never goes online by itself. The only exception is the GitHub update check, and only if you allowed it."),
        ("Обновляет точки по вашей команде из кэша браузера, только со страниц трёх сайтов карт. Содержимое остального кэша не читается.",
         "Updates markers on your command from the browser cache, only from the pages of three map sites. The contents of the rest of the cache are not read."),
    ] {
        ui.add(egui::Label::new(theme::muted(tf!("• {ru}", "• {en}"))).wrap());
    }
    ui.add_space(space::SM);
    ui.label(RichText::new(t!("Откуда точки", "Where the markers come from")).strong());
    site_links(ui);
    ui.add(egui::Label::new(theme::muted(t!(
        "Спасибо авторам этих сайтов. Раньше точки брались и с silverpalace.gg: уже взятые оттуда данные остаются в базе.",
        "Thanks to the authors of these sites. Markers used to come from silverpalace.gg too; the data already taken from it stays in the database."))).wrap());
    ui.add_space(space::SM);
    ui.add(egui::Label::new(theme::muted(tf!("Данные: {}\nПрофили: {}", "Data: {}\nProfiles: {}",
                                             paths::app_dir().display(), paths::profiles_dir().display())).size(font::SMALL)).wrap());
    ui.add(egui::Label::new(theme::muted(t!(
        "Программа не связана с разработчиками игры. Silver Palace и игровые материалы принадлежат их правообладателям. \
         Лицензии сторонних компонентов — в THIRD-PARTY-NOTICES.txt в архиве релиза.",
        "The app is not affiliated with the game's developers. Silver Palace and game materials belong to their owners. \
         Third-party licenses are in THIRD-PARTY-NOTICES.txt in the release archive.")).size(font::SMALL)).wrap());
    ui.add_space(space::SM);
    if theme::button(ui, Kind::Primary, t!("Закрыть", "Close"), None).clicked() {
        *keep = false;
    }
}
