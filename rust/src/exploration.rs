//! Что игра засчитывает в «Исследование города» (100% по районам) и сколько этого в каждом районе.
//!
//! Встроенная копия таблицы — из Python-версии; свежая лежит в exploration.json в папке приложения
//! (её сохраняет обновление точек).

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use serde_json::Value;

use crate::markers::Marker;
use crate::paths;
use crate::planner::{prune_surplus, prune_surplus_with_taken};

static BUILTIN: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/exploration_default.json")).expect("exploration_default.json")
});

/// вид задания → type_id
pub fn kind_type() -> Vec<(String, i64)> {
    BUILTIN["kind_type"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_i64().unwrap())).collect()
}

pub fn facet_ru(facet: &str) -> String {
    BUILTIN["facet_ru"].get(facet).and_then(Value::as_str).unwrap_or(facet).to_string()
}

/// Название группы на языке интерфейса; английское — как в игре («perilous-personage» → «Perilous Personage»).
pub fn facet_name(facet: &str) -> String {
    if !crate::i18n::is_en() {
        return facet_ru(facet);
    }
    facet
        .split('-')
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn districts_en() -> Vec<String> {
    BUILTIN["districts_en"].as_array().unwrap().iter().filter_map(|v| v.as_str().map(str::to_string)).collect()
}

/// Одна строка таблицы: группа, всего по игре, сколько в каждом районе.
#[derive(Debug, Clone)]
pub struct Kind {
    pub facet: String,
    pub total: i64,
    pub per_district: HashMap<String, i64>,
}

/// Таблица по видам в исходном порядке.
pub type Table = Vec<(String, Kind)>;

fn parse(v: &Value) -> Option<Table> {
    let obj = v.as_object()?;
    if obj.len() < 20 {
        return None;
    }
    obj.iter()
        .map(|(k, row)| {
            let a = row.as_array()?;
            let per = a.get(2)?.as_object()?.iter().map(|(d, n)| (d.clone(), n.as_i64().unwrap_or(-1))).collect();
            Some((k.clone(), Kind { facet: a.first()?.as_str()?.to_string(), total: a.get(1)?.as_i64()?, per_district: per }))
        })
        .collect()
}

/// Свежая таблица из exploration.json, иначе встроенная.
pub fn load() -> Table {
    if let Some(p) = paths::find_data_file("exploration.json") {
        if let Some(t) = std::fs::read_to_string(p).ok().and_then(|s| serde_json::from_str(&s).ok()).and_then(|v| parse(&v)) {
            return with_builtin_districts(t);
        }
    }
    parse(&BUILTIN["default"]).expect("встроенная таблица исследования")
}

/// При неполном обновлении восстанавливаем только пропущенные или неверные строки.
/// Иначе пропавший вид (например, уличные слухи) уменьшает и маршрут, и план до 100%.
fn with_builtin_districts(t: Table) -> Table {
    let mut result = parse(&BUILTIN["default"]).expect("встроенная таблица исследования");
    let districts = districts_en();
    let mut fresh: HashMap<_, _> = t.into_iter().collect();
    for (key, kind) in &mut result {
        let Some(row) = fresh.remove(key) else { continue };
        let valid = row.total > 0 && row.total <= i32::MAX as i64 && !row.facet.trim().is_empty()
            && row.per_district.iter().all(|(d, &n)| districts.contains(d) && (0..=row.total).contains(&n))
            && row.per_district.values().sum::<i64>() == row.total;
        if valid {
            *kind = row;
        }
    }
    result
}

/// В исследование входят 20 наземных аднотаций. Подземные служат для перемещения.
pub(crate) fn counts_on_layer(m: &Marker) -> bool {
    m.type_id != 101 || m.layer == "surface"
}

/// (взято, всего по игре, точек в базе) по районам и группам; группы в порядке таблицы.
pub fn progress(markers: &[Marker], status_of: impl Fn(i64) -> String, district_en_of: impl Fn(&str) -> String)
    -> BTreeMap<String, Vec<(String, [i64; 3])>> {
    let data = load();
    let kt: HashMap<i64, &str> = kind_type().into_iter().filter_map(|(k, t)| {
        data.iter().find(|(dk, _)| *dk == k).map(|(dk, _)| (t, dk.as_str()))
    }).collect();
    let kinds: HashMap<&str, &Kind> = data.iter().map(|(k, v)| (k.as_str(), v)).collect();
    let mut have: HashMap<(String, String), i64> = HashMap::new();
    let mut done: HashMap<(String, String), i64> = HashMap::new();
    for m in markers.iter().filter(|m| counts_on_layer(m)) {
        let Some(kind) = kt.get(&m.type_id) else { continue };
        // пропавшие с трекера в «точек в базе» не считаем; взятые — считаем (раз взяли, точка была)
        if m.status == crate::importer::REMOVED_ON_TRACKER && status_of(m.id) != "collected" {
            continue;
        }
        let key = (district_en_of(&m.district), kinds[kind].facet.clone());
        *have.entry(key.clone()).or_default() += 1;
        if status_of(m.id) == "collected" {
            *done.entry(key).or_default() += 1;
        }
    }
    let known: std::collections::HashSet<String> = kind_type().into_iter().map(|(k, _)| k).collect();
    let mut out = BTreeMap::new();
    for d in districts_en() {
        let mut row: Vec<(String, [i64; 3])> = Vec::new();
        for (kind, k) in &data {
            if !known.contains(kind) {
                continue;
            }
            let pos = match row.iter().position(|(f, _)| *f == k.facet) {
                Some(p) => p,
                None => {
                    row.push((k.facet.clone(), [0, 0, 0]));
                    row.len() - 1
                }
            };
            row[pos].1[1] += k.per_district.get(&d).copied().unwrap_or(0);
        }
        for (facet, v) in row.iter_mut() {
            let key = (d.clone(), facet.clone());
            v[2] = have.get(&key).copied().unwrap_or(0);
            v[0] = done.get(&key).copied().unwrap_or(0).min(v[1]);
        }
        out.insert(d, row);
    }
    out
}

#[derive(Default)]
struct ByType<'a> {
    taken: Vec<&'a Marker>,
    available: i64,
    mapped: i64,
    visible: Vec<Marker>,
}

