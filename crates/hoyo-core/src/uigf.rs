use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::games::{
    VALID_UIGF_LANGS, detect_data_game, get_gacha_type_map, normalize_beyond_lang,
    normalize_beyond_pool_key, normalize_bh3_pool_key, parse_bh3_api_record, resolve_bh3_rank,
    resolve_valid_uigf_lang, server_time_zone,
};
use crate::id_map::IdMapStore;
use crate::merge::{merge_account_data, merge_multiset_list, normalize_beyond_account_pools};
use crate::models::{
    AccountData, GameId, UigfSelection, item_gacha_type, item_id, item_name, item_rank_str,
    item_time, item_type_str, value_to_string,
};
use crate::storage::AccountStore;
use crate::utils::{convert_time_zone, infer_timezone_from_uid, now_ms, write_json_atomic};

const UIGF_DICT_LANGS: &[&str] = &[
    "chs", "cht", "de", "en", "es", "fr", "id", "jp", "kr", "pt", "ru", "th", "vi",
];

fn uigf_dict_lang_key(lang: &str) -> &'static str {
    let l = lang.trim().to_lowercase();
    match l.as_str() {
        "zh-cn" | "zh-sg" | "zh-hans" | "chs" => "chs",
        "zh-tw" | "zh-hk" | "zh-mo" | "zh-hant" | "cht" => "cht",
        "de" | "de-de" => "de",
        "en" | "en-us" => "en",
        "es" | "es-es" => "es",
        "fr" | "fr-fr" => "fr",
        "id" | "id-id" => "id",
        "ja" | "ja-jp" | "jp" => "jp",
        "ko" | "ko-kr" | "kr" => "kr",
        "pt" | "pt-pt" => "pt",
        "ru" | "ru-ru" => "ru",
        "th" | "th-th" => "th",
        "vi" | "vi-vn" => "vi",
        _ => "chs",
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GenshinItemDictCache {
    #[serde(default)]
    pub lang: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(default)]
    pub md5: BTreeMap<String, String>,
}

pub struct GenshinItemDict {
    cache_path: PathBuf,
    api_base: String,
    pub cache: GenshinItemDictCache,
}

impl GenshinItemDict {
    pub fn load(user_data_dir: &Path, api_base: Option<&str>) -> Self {
        let cache_path = user_data_dir.join("item-id-dict.json");
        let cache = fs::read_to_string(&cache_path)
            .ok()
            .and_then(|s| serde_json::from_str::<GenshinItemDictCache>(&s).ok())
            .unwrap_or_default();
        Self {
            cache_path,
            api_base: api_base
                .unwrap_or("https://api.uigf.org")
                .trim_end_matches('/')
                .to_string(),
            cache,
        }
    }

    pub fn save(&self) {
        let _ = write_json_atomic(&self.cache_path, &self.cache, false);
    }

    pub fn lookup_local(&self, lang: &str, name: &str) -> Option<String> {
        let key = uigf_dict_lang_key(lang);
        if let Some(id) = self.cache.lang.get(key).and_then(|m| m.get(name)) {
            return Some(id.clone());
        }
        for table in self.cache.lang.values() {
            if let Some(id) = table.get(name) {
                return Some(id.clone());
            }
        }
        None
    }

    fn parse_dict_map(val: &Value) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        if let Some(obj) = val.as_object() {
            for (k, v) in obj {
                let id_str = value_to_string(v);
                if !id_str.is_empty() {
                    out.insert(k.clone(), id_str);
                }
            }
        }
        out
    }

    /// Syncs Genshin item dictionary with strict HTTP 200 checks (regression #306).
    pub async fn sync_remote(&mut self) -> Result<bool, String> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())?;

        let md5_url = format!("{}/md5/genshin", self.api_base);
        let remote_md5: Option<BTreeMap<String, String>> = match client.get(&md5_url).send().await {
            Ok(resp) if resp.status() == reqwest::StatusCode::OK => resp
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| {
                    let obj = v.as_object()?;
                    let mut m = BTreeMap::new();
                    for (k, mv) in obj {
                        if let Some(s) = mv.as_str() {
                            m.insert(k.clone(), s.to_string());
                        }
                    }
                    Some(m)
                }),
            _ => None,
        };

        let mut stale_langs: Vec<String> = Vec::new();
        if let Some(rm) = &remote_md5 {
            for (lang, hash) in rm {
                if self.cache.md5.get(lang) != Some(hash) || !self.cache.lang.contains_key(lang) {
                    stale_langs.push(lang.clone());
                }
            }
            if stale_langs.is_empty() && !self.cache.lang.is_empty() {
                return Ok(false);
            }
        } else if !self.cache.lang.is_empty() {
            return Ok(false);
        } else {
            stale_langs = UIGF_DICT_LANGS.iter().map(|s| (*s).to_string()).collect();
        }

        // Try all.json first (verify HTTP 200 before parsing)
        let all_url = format!("{}/dict/genshin/all.json", self.api_base);
        let mut updated = false;
        if let Ok(resp) = client.get(&all_url).send().await
            && resp.status() == reqwest::StatusCode::OK
            && let Ok(val) = resp.json::<Value>().await
            && let Some(obj) = val.as_object()
        {
            for (lang, tbl) in obj {
                let parsed = Self::parse_dict_map(tbl);
                if !parsed.is_empty() {
                    self.cache.lang.insert(lang.clone(), parsed);
                    updated = true;
                }
            }
            if updated {
                if let Some(rm) = remote_md5 {
                    self.cache.md5 = rm;
                }
                self.save();
                return Ok(true);
            }
        }

        // Per-language fallback on non-200 all.json
        for lang in &stale_langs {
            let lang_url = format!("{}/dict/genshin/{lang}.json", self.api_base);
            let Ok(resp) = client.get(&lang_url).send().await else {
                continue;
            };
            if resp.status() != reqwest::StatusCode::OK {
                continue;
            }
            let Ok(val) = resp.json::<Value>().await else {
                continue;
            };
            let parsed = Self::parse_dict_map(&val);
            if !parsed.is_empty() {
                self.cache.lang.insert(lang.clone(), parsed);
                if let Some(rm) = &remote_md5
                    && let Some(h) = rm.get(lang)
                {
                    self.cache.md5.insert(lang.clone(), h.clone());
                }
                updated = true;
            }
        }

        if updated {
            self.save();
        }
        Ok(updated)
    }

    pub async fn resolve_item_id(&mut self, lang: &str, name: &str) -> String {
        if name.trim().is_empty() {
            return String::new();
        }
        if let Some(id) = self.lookup_local(lang, name) {
            return id;
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_default();
        let encoded: String = url::form_urlencoded::byte_serialize(name.as_bytes()).collect();
        let url = format!("{}/identify/genshin/{encoded}", self.api_base);
        if let Ok(resp) = client.get(&url).send().await
            && resp.status() == reqwest::StatusCode::OK
            && let Ok(val) = resp.json::<Value>().await
            && let Some(id) = val
                .get("matched")
                .and_then(|m| m.as_array())
                .and_then(|a| a.first())
                .and_then(|x| x.get("item_id"))
                .map(value_to_string)
                .filter(|s| !s.is_empty())
        {
            let key = uigf_dict_lang_key(lang).to_string();
            self.cache
                .lang
                .entry(key)
                .or_default()
                .insert(name.to_string(), id.clone());
            self.save();
            return id;
        }
        String::new()
    }
}

