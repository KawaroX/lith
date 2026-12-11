use crate::client::Client;
use crate::diff::{format_unit_diff, unit_diff};
use crate::error::{LithError, Result};
use crate::parse::{
    LawArticleRef, format_article_cn, parse_multi_law_refs, parse_single_law_ref, prev_day,
    split_combined_law_article,
};
use crate::project::{FieldSpec, OutputOptions};
use crate::render::{
    doc_hit, emit, facet_blocks, mark_terms, one_line, opt_str, plain_terms, rid_of, sort_label,
    status_tag, str_or,
};
use crate::term::{Rich, Style};
use crate::view::{Align, Block, DistRow, Hit, Para, ParaKind, Series, Table, View, fmt_ms, fmt_n};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub const LAW_SEARCH_SPEC: FieldSpec = FieldSpec {
    command: "law search",
    top_fields: &["took_ms", "total", "hits"],
    item_key: Some("hits"),
    item_fields: &[
        "score",
        "article",
        "law_key",
        "title",
        "version_id",
        "art",
        "suf",
        "label",
        "effective",
        "expires",
        "status",
        "text",
    ],
    computed_fields: &[],
};

pub const LAW_WHOLE_SEARCH_SPEC: FieldSpec = FieldSpec {
    command: "law search --whole",
    top_fields: &["took_ms", "total", "offset", "limit", "hits"],
    item_key: Some("hits"),
    item_fields: &[
        "score",
        "document",
        "snippets",
        "n_sections",
        "snippets_truncated",
        "version_id",
        "title",
        "effective",
        "status",
    ],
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
    computed_fields: &["display_label", "notice"],
};

pub const LAW_SHOW_WHOLE_SPEC: FieldSpec = FieldSpec {
    command: "law show <法规>",
    top_fields: &[
        "took_ms", "document", "text", "blocks", "toc", "sections", "resolved",
    ],
    item_key: None,
    item_fields: &[],
    computed_fields: &["selected_text", "selected_blocks", "resolved", "notice"],
};

pub const LAW_HISTORY_SPEC: FieldSpec = FieldSpec {
    command: "law history",
    top_fields: &[
        "took_ms",
        "law_key",
        "art",
        "suf",
        "lineage_id",
        "note",
        "slots",
        "diffs",
    ],
    item_key: Some("slots"),
    item_fields: &[
        "version_id",
        "law_key",
        "title",
        "effective",
        "expires",
        "status",
        "art",
        "suf",
        "label",
        "text",
    ],
    computed_fields: &["diffs"],
};

