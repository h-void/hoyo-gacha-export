use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::games::{
    Bh3WikiRankMap, LogReadMode, build_query_string, extract_matching_urls, format_local_lang,
    get_bh3_menus_url, get_bh3_request_headers, get_bh3_wiki_channel_url, get_default_type_map,
    get_fallback_uid_urls, get_gacha_log_url, get_gacha_type_map, get_log_entries,
    get_validation_url, is_valid_bh3_menu_name, map_blindbox_rarity, normalize_beyond_pool_key,
    normalize_bh3_pool_key, parse_and_clean_url, parse_bh3_api_record,
    parse_bh3_wiki_channel_items, resolve_bh3_rank, server_time_zone,
};
use crate::i18n::{get_text, i18n_for_game, parse_template};
use crate::merge::{merge_account_data, merge_multiset_list};
use crate::models::{AccountData, GameId, item_id, value_to_string};
use crate::proxy::{disable_system_proxy, is_system_proxy_started};
use crate::utils::{
    app_locale_string, convert_time_zone, get_cache_text, now_ms, resolve_user_home_path,
    write_json_atomic,
};

const WIKI_CACHE_TTL_MS: i64 = 24 * 60 * 60 * 1000;

pub trait FetchObserver: Send + Sync {
    fn on_status(&self, msg: &str);
    fn on_authkey_timeout(&self, timed_out: bool);
    fn on_error(&self, err: &str);
}

#[derive(Default)]
pub struct NoopObserver;

impl FetchObserver for NoopObserver {
    fn on_status(&self, _msg: &str) {}
    fn on_authkey_timeout(&self, _timed_out: bool) {}
    fn on_error(&self, _err: &str) {}
}

#[derive(Debug, Clone)]
pub struct DiscoveredUrl {
    pub url: String,
    pub cache_folder: Option<PathBuf>,
}

/// Scans game log files and Chromium `webCaches/.../data_2` files for the latest gacha URL.
pub fn discover_url_from_logs(
    game: GameId,
    log_type: i32,
    app_locale: Option<&str>,
    home_override: Option<&Path>,
) -> Option<DiscoveredUrl> {
    if game.is_pending() {
        return None;
    }
    let home = home_override
        .map(PathBuf::from)
        .unwrap_or_else(resolve_user_home_path);
    let locale = app_locale
        .map(|s| s.to_string())
        .unwrap_or_else(app_locale_string);
    let entries = get_log_entries(game, &home, log_type, &locale);

    let mut fallback_hit: Option<DiscoveredUrl> = None;

    for entry in entries {
        let Ok(raw_bytes) = fs::read(&entry.path) else {
            continue;
        };
        let log_text = String::from_utf8_lossy(&raw_bytes);

        match entry.mode {
            LogReadMode::Direct => {
                if let Some(u) = extract_matching_urls(game, &log_text, false).pop() {
                    return Some(DiscoveredUrl {
                        url: u,
                        cache_folder: None,
                    });
                }
                if fallback_hit.is_none()
                    && let Some(u) = extract_matching_urls(game, &log_text, true).pop()
                {
                    fallback_hit = Some(DiscoveredUrl {
                        url: u,
                        cache_folder: None,
                    });
                }
            }
            LogReadMode::Zzz => {
                if let Some(u) = extract_matching_urls(game, &log_text, false).pop() {
                    return Some(DiscoveredUrl {
                        url: u,
                        cache_folder: None,
                    });
                }
                if let Some(re_str) = entry.data_dir_regex
                    && let Ok(re) = Regex::new(re_str)
                    && let Some(caps) = re.captures(&log_text)
                    && let Some(parent) = caps.get(1)
                {
                    let game_path = PathBuf::from(parent.as_str()).join("ZenlessZoneZero_Data");
                    if let Some((cache_text, cache_file)) = get_cache_text(&game_path) {
                        let folder = cache_file
                            .parent()
                            .and_then(|p| p.parent())
                            .map(PathBuf::from);
                        if let Some(u) = extract_matching_urls(game, &cache_text, false).pop() {
                            return Some(DiscoveredUrl {
                                url: u,
                                cache_folder: folder,
                            });
                        }
                    }
                }
            }
            LogReadMode::Cache => {
                if let Some(re_str) = entry.data_dir_regex
                    && let Ok(re) = Regex::new(re_str)
                    && let Some(m) = re.find(&log_text)
                {
                    let game_path = PathBuf::from(m.as_str());
                    if let Some((cache_text, cache_file)) = get_cache_text(&game_path) {
                        let folder = cache_file
                            .parent()
                            .and_then(|p| p.parent())
                            .map(PathBuf::from);
                        if let Some(u) = extract_matching_urls(game, &cache_text, false).pop() {
                            return Some(DiscoveredUrl {
                                url: u,
                                cache_folder: folder,
                            });
                        }
                        if fallback_hit.is_none()
                            && let Some(u) = extract_matching_urls(game, &cache_text, true).pop()
                        {
                            fallback_hit = Some(DiscoveredUrl {
                                url: u,
                                cache_folder: folder,
                            });
                        }
                    }
                }
                // BH3 also allows matching URL directly from output_log.txt / Player.log
                if game == GameId::Bh3 {
                    if let Some(u) = extract_matching_urls(game, &log_text, false).pop() {
                        return Some(DiscoveredUrl {
                            url: u,
                            cache_folder: None,
                        });
                    }
                    if fallback_hit.is_none()
                        && let Some(u) = extract_matching_urls(game, &log_text, true).pop()
                    {
                        fallback_hit = Some(DiscoveredUrl {
                            url: u,
                            cache_folder: None,
                        });
                    }
                }
            }
        }
    }

    fallback_hit
}

