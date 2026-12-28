use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde_json::{Map, Value};

use crate::models::GameId;

type FlatTable = BTreeMap<String, String>;

fn parse_flat(raw: &str) -> FlatTable {
    serde_json::from_str::<FlatTable>(raw).unwrap_or_default()
}

fn raw_game_i18n(game: GameId, lang: &str) -> Option<FlatTable> {
    let s: Option<&str> = match game {
        GameId::Genshin => match lang {
            "zh-cn" => Some(include_str!("../../../src/games/genshin/i18n/简体中文.json")),
            "zh-tw" => Some(include_str!("../../../src/games/genshin/i18n/繁體中文.json")),
            "de-de" => Some(include_str!("../../../src/games/genshin/i18n/Deutsch.json")),
            "en-us" => Some(include_str!("../../../src/games/genshin/i18n/English.json")),
            "es-es" => Some(include_str!("../../../src/games/genshin/i18n/Español.json")),
            "fr-fr" => Some(include_str!("../../../src/games/genshin/i18n/Français.json")),
            "id-id" => Some(include_str!("../../../src/games/genshin/i18n/Indonesia.json")),
            "ja-jp" => Some(include_str!("../../../src/games/genshin/i18n/日本語.json")),
            "ko-kr" => Some(include_str!("../../../src/games/genshin/i18n/한국어.json")),
            "pt-pt" => Some(include_str!("../../../src/games/genshin/i18n/Português.json")),
            "ru-ru" => Some(include_str!("../../../src/games/genshin/i18n/Pусский.json")),
            "th-th" => Some(include_str!("../../../src/games/genshin/i18n/ภาษาไทย.json")),
            "vi-vn" => Some(include_str!("../../../src/games/genshin/i18n/Tiếng Việt.json")),
            _ => None,
        },
        GameId::Beyond => match lang {
            "zh-cn" => Some(include_str!("../../../src/games/beyond/i18n/简体中文.json")),
            "zh-tw" => Some(include_str!("../../../src/games/beyond/i18n/繁體中文.json")),
            "en-us" => Some(include_str!("../../../src/games/beyond/i18n/English.json")),
            _ => None,
        },
        GameId::Starrail => match lang {
            "zh-cn" => Some(include_str!("../../../src/games/starrail/i18n/简体中文.json")),
            "zh-tw" => Some(include_str!("../../../src/games/starrail/i18n/繁體中文.json")),
            "de-de" => Some(include_str!("../../../src/games/starrail/i18n/Deutsch.json")),
            "en-us" => Some(include_str!("../../../src/games/starrail/i18n/English.json")),
            "es-es" => Some(include_str!("../../../src/games/starrail/i18n/Español.json")),
            "fr-fr" => Some(include_str!("../../../src/games/starrail/i18n/Français.json")),
            "id-id" => Some(include_str!("../../../src/games/starrail/i18n/Indonesia.json")),
            "ja-jp" => Some(include_str!("../../../src/games/starrail/i18n/日本語.json")),
            "ko-kr" => Some(include_str!("../../../src/games/starrail/i18n/한국어.json")),
            "pt-pt" => Some(include_str!("../../../src/games/starrail/i18n/Português.json")),
            "ru-ru" => Some(include_str!("../../../src/games/starrail/i18n/Pусский.json")),
            "th-th" => Some(include_str!("../../../src/games/starrail/i18n/ภาษาไทย.json")),
            "vi-vn" => Some(include_str!("../../../src/games/starrail/i18n/Tiếng Việt.json")),
            _ => None,
        },
        GameId::StarrailBlindbox => match lang {
            "zh-cn" => Some(include_str!(
                "../../../src/games/starrail_blindbox/i18n/简体中文.json"
            )),
            "zh-tw" => Some(include_str!(
                "../../../src/games/starrail_blindbox/i18n/繁體中文.json"
            )),
            "en-us" => Some(include_str!(
                "../../../src/games/starrail_blindbox/i18n/English.json"
            )),
            _ => None,
        },
        GameId::Zzz => match lang {
            "zh-cn" => Some(include_str!("../../../src/games/zzz/i18n/简体中文.json")),
            "zh-tw" => Some(include_str!("../../../src/games/zzz/i18n/繁體中文.json")),
            "en-us" => Some(include_str!("../../../src/games/zzz/i18n/English.json")),
            _ => None,
        },
        GameId::Bh3 => match lang {
            "zh-cn" => Some(include_str!("../../../src/games/bh3/i18n/简体中文.json")),
            "zh-tw" => Some(include_str!("../../../src/games/bh3/i18n/繁體中文.json")),
            "en-us" => Some(include_str!("../../../src/games/bh3/i18n/English.json")),
            _ => None,
        },
        GameId::Petitplanet => match lang {
            "zh-cn" => Some(include_str!(
                "../../../src/games/petitplanet/i18n/简体中文.json"
            )),
            "zh-tw" => Some(include_str!(
                "../../../src/games/petitplanet/i18n/繁體中文.json"
            )),
            "en-us" => Some(include_str!(
                "../../../src/games/petitplanet/i18n/English.json"
            )),
            _ => None,
        },
        GameId::Nexusanima => match lang {
            "zh-cn" => Some(include_str!(
                "../../../src/games/nexusanima/i18n/简体中文.json"
            )),
            "zh-tw" => Some(include_str!(
                "../../../src/games/nexusanima/i18n/繁體中文.json"
            )),
            "en-us" => Some(include_str!(
                "../../../src/games/nexusanima/i18n/English.json"
            )),
            _ => None,
        },
    };
    s.map(parse_flat)
}

