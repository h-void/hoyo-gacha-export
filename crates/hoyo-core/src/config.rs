use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::{CurrentUid, GameId, PerGameConfig, PlainConfig, PlainGameConfig};
use crate::utils::{cipher_aes, decipher_aes, detect_locale, write_json_atomic};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiskConfig {
    #[serde(rename = "currentGame", default = "default_game")]
    current_game: String,
    #[serde(default = "default_lang")]
    lang: String,
    #[serde(rename = "proxyPort", default = "default_proxy_port")]
    proxy_port: u16,
    #[serde(rename = "proxyMode", default)]
    proxy_mode: bool,
    #[serde(rename = "autoUpdate", default = "default_true")]
    auto_update: bool,
    #[serde(rename = "fetchFullHistory", default)]
    fetch_full_history: bool,
    #[serde(rename = "readableJSON", default)]
    readable_json: bool,
    #[serde(rename = "maskUid", default)]
    mask_uid: bool,
    #[serde(rename = "uigfVersion", default = "default_uigf_version")]
    uigf_version: String,
    #[serde(rename = "uigfAllAccounts", default = "default_true")]
    uigf_all_accounts: bool,
    #[serde(default)]
    games: BTreeMap<String, PerGameConfig>,
}

fn default_game() -> String {
    "genshin".to_string()
}

fn default_lang() -> String {
    detect_locale(None)
}

fn default_proxy_port() -> u16 {
    8325
}

fn default_true() -> bool {
    true
}

fn default_uigf_version() -> String {
    "4.2".to_string()
}

#[derive(Debug, Clone)]
pub struct ConfigStore {
    user_data_dir: PathBuf,
    key_seed: String,
    pub current_game: GameId,
    pub lang: String,
    pub proxy_port: u16,
    pub proxy_mode: bool,
    pub auto_update: bool,
    pub fetch_full_history: bool,
    pub readable_json: bool,
    pub mask_uid: bool,
    pub uigf_version: String,
    pub uigf_all_accounts: bool,
    pub games: BTreeMap<GameId, PerGameConfig>,
}

impl ConfigStore {
    pub fn load(user_data_dir: PathBuf, key_seed: String) -> Self {
        let mut games = BTreeMap::new();
        for g in GameId::ALL {
            games.insert(g, PerGameConfig::default());
        }
        let mut store = Self {
            user_data_dir,
            key_seed,
            current_game: GameId::Genshin,
            lang: detect_locale(None),
            proxy_port: 8325,
            proxy_mode: false,
            auto_update: true,
            fetch_full_history: false,
            readable_json: false,
            mask_uid: false,
            uigf_version: "4.2".to_string(),
            uigf_all_accounts: true,
            games,
        };
        store.read_from_disk();
        store
    }

    pub fn config_path(&self) -> PathBuf {
        self.user_data_dir.join("config.json")
    }

    fn decrypt_urls(&self, raw_urls: &[(String, String)]) -> Vec<(String, String)> {
        raw_urls
            .iter()
            .map(|(uid, enc)| {
                let dec = if enc.is_empty() {
                    String::new()
                } else {
                    decipher_aes(&self.key_seed, enc).unwrap_or_default()
                };
                (uid.clone(), dec)
            })
            .collect()
    }

    fn encrypt_urls(&self, plain_urls: &[(String, String)]) -> Vec<(String, String)> {
        plain_urls
            .iter()
            .map(|(uid, plain)| {
                let enc = if plain.is_empty() {
                    String::new()
                } else {
                    cipher_aes(&self.key_seed, plain)
                };
                (uid.clone(), enc)
            })
            .collect()
    }

