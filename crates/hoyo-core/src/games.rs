use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use chrono::NaiveDateTime;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::models::GameId;
use crate::utils::{detect_locale, fix_local_lang};

pub const VALID_UIGF_LANGS: &[&str] = &[
    "de-de", "en-us", "es-es", "fr-fr", "id-id", "it-it", "ja-jp", "ko-kr", "pt-pt", "ru-ru",
    "th-th", "tr-tr", "vi-vn", "zh-cn", "zh-tw",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogReadMode {
    Cache,
    Direct,
    Zzz,
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub kind: &'static str,
    pub path: PathBuf,
    pub mode: LogReadMode,
    pub data_dir_regex: Option<&'static str>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Bh3WikiRankMap {
    #[serde(rename = "updatedAt", default)]
    pub updated_at: i64,
    #[serde(default)]
    pub characters: BTreeMap<String, String>,
    #[serde(default)]
    pub weapons: BTreeMap<String, String>,
    #[serde(default)]
    pub stigmata: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct ParsedBh3Content {
    pub item_type: String,
    pub name: String,
    pub raw_content: String,
}

#[derive(Debug, Clone)]
pub struct ParsedBh3Record {
    pub time: String,
    pub name: String,
    pub item_type: String,
    pub raw_content: String,
    pub rank_type: String,
}

pub fn normalize_beyond_lang(language: &str) -> String {
    let trimmed = language.trim().to_lowercase();
    if trimmed.is_empty() {
        return String::new();
    }
    let map = |s: &str| -> Option<&'static str> {
        match s {
            "de" | "de-de" => Some("de-de"),
            "en" | "en-us" => Some("en-us"),
            "es" | "es-es" => Some("es-es"),
            "fr" | "fr-fr" => Some("fr-fr"),
            "id" | "id-id" => Some("id-id"),
            "it" | "it-it" => Some("it-it"),
            "ja" | "ja-jp" | "jp" => Some("ja-jp"),
            "ko" | "ko-kr" | "kr" => Some("ko-kr"),
            "pt" | "pt-pt" => Some("pt-pt"),
            "ru" | "ru-ru" => Some("ru-ru"),
            "th" | "th-th" => Some("th-th"),
            "tr" | "tr-tr" => Some("tr-tr"),
            "vi" | "vi-vn" => Some("vi-vn"),
            "zh-cn" | "zh-sg" | "zh-hans" | "chs" => Some("zh-cn"),
            "zh-tw" | "zh-hk" | "zh-mo" | "zh-hant" | "cht" => Some("zh-tw"),
            _ => None,
        }
    };
    if let Some(m) = map(&trimmed) {
        return m.to_string();
    }
    if VALID_UIGF_LANGS.contains(&trimmed.as_str()) {
        return trimmed;
    }
    let short = trimmed.split(['-', '_']).next().unwrap_or("");
    if let Some(m) = map(short) {
        return m.to_string();
    }
    String::new()
}

pub fn resolve_valid_uigf_lang(lang: &str) -> String {
    let trimmed = lang.trim().to_lowercase();
    if trimmed.is_empty() {
        return String::new();
    }
    if VALID_UIGF_LANGS.contains(&trimmed.as_str()) {
        return trimmed;
    }
    if let Some(m) = fix_local_lang(&trimmed) {
        return m.to_string();
    }
    normalize_beyond_lang(&trimmed)
}

pub fn normalize_beyond_pool_key(op_gacha_type: &str) -> String {
    let code = op_gacha_type.trim();
    if code == "1000" {
        "1000".to_string()
    } else if code.is_empty() || code == "2000" || code.starts_with("200") {
        "2000".to_string()
    } else {
        code.to_string()
    }
}

pub fn get_beyond_sub_pool_label(op_gacha_type: &str, language: &str) -> String {
    static LABELS: OnceLock<BTreeMap<String, BTreeMap<String, String>>> = OnceLock::new();
    let table = LABELS.get_or_init(|| {
        serde_json::from_str(include_str!("../../../src/games/beyond/subPoolLabels.json"))
            .unwrap_or_default()
    });
    let code = op_gacha_type.trim();
    if code.is_empty() || code == "1000" || code == "2000" {
        return String::new();
    }
    let full = {
        let n = normalize_beyond_lang(language);
        if n.is_empty() {
            "en-us".to_string()
        } else {
            n
        }
    };
    table
        .get(&full)
        .or_else(|| table.get("en-us"))
        .and_then(|m| m.get(code))
        .cloned()
        .unwrap_or_else(|| code.to_string())
}

pub fn normalize_blindbox_lang(lang: &str) -> &'static str {
    let s = lang.trim().to_lowercase();
    if s.starts_with("zh-tw")
        || s.starts_with("zh-hk")
        || s.starts_with("zh-mo")
        || s.starts_with("zh-hant")
        || s == "cht"
    {
        return "zh-tw";
    }
    if s.starts_with("zh") || s == "chs" {
        return "zh-cn";
    }
    if s.starts_with("ja") || s == "jp" {
        return "ja-jp";
    }
    if s.starts_with("ko") || s == "kr" {
        return "ko-kr";
    }
    "en-us"
}

pub fn map_blindbox_rarity(sub_rarity: &str, fallback_rank: &str) -> String {
    let s = sub_rarity.trim();
    if s == "51" || s == "52" || s.starts_with('5') {
        return "5".to_string();
    }
    if s == "41" || s.starts_with('4') {
        return "4".to_string();
    }
    if s == "31" || s.starts_with('3') {
        return "3".to_string();
    }
    let fb = fallback_rank.trim();
    if fb == "5" || fb == "4" || fb == "3" {
        return fb.to_string();
    }
    "3".to_string()
}

pub fn get_blindbox_sub_rarity_label(sub_rarity: &str, lang: &str) -> String {
    let code = sub_rarity.trim();
    if code.is_empty() {
        return String::new();
    }
    let full = normalize_blindbox_lang(lang);
    let label = match full {
        "zh-cn" => match code {
            "52" => Some("隐藏款·稀有猫猫狸"),
            "51" => Some("隐藏款·稀有奇美拉"),
            "41" => Some("猫猫狸款"),
            "31" => Some("奇美拉款"),
            _ => None,
        },
        "zh-tw" => match code {
            "52" => Some("隱藏款·稀有貓貓狸"),
            "51" => Some("隱藏款·稀有奇美拉"),
            "41" => Some("貓貓狸款"),
            "31" => Some("奇美拉款"),
            _ => None,
        },
        _ => match code {
            "52" => Some("Secret · Rare Meowcat"),
            "51" => Some("Secret · Rare Chimera"),
            "41" => Some("Meowcat Edition"),
            "31" => Some("Chimera Edition"),
            _ => None,
        },
    };
    label.unwrap_or(code).to_string()
}

pub fn normalize_bh3_lang(lang: &str) -> &'static str {
    normalize_blindbox_lang(lang)
}

pub fn is_bh3_os_host_or_biz(host: &str, game_biz: &str) -> bool {
    let h = host.to_lowercase();
    let b = game_biz.to_lowercase();
    h.contains("hoyoverse.com")
        || h.contains("webstatic-sea")
        || h.contains("public-operation-common-sg")
        || b.contains("global")
        || b.contains("_os")
        || b.contains("_usa")
        || b.contains("_eur")
        || b.contains("_jp")
        || b.contains("_kr")
        || b.contains("_tw")
}