const UNIFIED_ZH_CN: &[(&str, &str)] = &[
    ("ui.win.appTitle", "米哈游抽卡记录导出工具"),
    ("ui.game.genshin", "原神"),
    ("ui.game.beyond", "千星奇域"),
    ("ui.game.starrail", "星穹铁道"),
    ("ui.game.starrail_blindbox", "星际潮玩"),
    ("ui.game.zzz", "绝区零"),
    ("ui.game.bh3", "崩坏3"),
    ("ui.game.petitplanet", "星布谷地"),
    ("ui.game.nexusanima", "因缘精灵"),
    ("ui.gameGroup.more", "更多游戏"),
    ("ui.gameStatus.upcoming_hyg", "12/04公测"),
    ("ui.gameStatus.upcoming_hna", "2027春"),
    ("ui.gameType.label", "类型"),
    ("ui.gameType.poolFilter", "卡池"),
    ("ui.gameType.allPools", "全部卡池"),
    ("ui.gameType.wish", "祈愿"),
    ("ui.gameType.beyond", "千星奇域 · 颂愿"),
    ("ui.gameType.warp", "跃迁"),
    ("ui.gameType.blindbox", "星际潮玩"),
    ("ui.gameType.signal", "调频"),
    ("ui.gameType.supply", "补给"),
    ("ui.gameType.gacha", "抽卡"),
    ("ui.button.files", "导入/导出"),
    ("ui.button.uigf", "导出UIGF"),
    ("ui.button.exportGameJson", "导出当前游戏JSON"),
    ("ui.button.import", "导入JSON / UIGF"),
    ("ui.button.cloud", "云原神"),
    ("ui.button.copyApiUrl", "复制API链接"),
    ("ui.extra.apiUrlCopied", "API链接已复制"),
    ("ui.common.data", "数据"),
    ("ui.common.dataManage", "数据管理"),
    ("ui.common.game", "游戏"),
    ("ui.common.type", "类型"),
    ("ui.common.updateTime", "更新日期"),
    ("ui.common.status", "状态"),
    ("ui.common.action", "操作"),
    ("ui.common.deleted", "已删除"),
    ("ui.common.normal", "正常"),
    ("ui.common.delete", "删除"),
    ("ui.common.restore", "恢复"),
    ("ui.setting.dataManagerHint", "可以删除或恢复不需要的本地记录。"),
    ("ui.setting.maskUid", "隐藏 UID"),
    (
        "ui.setting.maskUidHint",
        "开启后在界面中对 UID 中间位进行脱敏显示，适合录屏或截图分享。",
    ),
    ("ui.setting.idVersion", "ID 数据库版本"),
    ("ui.setting.uigfAllAccounts", "导出全部选中账号（支持跨游戏合并）"),
    ("ui.setting.uigfReadable", "格式化JSON"),
    ("ui.setting.uigfGenshinTitle", "JSON / UIGF 选项"),
    ("ui.setting.uigf30Export", "导出原神 UIGF v3.0"),
    ("ui.uigf.title", "请选择要导出的账号 (UIGF v4.2)"),
    ("ui.uigf.selectAll", "全选"),
    ("ui.uigf.emptySelection", "请至少选择一个账号"),
    ("ui.uigf.importSuccess", "数据导入成功"),
    ("ui.uigf.exportSuccess", "数据导出成功"),
    ("uigf.fileType", "抽卡记录 JSON (UIGF v4.2 / v3.0 / 可移植备份)"),
    ("ui.about.license", "本工具为开源软件，源代码使用 MIT 协议授权"),
    ("ui.about.creditsTitle", "致谢与上游项目声明"),
    (
        "ui.about.creditsIntro",
        "本项目整合了米哈游全系电脑端游戏抽卡记录导出能力，参考并致谢以下开源项目：",
    ),
];

