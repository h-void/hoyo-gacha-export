use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::NaiveDateTime;
use serde_json::{Map, Value};

use crate::games::{build_bh3_synthetic_id, normalize_beyond_pool_key};
use crate::models::{AccountData, GameId, item_id, item_name, item_rank_str, item_time, item_type_str};

fn parse_big_id(s: &str) -> Option<u128> {
    let trimmed = s.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u128>().ok()
}

fn parse_timestamp_ms(s: &str) -> i64 {
    let normalized = s.trim().replace('T', " ");
    NaiveDateTime::parse_from_str(&normalized, "%Y-%m-%d %H:%M:%S")
        .map(|dt| dt.and_utc().timestamp_millis())
        .unwrap_or(0)
}

fn tuple_same_without_id(a: &Value, b: &Value) -> bool {
    item_time(a) == item_time(b)
        && item_name(a) == item_name(b)
        && item_type_str(a) == item_type_str(b)
        && item_rank_str(a) == item_rank_str(b)
}

fn tuple_same(a: &Value, b: &Value) -> bool {
    let id_a = item_id(a);
    let id_b = item_id(b);
    if !id_a.is_empty() && !id_b.is_empty() {
        return id_a == id_b;
    }
    tuple_same_without_id(a, b)
}

fn merge_tuple_overlap(a: &[Value], b: &[Value]) -> Vec<Value> {
    if a.is_empty() {
        return b.to_vec();
    }
    if b.is_empty() {
        return a.to_vec();
    }
    let min_len = 11usize.min(a.len()).min(b.len());
    let mut overlap_len = 0usize;
    for k in (1..=min_len).rev() {
        let mut all_match = true;
        for i in 0..k {
            if !tuple_same(&a[a.len() - k + i], &b[i]) {
                all_match = false;
                break;
            }
        }
        if all_match {
            overlap_len = k;
            break;
        }
    }
    if overlap_len > 0 {
        let mut out = a[..a.len() - overlap_len].to_vec();
        out.extend_from_slice(b);
        return out;
    }

    // Check if b is older than a (reverse order overlap)
    for k in (1..=min_len).rev() {
        let mut all_match = true;
        for i in 0..k {
            if !tuple_same(&b[b.len() - k + i], &a[i]) {
                all_match = false;
                break;
            }
        }
        if all_match {
            let mut out = b[..b.len() - k].to_vec();
            out.extend_from_slice(a);
            return out;
        }
    }

    // No overlap: concatenate chronologically, deduplicating exact IDs
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut combined = Vec::with_capacity(a.len() + b.len());
    for item in a.iter().chain(b.iter()) {
        let id = item_id(item);
        if !id.is_empty() {
            if seen_ids.contains(&id) {
                continue;
            }
            seen_ids.insert(id);
        }
        combined.push(item.clone());
    }
    combined.sort_by(|x, y| {
        let tx = parse_timestamp_ms(&item_time(x));
        let ty = parse_timestamp_ms(&item_time(y));
        tx.cmp(&ty).then_with(|| {
            match (parse_big_id(&item_id(x)), parse_big_id(&item_id(y))) {
                (Some(ix), Some(iy)) => ix.cmp(&iy),
                _ => std::cmp::Ordering::Equal,
            }
        })
    });
    combined
}

/// Exact port of `mergeList` in `src/main/utils/mergeData.js`.
pub fn merge_list(a: &[Value], b: &[Value]) -> Vec<Value> {
    if a.is_empty() {
        return b.to_vec();
    }
    if b.is_empty() {
        return a.to_vec();
    }
    let is_tuple = a.first().is_some_and(Value::is_array) || b.first().is_some_and(Value::is_array);
    let all_have_numeric_id = a
        .iter()
        .chain(b.iter())
        .all(|item| parse_big_id(&item_id(item)).is_some());

    if is_tuple && !all_have_numeric_id {
        return merge_tuple_overlap(a, b);
    }

    // Dedup by numeric/string id, newer (b) overrides older (a)
    let mut by_id: HashMap<String, Value> = HashMap::new();
    let mut order_no_id: Vec<Value> = Vec::new();
    for item in a {
        let id = item_id(item);
        if id.is_empty() {
            order_no_id.push(item.clone());
        } else {
            by_id.insert(id, item.clone());
        }
    }
    for item in b {
        let id = item_id(item);
        if id.is_empty() {
            order_no_id.push(item.clone());
        } else {
            by_id.insert(id, item.clone());
        }
    }
    let mut merged: Vec<Value> = by_id.into_values().collect();
    merged.extend(order_no_id);
    merged.sort_by(|x, y| {
        match (parse_big_id(&item_id(x)), parse_big_id(&item_id(y))) {
            (Some(ix), Some(iy)) => ix.cmp(&iy),
            _ => parse_timestamp_ms(&item_time(x)).cmp(&parse_timestamp_ms(&item_time(y))),
        }
    });
    merged
}

