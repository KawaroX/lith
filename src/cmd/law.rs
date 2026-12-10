use crate::client::Client;
use crate::cmd::doc::render_facets_text;
use crate::diff::format_unit_diff;
use crate::error::{LithError, Result};
use crate::parse::{
    LawArticleRef, format_article_cn, parse_multi_law_refs, parse_single_law_ref,
    split_combined_law_article,
};
use crate::project::{FieldSpec, OutputOptions};
use crate::render::{emit, format_snippets_inline, opt_str, str_or};
use serde_json::{Value, json};
use std::collections::HashSet;

pub const LAW_SEARCH_SPEC: FieldSpec = FieldSpec {
    command: "law search",
    top_fields: &["took_ms", "total", "hits"],
    item_key: Some("hits"),
    item_fields: &["score", "article", "law_key", "title", "version_id", "art", "suf", "label", "effective", "expires", "status", "text"],
    computed_fields: &[],
};

pub const LAW_WHOLE_SEARCH_SPEC: FieldSpec = FieldSpec {
    command: "law search --whole",
    top_fields: &["took_ms", "total", "offset", "limit", "hits"],
    item_key: Some("hits"),
    item_fields: &["score", "document", "snippets", "n_sections", "snippets_truncated", "version_id", "title", "effective", "status"],
    computed_fields: &[],
};

pub const LAW_FILTERS_SPEC: FieldSpec = FieldSpec {
    command: "law search --list-filters",
    top_fields: &["levels", "domains", "types", "regions"],
    item_key: None,
    item_fields: &[],
    computed_fields: &[],
};

pub const LAW_SHOW_ARTICLE_SPEC: FieldSpec = FieldSpec {
    command: "law show <法规> <条号>",
    top_fields: &["took_ms", "reason", "inferred_previous", "article"],
    item_key: None,
    item_fields: &[],
    computed_fields: &["display_label"],
};

pub const LAW_SHOW_WHOLE_SPEC: FieldSpec = FieldSpec {
    command: "law show <法规>",
    top_fields: &["took_ms", "document", "text", "blocks", "toc", "sections", "resolved"],
    item_key: None,
    item_fields: &[],
    computed_fields: &["selected_text", "selected_blocks", "resolved"],
};

pub const LAW_HISTORY_SPEC: FieldSpec = FieldSpec {
    command: "law history",
    top_fields: &["took_ms", "law_key", "art", "suf", "lineage_id", "note", "slots", "diffs"],
    item_key: Some("slots"),
    item_fields: &["version_id", "law_key", "title", "effective", "expires", "status", "art", "suf", "label", "text"],
    computed_fields: &["diffs"],
};

pub const LAW_DOCS_SPEC: FieldSpec = FieldSpec {
    command: "law docs",
    top_fields: &[
        "took_ms", "artkey", "applied", "role", "version_id", "scope", "note",
        "unassigned", "total", "offset", "limit", "sort", "counts", "hits",
    ],
    item_key: Some("hits"),
    item_fields: &["pkg", "year", "rid", "doc_id", "web_url", "case_no", "title", "display_title", "court", "court_level", "judge_date", "cause", "snippets"],
    computed_fields: &[],
};

pub const LAW_RELATED_SPEC: FieldSpec = FieldSpec {
    command: "law related",
    top_fields: &["article", "corpus_documents", "hits"],
    item_key: Some("hits"),
    item_fields: &["article", "together", "lift", "score", "label"],
    computed_fields: &[],
};

pub const LAW_STATS_SINGLE_SPEC: FieldSpec = FieldSpec {
    command: "law stats <单条>",
    top_fields: &["source", "article", "query", "took_ms", "total", "facets"],
    item_key: Some("facets"),
    item_fields: &["dim", "values"],
    computed_fields: &["source", "article", "query"],
};

pub const LAW_STATS_TRENDS_SPEC: FieldSpec = FieldSpec {
    command: "law stats <2-3条>",
    top_fields: &["source", "years", "series"],
    item_key: Some("series"),
    item_fields: &["article", "counts", "label"],
    computed_fields: &["source"],
};

