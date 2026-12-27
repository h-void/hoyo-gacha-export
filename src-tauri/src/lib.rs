use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use chrono::Local;
use hoyo_core::check_latest_release;
use hoyo_core::config::ConfigStore;
use hoyo_core::excel::build_excel_bytes;
use hoyo_core::fetcher::{
    FetchObserver, FetchOptions, build_api_url, discover_url_from_logs, fetch_game_data,
};
use hoyo_core::i18n::{get_text, i18n_for_game, parse_template};
use hoyo_core::id_map::IdMapStore;
use hoyo_core::models::{
    CurrentUid, DataPayload, GameId, IdMapVersionsPayload, ImportDataPayload, PlainConfig,
    UigfSelection,
};
use hoyo_core::proxy::{
    SystemProxyGuard, capture_url_via_proxy, disable_system_proxy, enable_system_proxy,
    is_system_proxy_started,
};
use hoyo_core::storage::AccountStore;
use hoyo_core::uigf::{
    GenshinItemDict, build_portable_game_json, build_uigf_v4_json, build_uigf_v30_json,
    format_uigf_time_stamp_12, import_parsed_json,
};
use hoyo_core::utils::{
    append_masked_log, authkey_mask, lang_map_entries, local_ip, write_bytes_atomic,
    write_json_atomic, write_json_with_tabs,
};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use tokio::sync::{oneshot, watch};

struct AppState {
    config: Mutex<ConfigStore>,
    store: Mutex<AccountStore>,
    id_maps: IdMapStore,
    cache_folders: Mutex<HashMap<GameId, PathBuf>>,
    proxy_cancel: Mutex<Option<watch::Sender<bool>>>,
    user_data_dir: PathBuf,
    app_data_dir: PathBuf,
}

struct TauriFetchObserver {
    app: AppHandle,
    user_data_dir: PathBuf,
}

impl FetchObserver for TauriFetchObserver {
    fn on_status(&self, msg: &str) {
        let _ = self.app.emit("LOAD_DATA_STATUS", msg);
    }

    fn on_authkey_timeout(&self, timed_out: bool) {
        let _ = self.app.emit("AUTHKEY_TIMEOUT", timed_out);
    }

    fn on_error(&self, err: &str) {
        let masked = authkey_mask(err);
        append_masked_log(&self.user_data_dir, "ERROR", &masked);
        let _ = self.app.emit("ERROR", &masked);
    }
}

fn resolve_user_data_dir(app_data_dir: &std::path::Path) -> PathBuf {
    if let Ok(env_dir) = std::env::var("HOYO_USER_DATA_PATH")
        && !env_dir.trim().is_empty()
    {
        return PathBuf::from(env_dir);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        let sibling = exe_dir.join("userData");
        if sibling.is_dir() {
            let probe = sibling.join(".write-probe");
            if fs::write(&probe, b"").is_ok() {
                let _ = fs::remove_file(&probe);
                return sibling;
            }
        }
    }
    app_data_dir.join("userData")
}

async fn pick_save_path(
    app: &AppHandle,
    default_name: &str,
    filter_name: &str,
    extensions: &[&str],
) -> Result<Option<PathBuf>, String> {
    let (tx, rx) = oneshot::channel();
    let mut builder = app
        .dialog()
        .file()
        .set_file_name(default_name)
        .add_filter(filter_name, extensions);
    if let Ok(dl) = app.path().download_dir() {
        builder = builder.set_directory(dl);
    }
    builder.save_file(move |picked| {
        let _ = tx.send(picked);
    });
    let Some(target) = rx.await.map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let path = target.into_path().map_err(|e| e.to_string())?;
    Ok(Some(path))
}

async fn pick_open_json_path(
    app: &AppHandle,
    filter_name: &str,
) -> Result<Option<PathBuf>, String> {
    let (tx, rx) = oneshot::channel();
    let mut builder = app.dialog().file().add_filter(filter_name, &["json"]);
    if let Ok(dl) = app.path().download_dir() {
        builder = builder.set_directory(dl);
    }
    builder.pick_file(move |picked| {
        let _ = tx.send(picked);
    });
    let Some(target) = rx.await.map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let path = target.into_path().map_err(|e| e.to_string())?;
    Ok(Some(path))
}