/// BH3 multiset merge preserving identical same-second 10-pull items without duplicating overlaps,
/// upgrading rank `4 -> 5` when Wiki refreshes, and assigning deterministic synthetic IDs.
pub fn merge_multiset_list(a: &[Value], b: &[Value], pool_key: &str) -> Vec<Value> {
    let key_of = |item: &Value| -> String {
        let t = item_time(item);
        let rc = item
            .get("raw_content")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("[{}]{}", item_type_str(item), item_name(item)));
        format!("{t}||{rc}")
    };

    let mut groups_a: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for item in a {
        groups_a.entry(key_of(item)).or_default().push(item.clone());
    }
    let mut groups_b: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for item in b {
        groups_b.entry(key_of(item)).or_default().push(item.clone());
    }

    let mut all_keys: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for k in groups_a.keys().chain(groups_b.keys()) {
        if seen.insert(k.clone()) {
            all_keys.push(k.clone());
        }
    }

    let mut combined: Vec<(i64, usize, Value)> = Vec::new();
    for (order_idx, k) in all_keys.into_iter().enumerate() {
        let list_a = groups_a.remove(&k).unwrap_or_default();
        let list_b = groups_b.remove(&k).unwrap_or_default();
        let target_len = list_a.len().max(list_b.len());
        for i in 0..target_len {
            let chosen = match (list_a.get(i), list_b.get(i)) {
                (Some(ia), Some(ib)) => {
                    let mut merged = ia.clone();
                    if let (Some(ma), Some(mb)) = (merged.as_object_mut(), ib.as_object()) {
                        let rank_a = item_rank_str(ia);
                        let rank_b = item_rank_str(ib);
                        if rank_b == "5" && rank_a != "5" {
                            ma.insert("rank_type".to_string(), Value::String("5".to_string()));
                        } else if rank_a.is_empty() && !rank_b.is_empty() {
                            ma.insert("rank_type".to_string(), Value::String(rank_b));
                        }
                        for field in ["pool_name", "raw_type", "raw_content", "item_type", "name"] {
                            let missing = ma
                                .get(field)
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .is_empty();
                            if missing
                                && let Some(v) = mb.get(field)
                                && !v.as_str().unwrap_or("").is_empty()
                            {
                                ma.insert(field.to_string(), v.clone());
                            }
                        }
                    }
                    merged
                }
                (Some(ia), None) => ia.clone(),
                (None, Some(ib)) => ib.clone(),
                (None, None) => continue,
            };
            let ts = parse_timestamp_ms(&item_time(&chosen));
            combined.push((ts, order_idx * 1000 + i, chosen));
        }
    }

    combined.sort_by(|x, y| {
        x.0.cmp(&y.0)
            .then_with(|| item_name(&x.2).cmp(&item_name(&y.2)))
            .then_with(|| x.1.cmp(&y.1))
    });

    // Assign deterministic synthetic IDs per second
    let mut seq_by_sec: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::with_capacity(combined.len());
    for (_, _, mut item) in combined {
        let t = item_time(&item);
        let counter = seq_by_sec.entry(t.clone()).or_insert(0);
        *counter += 1;
        let synth_id = build_bh3_synthetic_id(&t, pool_key, *counter);
        if let Some(obj) = item.as_object_mut() {
            obj.insert("id".to_string(), Value::String(synth_id));
            obj.entry("count".to_string())
                .or_insert_with(|| Value::String("1".to_string()));
            obj.entry("gacha_type".to_string())
                .or_insert_with(|| Value::String(pool_key.to_string()));
        }
        out.push(item);
    }
    out
}

