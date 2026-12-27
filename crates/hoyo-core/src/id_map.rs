use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Mutex;

use crate::models::{GameId, IdMapVersionEntry, IdMapVersionsPayload, value_to_string};
use crate::utils::{fix_local_lang, now_ms, write_json_atomic};

const TTL_MS: i64 = 24 * 60 * 60 * 1000;
const COOLDOWN_MS: i64 = 5 * 60 * 1000;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedIdMapFile {
    #[serde(rename = "fetchedAt")]
    fetched_at: i64,
    source: String,
    data: Value,
}

#[derive(Debug, Clone)]
struct GameIdMapState {
    data: Value,
    version: String,
    origin: String,
    fetched_at: i64,
    last_attempt_at: i64,
}

#[derive(Debug, Clone)]
pub struct ResolvedIdItem {
    pub name: String,
    pub item_type: String,
    pub rank_type: String,
}

pub fn compare_dotted_versions(a: &str, b: &str) -> Ordering {
    let parse_parts = |s: &str| -> Vec<u64> {
        s.trim()
            .trim_start_matches(['v', 'V'])
            .split('.')
            .map(|p| {
                let digits: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
                digits.parse::<u64>().unwrap_or(0)
            })
            .collect()
    };
    let pa = parse_parts(a);
    let pb = parse_parts(b);
    let len = pa.len().max(pb.len());
    for i in 0..len {
        let va = pa.get(i).copied().unwrap_or(0);
        let vb = pb.get(i).copied().unwrap_or(0);
        match va.cmp(&vb) {
            Ordering::Equal => continue,
            other => return other,
        }
    }
    Ordering::Equal
}

pub fn max_id_map_entry_count(val: &Value) -> usize {
    let Some(obj) = val.as_object() else {
        return 0;
    };
    obj.iter()
        .filter(|(k, _)| k.as_str() != "version")
        .filter_map(|(_, v)| v.as_object().map(|m| m.len()))
        .max()
        .unwrap_or(0)
}

pub fn validate_id_map_payload(val: &Value) -> Result<String, String> {
    let obj = val
        .as_object()
        .ok_or_else(|| "ID map root is not an object".to_string())?;
    let version = obj
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "ID map missing version string".to_string())?
        .to_string();
    if !obj.get("zh-cn").is_some_and(Value::is_object)
        || !obj.get("en-us").is_some_and(Value::is_object)
    {
        return Err("ID map missing zh-cn or en-us tables".to_string());
    }
    if max_id_map_entry_count(val) < 50 {
        return Err("ID map entry count below minimum threshold (50)".to_string());
    }
    Ok(version)
}

pub fn is_candidate_newer(candidate: &Value, current: &Value) -> bool {
    let Ok(cand_ver) = validate_id_map_payload(candidate) else {
        return false;
    };
    let cur_ver = current
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("0.0");
    match compare_dotted_versions(&cand_ver, cur_ver) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => max_id_map_entry_count(candidate) > max_id_map_entry_count(current),
    }
}

pub fn default_mirrors(game: GameId) -> Vec<String> {
    let g = game.as_str();
    vec![
        format!(
            "https://raw.githubusercontent.com/h-void/hoyo-gacha-export/main/src/games/{g}/idJson.json"
        ),
        format!(
            "https://cdn.jsdelivr.net/gh/h-void/hoyo-gacha-export@main/src/games/{g}/idJson.json"
        ),
    ]
}

#[derive(Clone)]
pub struct IdMapStore {
    user_data_dir: PathBuf,
    states: Arc<Mutex<BTreeMap<GameId, GameIdMapState>>>,
}

impl IdMapStore {
    pub fn new(user_data_dir: PathBuf) -> Self {
        let mut states = BTreeMap::new();
        for (game, raw) in [
            (
                GameId::Starrail,
                include_str!("../../../src/games/starrail/idJson.json"),
            ),
            (
                GameId::Zzz,
                include_str!("../../../src/games/zzz/idJson.json"),
            ),
        ] {
            let bundled: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
            let bundled_ver = bundled
                .get("version")
                .and_then(|v| v.as_str())
                .unwrap_or("0.0")
                .to_string();
            let mut state = GameIdMapState {
                data: bundled.clone(),
                version: bundled_ver,
                origin: "bundled".to_string(),
                fetched_at: 0,
                last_attempt_at: 0,
            };
            let cache_path = Self::cache_path_for(&user_data_dir, game);
            if let Ok(text) = fs::read_to_string(&cache_path)
                && let Ok(cached) = serde_json::from_str::<CachedIdMapFile>(&text)
                && let Ok(cver) = validate_id_map_payload(&cached.data)
                && (is_candidate_newer(&cached.data, &bundled)
                    || (compare_dotted_versions(&cver, &state.version) == Ordering::Equal
                        && max_id_map_entry_count(&cached.data)
                            >= max_id_map_entry_count(&bundled)))
            {
                state.data = cached.data;
                state.version = cver;
                state.origin = "hot-cache".to_string();
                state.fetched_at = cached.fetched_at;
            }
            states.insert(game, state);
        }
        Self {
            user_data_dir,
            states: Arc::new(Mutex::new(states)),
        }
    }

    fn cache_path_for(user_data_dir: &Path, game: GameId) -> PathBuf {
        user_data_dir.join(game.as_str()).join("idJson-cache.json")
    }