#[tauri::command]
fn relaunch_app(app: AppHandle) {
    app.restart();
}

#[tauri::command]
fn get_config(state: State<'_, AppState>) -> Result<PlainConfig, String> {
    let cfg = state.config.lock().map_err(|e| e.to_string())?;
    Ok(cfg.to_plain())
}

#[tauri::command]
fn lang_map() -> Vec<(String, String)> {
    lang_map_entries()
}

#[tauri::command]
fn save_config(key: String, value: Value, state: State<'_, AppState>) -> Result<(), String> {
    let mut cfg = state.config.lock().map_err(|e| e.to_string())?;
    cfg.set_field(&key, &value)
}

#[tauri::command]
fn i18n_data(state: State<'_, AppState>) -> Result<Value, String> {
    let cfg = state.config.lock().map_err(|e| e.to_string())?;
    Ok(i18n_for_game(cfg.current_game, &cfg.lang).clone())
}

#[tauri::command]
fn read_data(state: State<'_, AppState>) -> Result<DataPayload, String> {
    let mut cfg = state.config.lock().map_err(|e| e.to_string())?;
    let mut store = state.store.lock().map_err(|e| e.to_string())?;
    store.read_all_games(&mut cfg, false);
    Ok(store.build_payload(cfg.current_game, &cfg))
}

#[tauri::command]
fn force_read_data(state: State<'_, AppState>) -> Result<DataPayload, String> {
    let mut cfg = state.config.lock().map_err(|e| e.to_string())?;
    let mut store = state.store.lock().map_err(|e| e.to_string())?;
    store.read_all_games(&mut cfg, true);
    Ok(store.build_payload(cfg.current_game, &cfg))
}

#[tauri::command]
fn switch_game(game_id: String, state: State<'_, AppState>) -> Result<DataPayload, String> {
    let game = GameId::parse_or_default(&game_id);
    let mut cfg = state.config.lock().map_err(|e| e.to_string())?;
    cfg.current_game = game;
    cfg.save()?;
    let mut store = state.store.lock().map_err(|e| e.to_string())?;
    store.read_all_games(&mut cfg, false);
    Ok(store.build_payload(game, &cfg))
}

#[tauri::command]
fn change_uid(
    uid: CurrentUid,
    game_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mut cfg = state.config.lock().map_err(|e| e.to_string())?;
    let game = game_id
        .as_deref()
        .and_then(GameId::parse)
        .unwrap_or(cfg.current_game);
    cfg.game_config_mut(game).current = uid;
    cfg.save()
}

#[tauri::command]
fn delete_data(
    uid: String,
    action: bool,
    game_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mut cfg = state.config.lock().map_err(|e| e.to_string())?;
    let mut store = state.store.lock().map_err(|e| e.to_string())?;
    let game = game_id
        .as_deref()
        .and_then(GameId::parse)
        .unwrap_or(cfg.current_game);
    store.set_deleted(game, &uid, action, &mut cfg)
}

#[tauri::command]
async fn get_id_map_versions(state: State<'_, AppState>) -> Result<IdMapVersionsPayload, String> {
    Ok(state.id_maps.get_versions().await)
}

#[tauri::command]
async fn refresh_id_maps(
    force: Option<bool>,
    state: State<'_, AppState>,
) -> Result<IdMapVersionsPayload, String> {
    Ok(state
        .id_maps
        .refresh_all(force.unwrap_or(false), !force.unwrap_or(false))
        .await)
}

#[tauri::command]
fn copy_url(app: AppHandle, state: State<'_, AppState>) -> Result<bool, String> {
    let (game, log_type) = {
        let cfg = state.config.lock().map_err(|e| e.to_string())?;
        (cfg.current_game, cfg.game_config(cfg.current_game).log_type)
    };
    let Some(found) = discover_url_from_logs(game, log_type, None, None) else {
        return Ok(false);
    };
    if let Some(folder) = found.cache_folder
        && let Ok(mut map) = state.cache_folders.lock()
    {
        map.insert(game, folder);
    }
    app.clipboard()
        .write_text(found.url)
        .map_err(|e| e.to_string())?;
    Ok(true)
}

