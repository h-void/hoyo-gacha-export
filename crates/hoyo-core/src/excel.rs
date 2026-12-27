use std::collections::HashSet;

use rust_xlsxwriter::{Color, Format, FormatBorder, Workbook};
use serde_json::Value;

use crate::games::{get_beyond_sub_pool_label, get_blindbox_sub_rarity_label};
use crate::i18n::{get_text, i18n_for_game};
use crate::models::{
    AccountData, GameId, item_gacha_type, item_id, item_name, item_rank_str, item_time,
    item_type_str, value_to_string,
};

/// Sanitizes and deduplicates Excel sheet names while strictly obeying the 31-char Excel limit
/// and preserving distinguishing trailing suffixes (regression #115).
pub fn sanitize_sheet_name(
    raw_label: &str,
    pool_key: &str,
    used: &mut HashSet<String>,
) -> String {
    let cleaned: String = raw_label
        .chars()
        .map(|c| {
            if matches!(c, '*' | '?' | ':' | '/' | '\\' | '[' | ']') {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .to_string();
    let label = if cleaned.is_empty() {
        format!("Pool_{pool_key}")
    } else {
        cleaned
    };

    let base = if label.chars().count() <= 31 {
        label.clone()
    } else {
        let prefix = format!("{pool_key} …");
        let prefix_len = prefix.chars().count();
        let tail_budget = 31usize.saturating_sub(prefix_len);
        let chars: Vec<char> = label.chars().collect();
        let tail: String = chars[chars.len().saturating_sub(tail_budget)..]
            .iter()
            .collect();
        format!("{prefix}{tail}")
    };

    if used.insert(base.to_lowercase()) {
        return base;
    }

    let suffix = format!("_{pool_key}");
    let suf_len = suffix.chars().count();
    let head_budget = 31usize.saturating_sub(suf_len);
    let head: String = base.chars().take(head_budget).collect();
    let candidate = format!("{head}{suffix}");
    if used.insert(candidate.to_lowercase()) {
        return candidate;
    }

    let mut idx = 2usize;
    loop {
        let suf = format!("_{pool_key}_{idx}");
        let budget = 31usize.saturating_sub(suf.chars().count());
        let h: String = base.chars().take(budget).collect();
        let cand = format!("{h}{suf}");
        if used.insert(cand.to_lowercase()) {
            return cand;
        }
        idx += 1;
    }
}

fn rank_font_color(game: GameId, pool_key: &str, rank_str: &str) -> u32 {
    match game {
        GameId::Zzz => match rank_str {
            "2" => 0x8E8E8E,
            "3" => 0xA256E1,
            "4" => 0xBD6932,
            _ => 0x333333,
        },
        GameId::Beyond => match rank_str {
            "2" => 0x8E8E8E,
            "3" => {
                if pool_key == "1000" {
                    0x5470C6
                } else {
                    0x8E8E8E
                }
            }
            "4" => 0xA256E1,
            "5" => 0xBD6932,
            _ => 0x333333,
        },
        _ => match rank_str {
            "3" => 0x8E8E8E,
            "4" => 0xA256E1,
            "5" => 0xBD6932,
            _ => 0x333333,
        },
    }
}

fn make_border_format(base: Format) -> Format {
    base.set_border(FormatBorder::Thin)
        .set_border_color(Color::RGB(0xC4C2BF))
}

pub fn build_excel_bytes(
    game: GameId,
    account: &AccountData,
    ui_lang: &str,
) -> Result<Vec<u8>, String> {
    if account.result.is_empty() {
        return Err("数据为空".to_string());
    }

    let active_i18n = i18n_for_game(game, ui_lang);
    let custom_font = get_text(active_i18n, "excel.customFont");
    let header_time = get_text(active_i18n, "excel.header.time");
    let header_name = get_text(active_i18n, "excel.header.name");
    let header_type = get_text(active_i18n, "excel.header.type");
    let header_rank = get_text(active_i18n, "excel.header.rank");
    let header_total = get_text(active_i18n, "excel.header.total");
    let header_pity = get_text(active_i18n, "excel.header.pity");
    let header_remark = get_text(active_i18n, "excel.header.remark");
    let wish2_label = get_text(active_i18n, "excel.wish2");

    let is_zh = ui_lang.to_lowercase().starts_with("zh");
    let wide_layout = matches!(
        game,
        GameId::Beyond | GameId::Bh3 | GameId::StarrailBlindbox
    );
    let widths: [f64; 7] = match (is_zh, wide_layout) {
        (true, false) => [24.0, 14.0, 8.0, 8.0, 8.0, 8.0, 8.0],
        (true, true) => [24.0, 24.0, 14.0, 12.0, 8.0, 8.0, 20.0],
        (false, false) => [24.0, 32.0, 16.0, 12.0, 12.0, 12.0, 8.0],
        (false, true) => [24.0, 32.0, 20.0, 14.0, 12.0, 12.0, 24.0],
    };

    let mut header_fmt = make_border_format(
        Format::new()
            .set_background_color(Color::RGB(0xDBD7D3))
            .set_font_color(Color::RGB(0x757575))
            .set_bold(),
    );
    if !custom_font.is_empty() {
        header_fmt = header_fmt.set_font_name(custom_font);
    }

    let mut wb = Workbook::new();
    let mut used_names: HashSet<String> = HashSet::new();
    let mut raw_rows: Vec<[String; 10]> = Vec::new();

    for (pool_key, logs) in &account.result {
        let label = account
            .get_type_name(pool_key)
            .unwrap_or(pool_key.as_str());
        let sheet_name = sanitize_sheet_name(label, pool_key, &mut used_names);
        let sheet = wb
            .add_worksheet()
            .set_name(&sheet_name)
            .map_err(|e| format!("add worksheet failed: {e}"))?;
        sheet
            .set_freeze_panes(1, 0)
            .map_err(|e| format!("freeze panes failed: {e}"))?;

        for (col, w) in widths.iter().enumerate() {
            sheet
                .set_column_width(col as u16, *w)
                .map_err(|e| format!("set col width failed: {e}"))?;
        }

        let headers = [
            if header_time.is_empty() { "Time" } else { header_time },
            if header_name.is_empty() { "Name" } else { header_name },
            if header_type.is_empty() { "Type" } else { header_type },
            if header_rank.is_empty() { "Rank" } else { header_rank },
            if header_total.is_empty() { "Total" } else { header_total },
            if header_pity.is_empty() { "Pity" } else { header_pity },
            if header_remark.is_empty() { "Remark" } else { header_remark },
        ];
        for (col, h) in headers.iter().enumerate() {
            sheet
                .write_string_with_format(0, col as u16, *h, &header_fmt)
                .map_err(|e| format!("write header failed: {e}"))?;
        }

        let reset_rank = match game {
            GameId::Zzz => "4",
            GameId::Beyond if pool_key == "1000" => "4",
            _ => "5",
        };
        let lowest_rank = if game == GameId::Zzz || (game == GameId::Beyond && pool_key == "1000") {
            "2"
        } else {
            "3"
        };

        let mut total = 0u32;
        let mut pity = 0u32;

        for (idx, log) in logs.iter().enumerate() {
            let row = (idx + 1) as u32;
            total += 1;
            pity += 1;

            let time = item_time(log);
            let name = item_name(log);
            let itype = item_type_str(log);
            let rank_str = item_rank_str(log);
            let gacha_type = {
                let g = item_gacha_type(log);
                if g.is_empty() {
                    pool_key.clone()
                } else {
                    g
                }
            };

            let remark = build_remark(game, pool_key, &gacha_type, log, ui_lang, wish2_label);

            let color = rank_font_color(game, pool_key, &rank_str);
            let mut row_fmt = make_border_format(
                Format::new()
                    .set_background_color(Color::RGB(0xEBEBEB))
                    .set_font_color(Color::RGB(color)),
            );
            if rank_str != lowest_rank {
                row_fmt = row_fmt.set_bold();
            }
            if !custom_font.is_empty() {
                row_fmt = row_fmt.set_font_name(custom_font);
            }

            sheet
                .write_string_with_format(row, 0, &time, &row_fmt)
                .map_err(|e| e.to_string())?;
            sheet
                .write_string_with_format(row, 1, &name, &row_fmt)
                .map_err(|e| e.to_string())?;
            sheet
                .write_string_with_format(row, 2, &itype, &row_fmt)
                .map_err(|e| e.to_string())?;

            // Exact rank cell type & localized display matching src/main/excel.js:150-207
            match game {
                GameId::Genshin | GameId::Beyond | GameId::StarrailBlindbox => {
                    let rank_num: f64 = rank_str.parse().unwrap_or(3.0);
                    sheet
                        .write_number_with_format(row, 3, rank_num, &row_fmt)
                        .map_err(|e| e.to_string())?;
                }
                GameId::Zzz => {
                    let label_key = match rank_str.as_str() {
                        "4" => "excel.star4",
                        "3" => "excel.star3",
                        "2" => "excel.star2",
                        _ => "",
                    };
                    let display = if !label_key.is_empty() {
                        let t = get_text(active_i18n, label_key);
                        if t.is_empty() { rank_str.as_str() } else { t }
                    } else {
                        rank_str.as_str()
                    };
                    sheet
                        .write_string_with_format(row, 3, display, &row_fmt)
                        .map_err(|e| e.to_string())?;
                }
                GameId::Bh3 => {
                    let label_key = match rank_str.as_str() {
                        "5" => "excel.star5",
                        "4" => "excel.star4",
                        "3" => "excel.star3",
                        _ => "",
                    };
                    let display = if !label_key.is_empty() {
                        let t = get_text(active_i18n, label_key);
                        if t.is_empty() { rank_str.as_str() } else { t }
                    } else {
                        rank_str.as_str()
                    };
                    sheet
                        .write_string_with_format(row, 3, display, &row_fmt)
                        .map_err(|e| e.to_string())?;
                }
                _ => {
                    sheet
                        .write_string_with_format(row, 3, &rank_str, &row_fmt)
                        .map_err(|e| e.to_string())?;
                }
            }

            sheet
                .write_number_with_format(row, 4, f64::from(total), &row_fmt)
                .map_err(|e| e.to_string())?;
            sheet
                .write_number_with_format(row, 5, f64::from(pity), &row_fmt)
                .map_err(|e| e.to_string())?;
            sheet
                .write_string_with_format(row, 6, &remark, &row_fmt)
                .map_err(|e| e.to_string())?;

            if rank_str == reset_rank {
                pity = 0;
            }

            let gacha_id = log
                .get("gacha_id")
                .or_else(|| log.get("schedule_id"))
                .or_else(|| log.get("pool_id"))
                .map(value_to_string)
                .unwrap_or_default();
            let iid = log
                .get("item_id")
                .map(value_to_string)
                .unwrap_or_default();
            raw_rows.push([
                gacha_id,
                gacha_type,
                item_id(log),
                iid,
                itype,
                account.lang.clone(),
                name,
                rank_str,
                time,
                account.uid.clone(),
            ]);
        }
    }

    // Trailing `rawData` worksheet
    let raw_sheet = wb
        .add_worksheet()
        .set_name("rawData")
        .map_err(|e| format!("add rawData sheet failed: {e}"))?;
    raw_sheet
        .set_freeze_panes(1, 0)
        .map_err(|e| format!("freeze rawData failed: {e}"))?;
    let raw_headers = [
        "gacha_id",
        "gacha_type",
        "id",
        "item_id",
        "item_type",
        "lang",
        "name",
        "rank_type",
        "time",
        "uid",
    ];
    for (col, h) in raw_headers.iter().enumerate() {
        raw_sheet
            .write_string(0, col as u16, *h)
            .map_err(|e| e.to_string())?;
    }
    for (idx, row_vals) in raw_rows.iter().enumerate() {
        let r = (idx + 1) as u32;
        for (col, val) in row_vals.iter().enumerate() {
            raw_sheet
                .write_string(r, col as u16, val)
                .map_err(|e| e.to_string())?;
        }
    }

    wb.save_to_buffer()
        .map_err(|e| format!("save workbook failed: {e}"))
}

fn build_remark(
    game: GameId,
    pool_key: &str,
    gacha_type: &str,
    log: &Value,
    ui_lang: &str,
    wish2_label: &str,
) -> String {
    match game {
        GameId::Genshin => {
            if pool_key == "301" && gacha_type == "400" {
                if wish2_label.is_empty() {
                    "祈愿2".to_string()
                } else {
                    wish2_label.to_string()
                }
            } else {
                String::new()
            }
        }
        GameId::Beyond => {
            if pool_key == "2000" {
                let op = log
                    .get("op_gacha_type")
                    .map(value_to_string)
                    .unwrap_or_default();
                if !op.is_empty() && op != "2000" {
                    return get_beyond_sub_pool_label(&op, ui_lang);
                }
            }
            String::new()
        }
        GameId::StarrailBlindbox => {
            let sub = log
                .get("blind_box_sub_rarity")
                .map(value_to_string)
                .unwrap_or_default();
            if !sub.is_empty() {
                get_blindbox_sub_rarity_label(&sub, ui_lang)
            } else {
                String::new()
            }
        }
        GameId::Bh3 => log
            .get("raw_content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    }
}
