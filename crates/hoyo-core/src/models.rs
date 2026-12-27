use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GameId {
    Genshin,
    Beyond,
    Starrail,
    StarrailBlindbox,
    Zzz,
    Bh3,
    Petitplanet,
    Nexusanima,
}

impl GameId {
    pub const ALL: [GameId; 8] = [
        GameId::Genshin,
        GameId::Beyond,
        GameId::Starrail,
        GameId::StarrailBlindbox,
        GameId::Zzz,
        GameId::Bh3,
        GameId::Petitplanet,
        GameId::Nexusanima,
    ];

    pub const ACTIVE: [GameId; 6] = [
        GameId::Genshin,
        GameId::Beyond,
        GameId::Starrail,
        GameId::StarrailBlindbox,
        GameId::Zzz,
        GameId::Bh3,
    ];

    pub const PENDING: [GameId; 2] = [GameId::Petitplanet, GameId::Nexusanima];

    pub const UIGF: [GameId; 4] = [
        GameId::Genshin,
        GameId::Starrail,
        GameId::Zzz,
        GameId::Beyond,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            GameId::Genshin => "genshin",
            GameId::Beyond => "beyond",
            GameId::Starrail => "starrail",
            GameId::StarrailBlindbox => "starrail_blindbox",
            GameId::Zzz => "zzz",
            GameId::Bh3 => "bh3",
            GameId::Petitplanet => "petitplanet",
            GameId::Nexusanima => "nexusanima",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "genshin" => Some(GameId::Genshin),
            "beyond" => Some(GameId::Beyond),
            "starrail" => Some(GameId::Starrail),
            "starrail_blindbox" => Some(GameId::StarrailBlindbox),
            "zzz" => Some(GameId::Zzz),
            "bh3" => Some(GameId::Bh3),
            "petitplanet" => Some(GameId::Petitplanet),
            "nexusanima" => Some(GameId::Nexusanima),
            _ => None,
        }
    }

    pub fn parse_or_default(s: &str) -> Self {
        Self::parse(s).unwrap_or(GameId::Genshin)
    }

    pub fn is_pending(self) -> bool {
        matches!(self, GameId::Petitplanet | GameId::Nexusanima)
    }

    pub fn is_tuple_format(self) -> bool {
        matches!(self, GameId::Genshin)
    }

    pub fn has_cloud_log(self) -> bool {
        matches!(self, GameId::Genshin | GameId::Beyond)
    }

    pub fn uigf_key(self) -> Option<&'static str> {
        match self {
            GameId::Genshin => Some("hk4e"),
            GameId::Starrail => Some("hkrpg"),
            GameId::Zzz => Some("nap"),
            GameId::Beyond => Some("hk4e_ugc"),
            _ => None,
        }
    }

    pub fn from_uigf_key(key: &str) -> Option<Self> {
        match key {
            "hk4e" => Some(GameId::Genshin),
            "hkrpg" => Some(GameId::Starrail),
            "nap" => Some(GameId::Zzz),
            "hk4e_ugc" => Some(GameId::Beyond),
            _ => None,
        }
    }

    pub fn portable_key(self) -> &'static str {
        match self {
            GameId::Genshin => "hk4e",
            GameId::Beyond => "hk4e_ugc",
            GameId::Starrail => "hkrpg",
            GameId::StarrailBlindbox => "hkrpg_blindbox",
            GameId::Zzz => "nap",
            GameId::Bh3 => "bh3",
            GameId::Petitplanet => "hyg",
            GameId::Nexusanima => "hna",
        }
    }

    pub fn from_portable_key(key: &str) -> Option<Self> {
        if let Some(g) = Self::parse(key) {
            return Some(g);
        }
        if let Some(g) = Self::from_uigf_key(key) {
            return Some(g);
        }
        match key {
            "bh3_cn" | "bh3_global" | "bh3_os" => Some(GameId::Bh3),
            "hkrpg_blindbox" => Some(GameId::StarrailBlindbox),
            "hyg" | "hyg_cn" => Some(GameId::Petitplanet),
            "hna" | "hna_cn" => Some(GameId::Nexusanima),
            _ => None,
        }
    }

    pub fn hidden_pool_key(self) -> Option<&'static str> {
        match self {
            GameId::Genshin => Some("100"),
            GameId::Beyond => Some("1000"),
            GameId::Starrail => Some("2"),
            GameId::Zzz => Some("1"),
            GameId::Bh3 => Some("bh3_dorm"),
            _ => None,
        }
    }

    pub fn page_size(self) -> u32 {
        match self {
            GameId::Beyond | GameId::StarrailBlindbox => 5,
            _ => 20,
        }
    }

    pub fn query_param_key(self) -> &'static str {
        match self {
            GameId::Zzz => "real_gacha_type",
            GameId::StarrailBlindbox => "pool_id",
            GameId::Bh3 => "type",
            _ => "gacha_type",
        }
    }

    pub fn default_order(self) -> &'static [&'static str] {
        match self {
            GameId::Genshin => &["301", "302", "200", "500", "100"],
            GameId::Beyond => &["2000", "1000"],
            GameId::Starrail => &["11", "12", "21", "22", "1", "2"],
            GameId::StarrailBlindbox => &["1001"],
            GameId::Zzz => &["2", "3", "5", "102", "103", "1"],
            GameId::Bh3 => &[
                "bh3_char_a",
                "bh3_char_b",
                "bh3_equip_a",
                "bh3_equip_b",
                "bh3_astralop",
                "bh3_outfit",
                "bh3_dorm",
            ],
            GameId::Petitplanet => &["hyg_event", "hyg_standard"],
            GameId::Nexusanima => &["hna_event", "hna_standard"],
        }
    }

    pub fn game_biz(self) -> &'static str {
        match self {
            GameId::Genshin | GameId::Beyond => "hk4e_cn",
            GameId::Starrail | GameId::StarrailBlindbox => "hkrpg_cn",
            GameId::Zzz => "nap_cn",
            GameId::Bh3 => "bh3_cn",
            GameId::Petitplanet => "hyg_cn",
            GameId::Nexusanima => "hna_cn",
        }
    }
}