pub fn get_bh3_request_headers(domain: &str) -> (&'static str, &'static str) {
    if is_bh3_os_host_or_biz(domain, "") {
        (
            "https://webstatic-sea.hoyoverse.com",
            "https://webstatic-sea.hoyoverse.com/",
        )
    } else {
        (
            "https://webstatic.mihoyo.com",
            "https://webstatic.mihoyo.com/",
        )
    }
}

pub fn get_bh3_default_page_id(domain: &str, game_biz: &str) -> &'static str {
    if is_bh3_os_host_or_biz(domain, game_biz) {
        "6"
    } else {
        "5"
    }
}

pub fn get_bh3_menus_url(domain: &str, qs: &str, menu_type: &str) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(menu_type.as_bytes()).collect();
    format!("{domain}/common/bh3_self_help_query/UserMenuQuery/GetMenus?{qs}&type={encoded}")
}

pub fn get_bh3_wiki_channel_url(channel_id: &str) -> String {
    format!(
        "https://api-takumi-static.mihoyo.com/common/blackboard/bh3_wiki/v1/home/content/list?app_sn=bh3_wiki&channel_id={channel_id}"
    )
}

pub fn is_excluded_bh3_menu_name(name: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return true;
    }
    let re = RE.get_or_init(|| {
        Regex::new(r"(?i)(水晶|充值|礼包币|禮包幣|材料|消费|消費|星石|crystal|recharge|top-?up|b-?chip|material|coin|asterite)")
            .unwrap()
    });
    re.is_match(trimmed)
}

pub fn is_bare_bh3_category_menu_name(name: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let trimmed = name.trim();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?i)^(角色|武器|圣痕|聖痕|人物|武装人偶|武裝人偶|协同者|協同者|battlesuit|character|weapon|stigma|stigmata)$")
            .unwrap()
    });
    re.is_match(trimmed)
}

pub fn is_valid_bh3_menu_name(name: &str, allow_bare_fallback: bool) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let trimmed = name.trim();
    if trimmed.is_empty() || is_excluded_bh3_menu_name(trimmed) {
        return false;
    }
    if is_bare_bh3_category_menu_name(trimmed) {
        return allow_bare_fallback;
    }
    let re = RE.get_or_init(|| {
        Regex::new(r"(?i)(补给|補給|扩充|擴充|精准|精準|家园|家園|协同|協同|人偶|服装|服裝|时装|時裝|皮肤|皮膚|服饰|服飾|增援|自选|自選|火力|进阶|進階|supply|battlesuit|equipment|astralop|elf|dorm|outfit|expansion|focused|foca|expa|adv|보급)")
            .unwrap()
    });
    re.is_match(trimmed)
}

pub fn normalize_bh3_pool_key(label: &str, raw_type: &str) -> String {
    let s = label.trim();
    if GameId::Bh3.default_order().contains(&s) {
        return s.to_string();
    }
    static RE_DORM: OnceLock<Regex> = OnceLock::new();
    static RE_OUTFIT: OnceLock<Regex> = OnceLock::new();
    static RE_ASTRAL: OnceLock<Regex> = OnceLock::new();
    static RE_CHAR: OnceLock<Regex> = OnceLock::new();
    static RE_CHAR_B: OnceLock<Regex> = OnceLock::new();
    static RE_EQUIP: OnceLock<Regex> = OnceLock::new();
    static RE_EQUIP_B: OnceLock<Regex> = OnceLock::new();
    static RE_END_B: OnceLock<Regex> = OnceLock::new();
    static RE_WORD_B: OnceLock<Regex> = OnceLock::new();

    if RE_DORM
        .get_or_init(|| Regex::new(r"(?i)家园|家園|dorm|基地|본부").unwrap())
        .is_match(s)
    {
        return "bh3_dorm".to_string();
    }
    if RE_OUTFIT
        .get_or_init(|| {
            Regex::new(r"(?i)服装|服裝|时装|時裝|皮肤|皮膚|服饰|服飾|outfit|costume|衣装|코스튬")
                .unwrap()
        })
        .is_match(s)
    {
        return "bh3_outfit".to_string();
    }
    if RE_ASTRAL
        .get_or_init(|| {
            Regex::new(r"(?i)协同|協同|人偶|astralop|elf|コネクター|협력자").unwrap()
        })
        .is_match(s)
    {
        return "bh3_astralop".to_string();
    }
    let lower = s.to_lowercase();
    let end_b = RE_END_B.get_or_init(|| Regex::new(r"[bBｂＢ]\s*$").unwrap());
    let word_b = RE_WORD_B.get_or_init(|| Regex::new(r"\bb\b").unwrap());
    if RE_CHAR
        .get_or_init(|| Regex::new(r"(?i)角色|扩充|擴充|battlesuit|expansion|キャラ|캐릭터").unwrap())
        .is_match(s)
    {
        if end_b.is_match(s)
            || word_b.is_match(&lower)
            || RE_CHAR_B
                .get_or_init(|| Regex::new(r"(?i)角色补给b|角色補給b").unwrap())
                .is_match(s)
        {
            return "bh3_char_b".to_string();
        }
        return "bh3_char_a".to_string();
    }
    if RE_EQUIP
        .get_or_init(|| {
            Regex::new(r"(?i)装备|裝備|精准|精準|武器|圣痕|聖痕|equipment|focused|装備|장비")
                .unwrap()
        })
        .is_match(s)
    {
        if end_b.is_match(s)
            || word_b.is_match(&lower)
            || RE_EQUIP_B
                .get_or_init(|| Regex::new(r"(?i)装备补给b|裝備補給b|精准补给b|精準補給b").unwrap())
                .is_match(s)
        {
            return "bh3_equip_b".to_string();
        }
        return "bh3_equip_a".to_string();
    }

    let safe_type: String = raw_type
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if !safe_type.is_empty() {
        return format!("bh3_pool_{safe_type}");
    }
    let hash = s.encode_utf16().fold(7u32, |acc, unit| {
        acc.wrapping_mul(31).wrapping_add(u32::from(unit))
    });
    format!("bh3_pool_{hash}")
}

fn char_type_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(角色|女武神|装甲|裝甲|battlesuit|character|valkyrie|キャラ|캐릭터)$")
            .unwrap()
    })
}

pub fn parse_bh3_content(raw_content: &str) -> ParsedBh3Content {
    static RE_BRACKET: OnceLock<Regex> = OnceLock::new();
    static RE_CARD: OnceLock<Regex> = OnceLock::new();
    let raw = raw_content.trim();
    if raw.is_empty() {
        return ParsedBh3Content {
            item_type: String::new(),
            name: String::new(),
            raw_content: String::new(),
        };
    }
    let re = RE_BRACKET
        .get_or_init(|| Regex::new(r"^(?:\[([^\]]+)\]|【([^】]+)】)\s*(.+)$").unwrap());
    let Some(caps) = re.captures(raw) else {
        return ParsedBh3Content {
            item_type: String::new(),
            name: raw.to_string(),
            raw_content: raw.to_string(),
        };
    };
    let item_type = caps
        .get(1)
        .or_else(|| caps.get(2))
        .map(|m| m.as_str().trim().to_string())
        .unwrap_or_default();
    let mut name = caps
        .get(3)
        .map(|m| m.as_str().trim().to_string())
        .unwrap_or_default();
    if char_type_re().is_match(&item_type) {
        let re_card = RE_CARD.get_or_init(|| Regex::new(r"(?i)(?:角色卡|Character Card)$").unwrap());
        name = re_card.replace(&name, "").trim().to_string();
    }
    ParsedBh3Content {
        item_type,
        name: if name.is_empty() {
            raw.to_string()
        } else {
            name
        },
        raw_content: raw.to_string(),
    }
}

