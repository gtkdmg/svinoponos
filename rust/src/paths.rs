//! Где лежат данные приложения и файлы рядом с программой.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const APP_FOLDER: &str = "SvinoPonos";

/// Старые файлы могли быть сохранены редактором Windows в UTF-8 с BOM.
pub(crate) fn parse_json(bytes: &[u8]) -> serde_json::Result<serde_json::Value> {
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
}

fn root() -> PathBuf {
    let home = || std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| home().join("AppData").join("Local"))
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local").join("share"))
    }
}

/// Надёжная запись файла: во временный рядом, дождаться, пока он ляжет на диск, и только потом
/// подменить им прежний. Сбой программы или отключение питания оставляют либо прежний файл, либо
/// новый целиком — но не пустой и не обрезанный (без sync_all после отключения питания на месте
/// файла мог оказаться пустой).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

/// Имя для новой резервной копии: `path`, а если такой файл или папка уже есть (две копии за одну
/// секунду) — `имя_2.расширение`, `имя_3…`, чтобы вторая копия не затёрла первую. «_» идёт после
/// «.» при сортировке по имени, так что копия `_2` и считается более новой (список копий профиля).
pub fn unique_path(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // «map.bak-20261222-101010» — без расширения: номер в конец; «a.bak-…csv» — перед расширением
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.contains('-') => (s.to_string(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    (2..)
        .map(|i| path.with_file_name(format!("{stem}_{i}{ext}")))
        .find(|p| !p.exists())
        .unwrap_or(path)
}

/// Папка с данными рядом с программой («переносная» версия).
pub const DATA_FOLDER: &str = "data";
/// Записка в старой папке после переезда данных.
pub const MOVED_NOTE: &str = "ПЕРЕЕХАЛО.txt";

/// Прежнее место данных: %LOCALAPPDATA%\SvinoPonos на Windows, ~/.local/share/SvinoPonos в остальных ОС.
pub fn legacy_dir() -> PathBuf {
    root().join(APP_FOLDER)
}

fn env_home() -> Option<PathBuf> {
    std::env::var_os("SVINOPONOS_HOME").filter(|p| !p.is_empty()).map(PathBuf::from)
}

/// Можно ли писать в папку: проверяем настоящей пробной записью (атрибутам на Windows верить нельзя).
/// Если папки не было и писать нельзя, за собой ничего не оставляем.
pub fn is_writable_dir(d: &Path) -> bool {
    use std::io::Write;
    let existed = d.is_dir();
    if std::fs::create_dir_all(d).is_err() {
        return false;
    }
    let probe = d.join(format!(".svinoponos-probe-{}.tmp", std::process::id()));
    let ok = std::fs::File::create(&probe).and_then(|mut f| f.write_all(b"ok")).is_ok();
    let _ = std::fs::remove_file(&probe);
    if !ok && !existed {
        let _ = std::fs::remove_dir(d);
    }
    ok
}

/// Откуда данные: SVINOPONOS_HOME главнее всего, затем data рядом с exe (если туда можно писать),
/// иначе прежняя папка (распаковали в Program Files и т. п.). Второе значение — выбрана ли data рядом с exe.
pub fn select_app_dir(home: Option<PathBuf>, prog: &Path, legacy: &Path) -> (PathBuf, bool) {
    if let Some(h) = home {
        return (h, false);
    }
    let near = prog.join(DATA_FOLDER);
    if is_writable_dir(&near) {
        (near, true)
    } else {
        (legacy.to_path_buf(), false)
    }
}

/// Итог переезда данных из прежней папки в data рядом с программой.
#[derive(Debug, Clone, Default)]
pub struct Migration {
    pub from: PathBuf,
    pub to: PathBuf,
    /// сколько файлов скопировано
    pub copied: usize,
    /// Если перенос прервался, нельзя запускаться с пустым журналом вместо старого.
    pub incomplete: bool,
    /// Неудачная запись самой записки не мешает работе с уже перенесёнными данными.
    pub errors: Vec<String>,
}

struct Choice {
    dir: PathBuf,
    portable: bool,
    migration: Option<Migration>,
}

static CHOICE: OnceLock<Choice> = OnceLock::new();

/// Вопрос «перенести данные из … в …?» (окно задаёт главная программа). Без него — переносим молча.
/// `missing` — папка из записки ПЕРЕЕХАЛО.txt, в которой данных не оказалось (тогда `from` — прежняя папка).
pub type MigrationPrompt = fn(from: &Path, to: &Path, missing: Option<&Path>) -> bool;
static PROMPT: OnceLock<MigrationPrompt> = OnceLock::new();

/// Спрашивать пользователя перед переносом данных. Вызывать до первого обращения к app_dir().
pub fn set_migration_prompt(f: MigrationPrompt) {
    let _ = PROMPT.set(f);
}

/// Выбор папки без SVINOPONOS_HOME — один раз за запуск; заодно переезд из прежней папки.
fn choice() -> &'static Choice {
    CHOICE.get_or_init(|| choose_dir(&program_dir(), &legacy_dir(), PROMPT.get().copied()))
}

/// Папка данных для программы из `prog` и переезд в неё из прежней папки `legacy`.
/// exe из папки сборки Cargo (тесты, build-скрипты, cargo run) данные не переносит и записку
/// ПЕРЕЕХАЛО.txt не трогает: иначе следующая распакованная копия пойдёт за данными в кэш сборки.
fn choose_dir(prog: &Path, legacy: &Path, prompt: Option<MigrationPrompt>) -> Choice {
    let (dir, portable) = select_app_dir(None, prog, legacy);
    let migration = if portable && !in_cargo_target(prog) {
        migration_source(legacy, &dir)
            .filter(|s| prompt.is_none_or(|ask| ask(&s.from, &dir, s.missing.as_deref())))
            .map(|s| migrate_from(&s.from, legacy, &dir))
    } else {
        None
    };
    Choice { dir, portable, migration }
}

/// Лежит ли папка внутри папки сборки Cargo (target, в том числе свой CARGO_TARGET_DIR): Cargo кладёт
/// в её корень CACHEDIR.TAG со своей подписью. Так распознаются и target\release, и deps с тестами,
/// и OUT_DIR build-скриптов (target\release\build\<пакет>-<хэш>\out).
pub fn in_cargo_target(dir: &Path) -> bool {
    dir.ancestors().any(|a| {
        std::fs::read_to_string(a.join("CACHEDIR.TAG"))
            .is_ok_and(|t| t.starts_with("Signature: 8a477f597d28d172789f06886806bc55") && t.to_lowercase().contains("cargo"))
    })
}

/// Папка, на которую указывает записка ПЕРЕЕХАЛО.txt в прежней папке (вторая строка записки).
pub fn moved_target(legacy: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(legacy.join(MOVED_NOTE)).ok()?;
    let line = text.lines().nth(1)?.trim();
    (!line.is_empty()).then(|| PathBuf::from(line))
}

/// Откуда переносить данные.
#[derive(Debug, Clone, PartialEq)]
pub struct MigrationSource {
    pub from: PathBuf,
    /// папка из записки ПЕРЕЕХАЛО.txt, где данных уже нет (тогда `from` — прежняя папка)
    pub missing: Option<PathBuf>,
}

/// Откуда переносить данные в новую папку `new` (в ней ещё нет config.json):
/// из папки data, где программа работала в последний раз (её адрес — в записке ПЕРЕЕХАЛО.txt
/// в прежней папке), а если там данных нет — из самой прежней папки, с пометкой `missing`,
/// чтобы пользователь знал, что берутся более старые данные. None — переносить нечего.
pub fn migration_source(legacy: &Path, new: &Path) -> Option<MigrationSource> {
    if new.join("config.json").is_file() {
        return None;
    }
    let mut missing = None;
    if let Some(last) = moved_target(legacy) {
        if same_dir(&last, new) {
            return None; // переезд сюда уже был
        }
        if !new.starts_with(&last) && !last.starts_with(new) {
            if last.join("config.json").is_file() {
                return Some(MigrationSource { from: last, missing: None });
            }
            missing = Some(last);
        }
    }
    let ok = legacy != new && !new.starts_with(legacy) && !legacy.starts_with(new) && legacy.is_dir()
        && std::fs::read_dir(legacy).ok()?.filter_map(Result::ok).any(|e| e.file_name() != MOVED_NOTE);
    ok.then(|| MigrationSource { from: legacy.to_path_buf(), missing })
}

/// Скопировать данные из `src` в `new` (без перезаписи) и записать в прежнюю папку `legacy`
/// записку с новым адресом: по ней следующая распакованная копия найдёт самые свежие данные.
pub fn migrate_from(src: &Path, legacy: &Path, new: &Path) -> Migration {
    let mut m = Migration { from: src.to_path_buf(), to: new.to_path_buf(), ..Migration::default() };
    // config.json служит признаком завершённого переноса. Публикуем его последним,
    // чтобы после сбоя можно было повторить перенос из той же папки.
    copy_tree(src, new, true, &mut m);
    if m.errors.is_empty() {
        match copy_config(src, new) {
            Ok(true) => m.copied += 1,
            Ok(false) => {}
            Err(e) => m.errors.push(format!("{}: {e}", src.join("config.json").display())),
        }
    }
    m.incomplete = !m.errors.is_empty();
    if !m.incomplete {
        write_moved_note(legacy, new, &mut m);
    }
    m
}

fn write_moved_note(legacy: &Path, new: &Path, m: &mut Migration) {
    let target = new.to_string_lossy().to_string();
    let text = format!(
        "Данные SvinoPonos переехали в папку рядом с программой:\r\n{target}\r\n\r\n\
         SvinoPonos data has moved next to the program:\r\n{target}\r\n\r\n\
         Эту папку можно удалить, если новая версия работает. / You can delete this folder once the new version works.\r\n"
    );
    let note = legacy.join(MOVED_NOTE);
    if let Err(e) = std::fs::create_dir_all(legacy).and_then(|_| write_atomic(&note, text.as_bytes())) {
        m.errors.push(format!("{}: {e}", note.display()));
    }
}

/// Папка данных: SVINOPONOS_HOME (тесты, своя папка), иначе data рядом с программой,
/// иначе %LOCALAPPDATA%\SvinoPonos (~/.local/share/SvinoPonos в остальных ОС).
pub fn app_dir() -> PathBuf {
    let base = env_home().unwrap_or_else(|| choice().dir.clone());
    let _ = std::fs::create_dir_all(&base);
    base
}

/// Данные лежат в data рядом с программой (а не в LocalAppData и не в SVINOPONOS_HOME).
pub fn is_portable() -> bool {
    env_home().is_none() && choice().portable
}

/// Переезд данных при этом запуске, если он был (для уведомления в интерфейсе).
pub fn migration() -> Option<&'static Migration> {
    if env_home().is_some() {
        return None;
    }
    choice().migration.as_ref()
}