#[derive(Default)]
struct ByFacet {
    left: i64,
    assigned: i64,
    primary: Vec<Marker>,
    spare: Vec<Marker>,
}

/// Считаем район и группу так же, как в «Исследовании города». Сначала набираем нужные
/// виды, а при нехватке в базе используем другие точки той же группы в том же районе.
/// Фильтр слоя или скрытая точка сами по себе не повод для замены.
pub fn quota_active(markers: &[Marker], status_of: impl Fn(i64) -> String, district_en_of: impl Fn(&str) -> String,
                    base_active: &[Marker]) -> Vec<Marker> {
    let types: HashMap<_, _> = kind_type().into_iter().collect();
    let on_map = |m: &Marker| m.extra.contains_key("wiki_id") || m.extra.contains_key("gg_id");
    let mut counts: HashMap<(String, i64), ByType> = HashMap::new();
    for m in markers.iter().filter(|m| counts_on_layer(m)) {
        let group = counts.entry((district_en_of(&m.district), m.type_id)).or_default();
        if status_of(m.id) == "collected" {
            group.taken.push(m);
        } else if matches!(m.status.as_str(), "verified" | "community" | "waiting" | "site") {
            group.available += 1;
        } else {
            continue;
        }
        if on_map(m) {
            group.mapped += 1;
        }
    }
    for m in base_active {
        if counts_on_layer(m) && m.status != crate::importer::REMOVED_ON_TRACKER {
            counts.entry((district_en_of(&m.district), m.type_id)).or_default().visible.push(m.clone());
        }
    }
    let data = load();
    let mut out = Vec::new();
    for district in districts_en() {
        let mut groups: BTreeMap<&str, ByFacet> = BTreeMap::new();
        for (key, kind) in &data {
            let Some(&t) = types.get(key) else { continue };
            let by_type = counts.remove(&(district.clone(), t)).unwrap_or_default();
            let group = groups.entry(&kind.facet).or_default();
            let limit = kind.per_district.get(&district).copied().unwrap_or(0);
            let left = limit - by_type.taken.len() as i64;
            group.left += left;
            let slots = left.max(0).min(by_type.available.max(by_type.visible.len() as i64));
            group.assigned += slots;
            if slots >= by_type.visible.len() as i64 {
                group.primary.extend(by_type.visible);
            } else {
                // Когда на картах есть ровно нужный набор сундуков, дополнительные
                // записи трекера не должны вытеснять его (например, восточный зал Луга).
                let mapped: Vec<_> = if matches!(t, 2 | 3 | 4 | 16) && by_type.mapped == limit {
                    by_type.visible.iter().filter(|m| on_map(m)).cloned().collect()
                } else {
                    Vec::new()
                };
                let candidates = if mapped.len() as i64 >= slots { &mapped } else { &by_type.visible };
                let chosen = prune_surplus_with_taken(candidates, slots, &by_type.taken);
                group.spare.extend(by_type.visible.into_iter().filter(|m| !chosen.iter().any(|c| c.id == m.id)));
                group.primary.extend(chosen);
            }
        }
        for group in groups.into_values() {
            // Лишние уже собранные точки учитываются в общей сумме, но не сверх лимита группы.
            if group.left < group.primary.len() as i64 {
                out.extend(prune_surplus(&group.primary, group.left));
            } else {
                out.extend(group.primary);
                out.extend(prune_surplus(&group.spare, group.left - group.assigned));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collecting_a_neighbour_keeps_the_second_stop() {
        // Нужны две точки. После первой отметки оставшаяся ближняя точка не должна
        // уступить далёкой только из-за того, что та стоит в CSV первой.
        let pin = |id, x| Marker::simple(id, x, 0., 101, "surface", "site", "Riverside");
        let all = [pin(1, 0.), pin(2, 1000.), pin(3, 1001.)];
        let ids = |v: Vec<Marker>| v.into_iter().map(|m| m.id).collect::<Vec<_>>();
        assert_eq!(ids(quota_active(&all, |_| "remaining".into(), str::to_string, &all)), [2, 3]);
        let active = [all[0].clone(), all[2].clone()];
        let st = |id| if id == 2 { "collected".to_string() } else { "remaining".into() };
        assert_eq!(ids(quota_active(&all, st, str::to_string, &active)), [3]);
    }

    #[test]
    fn reserve_is_only_for_a_real_shortfall_in_the_same_district_and_facet() {
        // В Страже нужны три лабиринта и один спинотрод. Четвёртый лабиринт — запасной.
        let point = |id, kind| Marker::simple(id, id as f64, 0., kind, "surface", "verified", "Sentinel");
        let mut ms = vec![point(1, 7), point(2, 7), point(3, 7), point(4, 7), point(5, 48),
                          point(6, 5), point(7, 5), point(8, 9), point(9, 10)];
        let st = |id| if id > 5 { "collected".to_string() } else { "remaining".into() };
        let active = |ms: &[Marker]| quota_active(ms, st, str::to_string, &ms[..4]);
        // Скрытый фильтром спинотрод остаётся доступным.
        assert_eq!(active(&ms).len(), 3);
        ms[4].status = crate::importer::REMOVED_ON_TRACKER.into();
        let mut another = point(10, 48);
        another.district = "First Crown".into();
        ms.push(another);
        ms.push(point(11, 2));
        assert_eq!(active(&ms).len(), 4);
        let done = |id| if id == 5 { "remaining".to_string() } else { "collected".into() };
        ms[4].status = "verified".into();
        assert!(quota_active(&ms, done, str::to_string, &ms[4..5]).is_empty());
    }

    #[test]
    fn incomplete_exploration_preserves_valid_updates_in_other_rows() {
        let mut v = BUILTIN["default"].clone();
        v["streetside-gossip"][1] = serde_json::json!(130);
        v["streetside-gossip"][2]["Riverside"] = serde_json::json!(5);
        v["basic-chest"][2] = serde_json::json!({"Unknown": 193});
        v["fine-chest"][2] = serde_json::json!({"Riverside": 160, "Meadow": -1});
        v["postbox"][2] = serde_json::json!({"Riverside": 64, "Meadow": "?"});
        let t = with_builtin_districts(parse(&v).unwrap());
        let original = parse(&BUILTIN["default"]).unwrap();
        assert_eq!(t.len(), original.len());
        for ((name, actual), (expected, old)) in t.iter().zip(&original) {
            assert_eq!(name, expected);
            if name == "streetside-gossip" {
                assert_eq!(actual.total, 130);
                assert_eq!(actual.per_district["Riverside"], 5);
            } else {
                assert_eq!(actual.per_district, old.per_district);
            }
        }
    }

    #[test]
    fn empty_districts_come_from_builtin() {
        let mut v = BUILTIN["default"].clone();
        v["streetside-gossip"][2] = serde_json::json!({});
        let t = with_builtin_districts(parse(&v).unwrap());
        let g = &t.iter().find(|(k, _)| k == "streetside-gossip").unwrap().1;
        assert!(!g.per_district.is_empty());
    }
}
