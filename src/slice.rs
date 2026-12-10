use crate::error::{LithError, Result};
use crate::parse::{format_article_cn, parse_range};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// 八段中文名与服务端 `section_spans[].field` 的对应（与 lithica-server 一致）
pub const SECTION_ALIASES: &[(&str, &str)] = &[
    ("首部", "head"),
    ("诉辩", "s_claims"),
    ("原审", "s_lower"),
    ("查明", "s_facts"),
    ("本院认为", "s_reason"),
    ("主文", "s_judg"),
    ("尾部", "s_tail"),
    ("附录", "s_appx"),
];

/// 0.1.0 用过的英文段名，作为输入别名继续接受
const LEGACY_SECTION_NAMES: &[(&str, &str)] = &[
    ("s_head", "head"),
    ("s_party", "s_claims"),
    ("s_prior", "s_lower"),
    ("s_holding", "s_judg"),
    ("s_appendix", "s_appx"),
];

pub fn canonical_section_field(input: &str) -> Result<(&'static str, &'static str)> {
    let s = input.trim();
    let s = LEGACY_SECTION_NAMES
        .iter()
        .find(|(old, _)| s.eq_ignore_ascii_case(old))
        .map(|(_, new)| *new)
        .unwrap_or(s);
    for &(cn, field) in SECTION_ALIASES {
        if s == cn || s.eq_ignore_ascii_case(field) {
            return Ok((cn, field));
        }
    }
    let allowed: Vec<&str> = SECTION_ALIASES.iter().map(|(cn, _)| *cn).collect();
    Err(LithError::Usage(format!(
        "未知的文书段落“{input}”；可选：{}",
        allowed.join("、")
    )))
}

/// 按原文 Unicode 码点（`char`）区间 `[start, end)` 精确切片
pub fn slice_chars(text: &str, start: usize, end: usize) -> String {
    if start >= end {
        return String::new();
    }
    text.chars().skip(start).take(end - start).collect()
}

pub fn char_len(text: &str) -> usize {
    text.chars().count()
}

#[derive(Debug, Clone)]
pub struct DocSliceResult {
    pub mode: &'static str,
    pub selected_text: String,
    pub selected_sections: Vec<Value>,
    pub slice_range: Option<[usize; 2]>,
    pub total_chars: usize,
    pub next_cmd: Option<String>,
}