pub struct LawSearchArgs {
    pub query: String,
    pub whole: bool,
    pub list_filters: bool,
    pub at: Option<String>,
    pub all_versions: bool,
    pub levels: Option<String>,
    pub domains: Option<String>,
    pub types: Option<String>,
    pub regions: Option<String>,
    pub offset: usize,
    pub limit: usize,
}

pub fn run_law_search(client: &Client, args: LawSearchArgs, opts: &OutputOptions) -> Result<String> {
    if args.list_filters {
        if opts.list_fields {
            return Ok(LAW_FILTERS_SPEC.format_list());
        }
        let val = client.get_json("/law/filters", &[])?;
        return emit(&val, &LAW_FILTERS_SPEC, opts, render_law_filters_text, None);
    }

    if args.whole {
        if opts.list_fields {
            return Ok(LAW_WHOLE_SEARCH_SPEC.format_list());
        }
        let q = args.query.trim();
        if q.is_empty() {
            return Err(LithError::Usage("请输入检索词，例如：`lith law search 个人信息 --whole`".into()));
        }
        let mut params = vec![
            ("q", q.to_string()),
            ("offset", args.offset.to_string()),
            ("limit", args.limit.to_string()),
        ];
        if let Some(d) = &args.at {
            params.push(("date", d.clone()));
        }
        if args.all_versions {
            params.push(("all_versions", "1".into()));
        }
        if let Some(v) = &args.levels {
            params.push(("levels", v.clone()));
        }
        if let Some(v) = &args.domains {
            params.push(("domains", v.clone()));
        }
        if let Some(v) = &args.types {
            params.push(("types", v.clone()));
        }
        if let Some(v) = &args.regions {
            params.push(("regions", v.clone()));
        }
        let mut val = client.get_json("/law/documents/search", &params)?;
        if let Some(arr) = val.get_mut("hits").and_then(|v| v.as_array_mut()) {
            for h in arr {
                let vid = h["document"]["version_id"].clone();
                let title = h["document"]["title"].clone();
                let eff = h["document"]["effective"].clone();
                let st = h["document"]["status"].clone();
                if let Some(obj) = h.as_object_mut() {
                    obj.insert("version_id".into(), vid);
                    obj.insert("title".into(), title);
                    obj.insert("effective".into(), eff);
                    obj.insert("status".into(), st);
                }
            }
        }
        return emit(&val, &LAW_WHOLE_SEARCH_SPEC, opts, render_law_whole_search_text, None);
    }

    if opts.list_fields {
        return Ok(LAW_SEARCH_SPEC.format_list());
    }
    let q = args.query.trim();
    if q.is_empty() {
        return Err(LithError::Usage("请输入检索词，例如：`lith law search 夫妻共同债务`".into()));
    }
    if args.levels.is_some() || args.domains.is_some() || args.types.is_some() || args.regions.is_some() {
        return Err(LithError::Usage("元数据筛选（--levels/--domains/--types/--regions）仅用于整部法规检索，请同时加上 `--whole`".into()));
    }
    let mut params = vec![("q", q.to_string()), ("limit", args.limit.to_string())];
    if let Some(d) = &args.at {
        params.push(("date", d.clone()));
    }
    if args.all_versions {
        params.push(("all_versions", "1".into()));
    }
    let mut val = client.get_json("/law/search", &params)?;
    // 将常用条文字段平铺一份到 hit 上，方便 `--json=law_key,art,effective,text` 简写
    if let Some(arr) = val.get_mut("hits").and_then(|v| v.as_array_mut()) {
        for h in arr {
            let a = h["article"].clone();
            if let Some(obj) = h.as_object_mut() {
                for k in ["law_key", "title", "version_id", "art", "suf", "label", "effective", "expires", "status", "text"] {
                    if let Some(fv) = a.get(k) {
                        obj.insert(k.to_string(), fv.clone());
                    }
                }
            }
        }
    }
    emit(&val, &LAW_SEARCH_SPEC, opts, render_law_article_search_text, None)
}

pub struct LawShowArgs {
    pub positional: Vec<String>,
    pub at: Option<String>,
    pub version: Option<String>,
    pub toc: bool,
    pub blocks: Option<String>,
    pub full: bool,
}