pub fn parse_bh3_api_record(entry: &Value) -> Option<ParsedBh3Record> {
    let obj = entry.as_object()?;
    if let Some(items) = obj.get("item").and_then(|v| v.as_array()) {
        static RE_TIME_LBL: OnceLock<Regex> = OnceLock::new();
        static RE_TIME_VAL: OnceLock<Regex> = OnceLock::new();
        static RE_CONT_LBL: OnceLock<Regex> = OnceLock::new();
        let re_tl = RE_TIME_LBL.get_or_init(|| Regex::new(r"(?i)时间|時間|time|date|日時|시간").unwrap());
        let re_tv = RE_TIME_VAL.get_or_init(|| Regex::new(r"^\d{4}-\d{2}-\d{2}\s+\d{2}:\d{2}:\d{2}").unwrap());
        let re_cl = RE_CONT_LBL
            .get_or_init(|| Regex::new(r"(?i)内容|內容|物品|道具|content|item|reward|아이템").unwrap());

        let mut time = String::new();
        let mut raw_content = String::new();
        for field in items {
            let Some(fobj) = field.as_object() else {
                continue;
            };
            let label = fobj
                .get("label")
                .or_else(|| fobj.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let value = fobj
                .get("value")
                .map(crate::models::value_to_string)
                .unwrap_or_default();
            let value = value.trim();
            if time.is_empty() && (re_tl.is_match(label) || re_tv.is_match(value)) {
                time = value.to_string();
            } else if raw_content.is_empty() && re_cl.is_match(label) {
                raw_content = value.to_string();
            }
        }
        if time.is_empty()
            && let Some(v) = items.first().and_then(|f| f.get("value"))
        {
            time = crate::models::value_to_string(v).trim().to_string();
        }
        if raw_content.is_empty()
            && let Some(v) = items.get(1).and_then(|f| f.get("value"))
        {
            raw_content = crate::models::value_to_string(v).trim().to_string();
        }
        if time.is_empty() && raw_content.is_empty() {
            return None;
        }
        let parsed = parse_bh3_content(&raw_content);
        return Some(ParsedBh3Record {
            time,
            name: parsed.name,
            item_type: parsed.item_type,
            raw_content: parsed.raw_content,
            rank_type: String::new(),
        });
    }

    let time = obj
        .get("time")
        .or_else(|| obj.get("gacha_time"))
        .map(crate::models::value_to_string)
        .unwrap_or_default()
        .trim()
        .to_string();
    let raw_content = obj
        .get("raw_content")
        .or_else(|| obj.get("content"))
        .map(crate::models::value_to_string)
        .unwrap_or_default()
        .trim()
        .to_string();
    let rank_type = obj
        .get("rank_type")
        .or_else(|| obj.get("rank"))
        .filter(|v| !v.is_null())
        .map(crate::models::value_to_string)
        .unwrap_or_default();

    if !raw_content.is_empty() {
        let parsed = parse_bh3_content(&raw_content);
        let name = obj
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or(parsed.name);
        let item_type = obj
            .get("item_type")
            .or_else(|| obj.get("itemType"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or(parsed.item_type);
        return Some(ParsedBh3Record {
            time,
            name,
            item_type,
            raw_content,
            rank_type,
        });
    }

    if let Some(name) = obj.get("name").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
        let item_type = obj
            .get("item_type")
            .or_else(|| obj.get("itemType"))
            .map(crate::models::value_to_string)
            .unwrap_or_default()
            .trim()
            .to_string();
        let rc = if item_type.is_empty() {
            name.to_string()
        } else {
            format!("[{item_type}]{name}")
        };
        return Some(ParsedBh3Record {
            time,
            name: name.to_string(),
            item_type,
            raw_content: rc,
            rank_type,
        });
    }
    None
}

fn normalize_lookup_name(name: &str) -> String {
    name.split_whitespace().collect::<String>()
}

pub fn resolve_bh3_rank(
    item_type: &str,
    name: &str,
    wiki_map: Option<&Bh3WikiRankMap>,
) -> &'static str {
    static RE_MAT: OnceLock<Regex> = OnceLock::new();
    static RE_ASTRAL: OnceLock<Regex> = OnceLock::new();
    static RE_FRAG: OnceLock<Regex> = OnceLock::new();
    static RE_WEAPON: OnceLock<Regex> = OnceLock::new();
    static RE_STIGMA: OnceLock<Regex> = OnceLock::new();

    let t = item_type.trim();
    let n = name.trim();
    let lk = normalize_lookup_name(n);

    if RE_MAT
        .get_or_init(|| Regex::new(r"(?i)^(材料|道具|消耗品|货币|貨幣|material|item|consumable|素材|재료)$").unwrap())
        .is_match(t)
    {
        return "3";
    }
    let re_frag = RE_FRAG.get_or_init(|| Regex::new(r"(?i)(碎片|灵魂|靈魂|零件|fragment|soul|part)").unwrap());
    if RE_ASTRAL
        .get_or_init(|| {
            Regex::new(r"(?i)^(协同者|協同者|人偶|武装人偶|武裝人偶|服装|服裝|时装|時裝|皮肤|皮膚|astralop|elf|outfit|costume|コネクター|人形|衣装|협력자|무장 인형|코스튬)$")
                .unwrap()
        })
        .is_match(t)
    {
        return if re_frag.is_match(n) { "4" } else { "5" };
    }
    if char_type_re().is_match(t) {
        if re_frag.is_match(n) {
            return "4";
        }
        if let Some(wm) = wiki_map
            && let Some(r) = wm.characters.get(n).or_else(|| wm.characters.get(&lk))
        {
            let upper = r.to_uppercase();
            if r == "5" || upper.starts_with('S') && !upper.starts_with("SP") {
                return "5";
            }
            if r == "4" || upper.starts_with('A') || upper.starts_with("SP") {
                return "4";
            }
            if r == "3" || upper.starts_with('B') {
                return "3";
            }
        }
        return "4";
    }
    if RE_WEAPON
        .get_or_init(|| Regex::new(r"(?i)^(武器|weapon|무기)$").unwrap())
        .is_match(t)
    {
        if let Some(wm) = wiki_map
            && let Some(r) = wm.weapons.get(n).or_else(|| wm.weapons.get(&lk))
        {
            match r.as_str() {
                "5" => return "5",
                "4" => return "4",
                "3" => return "3",
                _ => {}
            }
        }
        return "4";
    }
    if RE_STIGMA
        .get_or_init(|| Regex::new(r"(?i)^(圣痕|聖痕|stigma|stigmata|성흔)$").unwrap())
        .is_match(t)
    {
        return "4";
    }
    "3"
}

pub fn parse_bh3_wiki_channel_items(
    channel_id: &str,
    response_json: &Value,
) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Some(groups) = response_json
        .get("data")
        .and_then(|d| d.get("list"))
        .and_then(|l| l.as_array())
    else {
        return map;
    };
    let ext_key = format!("c_{channel_id}");
    static RE_S: OnceLock<Regex> = OnceLock::new();
    static RE_ASP: OnceLock<Regex> = OnceLock::new();
    static RE_B: OnceLock<Regex> = OnceLock::new();
    static RE_W5: OnceLock<Regex> = OnceLock::new();
    static RE_W4: OnceLock<Regex> = OnceLock::new();
    static RE_W3: OnceLock<Regex> = OnceLock::new();

    for group in groups {
        let items: Vec<&Value> = if let Some(arr) = group.get("list").and_then(|v| v.as_array()) {
            arr.iter().collect()
        } else if group.get("title").is_some() {
            vec![group]
        } else {
            Vec::new()
        };
        for item in items {
            let title = item
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if title.is_empty() {
                continue;
            }
            let ext_val = match item.get("ext") {
                Some(Value::String(s)) => serde_json::from_str::<Value>(s).ok(),
                Some(v) => Some(v.clone()),
                None => None,
            };
            let mut filter_texts: Vec<String> = Vec::new();
            if let Some(ext) = &ext_val {
                let raw_filter = ext
                    .get(&ext_key)
                    .and_then(|c| c.get("filter"))
                    .and_then(|f| f.get("text"))
                    .or_else(|| ext.get("filter").and_then(|f| f.get("text")));
                match raw_filter {
                    Some(Value::Array(arr)) => {
                        for v in arr {
                            filter_texts.push(crate::models::value_to_string(v));
                        }
                    }
                    Some(Value::String(s)) => {
                        if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(s) {
                            for v in &arr {
                                filter_texts.push(crate::models::value_to_string(v));
                            }
                        } else {
                            filter_texts.push(s.clone());
                        }
                    }
                    _ => {}
                }
            }

            if channel_id == "18" {
                let re_s = RE_S.get_or_init(|| {
                    Regex::new(r"(?i)初始(?:阶级|评级|品级)\s*/\s*S\b|^S级?$").unwrap()
                });
                let re_a = RE_ASP.get_or_init(|| {
                    Regex::new(r"(?i)初始(?:阶级|评级|品级)\s*/\s*(?:A|SP)\b|^(?:A|SP)级?$")
                        .unwrap()
                });
                let re_b = RE_B.get_or_init(|| {
                    Regex::new(r"(?i)初始(?:阶级|评级|品级)\s*/\s*B\b|^B级?$").unwrap()
                });
                let mut rank = "";
                for tag in &filter_texts {
                    if re_s.is_match(tag) {
                        rank = "5";
                        break;
                    }
                    if re_a.is_match(tag) {
                        rank = "4";
                        break;
                    }
                    if re_b.is_match(tag) {
                        rank = "3";
                        break;
                    }
                }
                if !rank.is_empty() {
                    map.insert(title.to_string(), rank.to_string());
                    map.insert(normalize_lookup_name(title), rank.to_string());
                }
            } else if channel_id == "20" {
                let re_5 = RE_W5.get_or_init(|| Regex::new(r"(?i)五星|5星|5-?star").unwrap());
                let re_4 = RE_W4.get_or_init(|| Regex::new(r"(?i)四星|4星|4-?star").unwrap());
                let re_3 = RE_W3.get_or_init(|| Regex::new(r"(?i)三星|3星|3-?star").unwrap());
                let mut rank = "";
                for tag in &filter_texts {
                    if re_5.is_match(tag) {
                        rank = "5";
                        break;
                    }
                    if re_4.is_match(tag) {
                        rank = "4";
                        break;
                    }
                    if re_3.is_match(tag) {
                        rank = "3";
                        break;
                    }
                }
                if !rank.is_empty() {
                    map.insert(title.to_string(), rank.to_string());
                    map.insert(normalize_lookup_name(title), rank.to_string());
                }
            } else if channel_id == "19" {
                map.insert(title.to_string(), "4".to_string());
                map.insert(normalize_lookup_name(title), "4".to_string());
            }
        }
    }
    map
}

