//! Журнал игрока: отдельный JSON на каждый UID (формат совместим с Python-версией).
//!
//! Статусы: remaining (по умолчанию, в файле не хранится), collected, postponed, review.
//! Файл пишется атомарно (через .tmp). «Копия» — снимок с отметкой времени, хранятся последние 20.
//! Отмена — до 200 последних изменений в рамках сессии.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::Local;
use serde_json::{Map, Value, json};

use crate::paths;

pub const STATUSES: [&str; 4] = ["remaining", "collected", "postponed", "review"];
pub const LOCAL_UID: &str = "local";
pub const UNDO_LIMIT: usize = 200;
pub const MAX_BACKUPS: usize = 20;
pub const HISTORY_LIMIT: usize = 5000;
pub const FORMAT: &str = "svinoponos-clone/1";

/// Статус на языке интерфейса.
pub fn status_name(s: &str) -> String {
    crate::i18n::tr(status_ru(s))
}

pub fn status_ru(s: &str) -> &'static str {
    match s {
        "collected" => "Взято",
        "postponed" => "Отложено",
        "review" => "На проверке",
        _ => "Осталось",
    }
}

pub fn is_uid(s: &str) -> bool {
    s.len() == 10 && s.bytes().all(|b| b.is_ascii_digit())
}

fn now_iso() -> String {
    Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

fn stamp() -> String {
    Local::now().format("%Y%m%d-%H%M%S").to_string()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub marker_id: i64,
    pub old: String,
    pub new: String,
    pub at: String,
}

pub struct Profile {
    pub uid: String,
    pub folder: PathBuf,
    pub path: PathBuf,
    pub states: BTreeMap<i64, String>,
    /// журнал находок: что, когда, во что
    pub history: Vec<Value>,
    /// настройки, привязанные к профилю
    pub settings: Map<String, Value>,
    read_error: Option<std::io::ErrorKind>,
    undo: Vec<Change>,
    redo: Vec<Change>,
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    paths::write_atomic(path, text.as_bytes())
}

fn parse_state<'a>(key: &str, value: &'a Value) -> Option<(i64, &'a str)> {
    let id = key.trim().parse().ok()?;
    let status = value.as_str()?;
    STATUSES.contains(&status).then_some((id, status))
}

impl Profile {
    pub fn open(uid: &str, folder: Option<PathBuf>) -> Result<Profile, String> {
        if uid != LOCAL_UID && !is_uid(uid) {
            return Err(format!("UID должен состоять из 10 цифр, получено {uid:?}"));
        }
        let folder = folder.unwrap_or_else(paths::profiles_dir);
        let _ = std::fs::create_dir_all(&folder);
        let mut p = Profile {
            uid: uid.to_string(),
            path: folder.join(format!("{uid}.json")),
            folder,
            states: BTreeMap::new(),
            history: Vec::new(),
            settings: Map::new(),
            read_error: None,
            undo: Vec::new(),
            redo: Vec::new(),
        };
        p.load();
        Ok(p)
    }