/// Переезд из прежней папки: если в новой ещё нет config.json, а в старой что-то есть, копируем всё
/// (не перезаписывая), старую не удаляем, кладём в неё ПЕРЕЕХАЛО.txt с новым адресом.
/// Если записка уже указывает на эту же новую папку — переезд уже был, ничего не делаем.
pub fn migrate_legacy(old: &Path, new: &Path) -> Option<Migration> {
    if old == new || new.starts_with(old) || old.starts_with(new) || !old.is_dir() || new.join("config.json").is_file() {
        return None;
    }
    if moved_target(old).is_some_and(|t| same_dir(&t, new)) {
        return None;
    }
    let has_data = std::fs::read_dir(old).ok()?.filter_map(Result::ok).any(|e| e.file_name() != MOVED_NOTE);
    has_data.then(|| migrate_from(old, old, new))
}

/// В перенесённом config.json путь к базе точек мог указывать в старую папку — переводим в новую,
/// иначе программа так и читала бы старую базу.
fn copy_config(old: &Path, new: &Path) -> std::io::Result<bool> {
    let src = old.join("config.json");
    let dst = new.join("config.json");
    if !src.try_exists()? || dst.is_file() {
        return Ok(false);
    }
    let mut bytes = std::fs::read(src)?;
    if let Ok(mut v) = parse_json(&bytes)
        && let Some(file) = v["data_file"].as_str()
        && let Ok(rel) = Path::new(file).strip_prefix(old)
    {
        v["data_file"] = serde_json::Value::String(new.join(rel).to_string_lossy().to_string());
        bytes = serde_json::to_vec_pretty(&v).map_err(std::io::Error::other)?;
    }
    write_atomic(&dst, &bytes)?;
    Ok(true)
}