    fn read_from_disk(&mut self) {
        let path = self.config_path();
        let Ok(raw) = fs::read_to_string(&path) else {
            return;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            return;
        };
        let Some(obj) = val.as_object() else {
            return;
        };

        if let Some(g) = obj.get("currentGame").and_then(|v| v.as_str()).and_then(GameId::parse) {
            self.current_game = g;
        }
        if let Some(s) = obj.get("lang").and_then(|v| v.as_str())
            && !s.is_empty()
        {
            self.lang = s.to_string();
        }
        if let Some(p) = obj.get("proxyPort").and_then(|v| v.as_u64())
            && (1..=65535).contains(&p)
        {
            self.proxy_port = p as u16;
        }
        if let Some(b) = obj.get("proxyMode").and_then(|v| v.as_bool()) {
            self.proxy_mode = b;
        }
        if let Some(b) = obj.get("autoUpdate").and_then(|v| v.as_bool()) {
            self.auto_update = b;
        }
        if let Some(b) = obj.get("fetchFullHistory").and_then(|v| v.as_bool()) {
            self.fetch_full_history = b;
        }
        if let Some(b) = obj.get("readableJSON").and_then(|v| v.as_bool()) {
            self.readable_json = b;
        }
        if let Some(b) = obj.get("maskUid").and_then(|v| v.as_bool()) {
            self.mask_uid = b;
        }
        if let Some(s) = obj.get("uigfVersion").and_then(|v| v.as_str())
            && !s.is_empty()
        {
            self.uigf_version = s.to_string();
        }
        if let Some(b) = obj.get("uigfAllAccounts").and_then(|v| v.as_bool()) {
            self.uigf_all_accounts = b;
        }

        if let Some(games_obj) = obj.get("games").and_then(|v| v.as_object()) {
            for g in GameId::ALL {
                if let Some(gval) = games_obj.get(g.as_str()).and_then(|v| v.as_object()) {
                    let mut entry = PerGameConfig::default();
                    if let Some(cur) = gval.get("current") {
                        entry.current = CurrentUid::from_value(cur);
                    }
                    if let Some(lt) = gval.get("logType").and_then(|v| v.as_i64()) {
                        entry.log_type = lt as i32;
                    }
                    if let Some(h) = gval
                        .get("hideHiddenPool")
                        .or_else(|| gval.get("hideNovice"))
                        .or_else(|| gval.get("hideStandard"))
                        .and_then(|v| v.as_bool())
                    {
                        entry.hide_hidden_pool = h;
                    }
                    if let Some(arr) = gval.get("urls").and_then(|v| v.as_array()) {
                        let pairs: Vec<(String, String)> = arr
                            .iter()
                            .filter_map(|p| {
                                let a = p.as_array()?;
                                if a.len() >= 2 {
                                    Some((
                                        crate::models::value_to_string(&a[0]),
                                        crate::models::value_to_string(&a[1]),
                                    ))
                                } else {
                                    None
                                }
                            })
                            .collect();
                        entry.urls = self.decrypt_urls(&pairs);
                    }
                    self.games.insert(g, entry);
                }
            }
        } else {
            // Legacy single-game config.json migration
            let legacy_game = if obj.contains_key("hideStandard") {
                GameId::Zzz
            } else {
                self.current_game
            };
            let mut entry = PerGameConfig::default();
            if let Some(cur) = obj.get("current") {
                entry.current = CurrentUid::from_value(cur);
            }
            if let Some(lt) = obj.get("logType").and_then(|v| v.as_i64()) {
                entry.log_type = lt as i32;
            }
            if let Some(h) = obj
                .get("hideHiddenPool")
                .or_else(|| obj.get("hideStandard"))
                .or_else(|| obj.get("hideNovice"))
                .and_then(|v| v.as_bool())
            {
                entry.hide_hidden_pool = h;
            }
            if let Some(arr) = obj.get("urls").and_then(|v| v.as_array()) {
                let pairs: Vec<(String, String)> = arr
                    .iter()
                    .filter_map(|p| {
                        let a = p.as_array()?;
                        if a.len() >= 2 {
                            Some((
                                crate::models::value_to_string(&a[0]),
                                crate::models::value_to_string(&a[1]),
                            ))
                        } else {
                            None
                        }
                    })
                    .collect();
                entry.urls = self.decrypt_urls(&pairs);
            }
            self.games.insert(legacy_game, entry);
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let mut disk_games = BTreeMap::new();
        for g in GameId::ALL {
            let entry = self.games.get(&g).cloned().unwrap_or_default();
            disk_games.insert(
                g.as_str().to_string(),
                PerGameConfig {
                    current: entry.current,
                    urls: self.encrypt_urls(&entry.urls),
                    log_type: entry.log_type,
                    hide_hidden_pool: entry.hide_hidden_pool,
                },
            );
        }
        let disk = DiskConfig {
            current_game: self.current_game.as_str().to_string(),
            lang: self.lang.clone(),
            proxy_port: self.proxy_port,
            proxy_mode: self.proxy_mode,
            auto_update: self.auto_update,
            fetch_full_history: self.fetch_full_history,
            readable_json: self.readable_json,
            mask_uid: self.mask_uid,
            uigf_version: self.uigf_version.clone(),
            uigf_all_accounts: self.uigf_all_accounts,
            games: disk_games,
        };
        write_json_atomic(&self.config_path(), &disk, true)
    }

    pub fn game_config(&self, game: GameId) -> &PerGameConfig {
        self.games.get(&game).expect("all GameIds initialized")
    }

    pub fn game_config_mut(&mut self, game: GameId) -> &mut PerGameConfig {
        self.games.entry(game).or_default()
    }

    pub fn set_url(&mut self, game: GameId, uid: &str, url: &str) {
        let cfg = self.game_config_mut(game);
        if let Some((_, existing)) = cfg.urls.iter_mut().find(|(k, _)| k == uid) {
            *existing = url.to_string();
        } else {
            cfg.urls.push((uid.to_string(), url.to_string()));
        }
    }

    pub fn get_url(&self, game: GameId, uid: &str) -> Option<&str> {
        self.game_config(game)
            .urls
            .iter()
            .find(|(k, _)| k == uid)
            .map(|(_, v)| v.as_str())
    }

    pub fn set_field(&mut self, key: &str, value: &Value) -> Result<(), String> {
        match key {
            "currentGame" => {
                if let Some(s) = value.as_str().and_then(GameId::parse) {
                    self.current_game = s;
                }
            }
            "lang" => {
                if let Some(s) = value.as_str()
                    && !s.is_empty()
                {
                    self.lang = s.to_string();
                }
            }
            "proxyPort" => {
                if let Some(p) = value.as_u64()
                    && (1..=65535).contains(&p)
                {
                    self.proxy_port = p as u16;
                }
            }
            "proxyMode" => {
                if let Some(b) = value.as_bool() {
                    self.proxy_mode = b;
                }
            }
            "autoUpdate" => {
                if let Some(b) = value.as_bool() {
                    self.auto_update = b;
                }
            }
            "fetchFullHistory" => {
                if let Some(b) = value.as_bool() {
                    self.fetch_full_history = b;
                }
            }
            "readableJSON" => {
                if let Some(b) = value.as_bool() {
                    self.readable_json = b;
                }
            }
            "maskUid" => {
                if let Some(b) = value.as_bool() {
                    self.mask_uid = b;
                }
            }
            "uigfVersion" => {
                if let Some(s) = value.as_str() {
                    self.uigf_version = s.to_string();
                }
            }
            "uigfAllAccounts" => {
                if let Some(b) = value.as_bool() {
                    self.uigf_all_accounts = b;
                }
            }
            "current" => {
                let g = self.current_game;
                self.game_config_mut(g).current = CurrentUid::from_value(value);
            }
            "logType" => {
                if let Some(n) = value.as_i64() {
                    let g = self.current_game;
                    self.game_config_mut(g).log_type = n as i32;
                }
            }
            "hideHiddenPool" | "hideNovice" | "hideStandard" => {
                if let Some(b) = value.as_bool() {
                    let g = self.current_game;
                    self.game_config_mut(g).hide_hidden_pool = b;
                }
            }
            _ => {}
        }
        self.save()
    }

    pub fn to_plain(&self) -> PlainConfig {
        let active = self.game_config(self.current_game);
        let mut games = BTreeMap::new();
        for g in GameId::ALL {
            let entry = self.game_config(g);
            games.insert(
                g.as_str().to_string(),
                PlainGameConfig {
                    current: entry.current.clone(),
                    log_type: entry.log_type,
                    hide_hidden_pool: entry.hide_hidden_pool,
                },
            );
        }
        PlainConfig {
            current_game: self.current_game.as_str().to_string(),
            lang: self.lang.clone(),
            proxy_port: self.proxy_port,
            proxy_mode: self.proxy_mode,
            auto_update: self.auto_update,
            fetch_full_history: self.fetch_full_history,
            readable_json: self.readable_json,
            mask_uid: self.mask_uid,
            uigf_version: self.uigf_version.clone(),
            uigf_all_accounts: self.uigf_all_accounts,
            current: active.current.clone(),
            log_type: active.log_type,
            hide_hidden_pool: active.hide_hidden_pool,
            hide_novice: active.hide_hidden_pool,
            hide_standard: active.hide_hidden_pool,
            games,
        }
    }

    pub fn user_data_dir(&self) -> &Path {
        &self.user_data_dir
    }
}
