use std::fs;
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
use chrono::{NaiveDateTime, TimeDelta};
use md5::{Digest, Md5};
use rand::RngCore;
use regex::Regex;
use scrypt::{Params as ScryptParams, scrypt};
use serde::Serialize;

type Aes192CbcEnc = cbc::Encryptor<aes::Aes192>;
type Aes192CbcDec = cbc::Decryptor<aes::Aes192>;

pub const LANG_ENTRIES: &[(&str, &str)] = &[
    ("zh-cn", "简体中文"),
    ("zh-tw", "繁體中文"),
    ("de-de", "Deutsch"),
    ("en-us", "English"),
    ("es-es", "Español"),
    ("fr-fr", "Français"),
    ("id-id", "Indonesia"),
    ("ja-jp", "日本語"),
    ("ko-kr", "한국어"),
    ("pt-pt", "Português"),
    ("ru-ru", "Pусский"),
    ("th-th", "ภาษาไทย"),
    ("vi-vn", "Tiếng Việt"),
];

pub fn lang_map_entries() -> Vec<(String, String)> {
    LANG_ENTRIES
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

pub fn fix_local_lang(raw: &str) -> Option<&'static str> {
    match raw.trim().to_lowercase().as_str() {
        "en" | "en-us" => Some("en-us"),
        "fr" | "fr-fr" => Some("fr-fr"),
        "de" | "de-de" => Some("de-de"),
        "es" | "es-es" => Some("es-es"),
        "pt" | "pt-pt" => Some("pt-pt"),
        "ru" | "ru-ru" => Some("ru-ru"),
        "ja" | "ja-jp" | "jp" => Some("ja-jp"),
        "ko" | "ko-kr" | "kr" => Some("ko-kr"),
        "th" | "th-th" => Some("th-th"),
        "vi" | "vi-vn" => Some("vi-vn"),
        "id" | "id-id" => Some("id-id"),
        "zh-cn" | "chs" => Some("zh-cn"),
        "zh-tw" | "cht" => Some("zh-tw"),
        "tr" | "tr-tr" => Some("tr-tr"),
        "it" | "it-it" => Some("it-it"),
        _ => None,
    }
}

pub fn detect_locale(value: Option<&str>) -> String {
    let sys;
    let raw = match value {
        Some(v) if !v.trim().is_empty() => v.trim(),
        _ => {
            sys = sys_locale::get_locale().unwrap_or_else(|| "zh-CN".to_string());
            sys.as_str()
        }
    };
    let lower = raw.replace('_', "-").to_lowercase();
    let table: &[(&str, &[&str])] = &[
        ("zh-cn", &["zh", "zh-cn", "zh-sg", "zh-hans"]),
        ("zh-tw", &["zh-tw", "zh-hk", "zh-mo", "zh-hant"]),
        ("de-de", &["de-at", "de-ch", "de-de", "de"]),
        (
            "en-us",
            &[
                "en-au", "en-ca", "en-gb", "en-nz", "en-us", "en-za", "en",
            ],
        ),
        ("es-es", &["es", "es-es", "es-419"]),
        ("fr-fr", &["fr-ca", "fr-ch", "fr-fr", "fr"]),
        ("id-id", &["id", "id-id"]),
        ("ja-jp", &["ja", "ja-jp"]),
        ("ko-kr", &["ko", "ko-kr"]),
        ("pt-pt", &["pt-br", "pt-pt", "pt"]),
        ("ru-ru", &["ru", "ru-ru"]),
        ("th-th", &["th", "th-th"]),
        ("vi-vn", &["vi", "vi-vn"]),
    ];
    for (key, list) in table {
        if lower == *key || list.iter().any(|item| *item == lower) {
            return (*key).to_string();
        }
    }
    "zh-cn".to_string()
}

