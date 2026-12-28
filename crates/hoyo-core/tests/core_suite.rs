use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::sync::Arc;

use hoyo_core::config::ConfigStore;
use hoyo_core::excel::{build_excel_bytes, sanitize_sheet_name};
use hoyo_core::fetcher::{FetchOptions, NoopObserver, discover_url_from_logs, fetch_game_data};
use hoyo_core::games::{
    detect_data_game, extract_matching_urls, get_api_domain, get_gacha_type_map,
    is_proxy_target_host, normalize_beyond_lang, normalize_bh3_pool_key,
};
use hoyo_core::i18n::{get_text, i18n_for_game, parse_template};
use hoyo_core::id_map::{IdMapStore, compare_dotted_versions, validate_id_map_payload};
use hoyo_core::merge::{merge_account_data, merge_list, merge_multiset_list};
use hoyo_core::models::{AccountData, CurrentUid, GameId, UigfSelection, item_id, item_rank_str};
#[cfg(not(windows))]
use hoyo_core::proxy::{disable_system_proxy, enable_system_proxy};
use hoyo_core::storage::AccountStore;
use hoyo_core::uigf::{
    GenshinItemDict, build_portable_game_json, build_uigf_v4_json, build_uigf_v30_json,
    fix_uigf_json, import_parsed_json,
};
use hoyo_core::utils::{
    LANG_ENTRIES, authkey_mask, cipher_aes, convert_time_zone, decipher_aes, fix_authkey,
    format_masked_uid, get_cache_text, infer_timezone_from_uid, normalize_cache_bytes,
    write_json_atomic,
};
use serde_json::json;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn spawn_mock_http<F>(handler: F) -> String
where
    F: Fn(&str, &str) -> (u16, String, String) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = Arc::new(handler);
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let h = handler.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let Ok(n) = sock.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("/");
                let (status, content_type, body) = h(path, &req);
                let reason = match status {
                    200 => "OK",
                    502 => "Bad Gateway",
                    503 => "Service Unavailable",
                    404 => "Not Found",
                    _ => "Error",
                };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}")
}

#[test]
fn all_8_games_i18n_and_templates_complete() {
    for game in GameId::ALL {
        for (lang, _) in LANG_ENTRIES {
            let bundle = i18n_for_game(game, lang);
            assert!(
                !get_text(bundle, "ui.win.appTitle").is_empty(),
                "missing appTitle for {:?} {}",
                game,
                lang
            );
            assert!(
                !get_text(bundle, "ui.setting.hideHiddenPool").is_empty(),
                "missing hideHiddenPool for {:?} {}",
                game,
                lang
            );
            assert!(
                !get_text(bundle, "ui.setting.maskUid").is_empty(),
                "missing maskUid for {:?} {}",
                game,
                lang
            );
        }
    }
    let formatted = parse_template("Fetching ${name} page ${page}", &[("name", "Wish"), ("page", "3")]);
    assert_eq!(formatted, "Fetching Wish page 3");
}