pub fn format_uigf_time_stamp_12() -> String {
    Local::now().format("%Y%m%d%H%M").to_string()
}

fn parse_big_id(s: &str) -> Option<u128> {
    let t = s.trim();
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    t.parse::<u128>().ok()
}

fn sort_records_by_time_and_id(list: &mut [Value]) {
    list.sort_by(|a, b| {
        let ta = item_time(a);
        let tb = item_time(b);
        ta.cmp(&tb).then_with(|| {
            match (parse_big_id(&item_id(a)), parse_big_id(&item_id(b))) {
                (Some(ia), Some(ib)) => ia.cmp(&ib),
                _ => std::cmp::Ordering::Equal,
            }
        })
    });
}

fn sort_records_by_big_id(list: &mut [Value]) {
    list.sort_by(|a, b| {
        match (parse_big_id(&item_id(a)), parse_big_id(&item_id(b))) {
            (Some(ia), Some(ib)) => ia.cmp(&ib),
            _ => item_time(a).cmp(&item_time(b)),
        }
    });
}

pub async fn build_uigf_v4_json(
    selections: &[UigfSelection],
    requested_version: &str,
    store: &AccountStore,
    dict: &mut GenshinItemDict,
    app_version: &str,
    skip_remote_dict: bool,
) -> Result<Value, String> {
    let mut has_genshin = false;
    let mut has_beyond = false;
    for sel in selections {
        if let Some(g) = GameId::parse(&sel.game) {
            if g == GameId::Genshin {
                has_genshin = true;
            } else if g == GameId::Beyond {
                has_beyond = true;
            }
        }
    }
    if has_genshin && !skip_remote_dict {
        let _ = dict.sync_remote().await;
    }

    let version = if has_beyond || requested_version == "4.2" || requested_version == "v4.2" {
        "v4.2"
    } else {
        "v4.1"
    };

    let mut hk4e: Vec<Value> = Vec::new();
    let mut hk4e_ugc: Vec<Value> = Vec::new();
    let mut hkrpg: Vec<Value> = Vec::new();
    let mut nap: Vec<Value> = Vec::new();

    for sel in selections {
        let Some(game) = GameId::parse(&sel.game) else {
            continue;
        };
        if game.uigf_key().is_none() {
            continue;
        }
        let Some(acc) = store.get_account(game, &sel.uid) else {
            continue;
        };
        if acc.deleted {
            continue;
        }

        match game {
            GameId::Genshin => {
                let mut rows: Vec<(String, Value)> = Vec::new();
                for (pool_key, items) in &acc.result {
                    for item in items {
                        rows.push((pool_key.clone(), item.clone()));
                    }
                }
                rows.sort_by(|(_, a), (_, b)| {
                    item_time(a).cmp(&item_time(b)).then_with(|| {
                        match (parse_big_id(&item_id(a)), parse_big_id(&item_id(b))) {
                            (Some(ia), Some(ib)) => ia.cmp(&ib),
                            _ => std::cmp::Ordering::Equal,
                        }
                    })
                });
                let mut fake_id: u128 = 1_000_000_000_000_000_001;
                let mut out_list = Vec::with_capacity(rows.len());
                for (pool_key, item) in rows {
                    let time = item_time(&item);
                    let name = item_name(&item);
                    let itype = item_type_str(&item);
                    let rank = item_rank_str(&item);
                    let raw_gt = item_gacha_type(&item);
                    let gacha_type = if raw_gt.is_empty() {
                        pool_key.clone()
                    } else {
                        raw_gt
                    };
                    let uigf_gacha_type = if gacha_type == "400" {
                        "301".to_string()
                    } else {
                        pool_key.clone()
                    };
                    let mut id = item_id(&item);
                    if id.is_empty() {
                        id = fake_id.to_string();
                        fake_id += 1;
                    }
                    let iid = if skip_remote_dict {
                        dict.lookup_local(&acc.lang, &name).unwrap_or_default()
                    } else {
                        dict.resolve_item_id(&acc.lang, &name).await
                    };
                    out_list.push(json!({
                        "uigf_gacha_type": uigf_gacha_type,
                        "gacha_type": gacha_type,
                        "item_id": iid,
                        "count": "1",
                        "time": time,
                        "name": name,
                        "item_type": itype,
                        "rank_type": rank,
                        "id": id
                    }));
                }
                let lang = resolve_valid_uigf_lang(&acc.lang);
                let tz = acc
                    .region_time_zone
                    .unwrap_or_else(|| infer_timezone_from_uid(&acc.uid));
                let mut entry = Map::new();
                entry.insert("uid".into(), Value::String(acc.uid.clone()));
                entry.insert("timezone".into(), Value::from(tz));
                if !lang.is_empty() {
                    entry.insert("lang".into(), Value::String(lang));
                }
                entry.insert("list".into(), Value::Array(out_list));
                hk4e.push(Value::Object(entry));
            }
            GameId::Beyond => {
                let mut items_all: Vec<Value> = Vec::new();
                for (pool_key, items) in &acc.result {
                    for item in items {
                        let mut cloned = item.clone();
                        if let Some(obj) = cloned.as_object_mut() {
                            obj.entry("op_gacha_type".to_string())
                                .or_insert_with(|| Value::String(pool_key.clone()));
                        }
                        items_all.push(cloned);
                    }
                }
                sort_records_by_big_id(&mut items_all);
                let mut out_list = Vec::with_capacity(items_all.len());
                for item in items_all {
                    let op_gt = item
                        .get("op_gacha_type")
                        .or_else(|| item.get("gacha_type"))
                        .map(value_to_string)
                        .unwrap_or_else(|| "2000".to_string());
                    let uigf_gt = normalize_beyond_pool_key(&op_gt);
                    let mut rec = Map::new();
                    rec.insert("uigf_gacha_type".into(), Value::String(uigf_gt));
                    rec.insert("op_gacha_type".into(), Value::String(op_gt));
                    rec.insert(
                        "schedule_id".into(),
                        Value::String(
                            item.get("schedule_id")
                                .map(value_to_string)
                                .unwrap_or_else(|| "0".to_string()),
                        ),
                    );
                    rec.insert(
                        "item_id".into(),
                        Value::String(
                            item.get("item_id")
                                .map(value_to_string)
                                .unwrap_or_default(),
                        ),
                    );
                    rec.insert("item_name".into(), Value::String(item_name(&item)));
                    rec.insert("item_type".into(), Value::String(item_type_str(&item)));
                    rec.insert("rank_type".into(), Value::String(item_rank_str(&item)));
                    rec.insert("time".into(), Value::String(item_time(&item)));
                    rec.insert("id".into(), Value::String(item_id(&item)));
                    if let Some(r) = item.get("region").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                        rec.insert("region".into(), Value::String(r.to_string()));
                    }
                    if let Some(u) = item.get("is_up").map(value_to_string).filter(|s| !s.is_empty()) {
                        rec.insert("is_up".into(), Value::String(u));
                    }
                    out_list.push(Value::Object(rec));
                }
                let lang = resolve_valid_uigf_lang(&acc.lang);
                let tz = acc
                    .region_time_zone
                    .or_else(|| {
                        acc.region
                            .as_deref()
                            .and_then(|r| server_time_zone(GameId::Beyond, r))
                    })
                    .unwrap_or_else(|| infer_timezone_from_uid(&acc.uid));
                let mut entry = Map::new();
                entry.insert("uid".into(), Value::String(acc.uid.clone()));
                entry.insert("timezone".into(), Value::from(tz));
                if !lang.is_empty() {
                    entry.insert("lang".into(), Value::String(lang));
                }
                entry.insert("list".into(), Value::Array(out_list));
                hk4e_ugc.push(Value::Object(entry));
            }
            GameId::Starrail | GameId::Zzz => {
                let mut items_all: Vec<Value> = Vec::new();
                for (pool_key, items) in &acc.result {
                    for item in items {
                        let mut cloned = item.clone();
                        if let Some(obj) = cloned.as_object_mut() {
                            obj.entry("gacha_type".to_string())
                                .or_insert_with(|| Value::String(pool_key.clone()));
                        }
                        items_all.push(cloned);
                    }
                }
                sort_records_by_big_id(&mut items_all);
                let mut out_list = Vec::with_capacity(items_all.len());
                for item in items_all {
                    let gt = item_gacha_type(&item);
                    let mut rec = Map::new();
                    rec.insert(
                        "gacha_id".into(),
                        Value::String(
                            item.get("gacha_id")
                                .map(value_to_string)
                                .unwrap_or_default(),
                        ),
                    );
                    rec.insert("gacha_type".into(), Value::String(gt));
                    rec.insert(
                        "item_id".into(),
                        Value::String(
                            item.get("item_id")
                                .map(value_to_string)
                                .unwrap_or_default(),
                        ),
                    );
                    rec.insert(
                        "count".into(),
                        Value::String(
                            item.get("count")
                                .map(value_to_string)
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| "1".to_string()),
                        ),
                    );
                    rec.insert("time".into(), Value::String(item_time(&item)));
                    rec.insert("name".into(), Value::String(item_name(&item)));
                    rec.insert("item_type".into(), Value::String(item_type_str(&item)));
                    rec.insert("rank_type".into(), Value::String(item_rank_str(&item)));
                    rec.insert("id".into(), Value::String(item_id(&item)));
                    out_list.push(Value::Object(rec));
                }
                let lang = resolve_valid_uigf_lang(&acc.lang);
                let tz = acc.region_time_zone.unwrap_or(8);
                let mut entry = Map::new();
                entry.insert("uid".into(), Value::String(acc.uid.clone()));
                entry.insert("timezone".into(), Value::from(tz));
                if !lang.is_empty() {
                    entry.insert("lang".into(), Value::String(lang));
                }
                entry.insert("list".into(), Value::Array(out_list));
                if game == GameId::Starrail {
                    hkrpg.push(Value::Object(entry));
                } else {
                    nap.push(Value::Object(entry));
                }
            }
            _ => {}
        }
    }

    if hk4e.is_empty() && hk4e_ugc.is_empty() && hkrpg.is_empty() && nap.is_empty() {
        return Err("No valid UIGF accounts selected".to_string());
    }

    let mut root = Map::new();
    let ts = (now_ms() as f64 / 1000.0).ceil() as i64;
    root.insert(
        "info".into(),
        json!({
            "export_timestamp": ts,
            "export_app": "hoyo-gacha-export",
            "export_app_version": format!("v{app_version}"),
            "version": version
        }),
    );
    if !hk4e.is_empty() {
        root.insert("hk4e".into(), Value::Array(hk4e));
    }
    if !hk4e_ugc.is_empty() {
        root.insert("hk4e_ugc".into(), Value::Array(hk4e_ugc));
    }
    if !hkrpg.is_empty() {
        root.insert("hkrpg".into(), Value::Array(hkrpg));
    }
    if !nap.is_empty() {
        root.insert("nap".into(), Value::Array(nap));
    }
    Ok(Value::Object(root))
}

