//! Проверки к исправлениям: подтверждение незнакомого UID, замена кода сейфа, импорт прогресса из
//! файла точек трекера, история позиций для автоотметки.

use serde_json::json;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use svinoponos::autocollect::push_trail;
use svinoponos::importer::set_hint_code;
use svinoponos::navigation::PlayerPose;
use svinoponos::marks_import;
use svinoponos::worker::uid_confirmations;

#[test]
fn unknown_uid_needs_more_confirmations() {
    let cfg = json!({"ocr": {"uid_confirmations": 2}});
    // знакомый UID — как раньше
    assert_eq!(uid_confirmations(&cfg, true), 2);
    // UID без профиля — по умолчанию 5 прочтений
    assert_eq!(uid_confirmations(&cfg, false), 5);
    // своё число из config.json
    let cfg = json!({"ocr": {"uid_confirmations": 2, "uid_confirmations_new": 8}});
    assert_eq!(uid_confirmations(&cfg, false), 8);
    // для нового UID — не меньше, чем для знакомого
    let cfg = json!({"ocr": {"uid_confirmations": 6, "uid_confirmations_new": 3}});
    assert_eq!(uid_confirmations(&cfg, false), 6);
    // 0 в настройках не даёт переключаться без единого прочтения
    let cfg = json!({"ocr": {"uid_confirmations": 0, "uid_confirmations_new": 0}});
    assert_eq!(uid_confirmations(&cfg, true), 1);
    assert_eq!(uid_confirmations(&cfg, false), 1);
    // без раздела ocr — значения по умолчанию
    assert_eq!(uid_confirmations(&json!({}), true), 2);
    assert_eq!(uid_confirmations(&json!({}), false), 5);
}

#[test]
fn safe_code_is_replaced_where_it_was_found() {
    // заменяется ровно найденный код, а не все похожие числа
    assert_eq!(set_hint_code("Code: 1234; dial 12345", "2", "5678").as_deref(), Some("Code: 5678; dial 12345"));
    // код вплотную к слову (раньше такой код находился, но не заменялся бы)
    assert_eq!(set_hint_code("Code1234", "2", "5678").as_deref(), Some("Code5678"));
    assert_eq!(set_hint_code("behind the door 1234code", "2", "0000").as_deref(), Some("behind the door 0000code"));
    // сейф (тип 5): любые 4 цифры отдельно
    assert_eq!(set_hint_code("Window ..., 2468", "5", "1357").as_deref(), Some("Window ..., 1357"));
    assert_eq!(set_hint_code("Window ..., 2468", "2", "1357"), None);
    assert_eq!(set_hint_code("нет кода", "5", "1357"), None);
}

#[test]
fn tracker_markers_file_is_not_progress() {
    // по ошибке выбрали markers.json трекера: номера категорий не должны стать «взято»
    let tracker = r#"{"map": {"width": 6144}, "categories": [{"id": 1, "name": "Chest"}, {"id": 2, "name": "Parcel"}],
                      "markers": [{"id": 10, "category": 1, "x": 1.0, "y": 2.0}]}"#;
    let (entries, kind) = marks_import::parse_text(tracker, ".json");
    assert!(entries.is_empty(), "{entries:?}");
    assert!(kind.contains("трекера"), "{kind}");
    // старая выгрузка трекера без map — тоже
    let (entries, _) = marks_import::parse_text(r#"{"categories": [{"id": 1}], "markers": []}"#, ".json");
    assert!(entries.is_empty());
    // трекер без categories: map + markers и просто массив точек трекера (так их отдаёт кэш браузера)
    let (entries, _) = marks_import::parse_text(r#"{"map": {"width": 6144}, "markers": [{"id": 10, "category": 1, "x": 1.0, "y": 2.0, "status": "verified"}]}"#, ".json");
    assert!(entries.is_empty(), "{entries:?}");
    let (entries, kind) = marks_import::parse_text(r#"[{"id": 10, "category": 1, "x": 1.0, "y": 2.0, "status": "verified"}, {"id": 11, "category": 2, "x": 3.0, "y": 4.0}]"#, ".json");
    assert!(entries.is_empty() && kind.contains("трекера"), "{entries:?} {kind}");
    // выгрузка прогресса с координатами и категорией, но с признаком «взято» — это прогресс
    let (entries, _) = marks_import::parse_text(r#"[{"id": 10, "category": 1, "x": 1.0, "y": 2.0, "collected": true}]"#, ".json");
    assert_eq!(entries.len(), 1);
    let (entries, _) = marks_import::parse_text(r#"[{"id": 10, "category": 1, "x": 1.0, "y": 2.0, "status": "found"}]"#, ".json");
    assert_eq!(entries.len(), 1);
    // обычный список отметок по-прежнему читается
    let (entries, _) = marks_import::parse_text(r#"{"marks": [{"id": 5}, {"id": 6}]}"#, ".json");
    assert_eq!(entries.len(), 2);
}

/// События пришли пачкой с опозданием: позиции убираются по времени кадра, а не по часам, и позиции
/// за последние секунды до уведомления остаются в истории.
#[test]
fn late_batch_keeps_recent_positions() {
    let base = Instant::now() - Duration::from_secs(10); // всё «давно» по часам
    let mut trail = VecDeque::new();
    for i in 0..8 {
        push_trail(&mut trail, base + Duration::from_millis(500 * i), PlayerPose::at(i as f64, 0.0), 3.0);
    }
    // позиции за 0..3,5 с кадров: хранится последние 3 с относительно новой (0,5..3,5 с)
    let xs: Vec<f64> = trail.iter().map(|(_, p)| p.x).collect();
    assert_eq!(xs, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
    // позиция намного новее — старые уходят
    push_trail(&mut trail, base + Duration::from_secs(9), PlayerPose::at(99.0, 0.0), 3.0);
    assert_eq!(trail.iter().map(|(_, p)| p.x).collect::<Vec<_>>(), vec![99.0]);
}