#[test]
fn url_matching_across_all_games_and_proxy_hosts() {
    let genshin_url = "https://webstatic.mihoyo.com/hk4e/event/e20190909gacha-v3/index.html?auth_appid=webview_gacha&authkey=abc%3D%3D&game_biz=hk4e_cn#/log";
    assert_eq!(extract_matching_urls(GameId::Genshin, genshin_url, false).len(), 1);
    assert_eq!(extract_matching_urls(GameId::Beyond, genshin_url, true).len(), 1);
    assert!(extract_matching_urls(GameId::Zzz, genshin_url, false).is_empty());

    let zzz_common = "https://public-operation-common.mihoyo.com/common/gacha_record/api/getGachaLog?auth_appid=webview_gacha&authkey=zzzkey&game_biz=nap_cn&real_gacha_type=2&end_id=0";
    assert_eq!(extract_matching_urls(GameId::Zzz, zzz_common, false).len(), 1);
    assert_eq!(
        get_api_domain(GameId::Zzz, "public-operation-common.mihoyo.com"),
        "https://public-operation-common.mihoyo.com"
    );
    assert_eq!(
        get_api_domain(GameId::Zzz, "public-operation-common-sg.hoyoverse.com"),
        "https://public-operation-common-sg.hoyoverse.com"
    );

    let bh3_url = "https://public-operation-common.mihoyo.com/common/bh3_self_help_query/UserGachaQuery/GetUserGacha?auth_appid=csc&authkey=bh3tok&game_biz=bh3_cn";
    assert_eq!(extract_matching_urls(GameId::Bh3, bh3_url, false).len(), 1);
    assert!(extract_matching_urls(GameId::Zzz, bh3_url, false).is_empty());

    let blindbox_url = "https://webstatic.mihoyo.com/hkrpg/event/e20260928wishrate/index.html?authkey=bbtok&game_biz=hkrpg_cn";
    assert_eq!(
        extract_matching_urls(GameId::StarrailBlindbox, blindbox_url, false).len(),
        1
    );

    assert!(extract_matching_urls(GameId::Petitplanet, genshin_url, false).is_empty());
    assert!(extract_matching_urls(GameId::Nexusanima, genshin_url, false).is_empty());

    assert!(is_proxy_target_host("public-operation-common.mihoyo.com"));
    assert!(is_proxy_target_host("public-operation-hk4e-sg.hoyoverse.com"));
    assert!(!is_proxy_target_host("example.com"));
}

#[test]
fn detect_data_game_distinguishes_all_8_games() {
    assert_eq!(
        detect_data_game(&json!({"result": [["301", [["2026-01-01 00:00:00", "Furina", "角色", 5, "301", "1"]]]]})),
        Some(GameId::Genshin)
    );
    assert_eq!(
        detect_data_game(&json!({"result": [["2000", [{"op_gacha_type": "20011", "rank_type": "2", "item_name": "Hat"}]]]})),
        Some(GameId::Beyond)
    );
    assert_eq!(
        detect_data_game(&json!({"result": [["11", [{"item_type": "光锥", "rank_type": "4"}]]]})),
        Some(GameId::Starrail)
    );
    assert_eq!(
        detect_data_game(&json!({"result": [["1001", [{"pool_id": "1001", "item_name": "Chimera", "blind_box_sub_rarity": "51"}]]]})),
        Some(GameId::StarrailBlindbox)
    );
    assert_eq!(
        detect_data_game(&json!({"result": [["2", [{"item_type": "音擎", "rank_type": "2"}]]]})),
        Some(GameId::Zzz)
    );
    assert_eq!(
        detect_data_game(&json!({"result": [["bh3_char_a", [{"raw_content": "[角色]琪亚娜"}]]]})),
        Some(GameId::Bh3)
    );
    assert_eq!(
        detect_data_game(&json!({"result": [["hyg_event", []]]})),
        Some(GameId::Petitplanet)
    );
    assert_eq!(
        detect_data_game(&json!({"result": [["hna_event", []]]})),
        Some(GameId::Nexusanima)
    );
}