pub fn build_bh3_synthetic_id(time_str: &str, pool_key: &str, seq_in_second: usize) -> String {
    let normalized = time_str.trim().replace('T', " ");
    let sec = NaiveDateTime::parse_from_str(&normalized, "%Y-%m-%d %H:%M:%S")
        .map(|dt| dt.and_utc().timestamp())
        .unwrap_or(1_700_000_000);
    let pool_num: u32 = match GameId::Bh3.default_order().iter().position(|p| *p == pool_key) {
        Some(idx) => (idx + 1) as u32,
        None => {
            let h = pool_key
                .encode_utf16()
                .fold(0u32, |acc, unit| (acc * 31 + u32::from(unit)) % 899);
            100 + h
        }
    };
    let seq = seq_in_second.max(1) % 10_000;
    format!("{sec}{pool_num:04}{seq:04}")
}

/// Server timezone lookup for Beyond & ZZZ.
pub fn server_time_zone(game: GameId, region: &str) -> Option<i32> {
    let r = region.trim().to_lowercase();
    match game {
        GameId::Beyond => match r.as_str() {
            "cn_gf01" | "cn_qd01" | "os_asia" | "os_cht" => Some(8),
            "os_usa" => Some(-5),
            "os_euro" => Some(1),
            _ => None,
        },
        GameId::Zzz => match r.as_str() {
            "prod_gf_cn" | "prod_gf_jp" | "prod_gf_sg" => Some(8),
            "prod_gf_us" => Some(-5),
            "prod_gf_eu" => Some(1),
            _ => {
                if r.ends_with("_us") {
                    Some(-5)
                } else if r.ends_with("_eu") {
                    Some(1)
                } else if !r.is_empty() {
                    Some(8)
                } else {
                    None
                }
            }
        },
        _ => None,
    }
}

pub fn get_api_domain(game: GameId, host: &str) -> &'static str {
    let h = host.to_lowercase();
    match game {
        GameId::Genshin | GameId::Beyond => {
            if h.contains("webstatic-sea")
                || h.contains("hk4e-api-os")
                || h.contains("api-os-takumi")
                || h.contains("hoyoverse.com")
            {
                "https://public-operation-hk4e-sg.hoyoverse.com"
            } else {
                "https://public-operation-hk4e.mihoyo.com"
            }
        }
        GameId::Starrail | GameId::StarrailBlindbox => {
            if h.contains("webstatic-sea")
                || h.contains("hkrpg-api-os")
                || h.contains("api-os-takumi")
                || h.contains("hoyoverse.com")
            {
                "https://public-operation-hkrpg-sg.hoyoverse.com"
            } else {
                "https://public-operation-hkrpg.mihoyo.com"
            }
        }
        GameId::Zzz => {
            if h.contains("public-operation-common-sg") {
                "https://public-operation-common-sg.hoyoverse.com"
            } else if h.contains("public-operation-common") {
                "https://public-operation-common.mihoyo.com"
            } else if h.contains("webstatic-sea")
                || h.contains("api-os-takumi")
                || h.contains("hoyoverse.com")
            {
                "https://public-operation-nap-sg.hoyoverse.com"
            } else {
                "https://public-operation-nap.mihoyo.com"
            }
        }
        GameId::Bh3 => {
            if is_bh3_os_host_or_biz(&h, "") {
                "https://public-operation-common-sg.hoyoverse.com"
            } else {
                "https://public-operation-common.mihoyo.com"
            }
        }
        GameId::Petitplanet | GameId::Nexusanima => "",
    }
}