#[tauri::command]
fn copy_api_url(app: AppHandle, state: State<'_, AppState>) -> Result<bool, String> {
    let (game, log_type) = {
        let cfg = state.config.lock().map_err(|e| e.to_string())?;
        (cfg.current_game, cfg.game_config(cfg.current_game).log_type)
    };
    let Some(found) = discover_url_from_logs(game, log_type, None, None) else {
        return Ok(false);
    };
    if let Some(folder) = found.cache_folder
        && let Ok(mut map) = state.cache_folders.lock()
    {
        map.insert(game, folder);
    }
    let Ok(api_url) = build_api_url(game, &found.url) else {
        return Ok(false);
    };
    app.clipboard()
        .write_text(api_url)
        .map_err(|e| e.to_string())?;
    Ok(true)
}

#[tauri::command]
fn disable_proxy(state: State<'_, AppState>) -> Result<(), String> {
    if let Ok(mut guard) = state.proxy_cancel.lock()
        && let Some(tx) = guard.take()
    {
        let _ = tx.send(true);
    }
    disable_system_proxy()
}

#[tauri::command]
fn open_cache_folder(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let game = {
        let cfg = state.config.lock().map_err(|e| e.to_string())?;
        cfg.current_game
    };
    let folder = {
        let map = state.cache_folders.lock().map_err(|e| e.to_string())?;
        map.get(&game).cloned()
    };
    if let Some(path) = folder
        && path.exists()
    {
        let _ = app
            .opener()
            .open_path(path.to_string_lossy().into_owned(), None::<&str>);
    }
    Ok(())
}