pub const LAW_DOCS_SPEC: FieldSpec = FieldSpec {
    command: "law docs",
    top_fields: &[
        "took_ms",
        "artkey",
        "applied",
        "role",
        "version_id",
        "scope",
        "note",
        "unassigned",
        "total",
        "offset",
        "limit",
        "sort",
        "counts",
        "hits",
    ],
    item_key: Some("hits"),
    item_fields: &[
        "pkg",
        "year",
        "rid",
        "doc_id",
        "web_url",
        "case_no",
        "title",
        "display_title",
        "court",
        "court_level",
        "judge_date",
        "cause",
        "snippets",
    ],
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

pub fn run_law_search(
    client: &Client,
    args: LawSearchArgs,
    opts: &OutputOptions,
) -> Result<String> {
    if args.list_filters {
        if opts.list_fields {
            return Ok(LAW_FILTERS_SPEC.format_list());
        }
        let val = client.get_json("/law/filters", &[])?;
        return emit(&val, &LAW_FILTERS_SPEC, opts, render_law_filters, None);
    }

    if args.whole {
        if opts.list_fields {
            return Ok(LAW_WHOLE_SEARCH_SPEC.format_list());
        }
        let q = args.query.trim();
        if q.is_empty() {
            return Err(LithError::Usage(
                "请输入检索词，例如：`lith law search 个人信息 --whole`".into(),
            ));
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
        crate::history::note_page(&val, args.offset);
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
        let scope = scope_label(args.at.as_deref(), args.all_versions);
        return emit(
            &val,
            &LAW_WHOLE_SEARCH_SPEC,
            opts,
            |v| render_law_whole_search(v, &scope),
            None,
        );
    }

    if opts.list_fields {
        return Ok(LAW_SEARCH_SPEC.format_list());
    }
    let q = args.query.trim();
    if q.is_empty() {
        return Err(LithError::Usage(
            "请输入检索词，例如：`lith law search 夫妻共同债务`".into(),
        ));
    }
    if args.levels.is_some()
        || args.domains.is_some()
        || args.types.is_some()
        || args.regions.is_some()
    {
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
    crate::history::note_page(&val, args.offset);
    // 将常用条文字段平铺一份到 hit 上，方便 `--json=law_key,art,effective,text` 简写
    if let Some(arr) = val.get_mut("hits").and_then(|v| v.as_array_mut()) {
        for h in arr {
            let a = h["article"].clone();
            if let Some(obj) = h.as_object_mut() {
                for k in [
                    "law_key",
                    "title",
                    "version_id",
                    "art",
                    "suf",
                    "label",
                    "effective",
                    "expires",
                    "status",
                    "text",
                ] {
                    if let Some(fv) = a.get(k) {
                        obj.insert(k.to_string(), fv.clone());
                    }
                }
            }
        }
    }
    let terms = plain_terms(q);
    let scope = scope_label(args.at.as_deref(), args.all_versions);
    emit(
        &val,
        &LAW_SEARCH_SPEC,
        opts,
        |v| render_law_article_search(v, &terms, &scope),
        None,
    )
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
        let mut notice: Option<String> = None;
        if val["article"].is_null() && args.at.is_none() && args.version.is_none() {
            // 没有指定日期时默认取今天有效的版本；法规已经废止或尚未施行时改取最近的一版，并说明
            if let Some(fb) = fallback_version(client, &r.law)? {
                params.push(("date", fb.date.clone()));
                let retry = client.get_json("/law/article", &params)?;
                if retry["article"].is_null() {
                    return Err(LithError::NotFound(format!(
                        "{}{}中没有第 {} 条。",
                        fb.notice_head,
                        fb.which,
                        if r.suf == 0 {
                            r.art.to_string()
                        } else {
                            format!("{}之{}", r.art, r.suf)
                        }
                    )));
                }
                val = retry;
                notice = Some(fb.notice);
            }
        }
        if val["article"].is_null() {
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
            obj.insert("notice".into(), json!(notice));
        }
        return emit(&val, &LAW_SHOW_ARTICLE_SPEC, opts, render_law_article, None);
    }

    // 整部法规模式
    if opts.list_fields {
        return Ok(LAW_SHOW_WHOLE_SPEC.format_list());
    }
    let mut notice: Option<String> = None;
    let (version_id, resolved_info) = if let Some(v) = &args.version {
        (v.clone(), Value::Null)
    } else if let Some(law_name) = args.positional.first() {
        let mut params = vec![(
            "law",
            law_name
                .trim()
                .trim_matches(|c| c == '《' || c == '》')
                .to_string(),
        )];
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
            let cands = resolved
                .get("candidates")
                .and_then(|c| c.as_array())
                .cloned()
                .unwrap_or_default();
            if cands.is_empty() {
                return Err(LithError::NotFound(reason.to_string()));
            }
            let fb = if args.at.is_none() {
                pick_fallback(&resolved)
            } else {
                None
            };
            match fb {
                Some(fb) if fb.cand["document_available"].as_bool() != Some(false) => {
                    notice = Some(fb.notice.clone());
                    (str_or(&fb.cand, "version_id", "").to_string(), resolved)
                }
                _ => {
                    let mut msg = format!("{reason}\n库内版本：\n");
                    for c in cands.iter().take(12) {
                        let mut parts = vec![version_span(c)];
                        if let Some(st) = opt_str(c, "status") {
                            parts.push(st.to_string());
                        }
                        if c["document_available"].as_bool() == Some(false) {
                            parts.push("只有条文，没有整部正文".into());
                        }
                        msg.push_str(&format!(
                            "  {}  {}\n",
                            str_or(c, "version_id", ""),
                            parts.join(" · ")
                        ));
                    }
                    msg.push_str("可以加 --at <日期> 或 --version <版本编号> 打开其中一版。");
                    return Err(LithError::Ambiguous(msg));
                }
            }
        }
    } else {
        return Err(LithError::Usage(
            "请指定法规名或 `--version <version_id>`".into(),
        ));
    };

    let mut doc = client.get_json("/law/document", &[("version_id", version_id.clone())])?;
    let mut selected_blocks = Vec::new();
    let selected_text = if let Some(ref bspec) = args.blocks {
        let wanted: HashSet<String> = bspec
            .split([',', '，'])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let blocks = doc
            .get("blocks")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let mut texts = Vec::new();
        for b in blocks {
            let bid = b.get("id").and_then(|x| x.as_str()).unwrap_or("");
            if wanted.contains(bid) {
                texts.push(
                    b.get("text")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                );
                selected_blocks.push(b);
            }
        }
        texts.join("\n")
    } else if args.toc {
        render_toc_lines(&doc)
    } else {
        doc.get("text")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string()
    };

    if let Some(obj) = doc.as_object_mut() {
        obj.insert("resolved".into(), resolved_info);
        obj.insert("selected_text".into(), json!(selected_text));
        obj.insert("selected_blocks".into(), json!(selected_blocks));
        obj.insert("notice".into(), json!(notice));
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
        |v| render_whole_law(v, args.toc, args.blocks.is_some()),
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
    if diff && let Some(slots) = val.get("slots").and_then(|x| x.as_array()) {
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
    if let Some(obj) = val.as_object_mut() {
        obj.insert("diffs".into(), json!(diffs));
    }

    emit(
        &val,
        &LAW_HISTORY_SPEC,
        opts,
        |v| render_law_history(v, diff),
        None,
    )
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
            let rid = rid_of(&h["rid"]);
            if !pkg.is_empty() {
                let url = client.cfg.web_url(&format!("doc/{pkg}/{rid}"));
                if let Some(obj) = h.as_object_mut() {
                    obj.insert("web_url".into(), json!(url));
                }
            }
        }
    }
    let next = {
        let total = val["total"].as_u64().unwrap_or(0) as usize;
        let shown = val["hits"].as_array().map(|a| a.len()).unwrap_or(0);
        let next_off = args.offset + shown;
        crate::history::set_next_offset((shown > 0 && next_off < total).then_some(next_off));
        (shown > 0 && next_off < total).then(|| {
            format!(
                "lith law docs {} --offset {next_off} -n {}",
                art_arg(&r.law, r.art, r.suf),
                args.limit
            )
        })
    };
    emit(
        &val,
        &LAW_DOCS_SPEC,
        opts,
        |v| render_law_docs(v, next.as_deref()),
        next.as_deref(),
    )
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
    emit(&net, &LAW_RELATED_SPEC, opts, render_law_related, None)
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
            |v| render_law_stats_single(v, limit),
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
            return Err(LithError::NotFound(
                "当前服务端未返回引用网络趋势数据".into(),
            ));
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

    emit(&net, &LAW_STATS_TRENDS_SPEC, opts, render_law_trends, None)
}

/// `--toc` 时放进 `selected_text` 的纯文字目录：每行一项，按层级缩进，后附块编号
fn render_toc_lines(doc: &Value) -> String {
    doc["toc"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .map(|t| {
            let depth = t["depth"].as_u64().unwrap_or(1).max(1) as usize;
            format!(
                "{}{}  {}",
                "  ".repeat(depth - 1),
                str_or(t, "label", ""),
                str_or(t, "block_id", "")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ---------- 已废止、尚未施行的法规 ----------

/// 没有指定日期、而今天没有有效版本时改取的版本
struct Fallback {
    /// 用来取条文的日期
    date: String,
    cand: Value,
    /// 输出里的说明
    notice: String,
    /// 找不到条文时报错用：“合同法已于 2021-01-01 废止，”
    notice_head: String,
    /// “废止前最后施行的版本”
    which: String,
}

/// `/law/resolve` 没有选出今天有效的版本时：法规已整体废止或失效 → 取最后施行的一版；
/// 尚未施行 → 取将要施行的一版。其他情况（例如库内版本有缺口）不替用户选。
fn pick_fallback(resolved: &Value) -> Option<Fallback> {
    if !resolved["chosen"].is_null() {
        return None;
    }
    let today = str_or(resolved, "query_date", "");
    let cands = resolved["candidates"].as_array()?;
    let latest = cands
        .iter()
        .max_by(|a, b| str_or(a, "effective", "").cmp(str_or(b, "effective", "")))?;
    let title = str_or(latest, "title", str_or(resolved, "law_key", ""));
    let eff = opt_str(latest, "effective")?;
    if !today.is_empty() && eff > today {
        return Some(Fallback {
            date: eff.to_string(),
            cand: latest.clone(),
            notice: format!("{title}自 {eff} 起施行，目前尚未施行。以下是将要施行的文本。"),
            notice_head: format!("{title}自 {eff} 起施行，"),
            which: "将要施行的文本".into(),
        });
    }
    let exp = opt_str(latest, "expires")?;
    if today.is_empty() || exp > today {
        return None;
    }
    let verb = if str_or(latest, "status", "").contains("废止") {
        "废止"
    } else {
        "失效"
    };
    Some(Fallback {
        date: prev_day(exp)?,
        cand: latest.clone(),
        notice: format!("{title}已于 {exp} {verb}。以下是{verb}前最后施行的版本（{eff} 起施行）。"),
        notice_head: format!("{title}已于 {exp} {verb}，"),
        which: format!("{verb}前最后施行的版本"),
    })
}

fn fallback_version(client: &Client, law: &str) -> Result<Option<Fallback>> {
    match client.get_json("/law/resolve", &[("law", law.to_string())]) {
        Ok(resolved) => Ok(pick_fallback(&resolved)),
        Err(LithError::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// 版本的施行期间：“1999-10-01 起施行 · 2021-01-01 失效”
fn version_span(c: &Value) -> String {
    let mut s = format!(
        "{} 起施行",
        opt_str(c, "effective").unwrap_or("施行日期不详，")
    );
    if let Some(x) = opt_str(c, "expires") {
        s.push_str(&format!(" · {x} 失效"));
    }
    s
}

/// 检索的版本范围
fn scope_label(at: Option<&str>, all_versions: bool) -> String {
    match (at, all_versions) {
        (_, true) => "含历史版本".into(),
        (Some(d), _) => format!("{d} 时有效的版本"),
        _ => "现行有效的版本".into(),
    }
}

/// 命令行里写法条的方式：`民法典 670`、`刑法 133之1`
fn art_arg(law: &str, art: u32, suf: u32) -> String {
    if suf == 0 {
        format!("{law} {art}")
    } else {
        format!("{law} {art}之{suf}")
    }
}

fn is_current(status: &str) -> bool {
    matches!(status, "" | "有效" | "现行有效")
}

// ---------- 文字排版 ----------

/// 法条检索结果的一条（`/law/search` 的 `article`）
pub fn law_article_hit(a: &Value, n: usize, terms: &[String]) -> Hit {
    let law_key = str_or(a, "law_key", "");
    let art = a["art"].as_u64().unwrap_or(0) as u32;
    let suf = a["suf"].as_u64().unwrap_or(0) as u32;
    let label = opt_str(a, "label")
        .map(String::from)
        .unwrap_or_else(|| format_article_cn("", art, suf));
    let status = str_or(a, "status", "");
    let mut id = art_arg(law_key, art, suf);
    if !is_current(status)
        && let Some(vid) = opt_str(a, "version_id")
    {
        id.push_str(&format!(" --version {vid}"));
    }
    let mut meta = Vec::new();
    if let Some(e) = opt_str(a, "effective") {
        meta.push(format!("{e} 施行"));
    }
    if let Some(x) = opt_str(a, "expires") {
        meta.push(format!("{x} 失效"));
    }
    Hit {
        n,
        title: format!("{} {label}", str_or(a, "title", law_key)),
        tag: if is_current(status) {
            None
        } else {
            status_tag(status)
        },
        id: Some(id),
        meta,
        body: Some(mark_terms(&one_line(str_or(a, "text", "")), terms).window_around_mark(24, 120)),
        extra: Vec::new(),
    }
}

fn render_law_article_search(v: &Value, terms: &[String], scope: &str) -> View {
    let mut view = View::new();
    let hits = v["hits"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    view.title(
        format!(
            "共 {} 条法条",
            fmt_n(v["total"].as_u64().unwrap_or(hits.len() as u64))
        ),
        None,
    );
    view.meta([
        scope.to_string(),
        fmt_ms(v["took_ms"].as_f64().unwrap_or(0.0)),
    ]);
    if hits.is_empty() {
        view.note("没有命中的法条。");
        return view;
    }
    let items: Vec<Hit> = hits
        .iter()
        .enumerate()
        .map(|(i, h)| law_article_hit(&h["article"], i + 1, terms))
        .collect();
    let first = items[0].id.clone().unwrap_or_default();
    view.push(Block::Hits(items));
    view.next(vec![(
        "打开其中一条".into(),
        format!("lith law show {first}"),
    )]);
    view
}

/// 整部法规检索的摘要：条号或所在章节 + 命中的文字
fn whole_snippet(h: &Value) -> Option<Rich> {
    let mut r = Rich::new();
    // 标题本身命中时不再重复列出标题
    let snippets = h["snippets"]
        .as_array()?
        .iter()
        .filter(|s| s["block_kind"].as_str() != Some("title"));
    for (i, s) in snippets.take(2).enumerate() {
        if i > 0 {
            r.push(" ", Style::Plain);
        }
        let prefix = s["article"]["label"].as_str().or_else(|| {
            s["heading_path"]
                .as_array()
                .and_then(|a| a.last())
                .and_then(|x| x.as_str())
        });
        if let Some(p) = prefix {
            r.push(format!("{p}："), Style::Dim);
        }
        let mut piece = Rich::new();
        for seg in s["segments"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
            let t = str_or(seg, "text", "").replace(['\n', '\r'], " ");
            piece.push(
                t,
                if seg["highlight"].as_bool() == Some(true) {
                    Style::Mark
                } else {
                    Style::Plain
                },
            );
        }
        r.append(&piece.window_around_mark(16, 56));
    }
    (!r.is_empty()).then_some(r)
}

fn law_doc_meta(d: &Value) -> Vec<String> {
    let mut meta: Vec<String> = Vec::new();
    if let Some(l) = opt_str(d, "level").or_else(|| opt_str(d, "category")) {
        meta.push(l.to_string());
    }
    if let Some(a) = opt_str(d, "author") {
        meta.push(a.to_string());
    }
    if let Some(p) = opt_str(d, "publication") {
        meta.push(format!("{p} 公布"));
    }
    if let Some(e) = opt_str(d, "effective") {
        meta.push(format!("{e} 施行"));
    }
    if let Some(x) = opt_str(d, "expires") {
        meta.push(format!("{x} 失效"));
    }
    if let Some(n) = d["n_articles"].as_u64().filter(|n| *n > 0) {
        meta.push(format!("{} 条", fmt_n(n)));
    }
    meta
}

fn render_law_whole_search(v: &Value, scope: &str) -> View {
    let mut view = View::new();
    let hits = v["hits"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    view.title(
        format!("共 {} 部法规", fmt_n(v["total"].as_u64().unwrap_or(0))),
        None,
    );
    view.meta([
        scope.to_string(),
        fmt_ms(v["took_ms"].as_f64().unwrap_or(0.0)),
    ]);
    if hits.is_empty() {
        view.note("没有命中的法规。");
        return view;
    }
    let offset = v["offset"].as_u64().unwrap_or(0) as usize;
    let items: Vec<Hit> = hits
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let d = &h["document"];
            let status = str_or(d, "status", "");
            let mut meta = law_doc_meta(d);
            meta.retain(|m| !m.ends_with(" 公布"));
            Hit {
                n: offset + i + 1,
                title: str_or(d, "title", "").to_string(),
                tag: if is_current(status) {
                    None
                } else {
                    status_tag(status)
                },
                id: opt_str(d, "version_id").map(String::from),
                meta,
                body: whole_snippet(h),
                extra: Vec::new(),
            }
        })
        .collect();
    let first = items[0].id.clone().unwrap_or_default();
    view.push(Block::Hits(items));
    view.next(vec![(
        "打开其中一部".into(),
        format!("lith law show --version {first}"),
    )]);
    view
}

fn render_law_filters(v: &Value) -> View {
    let mut view = View::new();
    view.title("整部法规的筛选项", None);
    if let Some(n) = v["documents"].as_u64() {
        let scope = if str_or(v, "count_scope", "") == "all_readable_versions" {
            "，各历史版本分别计数"
        } else {
            ""
        };
        view.meta([format!("共 {} 部{scope}", fmt_n(n))]);
    }
    for (key, cn, flag) in [
        ("levels", "效力层级", "--levels"),
        ("domains", "法律领域", "--domains"),
        ("types", "文件类型", "--types"),
        ("regions", "地区", "--regions"),
    ] {
        let Some(arr) = v[key].as_array().filter(|a| !a.is_empty()) else {
            continue;
        };
        let mut rows: Vec<DistRow> = arr
            .iter()
            .filter_map(|x| {
                let val = opt_str(x, "value")?;
                let label = if val == "__unknown__" {
                    "未分类".to_string()
                } else {
                    val.to_string()
                };
                Some(DistRow {
                    label,
                    count: x["count"].as_u64().unwrap_or(0),
                })
            })
            .collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.count));
        view.heading(cn, Some(flag.to_string()));
        view.push(Block::Dist { rows, total: None });
    }
    view.next(vec![(
        "例如".into(),
        "lith law search 个人信息 --whole --levels 法律".into(),
    )]);
    view
}

fn render_law_article(v: &Value) -> View {
    let mut view = View::new();
    let a = &v["article"];
    let law_key = str_or(a, "law_key", "");
    let art = a["art"].as_u64().unwrap_or(0) as u32;
    let suf = a["suf"].as_u64().unwrap_or(0) as u32;
    let label = opt_str(a, "label").unwrap_or_else(|| str_or(v, "display_label", ""));
    view.title(
        format!("{} {label}", str_or(a, "title", law_key)),
        status_tag(str_or(a, "status", "")),
    );
    let mut meta = Vec::new();
    if let Some(e) = opt_str(a, "effective") {
        meta.push(format!("{e} 施行"));
    }
    if let Some(x) = opt_str(a, "expires") {
        meta.push(format!("{x} 失效"));
    }
    view.meta(meta);
    if let Some(vid) = opt_str(a, "version_id") {
        view.meta([format!("版本 {vid}")]);
    }
    if let Some(n) = opt_str(v, "notice") {
        view.note(Rich::styled(n.to_string(), Style::Warn));
    }
    if v["inferred_previous"].as_bool() == Some(true) {
        view.note(Rich::styled("按时间推定适用修正前的文本。", Style::Warn));
    }
    let paras: Vec<Para> = match a["paras"].as_array().filter(|p| !p.is_empty()) {
        // 一款里的各项以换行分开，每项单独成行
        Some(ps) => ps
            .iter()
            .filter_map(|p| p.as_str())
            .flat_map(|t| t.split('\n'))
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| Para::new(l.to_string(), ParaKind::Indent))
            .collect(),
        None => str_or(a, "text", "")
            .split('\n')
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| Para::new(l.to_string(), ParaKind::Indent))
            .collect(),
    };
    view.push(Block::Body(paras));
    let arg = art_arg(law_key, art, suf);
    view.next(vec![
        ("历次修改".into(), format!("lith law history {arg}")),
        ("引用这一条的文书".into(), format!("lith law docs {arg}")),
        ("常一起引用的法条".into(), format!("lith law related {arg}")),
    ]);
    view
}

fn guess_heading_depth(text: &str) -> u8 {
    let head: String = text.chars().take(8).collect();
    if head.contains('编') {
        1
    } else if head.contains('节') {
        3
    } else {
        2
    }
}

/// 整部法规的正文：篇章标题居中，每一条单独成段，条号加粗
fn law_body(view: &mut View, blocks: &[Value], depth: &HashMap<String, u8>, keep_title: bool) {
    fn flush(view: &mut View, cur: &mut Vec<Para>) {
        if !cur.is_empty() {
            view.push(Block::Body(std::mem::take(cur)));
        }
    }
    let mut cur: Vec<Para> = Vec::new();
    let mut cur_key: Option<(u64, u64, u64)> = None;
    for b in blocks {
        let kind = str_or(b, "kind", "");
        let text = str_or(b, "text", "").trim();
        if text.is_empty() || kind == "toc" || (kind == "title" && !keep_title) {
            continue;
        }
        match kind {
            "heading" | "title" => {
                flush(view, &mut cur);
                cur_key = None;
                let level = if kind == "title" {
                    1
                } else {
                    depth
                        .get(str_or(b, "id", ""))
                        .copied()
                        .unwrap_or_else(|| guess_heading_depth(text))
                };
                view.push(Block::Body(vec![Para::new(
                    text.to_string(),
                    ParaKind::Head(level),
                )]));
            }
            "note" => {
                flush(view, &mut cur);
                cur_key = None;
                view.push(Block::Body(vec![Para::new(
                    text.to_string(),
                    ParaKind::Quiet,
                )]));
            }
            _ => {
                let a = &b["article"];
                let key = (!a.is_null()).then(|| {
                    (
                        a["sec"].as_u64().unwrap_or(0),
                        a["art"].as_u64().unwrap_or(0),
                        a["suf"].as_u64().unwrap_or(0),
                    )
                });
                if key != cur_key {
                    flush(view, &mut cur);
                    cur_key = key;
                }
                let para = match a["label"].as_str() {
                    Some(l) if text.starts_with(l) => {
                        let mut r = Rich::styled(l, Style::Bold);
                        r.push("　", Style::Plain)
                            .push(text[l.len()..].trim_start(), Style::Plain);
                        Para {
                            text: r,
                            kind: ParaKind::Indent,
                        }
                    }
                    _ => Para::new(text.to_string(), ParaKind::Indent),
                };
                cur.push(para);
            }
        }
    }
    flush(view, &mut cur);
}

fn render_whole_law(v: &Value, toc_only: bool, blocks_only: bool) -> View {
    let mut view = View::new();
    let d = &v["document"];
    let vid = str_or(d, "version_id", "");
    view.title(str_or(d, "title", ""), status_tag(str_or(d, "status", "")));
    view.meta(law_doc_meta(d));
    view.meta([format!("版本 {vid}")]);
    if let Some(n) = opt_str(v, "notice") {
        view.note(Rich::styled(n.to_string(), Style::Warn));
    }
    let toc = v["toc"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let depth: HashMap<String, u8> = toc
        .iter()
        .filter_map(|t| {
            Some((
                t["block_id"].as_str()?.to_string(),
                t["depth"].as_u64().unwrap_or(2).min(6) as u8,
            ))
        })
        .collect();
    if toc_only {
        if toc.is_empty() {
            view.note("这部法规没有分编、章、节。");
            return view;
        }
        view.heading("目录", Some(format!("{} 项", toc.len())));
        let paras = toc
            .iter()
            .map(|t| {
                let level = t["depth"].as_u64().unwrap_or(1).max(1) as usize;
                let mut r = Rich::from("　".repeat(level - 1));
                r.push(
                    str_or(t, "label", "").to_string(),
                    if level == 1 {
                        Style::Bold
                    } else {
                        Style::Plain
                    },
                );
                r.push(format!("  {}", str_or(t, "block_id", "")), Style::Dim);
                Para {
                    text: r,
                    kind: ParaKind::Flush,
                }
            })
            .collect();
        view.push(Block::Body(paras));
        let first = toc
            .first()
            .map(|t| str_or(t, "block_id", "").to_string())
            .unwrap_or_default();
        view.next(vec![(
            "读某几块".into(),
            format!("lith law show --version {vid} --blocks {first}"),
        )]);
        return view;
    }
    if blocks_only {
        let blocks = v["selected_blocks"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if blocks.is_empty() {
            view.note("没有找到这些编号的内容，可先用 --toc 查看目录里的编号。");
            return view;
        }
        law_body(&mut view, blocks, &depth, true);
        return view;
    }
    law_body(
        &mut view,
        v["blocks"].as_array().map(Vec::as_slice).unwrap_or(&[]),
        &depth,
        false,
    );
    if !toc.is_empty() {
        view.next(vec![(
            "目录".into(),
            format!("lith law show --version {vid} --toc"),
        )]);
    }
    view
}

fn render_law_history(v: &Value, show_diff: bool) -> View {
    let mut view = View::new();
    let law_key = str_or(v, "law_key", "");
    let art = v["art"].as_u64().unwrap_or(0) as u32;
    let suf = v["suf"].as_u64().unwrap_or(0) as u32;
    let slots = v["slots"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    view.title(
        format!("{}的历次修改", format_article_cn(law_key, art, suf)),
        None,
    );
    view.meta([format!("库内共 {} 个版本", slots.len())]);
    if let Some(n) = opt_str(v, "note") {
        view.note(Rich::styled(n.to_string(), Style::Dim));
    }
    if show_diff {
        let present: Vec<&Value> = slots
            .iter()
            .filter(|s| opt_str(s, "text").is_some())
            .collect();
        let mut any = false;
        for pair in present.windows(2) {
            if let Some(ops) = unit_diff(str_or(pair[0], "text", ""), str_or(pair[1], "text", "")) {
                any = true;
                view.heading(
                    format!(
                        "{} 施行版 → {} 施行版",
                        opt_str(pair[0], "effective").unwrap_or("?"),
                        opt_str(pair[1], "effective").unwrap_or("?")
                    ),
                    None,
                );
                view.push(Block::Diff(ops));
            }
        }
        if !any {
            view.note("已收录的各版本中，这一条的文字没有变化。");
        }
        return view;
    }
    // 相邻几版文字相同的合并成一段
    let mut groups: Vec<Vec<&Value>> = Vec::new();
    for s in slots {
        match groups.last_mut() {
            Some(g) if g[0]["text"] == s["text"] => g.push(s),
            _ => groups.push(vec![s]),
        }
    }
    for g in &groups {
        let first = g[0];
        let last = g[g.len() - 1];
        let mut aside = match opt_str(last, "expires") {
            Some(x) => format!("施行至 {x}"),
            None => "现行有效".to_string(),
        };
        if g.len() > 1 {
            let same = if opt_str(first, "text").is_some() {
                "文字相同"
            } else {
                ""
            };
            aside.push_str(&format!(" · {} 个版本{same}", g.len()));
        }
        view.heading(
            format!(
                "{} 起施行",
                opt_str(first, "effective").unwrap_or("施行日期不详")
            ),
            Some(aside),
        );
        match opt_str(first, "text") {
            Some(t) => {
                let mut paras: Vec<Para> = t
                    .split('\n')
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(|l| Para::new(l.to_string(), ParaKind::Indent))
                    .collect();
                if let (Some(l), Some(p)) = (opt_str(first, "label"), paras.first_mut()) {
                    let mut r = Rich::styled(l, Style::Bold);
                    r.push("　", Style::Plain).append(&p.text);
                    p.text = r;
                }
                view.push(Block::Body(paras));
            }
            None => {
                view.push(Block::Body(vec![Para::new(
                    "这一时期的版本中没有这一条。",
                    ParaKind::Quiet,
                )]));
            }
        }
    }
    view.next(vec![(
        "逐版对比".into(),
        format!("lith law history {} --diff", art_arg(law_key, art, suf)),
    )]);
    view
}

fn artkey_label(artkey: &str) -> String {
    let Some((law, rest)) = artkey.split_once('#') else {
        return artkey.to_string();
    };
    let (a, s) = rest.split_once('之').unwrap_or((rest, "0"));
    match (a.parse::<u32>(), s.parse::<u32>()) {
        (Ok(a), Ok(s)) => format_article_cn(law, a, s),
        _ => artkey.replace('#', " "),
    }
}

fn render_law_docs(v: &Value, next: Option<&str>) -> View {
    let mut view = View::new();
    let artkey = str_or(v, "artkey", "");
    let total = v["total"].as_u64().unwrap_or(0);
    view.title(format!("引用{}的文书", artkey_label(artkey)), None);
    let role = match str_or(v, "role", "all") {
        "applied" => "法院作为裁判依据引用",
        "other" => "裁判依据以外的引用",
        _ => "全部引用",
    };
    let scope = if str_or(v, "scope", "number") == "lineage" {
        "按条文沿革匹配，含改号前后"
    } else {
        "按条号匹配"
    };
    view.meta([
        format!("共 {} 篇", fmt_n(total)),
        role.to_string(),
        scope.to_string(),
        sort_label(str_or(v, "sort", "relevance")).to_string(),
    ]);
    if let Some(n) = opt_str(v, "note") {
        view.note(Rich::styled(n.to_string(), Style::Dim));
    }
    let counts = v["counts"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let unassigned = v["unassigned"].as_u64().unwrap_or(0);
    if counts.len() > 1 || (!counts.is_empty() && unassigned > 0) {
        let mut rows: Vec<Vec<Rich>> = counts
            .iter()
            .map(|c| {
                vec![
                    Rich::from(str_or(c, "title", str_or(c, "law_key", "")).to_string()),
                    Rich::styled(version_span(c), Style::Dim),
                    Rich::from(fmt_n(c["n"].as_u64().unwrap_or(0))),
                ]
            })
            .collect();
        if unassigned > 0 {
            rows.push(vec![
                Rich::styled("无法确定所引版本", Style::Dim),
                Rich::new(),
                Rich::from(fmt_n(unassigned)),
            ]);
        }
        view.heading("按所引版本", None);
        view.push(Block::Table(Table {
            head: vec!["版本".into(), "施行期间".into(), "篇数".into()],
            align: vec![Align::Left, Align::Left, Align::Right],
            rows,
        }));
    }
    let hits = v["hits"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let offset = v["offset"].as_u64().unwrap_or(0) as usize;
    if !hits.is_empty() {
        view.push(Block::Hits(
            hits.iter()
                .enumerate()
                .map(|(i, h)| doc_hit(h, offset + i + 1))
                .collect(),
        ));
    }
    let mut nx = Vec::new();
    if let Some(n) = next {
        nx.push(("下一页".into(), n.to_string()));
    }
    nx.push((
        "叠加其他条件".into(),
        format!("lith doc search '@@{artkey} 关键词'"),
    ));
    view.next(nx);
    view
}

fn render_law_related(v: &Value) -> View {
    let mut view = View::new();
    let a = &v["article"];
    let label = format_article_cn(
        str_or(a, "law", ""),
        a["art"].as_u64().unwrap_or(0) as u32,
        a["suf"].as_u64().unwrap_or(0) as u32,
    );
    view.title(format!("常与{label}一起引用的法条"), None);
    view.meta([
        format!(
            "{label}被 {} 篇文书引用",
            fmt_n(a["documents"].as_u64().unwrap_or(0))
        ),
        format!(
            "统计范围：全库 {} 篇文书的引用记录",
            fmt_n(v["corpus_documents"].as_u64().unwrap_or(0))
        ),
    ]);
    let hits = v["hits"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if hits.is_empty() {
        view.note("没有足够的共同引用记录。");
        return view;
    }
    let rows = hits
        .iter()
        .enumerate()
        .map(|(i, h)| {
            vec![
                Rich::styled((i + 1).to_string(), Style::Dim),
                Rich::from(str_or(h, "label", "").to_string()),
                Rich::from(format!("{} 篇", fmt_n(h["together"].as_u64().unwrap_or(0)))),
                Rich::from(format!("{:.1} 倍", h["lift"].as_f64().unwrap_or(0.0))),
            ]
        })
        .collect();
    view.push(Block::Table(Table {
        head: vec![
            String::new(),
            "法条".into(),
            "一起引用".into(),
            "提升度".into(),
        ],
        align: vec![Align::Right, Align::Left, Align::Right, Align::Right],
        rows,
    }));
    view.note(Rich::styled(
        "提升度：两条在同一篇文书中一起出现的频率，是两者互不相关时预期频率的多少倍。",
        Style::Dim,
    ));
    view
}

fn render_law_stats_single(v: &Value, limit: usize) -> View {
    let mut view = View::new();
    view.title(format!("{}的适用情况", str_or(v, "article", "")), None);
    view.meta([
        format!(
            "引用这一条的文书 {} 篇",
            fmt_n(v["total"].as_u64().unwrap_or(0))
        ),
        fmt_ms(v["took_ms"].as_f64().unwrap_or(0.0)),
    ]);
    facet_blocks(&mut view, v, limit);
    view
}

fn render_law_trends(v: &Value) -> View {
    let mut view = View::new();
    let years: Vec<i64> = v["years"]
        .as_array()
        .map(|a| a.iter().filter_map(|y| y["year"].as_i64()).collect())
        .unwrap_or_default();
    let series: Vec<(String, Vec<u64>, u64, u64)> = v["series"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .map(|s| {
            let counts: Vec<u64> = s["counts"]
                .as_array()
                .map(|a| a.iter().map(|x| x.as_u64().unwrap_or(0)).collect())
                .unwrap_or_default();
            (
                str_or(s, "label", "").to_string(),
                counts,
                s["article"]["documents"].as_u64().unwrap_or(0),
                s["article"]["undated"].as_u64().unwrap_or(0),
            )
        })
        .collect();
    view.title("适用趋势", None);
    view.meta(["按裁判年份统计引用该条的文书", "统计范围：全库引用记录"]);
    let start =
        (0..years.len()).find(|&i| series.iter().any(|s| s.1.get(i).copied().unwrap_or(0) > 0));
    let Some(start) = start else {
        view.note("没有带裁判日期的引用记录。");
        return view;
    };
    view.push(Block::Series(
        series
            .iter()
            .map(|(label, counts, docs, _)| {
                let vals: Vec<u64> = (start..years.len())
                    .map(|i| counts.get(i).copied().unwrap_or(0))
                    .collect();
                let (pi, peak) = vals
                    .iter()
                    .enumerate()
                    .max_by_key(|(_, c)| **c)
                    .map(|(i, c)| (i, *c))
                    .unwrap_or((0, 0));
                Series {
                    label: label.clone(),
                    values: vals,
                    note: format!(
                        "共 {} 篇 · {} 年最多（{} 篇）",
                        fmt_n(*docs),
                        years[start + pi],
                        fmt_n(peak)
                    ),
                }
            })
            .collect(),
    ));
    let mut head = vec!["年份".to_string()];
    head.extend(series.iter().map(|s| s.0.clone()));
    let rows = (start..years.len())
        .map(|i| {
            let mut row = vec![Rich::from(years[i].to_string())];
            row.extend(
                series
                    .iter()
                    .map(|s| Rich::from(fmt_n(s.1.get(i).copied().unwrap_or(0)))),
            );
            row
        })
        .collect();
    let mut align = vec![Align::Left];
    align.extend(series.iter().map(|_| Align::Right));
    view.push(Block::Table(Table { head, align, rows }));
    let undated: Vec<String> = series
        .iter()
        .filter(|s| s.3 > 0)
        .map(|s| format!("{} {} 篇", s.0, fmt_n(s.3)))
        .collect();
    if !undated.is_empty() {
        view.note(Rich::styled(
            format!("没有裁判日期、未计入年份的文书：{}", undated.join("；")),
            Style::Dim,
        ));
    }
    view
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repealed_law_falls_back_to_last_version() {
        let resolved = json!({
            "law_key": "合同法", "query_date": "2026-12-11", "chosen": null,
            "candidates": [{"version_id": "v1", "title": "中华人民共和国合同法", "status": "已废止",
                            "effective": "1999-10-01", "expires": "2021-01-01", "document_available": true}]
        });
        let fb = pick_fallback(&resolved).unwrap();
        assert_eq!(fb.date, "2020-12-31");
        assert!(fb.notice.contains("已于 2021-01-01 废止"), "{}", fb.notice);
    }

    #[test]
    fn version_gap_is_not_guessed() {
        let resolved = json!({
            "law_key": "某条例", "query_date": "2026-12-11", "chosen": null,
            "candidates": [{"version_id": "v1", "title": "某条例", "status": "有效", "effective": "2010-01-01", "expires": null}]
        });
        assert!(pick_fallback(&resolved).is_none());
    }
}
