use crate::client::Client;
use crate::error::{LithError, Result};
use crate::parse::{COMBINED_CASE_CATEGORIES, clean_case_query, format_article_cn};
use crate::project::{FieldSpec, OutputOptions};
use crate::render::{emit, format_snippets_inline, opt_str, str_or};
use serde_json::{Value, json};

pub const SEARCH_SPEC: FieldSpec = FieldSpec {
    command: "search",
    top_fields: &["query", "laws", "cases", "docs", "warnings"],
    item_key: None,
    item_fields: &[],
    computed_fields: &[],
};

/// `lith search <检索式>`：综合检索（与网页综合检索对齐），严格串行发出法条 → 权威案例 → 裁判文书
pub fn run_combined_search(
    client: &Client,
    query: &str,
    limit: usize,
    opts: &OutputOptions,
) -> Result<String> {
    if opts.list_fields {
        return Ok(SEARCH_SPEC.format_list());
    }
    let q = query.trim();
    if q.is_empty() {
        return Err(LithError::Usage("请输入检索式，例如：`lith search 砍头息`".into()));
    }
    let lim = limit.clamp(1, 20);
    let mut warnings = Vec::new();
    let (case_q, ignored) = clean_case_query(q);
    if !ignored.is_empty() {
        warnings.push(format!(
            "综合检索中的法条/案例库已忽略文书专用条件：{}",
            ignored.join("、")
        ));
    }
    let law_q = if case_q.is_empty() { q } else { &case_q };

    // 1. 法规条文（串行，允许法规检索失败时不中断文书检索）
    let laws_val = match client.get_json(
        "/law/search",
        &[("q", law_q.to_string()), ("limit", lim.to_string())],
    ) {
        Ok(v) => v,
        Err(e) => {
            warnings.push(format!("法条检索未返回结果：{e}"));
            json!({"total": 0, "hits": []})
        }
    };

    // 2. 权威案例（前四组，串行）
    let cases_val = if case_q.trim().is_empty() {
        json!({"total": 0, "hits": []})
    } else {
        match client.get_json(
            "/cases/search",
            &[
                ("q", case_q.clone()),
                ("category", COMBINED_CASE_CATEGORIES.to_string()),
                ("limit", lim.to_string()),
            ],
        ) {
            Ok(mut v) => {
                if let Some(arr) = v.get_mut("hits").and_then(|x| x.as_array_mut()) {
                    for h in arr {
                        if let Some(cid) = h
                            .get("summary")
                            .and_then(|s| s.get("case_id"))
                            .and_then(|s| s.as_str())
                        {
                            let url = client.cfg.web_url(&format!("doc/case/{cid}"));
                            if let Some(obj) = h.as_object_mut() {
                                obj.insert("web_url".into(), json!(url));
                            }
                        }
                    }
                }
                v
            }
            Err(e) => {
                warnings.push(format!("权威案例检索未返回结果：{e}"));
                json!({"total": 0, "hits": []})
            }
        }
    };

    // 3. 裁判文书（串行）
    let mut docs_val = client.get_json(
        "/search",
        &[
            ("q", q.to_string()),
            ("limit", lim.to_string()),
            ("group", "batch".to_string()),
        ],
    )?;
    if let Some(arr) = docs_val.get_mut("hits").and_then(|x| x.as_array_mut()) {
        for h in arr {
            let pkg = h.get("pkg").and_then(|x| x.as_str()).unwrap_or("");
            let rid = h.get("rid").and_then(|x| x.as_u64()).unwrap_or(0);
            if !pkg.is_empty() {
                let url = client.cfg.web_url(&format!("doc/{pkg}/{rid}"));
                if let Some(obj) = h.as_object_mut() {
                    obj.insert("web_url".into(), json!(url));
                }
            }
        }
    }

    let combined = json!({
        "query": q,
        "laws": laws_val,
        "cases": cases_val,
        "docs": docs_val,
        "warnings": warnings,
    });

    emit(
        &combined,
        &SEARCH_SPEC,
        opts,
        |v, _| render_combined_text(v),
        None,
    )
}