/// 对 `GET /doc/{pkg}/{rid}` 的完整响应执行切片或生成精简摘要（brief）
pub fn apply_doc_slice(
    doc: &Value,
    target_hint: &str,
    sec: Option<&str>,
    para: Option<&str>,
    chars: Option<&str>,
    full: bool,
    brief: bool,
) -> Result<DocSliceResult> {
    let text = doc.get("text").and_then(|v| v.as_str()).unwrap_or("");
    let total_chars = char_len(text);

    // 互斥检查：显式 --sec / --para / --chars 优先
    let mode_count =
        usize::from(sec.is_some()) + usize::from(para.is_some()) + usize::from(chars.is_some());
    if mode_count > 1 {
        return Err(LithError::Usage(
            "--sec、--para、--chars 每次只能选一种切片方式".into(),
        ));
    }

    if let Some(sec_arg) = sec {
        let mut wanted = Vec::new();
        for part in sec_arg.split([',', '，']) {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            wanted.push(canonical_section_field(p)?);
        }
        if wanted.is_empty() {
            return Err(LithError::Usage("--sec 不能为空".into()));
        }
        let spans = doc
            .get("section_spans")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let mut selected_sections = Vec::new();
        let mut pieces = Vec::new();
        for &(cn, field) in &wanted {
            let mut matched_here = 0usize;
            for sp in &spans {
                let sp_field = sp.get("field").and_then(|v| v.as_str()).unwrap_or("");
                let sp_name = sp.get("name").and_then(|v| v.as_str()).unwrap_or("");
                if sp_field == field || sp_name == cn {
                    let s = sp.get("start").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                    let e = sp.get("end").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                    let body = slice_chars(text, s, e);
                    matched_here += 1;
                    selected_sections.push(json!({
                        "field": sp_field,
                        "name": sp_name,
                        "start": s,
                        "end": e,
                        "chars": char_len(&body),
                        "text": body,
                    }));
                    let header = if wanted.len() > 1 || matched_here > 1 {
                        format!("【{sp_name}】\n")
                    } else {
                        String::new()
                    };
                    pieces.push(format!("{header}{body}"));
                }
            }
        }
        let selected_text = pieces.join("\n\n");
        return Ok(DocSliceResult {
            mode: "sec",
            selected_text,
            selected_sections,
            slice_range: None,
            total_chars,
            next_cmd: None,
        });
    }

    if let Some(para_arg) = para {
        let (start_p, end_p_opt) = parse_range(para_arg)?;
        let paras = doc
            .get("paragraphs")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let total_paras = paras.len();
        let end_p = end_p_opt.unwrap_or(total_paras).min(total_paras);
        let mut lines = Vec::new();
        for p in paras.iter().take(end_p).skip(start_p.min(total_paras)) {
            if let Some(pair) = p.as_array() {
                let s = pair.first().and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let e = pair.get(1).and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                lines.push(slice_chars(text, s, e));
            }
        }
        let next_cmd = if end_p < total_paras {
            let step = (end_p - start_p).max(5);
            let next_end = (end_p + step).min(total_paras);
            Some(format!(
                "lith doc show {target_hint} --para {end_p}..{next_end}"
            ))
        } else {
            None
        };
        return Ok(DocSliceResult {
            mode: "para",
            selected_text: lines.join("\n"),
            selected_sections: Vec::new(),
            slice_range: Some([start_p.min(total_paras), end_p]),
            total_chars,
            next_cmd,
        });
    }

    if let Some(chars_arg) = chars {
        let (start_c, end_c_opt) = parse_range(chars_arg)?;
        let end_c = end_c_opt.unwrap_or(total_chars).min(total_chars);
        let s_clamped = start_c.min(total_chars);
        let body = slice_chars(text, s_clamped, end_c);
        let next_cmd = if end_c < total_chars {
            let step = (end_c - s_clamped).max(4000);
            let next_end = (end_c + step).min(total_chars);
            Some(format!(
                "lith doc show {target_hint} --chars {end_c}..{next_end}"
            ))
        } else {
            None
        };
        return Ok(DocSliceResult {
            mode: "chars",
            selected_text: body,
            selected_sections: Vec::new(),
            slice_range: Some([s_clamped, end_c]),
            total_chars,
            next_cmd,
        });
    }

    if full || !brief {
        return Ok(DocSliceResult {
            mode: "full",
            selected_text: text.to_string(),
            selected_sections: Vec::new(),
            slice_range: Some([0, total_chars]),
            total_chars,
            next_cmd: None,
        });
    }

    // brief 模式：抽取「本院认为」与「主文」，若无分段则取前 2000 字
    let spans = doc
        .get("section_spans")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut selected_sections = Vec::new();
    let mut pieces = Vec::new();
    for target_field in ["s_reason", "s_judg"] {
        for sp in &spans {
            if sp.get("field").and_then(|v| v.as_str()) == Some(target_field) {
                let s = sp.get("start").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let e = sp.get("end").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let sp_name = sp
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(target_field);
                let body = slice_chars(text, s, e);
                selected_sections.push(json!({
                    "field": target_field,
                    "name": sp_name,
                    "start": s,
                    "end": e,
                    "chars": char_len(&body),
                    "text": body,
                }));
                pieces.push(format!("【{sp_name}】\n{body}"));
            }
        }
    }
    let (selected_text, next_cmd) = if !pieces.is_empty() {
        (
            pieces.join("\n\n"),
            Some(format!("lith doc show {target_hint} --full")),
        )
    } else {
        let preview_end = total_chars.min(2000);
        let preview = slice_chars(text, 0, preview_end);
        let hint = if preview_end < total_chars {
            Some(format!(
                "lith doc show {target_hint} --chars {preview_end}..{}",
                (preview_end + 4000).min(total_chars)
            ))
        } else {
            None
        };
        (preview, hint)
    };

    Ok(DocSliceResult {
        mode: "brief",
        selected_text,
        selected_sections,
        slice_range: None,
        total_chars,
        next_cmd,
    })
}