pub fn run_law_show(client: &Client, args: LawShowArgs, opts: &OutputOptions) -> Result<String> {
    // 判定读单条还是读整部：
    // - 2 个位置参数 → 单条（如 `刑法 133之1`）
    // - 1 个位置参数且含条号（如 `刑法第133条之一` / `刑法#133之1`）→ 单条
    // - 1 个位置参数不含条号（如 `民法典`）→ 整部法规
    // - 0 个位置参数但给了 `--version` → 直接读该整部法规
    let article_ref: Option<LawArticleRef> = match args.positional.len() {
        0 => None,
        1 => split_combined_law_article(&args.positional[0]),
        2 => Some(parse_single_law_ref(&args.positional)?),
        _ => {
            return Err(LithError::Usage(
                "用法：`lith law show <法规> [条号]`（如 `lith law show 刑法 133之1` 或 `lith law show 民法典 --toc`）".into(),
            ));
        }
    };

    if let Some(r) = article_ref {
        if opts.list_fields {
            return Ok(LAW_SHOW_ARTICLE_SPEC.format_list());
        }
        let mut params = vec![
            ("law", r.law.clone()),
            ("art", r.art.to_string()),
            ("suf", r.suf.to_string()),
        ];
        if let Some(d) = &args.at {
            params.push(("date", d.clone()));
        }
        if let Some(v) = &args.version {
            params.push(("version", v.clone()));
        }
        let mut val = client.get_json("/law/article", &params)?;
        if val.get("article").is_none() || val["article"].is_null() {
            let reason = str_or(&val, "reason", "未找到对应条文");
            return Err(LithError::NotFound(format!("{}：{reason}", r.display_cn())));
        }
        let lbl = format_article_cn(
            str_or(&val["article"], "law_key", &r.law),
            val["article"]["art"].as_u64().unwrap_or(r.art as u64) as u32,
            val["article"]["suf"].as_u64().unwrap_or(r.suf as u64) as u32,
        );
        if let Some(obj) = val.as_object_mut() {
            obj.insert("display_label".into(), json!(lbl));
        }
        return emit(&val, &LAW_SHOW_ARTICLE_SPEC, opts, render_law_article_text, None);
    }

    // 整部法规模式
    if opts.list_fields {
        return Ok(LAW_SHOW_WHOLE_SPEC.format_list());
    }
    let (version_id, resolved_info) = if let Some(v) = &args.version {
        (v.clone(), Value::Null)
    } else if let Some(law_name) = args.positional.first() {
        let mut params = vec![("law", law_name.trim().trim_matches(|c| c == '《' || c == '》').to_string())];
        if let Some(d) = &args.at {
            params.push(("date", d.clone()));
        }
        let resolved = client.get_json("/law/resolve", &params)?;
        if let Some(chosen) = resolved.get("chosen").filter(|c| !c.is_null()) {
            let vid = chosen["version_id"].as_str().unwrap_or("").to_string();
            if chosen.get("document_available").and_then(|b| b.as_bool()) == Some(false) {
                return Err(LithError::NotFound(format!(
                    "已解析到版本 {vid}（{}），但该版本暂未收录整部正文，可指定条号用 `lith law show {law_name} <条号>` 阅读。",
                    str_or(chosen, "title", law_name)
                )));
            }
            (vid, resolved)
        } else {
            let reason = str_or(&resolved, "reason", "未找到现行有效版本");
            let cands = resolved.get("candidates").and_then(|c| c.as_array()).cloned().unwrap_or_default();
            if cands.is_empty() {
                return Err(LithError::NotFound(reason.to_string()));
            }
            let mut msg = format!("{reason}\n可选版本：\n");
            for c in cands.iter().take(12) {
                let vid = str_or(c, "version_id", "");
                let eff = opt_str(c, "effective").unwrap_or("—");
                let st = str_or(c, "status", "");
                let avail = if c["document_available"].as_bool() == Some(true) { "整部可读" } else { "仅条文" };
                msg.push_str(&format!("  - {vid} | 施行:{eff} | {st} | {avail}\n"));
            }
            msg.push_str("提示：可传 `--at YYYY-MM-DD` 或 `--version <version_id>` 打开特定版本。");
            return Err(LithError::Ambiguous(msg));
        }
    } else {
        return Err(LithError::Usage("请指定法规名或 `--version <version_id>`".into()));
    };

    let mut doc = client.get_json("/law/document", &[("version_id", version_id.clone())])?;
    let mut selected_blocks = Vec::new();
    let selected_text = if let Some(ref bspec) = args.blocks {
        let wanted: HashSet<String> = bspec
            .split([',', '，'])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let blocks = doc.get("blocks").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        let mut texts = Vec::new();
        for b in blocks {
            let bid = b.get("id").and_then(|x| x.as_str()).unwrap_or("");
            if wanted.contains(bid) {
                texts.push(b.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string());
                selected_blocks.push(b);
            }
        }
        texts.join("\n")
    } else if args.toc {
        render_toc_lines(&doc)
    } else {
        doc.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string()
    };

    if let Some(obj) = doc.as_object_mut() {
        obj.insert("resolved".into(), resolved_info);
        obj.insert("selected_text".into(), json!(selected_text));
        obj.insert("selected_blocks".into(), json!(selected_blocks));
    }

    let hint = if !args.full && !args.toc && args.blocks.is_none() {
        Some(format!("lith law show --version {version_id} --toc"))
    } else {
        None
    };

    emit(
        &doc,
        &LAW_SHOW_WHOLE_SPEC,
        opts,
        |v, _| render_whole_law_text(v, args.toc, args.blocks.is_some()),
        hint.as_deref(),
    )
}

