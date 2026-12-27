pub mod config;
pub mod excel;
pub mod fetcher;
pub mod games;
pub mod i18n;
pub mod id_map;
pub mod merge;
pub mod models;
pub mod proxy;
pub mod storage;
pub mod uigf;
pub mod utils;

use std::time::Duration;

use semver::Version;
use serde_json::Value;

/// Checks GitHub Releases API for a newer semver version of `h-void/hoyo-gacha-export`.
pub async fn check_latest_release(current_version: &str) -> Option<String> {
    let cur = Version::parse(current_version.trim_start_matches(['v', 'V'])).ok()?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .ok()?;
    let resp = client
        .get("https://api.github.com/repos/h-void/hoyo-gacha-export/releases/latest")
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", format!("hoyo-gacha-export/{current_version}"))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val = resp.json::<Value>().await.ok()?;
    let latest_raw = val
        .get("tag_name")
        .and_then(|v| v.as_str())?
        .trim_start_matches(['v', 'V'])
        .to_string();
    let latest = Version::parse(&latest_raw).ok()?;
    if latest > cur {
        Some(latest_raw)
    } else {
        None
    }
}