const UNIFIED_ZH_TW: &[(&str, &str)] = &[
    ("ui.win.appTitle", "米哈遊抽卡紀錄匯出工具"),
    ("ui.game.genshin", "原神"),
    ("ui.game.beyond", "千星奇域"),
    ("ui.game.starrail", "星穹鐵道"),
    ("ui.game.starrail_blindbox", "星際潮玩"),
    ("ui.game.zzz", "絕區零"),
    ("ui.game.bh3", "崩壞3rd"),
    ("ui.game.petitplanet", "星布谷地"),
    ("ui.game.nexusanima", "因緣精靈"),
    ("ui.gameGroup.more", "更多遊戲"),
    ("ui.gameStatus.upcoming_hyg", "12/04公測"),
    ("ui.gameStatus.upcoming_hna", "2027春"),
    ("ui.gameType.label", "類型"),
    ("ui.gameType.poolFilter", "卡池"),
    ("ui.gameType.allPools", "全部卡池"),
    ("ui.gameType.wish", "祈願"),
    ("ui.gameType.beyond", "千星奇域 · 頌願"),
    ("ui.gameType.warp", "躍遷"),
    ("ui.gameType.blindbox", "星際潮玩"),
    ("ui.gameType.signal", "調頻"),
    ("ui.gameType.supply", "補給"),
    ("ui.gameType.gacha", "抽卡"),
    ("ui.button.files", "匯入/匯出"),
    ("ui.button.uigf", "匯出UIGF"),
    ("ui.button.exportGameJson", "匯出目前遊戲JSON"),
    ("ui.button.import", "匯入JSON / UIGF"),
    ("ui.button.cloud", "雲原神"),
    ("ui.button.copyApiUrl", "複製API連結"),
    ("ui.extra.apiUrlCopied", "API連結已複製"),
    ("ui.common.data", "資料"),
    ("ui.common.dataManage", "資料管理"),
    ("ui.common.game", "遊戲"),
    ("ui.common.type", "類型"),
    ("ui.common.updateTime", "更新日期"),
    ("ui.common.status", "狀態"),
    ("ui.common.action", "操作"),
    ("ui.common.deleted", "已刪除"),
    ("ui.common.normal", "正常"),
    ("ui.common.delete", "刪除"),
    ("ui.common.restore", "恢復"),
    ("ui.setting.dataManagerHint", "可以刪除或恢復不需要的本地紀錄。"),
    ("ui.setting.maskUid", "隱藏 UID"),
    (
        "ui.setting.maskUidHint",
        "開啟後在介面中對 UID 中間位進行遮罩顯示，適合錄影或截圖分享。",
    ),
    ("ui.setting.idVersion", "ID 資料庫版本"),
    ("ui.setting.uigfAllAccounts", "匯出全部選中帳號（支援跨遊戲合併）"),
    ("ui.setting.uigfReadable", "格式化JSON"),
    ("ui.setting.uigfGenshinTitle", "JSON / UIGF 選項"),
    ("ui.setting.uigf30Export", "匯出原神 UIGF v3.0"),
    ("ui.uigf.title", "請選擇要匯出的帳號 (UIGF v4.2)"),
    ("ui.uigf.selectAll", "全選"),
    ("ui.uigf.emptySelection", "請至少選擇一個帳號"),
    ("ui.uigf.importSuccess", "資料匯入成功"),
    ("ui.uigf.exportSuccess", "資料匯出成功"),
    ("uigf.fileType", "抽卡紀錄 JSON (UIGF v4.2 / v3.0 / 可移植備份)"),
    ("ui.about.license", "本工具為開源軟體，原始碼使用 MIT 授權條款"),
    ("ui.about.creditsTitle", "致謝與上游專案聲明"),
    (
        "ui.about.creditsIntro",
        "本專案整合了米哈遊全系列電腦端遊戲抽卡紀錄匯出能力，參考並致謝以下開源專案：",
    ),
];