#[tauri::command]
async fn fetch_data(
    param: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<DataPayload>, String> {
    let (game, lang, log_type, proxy_mode, proxy_port, fetch_full_history, local_accounts) = {
        let mut cfg = state.config.lock().map_err(|e| e.to_string())?;
        let mut store = state.store.lock().map_err(|e| e.to_string())?;
        store.read_all_games(&mut cfg, false);
        let g = cfg.current_game;
        let gc = cfg.game_config(g);
        (
            g,
            cfg.lang.clone(),
            gc.log_type,
            cfg.proxy_mode,
            cfg.proxy_port,
            cfg.fetch_full_history,
            store.get_accounts(g).to_vec(),
        )
    };

    let observer = TauriFetchObserver {
        app: app.clone(),
        user_data_dir: state.user_data_dir.clone(),
    };
    let i18n = i18n_for_game(game, &lang);

    let trimmed_param = param
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let use_proxy = matches!(trimmed_param, Some("proxy")) || (trimmed_param.is_none() && proxy_mode);

    let target_url: String = if use_proxy {
        let ip = local_ip();
        let tpl = get_text(i18n, "log.proxy.hint");
        let hint = if tpl.is_empty() {
            format!("Proxy mode active on {ip}:{proxy_port}. Please open in-game gacha history.")
        } else {
            parse_template(tpl, &[("ip", &ip), ("port", &proxy_port.to_string())])
        };
        observer.on_status(&hint);

        let _guard = SystemProxyGuard;
        if let Err(e) = enable_system_proxy(&ip, proxy_port) {
            observer.on_error(&e);
        }

        let (tx, rx) = watch::channel(false);
        {
            if let Ok(mut cancel_guard) = state.proxy_cancel.lock() {
                if let Some(prev) = cancel_guard.take() {
                    let _ = prev.send(true);
                }
                *cancel_guard = Some(tx);
            }
        }

        let ca_dir = state.app_data_dir.join("mitm-ca");
        let captured = capture_url_via_proxy(proxy_port, ca_dir, rx).await;
        if let Ok(mut cancel_guard) = state.proxy_cancel.lock() {
            *cancel_guard = None;
        }
        let _ = disable_system_proxy();

        match captured {
            Ok(url) => url,
            Err(e) => {
                observer.on_error(&e);
                observer.on_status(&e);
                return Ok(None);
            }
        }
    } else if let Some(manual_url) = trimmed_param {
        manual_url.to_string()
    } else {
        let reading_msg = get_text(i18n, "log.file.read");
        if !reading_msg.is_empty() {
            observer.on_status(reading_msg);
        }
        match discover_url_from_logs(game, log_type, None, None) {
            Some(found) => {
                if let Some(folder) = found.cache_folder
                    && let Ok(mut map) = state.cache_folders.lock()
                {
                    map.insert(game, folder);
                }
                found.url
            }
            None => {
                let not_found = get_text(i18n, "log.url.notFound");
                let msg = if not_found.is_empty() {
                    "URL not found in game logs or webCache"
                } else {
                    not_found
                };
                observer.on_status(msg);
                return Ok(None);
            }
        }
    };

    let mut opts = FetchOptions::default_for(&lang, state.user_data_dir.clone());
    opts.fetch_full_history = fetch_full_history;

    match fetch_game_data(game, &target_url, &local_accounts, &opts, &observer).await {
        Ok(output) => {
            let mut cfg = state.config.lock().map_err(|e| e.to_string())?;
            let mut store = state.store.lock().map_err(|e| e.to_string())?;
            let uid = output.account.uid.clone();
            store.save_account(game, output.account)?;
            cfg.game_config_mut(game).current = CurrentUid::Uid(uid.clone());
            cfg.set_url(game, &uid, &output.normalized_url);
            cfg.save()?;
            Ok(Some(store.build_payload(game, &cfg)))
        }
        Err(e) => {
            observer.on_error(&e);
            Ok(None)
        }
    }
}

#[tauri::command]
async fn save_excel(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let (game, ui_lang, account) = {
        let mut cfg = state.config.lock().map_err(|e| e.to_string())?;
        let mut store = state.store.lock().map_err(|e| e.to_string())?;
        store.read_all_games(&mut cfg, false);
        let g = cfg.current_game;
        let uid = cfg
            .game_config(g)
            .current
            .as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| "数据为空".to_string())?;
        let acc = store
            .get_account(g, &uid)
            .cloned()
            .ok_or_else(|| "数据为空".to_string())?;
        (g, cfg.lang.clone(), acc)
    };

    let i18n = i18n_for_game(game, &ui_lang);
    let prefix = get_text(i18n, "excel.filePrefix");
    let file_prefix = if prefix.is_empty() {
        game.as_str()
    } else {
        prefix
    };
    let stamp = Local::now().format("%Y%m%d_%H%M%S").to_string();
    let default_name = format!("{file_prefix}_{}_{stamp}.xlsx", account.uid);
    let filter_name = get_text(i18n, "excel.fileType");
    let filter = if filter_name.is_empty() {
        "Excel"
    } else {
        filter_name
    };

    let bytes = build_excel_bytes(game, &account, &ui_lang)?;
    let Some(out_path) = pick_save_path(&app, &default_name, filter, &["xlsx"]).await? else {
        return Ok(());
    };
    write_bytes_atomic(&out_path, &bytes)
}