    pub async fn get_versions(&self) -> IdMapVersionsPayload {
        let guard = self.states.lock().await;
        let to_entry = |g: GameId| -> IdMapVersionEntry {
            guard
                .get(&g)
                .map(|s| IdMapVersionEntry {
                    version: s.version.clone(),
                    origin: s.origin.clone(),
                    fetched_at: s.fetched_at,
                })
                .unwrap_or(IdMapVersionEntry {
                    version: String::new(),
                    origin: "bundled".to_string(),
                    fetched_at: 0,
                })
        };
        IdMapVersionsPayload {
            starrail: to_entry(GameId::Starrail),
            zzz: to_entry(GameId::Zzz),
        }
    }

    pub async fn lookup_item(
        &self,
        game: GameId,
        lang: &str,
        item_id: &str,
    ) -> Option<ResolvedIdItem> {
        let guard = self.states.lock().await;
        let state = guard.get(&game)?;
        Self::lookup_in_value(&state.data, lang, item_id)
    }

    pub fn lookup_in_value(data: &Value, lang: &str, item_id: &str) -> Option<ResolvedIdItem> {
        let normalized_lang = fix_local_lang(lang).unwrap_or("en-us");
        let fallback_langs = [normalized_lang, "zh-cn", "en-us", "zh-tw", "ja-jp", "ko-kr"];
        for l in fallback_langs {
            if let Some(entry) = data.get(l).and_then(|tbl| tbl.get(item_id))
                && let Some(obj) = entry.as_object()
            {
                let name = obj
                    .get("name")
                    .map(value_to_string)
                    .unwrap_or_default();
                let item_type = obj
                    .get("item_type")
                    .map(value_to_string)
                    .unwrap_or_default();
                let rank_type = obj
                    .get("rank_type")
                    .map(value_to_string)
                    .unwrap_or_default();
                if !name.is_empty() || !item_type.is_empty() || !rank_type.is_empty() {
                    return Some(ResolvedIdItem {
                        name,
                        item_type,
                        rank_type,
                    });
                }
            }
        }
        None
    }

    pub async fn refresh_game_with_mirrors(
        &self,
        game: GameId,
        mirrors: &[String],
        force: bool,
        respect_ttl: bool,
        respect_cooldown: bool,
    ) -> bool {
        if !matches!(game, GameId::Starrail | GameId::Zzz) {
            return false;
        }
        let now = now_ms();
        {
            let mut guard = self.states.lock().await;
            let Some(st) = guard.get_mut(&game) else {
                return false;
            };
            if !force {
                if respect_ttl && st.fetched_at > 0 && now - st.fetched_at < TTL_MS {
                    return false;
                }
                if respect_cooldown && st.last_attempt_at > 0 && now - st.last_attempt_at < COOLDOWN_MS {
                    return false;
                }
            }
            st.last_attempt_at = now;
        }

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap_or_default();

        for url in mirrors {
            let Ok(resp) = client.get(url).send().await else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            let Ok(candidate) = resp.json::<Value>().await else {
                continue;
            };
            let Ok(cand_ver) = validate_id_map_payload(&candidate) else {
                continue;
            };

            let mut guard = self.states.lock().await;
            if let Some(st) = guard.get_mut(&game) {
                let cmp = compare_dotted_versions(&cand_ver, &st.version);
                let is_better = cmp == Ordering::Greater
                    || (cmp == Ordering::Equal
                        && max_id_map_entry_count(&candidate) >= max_id_map_entry_count(&st.data));
                if !is_better {
                    // Reject stale mirror downgrade
                    continue;
                }
                let updated = is_candidate_newer(&candidate, &st.data);
                let fetched_at = now_ms();
                st.fetched_at = fetched_at;
                if updated || st.origin == "hot-cache" {
                    st.data = candidate.clone();
                    st.version = cand_ver;
                    st.origin = "hot-cache".to_string();
                    let cache_file = CachedIdMapFile {
                        fetched_at,
                        source: url.clone(),
                        data: candidate,
                    };
                    let _ = write_json_atomic(
                        &Self::cache_path_for(&self.user_data_dir, game),
                        &cache_file,
                        false,
                    );
                }
                return true;
            }
        }
        false
    }

    pub async fn refresh_all(&self, force: bool, respect_ttl: bool) -> IdMapVersionsPayload {
        for game in [GameId::Starrail, GameId::Zzz] {
            let mirrors = default_mirrors(game);
            let _ = self
                .refresh_game_with_mirrors(game, &mirrors, force, respect_ttl, false)
                .await;
        }
        self.get_versions().await
    }

    pub async fn ensure_for_records(
        &self,
        game: GameId,
        lang: &str,
        item_ids: &[String],
        custom_mirrors: Option<&[String]>,
    ) {
        if !matches!(game, GameId::Starrail | GameId::Zzz) || item_ids.is_empty() {
            return;
        }
        let mut missing = false;
        {
            let guard = self.states.lock().await;
            if let Some(st) = guard.get(&game) {
                for id in item_ids {
                    if Self::lookup_in_value(&st.data, lang, id).is_none() {
                        missing = true;
                        break;
                    }
                }
            }
        }
        if missing {
            let mirrors = custom_mirrors
                .map(|m| m.to_vec())
                .unwrap_or_else(|| default_mirrors(game));
            let _ = self
                .refresh_game_with_mirrors(game, &mirrors, false, false, true)
                .await;
        }
    }
}