    pub fn load(&mut self) {
        self.read_error = None;
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                self.read_error = Some(e.kind());
                return;
            }
        };
        let raw = match paths::parse_json(&bytes) {
            Ok(v) => v,
            Err(_) => {
                // повреждённый файл не затираем: копия рядом, начинаем пустой журнал
                let broken = paths::unique_path(self.path.with_extension(format!("broken-{}.json", stamp())));
                if let Err(e) = paths::write_atomic(&broken, &bytes) {
                    self.read_error = Some(e.kind());
                }
                return;
            }
        };
        self.load_data(&raw);
    }

    fn load_data(&mut self, raw: &Value) {
        self.states = raw["states"]
            .as_object()
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| {
                        let (id, status) = parse_state(k, v)?;
                        (status != "remaining").then(|| (id, status.to_owned()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let hist = raw["history"].as_array().cloned().unwrap_or_default();
        let skip = hist.len().saturating_sub(HISTORY_LIMIT);
        self.history = hist.into_iter().skip(skip).collect();
        self.settings = raw["settings"].as_object().cloned().unwrap_or_default();
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(kind) = self.read_error {
            return Err(std::io::Error::new(kind, crate::t!(
                "Не удалось прочитать журнал. Проверьте доступ и перезапустите программу.",
                "Could not read progress. Check file access and restart the app."
            )));
        }
        let states: Map<String, Value> = self.states.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
        let skip = self.history.len().saturating_sub(HISTORY_LIMIT);
        let data = json!({
            "format": FORMAT,
            "uid": self.uid,
            "saved_at": now_iso(),
            "states": states,
            "history": self.history[skip..],
            "settings": self.settings,
        });
        // отступ в 1 пробел, как у Python json.dumps(indent=1)
        let mut buf = Vec::new();
        let fmt = serde_json::ser::PrettyFormatter::with_indent(b" ");
        let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
        serde::Serialize::serialize(&data, &mut ser).map_err(std::io::Error::other)?;
        write_atomic(&self.path, &String::from_utf8_lossy(&buf))
    }

    fn backups_dir(&self) -> PathBuf {
        self.folder.join("backups")
    }

    /// Кнопка «Копия».
    pub fn backup(&self) -> std::io::Result<PathBuf> {
        self.backup_preserving(None)
    }

    fn backup_preserving(&self, selected: Option<&Path>) -> std::io::Result<PathBuf> {
        self.save()?;
        let dest = self.backups_dir();
        std::fs::create_dir_all(&dest)?;
        let target = paths::unique_path(dest.join(format!("{}-{}.json", self.uid, stamp())));
        paths::write_atomic(&target, &std::fs::read(&self.path)?)?;
        // При восстановлении оставляем и выбранную копию, и снимок до отката.
        let copies = self.backups();
        let excess = copies.len().saturating_sub(MAX_BACKUPS);
        for extra in copies
            .iter()
            .rev()
            .filter(|p| p.as_path() != target && Some(p.as_path()) != selected)
            .take(excess)
        {
            let _ = std::fs::remove_file(extra);
        }
        Ok(target)
    }

    /// Копии, новые первыми.
    pub fn backups(&self) -> Vec<PathBuf> {
        let prefix = format!("{}-", self.uid);
        let mut v: Vec<PathBuf> = std::fs::read_dir(self.backups_dir())
            .map(|rd| {
                rd.filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| {
                        let n = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                        n.starts_with(&prefix) && n.ends_with(".json")
                    })
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v.reverse();
        v
    }

    pub fn restore(&mut self, backup: &Path) -> std::io::Result<()> {
        // Сначала читаем и проверяем выбранный журнал. При ошибке ротация не нужна.
        let bytes = std::fs::read(backup)?;
        let data = paths::parse_json(&bytes)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        // Пока был открыт список копий, распознавание UID могло сменить профиль.
        // В старых журналах UID отсутствует либо хранится числом.
        if let Some(uid) = data.get("uid").filter(|uid| !uid.is_null())
            && uid.as_str() != Some(self.uid.as_str())
            && !uid.as_u64().is_some_and(|id| id.to_string() == self.uid)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                crate::t!("Эта копия относится к другому профилю", "This backup belongs to a different profile"),
            ));
        }
        // При обычной загрузке читаем всё, что уцелело. При восстановлении
        // нельзя молча заменить рабочий журнал неполным набором отметок.
        let valid = data["states"].as_object().is_some_and(|states| {
            states.iter().all(|(key, value)| parse_state(key, value).is_some())
        });
        if !valid {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                crate::t!("В копии нет журнала отметок или он повреждён", "Marker states are missing or invalid in this backup"),
            ));
        }
        self.backup_preserving(Some(backup))?;
        // через надёжную запись: сбой посередине не оставит профиль обрезанным
        paths::write_atomic(&self.path, &bytes)?;
        self.undo.clear();
        self.redo.clear();
        self.load_data(&data);
        Ok(())
    }

    pub fn status(&self, id: i64) -> &str {
        self.states.get(&id).map_or("remaining", String::as_str)
    }

    fn apply(&mut self, id: i64, status: &str) {
        if status == "remaining" {
            self.states.remove(&id);
        } else {
            self.states.insert(id, status.to_string());
        }
    }

    /// Не оставляем отметку в памяти, если запись на диск не удалась. Иначе
    /// следующая попытка вернёт «уже отмечено», хотя на диске старый журнал.
    fn persist_change(&mut self, id: i64, status: &str, entry: Option<Value>) -> std::io::Result<()> {
        let old = self.status(id).to_owned();
        let size = self.history.len();
        self.apply(id, status);
        self.history.extend(entry);
        self.save().inspect_err(|_| {
            self.apply(id, &old);
            self.history.truncate(size);
        })
    }

    /// true — статус поменялся (и записан на диск).
    pub fn set_status(&mut self, id: i64, status: &str, record: bool) -> Result<bool, String> {
        if !STATUSES.contains(&status) {
            return Err(status.to_string());
        }
        let old = self.status(id).to_string();
        if old == status {
            return Ok(false);
        }
        if record {
            let ch = Change { marker_id: id, old, new: status.into(), at: now_iso() };
            let entry = json!({"id": id, "from": ch.old, "to": status, "at": ch.at});
            self.persist_change(id, status, Some(entry)).map_err(|e| e.to_string())?;
            self.undo.push(ch);
            if self.undo.len() > UNDO_LIMIT {
                let n = self.undo.len() - UNDO_LIMIT;
                self.undo.drain(..n);
            }
            self.redo.clear();
        } else {
            self.persist_change(id, status, None).map_err(|e| e.to_string())?;
        }
        Ok(true)
    }

    /// Массовый перенос отметок (перед ним делается копия). Взятые не понижаются до отложенных.
    pub fn apply_many(&mut self, changes: &[(i64, String)], source: &str) -> std::io::Result<usize> {
        self.backup()?;
        let rank = |s: &str| match s {
            "postponed" => 1,
            "review" => 2,
            "collected" => 3,
            _ => 0,
        };
        let now = now_iso();
        let mut n = 0;
        let previous = self.states.clone();
        let size = self.history.len();
        for (id, st) in changes {
            let old = self.status(*id).to_string();
            if *st == old || rank(st) < rank(&old) {
                continue;
            }
            self.apply(*id, st);
            self.history.push(json!({"id": id, "from": old, "to": st, "at": now, "import": source}));
            n += 1;
        }
        self.save().inspect_err(|_| {
            self.states = previous;
            self.history.truncate(size);
        })?;
        Ok(n)
    }

    pub fn undo(&mut self) -> Option<Change> {
        let ch = self.undo.last()?.clone();
        let entry = json!({"id": ch.marker_id, "from": ch.new, "to": ch.old, "at": now_iso(), "undo": true});
        self.persist_change(ch.marker_id, &ch.old, Some(entry)).ok()?;
        self.undo.pop();
        self.redo.push(ch.clone());
        Some(ch)
    }

    pub fn redo(&mut self) -> Option<Change> {
        let ch = self.redo.last()?.clone();
        self.persist_change(ch.marker_id, &ch.new, None).ok()?;
        self.redo.pop();
        self.undo.push(ch.clone());
        Some(ch)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Сколько точек в каждом статусе среди ids (None — среди отмеченных).
    pub fn counts(&self, ids: Option<&HashSet<i64>>) -> BTreeMap<&'static str, usize> {
        let mut out: BTreeMap<&'static str, usize> = STATUSES.iter().map(|s| (*s, 0)).collect();
        let own: Vec<i64>;
        let pool: Box<dyn Iterator<Item = &i64>> = match ids {
            Some(s) => Box::new(s.iter()),
            None => {
                own = self.states.keys().copied().collect();
                Box::new(own.iter())
            }
        };
        for id in pool {
            let st = self.status(*id);
            if let Some(key) = STATUSES.iter().find(|s| **s == st) {
                *out.get_mut(key).unwrap() += 1;
            }
        }
        out
    }
}

/// UID профилей в папке (и "local"), по алфавиту.
pub fn known_profiles(folder: Option<PathBuf>) -> Vec<String> {
    let folder = folder.unwrap_or_else(paths::profiles_dir);
    let mut v: Vec<String> = std::fs::read_dir(folder)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .filter_map(|e| {
                    let p = e.path();
                    if p.extension()? != "json" {
                        return None;
                    }
                    let stem = p.file_stem()?.to_string_lossy().to_string();
                    (is_uid(&stem) || stem == LOCAL_UID).then_some(stem)
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}