pub async fn build_uigf_v30_json(
    account: &AccountData,
    dict: &mut GenshinItemDict,
    app_version: &str,
    skip_remote_dict: bool,
) -> Result<Value, String> {
    if !skip_remote_dict {
        let _ = dict.sync_remote().await;
    }
    let mut rows: Vec<(String, Value)> = Vec::new();
    for (pool_key, items) in &account.result {
        for item in items {
            rows.push((pool_key.clone(), item.clone()));
        }
    }
    rows.sort_by(|(_, a), (_, b)| {
        item_time(a).cmp(&item_time(b)).then_with(|| {
            match (parse_big_id(&item_id(a)), parse_big_id(&item_id(b))) {
                (Some(ia), Some(ib)) => ia.cmp(&ib),
                _ => std::cmp::Ordering::Equal,
            }
        })
    });
    let mut fake_id: u128 = 1_000_000_000_000_000_001;
    let mut list = Vec::with_capacity(rows.len());
    for (pool_key, item) in rows {
        let time = item_time(&item);
        let name = item_name(&item);
        let itype = item_type_str(&item);
        let rank = item_rank_str(&item);
        let raw_gt = item_gacha_type(&item);
        let gacha_type = if raw_gt.is_empty() {
            pool_key.clone()
        } else {
            raw_gt
        };
        let uigf_gt = if gacha_type == "400" {
            "301".to_string()
        } else {
            pool_key.clone()
        };
        let mut id = item_id(&item);
        if id.is_empty() {
            id = fake_id.to_string();
            fake_id += 1;
        }
        let iid = if skip_remote_dict {
            dict.lookup_local(&account.lang, &name).unwrap_or_default()
        } else {
            dict.resolve_item_id(&account.lang, &name).await
        };
        list.push(json!({
            "uigf_gacha_type": uigf_gt,
            "gacha_type": gacha_type,
            "item_id": iid,
            "count": "1",
            "time": time,
            "name": name,
            "item_type": itype,
            "rank_type": rank,
            "id": id
        }));
    }
    let lang = resolve_valid_uigf_lang(&account.lang);
    let tz = account
        .region_time_zone
        .unwrap_or_else(|| infer_timezone_from_uid(&account.uid));
    let now_dt = Local::now();
    Ok(json!({
        "info": {
            "uid": account.uid,
            "lang": if lang.is_empty() { "zh-cn" } else { lang.as_str() },
            "export_timestamp": now_dt.timestamp(),
            "export_time": now_dt.format("%Y-%m-%d %H:%M:%S").to_string(),
            "export_app": "hoyo-gacha-export",
            "export_app_version": format!("v{app_version}"),
            "uigf_version": "v3.0",
            "region_time_zone": tz
        },
        "list": list
    }))
}