pub fn build_api_url(game: GameId, raw_url: &str) -> Result<String, String> {
    if game.is_pending() {
        return Err("Game not yet released".to_string());
    }
    let (domain, pairs) = parse_and_clean_url(game, raw_url)?;
    let qs = build_query_string(&pairs);
    let default_key = game.default_order().first().copied().unwrap_or("1");
    Ok(get_gacha_log_url(game, &domain, default_key, &qs))
}

#[derive(Debug, Clone)]
pub struct FetchOptions {
    pub lang: String,
    pub fetch_full_history: bool,
    pub user_data_dir: PathBuf,
    pub page_delay_ms: u64,
    pub rest_delay_ms: u64,
    pub retry_delay_ms: u64,
    pub domain_override: Option<String>,
    pub wiki_base_override: Option<String>,
}

impl FetchOptions {
    pub fn default_for(lang: &str, user_data_dir: PathBuf) -> Self {
        Self {
            lang: lang.to_string(),
            fetch_full_history: false,
            user_data_dir,
            page_delay_ms: 300,
            rest_delay_ms: 1000,
            retry_delay_ms: 5000,
            domain_override: None,
            wiki_base_override: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FetchOutput {
    pub account: AccountData,
    pub normalized_url: String,
}

fn check_api_status(
    res: &Value,
    i18n: &Value,
    observer: &dyn FetchObserver,
) -> Result<(), (String, bool)> {
    let retcode = res.get("retcode").and_then(|v| v.as_i64()).unwrap_or(-1);
    if retcode == 0 {
        observer.on_authkey_timeout(false);
        return Ok(());
    }
    let msg = res
        .get("message")
        .and_then(|v| v.as_str())
        .unwrap_or("API error");
    let lower = msg.to_lowercase();
    let is_auth_timeout = retcode == -100 || retcode == -101 || lower.contains("authkey");
    if is_auth_timeout {
        observer.on_authkey_timeout(true);
        let text = get_text(i18n, "log.fetch.authTimeout");
        let display = if text.is_empty() { msg } else { text };
        observer.on_status(display);
        return Err((display.to_string(), true));
    }
    observer.on_status(msg);
    Err((msg.to_string(), false))
}

async fn get_json_with_proxy_fallback(
    client: &reqwest::Client,
    url: &str,
    headers: Option<(&str, &str)>,
) -> Result<Value, String> {
    let do_req = || {
        let mut req = client.get(url);
        if let Some((origin, referer)) = headers {
            req = req.header("Origin", origin).header("Referer", referer);
        }
        req.send()
    };

    match do_req().await {
        Ok(resp) => resp
            .json::<Value>()
            .await
            .map_err(|e| format!("JSON parse failed: {e}")),
        Err(err) => {
            let err_str = err.to_string();
            if (err_str.contains("proxy") || is_system_proxy_started()) && is_system_proxy_started()
            {
                let _ = disable_system_proxy();
                let resp = do_req().await.map_err(|e| e.to_string())?;
                return resp
                    .json::<Value>()
                    .await
                    .map_err(|e| format!("JSON parse failed: {e}"));
            }
            Err(err_str)
        }
    }
}

/// Validates URL & probes UID (including Beyond -> Genshin and BlindBox -> HSR fallback probes).
pub async fn try_get_uid(
    client: &reqwest::Client,
    game: GameId,
    domain: &str,
    qs: &str,
    i18n: &Value,
    observer: &dyn FetchObserver,
) -> Result<(Option<String>, Option<String>, Option<i32>, Value), String> {
    let val_url = get_validation_url(game, domain, qs);
    let res = get_json_with_proxy_fallback(client, &val_url, None).await?;
    if let Err((msg, _)) = check_api_status(&res, i18n, observer) {
        return Err(msg);
    }

    let extract_from_list = |v: &Value| -> (Option<String>, Option<String>, Option<i32>) {
        let data = v.get("data");
        let region_tz = data
            .and_then(|d| d.get("region_time_zone"))
            .and_then(|x| x.as_i64())
            .map(|n| n as i32);
        let region = data
            .and_then(|d| d.get("region"))
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let first = data
            .and_then(|d| d.get("list"))
            .and_then(|l| l.as_array())
            .and_then(|a| a.first());
        let uid = first
            .and_then(|item| item.get("uid"))
            .map(value_to_string)
            .filter(|s| !s.is_empty());
        let item_lang = first
            .and_then(|item| item.get("lang"))
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        (uid, item_lang.or(region), region_tz)
    };

    let (mut uid, mut lang_or_region, mut tz) = extract_from_list(&res);

    if uid.is_none() {
        for probe_url in get_fallback_uid_urls(game, domain, qs) {
            if let Ok(probe_res) = get_json_with_proxy_fallback(client, &probe_url, None).await {
                let (p_uid, p_lr, p_tz) = extract_from_list(&probe_res);
                if p_uid.is_some() {
                    uid = p_uid;
                    if lang_or_region.is_none() {
                        lang_or_region = p_lr;
                    }
                    if tz.is_none() {
                        tz = p_tz;
                    }
                    break;
                }
            }
        }
    }

    Ok((uid, lang_or_region, tz, res))
}

async fn load_bh3_wiki_rank_map(
    client: &reqwest::Client,
    user_data_dir: &Path,
    wiki_base_override: Option<&str>,
) -> Bh3WikiRankMap {
    let cache_path = user_data_dir.join("bh3").join("wiki-rank-cache.json");
    let now = now_ms();
    if let Ok(raw) = fs::read_to_string(&cache_path)
        && let Ok(cached) = serde_json::from_str::<Bh3WikiRankMap>(&raw)
        && cached.updated_at > 0
        && now - cached.updated_at < WIKI_CACHE_TTL_MS
        && (!cached.characters.is_empty() || !cached.weapons.is_empty())
    {
        return cached;
    }

    let mut map = Bh3WikiRankMap {
        updated_at: now,
        ..Default::default()
    };

    for cid in ["18", "20", "19"] {
        let url = match wiki_base_override {
            Some(base) => format!(
                "{}/common/blackboard/bh3_wiki/v1/home/content/list?app_sn=bh3_wiki&channel_id={cid}",
                base.trim_end_matches('/')
            ),
            None => get_bh3_wiki_channel_url(cid),
        };
        let Ok(resp) = client
            .get(&url)
            .timeout(Duration::from_secs(8))
            .send()
            .await
        else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(json_val) = resp.json::<Value>().await else {
            continue;
        };
        let parsed = parse_bh3_wiki_channel_items(cid, &json_val);
        match cid {
            "18" => map.characters = parsed,
            "20" => map.weapons = parsed,
            "19" => map.stigmata = parsed,
            _ => {}
        }
    }

    if !map.characters.is_empty() || !map.weapons.is_empty() || !map.stigmata.is_empty() {
        let _ = write_json_atomic(&cache_path, &map, false);
    }
    map
}

pub async fn fetch_game_data(
    game: GameId,
    raw_url: &str,
    local_accounts: &[(String, AccountData)],
    options: &FetchOptions,
    observer: &dyn FetchObserver,
) -> Result<FetchOutput, String> {
    let i18n = i18n_for_game(game, &options.lang);
    if game.is_pending() {
        let msg = get_text(i18n, "log.fetch.pending");
        let display = if msg.is_empty() {
            "This game is not yet released for live fetching."
        } else {
            msg
        };
        observer.on_status(display);
        return Err(display.to_string());
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;

    let (parsed_domain, mut pairs) = parse_and_clean_url(game, raw_url)?;
    let domain = options
        .domain_override
        .clone()
        .unwrap_or(parsed_domain);

    // Format local lang param if absent
    let has_lang = pairs.iter().any(|(k, v)| k == "lang" && !v.is_empty());
    if !has_lang {
        let formatted = format_local_lang(game, &options.lang);
        if !formatted.is_empty() {
            pairs.push(("lang".to_string(), formatted));
        }
    }

    let qs = build_query_string(&pairs);
    let normalized_url = format!("{domain}?{qs}");

    match game {
        GameId::Bh3 => {
            fetch_bh3_data(
                &client,
                &domain,
                &pairs,
                &qs,
                &normalized_url,
                local_accounts,
                options,
                i18n,
                observer,
            )
            .await
        }
        GameId::StarrailBlindbox => {
            fetch_blindbox_data(
                &client,
                &domain,
                &pairs,
                &qs,
                &normalized_url,
                local_accounts,
                options,
                i18n,
                observer,
            )
            .await
        }
        _ => {
            fetch_standard_data(
                &client,
                game,
                &domain,
                &pairs,
                &qs,
                &normalized_url,
                local_accounts,
                options,
                i18n,
                observer,
            )
            .await
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn fetch_standard_data(
    client: &reqwest::Client,
    game: GameId,
    domain: &str,
    pairs: &[(String, String)],
    qs: &str,
    normalized_url: &str,
    local_accounts: &[(String, AccountData)],
    options: &FetchOptions,
    i18n: &Value,
    observer: &dyn FetchObserver,
) -> Result<FetchOutput, String> {
    let (mut uid, mut detected_lang, mut region_tz, validation_res) =
        try_get_uid(client, game, domain, qs, i18n, observer).await?;

    let url_lang = pairs
        .iter()
        .find(|(k, _)| k == "lang")
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| options.lang.clone());
    let mut region = validation_res
        .get("data")
        .and_then(|d| d.get("region"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    let type_map = if game == GameId::Genshin {
        let mut tm = Vec::new();
        if let Some(list) = validation_res
            .get("data")
            .and_then(|d| d.get("gacha_type_list"))
            .and_then(|l| l.as_array())
        {
            for item in list {
                let k = item.get("key").map(value_to_string).unwrap_or_default();
                let n = item.get("name").map(value_to_string).unwrap_or_default();
                if !k.is_empty() && !n.is_empty() {
                    tm.push((k, n));
                }
            }
        }
        if tm.is_empty() {
            get_gacha_type_map(game, &url_lang)
        } else {
            tm
        }
    } else {
        let tm = get_gacha_type_map(game, &url_lang);
        if tm.is_empty() {
            get_default_type_map(game)
        } else {
            tm
        }
    };

    let local_tz = chrono::Local::now().offset().local_minus_utc() / 3600;
    let existing_account = uid
        .as_deref()
        .and_then(|u| local_accounts.iter().find(|(lu, _)| lu == u).map(|(_, a)| a));

    let mut fetched_result: Vec<(String, Vec<Value>)> = Vec::new();
    let param_key = game.query_param_key();
    let page_size = game.page_size();

    for (pool_key, pool_name) in &type_map {
        let local_last_id = existing_account
            .and_then(|a| a.get_pool(pool_key))
            .and_then(|l| l.last())
            .map(item_id)
            .filter(|s| !s.is_empty());

        let mut pool_items: Vec<Value> = Vec::new();
        let mut page = 1u32;
        let mut end_id = "0".to_string();

        loop {
            let status_tpl = get_text(i18n, "log.fetch.current");
            if !status_tpl.is_empty() {
                let status = parse_template(
                    status_tpl,
                    &[("name", pool_name), ("page", &page.to_string())],
                );
                observer.on_status(&status);
            }

            let base_url = get_gacha_log_url(game, domain, pool_key, qs);
            let req_url = if game == GameId::Genshin && end_id == "0" {
                format!("{base_url}&{param_key}={pool_key}&page={page}&size={page_size}")
            } else {
                format!(
                    "{base_url}&{param_key}={pool_key}&page={page}&size={page_size}&end_id={end_id}"
                )
            };

            let mut res_opt = None;
            for attempt in 1..=5 {
                match get_json_with_proxy_fallback(client, &req_url, None).await {
                    Ok(v) => match check_api_status(&v, i18n, observer) {
                        Ok(()) => {
                            res_opt = Some(v);
                            break;
                        }
                        Err((msg, true)) => return Err(msg),
                        Err((msg, false)) => {
                            if attempt == 5 {
                                return Err(msg);
                            }
                            if options.retry_delay_ms > 0 {
                                tokio::time::sleep(Duration::from_millis(options.retry_delay_ms))
                                    .await;
                            }
                        }
                    },
                    Err(e) => {
                        if attempt == 5 {
                            return Err(e);
                        }
                        if options.retry_delay_ms > 0 {
                            tokio::time::sleep(Duration::from_millis(options.retry_delay_ms)).await;
                        }
                    }
                }
            }

            let Some(res) = res_opt else {
                break;
            };
            let data_obj = res.get("data");
            if region_tz.is_none() {
                region_tz = data_obj
                    .and_then(|d| d.get("region_time_zone"))
                    .and_then(|x| x.as_i64())
                    .map(|n| n as i32);
            }
            if region.is_none() {
                region = data_obj
                    .and_then(|d| d.get("region"))
                    .and_then(|x| x.as_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string());
            }

            let list = data_obj
                .and_then(|d| d.get("list"))
                .and_then(|l| l.as_array())
                .cloned()
                .unwrap_or_default();
            if list.is_empty() {
                break;
            }

            let mut hit_existing = false;
            let pool_tz = region_tz
                .or_else(|| region.as_deref().and_then(|r| server_time_zone(game, r)));

            for raw_item in &list {
                if uid.is_none() {
                    let candidate_uid = raw_item
                        .get("uid")
                        .map(value_to_string)
                        .filter(|s| !s.is_empty());
                    if candidate_uid.is_some() {
                        uid = candidate_uid;
                    }
                }
                if detected_lang.is_none() {
                    let l = raw_item
                        .get("lang")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_string());
                    if l.is_some() {
                        detected_lang = l;
                    }
                }

                let rec_id = raw_item.get("id").map(value_to_string).unwrap_or_default();
                if !options.fetch_full_history
                    && let Some(last_id) = &local_last_id
                    && !rec_id.is_empty()
                    && &rec_id == last_id
                {
                    hit_existing = true;
                }

                let formatted = format_fetched_item(game, pool_key, raw_item, pool_tz, local_tz);
                pool_items.push(formatted);
            }

            if let Some(last) = list.last() {
                let next_end = last.get("id").map(value_to_string).unwrap_or_default();
                if next_end.is_empty() || next_end == end_id {
                    break;
                }
                end_id = next_end;
            } else {
                break;
            }

            if hit_existing {
                break;
            }

            if options.page_delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(options.page_delay_ms)).await;
            }
            if game != GameId::Starrail && page.is_multiple_of(10) && options.rest_delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(options.rest_delay_ms)).await;
            }
            page += 1;
        }

        pool_items.reverse();
        fetched_result.push((pool_key.clone(), pool_items));
    }

    let final_uid = uid.ok_or_else(|| {
        let msg = get_text(i18n, "log.fetch.noData");
        if msg.is_empty() {
            "No gacha history found for this URL".to_string()
        } else {
            msg.to_string()
        }
    })?;

    let final_lang = detected_lang.unwrap_or(url_lang);
    let incoming = AccountData {
        uid: final_uid.clone(),
        lang: final_lang,
        time: now_ms(),
        deleted: false,
        region,
        region_time_zone: if matches!(game, GameId::Zzz | GameId::Beyond) {
            Some(local_tz)
        } else {
            region_tz
        },
        type_map,
        result: fetched_result,
    };

    let existing = local_accounts
        .iter()
        .find(|(u, _)| u == &final_uid)
        .map(|(_, a)| a);
    let merged = merge_account_data(game, existing, &incoming);

    Ok(FetchOutput {
        account: merged,
        normalized_url: normalized_url.to_string(),
    })
}

fn format_fetched_item(
    game: GameId,
    pool_key: &str,
    raw: &Value,
    pool_tz: Option<i32>,
    local_tz: i32,
) -> Value {
    let raw_time = raw.get("time").map(value_to_string).unwrap_or_default();
    let time = if matches!(game, GameId::Zzz | GameId::Beyond) {
        convert_time_zone(&raw_time, pool_tz, Some(local_tz))
    } else {
        raw_time
    };
    let name = raw
        .get("name")
        .or_else(|| raw.get("item_name"))
        .map(value_to_string)
        .unwrap_or_default();
    let item_type = raw
        .get("item_type")
        .map(value_to_string)
        .unwrap_or_default();
    let rank_str = raw
        .get("rank_type")
        .map(value_to_string)
        .unwrap_or_default();
    let id = raw.get("id").map(value_to_string).unwrap_or_default();
    let gacha_type = raw
        .get("gacha_type")
        .map(value_to_string)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| pool_key.to_string());

    if game == GameId::Genshin {
        let rank_num: i64 = rank_str.parse().unwrap_or(3);
        return json!([time, name, item_type, rank_num, gacha_type, id]);
    }

    if game == GameId::Beyond {
        let op_gacha_type = raw
            .get("op_gacha_type")
            .map(value_to_string)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| gacha_type.clone());
        let normalized_pool = normalize_beyond_pool_key(&op_gacha_type);
        let mut obj = Map::new();
        obj.insert("id".into(), Value::String(id));
        obj.insert(
            "schedule_id".into(),
            Value::String(
                raw.get("schedule_id")
                    .map(value_to_string)
                    .unwrap_or_default(),
            ),
        );
        obj.insert("op_gacha_type".into(), Value::String(op_gacha_type));
        obj.insert("gacha_type".into(), Value::String(normalized_pool));
        obj.insert(
            "item_id".into(),
            Value::String(raw.get("item_id").map(value_to_string).unwrap_or_default()),
        );
        obj.insert("item_type".into(), Value::String(item_type));
        obj.insert("name".into(), Value::String(name.clone()));
        obj.insert("item_name".into(), Value::String(name));
        obj.insert("rank_type".into(), Value::String(rank_str));
        obj.insert("time".into(), Value::String(time));
        if let Some(r) = raw.get("region").and_then(|v| v.as_str()) {
            obj.insert("region".into(), Value::String(r.to_string()));
        }
        if let Some(u) = raw.get("is_up") {
            obj.insert("is_up".into(), Value::String(value_to_string(u)));
        }
        obj.insert(
            "count".into(),
            Value::String(
                raw.get("count")
                    .map(value_to_string)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "1".to_string()),
            ),
        );
        return Value::Object(obj);
    }

