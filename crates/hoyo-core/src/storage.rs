use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use chrono::Local;
use regex::Regex;
use serde_json::Value;

use crate::config::ConfigStore;
use crate::games::{detect_data_game, get_gacha_type_map};
use crate::merge::normalize_loaded_account;
use crate::models::{
    AccountData, AccountSummary, CurrentUid, DataListItem, DataPayload, GameId, value_to_string,
};
use crate::utils::write_json_atomic;

#[derive(Debug, Clone)]
pub struct AccountStore {
    user_data_dir: PathBuf,
    pub local_data_read: bool,
    pub data_by_game: BTreeMap<GameId, Vec<(String, AccountData)>>,
}

impl AccountStore {
    pub fn new(user_data_dir: PathBuf) -> Self {
        let mut data_by_game = BTreeMap::new();
        for g in GameId::ALL {
            data_by_game.insert(g, Vec::new());
        }
        Self {
            user_data_dir,
            local_data_read: false,
            data_by_game,
        }
    }

    pub fn user_data_dir(&self) -> &Path {
        &self.user_data_dir
    }

    pub fn game_dir(&self, game: GameId) -> PathBuf {
        self.user_data_dir.join(game.as_str())
    }

    pub fn account_file_path(&self, game: GameId, uid: &str) -> PathBuf {
        self.game_dir(game).join(format!("gacha-list-{uid}.json"))
    }

    /// Migrates legacy root `userData/gacha-list-<digits>.json` files into `userData/<gameId>/`.
    pub fn migrate_legacy_root_files(&self) {
        static RE_LEGACY: OnceLock<Regex> = OnceLock::new();
        let re = RE_LEGACY.get_or_init(|| Regex::new(r"^gacha-list-(\d+)\.json$").unwrap());
        let Ok(entries) = fs::read_dir(&self.user_data_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !re.is_match(name) {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(val) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            let Some(detected) = detect_data_game(&val) else {
                continue;
            };
            let dest_dir = self.game_dir(detected);
            let _ = fs::create_dir_all(&dest_dir);
            let dest = dest_dir.join(name);
            if !dest.exists()
                && fs::rename(&path, &dest).is_err()
                && fs::copy(&path, &dest).is_ok()
            {
                let _ = fs::remove_file(&path);
            }
        }
    }

    fn parse_account_json(game: GameId, val: &Value) -> Option<AccountData> {
        let obj = val.as_object()?;
        let uid = obj
            .get("uid")
            .map(value_to_string)
            .unwrap_or_default()
            .trim()
            .to_string();
        if uid.is_empty() {
            return None;
        }
        let lang = obj
            .get("lang")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let time = obj.get("time").and_then(|v| v.as_i64()).unwrap_or(0);
        let deleted = obj
            .get("deleted")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let region = obj
            .get("region")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let region_time_zone = obj
            .get("region_time_zone")
            .and_then(|v| v.as_i64())
            .map(|n| n as i32);

        let mut type_map = Vec::new();
        if let Some(tm) = obj.get("typeMap") {
            if let Some(arr) = tm.as_array() {
                for pair in arr {
                    if let Some(p) = pair.as_array()
                        && p.len() >= 2
                    {
                        type_map.push((value_to_string(&p[0]), value_to_string(&p[1])));
                    }
                }
            } else if let Some(map) = tm.as_object() {
                for (k, v) in map {
                    type_map.push((k.clone(), value_to_string(v)));
                }
            }
        }

        let mut result = Vec::new();
        if let Some(res) = obj.get("result") {
            if let Some(arr) = res.as_array() {
                for pair in arr {
                    if let Some(p) = pair.as_array()
                        && p.len() >= 2
                        && let Some(items) = p[1].as_array()
                    {
                        result.push((value_to_string(&p[0]), items.clone()));
                    }
                }
            } else if let Some(map) = res.as_object() {
                for (k, v) in map {
                    if let Some(items) = v.as_array() {
                        result.push((k.clone(), items.clone()));
                    }
                }
            }
        }

        let mut account = AccountData {
            uid,
            lang,
            time,
            deleted,
            region,
            region_time_zone,
            type_map,
            result,
        };
        normalize_loaded_account(game, &mut account);
        if account.type_map.is_empty() {
            account.type_map = get_gacha_type_map(
                game,
                if account.lang.is_empty() {
                    "zh-cn"
                } else {
                    account.lang.as_str()
                },
            );
        }
        Some(account)
    }

    pub fn read_all_games(&mut self, config: &mut ConfigStore, force: bool) {
        if self.local_data_read && !force {
            return;
        }
        self.migrate_legacy_root_files();
        static RE_FILE: OnceLock<Regex> = OnceLock::new();
        let re = RE_FILE.get_or_init(|| Regex::new(r"^gacha-list-([A-Za-z0-9_-]+)\.json$").unwrap());

        let mut config_dirty = false;
        for game in GameId::ALL {
            let mut accounts: Vec<(String, AccountData)> = Vec::new();
            let dir = self.game_dir(game);
            if let Ok(entries) = fs::read_dir(&dir) {
                let mut paths: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_file())
                    .collect();
                paths.sort();
                for path in paths {
                    let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if !re.is_match(fname) {
                        continue;
                    }
                    let Ok(raw) = fs::read_to_string(&path) else {
                        continue;
                    };
                    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
                        continue;
                    };
                    if let Some(acc) = Self::parse_account_json(game, &val) {
                        let uid = acc.uid.clone();
                        if let Some((_, existing)) = accounts.iter_mut().find(|(u, _)| u == &uid) {
                            *existing = acc;
                        } else {
                            accounts.push((uid, acc));
                        }
                    }
                }
            }

            // Heal active current UID pointer if missing or soft-deleted
            let current = config.game_config(game).current.clone();
            let valid_current = current.as_str().and_then(|uid| {
                accounts
                    .iter()
                    .find(|(u, a)| u == uid && !a.deleted)
                    .map(|(u, _)| u.clone())
            });
            if valid_current.is_none() {
                let next = accounts
                    .iter()
                    .find(|(_, a)| !a.deleted)
                    .map(|(u, _)| CurrentUid::Uid(u.clone()))
                    .unwrap_or(CurrentUid::None);
                if config.game_config(game).current != next {
                    config.game_config_mut(game).current = next;
                    config_dirty = true;
                }
            }

            self.data_by_game.insert(game, accounts);
        }