pub fn build_portable_game_json(
    game: GameId,
    account: &AccountData,
    app_version: &str,
) -> Value {
    let mut flat_list: Vec<Value> = Vec::new();
    for (pool_key, items) in &account.result {
        for item in items {
            if let Some(arr) = item.as_array() {
                flat_list.push(json!({
                    "gacha_type": arr.get(4).map(value_to_string).filter(|s| !s.is_empty()).unwrap_or_else(|| pool_key.clone()),
                    "pool_key": pool_key,
                    "time": item_time(item),
                    "name": item_name(item),
                    "item_type": item_type_str(item),
                    "rank_type": item_rank_str(item),
                    "id": item_id(item),
                    "count": "1"
                }));
            } else if let Some(obj) = item.as_object() {
                let mut cloned = obj.clone();
                cloned
                    .entry("gacha_type".to_string())
                    .or_insert_with(|| Value::String(pool_key.clone()));
                flat_list.push(Value::Object(cloned));
            }
        }
    }
    sort_records_by_time_and_id(&mut flat_list);
    let ts = (now_ms() as f64 / 1000.0).ceil() as i64;
    json!({
        "info": {
            "format": "hoyo-gacha-portable-v1",
            "export_timestamp": ts,
            "export_app": "hoyo-gacha-export",
            "export_app_version": format!("v{app_version}"),
            "game": game.as_str(),
            "portable_key": game.portable_key()
        },
        "uid": account.uid,
        "lang": account.lang,
        "region": account.region,
        "region_time_zone": account.region_time_zone,
        "typeMap": account.type_map,
        "list": flat_list
    })
}

/// Pre-sanitizes UIGF v4 payloads matching `fixUigfJson` in `src/main/UIGFJson.js:489-524`.
pub fn fix_uigf_json(val: &mut Value) {
    let Some(root) = val.as_object_mut() else {
        return;
    };
    for key in ["hk4e", "hk4e_ugc", "hkrpg", "nap"] {
        let Some(accounts) = root.get_mut(key).and_then(|v| v.as_array_mut()) else {
            continue;
        };
        for acc in accounts {
            let Some(aobj) = acc.as_object_mut() else {
                continue;
            };
            if let Some(uid_v) = aobj.get("uid").cloned() {
                aobj.insert("uid".into(), Value::String(value_to_string(&uid_v).trim().to_string()));
            }
            if let Some(lang_v) = aobj.get("lang").cloned() {
                let norm = normalize_beyond_lang(&value_to_string(&lang_v));
                if norm.is_empty() || !VALID_UIGF_LANGS.contains(&norm.as_str()) {
                    aobj.remove("lang");
                } else {
                    aobj.insert("lang".into(), Value::String(norm));
                }
            }
            if let Some(list) = aobj.get_mut("list").and_then(|v| v.as_array_mut()) {
                for item in list {
                    let Some(iobj) = item.as_object_mut() else {
                        continue;
                    };
                    for field in [
                        "item_id",
                        "id",
                        "schedule_id",
                        "op_gacha_type",
                        "gacha_type",
                        "uigf_gacha_type",
                        "gacha_id",
                        "rank_type",
                        "count",
                    ] {
                        if let Some(fv) = iobj.get(field).cloned()
                            && !fv.is_null()
                        {
                            iobj.insert(field.into(), Value::String(value_to_string(&fv)));
                        }
                    }
                }
            }
        }
    }
}