#[tauri::command]
async fn export_uigf_json(
    selections: Option<Vec<UigfSelection>>,
    uigf_version: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let ver = uigf_version.unwrap_or_else(|| "4.2".to_string());
    let (readable, ui_lang, active_game, store_snapshot, active_uid) = {
        let mut cfg = state.config.lock().map_err(|e| e.to_string())?;
        let mut store = state.store.lock().map_err(|e| e.to_string())?;
        store.read_all_games(&mut cfg, false);
        let g = cfg.current_game;
        let cur = cfg.game_config(g).current.as_str().map(|s| s.to_string());
        (cfg.readable_json, cfg.lang.clone(), g, store.clone(), cur)
    };

    let mut dict = GenshinItemDict::load(&state.user_data_dir, None);
    let app_ver = env!("CARGO_PKG_VERSION");
    let stamp = format_uigf_time_stamp_12();
    let i18n = i18n_for_game(active_game, &ui_lang);
    let filter_name = get_text(i18n, "uigf.fileType");
    let filter = if filter_name.is_empty() {
        "JSON"
    } else {
        filter_name
    };

    let (json_val, default_name) = if ver == "3.0" || ver == "v3.0" {
        let uid = active_uid
            .or_else(|| {
                store_snapshot
                    .get_accounts(GameId::Genshin)
                    .iter()
                    .find(|(_, a)| !a.deleted)
                    .map(|(u, _)| u.clone())
            })
            .ok_or_else(|| "No Genshin account available for UIGF v3.0 export".to_string())?;
        let acc = store_snapshot
            .get_account(GameId::Genshin, &uid)
            .ok_or_else(|| "Genshin account not found".to_string())?;
        let val = build_uigf_v30_json(acc, &mut dict, app_ver, false).await?;
        (val, format!("UIGF_v3.0_{uid}_{stamp}.json"))
    } else {
        let resolved_selections = match selections {
            Some(list) if !list.is_empty() => list,
            _ => {
                let mut all = Vec::new();
                for g in GameId::UIGF {
                    for (uid, acc) in store_snapshot.get_accounts(g) {
                        if !acc.deleted {
                            all.push(UigfSelection {
                                game: g.as_str().to_string(),
                                uid: uid.clone(),
                            });
                        }
                    }
                }
                all
            }
        };
        let val = build_uigf_v4_json(
            &resolved_selections,
            &ver,
            &store_snapshot,
            &mut dict,
            app_ver,
            false,
        )
        .await?;
        let final_ver = val
            .get("info")
            .and_then(|i| i.get("version"))
            .and_then(|v| v.as_str())
            .unwrap_or("v4.2");
        let name = if resolved_selections.len() == 1 {
            format!(
                "UIGF_{final_ver}_{}_{stamp}.json",
                resolved_selections[0].uid
            )
        } else {
            format!("UIGF_{final_ver}_{stamp}.json")
        };
        (val, name)
    };

    let Some(out_path) = pick_save_path(&app, &default_name, filter, &["json"]).await? else {
        return Ok(());
    };
    if readable {
        write_json_with_tabs(&out_path, &json_val)
    } else {
        write_json_atomic(&out_path, &json_val, false)
    }
}

#[tauri::command]
async fn export_game_json(
    game_id: Option<String>,
    target_uid: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let (game, readable, ui_lang, account) = {
        let mut cfg = state.config.lock().map_err(|e| e.to_string())?;
        let mut store = state.store.lock().map_err(|e| e.to_string())?;
        store.read_all_games(&mut cfg, false);
        let g = game_id
            .as_deref()
            .and_then(GameId::parse)
            .unwrap_or(cfg.current_game);
        let uid = target_uid
            .filter(|s| !s.trim().is_empty() && s.trim() != "0")
            .or_else(|| cfg.game_config(g).current.as_str().map(|s| s.to_string()))
            .ok_or_else(|| "No account selected for export".to_string())?;
        let acc = store
            .get_account(g, &uid)
            .cloned()
            .ok_or_else(|| "Account not found".to_string())?;
        (g, cfg.readable_json, cfg.lang.clone(), acc)
    };

    let json_val = build_portable_game_json(game, &account, env!("CARGO_PKG_VERSION"));
    let stamp = format_uigf_time_stamp_12();
    let default_name = format!("{}_{}_{stamp}.json", game.as_str(), account.uid);
    let i18n = i18n_for_game(game, &ui_lang);
    let filter_name = get_text(i18n, "uigf.fileType");
    let filter = if filter_name.is_empty() {
        "JSON"
    } else {
        filter_name
    };

    let Some(out_path) = pick_save_path(&app, &default_name, filter, &["json"]).await? else {
        return Ok(());
    };
    if readable {
        write_json_with_tabs(&out_path, &json_val)
    } else {
        write_json_atomic(&out_path, &json_val, false)
    }
}