pub fn app_locale_string() -> String {
    sys_locale::get_locale().unwrap_or_else(|| "zh-CN".to_string())
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn authkey_mask(text: &str) -> String {
    static RE_SECRET_PARAM: OnceLock<Regex> = OnceLock::new();
    static RE_UID_PARAM: OnceLock<Regex> = OnceLock::new();
    static RE_JSON_FIELD: OnceLock<Regex> = OnceLock::new();
    static RE_WIN_BACKSLASH: OnceLock<Regex> = OnceLock::new();
    static RE_WIN_SLASH: OnceLock<Regex> = OnceLock::new();
    static RE_FILE_URI: OnceLock<Regex> = OnceLock::new();
    static RE_POSIX_HOME: OnceLock<Regex> = OnceLock::new();

    let re_secret = RE_SECRET_PARAM.get_or_init(|| {
        Regex::new(r"(?i)\b(authkey|ltoken(?:_v2)?|cookie_token(?:_v2)?|stoken(?:_v2)?|account_mid_v2|ltmid_v2)=[^&\s;\x22'<>]+")
            .unwrap()
    });
    let re_uid = RE_UID_PARAM.get_or_init(|| {
        Regex::new(r"(?i)\b(uid|game_uid|role_id|player_id|community_select_uid|account_id|ltuid(?:_v2)?)=[0-9A-Za-z_-]+")
            .unwrap()
    });
    let re_json = RE_JSON_FIELD.get_or_init(|| {
        Regex::new(r#"(?i)("(?:authkey|ltoken(?:_v2)?|cookie_token(?:_v2)?|stoken(?:_v2)?|account_mid_v2|ltmid_v2|uid|game_uid|role_id|player_id|community_select_uid|account_id|ltuid(?:_v2)?)"\s*:\s*)(?:"[^"]*"|\d+)"#)
            .unwrap()
    });
    let re_win_bs = RE_WIN_BACKSLASH
        .get_or_init(|| Regex::new(r#"(?i)([A-Za-z]:\\Users\\)([^\\/\s"'<>|]+)"#).unwrap());
    let re_win_sl = RE_WIN_SLASH
        .get_or_init(|| Regex::new(r#"(?i)([A-Za-z]:/Users/)([^\\/\s"'<>|]+)"#).unwrap());
    let re_file = RE_FILE_URI
        .get_or_init(|| Regex::new(r#"(?i)(file:///(?:Users|home)/)([^\\/\s"'<>|]+)"#).unwrap());
    let re_posix = RE_POSIX_HOME
        .get_or_init(|| Regex::new(r#"(^|[\s"'(=,\[])(/(?:Users|home)/)([^\\/\s"'<>|]+)"#).unwrap());

    let s = re_secret.replace_all(text, "$1=***");
    let s = re_uid.replace_all(&s, "$1=***");
    let s = re_json.replace_all(&s, r#"$1"***""#);
    let s = re_win_bs.replace_all(&s, "${1}***");
    let s = re_win_sl.replace_all(&s, "${1}***");
    let s = re_file.replace_all(&s, "${1}***");
    re_posix.replace_all(&s, "${1}${2}***").into_owned()
}

pub fn format_masked_uid(uid: &str, masked: bool) -> String {
    if !masked || uid.is_empty() || uid == "0" {
        return uid.to_string();
    }
    let chars: Vec<char> = uid.chars().collect();
    if chars.len() <= 4 {
        return "****".to_string();
    }
    if chars.len() <= 6 {
        let first = chars[0];
        let last = chars[chars.len() - 1];
        return format!("{first}***{last}");
    }
    let prefix: String = chars[..3].iter().collect();
    let suffix: String = chars[chars.len() - 3..].iter().collect();
    format!("{prefix}***{suffix}")
}

pub fn convert_time_zone(
    date_time_str: &str,
    from_tz: Option<i32>,
    to_tz: Option<i32>,
) -> String {
    let (Some(from), Some(to)) = (from_tz, to_tz) else {
        return date_time_str.to_string();
    };
    if from == to {
        return date_time_str.to_string();
    }
    let normalized = date_time_str.trim().replace('T', " ");
    let Ok(dt) = NaiveDateTime::parse_from_str(&normalized, "%Y-%m-%d %H:%M:%S") else {
        return date_time_str.to_string();
    };
    let shifted = dt + TimeDelta::hours(i64::from(to - from));
    shifted.format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn infer_timezone_from_uid(uid: &str) -> i32 {
    let first = uid.trim().chars().next();
    match first {
        Some('6') => -5,
        Some('7') => 1,
        _ => 8,
    }
}

pub fn derive_scrypt_key(seed: &str) -> [u8; 24] {
    let params = ScryptParams::new(14, 8, 1, 24).expect("valid scrypt params");
    let mut key = [0u8; 24];
    scrypt(seed.as_bytes(), b"hk4e", &params, &mut key).expect("scrypt derivation");
    key
}

pub fn cipher_aes(seed: &str, plaintext: &str) -> String {
    let key = derive_scrypt_key(seed);
    let iv = [0u8; 16];
    let enc = Aes192CbcEnc::new(&key.into(), &iv.into());
    let ct = enc.encrypt_padded_vec_mut::<Pkcs7>(plaintext.as_bytes());
    hex::encode(ct)
}

pub fn decipher_aes(seed: &str, ciphertext_hex: &str) -> Result<String, String> {
    let key = derive_scrypt_key(seed);
    let iv = [0u8; 16];
    let bytes = hex::decode(ciphertext_hex.trim()).map_err(|e| e.to_string())?;
    let dec = Aes192CbcDec::new(&key.into(), &iv.into());
    let pt = dec
        .decrypt_padded_vec_mut::<Pkcs7>(&bytes)
        .map_err(|e| format!("decrypt failed: {e}"))?;
    String::from_utf8(pt).map_err(|e| e.to_string())
}

pub fn md5_hex(data: &[u8]) -> String {
    let mut hasher = Md5::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

pub fn local_ip() -> String {
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0")
        && sock.connect("8.8.8.8:80").is_ok()
        && let Ok(addr) = sock.local_addr()
    {
        let ip = addr.ip().to_string();
        if !ip.is_empty() && ip != "127.0.0.1" && ip != "0.0.0.0" {
            return ip;
        }
    }
    "127.0.0.1".to_string()
}

pub fn write_bytes_atomic(file_path: &Path, content: &[u8]) -> Result<(), String> {
    if let Some(parent) = file_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create_dir_all failed: {e}"))?;
    }
    let dir = file_path.parent().unwrap_or_else(|| Path::new("."));
    let basename = file_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("data.json");
    let mut rand_bytes = [0u8; 4];
    rand::thread_rng().fill_bytes(&mut rand_bytes);
    let tmp_name = format!(
        ".{basename}.{}.{}.{}.tmp",
        std::process::id(),
        now_ms(),
        hex::encode(rand_bytes)
    );
    let tmp_path = dir.join(tmp_name);

    if let Err(e) = fs::write(&tmp_path, content) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("write tmp failed: {e}"));
    }

    let max_retries = 4usize;
    for attempt in 0..=max_retries {
        match fs::rename(&tmp_path, file_path) {
            Ok(()) => return Ok(()),
            Err(err) => {
                // On Windows, fs::rename onto existing destination may fail with AlreadyExists/PermissionDenied;
                // retry transiently and fall back to copy+remove if needed on the last attempt.
                let transient = matches!(
                    err.kind(),
                    std::io::ErrorKind::PermissionDenied
                        | std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::AlreadyExists
                );
                if attempt == max_retries || !transient {
                    #[cfg(windows)]
                    if fs::copy(&tmp_path, file_path).is_ok() {
                        let _ = fs::remove_file(&tmp_path);
                        return Ok(());
                    }
                    let _ = fs::remove_file(&tmp_path);
                    return Err(format!("rename tmp failed: {err}"));
                }
                std::thread::sleep(Duration::from_millis(40 * (attempt as u64 + 1)));
            }
        }
    }
    let _ = fs::remove_file(&tmp_path);
    Err("atomic write exhausted retries".to_string())
}

pub fn write_json_atomic<T: Serialize>(
    file_path: &Path,
    data: &T,
    pretty: bool,
) -> Result<(), String> {
    let mut json = if pretty {
        serde_json::to_string_pretty(data).map_err(|e| e.to_string())?
    } else {
        serde_json::to_string(data).map_err(|e| e.to_string())?
    };
    json.push('\n');
    write_bytes_atomic(file_path, json.as_bytes())
}

pub fn write_json_with_tabs<T: Serialize>(file_path: &Path, data: &T) -> Result<(), String> {
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"\t");
    let mut buf = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
    data.serialize(&mut ser).map_err(|e| e.to_string())?;
    write_bytes_atomic(file_path, &buf)
}

/// Binary-safe Chromium `data_2` cache text normalization matching JS `normalizeCacheText`.
pub fn normalize_cache_bytes(raw: &[u8]) -> String {
    let mut out = String::with_capacity(raw.len().min(1024 * 1024));
    let mut prev_newline = false;
    for &b in raw {
        if (0x20..0x7f).contains(&b) {
            out.push(b as char);
            prev_newline = false;
        } else if !prev_newline {
            out.push('\n');
            prev_newline = true;
        }
    }
    // Split Chromium cache record markers `(1|0)/0/` immediately preceding `http://` or `https://`
    let mut result = String::with_capacity(out.len());
    let bytes = out.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + 4 < bytes.len()
            && (bytes[i] == b'1' || bytes[i] == b'0')
            && &bytes[i + 1..i + 4] == b"/0/"
            && (bytes[i + 4..].starts_with(b"https://") || bytes[i + 4..].starts_with(b"http://"))
        {
            result.push('\n');
            i += 4;
        } else {
            result.push(bytes[i] as char);
            i += 1;
        }
    }
    result
}

pub fn normalize_cache_text(raw: &str) -> String {
    normalize_cache_bytes(raw.as_bytes())
}

/// Scans `<game_path>/webCaches/Cache/Cache_Data/data_2` and `<game_path>/webCaches/<ver>/Cache/Cache_Data/data_2`,
/// selecting the newest `data_2` by mtime.
pub fn get_cache_text(game_path: &Path) -> Option<(String, PathBuf)> {
    let web_caches = game_path.join("webCaches");
    let mut candidates = vec![
        web_caches
            .join("Cache")
            .join("Cache_Data")
            .join("data_2"),
    ];
    if let Ok(entries) = fs::read_dir(&web_caches) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                candidates.push(p.join("Cache").join("Cache_Data").join("data_2"));
            }
        }
    }

    let mut existing: Vec<(PathBuf, SystemTime)> = Vec::new();
    for path in candidates {
        if let Ok(meta) = fs::metadata(&path)
            && meta.is_file()
        {
            let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
            existing.push((path, mtime));
        }
    }
    if existing.is_empty() {
        return None;
    }
    existing.sort_by_key(|a| std::cmp::Reverse(a.1));
    let latest_path = existing[0].0.clone();
    let raw = fs::read(&latest_path).ok()?;
    Some((normalize_cache_bytes(&raw), latest_path))
}

/// Percent-encodes raw unencoded `authkey` containing `=` without `%` (matching `fixAuthkey`).
pub fn fix_authkey(raw_url: &str) -> String {
    let Some(q_idx) = raw_url.find('?') else {
        return raw_url.to_string();
    };
    let hash_idx = raw_url[q_idx..].find('#').map(|i| q_idx + i);
    let query_end = hash_idx.unwrap_or(raw_url.len());
    let query = &raw_url[q_idx + 1..query_end];
    let mut changed = false;
    let mut parts: Vec<String> = Vec::new();
    for part in query.split('&') {
        if let Some(val) = part.strip_prefix("authkey=")
            && val.contains('=')
            && !val.contains('%')
        {
            changed = true;
            let encoded: String = url::form_urlencoded::byte_serialize(val.as_bytes()).collect();
            parts.push(format!("authkey={encoded}"));
            continue;
        }
        parts.push(part.to_string());
    }
    if !changed {
        return raw_url.to_string();
    }
    let suffix = hash_idx.map(|i| &raw_url[i..]).unwrap_or("");
    format!("{}?{}{}", &raw_url[..q_idx], parts.join("&"), suffix)
}

pub fn resolve_user_home_path() -> PathBuf {
    #[cfg(not(windows))]
    if let Ok(wine_prefix) = std::env::var("WINEPREFIX")
        && !wine_prefix.trim().is_empty()
    {
        let user = std::env::var("USER").unwrap_or_else(|_| "steamuser".to_string());
        return PathBuf::from(wine_prefix)
            .join("drive_c")
            .join("users")
            .join(user);
    }
    if let Ok(up) = std::env::var("USERPROFILE")
        && !up.trim().is_empty()
    {
        return PathBuf::from(up);
    }
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub fn append_masked_log(user_data_dir: &Path, level: &str, msg: &str) {
    let masked = authkey_mask(msg);
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    let line = format!("[{level}][{ts}]{masked}\r\n");
    let _ = fs::create_dir_all(user_data_dir);
    let log_path = user_data_dir.join("log.txt");
    if let Ok(mut f) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
    {
        use std::io::Write;
        let _ = f.write_all(line.as_bytes());
    }
}