fn validate_uigf_v4_structure(val: &Value) -> Result<(), String> {
    let root = val
        .as_object()
        .ok_or_else(|| "UIGF root must be an object".to_string())?;
    let info = root
        .get("info")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "UIGF missing info object".to_string())?;
    let version = info
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !matches!(version, "v4.0" | "v4.1" | "v4.2") {
        return Err(format!("Unsupported UIGF v4 version: {version}"));
    }
    let has_any = ["hk4e", "hk4e_ugc", "hkrpg", "nap"]
        .iter()
        .any(|k| root.get(*k).is_some_and(Value::is_array));
    if !has_any {
        return Err("UIGF v4 file contains no game sections".to_string());
    }
    for key in ["hk4e", "hk4e_ugc", "hkrpg", "nap"] {
        let Some(accounts) = root.get(key).and_then(|v| v.as_array()) else {
            continue;
        };
        for acc in accounts {
            let aobj = acc
                .as_object()
                .ok_or_else(|| format!("Invalid account entry in {key}"))?;
            let uid = aobj
                .get("uid")
                .map(value_to_string)
                .unwrap_or_default();
            if uid.trim().is_empty() {
                return Err(format!("Missing uid in {key} account"));
            }
            if let Some(lang) = aobj.get("lang").and_then(|v| v.as_str())
                && !VALID_UIGF_LANGS.contains(&lang)
            {
                return Err(format!("Invalid UIGF lang '{lang}' in {key}"));
            }
            let list = aobj
                .get("list")
                .and_then(|v| v.as_array())
                .ok_or_else(|| format!("Missing list array in {key}"))?;
            for rec in list {
                let robj = rec
                    .as_object()
                    .ok_or_else(|| format!("Invalid record in {key}"))?;
                if robj.get("id").map(value_to_string).unwrap_or_default().is_empty() {
                    return Err(format!("Record missing id in {key}"));
                }
                if robj.get("time").map(value_to_string).unwrap_or_default().is_empty() {
                    return Err(format!("Record missing time in {key}"));
                }
            }
        }
    }
    Ok(())
}

/// Imports any supported JSON format (portable v1, HoYoGet BH3, legacy local, UIGF v4.0/4.1/4.2,
/// UIGF v3.0, SRGF v1.0) into `AccountStore`.
pub async fn import_parsed_json(
    raw_value: Value,
    store: &mut AccountStore,
    id_maps: &IdMapStore,
    default_lang: &str,
    custom_id_mirrors: Option<&[String]>,
) -> Result<Vec<(GameId, String)>, String> {
    let mut val = raw_value;
    let mut imported: Vec<(GameId, String)> = Vec::new();
    let local_tz = Local::now().offset().local_minus_utc() / 3600;

    // 1. hoyo-gacha-portable-v1
    if val
        .get("info")
        .and_then(|i| i.get("format"))
        .and_then(|f| f.as_str())
        == Some("hoyo-gacha-portable-v1")
    {
        import_portable_v1(&val, store, default_lang, &mut imported)?;
        return Ok(imported);
    }

    // 2. HoYoGet-Plugin BH3 JSON
    let is_hoyoget_bh3 = (val.get("game").and_then(|v| v.as_str()) == Some("bh3")
        && (val.get("pools").is_some()
            || val.get("data").is_some()
            || val.get("list").is_some_and(Value::is_array)))
        || (val
            .get("info")
            .and_then(|i| i.get("version"))
            .is_none()
            && val.get("bh3").is_some_and(Value::is_array));
    if is_hoyoget_bh3 {
        import_hoyoget_bh3(&val, store, default_lang, &mut imported)?;
        return Ok(imported);
    }

    // 3. Legacy local data (`!info && result && uid`)
    if val.get("info").is_none() && val.get("result").is_some() && val.get("uid").is_some() {
        let game = detect_data_game(&val)
            .ok_or_else(|| "Unable to detect game for legacy local JSON".to_string())?;
        import_legacy_local(game, &val, store, default_lang, &mut imported)?;
        return Ok(imported);
    }

    // 4. UIGF v4.0 / v4.1 / v4.2
    let uigf_v4_ver = val
        .get("info")
        .and_then(|i| i.get("version"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    if matches!(uigf_v4_ver.as_deref(), Some("v4.0" | "v4.1" | "v4.2")) {
        fix_uigf_json(&mut val);
        validate_uigf_v4_structure(&val)?;
        import_uigf_v4(
            &val,
            store,
            id_maps,
            default_lang,
            local_tz,
            custom_id_mirrors,
            &mut imported,
        )
        .await?;
        return Ok(imported);
    }

    // 5. UIGF v3.0 (Genshin single-account)
    if val
        .get("info")
        .and_then(|i| i.get("uigf_version"))
        .and_then(|v| v.as_str())
        .is_some()
        && val.get("list").is_some_and(Value::is_array)
    {
        import_uigf_v30(&val, store, default_lang, &mut imported)?;
        return Ok(imported);
    }

    // 6. SRGF v1.0 (Star Rail single-account)
    if val
        .get("info")
        .and_then(|i| i.get("srgf_version"))
        .and_then(|v| v.as_str())
        .is_some()
        && val.get("list").is_some_and(Value::is_array)
    {
        import_srgf_v10(&val, store, id_maps, default_lang, custom_id_mirrors, &mut imported)
            .await?;
        return Ok(imported);
    }

    Err("Unrecognized JSON format for import".to_string())
}

fn commit_imported_account(
    game: GameId,
    incoming: AccountData,
    store: &mut AccountStore,
    imported: &mut Vec<(GameId, String)>,
) -> Result<(), String> {
    let uid = incoming.uid.clone();
    store.backup_account_before_import(game, &uid)?;
    let existing = store.get_account(game, &uid).cloned();
    let merged = merge_account_data(game, existing.as_ref(), &incoming);
    store.save_account(game, merged)?;
    if !imported.iter().any(|(g, u)| *g == game && u == &uid) {
        imported.push((game, uid));
    }
    Ok(())
}

fn import_portable_v1(
    val: &Value,
    store: &mut AccountStore,
    default_lang: &str,
    imported: &mut Vec<(GameId, String)>,
) -> Result<(), String> {
    let info = val.get("info");
    let game_str = info
        .and_then(|i| i.get("game").or_else(|| i.get("portable_key")))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let game = GameId::from_portable_key(game_str)
        .ok_or_else(|| format!("Unknown game in portable JSON: {game_str}"))?;
    let uid = val
        .get("uid")
        .map(value_to_string)
        .unwrap_or_default()
        .trim()
        .to_string();
    if uid.is_empty() {
        return Err("Portable JSON missing uid".to_string());
    }
    let lang = val
        .get("lang")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(default_lang)
        .to_string();

    let mut type_map = get_gacha_type_map(game, &lang);
    if let Some(arr) = val.get("typeMap").and_then(|v| v.as_array()) {
        for p in arr {
            if let Some(pair) = p.as_array()
                && pair.len() >= 2
            {
                let k = value_to_string(&pair[0]);
                let n = value_to_string(&pair[1]);
                if let Some((_, ex)) = type_map.iter_mut().find(|(ek, _)| ek == &k) {
                    *ex = n;
                } else {
                    type_map.push((k, n));
                }
            }
        }
    }

    let mut grouped: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    if let Some(list) = val.get("list").and_then(|v| v.as_array()) {
        for item in list {
            let pool_key = item
                .get("pool_key")
                .or_else(|| item.get("gacha_type"))
                .or_else(|| item.get("pool_id"))
                .or_else(|| item.get("op_gacha_type"))
                .map(value_to_string)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    game.default_order()
                        .first()
                        .copied()
                        .unwrap_or("1")
                        .to_string()
                });
            let normalized_key = if game == GameId::Beyond {
                normalize_beyond_pool_key(&pool_key)
            } else if game == GameId::Genshin && pool_key == "400" {
                "301".to_string()
            } else {
                pool_key.clone()
            };
            let record = if game == GameId::Genshin {
                let rank_num: i64 = item_rank_str(item).parse().unwrap_or(3);
                json!([
                    item_time(item),
                    item_name(item),
                    item_type_str(item),
                    rank_num,
                    item_gacha_type(item),
                    item_id(item)
                ])
            } else {
                item.clone()
            };
            grouped.entry(normalized_key).or_default().push(record);
        }
    }

    let mut incoming = AccountData {
        uid,
        lang,
        time: now_ms(),
        deleted: false,
        region: val
            .get("region")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        region_time_zone: val
            .get("region_time_zone")
            .and_then(|v| v.as_i64())
            .map(|n| n as i32),
        type_map,
        result: grouped.into_iter().collect(),
    };
    if game == GameId::Beyond {
        normalize_beyond_account_pools(&mut incoming);
    }
    commit_imported_account(game, incoming, store, imported)
}

