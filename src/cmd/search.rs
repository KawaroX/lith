use crate::client::Client;
use crate::cmd::law::{law_article_hit, law_whole_hit};
use crate::error::{LithError, Result};
use crate::parse::{COMBINED_CASE_CATEGORIES, clean_case_query};
use crate::project::{FieldSpec, OutputOptions};
use crate::render::{case_hit, doc_hit, emit, opt_str, plain_terms, rid_of, shell_quote, str_or};
use crate::term::{Rich, Style};
use crate::view::{Block, View, fmt_n};
use serde_json::{Value, json};

pub const SEARCH_SPEC: FieldSpec = FieldSpec {
    command: "search",
    top_fields: &[
        "query",
        "laws",
        "cases",
        "docs",
        "warnings",
        "hits",
        "version",
        "data_version",
        "literal",
        "strict",
        "style",
        "words",
        "interpretation",
        "written",
        "notes",
        "offset",
        "limit",
        "more",
        "routes",
        "publication",
        "replay",
        "took_ms",
    ],
    item_key: None,
    item_fields: &[],
    computed_fields: &[],
};

/// 一次请求最多几条、最多列到第几条，与服务端一致
const PAGE: usize = 100;
const MOST: usize = 300;

/// `lith search` 的选项
pub struct SearchArgs {
    pub query: String,
    pub limit: usize,
    pub offset: usize,
    pub literal: bool,
    pub replay: Option<String>,
}