pub fn get_validation_url(game: GameId, domain: &str, qs: &str) -> String {
    match game {
        GameId::Genshin => format!("{domain}/gacha_info/api/getConfigList?{qs}"),
        GameId::Beyond => {
            format!("{domain}/gacha_info/api/getBeyondGachaLog?{qs}&gacha_type=1000&page=1&size=5&end_id=0")
        }
        GameId::Starrail => {
            format!("{domain}/common/hkrpg_gacha_record/api/getGachaLog?{qs}&page=1&size=5&gacha_type=1&end_id=0")
        }
        GameId::StarrailBlindbox => {
            format!("{domain}/common/hkrpg_gacha_record/api/getBlindBoxLog?{qs}&page=1&size=5&max_id=0")
        }
        GameId::Zzz => {
            format!("{domain}/common/gacha_record/api/getGachaLog?{qs}&page=1&size=5&real_gacha_type=1&end_id=0")
        }
        GameId::Bh3 => get_bh3_menus_url(domain, qs, "2"),
        GameId::Petitplanet | GameId::Nexusanima => String::new(),
    }
}

pub fn get_gacha_log_url(game: GameId, domain: &str, pool_key: &str, qs: &str) -> String {
    match game {
        GameId::Genshin => format!("{domain}/gacha_info/api/getGachaLog?{qs}"),
        GameId::Beyond => format!("{domain}/gacha_info/api/getBeyondGachaLog?{qs}"),
        GameId::Starrail => {
            let api_path = if pool_key == "21" || pool_key == "22" {
                "getLdGachaLog"
            } else {
                "getGachaLog"
            };
            format!("{domain}/common/hkrpg_gacha_record/api/{api_path}?{qs}")
        }
        GameId::StarrailBlindbox => {
            format!("{domain}/common/hkrpg_gacha_record/api/getBlindBoxLog?{qs}")
        }
        GameId::Zzz => format!("{domain}/common/gacha_record/api/getGachaLog?{qs}"),
        GameId::Bh3 => format!("{domain}/common/bh3_self_help_query/UserGachaQuery/GetUserGacha?{qs}"),
        GameId::Petitplanet | GameId::Nexusanima => String::new(),
    }
}

