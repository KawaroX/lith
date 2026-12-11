use crate::client::Client;
use crate::cmd::law::law_article_hit;
use crate::error::{LithError, Result};
use crate::parse::{COMBINED_CASE_CATEGORIES, clean_case_query};
use crate::project::{FieldSpec, OutputOptions};
use crate::render::{case_hit, doc_hit, emit, plain_terms, rid_of, shell_quote, str_or};
use crate::term::{Rich, Style};
use crate::view::{Block, View, fmt_n};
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
        return Err(LithError::Usage(
            "请输入检索式，例如：`lith search 砍头息`".into(),
        ));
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
            let rid = rid_of(&h["rid"]);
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

    let terms = plain_terms(&case_q);
    emit(
        &combined,
        &SEARCH_SPEC,
        opts,
        |v| render_combined(v, &terms),
        None,
    )
}

fn render_combined(v: &Value, terms: &[String]) -> View {
    let mut view = View::new();
    let q = str_or(v, "query", "");
    let total = |k: &str| v[k]["total"].as_u64().unwrap_or(0);
    view.title(format!("综合检索：{q}"), None);
    view.meta([
        format!("法条 {} 条", fmt_n(total("laws"))),
        format!("权威案例 {} 篇", fmt_n(total("cases"))),
        format!("裁判文书 {} 篇", fmt_n(total("docs"))),
    ]);
    for w in v["warnings"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
        if let Some(s) = w.as_str() {
            view.note(Rich::styled(format!("提示：{s}"), Style::Warn));
        }
    }
    let hits = |k: &str| v[k]["hits"].as_array().cloned().unwrap_or_default();

    view.heading("法条", Some(format!("共 {} 条", fmt_n(total("laws")))));
    let laws = hits("laws");
    if laws.is_empty() {
        view.note(Rich::styled("没有命中。", Style::Dim));
    } else {
        view.push(Block::Hits(
            laws.iter()
                .enumerate()
                .map(|(i, h)| law_article_hit(&h["article"], i + 1, terms))
                .collect(),
        ));
    }

    // 三部分连续编号，`lith doc show 5` 只对应一条
    let mut base = laws.len();
    view.heading("权威案例", Some(format!("共 {} 篇", fmt_n(total("cases")))));
    let cases = hits("cases");
    if cases.is_empty() {
        view.note(Rich::styled("没有命中。", Style::Dim));
    } else {
        view.push(Block::Hits(
            cases
                .iter()
                .enumerate()
                .map(|(i, h)| case_hit(h, base + i + 1, terms))
                .collect(),
        ));
    }

    base += cases.len();
    view.heading("裁判文书", Some(format!("共 {} 篇", fmt_n(total("docs")))));
    let docs = hits("docs");
    if docs.is_empty() {
        view.note(Rich::styled("没有命中。", Style::Dim));
    } else {
        view.push(Block::Hits(
            docs.iter()
                .enumerate()
                .map(|(i, h)| doc_hit(h, base + i + 1))
                .collect(),
        ));
    }

    let qq = shell_quote(q);
    view.next(vec![
        ("更多裁判文书".into(), format!("lith doc search {qq}")),
        ("更多法条".into(), format!("lith law search {qq}")),
        (
            "更多权威案例".into(),
            format!("lith doc search {qq} --type 权威案例"),
        ),
        ("分布统计".into(), format!("lith doc stats {qq}")),
    ]);
    view
}