#[tauri::command]
async fn import_uigf_json(app: AppHandle, state: State<'_, AppState>) -> Result<Value, String> {
    let (active_game, ui_lang) = {
        let cfg = state.config.lock().map_err(|e| e.to_string())?;
        (cfg.current_game, cfg.lang.clone())
    };
    let i18n = i18n_for_game(active_game, &ui_lang);
    let filter_name = get_text(i18n, "uigf.fileType");
    let filter = if filter_name.is_empty() {
        "JSON"
    } else {
        filter_name
    };

    let Some(in_path) = pick_open_json_path(&app, filter).await? else {
        return Ok(Value::String("canceled".to_string()));
    };

    let raw = tokio::fs::read_to_string(&in_path)
        .await
        .map_err(|e| format!("Failed to read JSON file: {e}"))?;
    let parsed: Value =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid JSON file: {e}"))?;

    let mut store_work = {
        let mut cfg = state.config.lock().map_err(|e| e.to_string())?;
        let mut store = state.store.lock().map_err(|e| e.to_string())?;
        store.read_all_games(&mut cfg, false);
        store.clone()
    };

    let imported = match import_parsed_json(
        parsed,
        &mut store_work,
        &state.id_maps,
        &ui_lang,
        None,
    )
    .await
    {
        Ok(list) => list,
        Err(e) => {
            let masked = authkey_mask(&e);
            append_masked_log(&state.user_data_dir, "ERROR", &masked);
            let _ = app.emit("ERROR", &masked);
            return Err(e);
        }
    };

    if imported.is_empty() {
        return Err("No valid records imported from JSON".to_string());
    }

    let payload = {
        let mut cfg = state.config.lock().map_err(|e| e.to_string())?;
        let mut store = state.store.lock().map_err(|e| e.to_string())?;
        *store = store_work;

        let mut target_game = cfg.current_game;
        if !imported.iter().any(|(g, _)| *g == target_game) {
            target_game = imported[0].0;
            cfg.current_game = target_game;
        }
        for (g, uid) in &imported {
            cfg.game_config_mut(*g).current = CurrentUid::Uid(uid.clone());
        }
        cfg.save()?;

        let mut imported_games: Vec<String> = Vec::new();
        for (g, _) in &imported {
            let s = g.as_str().to_string();
            if !imported_games.contains(&s) {
                imported_games.push(s);
            }
        }
        ImportDataPayload::from_payload(imported_games, store.build_payload(target_game, &cfg))
    };

    serde_json::to_value(payload).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("hoyo-gacha-export"));
            let user_data_dir = resolve_user_data_dir(&app_data_dir);
            let key_seed = app_data_dir.to_string_lossy().into_owned();

            let mut config = ConfigStore::load(user_data_dir.clone(), key_seed);
            let auto_update = config.auto_update;
            let mut store = AccountStore::new(user_data_dir.clone());
            store.read_all_games(&mut config, false);
            let id_maps = IdMapStore::new(user_data_dir.clone());

            let id_maps_bg = id_maps.clone();
            let app_handle = app.handle().clone();

            app.manage(AppState {
                config: Mutex::new(config),
                store: Mutex::new(store),
                id_maps,
                cache_folders: Mutex::new(HashMap::new()),
                proxy_cancel: Mutex::new(None),
                user_data_dir,
                app_data_dir,
            });

            // Background update check 2s after startup
            if auto_update && !cfg!(debug_assertions) {
                let app_for_update = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    if let Some(latest) = check_latest_release(env!("CARGO_PKG_VERSION")).await {
                        let _ = app_for_update.emit("NEW_VERSION", latest);
                    }
                });
            }

            // Background ID map refresh 4s after startup (24h TTL)
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(4)).await;
                let _ = id_maps_bg.refresh_all(false, true).await;
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            relaunch_app,
            get_config,
            lang_map,
            save_config,
            i18n_data,
            read_data,
            force_read_data,
            switch_game,
            change_uid,
            delete_data,
            get_id_map_versions,
            refresh_id_maps,
            copy_url,
            copy_api_url,
            disable_proxy,
            open_cache_folder,
            fetch_data,
            save_excel,
            export_uigf_json,
            export_game_json,
            import_uigf_json,
        ]);

    let app = builder
        .build(tauri::generate_context!())
        .expect("error while building HoYo Gacha Export");

    app.run(|_app_handle, event| {
        if matches!(event, RunEvent::Exit | RunEvent::ExitRequested { .. })
            && is_system_proxy_started()
        {
            let _ = disable_system_proxy();
        }
    });
}