pub fn get_fallback_uid_urls(game: GameId, domain: &str, qs: &str) -> Vec<String> {
    match game {
        GameId::Beyond => ["301", "200", "302", "500", "100"]
            .iter()
            .map(|pool| {
                format!(
                    "{domain}/gacha_info/api/getGachaLog?{qs}&gacha_type={pool}&page=1&size=5&end_id=0"
                )
            })
            .collect(),
        GameId::StarrailBlindbox => ["11", "1", "12", "2", "21", "22"]
            .iter()
            .map(|pool| {
                let api_path = if *pool == "21" || *pool == "22" {
                    "getLdGachaLog"
                } else {
                    "getGachaLog"
                };
                format!(
                    "{domain}/common/hkrpg_gacha_record/api/{api_path}?{qs}&gacha_type={pool}&page=1&size=5&end_id=0"
                )
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub fn clean_search_params(game: GameId, pairs: &mut Vec<(String, String)>) {
    let remove = |list: &mut Vec<(String, String)>, keys: &[&str]| {
        list.retain(|(k, _)| !keys.contains(&k.as_str()));
    };
    let get = |list: &[(String, String)], key: &str| -> Option<String> {
        list.iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    let set = |list: &mut Vec<(String, String)>, key: &str, val: String| {
        if let Some((_, existing)) = list.iter_mut().find(|(k, _)| k == key) {
            *existing = val;
        } else {
            list.push((key.to_string(), val));
        }
    };

    match game {
        GameId::Genshin => remove(pairs, &["page", "size", "gacha_type", "end_id"]),
        GameId::Beyond => {
            remove(pairs, &["page", "size", "gacha_type", "end_id"]);
            if let Some(raw_lang) = get(pairs, "lang") {
                let normalized = normalize_beyond_lang(&raw_lang);
                if !normalized.is_empty() {
                    set(pairs, "lang", normalized);
                }
            }
        }
        GameId::Starrail => remove(pairs, &["page", "size", "gacha_type", "end_id"]),
        GameId::StarrailBlindbox => {
            remove(pairs, &["page", "size", "gacha_type", "end_id", "max_id"])
        }
        GameId::Zzz => remove(
            pairs,
            &["page", "size", "real_gacha_type", "gacha_type", "end_id"],
        ),
        GameId::Bh3 => {
            let host_biz = get(pairs, "game_biz").unwrap_or_default();
            remove(pairs, &["page", "size", "end_id"]);
            if get(pairs, "authkey_ver").as_deref().unwrap_or("").is_empty() {
                set(pairs, "authkey_ver", "1".to_string());
            }
            if get(pairs, "sign_type").as_deref().unwrap_or("").is_empty() {
                set(pairs, "sign_type", "2".to_string());
            }
            match get(pairs, "auth_appid").as_deref() {
                None | Some("") | Some("webview_gacha") => {
                    set(pairs, "auth_appid", "csc".to_string());
                }
                _ => {}
            }
            if get(pairs, "source").as_deref().unwrap_or("").is_empty() {
                set(pairs, "source", "service-center".to_string());
            }
            if get(pairs, "source_point").as_deref().unwrap_or("").is_empty() {
                set(pairs, "source_point", "SvcCenterSelf".to_string());
            }
            if get(pairs, "win_direction").as_deref().unwrap_or("").is_empty() {
                set(pairs, "win_direction", "portrait".to_string());
            }
            if host_biz.is_empty() {
                set(pairs, "game_biz", "bh3_cn".to_string());
            }
            if get(pairs, "page_id").as_deref().unwrap_or("").is_empty() {
                set(
                    pairs,
                    "page_id",
                    get_bh3_default_page_id("", &host_biz).to_string(),
                );
            }
        }
        GameId::Petitplanet | GameId::Nexusanima => {}
    }
}

pub fn format_local_lang(game: GameId, local_lang: &str) -> String {
    match game {
        GameId::Genshin => {
            if local_lang.is_empty() {
                String::new()
            } else if !local_lang.starts_with("zh-") {
                local_lang.split('-').next().unwrap_or(local_lang).to_string()
            } else {
                local_lang.to_string()
            }
        }
        GameId::Beyond => normalize_beyond_lang(local_lang),
        GameId::StarrailBlindbox => normalize_blindbox_lang(local_lang).to_string(),
        GameId::Bh3 => normalize_bh3_lang(local_lang).to_string(),
        _ => local_lang.to_string(),
    }
}

pub fn get_log_entries(
    game: GameId,
    user_home: &Path,
    log_type: i32,
    app_locale: &str,
) -> Vec<LogEntry> {
    let is_zh_cn = app_locale.eq_ignore_ascii_case("zh-CN") || app_locale.eq_ignore_ascii_case("zh_CN");
    match game {
        GameId::Genshin | GameId::Beyond => {
            let cn = LogEntry {
                kind: "cn",
                path: user_home.join("AppData/LocalLow/miHoYo/原神/output_log.txt"),
                mode: LogReadMode::Cache,
                data_dir_regex: Some(r"[A-Za-z]:/.+(?:GenshinImpact_Data|YuanShen_Data)"),
            };
            let os = LogEntry {
                kind: "os",
                path: user_home.join("AppData/LocalLow/miHoYo/Genshin Impact/output_log.txt"),
                mode: LogReadMode::Cache,
                data_dir_regex: Some(r"[A-Za-z]:/.+(?:GenshinImpact_Data|YuanShen_Data)"),
            };
            let cloud = LogEntry {
                kind: "cloud",
                path: user_home.join("AppData/Local/miHoYo/GenshinImpactCloudGame/config/logs/MiHoYoSDK.log"),
                mode: LogReadMode::Direct,
                data_dir_regex: None,
            };
            match log_type {
                1 => vec![cn],
                2 => vec![os],
                3 => vec![cloud],
                _ => {
                    if is_zh_cn {
                        vec![cn, os, cloud]
                    } else {
                        vec![os, cn, cloud]
                    }
                }
            }
        }
        GameId::Starrail | GameId::StarrailBlindbox => {
            let cn = LogEntry {
                kind: "cn",
                path: user_home.join("AppData/LocalLow/miHoYo/崩坏：星穹铁道/Player.log"),
                mode: LogReadMode::Cache,
                data_dir_regex: Some(r"(?i)[A-Za-z]:/.*?/StarRail_Data/"),
            };
            let os = LogEntry {
                kind: "os",
                path: user_home.join("AppData/LocalLow/Cognosphere/Star Rail/Player.log"),
                mode: LogReadMode::Cache,
                data_dir_regex: Some(r"(?i)[A-Za-z]:/.*?/StarRail_Data/"),
            };
            match log_type {
                1 => vec![cn],
                2 => vec![os],
                _ => {
                    if is_zh_cn {
                        vec![cn, os]
                    } else {
                        vec![os, cn]
                    }
                }
            }
        }
        GameId::Zzz => {
            let cn = LogEntry {
                kind: "cn",
                path: user_home.join("AppData/LocalLow/miHoYo/绝区零/Player.log"),
                mode: LogReadMode::Zzz,
                data_dir_regex: Some(r"(?i)([A-Za-z]:/.*?/)ZenlessZoneZero_Data"),
            };
            let os = LogEntry {
                kind: "os",
                path: user_home.join("AppData/LocalLow/miHoYo/ZenlessZoneZero/Player.log"),
                mode: LogReadMode::Zzz,
                data_dir_regex: Some(r"(?i)([A-Za-z]:/.*?/)ZenlessZoneZero_Data"),
            };
            match log_type {
                1 => vec![cn],
                2 => vec![os],
                _ => {
                    if is_zh_cn {
                        vec![cn, os]
                    } else {
                        vec![os, cn]
                    }
                }
            }
        }
        GameId::Bh3 => {
            let re = Some(r"(?i)[A-Za-z]:/.+BH3_Data");
            let cn = vec![
                LogEntry {
                    kind: "cn",
                    path: user_home.join("AppData/LocalLow/miHoYo/崩坏3/output_log.txt"),
                    mode: LogReadMode::Cache,
                    data_dir_regex: re,
                },
                LogEntry {
                    kind: "cn",
                    path: user_home.join("AppData/LocalLow/miHoYo/崩坏3/Player.log"),
                    mode: LogReadMode::Cache,
                    data_dir_regex: re,
                },
            ];
            let os = vec![
                LogEntry {
                    kind: "os",
                    path: user_home.join("AppData/LocalLow/miHoYo/Honkai Impact 3rd/output_log.txt"),
                    mode: LogReadMode::Cache,
                    data_dir_regex: re,
                },
                LogEntry {
                    kind: "os",
                    path: user_home.join("AppData/LocalLow/miHoYo/Honkai Impact 3rd/Player.log"),
                    mode: LogReadMode::Cache,
                    data_dir_regex: re,
                },
                LogEntry {
                    kind: "os",
                    path: user_home.join("AppData/LocalLow/miHoYo/Honkai Impact 3/output_log.txt"),
                    mode: LogReadMode::Cache,
                    data_dir_regex: re,
                },
                LogEntry {
                    kind: "os",
                    path: user_home.join("AppData/LocalLow/miHoYo/Honkai Impact 3/Player.log"),
                    mode: LogReadMode::Cache,
                    data_dir_regex: re,
                },
                LogEntry {
                    kind: "os",
                    path: user_home.join("AppData/LocalLow/miHoYo/崩坏3/output_log.txt"),
                    mode: LogReadMode::Cache,
                    data_dir_regex: re,
                },
            ];
            match log_type {
                1 => cn,
                2 => os,
                _ => {
                    let mut all = Vec::new();
                    if is_zh_cn {
                        all.extend(cn);
                        all.extend(os);
                    } else {
                        all.extend(os);
                        all.extend(cn);
                    }
                    all
                }
            }
        }
        GameId::Petitplanet | GameId::Nexusanima => Vec::new(),
    }
}

fn candidate_url_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"https?://[^\x00-\x20\x7f-\uffff"'<>]+"#).unwrap())
}

fn has_nonempty_authkey(query: &str) -> bool {
    query.split('&').any(|part| {
        part.strip_prefix("authkey=")
            .is_some_and(|v| !v.is_empty() && !v.starts_with('#'))
    })
}

fn has_game_biz_prefix(s: &str, prefix: &str) -> bool {
    let needle = format!("game_biz={prefix}");
    let mut start = 0;
    while let Some(pos) = s[start..].find(&needle) {
        let after = start + pos + needle.len();
        if s.as_bytes()
            .get(after)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
        {
            return true;
        }
        start = after;
    }
    false
}

pub fn matches_game_url(game: GameId, url_str: &str, fallback: bool) -> bool {
    let Some((before_q, after_q)) = url_str.split_once('?') else {
        return false;
    };
    let query = after_q.split('#').next().unwrap_or(after_q);
    if !has_nonempty_authkey(query) {
        return false;
    }
    match game {
        GameId::Genshin => {
            query.contains("auth_appid=webview_gacha") && has_game_biz_prefix(query, "hk4e_")
        }
        GameId::Beyond => {
            if fallback {
                matches_game_url(GameId::Genshin, url_str, false)
            } else {
                before_q.contains("e20250716gacha")
                    || before_q.contains("getBeyondGachaLog")
                    || url_str.contains("e20250716gacha")
                    || url_str.contains("getBeyondGachaLog")
            }
        }
        GameId::Starrail => {
            query.contains("auth_appid=webview_gacha") && has_game_biz_prefix(query, "hkrpg_")
        }
        GameId::StarrailBlindbox => {
            if fallback {
                matches_game_url(GameId::Starrail, url_str, false)
            } else {
                before_q.contains("e20260928wishrate")
                    || before_q.contains("getBlindBoxLog")
                    || url_str.contains("e20260928wishrate")
                    || url_str.contains("getBlindBoxLog")
            }
        }
        GameId::Zzz => {
            if fallback {
                return false;
            }
            if url_str.contains("bh3_self_help_query")
                || url_str.contains("hkrpg_gacha_record")
                || url_str.contains("getBeyondGachaLog")
                || has_game_biz_prefix(url_str, "hk4e_")
                || has_game_biz_prefix(url_str, "hkrpg_")
                || has_game_biz_prefix(url_str, "bh3_")
            {
                return false;
            }
            let has_nap_marker = url_str.contains("-nap")
                || url_str.contains("/nap/")
                || url_str.contains("e20230424gacha")
                || has_game_biz_prefix(url_str, "nap_")
                || url_str.contains("real_gacha_type=")
                || url_str.contains("/common/gacha_record/api/getGachaLog");
            let has_query_marker = query.contains("auth_appid=webview_gacha")
                || query.contains("getGachaLog")
                || query.contains("e20230424gacha")
                || query.contains("end_id=")
                || has_game_biz_prefix(query, "nap_");
            has_nap_marker && has_query_marker
        }
        GameId::Bh3 => {
            if fallback {
                has_game_biz_prefix(query, "bh3_")
            } else {
                url_str.contains("bh3_self_help_query")
                    || url_str.contains("csc-service-center-fe")
                    || has_game_biz_prefix(url_str, "bh3_")
                    || url_str.contains("auth_appid=csc")
            }
        }
        GameId::Petitplanet | GameId::Nexusanima => false,
    }
}

pub fn extract_matching_urls(game: GameId, text: &str, fallback: bool) -> Vec<String> {
    if game.is_pending() {
        return Vec::new();
    }
    candidate_url_regex()
        .find_iter(text)
        .map(|m| m.as_str())
        .filter(|u| matches_game_url(game, u, fallback))
        .map(|s| s.to_string())
        .collect()
}

pub fn is_proxy_target_host(host_or_url: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?i)(?:webstatic(?:[^.]{2,10})?|gs|act|cs|public-operation-[^.]+|api-takumi[^.]*|sg-public-api)\.(?:mihoyo|hoyoverse)\.com")
            .unwrap()
    });
    re.is_match(host_or_url)
}

#[derive(Debug, Clone, Deserialize)]
struct GachaTypeEntry {
    key: String,
    name: String,
}

fn parse_gacha_type_table(raw: &str) -> HashMap<String, Vec<(String, String)>> {
    let val: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
    let mut out = HashMap::new();
    if let Some(obj) = val.as_object() {
        for (lang, list_val) in obj {
            if let Ok(entries) = serde_json::from_value::<Vec<GachaTypeEntry>>(list_val.clone()) {
                out.insert(
                    lang.clone(),
                    entries.into_iter().map(|e| (e.key, e.name)).collect(),
                );
            }
        }
    } else if let Some(arr) = val.as_array() {
        for pair in arr {
            if let Some(p) = pair.as_array()
                && p.len() >= 2
                && let Some(lang) = p[0].as_str()
                && let Ok(entries) = serde_json::from_value::<Vec<GachaTypeEntry>>(p[1].clone())
            {
                out.insert(
                    lang.to_string(),
                    entries.into_iter().map(|e| (e.key, e.name)).collect(),
                );
            }
        }
    }
    out
}

type GachaTypeTableMap = HashMap<GameId, HashMap<String, Vec<(String, String)>>>;

fn gacha_type_tables() -> &'static GachaTypeTableMap {
    static TABLES: OnceLock<GachaTypeTableMap> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut m = HashMap::new();
        m.insert(
            GameId::Genshin,
            parse_gacha_type_table(include_str!("../../../src/games/genshin/gachaType.json")),
        );
        m.insert(
            GameId::Beyond,
            parse_gacha_type_table(include_str!("../../../src/games/beyond/gachaType.json")),
        );
        m.insert(
            GameId::Starrail,
            parse_gacha_type_table(include_str!("../../../src/games/starrail/gachaType.json")),
        );
        m.insert(
            GameId::StarrailBlindbox,
            parse_gacha_type_table(include_str!(
                "../../../src/games/starrail_blindbox/gachaType.json"
            )),
        );
        m.insert(
            GameId::Zzz,
            parse_gacha_type_table(include_str!("../../../src/games/zzz/gachaType.json")),
        );
        m.insert(
            GameId::Bh3,
            parse_gacha_type_table(include_str!("../../../src/games/bh3/gachaType.json")),
        );
        m.insert(
            GameId::Petitplanet,
            parse_gacha_type_table(include_str!("../../../src/games/petitplanet/gachaType.json")),
        );
        m.insert(
            GameId::Nexusanima,
            parse_gacha_type_table(include_str!("../../../src/games/nexusanima/gachaType.json")),
        );
        m
    })
}