impl Serialize for GameId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for GameId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        GameId::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("unknown game id: {s}")))
    }
}

/// Active UID pointer matching Electron's `0 | string` contract.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CurrentUid {
    #[default]
    None,
    Uid(String),
}

impl CurrentUid {
    pub fn from_value(v: &Value) -> Self {
        match v {
            Value::Null => CurrentUid::None,
            Value::Number(n) => {
                if n.as_i64() == Some(0) || n.as_u64() == Some(0) {
                    CurrentUid::None
                } else {
                    let s = n.to_string();
                    if s == "0" || s.is_empty() {
                        CurrentUid::None
                    } else {
                        CurrentUid::Uid(s)
                    }
                }
            }
            Value::String(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() || trimmed == "0" {
                    CurrentUid::None
                } else {
                    CurrentUid::Uid(trimmed.to_string())
                }
            }
            _ => CurrentUid::None,
        }
    }

    pub fn from_opt_str(opt: Option<&str>) -> Self {
        match opt {
            Some(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() || trimmed == "0" {
                    CurrentUid::None
                } else {
                    CurrentUid::Uid(trimmed.to_string())
                }
            }
            None => CurrentUid::None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            CurrentUid::None => None,
            CurrentUid::Uid(s) => Some(s.as_str()),
        }
    }

    pub fn is_none(&self) -> bool {
        matches!(self, CurrentUid::None)
    }
}

impl Serialize for CurrentUid {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            CurrentUid::None => serializer.serialize_i32(0),
            CurrentUid::Uid(s) => serializer.serialize_str(s),
        }
    }
}