pub fn run_law_history(
    client: &Client,
    positional: &[String],
    version: Option<&str>,
    diff: bool,
    opts: &OutputOptions,
) -> Result<String> {
    if opts.list_fields {
        return Ok(LAW_HISTORY_SPEC.format_list());
    }
    let r = parse_single_law_ref(positional)?;
    let mut params = vec![
        ("law", r.law.clone()),
        ("art", r.art.to_string()),
        ("suf", r.suf.to_string()),
    ];
    if let Some(v) = version {
        params.push(("version", v.to_string()));
    }
    let mut val = client.get_json("/law/history", &params)?;

    let mut diffs = Vec::new();
    if diff {
        if let Some(slots) = val.get("slots").and_then(|x| x.as_array()) {
            let present: Vec<&Value> = slots
                .iter()
                .filter(|s| s.get("text").and_then(|t| t.as_str()).is_some())
                .collect();
            for pair in present.windows(2) {
                let old_t = pair[0]["text"].as_str().unwrap_or("");
                let new_t = pair[1]["text"].as_str().unwrap_or("");
                if let Some(d) = format_unit_diff(old_t, new_t) {
                    diffs.push(json!({
                        "from_version": pair[0]["version_id"],
                        "from_effective": pair[0]["effective"],
                        "to_version": pair[1]["version_id"],
                        "to_effective": pair[1]["effective"],
                        "diff": d,
                    }));
                }
            }
        }
    }
    if let Some(obj) = val.as_object_mut() {
        obj.insert("diffs".into(), json!(diffs));
    }

    emit(&val, &LAW_HISTORY_SPEC, opts, |v, _| render_law_history_text(v, diff), None)
}

pub struct LawDocsArgs {
    pub positional: Vec<String>,
    pub role: Option<String>,
    pub version: Option<String>,
    pub lineage: bool,
    pub year: Option<String>,
    pub level: Option<String>,
    pub cause: Option<String>,
    pub sort: Option<String>,
    pub offset: usize,
    pub limit: usize,
}