pub fn get_gacha_type_map(game: GameId, lang: &str) -> Vec<(String, String)> {
    let tables = gacha_type_tables();
    let Some(table) = tables.get(&game) else {
        return Vec::new();
    };
    let resolved_lang = match game {
        GameId::Beyond => {
            let n = normalize_beyond_lang(lang);
            if n.is_empty() {
                "en-us".to_string()
            } else {
                n
            }
        }
        GameId::StarrailBlindbox => normalize_blindbox_lang(&detect_locale(Some(lang))).to_string(),
        GameId::Bh3 => normalize_bh3_lang(&detect_locale(Some(lang))).to_string(),
        GameId::Genshin => {
            let l = lang.trim().to_lowercase();
            if table.contains_key(&l) {
                l
            } else if let Some(fixed) = fix_local_lang(&l) {
                fixed.to_string()
            } else {
                detect_locale(Some(lang))
            }
        }
        _ => detect_locale(Some(lang)),
    };

    let list = table
        .get(&resolved_lang)
        .or_else(|| table.get("en-us"))
        .or_else(|| table.get("zh-cn"))
        .cloned()
        .unwrap_or_default();

    if matches!(game, GameId::Genshin | GameId::Beyond) {
        let mut ordered = Vec::new();
        for key in game.default_order() {
            if let Some((_, name)) = list.iter().find(|(k, _)| k == key) {
                ordered.push(((*key).to_string(), name.clone()));
            }
        }
        if !ordered.is_empty() {
            return ordered;
        }
    }
    list
}

pub fn get_default_type_map(game: GameId) -> Vec<(String, String)> {
    get_gacha_type_map(game, "zh-cn")
}