const UNIFIED_EN_US: &[(&str, &str)] = &[
    ("ui.win.appTitle", "HoYo Gacha History Exporter"),
    ("ui.game.genshin", "Genshin Impact"),
    ("ui.game.beyond", "Miliastra Wonderland"),
    ("ui.game.starrail", "Honkai: Star Rail"),
    ("ui.game.starrail_blindbox", "Interstellar Collectibles"),
    ("ui.game.zzz", "Zenless Zone Zero"),
    ("ui.game.bh3", "Honkai Impact 3rd"),
    ("ui.game.petitplanet", "Petit Planet"),
    ("ui.game.nexusanima", "Honkai: Nexus Anima"),
    ("ui.gameGroup.more", "More Games"),
    ("ui.gameStatus.upcoming_hyg", "Dec 4"),
    ("ui.gameStatus.upcoming_hna", "2027"),
    ("ui.gameType.label", "Type"),
    ("ui.gameType.poolFilter", "Banner"),
    ("ui.gameType.allPools", "All Banners"),
    ("ui.gameType.wish", "Wish"),
    ("ui.gameType.beyond", "Miliastra Wonderland (Odes)"),
    ("ui.gameType.warp", "Warp"),
    ("ui.gameType.blindbox", "Interstellar Collectibles"),
    ("ui.gameType.signal", "Signal Search"),
    ("ui.gameType.supply", "Supply"),
    ("ui.gameType.gacha", "Gacha"),
    ("ui.button.files", "Import/Export"),
    ("ui.button.uigf", "Export UIGF"),
    ("ui.button.exportGameJson", "Export Game JSON"),
    ("ui.button.import", "Import JSON / UIGF"),
    ("ui.button.cloud", "Cloud Genshin"),
    ("ui.button.copyApiUrl", "Copy API URL"),
    ("ui.extra.apiUrlCopied", "API URL Copied"),
    ("ui.common.data", "Data"),
    ("ui.common.dataManage", "Data Management"),
    ("ui.common.game", "Game"),
    ("ui.common.type", "Type"),
    ("ui.common.updateTime", "Update Date"),
    ("ui.common.status", "Status"),
    ("ui.common.action", "Action"),
    ("ui.common.deleted", "Deleted"),
    ("ui.common.normal", "Normal"),
    ("ui.common.delete", "Delete"),
    ("ui.common.restore", "Restore"),
    (
        "ui.setting.dataManagerHint",
        "Unnecessary local records can be hidden or restored.",
    ),
    ("ui.setting.maskUid", "Mask UID"),
    (
        "ui.setting.maskUidHint",
        "Mask middle digits of UIDs in the UI for screenshots and streaming.",
    ),
    ("ui.setting.idVersion", "ID database version"),
    (
        "ui.setting.uigfAllAccounts",
        "Export all selected accounts (cross-game UIGF v4.2)",
    ),
    ("ui.setting.uigfReadable", "Readable JSON"),
    ("ui.setting.uigfGenshinTitle", "JSON / UIGF Options"),
    ("ui.setting.uigf30Export", "Export Genshin UIGF v3.0"),
    ("ui.uigf.title", "Select accounts to export (UIGF v4.2)"),
    ("ui.uigf.selectAll", "Select All"),
    (
        "ui.uigf.emptySelection",
        "Please select at least one account",
    ),
    ("ui.uigf.importSuccess", "Data imported successfully"),
    ("ui.uigf.exportSuccess", "Data exported successfully"),
    (
        "uigf.fileType",
        "Gacha History JSON (UIGF v4.2 / v3.0 / Portable Backup)",
    ),
    (
        "ui.about.license",
        "This software is open source under the MIT License.",
    ),
    ("ui.about.creditsTitle", "Credits & Upstream Attribution"),
    (
        "ui.about.creditsIntro",
        "This unified HoYoverse PC gacha exporter integrates and adapts the following open-source projects with gratitude to their authors:",
    ),
];