/// 生成去重后的文书法条引用清单（供 brief 与 `--cites` 展示）
pub fn deduplicated_cites(doc: &Value) -> Vec<Value> {
    let cites = match doc.get("cites").and_then(|v| v.as_array()) {
        Some(arr) => arr,
        None => return Vec::new(),
    };
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for c in cites {
        let law_key = c.get("law_key").and_then(|v| v.as_str()).unwrap_or("");
        let art = c.get("art").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let suf = c.get("suf").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let version_id = c.get("version_id").and_then(|v| v.as_str()).unwrap_or("");
        if law_key.is_empty() || art == 0 {
            continue;
        }
        let key = (law_key.to_string(), art, suf, version_id.to_string());
        if seen.insert(key) {
            out.push(json!({
                "label": format_article_cn(law_key, art, suf),
                "law_key": law_key,
                "art": art,
                "suf": suf,
                "version_id": c.get("version_id").cloned().unwrap_or(Value::Null),
                "effective": c.get("effective").cloned().unwrap_or(Value::Null),
                "version_status": c.get("version_status").cloned().unwrap_or(Value::Null),
                "inferred_previous": c.get("inferred_previous").cloned().unwrap_or(json!(false)),
            }));
        }
    }
    out
}

/// 在字符预算内按段落/换行边界安全截断纯文本，并附加精确续读命令
pub fn apply_text_budget(text: &str, max_chars: Option<usize>, next_hint: Option<&str>) -> String {
    let Some(limit) = max_chars else {
        return text.to_string();
    };
    let total = char_len(text);
    if total <= limit {
        return text.to_string();
    }
    // 尽量在 limit 以内的最后一个换行符处截断
    let prefix: String = text.chars().take(limit).collect();
    let cut = match prefix.rfind('\n') {
        Some(byte_idx) if byte_idx > prefix.len() / 2 => &prefix[..byte_idx],
        _ => prefix.as_str(),
    };
    let shown = char_len(cut);
    let mut out = cut.trim_end().to_string();
    let (shown, total) = (
        crate::view::fmt_n(shown as u64),
        crate::view::fmt_n(total as u64),
    );
    out.push_str(&format!(
        "\n\n（输出较长，只显示了前 {shown} 字，共 {total} 字。"
    ));
    match next_hint {
        Some(hint) => out.push_str(&format!("接着读：`{hint}`）")),
        None => out.push_str("要完整输出，加 `--no-truncate`，或用 `--max-chars <字数>` 调整。）"),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slices_unicode_codepoints_accurately() {
        let text = "首部：原告张三诉被告李四。\n本院认为：构成𠀀违约！\n主文：驳回诉讼请求。";
        let chars: Vec<char> = text.chars().collect();
        let reason_start = chars.iter().position(|&c| c == '本').unwrap();
        let reason_end = chars.iter().position(|&c| c == '主').unwrap() - 1;
        let sliced = slice_chars(text, reason_start, reason_end);
        assert_eq!(sliced, "本院认为：构成𠀀违约！");
    }

    #[test]
    fn brief_extracts_reason_and_holding() {
        let text = "首部内容\n本院认为内容\n主文内容";
        let doc = json!({
            "text": text,
            "section_spans": [
                {"field": "head", "name": "首部", "start": 0, "end": 4},
                {"field": "s_reason", "name": "本院认为", "start": 5, "end": 11},
                {"field": "s_judg", "name": "主文", "start": 12, "end": 16}
            ],
            "paragraphs": [[0, 4], [5, 11], [12, 16]],
            "cites": []
        });
        let res = apply_doc_slice(&doc, "2019/1", None, None, None, false, true).unwrap();
        assert_eq!(res.mode, "brief");
        assert!(res.selected_text.contains("本院认为内容"));
        assert!(res.selected_text.contains("主文内容"));
        assert!(!res.selected_text.contains("首部内容"));
    }
}