/// Exact `detectDataGame` port matching `src/games/registry.js:167-240`.
pub fn detect_data_game(data: &Value) -> Option<GameId> {
    let obj = data.as_object()?;
    let result = obj.get("result")?;
    if let Some(g) = obj.get("game").and_then(|v| v.as_str()).and_then(GameId::parse) {
        return Some(g);
    }

    let entries: Vec<(String, &Vec<Value>)> = if let Some(arr) = result.as_array() {
        arr.iter()
            .filter_map(|pair| {
                let p = pair.as_array()?;
                let k = crate::models::value_to_string(p.first()?);
                let list = p.get(1)?.as_array()?;
                Some((k, list))
            })
            .collect()
    } else if let Some(map) = result.as_object() {
        map.iter()
            .filter_map(|(k, v)| Some((k.clone(), v.as_array()?)))
            .collect()
    } else {
        Vec::new()
    };

    for (key_str, list) in &entries {
        if let Some(first) = list.first()
            && first.is_array()
        {
            return Some(GameId::Genshin);
        }
        if key_str.starts_with("bh3_") {
            return Some(GameId::Bh3);
        }
        if key_str.starts_with("hyg_") {
            return Some(GameId::Petitplanet);
        }
        if key_str.starts_with("hna_") {
            return Some(GameId::Nexusanima);
        }
        if key_str == "1001" {
            return Some(GameId::StarrailBlindbox);
        }
        if matches!(
            key_str.as_str(),
            "1000" | "2000" | "20011" | "20012" | "20021" | "20022"
        ) {
            return Some(GameId::Beyond);
        }
        if matches!(key_str.as_str(), "301" | "302" | "200" | "400" | "500" | "100") {
            return Some(GameId::Genshin);
        }
        if matches!(key_str.as_str(), "11" | "12" | "21" | "22") {
            return Some(GameId::Starrail);
        }
        if matches!(key_str.as_str(), "3" | "5" | "102" | "103") {
            return Some(GameId::Zzz);
        }
    }

    static RE_BLINDBOX: OnceLock<Regex> = OnceLock::new();
    static RE_BH3: OnceLock<Regex> = OnceLock::new();
    static RE_BEYOND: OnceLock<Regex> = OnceLock::new();
    static RE_ZZZ: OnceLock<Regex> = OnceLock::new();
    static RE_HSR: OnceLock<Regex> = OnceLock::new();
    static RE_GENSHIN: OnceLock<Regex> = OnceLock::new();

    let re_blindbox = RE_BLINDBOX.get_or_init(|| {
        Regex::new(r"(?i)(星际潮玩|星際潮玩|Interstellar Collectibles|奇美拉|猫猫狸|貓貓狸|星間トレンドトイ|성간 트렌드 토이)")
            .unwrap()
    });
    let re_bh3 = RE_BH3.get_or_init(|| {
        Regex::new(r"(?i)(圣痕|聖痕|协同者|協同者|武装人偶|武裝人偶|角色补给|角色補給|装备补给|裝備補給|家园补给|家園補給|协同补给|協同補給|服装补给|服裝補給|扩充补给|精准补给|Battlesuit Supply|Equipment Supply|AstralOp|Dorm Supply|Outfit Supply|Stigmata?)")
            .unwrap()
    });
    let re_beyond = RE_BEYOND.get_or_init(|| {
        Regex::new(r"(?i)(装扮套装|裝扮套裝|装扮部件|裝扮部件|装扮形录|裝扮形錄|互动动作|互動動作|互动表情|互動表情|Cosmetic Set|Cosmetic Component|Cosmetic Catalog|Interactive Actions?|Interactive Expressions?|颂愿|頌願|星願|축원|\bOdes?\b|Ода|ภาวนา|Ca Tụng)")
            .unwrap()
    });
    let re_zzz = RE_ZZZ.get_or_init(|| {
        Regex::new(r"(?i)(音擎|代理人|邦布|Bangboo|W-Engine|Agent|エージェント|ボンプ|音動機|에이전트|W-엔진|独家|频段|調頻|调频|Channel)")
            .unwrap()
    });
    let re_hsr = RE_HSR.get_or_init(|| {
        Regex::new(r"(?i)(光锥|光錐|Light Cone|Lichtkegel|Cono|cône|光円錐|광추|跃迁|躍遷|Warp|Jump|Saut|Salto|Прыжок|跳躍|워프|Bước Nhảy)")
            .unwrap()
    });
    let re_genshin = RE_GENSHIN.get_or_init(|| {
        Regex::new(r"(?i)(祈愿|祈願|Wish|Gebet|Gachapón|Vœux|Oração|Молитва|기원|อธิษฐาน|Cầu Nguyện|Permohonan)")
            .unwrap()
    });

    for (_, list) in &entries {
        for item in *list {
            if item.is_array() {
                return Some(GameId::Genshin);
            }
            if let Some(iobj) = item.as_object() {
                if iobj.contains_key("blind_box_sub_rarity")
                    || iobj.contains_key("pet_id")
                    || iobj.contains_key("chroma_appearance_id")
                    || iobj.contains_key("pool_id")
                {
                    return Some(GameId::StarrailBlindbox);
                }
                if iobj.contains_key("raw_content") {
                    return Some(GameId::Bh3);
                }
                let item_type = iobj.get("item_type").and_then(|v| v.as_str()).unwrap_or("");
                if !item_type.is_empty() && re_bh3.is_match(item_type) {
                    return Some(GameId::Bh3);
                }
                if iobj.contains_key("op_gacha_type")
                    || iobj.contains_key("schedule_id")
                    || iobj.contains_key("item_name")
                {
                    return Some(GameId::Beyond);
                }
                if !item_type.is_empty() && re_beyond.is_match(item_type) {
                    return Some(GameId::Beyond);
                }
                if iobj
                    .get("rank_type")
                    .map(crate::models::value_to_string)
                    .as_deref()
                    == Some("2")
                {
                    return Some(GameId::Zzz);
                }
                if !item_type.is_empty() && re_zzz.is_match(item_type) {
                    return Some(GameId::Zzz);
                }
                if !item_type.is_empty() && re_hsr.is_match(item_type) {
                    return Some(GameId::Starrail);
                }
            }
        }
    }

    if let Some(tm) = obj.get("typeMap") {
        let mut parts: Vec<String> = Vec::new();
        if let Some(arr) = tm.as_array() {
            for pair in arr {
                if let Some(p) = pair.as_array()
                    && let Some(v) = p.get(1).and_then(|x| x.as_str())
                {
                    parts.push(v.to_string());
                }
            }
        } else if let Some(map) = tm.as_object() {
            for v in map.values() {
                if let Some(s) = v.as_str() {
                    parts.push(s.to_string());
                }
            }
        }
        let joined = parts.join(" ");
        if re_blindbox.is_match(&joined) {
            return Some(GameId::StarrailBlindbox);
        }
        if re_bh3.is_match(&joined) {
            return Some(GameId::Bh3);
        }
        if re_beyond.is_match(&joined) {
            return Some(GameId::Beyond);
        }
        if re_genshin.is_match(&joined) {
            return Some(GameId::Genshin);
        }
        if re_zzz.is_match(&joined) {
            return Some(GameId::Zzz);
        }
        if re_hsr.is_match(&joined) {
            return Some(GameId::Starrail);
        }
    }

    None
}

pub fn build_query_string(pairs: &[(String, String)]) -> String {
    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        ser.append_pair(k, v);
    }
    ser.finish()
}

pub fn parse_and_clean_url(game: GameId, raw_url: &str) -> Result<(String, Vec<(String, String)>), String> {
    let fixed = crate::utils::fix_authkey(raw_url.trim());
    let parsed = Url::parse(&fixed).map_err(|e| format!("Invalid URL: {e}"))?;
    let host = parsed.host_str().unwrap_or("");
    let domain = get_api_domain(game, host).to_string();
    let mut pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    clean_search_params(game, &mut pairs);
    Ok((domain, pairs))
}