    // Star Rail / ZZZ standard object
    json!({
        "id": id,
        "item_id": raw.get("item_id").map(value_to_string).unwrap_or_default(),
        "item_type": item_type,
        "name": name,
        "rank_type": rank_str,
        "time": time,
        "gacha_id": raw.get("gacha_id").map(value_to_string).unwrap_or_default(),
        "gacha_type": gacha_type,
        "count": raw.get("count").map(value_to_string).filter(|s| !s.is_empty()).unwrap_or_else(|| "1".to_string())
    })
}

#[allow(clippy::too_many_arguments)]
async fn fetch_blindbox_data(
    client: &reqwest::Client,
    domain: &str,
    pairs: &[(String, String)],
    qs: &str,
    normalized_url: &str,
    local_accounts: &[(String, AccountData)],
    options: &FetchOptions,
    i18n: &Value,
    observer: &dyn FetchObserver,
) -> Result<FetchOutput, String> {
    let (mut uid, mut detected_lang, mut region_tz, _) = try_get_uid(
        client,
        GameId::StarrailBlindbox,
        domain,
        qs,
        i18n,
        observer,
    )
    .await?;

    let url_lang = pairs
        .iter()
        .find(|(k, _)| k == "lang")
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| options.lang.clone());
    let base_type_map = get_gacha_type_map(GameId::StarrailBlindbox, &url_lang);
    let default_pool_name = base_type_map
        .first()
        .map(|(_, n)| n.clone())
        .unwrap_or_else(|| "星际潮玩".to_string());

    let mut known_local_ids: HashSet<String> = HashSet::new();
    if let Some(u) = uid.as_deref()
        && let Some((_, acc)) = local_accounts.iter().find(|(lu, _)| lu == u)
    {
        for (_, items) in &acc.result {
            for item in items {
                let id = item_id(item);
                if !id.is_empty() {
                    known_local_ids.insert(id);
                }
            }
        }
    }

    let mut grouped: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut type_map = base_type_map;
    let mut max_id = "0".to_string();
    let mut page = 1u32;
    let base_url = get_gacha_log_url(GameId::StarrailBlindbox, domain, "1001", qs);

    loop {
        let status_tpl = get_text(i18n, "log.fetch.current");
        if !status_tpl.is_empty() {
            let status = parse_template(
                status_tpl,
                &[("name", &default_pool_name), ("page", &page.to_string())],
            );
            observer.on_status(&status);
        }

        let req_url = format!("{base_url}&page={page}&size=5&max_id={max_id}");
        let mut res_opt = None;
        for attempt in 1..=5 {
            match get_json_with_proxy_fallback(client, &req_url, None).await {
                Ok(v) => match check_api_status(&v, i18n, observer) {
                    Ok(()) => {
                        res_opt = Some(v);
                        break;
                    }
                    Err((msg, true)) => return Err(msg),
                    Err((msg, false)) => {
                        if attempt == 5 {
                            return Err(msg);
                        }
                        if options.retry_delay_ms > 0 {
                            tokio::time::sleep(Duration::from_millis(options.retry_delay_ms)).await;
                        }
                    }
                },
                Err(e) => {
                    if attempt == 5 {
                        return Err(e);
                    }
                    if options.retry_delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(options.retry_delay_ms)).await;
                    }
                }
            }
        }

        let Some(res) = res_opt else {
            break;
        };
        let data_obj = res.get("data");
        if region_tz.is_none() {
            region_tz = data_obj
                .and_then(|d| d.get("region_time_zone"))
                .and_then(|x| x.as_i64())
                .map(|n| n as i32);
        }
        let list = data_obj
            .and_then(|d| d.get("list"))
            .and_then(|l| l.as_array())
            .cloned()
            .unwrap_or_default();
        if list.is_empty() {
            break;
        }

        let mut hit_existing = false;
        for raw in &list {
            if uid.is_none() {
                let c_uid = raw
                    .get("uid")
                    .map(value_to_string)
                    .filter(|s| !s.is_empty());
                if c_uid.is_some() {
                    uid = c_uid;
                }
            }
            if detected_lang.is_none() {
                let l = raw
                    .get("lang")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string());
                if l.is_some() {
                    detected_lang = l;
                }
            }

            let rec_id = raw.get("id").map(value_to_string).unwrap_or_default();
            if !options.fetch_full_history && !rec_id.is_empty() && known_local_ids.contains(&rec_id)
            {
                hit_existing = true;
            }

            let pool_id = raw
                .get("pool_id")
                .map(value_to_string)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "1001".to_string());
            if !type_map.iter().any(|(k, _)| k == &pool_id) {
                type_map.push((pool_id.clone(), format!("{default_pool_name} ({pool_id})")));
            }
            let sub_rarity = raw
                .get("blind_box_sub_rarity")
                .map(value_to_string)
                .unwrap_or_default();
            let fallback_rank = raw
                .get("rank_type")
                .map(value_to_string)
                .unwrap_or_else(|| "3".to_string());
            let rank = map_blindbox_rarity(&sub_rarity, &fallback_rank);
            let name = raw
                .get("item_name")
                .or_else(|| raw.get("name"))
                .map(value_to_string)
                .unwrap_or_default();

            let item = json!({
                "id": rec_id,
                "pool_id": pool_id,
                "gacha_id": raw.get("gacha_id").map(value_to_string).unwrap_or_else(|| pool_id.clone()),
                "gacha_type": pool_id,
                "item_id": raw.get("item_id").map(value_to_string).unwrap_or_default(),
                "item_type": raw.get("item_type").map(value_to_string).unwrap_or_default(),
                "name": name,
                "item_name": name,
                "rank_type": rank,
                "blind_box_sub_rarity": sub_rarity,
                "pet_id": raw.get("pet_id").map(value_to_string).unwrap_or_default(),
                "chroma_appearance_id": raw.get("chroma_appearance_id").map(value_to_string).unwrap_or_default(),
                "pet_type": raw.get("pet_type").map(value_to_string).unwrap_or_default(),
                "time": raw.get("time").map(value_to_string).unwrap_or_default(),
                "count": raw.get("count").map(value_to_string).filter(|s| !s.is_empty()).unwrap_or_else(|| "1".to_string())
            });
            grouped.entry(pool_id).or_default().push(item);
        }

        if let Some(last) = list.last() {
            let next_max = last.get("id").map(value_to_string).unwrap_or_default();
            if next_max.is_empty() || next_max == max_id {
                break;
            }
            max_id = next_max;
        } else {
            break;
        }

        if hit_existing {
            break;
        }
        let delay = options.page_delay_ms.min(200);
        if delay > 0 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        if page.is_multiple_of(10) && options.rest_delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(options.rest_delay_ms)).await;
        }
        page += 1;
    }

    let final_uid = uid.ok_or_else(|| "No Star Rail BlindBox UID found".to_string())?;
    let mut result_vec = Vec::new();
    for (pool_id, mut items) in grouped {
        items.reverse();
        result_vec.push((pool_id, items));
    }

    let incoming = AccountData {
        uid: final_uid.clone(),
        lang: detected_lang.unwrap_or(url_lang),
        time: now_ms(),
        deleted: false,
        region: None,
        region_time_zone: region_tz,
        type_map,
        result: result_vec,
    };
    let existing = local_accounts
        .iter()
        .find(|(u, _)| u == &final_uid)
        .map(|(_, a)| a);
    let merged = merge_account_data(GameId::StarrailBlindbox, existing, &incoming);
    Ok(FetchOutput {
        account: merged,
        normalized_url: normalized_url.to_string(),
    })
}