const LOCALIZED_GAME_NAMES: &[(&str, &[(&str, &str)])] = &[
    (
        "beyond",
        &[
            ("zh-cn", "千星奇域"),
            ("zh-tw", "千星奇域"),
            ("ja-jp", "星々の幻境"),
            ("ko-kr", "별바다 세계"),
        ],
    ),
    (
        "starrail_blindbox",
        &[
            ("zh-cn", "星际潮玩"),
            ("zh-tw", "星際潮玩"),
            ("ja-jp", "星間トレンドトイ"),
            ("ko-kr", "성간 트렌드 토이"),
        ],
    ),
    (
        "bh3",
        &[
            ("zh-cn", "崩坏3"),
            ("zh-tw", "崩壞3rd"),
            ("ja-jp", "崩壊3rd"),
            ("ko-kr", "붕괴3rd"),
        ],
    ),
    (
        "petitplanet",
        &[
            ("zh-cn", "星布谷地"),
            ("zh-tw", "星布谷地"),
            ("ja-jp", "プチプラネット"),
            ("ko-kr", "쁘띠 플래닛"),
        ],
    ),
    (
        "nexusanima",
        &[
            ("zh-cn", "因缘精灵"),
            ("zh-tw", "因緣精靈"),
            ("ja-jp", "崩壊：ネクサスアニマ"),
            ("ko-kr", "붕괴: 넥서스 아니마"),
        ],
    ),
];