fn render_combined_text(v: &Value) -> String {
    let mut lines = Vec::new();
    let q = str_or(v, "query", "");
    lines.push(format!("综合检索：{q}"));
    if let Some(warns) = v.get("warnings").and_then(|x| x.as_array()) {
        for w in warns {
            if let Some(s) = w.as_str() {
                lines.push(format!("提示：{s}"));
            }
        }
    }

    // 1. 法规
    let law_total = v["laws"]["total"].as_u64().unwrap_or(0);
    lines.push(format!("\n== 相关法条（共 {law_total} 条） =="));
    if let Some(hits) = v["laws"]["hits"].as_array() {
        if hits.is_empty() {
            lines.push("  （无命中）".into());
        } else {
            for (i, h) in hits.iter().enumerate() {
                let a = &h["article"];
                let law_key = str_or(a, "law_key", "");
                let art = a.get("art").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                let suf = a.get("suf").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                let title = format_article_cn(law_key, art, suf);
                let eff = opt_str(a, "effective").unwrap_or("—");
                let text = str_or(a, "text", "").replace('\n', " ");
                let preview: String = text.chars().take(110).collect();
                lines.push(format!("  {}. {}（施行 {}）", i + 1, title, eff));
                if !preview.is_empty() {
                    lines.push(format!("     {preview}"));
                }
            }
        }
    }

    // 2. 权威案例
    let case_total = v["cases"]["total"].as_u64().unwrap_or(0);
    lines.push(format!("\n== 权威案例（共 {case_total} 篇） =="));
    if let Some(hits) = v["cases"]["hits"].as_array() {
        if hits.is_empty() {
            lines.push("  （无命中）".into());
        } else {
            for (i, h) in hits.iter().enumerate() {
                let s = &h["summary"];
                let cid = str_or(s, "case_id", "");
                let cat = opt_str(s, "category").unwrap_or("案例");
                let title = str_or(s, "title", "（无标题）");
                let date = opt_str(s, "published").or_else(|| opt_str(s, "judge_date")).unwrap_or("—");
                let url = str_or(h, "web_url", "");
                lines.push(format!("  {}. [{}] {}（{}）  case/{}", i + 1, cat, title, date, cid));
                let preview = str_or(h, "preview", "").replace('\n', " ");
                if !preview.is_empty() {
                    let cut: String = preview.chars().take(100).collect();
                    lines.push(format!("     {cut}"));
                }
                if !url.is_empty() {
                    lines.push(format!("     链接：{url}"));
                }
            }
        }
    }

    // 3. 裁判文书
    let doc_total = v["docs"]["total"].as_u64().unwrap_or(0);
    lines.push(format!("\n== 裁判文书（共 {doc_total} 篇） =="));
    if let Some(hits) = v["docs"]["hits"].as_array() {
        if hits.is_empty() {
            lines.push("  （无命中）".into());
        } else {
            for (i, h) in hits.iter().enumerate() {
                let pkg = str_or(h, "pkg", "");
                let rid = h.get("rid").and_then(|x| x.as_u64()).unwrap_or(0);
                let title = opt_str(h, "display_title")
                    .or_else(|| opt_str(h, "title"))
                    .unwrap_or("（无标题）");
                let case_no = opt_str(h, "case_no").unwrap_or("—");
                let court = opt_str(h, "court").unwrap_or("—");
                let date = opt_str(h, "judge_date").unwrap_or("—");
                let url = str_or(h, "web_url", "");
                lines.push(format!(
                    "  {}. {} | {} | {} | {}  [{pkg}/{rid}]",
                    i + 1,
                    title,
                    case_no,
                    court,
                    date
                ));
                let snip = format_snippets_inline(h);
                if !snip.is_empty() {
                    lines.push(format!("     {snip}"));
                }
                if !url.is_empty() {
                    lines.push(format!("     链接：{url}"));
                }
            }
        }
    }

    lines.push("\n进一步检索：`lith doc search <检索式>` / `lith law search <检索式>` / `lith doc stats <检索式>`".into());
    lines.join("\n")
}