/// Оборванная копия профиля или карты не должна при повторе считаться готовой.
fn copy_complete(src: &Path, dst: &Path) -> std::io::Result<()> {
    let mut input = std::fs::File::open(src)?;
    let tmp = unique_path(dst.with_added_extension("copying"));
    let mut output = std::fs::File::create_new(&tmp)?;
    let result = std::io::copy(&mut input, &mut output).and_then(|_| output.sync_all());
    drop(output);
    result.and_then(|_| std::fs::rename(&tmp, dst)).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Рекурсивное копирование без перезаписи; ошибки складываются в m.errors.
fn copy_tree(src: &Path, dst: &Path, top: bool, m: &mut Migration) {
    if let Err(e) = std::fs::create_dir_all(dst) {
        m.errors.push(format!("{}: {e}", dst.display()));
        return;
    }
    let rd = match std::fs::read_dir(src) {
        Ok(rd) => rd,
        Err(e) => {
            m.errors.push(format!("{}: {e}", src.display()));
            return;
        }
    };
    for entry in rd {
        let e = match entry {
            Ok(e) => e,
            Err(e) => {
                m.errors.push(format!("{}: {e}", src.display()));
                continue;
            }
        };
        let name = e.file_name();
        if top && (name == MOVED_NOTE || name == "config.json" || cfg!(windows) && name.eq_ignore_ascii_case("config.json")) {
            continue;
        }
        let (from, to) = (e.path(), dst.join(&name));
        match e.file_type() {
            Ok(t) if t.is_dir() => copy_tree(&from, &to, false, m),
            Ok(t) if t.is_file() => {
                if to.is_file() {
                    continue;
                }
                match copy_complete(&from, &to) {
                    Ok(()) => m.copied += 1,
                    Err(e) => m.errors.push(format!("{}: {e}", from.display())),
                }
            }
            Err(e) => m.errors.push(format!("{}: {e}", from.display())),
            Ok(_) => {} // ссылки и прочее не переносим
        }
    }
}

pub fn profiles_dir() -> PathBuf {
    let p = app_dir().join("profiles");
    let _ = std::fs::create_dir_all(&p);
    p
}

/// Папка с exe.
pub fn program_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."))
}