pub fn run_law_docs(client: &Client, args: LawDocsArgs, opts: &OutputOptions) -> Result<String> {
    if opts.list_fields {
        return Ok(LAW_DOCS_SPEC.format_list());
    }
    let r = parse_single_law_ref(&args.positional)?;
    let mut params = vec![
        ("law", r.law.clone()),
        ("art", r.art.to_string()),
        ("suf", r.suf.to_string()),
        ("offset", args.offset.to_string()),
        ("limit", args.limit.to_string()),
    ];
    if let Some(role) = &args.role {
        params.push(("role", role.clone()));
    }
    if let Some(v) = &args.version {
        params.push(("version", v.clone()));
    }
    if args.lineage {
        params.push(("scope", "lineage".into()));
    }
    if let Some(y) = &args.year {
        params.push(("year", y.clone()));
    }
    if let Some(l) = &args.level {
        params.push(("level", l.clone()));
    }
    if let Some(c) = &args.cause {
        params.push(("cause", c.clone()));
    }
    if let Some(s) = &args.sort {
        params.push(("sort", s.clone()));
    }

    let mut val = client.get_json("/law/cases", &params)?;
    if let Some(arr) = val.get_mut("hits").and_then(|v| v.as_array_mut()) {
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
    emit(&val, &LAW_DOCS_SPEC, opts, render_law_docs_text, None)
}

pub fn run_law_related(
    client: &Client,
    positional: &[String],
    version: Option<&str>,
    opts: &OutputOptions,
) -> Result<String> {
    if opts.list_fields {
        return Ok(LAW_RELATED_SPEC.format_list());
    }
    let r = parse_single_law_ref(positional)?;
    let mut params = vec![
        ("law", r.law.clone()),
        ("art", r.art.to_string()),
        ("suf", r.suf.to_string()),
    ];
    if let Some(v) = version {
        params.push(("version", v.to_string()));
    }
    let raw = client.get_json("/law/co-citations", &params)?;
    let mut net = match raw.get("network").filter(|n| !n.is_null()) {
        Some(n) => n.clone(),
        None => {
            return Err(LithError::NotFound(format!(
                "{} 暂无共引网络数据（可能引用样本不足或未加载引用网络库）",
                r.display_cn()
            )));
        }
    };
    if let Some(arr) = net.get_mut("hits").and_then(|v| v.as_array_mut()) {
        for h in arr {
            let a = &h["article"];
            let lbl = format_article_cn(
                str_or(a, "law", ""),
                a["art"].as_u64().unwrap_or(0) as u32,
                a["suf"].as_u64().unwrap_or(0) as u32,
            );
            if let Some(obj) = h.as_object_mut() {
                obj.insert("label".into(), json!(lbl));
            }
        }
    }
    emit(&net, &LAW_RELATED_SPEC, opts, render_law_related_text, None)
}

pub fn run_law_stats(
    client: &Client,
    positional: &[String],
    by: Option<&str>,
    limit: usize,
    opts: &OutputOptions,
) -> Result<String> {
    if opts.list_fields {
        return Ok(format!(
            "{}\n\n{}",
            LAW_STATS_SINGLE_SPEC.format_list(),
            LAW_STATS_TRENDS_SPEC.format_list()
        ));
    }
    let refs = parse_multi_law_refs(positional)?;
    if refs.len() == 1 {
        let r = &refs[0];
        let art_tok = if r.suf == 0 {
            format!("@@{}#{}", r.law, r.art)
        } else {
            format!("@@{}#{}之{}", r.law, r.art, r.suf)
        };
        let dims = crate::cmd::doc::map_facet_dims(by.unwrap_or("year,level,c1,c2"))?;
        let mut val = client.get_json("/facets", &[("q", art_tok.clone()), ("dims", dims)])?;
        if let Some(obj) = val.as_object_mut() {
            obj.insert("source".into(), json!("facets"));
            obj.insert("article".into(), json!(r.display_cn()));
            obj.insert("query".into(), json!(art_tok));
        }
        return emit(
            &val,
            &LAW_STATS_SINGLE_SPEC,
            opts,
            |v, _| {
                format!(
                    "法条适用分布：{}（口径：实时公开文书倒排 `{}`）\n{}",
                    str_or(v, "article", ""),
                    str_or(v, "query", ""),
                    render_facets_text(v, limit)
                )
            },
            None,
        );
    }

    if refs.len() > 3 {
        return Err(LithError::Usage(format!(
            "`law stats` 逐年对比最多支持 3 条法条，实际输入 {} 条",
            refs.len()
        )));
    }

    let payload: Vec<Value> = refs
        .iter()
        .map(|r| json!({ "law": r.law, "art": r.art, "suf": r.suf }))
        .collect();
    let articles_json = serde_json::to_string(&payload)
        .map_err(|e| LithError::Internal(format!("序列化 articles 参数失败：{e}")))?;
    let raw = client.get_json("/law/application-trends", &[("articles", articles_json)])?;
    let mut net = match raw.get("network").filter(|n| !n.is_null()) {
        Some(n) => n.clone(),
        None => {
            return Err(LithError::NotFound("当前服务端未返回引用网络趋势数据".into()));
        }
    };
    if let Some(obj) = net.as_object_mut() {
        obj.insert("source".into(), json!("citation_network"));
    }
    if let Some(series) = net.get_mut("series").and_then(|v| v.as_array_mut()) {
        for s in series {
            let a = &s["article"];
            let lbl = format_article_cn(
                str_or(a, "law", ""),
                a["art"].as_u64().unwrap_or(0) as u32,
                a["suf"].as_u64().unwrap_or(0) as u32,
            );
            if let Some(obj) = s.as_object_mut() {
                obj.insert("label".into(), json!(lbl));
            }
        }
    }

    emit(&net, &LAW_STATS_TRENDS_SPEC, opts, render_law_trends_text, None)
}

// ---------- 纯文本渲染 ----------

fn render_law_article_search_text(v: &Value, _tty: bool) -> String {
    let mut lines = Vec::new();
    let total = v["total"].as_u64().unwrap_or(0);
    let took = v["took_ms"].as_f64().unwrap_or(0.0);
    lines.push(format!("法规条文检索：共命中 {total} 条（耗时 {took:.1} ms）"));
    if let Some(hits) = v.get("hits").and_then(|x| x.as_array()) {
        for (i, h) in hits.iter().enumerate() {
            let a = &h["article"];
            let lbl = format_article_cn(
                str_or(a, "law_key", ""),
                a["art"].as_u64().unwrap_or(0) as u32,
                a["suf"].as_u64().unwrap_or(0) as u32,
            );
            let eff = opt_str(a, "effective").unwrap_or("—");
            let status = str_or(a, "status", "");
            let vid = str_or(a, "version_id", "");
            lines.push(format!("\n{}. {}  [{} | 施行 {} | {}]", i + 1, lbl, status, eff, vid));
            let text = str_or(a, "text", "").replace('\n', " ");
            let cut: String = text.chars().take(180).collect();
            lines.push(format!("   {cut}"));
        }
    }
    lines.join("\n")
}

fn render_law_whole_search_text(v: &Value, _tty: bool) -> String {
    let mut lines = Vec::new();
    let total = v["total"].as_u64().unwrap_or(0);
    let took = v["took_ms"].as_f64().unwrap_or(0.0);
    lines.push(format!("整部法规检索：共命中 {total} 部（耗时 {took:.1} ms）"));
    if let Some(hits) = v.get("hits").and_then(|x| x.as_array()) {
        for (i, h) in hits.iter().enumerate() {
            let d = &h["document"];
            let title = str_or(d, "title", "");
            let vid = str_or(d, "version_id", "");
            let eff = opt_str(d, "effective").unwrap_or("—");
            let status = str_or(d, "status", "");
            lines.push(format!("\n{}. {}  [version: {vid} | {status} | 施行 {eff}]", i + 1, title));
            let snip = format_snippets_inline(h);
            if !snip.is_empty() {
                lines.push(format!("   摘要：{snip}"));
            }
        }
    }
    lines.join("\n")
}

fn render_law_filters_text(v: &Value, _tty: bool) -> String {
    let mut lines = vec!["整部法规可用元数据筛选项：".to_string()];
    for (key, cn) in [
        ("levels", "效力层级 (--levels)"),
        ("domains", "法律领域 (--domains)"),
        ("types", "文件类型 (--types)"),
        ("regions", "适用地区 (--regions)"),
    ] {
        if let Some(arr) = v.get(key).and_then(|x| x.as_array()) {
            let items: Vec<String> = arr
                .iter()
                .filter_map(|x| {
                    let val = x.get("value").and_then(|s| s.as_str())?;
                    let cnt = x.get("count").and_then(|n| n.as_u64());
                    Some(match cnt {
                        Some(n) => format!("{val}({n})"),
                        None => val.to_string(),
                    })
                })
                .collect();
            lines.push(format!("\n{cn}：\n  {}", items.join("、")));
        }
    }
    lines.join("\n")
}

fn render_law_article_text(v: &Value, _tty: bool) -> String {
    let a = &v["article"];
    let lbl = str_or(v, "display_label", "");
    let title = str_or(a, "title", "");
    let vid = str_or(a, "version_id", "");
    let eff = opt_str(a, "effective").unwrap_or("—");
    let exp = opt_str(a, "expires").unwrap_or("现行");
    let status = str_or(a, "status", "");
    let reason = str_or(v, "reason", "");
    let mut lines = vec![
        format!("# {lbl}（《{title}》）"),
        format!("版本：{vid} | 状态：{status} | 施行：{eff} | 失效：{exp}"),
    ];
    if !reason.is_empty() {
        lines.push(format!("说明：{reason}"));
    }
    if v["inferred_previous"].as_bool() == Some(true) {
        lines.push("提示：按时间效力推定适用修正前文本。".into());
    }
    lines.push(String::new());
    lines.push(str_or(a, "text", "").to_string());
    lines.join("\n")
}

fn render_toc_lines(doc: &Value) -> String {
    let Some(toc) = doc.get("toc").and_then(|x| x.as_array()) else {
        return "（无目录信息）".into();
    };
    let mut lines = Vec::new();
    for entry in toc {
        let depth = entry["depth"].as_u64().unwrap_or(1) as usize;
        let indent = "  ".repeat(depth.saturating_sub(1));
        let label = str_or(entry, "label", "");
        let bid = str_or(entry, "block_id", "");
        lines.push(format!("{indent}{label}  [{bid}]"));
    }
    lines.join("\n")
}

fn render_whole_law_text(v: &Value, toc_only: bool, blocks_only: bool) -> String {
    let d = &v["document"];
    let title = str_or(d, "title", "");
    let vid = str_or(d, "version_id", "");
    let eff = opt_str(d, "effective").unwrap_or("—");
    let status = str_or(d, "status", "");
    let mut lines = vec![
        format!("# 《{title}》"),
        format!("版本：{vid} | 状态：{status} | 施行：{eff}"),
    ];
    if toc_only {
        lines.push("\n== 目录（可用 `--blocks <block_id,...>` 精确读取） ==".into());
        lines.push(str_or(v, "selected_text", "").to_string());
    } else if blocks_only {
        lines.push("\n== 选定正文块 ==".into());
        lines.push(str_or(v, "selected_text", "").to_string());
    } else {
        lines.push("\n== 全文 ==".into());
        lines.push(str_or(v, "selected_text", "").to_string());
    }
    lines.join("\n")
}

fn render_law_history_text(v: &Value, show_diff: bool) -> String {
    let law_key = str_or(v, "law_key", "");
    let art = v["art"].as_u64().unwrap_or(0) as u32;
    let suf = v["suf"].as_u64().unwrap_or(0) as u32;
    let mut lines = vec![format!("# {} 条文沿革", format_article_cn(law_key, art, suf))];
    if let Some(note) = opt_str(v, "note") {
        lines.push(format!("说明：{note}"));
    }
    if show_diff {
        if let Some(diffs) = v.get("diffs").and_then(|x| x.as_array()) {
            if diffs.is_empty() {
                lines.push("（各已收录版本间条文正文无差异，或仅有单一版本）".into());
            } else {
                for d in diffs {
                    lines.push(format!(
                        "\n=== {} ({}) -> {} ({}) ===",
                        str_or(d, "from_version", ""),
                        opt_str(d, "from_effective").unwrap_or("—"),
                        str_or(d, "to_version", ""),
                        opt_str(d, "to_effective").unwrap_or("—"),
                    ));
                    lines.push(str_or(d, "diff", "").to_string());
                }
            }
        }
        return lines.join("\n");
    }
    if let Some(slots) = v.get("slots").and_then(|x| x.as_array()) {
        for s in slots {
            let vid = str_or(s, "version_id", "");
            let eff = opt_str(s, "effective").unwrap_or("—");
            let status = str_or(s, "status", "");
            let lbl = opt_str(s, "label").unwrap_or("（无此条）");
            lines.push(format!("\n## {vid} | 施行 {eff} | {status} | {lbl}"));
            match opt_str(s, "text") {
                Some(t) => lines.push(t.to_string()),
                None => lines.push("（本版本无对应条文）".into()),
            }
        }
    }
    lines.join("\n")
}

fn render_law_docs_text(v: &Value, _tty: bool) -> String {
    let artkey = str_or(v, "artkey", "");
    let role = str_or(v, "role", "all");
    let scope = str_or(v, "scope", "number");
    let total = v["total"].as_u64().unwrap_or(0);
    let mut lines = vec![format!(
        "法条反查文书：{artkey}（角色：{role}，口径：{scope}，共 {total} 篇）"
    )];
    if let Some(note) = opt_str(v, "note") {
        lines.push(format!("说明：{note}"));
    }
    if let Some(counts) = v.get("counts").and_then(|x| x.as_array())
        && !counts.is_empty()
    {
        lines.push("\n分版本施行窗口计数：".into());
        for c in counts {
            lines.push(format!(
                "  - {}（施行 {} ~ {}）：{} 篇",
                str_or(c, "version_id", ""),
                opt_str(c, "effective").unwrap_or("—"),
                opt_str(c, "expires").unwrap_or("现行"),
                c["n"].as_u64().unwrap_or(0)
            ));
        }
    }
    if let Some(hits) = v.get("hits").and_then(|x| x.as_array()) {
        for (i, h) in hits.iter().enumerate() {
            let pkg = str_or(h, "pkg", "");
            let rid = h["rid"].as_u64().unwrap_or(0);
            let title = opt_str(h, "display_title").or_else(|| opt_str(h, "title")).unwrap_or("（无标题）");
            let case_no = opt_str(h, "case_no").unwrap_or("—");
            let date = opt_str(h, "judge_date").unwrap_or("—");
            let url = str_or(h, "web_url", "");
            lines.push(format!("\n{}. {title}  [{pkg}/{rid}]", i + 1));
            lines.push(format!("   {case_no} | {date}"));
            let snip = format_snippets_inline(h);
            if !snip.is_empty() {
                lines.push(format!("   摘要：{snip}"));
            }
            if !url.is_empty() {
                lines.push(format!("   链接：{url}"));
            }
        }
    }
    lines.push(format!(
        "\n提示：如需叠加关键词、地区或法院等任意文书筛选条件，可使用 `lith doc search '@@{artkey} <其他条件>'`。"
    ));
    lines.join("\n")
}

fn render_law_related_text(v: &Value, _tty: bool) -> String {
    let a = &v["article"];
    let anchor = format_article_cn(
        str_or(a, "law", ""),
        a["art"].as_u64().unwrap_or(0) as u32,
        a["suf"].as_u64().unwrap_or(0) as u32,
    );
    let docs = a["documents"].as_u64().unwrap_or(0);
    let corpus = v["corpus_documents"].as_u64().unwrap_or(0);
    let mut lines = vec![format!(
        "法条共引网络：{anchor}（适用文书 {docs} 篇，全库基准 {corpus} 篇）"
    )];
    if let Some(hits) = v.get("hits").and_then(|x| x.as_array()) {
        for (i, h) in hits.iter().enumerate() {
            let lbl = str_or(h, "label", "");
            let together = h["together"].as_u64().unwrap_or(0);
            let lift = h["lift"].as_f64().unwrap_or(0.0);
            lines.push(format!(
                "  {:>2}. {:<30} 共引 {:>8} 篇  提升度 {:>6.1}x",
                i + 1,
                lbl,
                together,
                lift
            ));
        }
    }
    lines.join("\n")
}

fn render_law_trends_text(v: &Value, _tty: bool) -> String {
    let mut lines = vec!["法条逐年适用趋势对比（口径：预计算引用网络 citation_network）".to_string()];
    let years: Vec<i64> = v["years"]
        .as_array()
        .map(|arr| arr.iter().filter_map(|y| y["year"].as_i64()).collect())
        .unwrap_or_default();
    if let Some(series) = v.get("series").and_then(|x| x.as_array()) {
        for s in series {
            let lbl = str_or(s, "label", "");
            let docs = s["article"]["documents"].as_u64().unwrap_or(0);
            let undated = s["article"]["undated"].as_u64().unwrap_or(0);
            lines.push(format!("\n{lbl}（总适用 {docs} 篇，无裁判日期 {undated} 篇）"));
            if let Some(counts) = s.get("counts").and_then(|x| x.as_array()) {
                let pairs: Vec<String> = years
                    .iter()
                    .zip(counts.iter())
                    .filter_map(|(y, c)| {
                        let n = c.as_u64().unwrap_or(0);
                        (n > 0).then(|| format!("{y}:{n}"))
                    })
                    .collect();
                lines.push(format!("  {}", pairs.join("  ")));
            }
        }
    }
    lines.join("\n")
}