fn import_hoyoget_bh3(
    val: &Value,
    store: &mut AccountStore,
    default_lang: &str,
    imported: &mut Vec<(GameId, String)>,
) -> Result<(), String> {
    let uid = val
        .get("uid")
        .or_else(|| val.get("info").and_then(|i| i.get("uid")))
        .map(value_to_string)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "bh3_import".to_string());
    let lang = val
        .get("lang")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(default_lang)
        .to_string();

    let mut type_map = get_gacha_type_map(GameId::Bh3, &lang);
    let mut grouped: BTreeMap<String, Vec<Value>> = BTreeMap::new();

    let mut push_bh3_item = |pool_label: &str, entry: &Value| {
        let Some(parsed) = parse_bh3_api_record(entry) else {
            return;
        };
        let raw_type = entry
            .get("raw_type")
            .or_else(|| entry.get("gacha_type"))
            .map(value_to_string)
            .unwrap_or_default();
        let pool_key = normalize_bh3_pool_key(pool_label, &raw_type);
        if !type_map.iter().any(|(k, _)| k == &pool_key) {
            type_map.push((pool_key.clone(), pool_label.to_string()));
        }
        let rank = if !parsed.rank_type.is_empty() {
            parsed.rank_type
        } else {
            resolve_bh3_rank(&parsed.item_type, &parsed.name, None).to_string()
        };
        grouped.entry(pool_key.clone()).or_default().push(json!({
            "id": entry.get("id").map(value_to_string).unwrap_or_default(),
            "gacha_type": pool_key,
            "pool_name": pool_label,
            "raw_type": raw_type,
            "time": parsed.time,
            "name": parsed.name,
            "item_type": parsed.item_type,
            "rank_type": rank,
            "raw_content": parsed.raw_content,
            "count": "1"
        }));
    };

    if let Some(pools_obj) = val
        .get("pools")
        .or_else(|| val.get("data"))
        .and_then(|v| v.as_object())
    {
        for (pool_name, pool_val) in pools_obj {
            let arr = pool_val
                .as_array()
                .or_else(|| pool_val.get("records").and_then(|v| v.as_array()))
                .or_else(|| pool_val.get("list").and_then(|v| v.as_array()));
            if let Some(items) = arr {
                for entry in items {
                    push_bh3_item(pool_name, entry);
                }
            }
        }
    } else if let Some(list) = val
        .get("list")
        .or_else(|| val.get("bh3"))
        .and_then(|v| v.as_array())
    {
        for entry in list {
            let label = entry
                .get("pool_name")
                .or_else(|| entry.get("gacha_type"))
                .and_then(|v| v.as_str())
                .unwrap_or("bh3_char_a");
            push_bh3_item(label, entry);
        }
    }

    let result = grouped
        .into_iter()
        .map(|(k, v)| {
            let norm = merge_multiset_list(&[], &v, &k);
            (k, norm)
        })
        .collect();

    let incoming = AccountData {
        uid,
        lang,
        time: now_ms(),
        deleted: false,
        region: Some("bh3_cn".to_string()),
        region_time_zone: None,
        type_map,
        result,
    };
    commit_imported_account(GameId::Bh3, incoming, store, imported)
}

fn import_legacy_local(
    game: GameId,
    val: &Value,
    store: &mut AccountStore,
    default_lang: &str,
    imported: &mut Vec<(GameId, String)>,
) -> Result<(), String> {
    let uid = val
        .get("uid")
        .map(value_to_string)
        .unwrap_or_default()
        .trim()
        .to_string();
    if uid.is_empty() {
        return Err("Legacy local JSON missing uid".to_string());
    }
    let lang = val
        .get("lang")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(default_lang)
        .to_string();
    let mut type_map = Vec::new();
    if let Some(tm) = val.get("typeMap") {
        if let Some(arr) = tm.as_array() {
            for p in arr {
                if let Some(pair) = p.as_array()
                    && pair.len() >= 2
                {
                    type_map.push((value_to_string(&pair[0]), value_to_string(&pair[1])));
                }
            }
        } else if let Some(obj) = tm.as_object() {
            for (k, v) in obj {
                type_map.push((k.clone(), value_to_string(v)));
            }
        }
    }
    if type_map.is_empty() {
        type_map = get_gacha_type_map(game, &lang);
    }

    let mut result = Vec::new();
    if let Some(res) = val.get("result") {
        if let Some(arr) = res.as_array() {
            for p in arr {
                if let Some(pair) = p.as_array()
                    && pair.len() >= 2
                    && let Some(items) = pair[1].as_array()
                {
                    result.push((value_to_string(&pair[0]), items.clone()));
                }
            }
        } else if let Some(obj) = res.as_object() {
            for (k, v) in obj {
                if let Some(items) = v.as_array() {
                    result.push((k.clone(), items.clone()));
                }
            }
        }
    }

    let mut incoming = AccountData {
        uid,
        lang,
        time: val.get("time").and_then(|v| v.as_i64()).unwrap_or_else(now_ms),
        deleted: false,
        region: val
            .get("region")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        region_time_zone: val
            .get("region_time_zone")
            .and_then(|v| v.as_i64())
            .map(|n| n as i32),
        type_map,
        result,
    };
    if game == GameId::Beyond {
        normalize_beyond_account_pools(&mut incoming);
    }
    commit_imported_account(game, incoming, store, imported)
}