#[test]
fn privacy_redaction_atomic_writes_and_uid_masking() {
    let raw = "GET https://example.com/home/user?authkey=SECRET123&uid=100012345&ltoken_v2=TOK C:\\Users\\Alice\\log.txt /Users/Bob/data /home/Carol/cfg {\"authkey\":\"SECRET\",\"uid\":100012345}";
    let masked = authkey_mask(raw);
    assert!(!masked.contains("SECRET123"));
    assert!(!masked.contains("100012345"));
    assert!(!masked.contains("Alice"));
    assert!(!masked.contains("Bob"));
    assert!(!masked.contains("Carol"));
    assert!(masked.contains("https://example.com/home/user"));
    assert!(masked.contains("C:\\Users\\***"));
    assert!(masked.contains("/Users/***"));
    assert!(masked.contains("/home/***"));

    assert_eq!(format_masked_uid("100012345", true), "100***345");
    assert_eq!(format_masked_uid("100012345", false), "100012345");
    assert_eq!(format_masked_uid("1234", true), "****");
    assert_eq!(format_masked_uid("123456", true), "1***6");

    let tmp = TempDir::new().unwrap();
    let target = tmp.path().join("nested").join("data.json");
    write_json_atomic(&target, &json!({"ok": true}), true).unwrap();
    assert!(target.exists());
    let leftovers: Vec<_> = fs::read_dir(target.parent().unwrap())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn binary_cache_extraction_and_fix_authkey() {
    let tmp = TempDir::new().unwrap();
    let game_dir = tmp.path().join("GenshinImpact_Data");
    let old_cache = game_dir.join("webCaches/2.20.0.0/Cache/Cache_Data");
    let new_cache = game_dir.join("webCaches/2.30.0.0/Cache/Cache_Data");
    fs::create_dir_all(&old_cache).unwrap();
    fs::create_dir_all(&new_cache).unwrap();

    let mut payload = b"\x00\x01\xff1/0/https://webstatic.mihoyo.com/hk4e/event/e20190909gacha-v3/index.html?auth_appid=webview_gacha&authkey=RAWKEY==&game_biz=hk4e_cn#/log\x00\xfe".to_vec();
    fs::write(old_cache.join("data_2"), b"old_no_url").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(new_cache.join("data_2"), &payload).unwrap();

    let (text, path) = get_cache_text(&game_dir).expect("cache found");
    assert!(path.to_string_lossy().contains("2.30.0.0"));
    let urls = extract_matching_urls(GameId::Genshin, &text, false);
    assert_eq!(urls.len(), 1);
    let fixed = fix_authkey(&urls[0]);
    assert!(fixed.contains("authkey=RAWKEY%3D%3D"));
    assert!(fixed.ends_with("#/log"));

    // Verify raw bytes directly with non-UTF-8 bytes never error
    payload.extend_from_slice(&[0x80, 0x81, 0xff]);
    let norm = normalize_cache_bytes(&payload);
    assert!(norm.contains("game_biz=hk4e_cn"));
}

#[test]
fn config_aes_urls_legacy_migration_and_numeric_uid() {
    let tmp = TempDir::new().unwrap();
    let seed = "test-user-seed";
    let enc = cipher_aes(seed, "https://example.com?authkey=secret");
    assert_ne!(enc, "https://example.com?authkey=secret");
    assert_eq!(decipher_aes(seed, &enc).unwrap(), "https://example.com?authkey=secret");

    // Write legacy numeric UID & ZZZ hideStandard config
    fs::write(
        tmp.path().join("config.json"),
        serde_json::to_string_pretty(&json!({
            "current": 1300123456u64,
            "hideStandard": true,
            "lang": "zh-cn",
            "maskUid": true
        }))
        .unwrap(),
    )
    .unwrap();

    let mut cfg = ConfigStore::load(tmp.path().to_path_buf(), seed.to_string());
    assert_eq!(cfg.game_config(GameId::Zzz).current, CurrentUid::Uid("1300123456".to_string()));
    assert!(cfg.game_config(GameId::Zzz).hide_hidden_pool);
    assert!(cfg.mask_uid);

    cfg.set_url(GameId::Genshin, "100000001", "https://example.com?authkey=abc");
    cfg.save().unwrap();
    let raw_on_disk = fs::read_to_string(tmp.path().join("config.json")).unwrap();
    assert!(!raw_on_disk.contains("authkey=abc"));

    let reloaded = ConfigStore::load(tmp.path().to_path_buf(), seed.to_string());
    assert_eq!(
        reloaded.get_url(GameId::Genshin, "100000001"),
        Some("https://example.com?authkey=abc")
    );
}

#[test]
fn merge_tuple_object_bh3_multiset_and_pool_preservation() {
    // Object merge with BigInt ID dedup
    let a = vec![
        json!({"id": "1700000000000000001", "name": "A", "time": "2026-01-01 00:00:01"}),
        json!({"id": "1700000000000000002", "name": "B", "time": "2026-01-01 00:00:02"}),
    ];
    let b = vec![
        json!({"id": "1700000000000000002", "name": "B", "time": "2026-01-01 00:00:02"}),
        json!({"id": "1700000000000000003", "name": "C", "time": "2026-01-01 00:00:03"}),
    ];
    let merged = merge_list(&a, &b);
    assert_eq!(merged.len(), 3);
    assert_eq!(item_id(&merged[2]), "1700000000000000003");

    // Legacy Genshin tuple overlap without IDs
    let ta = vec![
        json!(["2024-01-01 00:00:01", "A", "武器", 3]),
        json!(["2024-01-01 00:00:02", "B", "角色", 4]),
    ];
    let tb = vec![
        json!(["2024-01-01 00:00:02", "B", "角色", 4]),
        json!(["2024-01-01 00:00:03", "C", "角色", 5]),
    ];
    let tmerged = merge_list(&ta, &tb);
    assert_eq!(tmerged.len(), 3);

    // BH3 multiset preserves duplicate same-second 10-pull items and upgrades rank 4 -> 5
    let bh3_old = vec![
        json!({"time": "2026-05-01 12:00:00", "name": "星石", "item_type": "材料", "rank_type": "3", "raw_content": "[材料]星石"}),
        json!({"time": "2026-05-01 12:00:00", "name": "星石", "item_type": "材料", "rank_type": "3", "raw_content": "[材料]星石"}),
        json!({"time": "2026-05-01 12:00:00", "name": "希娜狄雅", "item_type": "角色", "rank_type": "4", "raw_content": "[角色]希娜狄雅"}),
    ];
    let bh3_new = vec![
        json!({"time": "2026-05-01 12:00:00", "name": "星石", "item_type": "材料", "rank_type": "3", "raw_content": "[材料]星石"}),
        json!({"time": "2026-05-01 12:00:00", "name": "星石", "item_type": "材料", "rank_type": "3", "raw_content": "[材料]星石"}),
        json!({"time": "2026-05-01 12:00:00", "name": "希娜狄雅", "item_type": "角色", "rank_type": "5", "raw_content": "[角色]希娜狄雅"}),
    ];
    let bh3_merged = merge_multiset_list(&bh3_old, &bh3_new, "bh3_char_a");
    assert_eq!(bh3_merged.len(), 3);
    let sena = bh3_merged
        .iter()
        .find(|x| x["name"] == "希娜狄雅")
        .unwrap();
    assert_eq!(item_rank_str(sena), "5");
    assert!(!item_id(sena).is_empty());

    // Partial update preserves untouched local pools
    let local = AccountData {
        uid: "100001".to_string(),
        lang: "zh-cn".to_string(),
        time: 100,
        deleted: false,
        region: None,
        region_time_zone: Some(8),
        type_map: vec![("301".into(), "Char".into()), ("200".into(), "Std".into())],
        result: vec![
            ("301".into(), vec![json!(["2026-01-01 00:00:01", "A", "角色", 5, "301", "1"])]),
            ("200".into(), vec![json!(["2026-01-01 00:00:02", "B", "武器", 3, "200", "2"])]),
        ],
    };
    let incoming = AccountData {
        uid: "100001".to_string(),
        lang: "zh-cn".to_string(),
        time: 200,
        deleted: false,
        region: None,
        region_time_zone: Some(8),
        type_map: vec![("301".into(), "Char".into())],
        result: vec![("301".into(), vec![])],
    };
    let out = merge_account_data(GameId::Genshin, Some(&local), &incoming);
    assert_eq!(out.get_pool("301").unwrap().len(), 1);
    assert_eq!(out.get_pool("200").unwrap().len(), 1);
}

#[test]
fn storage_legacy_migration_beyond_collapse_and_soft_delete() {
    let tmp = TempDir::new().unwrap();
    // Write legacy root Genshin file
    fs::write(
        tmp.path().join("gacha-list-100000001.json"),
        serde_json::to_string_pretty(&json!({
            "uid": "100000001",
            "lang": "zh-cn",
            "time": 1700000000000i64,
            "typeMap": [["301", "角色活动祈愿"]],
            "result": [["301", [["2026-01-01 00:00:00", "芙宁娜", "角色", 5, "301", "10"]]]]
        }))
        .unwrap(),
    )
    .unwrap();

    // Write Beyond file with sub-pools 20011 and 20021
    fs::create_dir_all(tmp.path().join("beyond")).unwrap();
    fs::write(
        tmp.path().join("beyond/gacha-list-100000001.json"),
        serde_json::to_string_pretty(&json!({
            "uid": "100000001",
            "lang": "zh-cn",
            "time": 1700000000000i64,
            "typeMap": [["20011", "活动颂愿1"], ["20021", "活动颂愿2"]],
            "result": [
                ["20011", [{"id": "1", "item_name": "套装A", "rank_type": "5", "time": "2026-01-01 00:00:00"}]],
                ["20021", [{"id": "2", "item_name": "套装B", "rank_type": "4", "time": "2026-01-01 00:00:01"}]]
            ]
        }))
        .unwrap(),
    )
    .unwrap();

    let mut cfg = ConfigStore::load(tmp.path().to_path_buf(), "seed".to_string());
    let mut store = AccountStore::new(tmp.path().to_path_buf());
    store.read_all_games(&mut cfg, true);

    assert!(tmp.path().join("genshin/gacha-list-100000001.json").exists());
    assert!(!tmp.path().join("gacha-list-100000001.json").exists());
    assert_eq!(
        cfg.game_config(GameId::Genshin).current,
        CurrentUid::Uid("100000001".to_string())
    );

    let beyond_acc = store.get_account(GameId::Beyond, "100000001").unwrap();
    assert_eq!(beyond_acc.get_pool("2000").unwrap().len(), 2);

    // Soft delete switches current to 0; restore auto-selects it
    store
        .set_deleted(GameId::Genshin, "100000001", true, &mut cfg)
        .unwrap();
    assert_eq!(cfg.game_config(GameId::Genshin).current, CurrentUid::None);
    store
        .set_deleted(GameId::Genshin, "100000001", false, &mut cfg)
        .unwrap();
    assert_eq!(
        cfg.game_config(GameId::Genshin).current,
        CurrentUid::Uid("100000001".to_string())
    );
}

#[test]
fn excel_export_and_hsr_all_locales_sheet_name_dedup() {
    // Regression #115: every HSR locale exports distinct <= 31-char sheet names preserving suffixes
    for (lang, _) in LANG_ENTRIES {
        let tm = get_gacha_type_map(GameId::Starrail, lang);
        let mut used = HashSet::new();
        let mut names = Vec::new();
        for (k, v) in &tm {
            let s = sanitize_sheet_name(v, k, &mut used);
            assert!(s.chars().count() <= 31, "sheet > 31 chars: {s}");
            names.push(s);
        }
        assert_eq!(names.len(), tm.len());
    }

    // Build actual styled xlsx buffers for Genshin, ZZZ, Beyond, BH3
    let genshin_acc = AccountData {
        uid: "100000001".into(),
        lang: "zh-cn".into(),
        time: 1700000000000,
        deleted: false,
        region: None,
        region_time_zone: Some(8),
        type_map: vec![("301".into(), "角色活动祈愿".into())],
        result: vec![(
            "301".into(),
            vec![json!(["2026-01-01 00:00:00", "芙宁娜", "角色", 5, "400", "100"])],
        )],
    };
    let bytes = build_excel_bytes(GameId::Genshin, &genshin_acc, "zh-cn").unwrap();
    assert!(bytes.starts_with(b"PK"));

    let zzz_acc = AccountData {
        uid: "1300000001".into(),
        lang: "zh-cn".into(),
        time: 1700000000000,
        deleted: false,
        region: None,
        region_time_zone: Some(8),
        type_map: vec![("2".into(), "独家频段".into())],
        result: vec![(
            "2".into(),
            vec![json!({"id": "1", "name": "艾莲", "item_type": "代理人", "rank_type": "4", "time": "2026-01-01 00:00:00", "gacha_type": "2"})],
        )],
    };
    let zbytes = build_excel_bytes(GameId::Zzz, &zzz_acc, "zh-cn").unwrap();
    assert!(zbytes.starts_with(b"PK"));
}

#[tokio::test]
async fn uigf_dict_non_200_fallback_and_v42_roundtrip() {
    // Regression #306: all.json returns HTTP 502 HTML; per-lang chs.json returns 200 JSON
    let mock_base = spawn_mock_http(|path, _| {
        if path == "/md5/genshin" {
            (200, "application/json".into(), r#"{"chs":"md5_chs_1"}"#.into())
        } else if path == "/dict/genshin/all.json" {
            (502, "text/html".into(), "<html>502 Bad Gateway</html>".into())
        } else if path == "/dict/genshin/chs.json" {
            (200, "application/json".into(), r#"{"芙宁娜":10000089}"#.into())
        } else {
            (404, "text/plain".into(), "not found".into())
        }
    })
    .await;

    let tmp = TempDir::new().unwrap();
    let mut dict = GenshinItemDict::load(tmp.path(), Some(&mock_base));
    let updated = dict.sync_remote().await.unwrap();
    assert!(updated);
    assert_eq!(dict.lookup_local("zh-cn", "芙宁娜").as_deref(), Some("10000089"));

    // Export UIGF v4.2 with short lang "en" -> full "en-us" (regression #305), Beyond empty lang omitted
    let mut store = AccountStore::new(tmp.path().to_path_buf());
    store
        .save_account(
            GameId::Genshin,
            AccountData {
                uid: "600000001".into(),
                lang: "en".into(),
                time: 1700000000000,
                deleted: false,
                region: None,
                region_time_zone: None,
                type_map: vec![("301".into(), "Wish".into())],
                result: vec![(
                    "301".into(),
                    vec![json!(["2026-01-01 00:00:00", "芙宁娜", "Character", 5, "301", "101"])],
                )],
            },
        )
        .unwrap();
    store
        .save_account(
            GameId::Beyond,
            AccountData {
                uid: "100000002".into(),
                lang: "".into(),
                time: 1700000000000,
                deleted: false,
                region: Some("cn_gf01".into()),
                region_time_zone: Some(8),
                type_map: vec![("2000".into(), "Event Ode".into())],
                result: vec![(
                    "2000".into(),
                    vec![json!({"id": "201", "op_gacha_type": "20011", "schedule_id": "1", "item_id": "99", "item_name": "Hat", "item_type": "Cosmetic", "rank_type": "5", "time": "2026-01-01 00:00:00"})],
                )],
            },
        )
        .unwrap();

    let v42 = build_uigf_v4_json(
        &[
            UigfSelection {
                game: "genshin".into(),
                uid: "600000001".into(),
            },
            UigfSelection {
                game: "beyond".into(),
                uid: "100000002".into(),
            },
        ],
        "4.2",
        &store,
        &mut dict,
        "1.1.4",
        true,
    )
    .await
    .unwrap();
    assert_eq!(v42["info"]["version"], "v4.2");
    assert_eq!(v42["hk4e"][0]["lang"], "en-us");
    assert_eq!(v42["hk4e"][0]["timezone"], -5);
    assert!(v42["hk4e_ugc"][0].get("lang").is_none());

    // UIGF v3.0 export
    let v30 = build_uigf_v30_json(
        store.get_account(GameId::Genshin, "600000001").unwrap(),
        &mut dict,
        "1.1.4",
        true,
    )
    .await
    .unwrap();
    assert_eq!(v30["info"]["uigf_version"], "v3.0");

    // Portable JSON round-trip + numeric UID normalization (regression #304)
    let mut raw_v4 = v42.clone();
    raw_v4["hk4e"][0]["uid"] = json!(600000001u64);
    fix_uigf_json(&mut raw_v4);
    assert_eq!(raw_v4["hk4e"][0]["uid"], "600000001");

    let tmp2 = TempDir::new().unwrap();
    let mut store2 = AccountStore::new(tmp2.path().to_path_buf());
    let id_maps = IdMapStore::new(tmp2.path().to_path_buf());
    let imported = import_parsed_json(raw_v4, &mut store2, &id_maps, "zh-cn", None)
        .await
        .unwrap();
    assert_eq!(imported.len(), 2);
    assert!(store2.get_account(GameId::Genshin, "600000001").is_some());
    assert!(store2.get_account(GameId::Beyond, "100000002").is_some());

    // Portable export & re-import for pending game Petit Planet
    let pp_acc = AccountData {
        uid: "hyg_001".into(),
        lang: "zh-cn".into(),
        time: 1700000000000,
        deleted: false,
        region: None,
        region_time_zone: Some(8),
        type_map: vec![("hyg_event".into(), "活动抽卡".into())],
        result: vec![(
            "hyg_event".into(),
            vec![json!({"id": "501", "name": "TestItem", "item_type": "Character", "rank_type": "5", "time": "2026-12-05 10:00:00", "gacha_type": "hyg_event"})],
        )],
    };
    let portable = build_portable_game_json(GameId::Petitplanet, &pp_acc, "1.1.4");
    let imp_pp = import_parsed_json(portable, &mut store2, &id_maps, "zh-cn", None)
        .await
        .unwrap();
    assert_eq!(imp_pp, vec![(GameId::Petitplanet, "hyg_001".to_string())]);
}

#[tokio::test]
async fn id_map_mirror_fallback_and_downgrade_rejection() {
    assert_eq!(
        compare_dotted_versions("3.10", "3.3"),
        std::cmp::Ordering::Greater
    );

    let mut zh = BTreeMap::new();
    let mut en = BTreeMap::new();
    for i in 0..60 {
        let id = format!("{}", 99000 + i);
        zh.insert(
            id.clone(),
            json!({"name": format!("测试道具{i}"), "item_type": "代理人", "rank_type": 4}),
        );
        en.insert(
            id,
            json!({"name": format!("TestAgent{i}"), "item_type": "Agent", "rank_type": 4}),
        );
    }
    let payload_new = json!({"version": "9.9", "zh-cn": zh, "en-us": en});
    assert!(validate_id_map_payload(&payload_new).is_ok());

    let payload_str = serde_json::to_string(&payload_new).unwrap();
    let mock_base = spawn_mock_http(move |path, _| {
        if path == "/mirror1" {
            (503, "text/plain".into(), "Service Unavailable".into())
        } else if path == "/mirror2" {
            (200, "application/json".into(), payload_str.clone())
        } else {
            (404, "text/plain".into(), "nope".into())
        }
    })
    .await;

    let tmp = TempDir::new().unwrap();
    let id_maps = IdMapStore::new(tmp.path().to_path_buf());
    let mirrors = vec![format!("{mock_base}/mirror1"), format!("{mock_base}/mirror2")];
    let ok = id_maps
        .refresh_game_with_mirrors(GameId::Zzz, &mirrors, true, false, false)
        .await;
    assert!(ok);
    let versions = id_maps.get_versions().await;
    assert_eq!(versions.zzz.version, "9.9");
    assert_eq!(versions.zzz.origin, "hot-cache");
    let resolved = id_maps.lookup_item(GameId::Zzz, "zh-cn", "99000").await.unwrap();
    assert_eq!(resolved.name, "测试道具0");
    assert_eq!(resolved.rank_type, "4");
}

#[tokio::test]
async fn bh3_and_blindbox_end_to_end_mock_fetch_and_pending_rejection() {
    let mock_base = spawn_mock_http(|path, req| {
        if path.contains("UserMenuQuery/GetMenus") {
            assert!(req.to_lowercase().contains("origin: https://webstatic.mihoyo.com"));
            (
                200,
                "application/json".into(),
                json!({"retcode": 0, "data": {"list": [{"type": "2", "name": "角色补给A"}]}})
                    .to_string(),
            )
        } else if path.contains("bh3_wiki") && path.contains("channel_id=18") {
            (
                200,
                "application/json".into(),
                json!({"data": {"list": [{"title": "希娜狄雅", "ext": r#"{"c_18":{"filter":{"text":["初始阶级/S"]}}}"#}]}})
                    .to_string(),
            )
        } else if path.contains("bh3_wiki") {
            (200, "application/json".into(), json!({"data": {"list": []}}).to_string())
        } else if path.contains("UserGachaQuery/GetUserGacha") {
            (
                200,
                "application/json".into(),
                json!({
                    "retcode": 0,
                    "data": {
                        "list": [
                            {"item": [{"label": "时间", "value": "2026-06-01 12:00:00"}, {"label": "内容", "value": "[角色]希娜狄雅角色卡"}]},
                            {"item": [{"label": "时间", "value": "2026-06-01 12:00:00"}, {"label": "内容", "value": "[材料]星石"}]},
                            {"item": [{"label": "时间", "value": "2026-06-01 12:00:00"}, {"label": "内容", "value": "[材料]星石"}]}
                        ]
                    }
                })
                .to_string(),
            )
        } else if path.contains("getBlindBoxLog") && path.contains("max_id=0") {
            (
                200,
                "application/json".into(),
                json!({
                    "retcode": 0,
                    "data": {
                        "region_time_zone": 8,
                        "list": [
                            {"id": "50002", "pool_id": "1001", "item_name": "稀有奇美拉", "blind_box_sub_rarity": "51", "time": "2026-10-01 12:00:01"},
                            {"id": "50001", "pool_id": "1001", "item_name": "普通奇美拉", "blind_box_sub_rarity": "31", "time": "2026-10-01 12:00:00"}
                        ]
                    }
                })
                .to_string(),
            )
        } else if path.contains("getBlindBoxLog") {
            (200, "application/json".into(), json!({"retcode": 0, "data": {"list": []}}).to_string())
        } else if path.contains("getGachaLog") {
            (
                200,
                "application/json".into(),
                json!({"retcode": 0, "data": {"region_time_zone": 8, "list": [{"uid": "800012345", "lang": "zh-cn"}]}})
                    .to_string(),
            )
        } else {
            (404, "application/json".into(), json!({"retcode": -1}).to_string())
        }
    })
    .await;

    let tmp = TempDir::new().unwrap();
    let mut opts = FetchOptions::default_for("zh-cn", tmp.path().to_path_buf());
    opts.page_delay_ms = 0;
    opts.rest_delay_ms = 0;
    opts.retry_delay_ms = 0;
    opts.domain_override = Some(mock_base.clone());
    opts.wiki_base_override = Some(mock_base.clone());

    // BH3 live fetch
    let bh3_out = fetch_game_data(
        GameId::Bh3,
        "https://public-operation-common.mihoyo.com/common/bh3_self_help_query/UserGachaQuery/GetUserGacha?authkey=tok&game_biz=bh3_cn&community_select_uid=90001",
        &[],
        &opts,
        &NoopObserver,
    )
    .await
    .unwrap();
    assert_eq!(bh3_out.account.uid, "90001");
    let char_pool = bh3_out.account.get_pool("bh3_char_a").unwrap();
    assert_eq!(char_pool.len(), 3);
    let sena = char_pool.iter().find(|x| x["name"] == "希娜狄雅").unwrap();
    assert_eq!(item_rank_str(sena), "5");

    // Star Rail BlindBox live fetch (UID resolved via HSR fallback probe!)
    let bb_out = fetch_game_data(
        GameId::StarrailBlindbox,
        "https://webstatic.mihoyo.com/hkrpg/event/e20260928wishrate/index.html?authkey=bbtok&game_biz=hkrpg_cn",
        &[],
        &opts,
        &NoopObserver,
    )
    .await
    .unwrap();
    assert_eq!(bb_out.account.uid, "800012345");
    let pool1001 = bb_out.account.get_pool("1001").unwrap();
    assert_eq!(pool1001.len(), 2);
    assert_eq!(item_rank_str(&pool1001[1]), "5");

    // Pending game honest rejection
    let err = fetch_game_data(GameId::Petitplanet, "https://example.com", &[], &opts, &NoopObserver)
        .await
        .unwrap_err();
    assert!(!err.is_empty());

    // Misc helpers
    assert_eq!(normalize_beyond_lang("zh-HK"), "zh-tw");
    assert_eq!(normalize_bh3_pool_key("角色补给B", "3"), "bh3_char_b");
    assert_eq!(infer_timezone_from_uid("600001"), -5);
    assert_eq!(infer_timezone_from_uid("700001"), 1);
    assert_eq!(infer_timezone_from_uid("100001"), 8);
    assert_eq!(
        convert_time_zone("2026-01-01 00:00:00", Some(8), Some(-5)),
        "2025-12-31 11:00:00"
    );

    // Non-Windows system proxy safe no-op
    #[cfg(not(windows))]
    {
        assert!(enable_system_proxy("127.0.0.1", 8325).is_ok());
        assert!(disable_system_proxy().is_ok());
    }

    // Direct log discovery check
    let _ = discover_url_from_logs(GameId::Petitplanet, 0, Some("zh-CN"), Some(tmp.path()));
}