impl<'de> Deserialize<'de> for CurrentUid {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(deserializer)?;
        Ok(CurrentUid::from_value(&v))
    }
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Persisted account gacha data (`gacha-list-<uid>.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountData {
    pub uid: String,
    #[serde(default)]
    pub lang: String,
    #[serde(default)]
    pub time: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_time_zone: Option<i32>,
    #[serde(rename = "typeMap", default)]
    pub type_map: Vec<(String, String)>,
    #[serde(default)]
    pub result: Vec<(String, Vec<Value>)>,
}

impl AccountData {
    pub fn total_count(&self) -> usize {
        self.result.iter().map(|(_, list)| list.len()).sum()
    }

    pub fn get_pool(&self, key: &str) -> Option<&Vec<Value>> {
        self.result.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn get_pool_mut(&mut self, key: &str) -> Option<&mut Vec<Value>> {
        self.result
            .iter_mut()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    pub fn set_pool(&mut self, key: String, list: Vec<Value>) {
        if let Some((_, existing)) = self.result.iter_mut().find(|(k, _)| k == &key) {
            *existing = list;
        } else {
            self.result.push((key, list));
        }
    }

    pub fn get_type_name(&self, key: &str) -> Option<&str> {
        self.type_map
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn set_type_name(&mut self, key: String, name: String) {
        if let Some((_, existing)) = self.type_map.iter_mut().find(|(k, _)| k == &key) {
            *existing = name;
        } else {
            self.type_map.push((key, name));
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountSummary {
    pub game: String,
    pub uid: String,
    pub lang: String,
    pub time: i64,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataListItem {
    pub game: String,
    pub uid: String,
    pub time: i64,
    pub deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataPayload {
    pub game: String,
    #[serde(rename = "dataMap")]
    pub data_map: Vec<(String, AccountData)>,
    pub current: CurrentUid,
    #[serde(rename = "allAccounts")]
    pub all_accounts: BTreeMap<String, Vec<AccountSummary>>,
    #[serde(rename = "allDataList")]
    pub all_data_list: Vec<DataListItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportDataPayload {
    #[serde(rename = "importedGames")]
    pub imported_games: Vec<String>,
    pub game: String,
    #[serde(rename = "dataMap")]
    pub data_map: Vec<(String, AccountData)>,
    pub current: CurrentUid,
    #[serde(rename = "allAccounts")]
    pub all_accounts: BTreeMap<String, Vec<AccountSummary>>,
    #[serde(rename = "allDataList")]
    pub all_data_list: Vec<DataListItem>,
}

impl ImportDataPayload {
    pub fn from_payload(imported_games: Vec<String>, payload: DataPayload) -> Self {
        Self {
            imported_games,
            game: payload.game,
            data_map: payload.data_map,
            current: payload.current,
            all_accounts: payload.all_accounts,
            all_data_list: payload.all_data_list,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerGameConfig {
    #[serde(default)]
    pub current: CurrentUid,
    #[serde(default)]
    pub urls: Vec<(String, String)>,
    #[serde(rename = "logType", default)]
    pub log_type: i32,
    #[serde(rename = "hideHiddenPool", default)]
    pub hide_hidden_pool: bool,
}

impl Default for PerGameConfig {
    fn default() -> Self {
        Self {
            current: CurrentUid::None,
            urls: Vec::new(),
            log_type: 0,
            hide_hidden_pool: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlainGameConfig {
    pub current: CurrentUid,
    #[serde(rename = "logType")]
    pub log_type: i32,
    #[serde(rename = "hideHiddenPool")]
    pub hide_hidden_pool: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlainConfig {
    #[serde(rename = "currentGame")]
    pub current_game: String,
    pub lang: String,
    #[serde(rename = "proxyPort")]
    pub proxy_port: u16,
    #[serde(rename = "proxyMode")]
    pub proxy_mode: bool,
    #[serde(rename = "autoUpdate")]
    pub auto_update: bool,
    #[serde(rename = "fetchFullHistory")]
    pub fetch_full_history: bool,
    #[serde(rename = "readableJSON")]
    pub readable_json: bool,
    #[serde(rename = "maskUid")]
    pub mask_uid: bool,
    #[serde(rename = "uigfVersion")]
    pub uigf_version: String,
    #[serde(rename = "uigfAllAccounts")]
    pub uigf_all_accounts: bool,
    pub current: CurrentUid,
    #[serde(rename = "logType")]
    pub log_type: i32,
    #[serde(rename = "hideHiddenPool")]
    pub hide_hidden_pool: bool,
    #[serde(rename = "hideNovice")]
    pub hide_novice: bool,
    #[serde(rename = "hideStandard")]
    pub hide_standard: bool,
    pub games: BTreeMap<String, PlainGameConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdMapVersionEntry {
    pub version: String,
    pub origin: String,
    #[serde(rename = "fetchedAt")]
    pub fetched_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdMapVersionsPayload {
    pub starrail: IdMapVersionEntry,
    pub zzz: IdMapVersionEntry,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UigfSelection {
    pub game: String,
    pub uid: String,
}

/// Record field helpers supporting both Genshin tuple items and standard object items.
pub fn value_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

pub fn item_id(item: &Value) -> String {
    if let Some(arr) = item.as_array() {
        arr.get(5).map(value_to_string).unwrap_or_default()
    } else if let Some(obj) = item.as_object() {
        obj.get("id").map(value_to_string).unwrap_or_default()
    } else {
        String::new()
    }
}

pub fn item_time(item: &Value) -> String {
    if let Some(arr) = item.as_array() {
        arr.first().map(value_to_string).unwrap_or_default()
    } else if let Some(obj) = item.as_object() {
        obj.get("time").map(value_to_string).unwrap_or_default()
    } else {
        String::new()
    }
}

pub fn item_name(item: &Value) -> String {
    if let Some(arr) = item.as_array() {
        arr.get(1).map(value_to_string).unwrap_or_default()
    } else if let Some(obj) = item.as_object() {
        obj.get("name")
            .or_else(|| obj.get("item_name"))
            .map(value_to_string)
            .unwrap_or_default()
    } else {
        String::new()
    }
}

pub fn item_type_str(item: &Value) -> String {
    if let Some(arr) = item.as_array() {
        arr.get(2).map(value_to_string).unwrap_or_default()
    } else if let Some(obj) = item.as_object() {
        obj.get("item_type")
            .map(value_to_string)
            .unwrap_or_default()
    } else {
        String::new()
    }
}

pub fn item_rank_str(item: &Value) -> String {
    if let Some(arr) = item.as_array() {
        arr.get(3).map(value_to_string).unwrap_or_default()
    } else if let Some(obj) = item.as_object() {
        obj.get("rank_type")
            .map(value_to_string)
            .unwrap_or_default()
    } else {
        String::new()
    }
}

pub fn item_gacha_type(item: &Value) -> String {
    if let Some(arr) = item.as_array() {
        arr.get(4).map(value_to_string).unwrap_or_default()
    } else if let Some(obj) = item.as_object() {
        obj.get("gacha_type")
            .or_else(|| obj.get("op_gacha_type"))
            .map(value_to_string)
            .unwrap_or_default()
    } else {
        String::new()
    }
}