async fn import_uigf_v4(
    val: &Value,
    store: &mut AccountStore,
    id_maps: &IdMapStore,
    default_lang: &str,
    local_tz: i32,
    custom_id_mirrors: Option<&[String]>,
    imported: &mut Vec<(GameId, String)>,
) -> Result<(), String> {
    let sections = [
        ("hk4e", GameId::Genshin),
        ("hk4e_ugc", GameId::Beyond),
        ("hkrpg", GameId::Starrail),
        ("nap", GameId::Zzz),
    ];

    for (key, game) in sections {
        let Some(accounts) = val.get(key).and_then(|v| v.as_array()) else {
            continue;
        };
        for acc_val in accounts {
            let Some(aobj) = acc_val.as_object() else {
                continue;
            };
            let uid = aobj
                .get("uid")
                .map(value_to_string)
                .unwrap_or_default()
                .trim()
                .to_string();
            if uid.is_empty() {
                continue;
            }
            let lang = aobj
                .get("lang")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(default_lang)
                .to_string();
            let src_tz = aobj.get("timezone").and_then(|v| v.as_i64()).map(|n| n as i32);
            let list = aobj
                .get("list")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();

            // Check if HSR/ZZZ records need ID map enrichment
            if matches!(game, GameId::Starrail | GameId::Zzz) {
                let needed_ids: Vec<String> = list
                    .iter()
                    .filter_map(|rec| {
                        let missing = item_name(rec).is_empty()
                            || item_type_str(rec).is_empty()
                            || item_rank_str(rec).is_empty();
                        let iid = rec.get("item_id").map(value_to_string).unwrap_or_default();
                        if missing && !iid.is_empty() {
                            Some(iid)
                        } else {
                            None
                        }
                    })
                    .collect();
                if !needed_ids.is_empty() {
                    id_maps
                        .ensure_for_records(game, &lang, &needed_ids, custom_id_mirrors)
                        .await;
                }
            }

            let existing_tz = store
                .get_account(game, &uid)
                .and_then(|a| a.region_time_zone);
            let target_tz = match game {
                GameId::Zzz => Some(existing_tz.unwrap_or(local_tz)),
                GameId::Beyond => existing_tz,
                _ => src_tz,
            };

            let mut grouped: BTreeMap<String, Vec<Value>> = BTreeMap::new();
            for rec in &list {
                match game {
                    GameId::Genshin => {
                        let raw_gt = rec
                            .get("gacha_type")
                            .map(value_to_string)
                            .unwrap_or_else(|| "301".to_string());
                        let pool_key = rec
                            .get("uigf_gacha_type")
                            .map(value_to_string)
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| {
                                if raw_gt == "400" {
                                    "301".to_string()
                                } else {
                                    raw_gt.clone()
                                }
                            });
                        let rank_num: i64 = item_rank_str(rec).parse().unwrap_or(3);
                        let tuple = json!([
                            item_time(rec),
                            item_name(rec),
                            item_type_str(rec),
                            rank_num,
                            raw_gt,
                            item_id(rec)
                        ]);
                        grouped.entry(pool_key).or_default().push(tuple);
                    }
                    GameId::Beyond => {
                        let op_gt = rec
                            .get("op_gacha_type")
                            .or_else(|| rec.get("uigf_gacha_type"))
                            .or_else(|| rec.get("gacha_type"))
                            .map(value_to_string)
                            .unwrap_or_else(|| "2000".to_string());
                        let pool_key = normalize_beyond_pool_key(&op_gt);
                        let raw_time = item_time(rec);
                        let time = match (src_tz, target_tz) {
                            (Some(s), Some(t)) => convert_time_zone(&raw_time, Some(s), Some(t)),
                            _ => raw_time,
                        };
                        let name = item_name(rec);
                        let mut obj = Map::new();
                        obj.insert("id".into(), Value::String(item_id(rec)));
                        obj.insert(
                            "schedule_id".into(),
                            Value::String(
                                rec.get("schedule_id")
                                    .map(value_to_string)
                                    .unwrap_or_default(),
                            ),
                        );
                        obj.insert("op_gacha_type".into(), Value::String(op_gt));
                        obj.insert("gacha_type".into(), Value::String(pool_key.clone()));
                        obj.insert(
                            "item_id".into(),
                            Value::String(
                                rec.get("item_id").map(value_to_string).unwrap_or_default(),
                            ),
                        );
                        obj.insert("item_type".into(), Value::String(item_type_str(rec)));
                        obj.insert("name".into(), Value::String(name.clone()));
                        obj.insert("item_name".into(), Value::String(name));
                        obj.insert("rank_type".into(), Value::String(item_rank_str(rec)));
                        obj.insert("time".into(), Value::String(time));
                        obj.insert("count".into(), Value::String("1".to_string()));
                        if let Some(r) = rec.get("region").and_then(|v| v.as_str()) {
                            obj.insert("region".into(), Value::String(r.to_string()));
                        }
                        if let Some(u) = rec.get("is_up").map(value_to_string).filter(|s| !s.is_empty()) {
                            obj.insert("is_up".into(), Value::String(u));
                        }
                        grouped.entry(pool_key).or_default().push(Value::Object(obj));
                    }
                    GameId::Starrail | GameId::Zzz => {
                        let pool_key = rec
                            .get("gacha_type")
                            .map(value_to_string)
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "1".to_string());
                        let iid = rec
                            .get("item_id")
                            .map(value_to_string)
                            .unwrap_or_default();
                        let mut name = item_name(rec);
                        let mut itype = item_type_str(rec);
                        let mut rank = item_rank_str(rec);
                        if (name.is_empty() || itype.is_empty() || rank.is_empty()) && !iid.is_empty()
                            && let Some(resolved) = id_maps.lookup_item(game, &lang, &iid).await
                        {
                            if name.is_empty() {
                                name = resolved.name;
                            }
                            if itype.is_empty() {
                                itype = resolved.item_type;
                            }
                            if rank.is_empty() {
                                rank = resolved.rank_type;
                            }
                        }
                        let raw_time = item_time(rec);
                        let time = if game == GameId::Zzz {
                            convert_time_zone(&raw_time, src_tz, target_tz)
                        } else {
                            raw_time
                        };
                        let obj = json!({
                            "id": item_id(rec),
                            "item_id": iid,
                            "item_type": itype,
                            "name": name,
                            "rank_type": rank,
                            "time": time,
                            "gacha_id": rec.get("gacha_id").map(value_to_string).unwrap_or_default(),
                            "gacha_type": pool_key,
                            "count": rec.get("count").map(value_to_string).filter(|s| !s.is_empty()).unwrap_or_else(|| "1".to_string())
                        });
                        grouped.entry(pool_key).or_default().push(obj);
                    }
                    _ => {}
                }
            }

            let mut incoming = AccountData {
                uid,
                lang: lang.clone(),
                time: now_ms(),
                deleted: false,
                region: None,
                region_time_zone: target_tz.or(src_tz),
                type_map: get_gacha_type_map(game, &lang),
                result: grouped.into_iter().collect(),
            };
            if game == GameId::Beyond {
                normalize_beyond_account_pools(&mut incoming);
            }
            commit_imported_account(game, incoming, store, imported)?;
        }
    }

    Ok(())
}