/// Одна и та же папка, даже если записана по-разному (регистр на Windows, «..», ссылки).
fn same_dir(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

/// Список папок без повторов, порядок сохраняется.
fn dedup_dirs(dirs: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = vec![];
    for d in dirs {
        if !out.iter().any(|o| same_dir(o, &d)) {
            out.push(d);
        }
    }
    out
}

/// Где искать файлы данных, по порядку: папка данных (обновлённая база), папка программы и data рядом
/// с ней, текущая папка и её data. После отказа от переноса прежнюю папку
/// не ищем: при обновлении карты программа сдвигает точки в найденном CSV.
pub fn data_search_dirs() -> Vec<PathBuf> {
    if env_home().is_some() {
        return vec![app_dir()];
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let prog = program_dir();
    dedup_dirs([app_dir(), prog.clone(), prog.join(DATA_FOLDER), cwd.clone(), cwd.join(DATA_FOLDER)])
}

/// Ищет файл в папках data_search_dirs.
pub fn find_data_file(name: &str) -> Option<PathBuf> {
    data_search_dirs().into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

pub fn map_tiles_write_dir() -> PathBuf {
    app_dir().join("map")
}

fn count_tiles(d: &Path) -> usize {
    let Ok(rd) = std::fs::read_dir(d) else { return 0 };
    rd.filter_map(Result::ok)
        .filter(|e| crate::maplayout::parse_tile_name(&e.file_name().to_string_lossy().to_lowercase()).is_some())
        .count()
}

/// Откуда читать карту: скачанная версия, если в ней не меньше тайлов, чем во встроенной
/// (карта может только расти), иначе data/map рядом с программой.
pub fn map_tiles_dir() -> PathBuf {
    let mine = map_tiles_write_dir();
    if env_home().is_some() || count_tiles(&mine) >= BUNDLED_TILES.len() {
        return mine;
    }
    let near = program_dir().join(DATA_FOLDER).join("map");
    if near != mine && count_tiles(&near) >= BUNDLED_TILES.len() {
        return near;
    }
    if let Ok(cwd) = std::env::current_dir() {
        let map = cwd.join(DATA_FOLDER).join("map");
        if map != mine && count_tiles(&map) >= BUNDLED_TILES.len() {
            return map;
        }
    }
    mine
}

// ------------------------------------------------------------ встроенные данные
/// База точек, вшитая в exe: на новом компьютере программа сразу с точками (свежая база из
/// «Обновить точки» или рядом с программой — главнее).
pub const BUNDLED_MARKERS: &[u8] = include_bytes!("../data/bundled/markers_merged.csv");

/// Тайлы карты города, вшитые в exe (нужны и для вида карты, и для позиции по мини-карте).
pub const BUNDLED_TILES: &[(&str, &[u8])] = &[
    ("0_0.webp", include_bytes!("../data/bundled/map/0_0.webp")),
    ("0_1.webp", include_bytes!("../data/bundled/map/0_1.webp")),
    ("0_2.webp", include_bytes!("../data/bundled/map/0_2.webp")),
    ("0_3.webp", include_bytes!("../data/bundled/map/0_3.webp")),
    ("1_0.webp", include_bytes!("../data/bundled/map/1_0.webp")),
    ("1_1.webp", include_bytes!("../data/bundled/map/1_1.webp")),
    ("1_2.webp", include_bytes!("../data/bundled/map/1_2.webp")),
    ("1_3.webp", include_bytes!("../data/bundled/map/1_3.webp")),
    ("2_0.webp", include_bytes!("../data/bundled/map/2_0.webp")),
    ("2_1.webp", include_bytes!("../data/bundled/map/2_1.webp")),
    ("2_2.webp", include_bytes!("../data/bundled/map/2_2.webp")),
    ("2_3.webp", include_bytes!("../data/bundled/map/2_3.webp")),
    ("3_0.webp", include_bytes!("../data/bundled/map/3_0.webp")),
    ("3_1.webp", include_bytes!("../data/bundled/map/3_1.webp")),
    ("3_2.webp", include_bytes!("../data/bundled/map/3_2.webp")),
    ("3_3.webp", include_bytes!("../data/bundled/map/3_3.webp")),
    ("4_0.webp", include_bytes!("../data/bundled/map/4_0.webp")),
    ("4_1.webp", include_bytes!("../data/bundled/map/4_1.webp")),
    ("4_2.webp", include_bytes!("../data/bundled/map/4_2.webp")),
    ("4_3.webp", include_bytes!("../data/bundled/map/4_3.webp")),
    ("5_0.webp", include_bytes!("../data/bundled/map/5_0.webp")),
    ("5_1.webp", include_bytes!("../data/bundled/map/5_1.webp")),
    ("5_2.webp", include_bytes!("../data/bundled/map/5_2.webp")),
    ("5_3.webp", include_bytes!("../data/bundled/map/5_3.webp")),
];

/// Первый запуск на новом компьютере: если базы точек или карты нигде нет, кладём встроенные
/// в папку приложения. Уже лежащие файлы не трогаем. Возвращает, что пришлось распаковать.
pub fn ensure_bundled_data() -> Vec<&'static str> {
    let mut done = vec![];
    if find_data_file("markers_merged.csv").is_none() && find_data_file("markers_cleaned.csv").is_none() {
        if write_atomic(&app_dir().join("markers_merged.csv"), BUNDLED_MARKERS).is_ok() {
            done.push("markers_merged.csv");
        }
    }
    if count_tiles(&map_tiles_dir()) < BUNDLED_TILES.len() {
        let dir = map_tiles_write_dir();
        if std::fs::create_dir_all(&dir).is_ok() {
            let mut ok = true;
            for (name, bytes) in BUNDLED_TILES {
                let p = dir.join(name);
                if !p.is_file() {
                    ok &= write_atomic(&p, bytes).is_ok();
                }
            }
            if ok {
                done.push("map");
            }
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_variable_wins() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let (d, portable) = select_app_dir(Some(home.clone()), &t.path().join("prog"), &t.path().join("legacy"));
        assert_eq!(d, home);
        assert!(!portable);
        // с SVINOPONOS_HOME data рядом с программой даже не создаётся
        assert!(!t.path().join("prog").join(DATA_FOLDER).exists());
    }

    #[test]
    fn data_next_to_program_when_writable() {
        let t = tempfile::tempdir().unwrap();
        let prog = t.path().join("prog");
        std::fs::create_dir_all(&prog).unwrap();
        let (d, portable) = select_app_dir(None, &prog, &t.path().join("legacy"));
        assert_eq!(d, prog.join(DATA_FOLDER));
        assert!(portable && d.is_dir());
        // пробный файл за собой убран
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
    }

    #[test]
    fn falls_back_to_legacy_when_not_writable() {
        let t = tempfile::tempdir().unwrap();
        // «папка программы» — это файл: data внутри неё не создать
        let prog = t.path().join("prog");
        std::fs::write(&prog, b"x").unwrap();
        let legacy = t.path().join("legacy");
        assert_eq!(select_app_dir(None, &prog, &legacy), (legacy, false));
        assert!(!is_writable_dir(&prog.join(DATA_FOLDER)));
    }

    #[cfg(unix)]
    #[test]
    fn read_only_folder_is_not_writable() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let ro = t.path().join("ro");
        std::fs::create_dir_all(&ro).unwrap();
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
        // под root права не мешают записи — тогда проверять нечего
        let root_user = std::fs::write(ro.join("x"), b"x").is_ok();
        if !root_user {
            assert!(!is_writable_dir(&ro.join(DATA_FOLDER)));
            assert!(!ro.join(DATA_FOLDER).exists());
        }
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn put(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn migration_copies_without_overwriting() {
        let t = tempfile::tempdir().unwrap();
        let (old, new) = (t.path().join("old"), t.path().join("prog").join(DATA_FOLDER));
        let old_csv = old.join("markers_merged.csv");
        put(&old.join("config.json"), &format!("{{\"data_file\": {:?}, \"language\": \"en\"}}", old_csv.to_string_lossy()));
        put(&old_csv, "old base");
        put(&old.join("profiles").join("1234567890.json"), "{}");
        put(&old.join("profiles").join("backups").join("b.json"), "{}");
        put(&old.join("map").join("0_0.webp"), "old tile");
        // в новой папке уже есть своя карта — её не трогаем
        put(&new.join("map").join("0_0.webp"), "new tile");

        let m = migrate_legacy(&old, &new).expect("переезд");
        assert!(m.errors.is_empty(), "{:?}", m.errors);
        assert_eq!(m.copied, 4);
        assert_eq!(std::fs::read_to_string(new.join("map").join("0_0.webp")).unwrap(), "new tile");
        assert_eq!(std::fs::read_to_string(new.join("markers_merged.csv")).unwrap(), "old base");
        assert!(new.join("profiles").join("backups").join("b.json").is_file());
        // путь к базе в настройках переведён в новую папку, остальное на месте
        let cfg: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(new.join("config.json")).unwrap()).unwrap();
        assert_eq!(PathBuf::from(cfg["data_file"].as_str().unwrap()), new.join("markers_merged.csv"));
        assert_eq!(cfg["language"], "en");
        // старая папка цела, в ней записка с новым адресом
        assert!(old_csv.is_file());
        let note = std::fs::read_to_string(old.join(MOVED_NOTE)).unwrap();
        assert!(note.contains(&*new.to_string_lossy()));
        assert!(!new.join(MOVED_NOTE).exists());
        // второй раз не переезжаем: config.json уже есть
        assert!(migrate_legacy(&old, &new).is_none());
    }

    #[test]
    fn failed_migration_preserves_previous_source_and_can_retry() {
        let t = tempfile::tempdir().unwrap();
        let legacy = t.path().join("legacy");
        let old = t.path().join("previous").join(DATA_FOLDER);
        let new = t.path().join("next").join(DATA_FOLDER);
        put(&legacy.join(MOVED_NOTE), &format!("moved:\r\n{}\r\n", old.display()));
        put(&old.join("config.json"), "{}");
        put(&old.join("profiles/local.json"), "progress");
        put(&old.join("map/0_0.webp"), "tile");
        // Помеха на пути папки профилей имитирует отказ в создании папки.
        put(&new.join("profiles"), "conflict");
        let m = migrate_from(&old, &legacy, &new);
        assert!(m.incomplete && !m.errors.is_empty());
        assert_eq!(moved_target(&legacy).as_deref(), Some(old.as_path()));
        assert!(!new.join("config.json").exists());
        assert_eq!(std::fs::read_to_string(new.join("profiles")).unwrap(), "conflict");
        assert_eq!(std::fs::read_to_string(old.join("profiles/local.json")).unwrap(), "progress");
        std::fs::remove_file(new.join("profiles")).unwrap();
        let source = migration_source(&legacy, &new).unwrap();
        assert_eq!(source.from, old);
        let m = migrate_from(&source.from, &legacy, &new);
        assert!(!m.incomplete && m.errors.is_empty());
        assert_eq!(moved_target(&legacy).as_deref(), Some(new.as_path()));
        assert_eq!(std::fs::read_to_string(new.join("profiles/local.json")).unwrap(), "progress");
        assert_eq!(std::fs::read_to_string(new.join("map/0_0.webp")).unwrap(), "tile");
    }

    #[test]
    fn migration_skipped_when_nothing_to_move() {
        let t = tempfile::tempdir().unwrap();
        let (old, new) = (t.path().join("old"), t.path().join("new"));
        // старой папки нет
        assert!(migrate_legacy(&old, &new).is_none());
        // старая папка пустая
        std::fs::create_dir_all(&old).unwrap();
        assert!(migrate_legacy(&old, &new).is_none());
        // в новой уже свои настройки
        put(&old.join("config.json"), "{}");
        put(&new.join("config.json"), "{\"mine\": 1}");
        assert!(migrate_legacy(&old, &new).is_none());
        assert_eq!(std::fs::read_to_string(new.join("config.json")).unwrap(), "{\"mine\": 1}");
        assert!(!old.join(MOVED_NOTE).exists());
    }

    #[test]
    fn migration_takes_last_used_folder() {
        let t = tempfile::tempdir().unwrap();
        let (legacy, a, b) = (t.path().join("legacy"), t.path().join("a").join("data"), t.path().join("b").join("data"));
        put(&legacy.join("config.json"), "{}");
        put(&legacy.join("profiles").join("1.json"), "old");
        // первая копия программы: берёт из прежней папки, записка указывает на a
        let src = |n: &Path| migration_source(&legacy, n).map(|s| (s.from, s.missing));
        assert_eq!(src(&a), Some((legacy.clone(), None)));
        migrate_from(&legacy, &legacy, &a);
        assert_eq!(moved_target(&legacy).as_deref(), Some(a.as_path()));
        assert!(migration_source(&legacy, &a).is_none(), "в a уже есть config.json");
        put(&a.join("profiles").join("1.json"), "fresh");
        // вторая копия в другой папке: берёт свежие данные из a, а не из прежней папки
        assert_eq!(src(&b), Some((a.clone(), None)));
        let m = migrate_from(&a, &legacy, &b);
        assert!(m.errors.is_empty(), "{:?}", m.errors);
        assert_eq!(std::fs::read_to_string(b.join("profiles").join("1.json")).unwrap(), "fresh");
        assert_eq!(moved_target(&legacy).as_deref(), Some(b.as_path()));
        // папку b удалили: третья копия может взять только прежнюю папку, и об этом говорится
        std::fs::remove_dir_all(t.path().join("b")).unwrap();
        let c = t.path().join("c").join("data");
        assert_eq!(src(&c), Some((legacy.clone(), Some(b.clone()))));
    }

    #[test]
    fn migration_not_repeated_after_note() {
        let t = tempfile::tempdir().unwrap();
        let (old, new) = (t.path().join("old"), t.path().join("new"));
        put(&old.join("svinoponos_rust.log"), "log");
        assert_eq!(migrate_legacy(&old, &new).unwrap().copied, 1);
        // настроек так и не появилось, но записка уже указывает сюда
        assert!(migrate_legacy(&old, &new).is_none());
    }

    fn cargo_tag(dir: &Path) {
        put(&dir.join("CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55\n\
             # This file is a cache directory tag created by cargo.\n");
    }

    #[test]
    fn cargo_target_dirs_are_recognised() {
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("rust").join("target");
        cargo_tag(&target);
        let out = target.join("release").join("build").join("svinoponos-0123abcd").join("out");
        std::fs::create_dir_all(&out).unwrap();
        assert!(in_cargo_target(&out));
        assert!(in_cargo_target(&target.join("release").join("deps")));
        assert!(in_cargo_target(&target.join("release")));
        // распакованная программа и rust_bin — не папка сборки
        assert!(!in_cargo_target(&t.path().join("rust_bin")));
        // чужой CACHEDIR.TAG без подписи Cargo не в счёт
        put(&t.path().join("other").join("CACHEDIR.TAG"), "something else");
        assert!(!in_cargo_target(&t.path().join("other").join("x")));
    }

    #[test]
    fn no_migration_from_cargo_build_dir() {
        let t = tempfile::tempdir().unwrap();
        let legacy = t.path().join("legacy");
        let last = t.path().join("rust_bin").join(DATA_FOLDER);
        put(&last.join("config.json"), "{}");
        put(&legacy.join("profiles").join("1.json"), "old");
        put(&legacy.join(MOVED_NOTE), &format!("moved:\r\n{}\r\n", last.display()));
        let note = std::fs::read(legacy.join(MOVED_NOTE)).unwrap();
        let target = t.path().join("rust").join("target");
        cargo_tag(&target);
        // OUT_DIR build-скрипта и deps с тестами: данных не переносим, записку не трогаем
        for prog in [target.join("release").join("build").join("svinoponos-0123abcd").join("out"), target.join("release").join("deps")] {
            std::fs::create_dir_all(&prog).unwrap();
            let c = choose_dir(&prog, &legacy, None);
            assert!(c.migration.is_none());
            assert!(!prog.join(DATA_FOLDER).join("config.json").exists());
            assert_eq!(std::fs::read(legacy.join(MOVED_NOTE)).unwrap(), note);
        }
        // а распакованная копия переезжает как обычно — из папки по записке
        let prog = t.path().join("SvinoPonos-2.1.5");
        std::fs::create_dir_all(&prog).unwrap();
        let c = choose_dir(&prog, &legacy, None);
        assert_eq!(c.migration.map(|m| m.from), Some(last));
        assert_eq!(moved_target(&legacy), Some(prog.join(DATA_FOLDER)));
    }

    /// Сам процесс тестов запущен из target\…\deps: выбор папки при таком запуске не должен
    /// ни переносить данные, ни переписывать ПЕРЕЕХАЛО.txt (проверяем на настоящем current_exe).
    #[test]
    fn running_from_cargo_target_never_migrates() {
        let prog = program_dir();
        assert!(in_cargo_target(&prog), "тесты должны идти из папки сборки Cargo: {}", prog.display());
    }

    #[test]
    fn duplicate_dirs_are_searched_once() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("a");
        std::fs::create_dir_all(&a).unwrap();
        let dirs = dedup_dirs([a.clone(), t.path().join(".").join("a"), a.join("..").join("a"), t.path().join("b")]);
        assert_eq!(dirs, vec![a, t.path().join("b")]);
    }
}