/// Merge incoming `AccountData` into existing `AccountData`, preserving untouched local pools
/// and shallow-isolating all arrays.
pub fn merge_account_data(
    game: GameId,
    local: Option<&AccountData>,
    incoming: &AccountData,
) -> AccountData {
    let mut merged = match local {
        Some(l) if l.uid == incoming.uid => l.clone(),
        _ => AccountData {
            uid: incoming.uid.clone(),
            lang: incoming.lang.clone(),
            time: incoming.time,
            deleted: false,
            region: incoming.region.clone(),
            region_time_zone: incoming.region_time_zone,
            type_map: Vec::new(),
            result: Vec::new(),
        },
    };

    if !incoming.lang.is_empty() {
        merged.lang = incoming.lang.clone();
    }
    if incoming.time > 0 {
        merged.time = incoming.time;
    }
    if incoming.region.is_some() {
        merged.region = incoming.region.clone();
    }
    if incoming.region_time_zone.is_some() {
        merged.region_time_zone = incoming.region_time_zone;
    }
    merged.deleted = false;

    for (k, v) in &incoming.type_map {
        merged.set_type_name(k.clone(), v.clone());
    }

    for (pool_key, new_list) in &incoming.result {
        let existing = merged.get_pool(pool_key).cloned().unwrap_or_default();
        let next_list = if game == GameId::Bh3 {
            merge_multiset_list(&existing, new_list, pool_key)
        } else {
            merge_list(&existing, new_list)
        };
        merged.set_pool(pool_key.clone(), next_list);
    }

    if game == GameId::Beyond {
        normalize_beyond_account_pools(&mut merged);
    }

    merged
}

/// Collapses Beyond sub-pools (`20011/20012/20021/20022`) into pool `'2000'` while preserving `op_gacha_type`.
pub fn normalize_beyond_account_pools(data: &mut AccountData) {
    let mut grouped: Vec<(String, Vec<Value>)> = Vec::new();
    for (raw_key, items) in std::mem::take(&mut data.result) {
        let target_key = normalize_beyond_pool_key(&raw_key);
        let mut normalized_items = Vec::with_capacity(items.len());
        for mut item in items {
            if let Some(obj) = item.as_object_mut() {
                if !obj.contains_key("op_gacha_type") && raw_key != target_key {
                    obj.insert("op_gacha_type".to_string(), Value::String(raw_key.clone()));
                }
                obj.insert("gacha_type".to_string(), Value::String(target_key.clone()));
            }
            normalized_items.push(item);
        }
        if let Some((_, existing)) = grouped.iter_mut().find(|(k, _)| k == &target_key) {
            let merged = merge_list(existing, &normalized_items);
            *existing = merged;
        } else {
            grouped.push((target_key, normalized_items));
        }
    }
    data.result = grouped;

    // Keep only canonical 2000 / 1000 keys in typeMap if sub-pool keys leaked in
    let mut clean_tm: Vec<(String, String)> = Vec::new();
    for (k, v) in std::mem::take(&mut data.type_map) {
        let nk = normalize_beyond_pool_key(&k);
        if !clean_tm.iter().any(|(ek, _)| ek == &nk) {
            clean_tm.push((nk, v));
        }
    }
    data.type_map = clean_tm;
}

/// Ensures missing `count` on HSR/ZZZ/etc. object items defaults to `"1"`, and BH3 items missing `id`
/// receive deterministic synthetic IDs.
pub fn normalize_loaded_account(game: GameId, data: &mut AccountData) {
    if game == GameId::Beyond {
        normalize_beyond_account_pools(data);
    }
    if game == GameId::Bh3 {
        let pools = std::mem::take(&mut data.result);
        for (pool_key, list) in pools {
            let needs_id = list.iter().any(|item| item_id(item).is_empty());
            if needs_id {
                let normalized = merge_multiset_list(&[], &list, &pool_key);
                data.result.push((pool_key, normalized));
            } else {
                data.result.push((pool_key, list));
            }
        }
    } else if !game.is_tuple_format() {
        for (_, list) in &mut data.result {
            for item in list {
                if let Some(obj) = item.as_object_mut()
                    && !obj.contains_key("count")
                {
                    obj.insert("count".to_string(), Value::String("1".to_string()));
                }
            }
        }
    }
    // Ensure type_map has fallback entries from default game type map if empty
    if data.type_map.is_empty() {
        let lang = if data.lang.is_empty() {
            "zh-cn"
        } else {
            data.lang.as_str()
        };
        data.type_map = crate::games::get_gacha_type_map(game, lang);
    }
    // Touch unused import lint
    let _ = Map::new();
}