fn import_uigf_v30(
    val: &Value,
    store: &mut AccountStore,
    default_lang: &str,
    imported: &mut Vec<(GameId, String)>,
) -> Result<(), String> {
    let info = val
        .get("info")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "UIGF v3.0 missing info".to_string())?;
    let uid = info
        .get("uid")
        .map(value_to_string)
        .unwrap_or_default()
        .trim()
        .to_string();
    if uid.is_empty() {
        return Err("UIGF v3.0 missing uid".to_string());
    }
    let lang = info
        .get("lang")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(default_lang)
        .to_string();
    let tz = info
        .get("region_time_zone")
        .and_then(|v| v.as_i64())
        .map(|n| n as i32);
    let list = val
        .get("list")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "UIGF v3.0 missing list".to_string())?;

    let mut grouped: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for rec in list {
        let raw_gt = rec
            .get("gacha_type")
            .map(value_to_string)
            .unwrap_or_else(|| "301".to_string());
        let pool_key = rec
            .get("uigf_gacha_type")
            .map(value_to_string)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if raw_gt == "400" {
                    "301".to_string()
                } else {
                    raw_gt.clone()
                }
            });
        let rank_num: i64 = item_rank_str(rec).parse().unwrap_or(3);
        let tuple = json!([
            item_time(rec),
            item_name(rec),
            item_type_str(rec),
            rank_num,
            raw_gt,
            item_id(rec)
        ]);
        grouped.entry(pool_key).or_default().push(tuple);
    }

    let incoming = AccountData {
        uid,
        lang: lang.clone(),
        time: now_ms(),
        deleted: false,
        region: None,
        region_time_zone: tz,
        type_map: get_gacha_type_map(GameId::Genshin, &lang),
        result: grouped.into_iter().collect(),
    };
    commit_imported_account(GameId::Genshin, incoming, store, imported)
}

async fn import_srgf_v10(
    val: &Value,
    store: &mut AccountStore,
    id_maps: &IdMapStore,
    default_lang: &str,
    custom_id_mirrors: Option<&[String]>,
    imported: &mut Vec<(GameId, String)>,
) -> Result<(), String> {
    let info = val
        .get("info")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "SRGF v1.0 missing info".to_string())?;
    let uid = info
        .get("uid")
        .map(value_to_string)
        .unwrap_or_default()
        .trim()
        .to_string();
    if uid.is_empty() {
        return Err("SRGF v1.0 missing uid".to_string());
    }
    let lang = info
        .get("lang")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(default_lang)
        .to_string();
    let tz = info
        .get("region_time_zone")
        .and_then(|v| v.as_i64())
        .map(|n| n as i32);
    let list = val
        .get("list")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let needed_ids: Vec<String> = list
        .iter()
        .filter_map(|rec| {
            let missing = item_name(rec).is_empty()
                || item_type_str(rec).is_empty()
                || item_rank_str(rec).is_empty();
            let iid = rec.get("item_id").map(value_to_string).unwrap_or_default();
            if missing && !iid.is_empty() {
                Some(iid)
            } else {
                None
            }
        })
        .collect();
    if !needed_ids.is_empty() {
        id_maps
            .ensure_for_records(GameId::Starrail, &lang, &needed_ids, custom_id_mirrors)
            .await;
    }

    let mut grouped: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for rec in &list {
        let pool_key = rec
            .get("gacha_type")
            .map(value_to_string)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "1".to_string());
        let iid = rec
            .get("item_id")
            .map(value_to_string)
            .unwrap_or_default();
        let mut name = item_name(rec);
        let mut itype = item_type_str(rec);
        let mut rank = item_rank_str(rec);
        if (name.is_empty() || itype.is_empty() || rank.is_empty()) && !iid.is_empty()
            && let Some(resolved) = id_maps.lookup_item(GameId::Starrail, &lang, &iid).await
        {
            if name.is_empty() {
                name = resolved.name;
            }
            if itype.is_empty() {
                itype = resolved.item_type;
            }
            if rank.is_empty() {
                rank = resolved.rank_type;
            }
        }
        grouped.entry(pool_key.clone()).or_default().push(json!({
            "id": item_id(rec),
            "item_id": iid,
            "item_type": itype,
            "name": name,
            "rank_type": rank,
            "time": item_time(rec),
            "gacha_id": rec.get("gacha_id").map(value_to_string).unwrap_or_default(),
            "gacha_type": pool_key,
            "count": rec.get("count").map(value_to_string).filter(|s| !s.is_empty()).unwrap_or_else(|| "1".to_string())
        }));
    }

    let incoming = AccountData {
        uid,
        lang: lang.clone(),
        time: now_ms(),
        deleted: false,
        region: None,
        region_time_zone: tz,
        type_map: get_gacha_type_map(GameId::Starrail, &lang),
        result: grouped.into_iter().collect(),
    };
    commit_imported_account(GameId::Starrail, incoming, store, imported)
}

#[allow(dead_code)]
fn _unused_hashmap_check() -> HashMap<String, String> {
    HashMap::new()
}