fn slice_to_map(pairs: &[(&str, &str)]) -> FlatTable {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn assign_data(base: &FlatTable, overlay: &FlatTable) -> FlatTable {
    let mut out = base.clone();
    for (k, v) in overlay {
        if !v.is_empty() {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

fn nest_flat_table(flat: &FlatTable) -> Value {
    let mut root = Map::new();
    for (dotted_key, val) in flat {
        let parts: Vec<&str> = dotted_key.split('.').collect();
        insert_nested(&mut root, &parts, Value::String(val.clone()));
    }
    Value::Object(root)
}

fn insert_nested(obj: &mut Map<String, Value>, parts: &[&str], value: Value) {
    let Some((&first, rest)) = parts.split_first() else {
        return;
    };
    if rest.is_empty() {
        obj.insert(first.to_string(), value);
        return;
    }
    let entry = obj
        .entry(first.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    if let Some(child) = entry.as_object_mut() {
        insert_nested(child, rest, value);
    }
}

fn build_all_i18n() -> BTreeMap<(GameId, String), Value> {
    let zh_cn_ov = slice_to_map(UNIFIED_ZH_CN);
    let zh_tw_ov = slice_to_map(UNIFIED_ZH_TW);
    let en_us_ov = slice_to_map(UNIFIED_EN_US);
    let mut cache = BTreeMap::new();

    for game in GameId::ALL {
        let raw_zh_cn = raw_game_i18n(game, "zh-cn").unwrap_or_default();
        let raw_zh_tw = raw_game_i18n(game, "zh-tw").unwrap_or_default();
        let raw_en_us = raw_game_i18n(game, "en-us").unwrap_or_default();

        for (lang, _) in crate::utils::LANG_ENTRIES {
            let mut base = if *lang == "zh-tw" {
                let b = assign_data(&raw_zh_cn, &raw_zh_tw);
                let u = assign_data(&zh_cn_ov, &zh_tw_ov);
                let b = assign_data(&u, &b);
                assign_data(&b, &zh_tw_ov)
            } else if *lang == "zh-cn" {
                assign_data(&raw_zh_cn, &zh_cn_ov)
            } else {
                let raw_lang = raw_game_i18n(game, lang);
                let lang_merged = match &raw_lang {
                    Some(tbl) => assign_data(&raw_en_us, tbl),
                    None => raw_en_us.clone(),
                };
                let b = assign_data(&raw_zh_cn, &lang_merged);
                let u = assign_data(&zh_cn_ov, &en_us_ov);
                let b = assign_data(&u, &b);
                if raw_lang.is_none() {
                    assign_data(&b, &en_us_ov)
                } else {
                    b
                }
            };

            for (g_key, table) in LOCALIZED_GAME_NAMES {
                if let Some((_, localized)) = table.iter().find(|(l, _)| l == lang) {
                    base.insert(format!("ui.game.{g_key}"), (*localized).to_string());
                }
            }

            let hidden_label = match game {
                GameId::Zzz | GameId::Beyond => base
                    .get("ui.setting.hideStandard")
                    .cloned()
                    .unwrap_or_else(|| "Hide Standard Banner".to_string()),
                GameId::Bh3 => base
                    .get("ui.setting.hideDorm")
                    .cloned()
                    .unwrap_or_else(|| "Hide Dorm Supply".to_string()),
                _ => base
                    .get("ui.setting.hideNovice")
                    .cloned()
                    .unwrap_or_else(|| "Hide Starter Banner".to_string()),
            };
            base.insert("ui.setting.hideHiddenPool".to_string(), hidden_label);

            cache.insert((game, (*lang).to_string()), nest_flat_table(&base));
        }
    }
    cache
}

fn cache() -> &'static BTreeMap<(GameId, String), Value> {
    static CACHE: OnceLock<BTreeMap<(GameId, String), Value>> = OnceLock::new();
    CACHE.get_or_init(build_all_i18n)
}

pub fn i18n_for_game(game: GameId, lang: &str) -> &'static Value {
    let c = cache();
    c.get(&(game, lang.to_string()))
        .or_else(|| c.get(&(game, "en-us".to_string())))
        .or_else(|| c.get(&(game, "zh-cn".to_string())))
        .or_else(|| c.get(&(GameId::Genshin, "zh-cn".to_string())))
        .expect("bundled i18n exists")
}

pub fn get_text<'a>(root: &'a Value, dotted_path: &str) -> &'a str {
    let mut cur = root;
    for part in dotted_path.split('.') {
        match cur.get(part) {
            Some(next) => cur = next,
            None => return "",
        }
    }
    cur.as_str().unwrap_or("")
}

pub fn parse_template(text: &str, vars: &[(&str, &str)]) -> String {
    let mut out = text.to_string();
    for (k, v) in vars {
        let placeholder = format!("${{{k}}}");
        out = out.replace(&placeholder, v);
    }
    out
}