/// 裁判文书、权威案例、法规和条文按相关程度排成一列。旧服务没有这个接口时分三类列出
pub fn run_combined_search(
    client: &Client,
    args: &SearchArgs,
    opts: &OutputOptions,
) -> Result<String> {
    if opts.list_fields {
        return Ok(SEARCH_SPEC.format_list());
    }
    let q = args.query.trim();
    if q.is_empty() {
        return Err(LithError::Usage(
            "请输入检索式，例如：`lith search 砍头息`".into(),
        ));
    }
    if args.offset >= MOST {
        return Err(LithError::Usage(format!(
            "综合检索列出前 {MOST} 条。查看更多裁判文书可用 `lith doc search`"
        )));
    }
    match ranked(client, q, args) {
        Ok(mut value) => {
            for row in value["hits"].as_array_mut().into_iter().flatten() {
                let hit = &row["hit"];
                let path = match str_or(row, "kind", "") {
                    "case" => format!("doc/case/{}", str_or(&hit["summary"], "case_id", "")),
                    "document" => format!("doc/{}/{}", str_or(hit, "pkg", ""), rid_of(&hit["rid"])),
                    _ => continue,
                };
                row["hit"]["web_url"] = json!(client.cfg.web_url(&path));
            }
            let shown = value["hits"].as_array().map_or(0, Vec::len);
            let more = value["more"].as_bool() == Some(true) && args.offset + shown < MOST;
            crate::history::set_next_offset((more && shown > 0).then_some(args.offset + shown));
            let terms = plain_terms(q);
            return emit(
                &value,
                &SEARCH_SPEC,
                opts,
                |v| render_ranked(v, args.offset, &terms),
                None,
            );
        }
        Err(LithError::NotFound(_)) if !args.literal && args.replay.is_none() => {}
        Err(e) => return Err(e),
    }
    let lim = args.limit.clamp(1, 20);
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

/// 向服务端取 `limit` 条，超过一次的上限时分几次取
fn ranked(client: &Client, q: &str, args: &SearchArgs) -> Result<Value> {
    let ask = |offset: usize, limit: usize, version: bool| {
        let mut params = vec![
            ("q", q.to_owned()),
            ("literal", args.literal.to_string()),
            ("offset", offset.to_string()),
            ("limit", limit.to_string()),
        ];
        if version {
            params.push(("v", "7".into()));
        }
        if let Some(hash) = &args.replay {
            params.push(("replay", hash.clone()));
        }
        client.get_json("/search/combined", &params)
    };
    let end = (args.offset + args.limit.max(1)).min(MOST);
    let first = PAGE.min(end - args.offset);
    let mut out = match ask(args.offset, first, true) {
        Ok(v) => v,
        // 服务端没有载入综合检索包，或版本较旧：一次返回全部结果，这里截取
        Err(LithError::NotFound(_)) => {
            let mut v = ask(0, PAGE, false)?;
            if let Some(rows) = v["hits"].as_array_mut() {
                let more = rows.len() > end;
                rows.truncate(end);
                rows.drain(..args.offset.min(rows.len()));
                v["more"] = json!(more);
            }
            return Ok(v);
        }
        Err(e) => return Err(e),
    };
    let mut at = args.offset + first;
    while at < end && out["more"].as_bool() == Some(true) {
        let mut next = ask(at, PAGE.min(end - at), true)?;
        at += PAGE.min(end - at);
        out["more"] = next["more"].take();
        if let (Some(rows), Some(more)) = (out["hits"].as_array_mut(), next["hits"].as_array_mut())
        {
            rows.append(more);
        }
    }
    Ok(out)
}

fn render_ranked(v: &Value, offset: usize, terms: &[String]) -> View {
    let mut view = View::new();
    view.title(format!("综合检索：{}", str_or(v, "query", "")), None);
    // 各类里符合全部条件的有多少；一句话不要求每个词都出现，没有总数
    let total = |source: &str| {
        v["routes"]
            .as_array()?
            .iter()
            .find(|r| r["route"]["source"] == source)?["total"]
            .as_u64()
    };
    let mut totals: Vec<String> = [("document", "裁判文书", "篇"), ("case", "权威案例", "篇"), ("law", "法规", "部")]
        .iter()
        .filter_map(|(source, name, unit)| Some(format!("{name} {} {unit}", fmt_n(total(source)?))))
        .collect();
    if let Some(first) = totals.first_mut() {
        let strict = v["strict"].as_bool() == Some(true);
        first.insert_str(0, if strict { "符合检索式：" } else { "含全部检索词：" });
    }
    view.meta(totals);
    if let Some(text) = opt_str(v, "interpretation") {
        view.note(Rich::styled(text.to_string(), Style::Dim));
    }
    let notes = v["notes"].as_array().into_iter().flatten().filter_map(|n| opt_str(n, "msg"));
    let warnings = v["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str);
    for text in notes.chain(warnings) {
        view.note(Rich::styled(text.to_string(), Style::Warn));
    }
    let mut hits = vec![];
    for (i, row) in v["hits"].as_array().into_iter().flatten().enumerate() {
        let h = &row["hit"];
        let n = offset + i + 1;
        let kind = str_or(row, "kind", "");
        let mut hit = match kind {
            "case" => case_hit(h, n, terms),
            "article" => law_article_hit(h, n, terms),
            "law" => law_whole_hit(h, n),
            _ => doc_hit(h, n),
        };
        hit.meta.push(str_or(row, "reason", "").into());
        if let Some(same) = row["same_total"].as_u64().filter(|n| *n > 0) {
            hit.extra.push(if kind == "law" {
                format!("各地的相应规定 {} 部", fmt_n(same))
            } else {
                format!("内容几乎相同的另有 {} 篇", fmt_n(same))
            });
        }
        hits.push(hit);
    }
    if hits.is_empty() {
        view.note(Rich::styled("没有命中。", Style::Dim));
        return view;
    }
    view.push(Block::Hits(hits));
    let q = shell_quote(str_or(v, "query", ""));
    let mut next = Vec::new();
    if v["more"].as_bool() == Some(true) {
        next.push(("下一页".into(), "lith more".into()));
    }
    next.push(("只看裁判文书".into(), format!("lith doc search {q}")));
    next.push(("分布统计".into(), format!("lith doc stats {q}")));
    view.next(next);
    view
}