        if config_dirty {
            let _ = config.save();
        }
        self.local_data_read = true;
    }

    pub fn get_account(&self, game: GameId, uid: &str) -> Option<&AccountData> {
        self.data_by_game
            .get(&game)?
            .iter()
            .find(|(u, _)| u == uid)
            .map(|(_, a)| a)
    }

    pub fn get_accounts(&self, game: GameId) -> &[(String, AccountData)] {
        self.data_by_game
            .get(&game)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn save_account(&mut self, game: GameId, account: AccountData) -> Result<(), String> {
        let uid = account.uid.clone();
        let path = self.account_file_path(game, &uid);
        write_json_atomic(&path, &account, true)?;
        let list = self.data_by_game.entry(game).or_default();
        if let Some((_, existing)) = list.iter_mut().find(|(u, _)| u == &uid) {
            *existing = account;
        } else {
            list.push((uid, account));
        }
        Ok(())
    }

    pub fn backup_account_before_import(&self, game: GameId, uid: &str) -> Result<(), String> {
        let src = self.account_file_path(game, uid);
        if !src.exists() {
            return Ok(());
        }
        let stamp = Local::now().format("%Y%m%d%H%M").to_string();
        let backup_dir = self.game_dir(game).join("backup").join(uid);
        fs::create_dir_all(&backup_dir).map_err(|e| format!("create backup dir failed: {e}"))?;
        let dest = backup_dir.join(format!("gacha-list-{uid}-{stamp}.json"));
        fs::copy(&src, &dest).map_err(|e| format!("backup copy failed: {e}"))?;
        Ok(())
    }

    pub fn set_deleted(
        &mut self,
        game: GameId,
        uid: &str,
        deleted: bool,
        config: &mut ConfigStore,
    ) -> Result<(), String> {
        let mut updated = match self.get_account(game, uid) {
            Some(acc) => acc.clone(),
            None => return Ok(()),
        };
        updated.deleted = deleted;
        self.save_account(game, updated)?;

        let cur = config.game_config(game).current.clone();
        if deleted {
            if cur.as_str() == Some(uid) {
                let next = self
                    .get_accounts(game)
                    .iter()
                    .find(|(_, a)| !a.deleted)
                    .map(|(u, _)| CurrentUid::Uid(u.clone()))
                    .unwrap_or(CurrentUid::None);
                config.game_config_mut(game).current = next;
                config.save()?;
            }
        } else if cur.is_none() {
            config.game_config_mut(game).current = CurrentUid::Uid(uid.to_string());
            config.save()?;
        }
        Ok(())
    }

    pub fn build_payload(&self, game: GameId, config: &ConfigStore) -> DataPayload {
        let data_map = self.get_accounts(game).to_vec();
        let current = config.game_config(game).current.clone();

        let mut all_accounts: BTreeMap<String, Vec<AccountSummary>> = BTreeMap::new();
        let mut all_data_list: Vec<DataListItem> = Vec::new();

        for g in GameId::ALL {
            let mut summaries = Vec::new();
            for (uid, acc) in self.get_accounts(g) {
                all_data_list.push(DataListItem {
                    game: g.as_str().to_string(),
                    uid: uid.clone(),
                    time: acc.time,
                    deleted: acc.deleted,
                });
                if !acc.deleted {
                    summaries.push(AccountSummary {
                        game: g.as_str().to_string(),
                        uid: uid.clone(),
                        lang: acc.lang.clone(),
                        time: acc.time,
                        count: acc.total_count(),
                    });
                }
            }
            all_accounts.insert(g.as_str().to_string(), summaries);
        }

        DataPayload {
            game: game.as_str().to_string(),
            data_map,
            current,
            all_accounts,
            all_data_list,
        }
    }
}