#[derive(Debug, Clone)]
struct Bh3Menu {
    raw_type: String,
    name: String,
}

#[allow(clippy::too_many_arguments)]
async fn fetch_bh3_data(
    client: &reqwest::Client,
    domain: &str,
    pairs: &[(String, String)],
    qs: &str,
    normalized_url: &str,
    local_accounts: &[(String, AccountData)],
    options: &FetchOptions,
    i18n: &Value,
    observer: &dyn FetchObserver,
) -> Result<FetchOutput, String> {
    let headers = get_bh3_request_headers(domain);
    let mut explicit_menus: Vec<Bh3Menu> = Vec::new();
    let mut bare_menus: Vec<Bh3Menu> = Vec::new();
    let mut seen_types: HashSet<String> = HashSet::new();

    for probe_type in ["2", "3", "1", "4", "5", "6"] {
        let menu_url = get_bh3_menus_url(domain, qs, probe_type);
        let Ok(res) = get_json_with_proxy_fallback(client, &menu_url, Some(headers)).await else {
            continue;
        };
        let retcode = res.get("retcode").and_then(|v| v.as_i64()).unwrap_or(-1);
        if matches!(retcode, -100 | -101 | 1034 | 10035 | 10041) {
            observer.on_authkey_timeout(true);
            let msg = res
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("BH3 authkey expired or captcha required");
            observer.on_status(msg);
            return Err(msg.to_string());
        }
        if retcode != 0 {
            continue;
        }
        let list = res
            .get("data")
            .and_then(|d| d.get("list").or(Some(d)))
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for m in list {
            let raw_type = m
                .get("type")
                .or_else(|| m.get("id"))
                .map(value_to_string)
                .unwrap_or_default()
                .trim()
                .to_string();
            let name = m
                .get("name")
                .or_else(|| m.get("title"))
                .map(value_to_string)
                .unwrap_or_default()
                .trim()
                .to_string();
            if raw_type.is_empty() || !seen_types.insert(raw_type.clone()) {
                continue;
            }
            if is_valid_bh3_menu_name(&name, false) {
                explicit_menus.push(Bh3Menu { raw_type, name });
            } else if is_valid_bh3_menu_name(&name, true) {
                bare_menus.push(Bh3Menu { raw_type, name });
            }
        }
        if !explicit_menus.is_empty() {
            break;
        }
    }

    let menus = if !explicit_menus.is_empty() {
        explicit_menus
    } else if !bare_menus.is_empty() {
        bare_menus
    } else if let Some((_, init_type)) = pairs.iter().find(|(k, v)| k == "type" && !v.is_empty()) {
        vec![Bh3Menu {
            raw_type: init_type.clone(),
            name: format!("Supply {init_type}"),
        }]
    } else {
        return Err("No valid BH3 supply menus found".to_string());
    };

    let wiki_map = load_bh3_wiki_rank_map(
        client,
        &options.user_data_dir,
        options.wiki_base_override.as_deref(),
    )
    .await;

    let url_lang = pairs
        .iter()
        .find(|(k, _)| k == "lang")
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| options.lang.clone());
    let mut type_map = get_gacha_type_map(GameId::Bh3, &url_lang);
    let mut api_uid: Option<String> = None;
    let mut grouped: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let base_url = get_gacha_log_url(GameId::Bh3, domain, "", qs);

    for menu in &menus {
        let pool_key = normalize_bh3_pool_key(&menu.name, &menu.raw_type);
        if !type_map.iter().any(|(k, _)| k == &pool_key) {
            type_map.push((pool_key.clone(), menu.name.clone()));
        }

        let mut page = 1u32;
        loop {
            let status_tpl = get_text(i18n, "log.fetch.current");
            if !status_tpl.is_empty() {
                let status = parse_template(
                    status_tpl,
                    &[("name", &menu.name), ("page", &page.to_string())],
                );
                observer.on_status(&status);
            }

            let req_url = format!(
                "{base_url}&type={}&page={page}&size=20&end_id=0",
                menu.raw_type
            );
            let mut res_opt = None;
            for attempt in 1..=3 {
                match get_json_with_proxy_fallback(client, &req_url, Some(headers)).await {
                    Ok(v) => {
                        let rc = v.get("retcode").and_then(|x| x.as_i64()).unwrap_or(-1);
                        if matches!(rc, -100 | -101 | 1034 | 10035 | 10041) {
                            observer.on_authkey_timeout(true);
                            let msg = v
                                .get("message")
                                .and_then(|m| m.as_str())
                                .unwrap_or("BH3 authkey expired");
                            return Err(msg.to_string());
                        }
                        if rc == 0 {
                            res_opt = Some(v);
                            break;
                        }
                        if attempt == 3 {
                            break;
                        }
                        if options.retry_delay_ms > 0 {
                            tokio::time::sleep(Duration::from_millis(
                                options.retry_delay_ms.min(2000),
                            ))
                            .await;
                        }
                    }
                    Err(_) => {
                        if attempt == 3 {
                            break;
                        }
                        if options.retry_delay_ms > 0 {
                            tokio::time::sleep(Duration::from_millis(
                                options.retry_delay_ms.min(2000),
                            ))
                            .await;
                        }
                    }
                }
            }

            let Some(res) = res_opt else {
                break;
            };
            if api_uid.is_none() {
                api_uid = res
                    .get("data")
                    .and_then(|d| {
                        d.get("uid")
                            .or_else(|| d.get("game_uid"))
                            .or_else(|| d.get("role_id"))
                    })
                    .map(value_to_string)
                    .filter(|s| !s.is_empty());
            }

            let page_list = res
                .get("data")
                .and_then(|d| d.get("list"))
                .and_then(|l| l.as_array())
                .cloned()
                .unwrap_or_default();
            if page_list.is_empty() {
                break;
            }

            for entry in &page_list {
                let Some(parsed) = parse_bh3_api_record(entry) else {
                    continue;
                };
                let rank = if !parsed.rank_type.is_empty() {
                    parsed.rank_type.clone()
                } else {
                    resolve_bh3_rank(&parsed.item_type, &parsed.name, Some(&wiki_map)).to_string()
                };
                let rec = json!({
                    "id": "",
                    "gacha_type": pool_key,
                    "pool_name": menu.name,
                    "raw_type": menu.raw_type,
                    "time": parsed.time,
                    "name": parsed.name,
                    "item_type": parsed.item_type,
                    "rank_type": rank,
                    "raw_content": parsed.raw_content,
                    "count": "1"
                });
                grouped.entry(pool_key.clone()).or_default().push(rec);
            }

            // BH3 API returns 10 items per page even when size=20
            if page_list.len() < 10 {
                break;
            }
            let delay = options.page_delay_ms.min(150);
            if delay > 0 {
                tokio::time::sleep(Duration::from_millis(delay)).await;
            }
            if page.is_multiple_of(10) && options.rest_delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(options.rest_delay_ms)).await;
            }
            page += 1;
        }
    }

    let get_param = |key: &str| -> Option<String> {
        pairs
            .iter()
            .find(|(k, v)| k == key && !v.is_empty())
            .map(|(_, v)| v.clone())
    };
    let game_biz = get_param("game_biz").unwrap_or_else(|| "bh3_cn".to_string());
    let final_uid = get_param("community_select_uid")
        .or_else(|| get_param("uid"))
        .or_else(|| get_param("game_uid"))
        .or_else(|| get_param("role_id"))
        .or(api_uid)
        .unwrap_or_else(|| format!("{game_biz}_default"));

    let mut result_vec = Vec::new();
    for (pool_key, items) in grouped {
        let normalized = merge_multiset_list(&[], &items, &pool_key);
        result_vec.push((pool_key, normalized));
    }

    let incoming = AccountData {
        uid: final_uid.clone(),
        lang: url_lang,
        time: now_ms(),
        deleted: false,
        region: Some(game_biz),
        region_time_zone: None,
        type_map,
        result: result_vec,
    };

    let existing = local_accounts
        .iter()
        .find(|(u, _)| u == &final_uid)
        .map(|(_, a)| a);
    let merged = merge_account_data(GameId::Bh3, existing, &incoming);
    Ok(FetchOutput {
        account: merged,
        normalized_url: normalized_url.to_string(),
    })
}
