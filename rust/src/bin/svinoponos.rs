//! SvinoPonos (Rust): главное окно.
//!   svinoponos                       — обычный запуск
//!   svinoponos --screenshot out.png  — снимок окна в файл и выход (проверка вида)
//!   --size 1600x900                  — размер окна
//!   --pose x,y,heading               — показать игрока (для снимка)
//!   --home папка                     — папка данных (как SVINOPONOS_HOME; для перезапуска от администратора)
//!   --start                          — сразу включить чтение экрана
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::PathBuf;

use svinoponos::ui::app::{App, Options};
use svinoponos::winapi;

fn arg(name: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == name).and_then(|i| a.get(i + 1).cloned())
}

/// Перед переносом данных из прежней папки — спросить (окно до главного окна программы).
/// `missing` — папка, где программа работала в последний раз, но данных там уже нет.
fn ask_migration(from: &std::path::Path, to: &std::path::Path, missing: Option<&std::path::Path>) -> bool {
    let ru = svinoponos::i18n::resolve("auto") != "en"; // config.json ещё не прочитан: язык системы
    let (title, text) = match (ru, missing) {
        (true, Some(m)) => ("SvinoPonos — перенос данных",
            format!("Данные из папки, где программа работала в последний раз, не найдены:\n{}\n\n\
                     Есть более старые данные SvinoPonos (настройки, журналы «взято», база точек):\n{}\n\n\
                     «Да» — скопировать эти старые данные в папку рядом с программой:\n{}\n\
                     «Нет» — ничего не переносить и начать с чистыми настройками.",
                    m.display(), from.display(), to.display())),
        (false, Some(m)) => ("SvinoPonos: move data",
            format!("The data from the folder the app last used was not found:\n{}\n\n\
                     Older SvinoPonos data was found (settings, collected progress, markers database):\n{}\n\n\
                     “Yes” copies this older data to the folder next to the program:\n{}\n\
                     “No” moves nothing and starts with clean settings.",
                    m.display(), from.display(), to.display())),
        (true, None) => ("SvinoPonos — перенос данных",
            format!("Найдены ваши прежние данные SvinoPonos (настройки, журналы «взято», база точек):\n{}\n\n\
                     Скопировать их в папку рядом с программой?\n{}\n\n\
                     Прежняя папка останется как есть. «Нет» — начать с чистыми настройками.", from.display(), to.display())),
        (false, None) => ("SvinoPonos: move data",
            format!("Your previous SvinoPonos data was found (settings, collected progress, markers database):\n{}\n\n\
                     Copy it to the folder next to the program?\n{}\n\n\
                     The previous folder stays as it is. “No” starts with clean settings.", from.display(), to.display())),
    };
    rfd::MessageDialog::new()
        .set_title(title)
        .set_description(text)
        .set_buttons(rfd::MessageButtons::YesNo)
        .set_level(if missing.is_some() { rfd::MessageLevel::Warning } else { rfd::MessageLevel::Info })
        .show()
        == rfd::MessageDialogResult::Yes
}

/// Одна копия программы: две копии писали бы один журнал «взято» и затирали отметки друг друга
/// (сохраняет та, что последней), а горячие клавиши срабатывали бы в обеих. Ждём до 10 с: после
/// обновления новая версия запускается, пока старая ещё закрывается. Не дождались — спрашиваем,
/// а не запрещаем: прежняя копия могла зависнуть при закрытии (окна уже нет), или это вторая
/// копия программы в другой папке со своими данными. true — запускаемся.
fn single_instance() -> bool {
    const NAME: &str = "Local\\SvinoPonos-single-instance";
    for _ in 0..40 {
        if winapi::acquire_single_instance(NAME) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let ru = svinoponos::i18n::resolve("auto") != "en";
    let (title, text) = if ru {
        ("SvinoPonos уже запущен",
         "SvinoPonos, похоже, уже открыт (окно может быть свёрнуто).\n\n\
          Две копии с одними и теми же данными затирают отметки «взято» друг друга.\n\n\
          Всё равно запустить ещё одну? Выберите «Да», если прежнее окно уже закрыто, а программа \
          всё ещё висит в диспетчере задач, или если это копия программы в другой папке.")
    } else {
        ("SvinoPonos is already running",
         "SvinoPonos seems to be open already (its window may be minimised).\n\n\
          Two copies using the same data overwrite each other's collected marks.\n\n\
          Start another one anyway? Choose “Yes” if the previous window is already closed but the app \
          is still listed in Task Manager, or if this is a copy of the app in another folder.")
    };
    rfd::MessageDialog::new()
        .set_title(title)
        .set_description(text)
        .set_buttons(rfd::MessageButtons::YesNo)
        .set_level(rfd::MessageLevel::Warning)
        .show()
        == rfd::MessageDialogResult::Yes
}

fn main() -> eframe::Result {
    if let Some(h) = arg("--home") {
        // SAFETY: первая строка main, других потоков ещё нет
        unsafe { std::env::set_var("SVINOPONOS_HOME", h) };
    }
    // снимок окна для проверки вида — без вопросов
    if arg("--screenshot").is_none() {
        if !single_instance() {
            return Ok(());
        }
        svinoponos::paths::set_migration_prompt(ask_migration);
    }
    winapi::set_dpi_awareness();
    // Не создаём пустой config.json после сбоя переноса. При следующем запуске
    // пользователь сможет повторить копирование из прежней папки.
    if let Some(m) = svinoponos::paths::migration().filter(|m| m.incomplete) {
        if arg("--screenshot").is_none() {
            let text = if svinoponos::i18n::resolve("auto") == "en" {
                "Could not finish copying your data. Your original files are safe. Check free space and permissions, then restart to retry."
            } else {
                "Не удалось перенести все данные. Исходные файлы сохранены. Проверьте свободное место и права доступа, затем запустите программу снова."
            };
            rfd::MessageDialog::new()
                .set_title("SvinoPonos")
                .set_description(format!("{text}\n\n{} → {}\n{}", m.from.display(), m.to.display(), m.errors[0]))
                .set_level(rfd::MessageLevel::Error)
                .show();
        }
        return Ok(());
    }
    // «ниже обычного» (BELOW_NORMAL_PRIORITY_CLASS): игра на переднем плане важнее; окну хватает
    // простаивающих ядер, а потоки чтения экрана и так понижены относительно класса процесса
    winapi::lower_process_priority();
    let (w, h) = arg("--size")
        .and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))))
        .unwrap_or((1480.0f32, 900.0f32));
    let opts = Options {
        screenshot: arg("--screenshot").map(PathBuf::from),
        tab: arg("--tab"),
        start: std::env::args().any(|a| a == "--start"),
        calib_image: arg("--calib-image").map(PathBuf::from),
        overlay_preview: std::env::args().any(|a| a == "--overlay-preview"),
        demo_pose: arg("--pose").and_then(|s| {
            let v: Vec<f64> = s.split(',').filter_map(|x| x.parse().ok()).collect();
            (v.len() == 3).then(|| (v[0], v[1], v[2]))
        }),
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(concat!("SvinoPonos ", env!("CARGO_PKG_VERSION")))
        .with_inner_size([w, h])
        .with_min_inner_size([400.0, 540.0])
        .with_transparent(true); // нужно для прозрачных окон-наложений (контекст общий)
    // значок окна и панели задач (без него Windows показывает пустой значок)
    if let Some(icon) = svinoponos::ui::logo::icon_data() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }
    let native = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native("SvinoPonos", native, Box::new(move |cc| Ok(Box::new(App::new(cc, opts)))))
}
