use crate::client::Client;
use crate::error::{LithError, Result};
use crate::parse::{DocTarget, clean_case_query, format_article_cn, parse_case_type, parse_doc_target};
use crate::project::{FieldSpec, OutputOptions};
use crate::render::{emit, format_snippets_inline, opt_str, str_or};
use crate::slice::{apply_doc_slice, char_len, deduplicated_cites, slice_chars};
use serde_json::{Value, json};
use std::io::{IsTerminal, Read};
use std::path::Path;

pub const DOC_SEARCH_SPEC: FieldSpec = FieldSpec {
    command: "doc search",
    top_fields: &["total", "offset", "limit", "sort", "notes", "publication", "hits", "groups", "grouping", "took_ms"],
    item_key: Some("hits"),
    item_fields: &[
        "pkg", "year", "rid", "doc_id", "web_url", "score", "case_no", "title", "display_title",
        "title_source", "court", "court_level", "judge_date", "cause", "cause_path", "doc_type",
        "case_type", "procedure", "province", "city", "county", "body_withheld", "snippets",
    ],
    computed_fields: &[],
};

pub const CASE_SEARCH_SPEC: FieldSpec = FieldSpec {
    command: "doc search --type",
    top_fields: &["total", "took_ms", "collections", "categories", "category_counts", "ignored_filters", "hits"],
    item_key: Some("hits"),
    item_fields: &["summary", "preview", "judgments", "web_url", "case_id", "title", "category", "court", "judge_date", "published"],
    computed_fields: &["ignored_filters"],
};

pub const DOC_SHOW_SPEC: FieldSpec = FieldSpec {
    command: "doc show",
    top_fields: &[
        "took_ms", "pkg", "year", "rid", "doc_id", "body_withheld", "case_no", "title",
        "display_title", "title_source", "court", "court_inferred", "case_no_inferred",
        "judge_date", "cause", "cause_path", "causes", "doc_type", "case_type", "procedure",
        "court_level", "province", "city", "county", "text", "paragraphs", "paragraph_breaks",
        "sections", "section_spans", "cites", "repairs", "redirected_from",
        "summary", "source_url", "kind_note", "holding", "details", "references", "judgments",
    ],
    item_key: None,
    item_fields: &[],
    computed_fields: &[
        "web_url", "mode", "selected_text", "selected_sections", "slice_range",
        "total_chars", "next_cmd", "dedup_cites",
    ],
};

pub const DOC_META_SPEC: FieldSpec = FieldSpec {
    command: "doc show --meta",
    top_fields: &["took_ms", "total", "truncated", "duplicate_doc_id", "note", "publication", "redirected_from", "matches"],
    item_key: Some("matches"),
    item_fields: &["pkg", "year", "rid", "doc_id", "web_url", "body_withheld", "case_no", "title", "display_title", "court", "judge_date"],
    computed_fields: &[],
};

pub const DOC_RELATED_SPEC: FieldSpec = FieldSpec {
    command: "doc related",
    top_fields: &["source", "hits"],
    item_key: Some("hits"),
    item_fields: &["pkg", "rid", "web_url", "title", "reason", "similar_count", "confidence"],
    computed_fields: &["source"],
};

pub const DOC_SIMILAR_SPEC: FieldSpec = FieldSpec {
    command: "doc similar",
    top_fields: &["took_ms", "terms", "cause", "authorities", "hits"],
    item_key: Some("hits"),
    item_fields: &["pkg", "rid", "web_url", "title", "case_no", "court", "judge_date", "cause", "reason", "score", "shared_terms", "shared_cites"],
    computed_fields: &[],
};

pub const DOC_STATS_FACETS_SPEC: FieldSpec = FieldSpec {
    command: "doc stats",
    top_fields: &["took_ms", "total", "publication", "facets"],
    item_key: Some("facets"),
    item_fields: &["dim", "values"],
    computed_fields: &[],
};

pub const DOC_STATS_CITES_SPEC: FieldSpec = FieldSpec {
    command: "doc stats --by cites",
    top_fields: &["took_ms", "total", "applied", "other"],
    item_key: None,
    item_fields: &[],
    computed_fields: &[],
};

pub const DOC_STATS_COURTS_SPEC: FieldSpec = FieldSpec {
    command: "doc stats --by courts",
    top_fields: &["took_ms", "courts"],
    item_key: Some("courts"),
    item_fields: &["name", "count"],
    computed_fields: &[],
};

pub struct DocSearchArgs {
    pub query: String,
    pub case_type: Option<String>,
    pub counts: bool,
    pub sort: Option<String>,
    pub group: Option<String>,
    pub publication: Option<String>,
    pub limit: usize,
    pub offset: usize,
    pub strict: bool,
}

pub fn run_doc_search(client: &Client, args: DocSearchArgs, opts: &OutputOptions) -> Result<String> {
    if args.case_type.is_some() || args.counts {
        return run_case_search(client, args, opts);
    }
    if opts.list_fields {
        return Ok(DOC_SEARCH_SPEC.format_list());
    }
    let q = args.query.trim();
    if q.is_empty() {
        return Err(LithError::Usage("请输入检索式，例如：`lith doc search '本院认为:\"砍头息\" 审级:高级'`".into()));
    }
    let mut params = vec![
        ("q", q.to_string()),
        ("offset", args.offset.to_string()),
        ("limit", args.limit.to_string()),
    ];
    if let Some(s) = &args.sort {
        params.push(("sort", s.clone()));
    }
    let group = args.group.as_deref().unwrap_or("batch");
    if group != "none" {
        params.push(("group", group.to_string()));
    }
    if let Some(p) = &args.publication {
        params.push(("publication", p.clone()));
    }

    let mut val = client.get_json("/search", &params)?;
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

    let next_hint = {
        let total = val["total"].as_u64().unwrap_or(0) as usize;
        let shown = val["hits"].as_array().map(|a| a.len()).unwrap_or(0);
        let next_off = args.offset + shown;
        if next_off < total && shown > 0 {
            Some(format!("lith doc search '{}' --offset {next_off} -n {}", q, args.limit))
        } else {
            None
        }
    };

    emit(&val, &DOC_SEARCH_SPEC, opts, render_doc_search_text, next_hint.as_deref())
}

fn run_case_search(client: &Client, args: DocSearchArgs, opts: &OutputOptions) -> Result<String> {
    if opts.list_fields {
        return Ok(CASE_SEARCH_SPEC.format_list());
    }
    let (cleaned, ignored) = clean_case_query(&args.query);
    if !ignored.is_empty() {
        if args.strict {
            return Err(LithError::Usage(format!(
                "严格模式下案例库不支持文书专用条件：{}（请移除这些条件或去掉 `--strict`）",
                ignored.join("、")
            )));
        }
        eprintln!(
            "提示：权威案例库仅认词语，已忽略文书专用条件：{}（加 `--strict` 可将此作为错误）",
            ignored.join("、")
        );
    }

    let mut params = vec![
        ("q", cleaned.clone()),
        ("offset", args.offset.to_string()),
        ("limit", args.limit.to_string()),
    ];
    if let Some(ct) = &args.case_type {
        let (cat, exc) = parse_case_type(ct)?;
        if let Some(c) = cat {
            params.push(("category", c.to_string()));
        }
        if let Some(e) = exc {
            params.push(("exclude", e.to_string()));
        }
    }
    if let Some(s) = &args.sort {
        params.push(("sort", s.clone()));
    }
    if args.counts {
        params.push(("counts", "1".to_string()));
    }

    let mut val = client.get_json("/cases/search", &params)?;
    if let Some(obj) = val.as_object_mut() {
        obj.insert("ignored_filters".into(), json!(ignored));
    }
    if let Some(arr) = val.get_mut("hits").and_then(|v| v.as_array_mut()) {
        for h in arr {
            let cid = h
                .get("summary")
                .and_then(|s| s.get("case_id"))
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            let title = h.get("summary").and_then(|s| s.get("title")).cloned().unwrap_or(Value::Null);
            let category = h.get("summary").and_then(|s| s.get("category")).cloned().unwrap_or(Value::Null);
            let court = h.get("summary").and_then(|s| s.get("court")).cloned().unwrap_or(Value::Null);
            let judge_date = h.get("summary").and_then(|s| s.get("judge_date")).cloned().unwrap_or(Value::Null);
            let published = h.get("summary").and_then(|s| s.get("published")).cloned().unwrap_or(Value::Null);
            if let Some(obj) = h.as_object_mut() {
                if !cid.is_empty() {
                    obj.insert("web_url".into(), json!(client.cfg.web_url(&format!("doc/case/{cid}"))));
                }
                obj.insert("case_id".into(), json!(cid));
                obj.insert("title".into(), title);
                obj.insert("category".into(), category);
                obj.insert("court".into(), court);
                obj.insert("judge_date".into(), judge_date);
                obj.insert("published".into(), published);
            }
        }
    }

    emit(&val, &CASE_SEARCH_SPEC, opts, render_case_search_text, None)
}

pub struct DocShowArgs {
    pub target: String,
    pub force_case_no: bool,
    pub force_doc_id: bool,
    pub sec: Option<String>,
    pub para: Option<String>,
    pub chars: Option<String>,
    pub full: bool,
    pub brief: bool,
    pub cites: bool,
    pub repairs: bool,
    pub meta_only: bool,
}

pub fn run_doc_show(client: &Client, args: DocShowArgs, opts: &OutputOptions) -> Result<String> {
    if opts.list_fields {
        return Ok(if args.meta_only {
            DOC_META_SPEC.format_list()
        } else {
            DOC_SHOW_SPEC.format_list()
        });
    }

    let parsed = parse_doc_target(&args.target, args.force_case_no, args.force_doc_id)?;

    match parsed {
        DocTarget::Case(case_id) => {
            if args.meta_only {
                return Err(LithError::Usage("权威案例不支持 `--meta` 反查，请直接打开 `lith doc show case/<编号>`".into()));
            }
            let mut val = client.get_json(&format!("/cases/record/{case_id}"), &[])?;
            let text = val.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let total_chars = char_len(&text);
            let (selected_text, slice_range, next_cmd) = if let Some(ref c) = args.chars {
                let (s, e_opt) = crate::parse::parse_range(c)?;
                let e = e_opt.unwrap_or(total_chars).min(total_chars);
                let sc = s.min(total_chars);
                let nxt = if e < total_chars {
                    Some(format!("lith doc show case/{case_id} --chars {e}..{}", (e + 4000).min(total_chars)))
                } else {
                    None
                };
                (slice_chars(&text, sc, e), Some([sc, e]), nxt)
            } else {
                (text.clone(), Some([0, total_chars]), None)
            };
            let url = client.cfg.web_url(&format!("doc/case/{case_id}"));
            if let Some(obj) = val.as_object_mut() {
                obj.insert("web_url".into(), json!(url));
                obj.insert("selected_text".into(), json!(selected_text));
                obj.insert("slice_range".into(), json!(slice_range));
                obj.insert("total_chars".into(), json!(total_chars));
                obj.insert("next_cmd".into(), json!(next_cmd));
            }
            emit(&val, &DOC_SHOW_SPEC, opts, render_case_detail_text, next_cmd.as_deref())
        }
        DocTarget::PkgRid { pkg, rid } => {
            if args.meta_only {
                let val = client.get_json(&format!("/doc/{pkg}/{rid}"), &[])?;
                let mut meta = json!({
                    "total": 1,
                    "matches": [{
                        "pkg": val["pkg"],
                        "year": val["year"],
                        "rid": val["rid"],
                        "doc_id": val["doc_id"],
                        "web_url": client.cfg.web_url(&format!("doc/{pkg}/{rid}")),
                        "body_withheld": val["body_withheld"],
                        "case_no": val["case_no"],
                        "title": val["title"],
                        "display_title": val["display_title"],
                        "court": val["court"],
                        "judge_date": val["judge_date"],
                    }]
                });
                if let Some(r) = val.get("redirected_from") {
                    meta["redirected_from"] = r.clone();
                }
                return emit(&meta, &DOC_META_SPEC, opts, render_lookup_text, None);
            }
            open_judgment_doc(client, &pkg, rid, &args, opts)
        }
        DocTarget::DocId(doc_id) => {
            let mut lk = client.get_json("/lookup", &[("doc_id", doc_id.clone())])?;
            enrich_lookup_urls(client, &mut lk);
            if args.meta_only {
                return emit(&lk, &DOC_META_SPEC, opts, render_lookup_text, None);
            }
            let (pkg, rid) = resolve_unique_lookup(&lk, &doc_id)?;
            open_judgment_doc(client, &pkg, rid, &args, opts)
        }
        DocTarget::CaseNo(case_no) => {
            let mut lk = client.get_json("/lookup", &[("case_no", case_no.clone())])?;
            enrich_lookup_urls(client, &mut lk);
            if args.meta_only {
                return emit(&lk, &DOC_META_SPEC, opts, render_lookup_text, None);
            }
            let (pkg, rid) = resolve_unique_lookup(&lk, &case_no)?;
            open_judgment_doc(client, &pkg, rid, &args, opts)
        }
    }
}

fn enrich_lookup_urls(client: &Client, lk: &mut Value) {
    if let Some(arr) = lk.get_mut("matches").and_then(|v| v.as_array_mut()) {
        for m in arr {
            let pkg = m.get("pkg").and_then(|v| v.as_str()).unwrap_or("");
            let rid = m.get("rid").and_then(|v| v.as_u64()).unwrap_or(0);
            if !pkg.is_empty() {
                let url = client.cfg.web_url(&format!("doc/{pkg}/{rid}"));
                if let Some(obj) = m.as_object_mut() {
                    obj.insert("web_url".into(), json!(url));
                }
            }
        }
    }
}

/// 命中 1 篇则直接返回 `(pkg, rid)`；命中多篇绝不盲选，打印完整候选列表并返回退出码 5 (`Ambiguous`)
fn resolve_unique_lookup(lk: &Value, query_label: &str) -> Result<(String, u64)> {
    let matches = lk
        .get("matches")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if matches.is_empty() {
        return Err(LithError::NotFound(format!("未找到文书：{query_label}")));
    }
    if matches.len() == 1 {
        let pkg = matches[0]["pkg"].as_str().unwrap_or("").to_string();
        let rid = matches[0]["rid"].as_u64().unwrap_or(0);
        return Ok((pkg, rid));
    }
    let mut msg = format!(
        "“{query_label}”命中 {} 篇文书，请改用 `<pkg>/<rid>` 精确打开：\n",
        lk["total"].as_u64().unwrap_or(matches.len() as u64)
    );
    if lk["duplicate_doc_id"].as_bool() == Some(true) {
        if let Some(note) = lk["note"].as_str() {
            msg.push_str(&format!("说明：{note}\n"));
        }
    }
    for (i, m) in matches.iter().enumerate() {
        let pkg = str_or(m, "pkg", "");
        let rid = m["rid"].as_u64().unwrap_or(0);
        let title = opt_str(m, "display_title").or_else(|| opt_str(m, "title")).unwrap_or("（无标题）");
        let court = opt_str(m, "court").unwrap_or("—");
        let date = opt_str(m, "judge_date").unwrap_or("—");
        let withheld = if m["body_withheld"].as_bool() == Some(true) { " [正文未公开]" } else { "" };
        msg.push_str(&format!(
            "  {}. {pkg}/{rid} | {title} | {court} | {date}{withheld}\n",
            i + 1
        ));
    }
    msg.push_str("示例：`lith doc show <pkg>/<rid>`");
    Err(LithError::Ambiguous(msg))
}

fn open_judgment_doc(
    client: &Client,
    pkg: &str,
    rid: u64,
    args: &DocShowArgs,
    opts: &OutputOptions,
) -> Result<String> {
    let mut val = client.get_json(&format!("/doc/{pkg}/{rid}"), &[])?;
    let target_hint = format!("{pkg}/{rid}");
    let is_tty = std::io::stdout().is_terminal() && !opts.plain;
    let use_brief = args.brief
        || (!args.full && args.sec.is_none() && args.para.is_none() && args.chars.is_none() && !is_tty);

    let slice = apply_doc_slice(
        &val,
        &target_hint,
        args.sec.as_deref(),
        args.para.as_deref(),
        args.chars.as_deref(),
        args.full,
        use_brief,
    )?;
    let dedup_cites = deduplicated_cites(&val);
    let url = client.cfg.web_url(&format!("doc/{pkg}/{rid}"));

    if let Some(obj) = val.as_object_mut() {
        obj.insert("web_url".into(), json!(url));
        obj.insert("mode".into(), json!(slice.mode));
        obj.insert("selected_text".into(), json!(slice.selected_text));
        obj.insert("selected_sections".into(), json!(slice.selected_sections));
        obj.insert("slice_range".into(), json!(slice.slice_range));
        obj.insert("total_chars".into(), json!(slice.total_chars));
        obj.insert("next_cmd".into(), json!(slice.next_cmd));
        obj.insert("dedup_cites".into(), json!(dedup_cites));
    }

    let next_hint = val["next_cmd"].as_str().map(String::from);
    emit(
        &val,
        &DOC_SHOW_SPEC,
        opts,
        |v, _| render_judgment_doc_text(v, args.cites, args.repairs),
        next_hint.as_deref(),
    )
}

pub fn run_doc_related(
    client: &Client,
    target: &str,
    force_case_no: bool,
    force_doc_id: bool,
    opts: &OutputOptions,
) -> Result<String> {
    if opts.list_fields {
        return Ok(DOC_RELATED_SPEC.format_list());
    }
    let parsed = parse_doc_target(target, force_case_no, force_doc_id)?;
    let (pkg, rid) = match parsed {
        DocTarget::PkgRid { pkg, rid } => (pkg, rid),
        DocTarget::Case(_) => {
            return Err(LithError::Usage("权威案例暂无 `/related` 接口；请使用裁判文书的案号或 `pkg/rid`".into()));
        }
        DocTarget::DocId(d) => {
            let lk = client.get_json("/lookup", &[("doc_id", d.clone())])?;
            resolve_unique_lookup(&lk, &d)?
        }
        DocTarget::CaseNo(c) => {
            let lk = client.get_json("/lookup", &[("case_no", c.clone())])?;
            resolve_unique_lookup(&lk, &c)?
        }
    };

    let mut val = client.get_json(&format!("/doc/{pkg}/{rid}/related"), &[])?;
    if let Some(obj) = val.as_object_mut() {
        obj.insert("source".into(), json!(format!("{pkg}/{rid}")));
    }
    if let Some(arr) = val.get_mut("hits").and_then(|v| v.as_array_mut()) {
        for h in arr {
            let p = h.get("pkg").and_then(|x| x.as_str()).unwrap_or("");
            let r = h.get("rid").and_then(|x| x.as_u64()).unwrap_or(0);
            if !p.is_empty() {
                let url = client.cfg.web_url(&format!("doc/{p}/{r}"));
                if let Some(obj) = h.as_object_mut() {
                    obj.insert("web_url".into(), json!(url));
                }
            }
        }
    }

    emit(&val, &DOC_RELATED_SPEC, opts, render_related_text, None)
}

pub fn run_doc_similar(
    client: &Client,
    text_arg: Option<&str>,
    file_arg: Option<&str>,
    from_stdin: bool,
    opts: &OutputOptions,
) -> Result<String> {
    if opts.list_fields {
        return Ok(DOC_SIMILAR_SPEC.format_list());
    }
    let sources = usize::from(text_arg.is_some()) + usize::from(file_arg.is_some()) + usize::from(from_stdin);
    if sources == 0 {
        return Err(LithError::Usage("请通过 `--text <案情>`、`--file <路径>` 或 `-`（标准输入）提供案情文本".into()));
    }
    if sources > 1 {
        return Err(LithError::Usage("--text、--file 和 `-` 只能选一种输入来源".into()));
    }

    let mut val = if let Some(path_str) = file_arg {
        let path = Path::new(path_str);
        let bytes = std::fs::read(path)
            .map_err(|e| LithError::Usage(format!("无法读取文件 {}：{e}", path.display())))?;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("txt")
            .to_ascii_lowercase();
        let kind = match ext.as_str() {
            "docx" | "pdf" | "txt" | "md" => if ext == "md" { "txt" } else { ext.as_str() },
            other => {
                return Err(LithError::Usage(format!(
                    "暂不支持文件类型 `.{other}`；支持 `.txt`、`.docx`、`.pdf`"
                )));
            }
        };
        if kind == "txt" {
            let s = String::from_utf8(bytes)
                .map_err(|_| LithError::Usage("文本文件不是有效的 UTF-8 编码".into()))?;
            client.post_json("/search/similar", &[], &json!({ "text": s }))?
        } else {
            client.post_bytes(
                "/search/similar/upload",
                &[("kind", kind.to_string())],
                "application/octet-stream",
                &bytes,
            )?
        }
    } else if from_stdin {
        let mut buf = String::new();
        std::io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| LithError::Internal(format!("读取标准输入失败：{e}")))?;
        if buf.trim().is_empty() {
            return Err(LithError::Usage("标准输入为空".into()));
        }
        client.post_json("/search/similar", &[], &json!({ "text": buf }))?
    } else {
        let t = text_arg.unwrap().trim();
        if t.is_empty() {
            return Err(LithError::Usage("--text 不能为空".into()));
        }
        client.post_json("/search/similar", &[], &json!({ "text": t }))?
    };

    if let Some(arr) = val.get_mut("hits").and_then(|v| v.as_array_mut()) {
        for h in arr {
            let p = h.get("pkg").and_then(|x| x.as_str()).unwrap_or("");
            let r = h.get("rid").and_then(|x| x.as_u64()).unwrap_or(0);
            if !p.is_empty() {
                let url = client.cfg.web_url(&format!("doc/{p}/{r}"));
                if let Some(obj) = h.as_object_mut() {
                    obj.insert("web_url".into(), json!(url));
                }
            }
        }
    }

    emit(&val, &DOC_SIMILAR_SPEC, opts, render_similar_text, None)
}

pub fn run_doc_stats(
    client: &Client,
    query: &str,
    by: Option<&str>,
    publication: Option<&str>,
    limit: usize,
    opts: &OutputOptions,
) -> Result<String> {
    let mode = by.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("year,level,doctype,c1");
    if mode.eq_ignore_ascii_case("cites") || mode.eq_ignore_ascii_case("citations") {
        if opts.list_fields {
            return Ok(DOC_STATS_CITES_SPEC.format_list());
        }
        let mut params = vec![("q", query.trim().to_string()), ("limit", limit.clamp(1, 50).to_string())];
        if let Some(p) = publication {
            params.push(("publication", p.to_string()));
        }
        let val = client.get_json("/stats/citations", &params)?;
        return emit(&val, &DOC_STATS_CITES_SPEC, opts, render_cites_rank_text, None);
    }
    if mode.eq_ignore_ascii_case("courts") {
        if opts.list_fields {
            return Ok(DOC_STATS_COURTS_SPEC.format_list());
        }
        let mut params = vec![("q", query.trim().to_string()), ("limit", limit.clamp(1, 50).to_string())];
        if let Some(p) = publication {
            params.push(("publication", p.to_string()));
        }
        let val = client.get_json("/stats/courts", &params)?;
        return emit(&val, &DOC_STATS_COURTS_SPEC, opts, render_courts_rank_text, None);
    }

    if opts.list_fields {
        return Ok(DOC_STATS_FACETS_SPEC.format_list());
    }
    let dims = map_facet_dims(mode)?;
    let mut params = vec![("q", query.trim().to_string()), ("dims", dims)];
    if let Some(p) = publication {
        params.push(("publication", p.to_string()));
    }
    let val = client.get_json("/facets", &params)?;
    emit(&val, &DOC_STATS_FACETS_SPEC, opts, |v, _| render_facets_text(v, limit), None)
}

pub fn map_facet_dims(raw: &str) -> Result<String> {
    if raw.eq_ignore_ascii_case("all") {
        return Ok("f_year,f_prov,f_city,f_county,f_level,f_type,f_proc,f_doctype,f_c1,f_c2,f_c3,f_c4".into());
    }
    let mut out = Vec::new();
    for part in raw.split([',', '，']) {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let mapped = match p.to_ascii_lowercase().as_str() {
            "year" | "f_year" | "年份" => "f_year",
            "prov" | "province" | "f_prov" | "省份" => "f_prov",
            "city" | "f_city" | "地市" => "f_city",
            "county" | "f_county" | "区县" => "f_county",
            "level" | "f_level" | "审级" => "f_level",
            "type" | "case_type" | "f_type" | "案件类型" => "f_type",
            "proc" | "procedure" | "f_proc" | "程序" => "f_proc",
            "doctype" | "doc_type" | "f_doctype" | "文书类型" => "f_doctype",
            "c1" | "f_c1" | "一级案由" => "f_c1",
            "c2" | "f_c2" | "二级案由" => "f_c2",
            "c3" | "f_c3" | "三级案由" => "f_c3",
            "c4" | "f_c4" | "四级案由" => "f_c4",
            _ => {
                return Err(LithError::Usage(format!(
                    "未知统计维度“{p}”；可用维度：year,level,prov,city,county,type,proc,doctype,c1,c2,c3,c4,all，或榜单 cites / courts"
                )));
            }
        };
        if !out.contains(&mapped) {
            out.push(mapped);
        }
    }
    if out.is_empty() {
        return Err(LithError::Usage("--by 不能为空".into()));
    }
    Ok(out.join(","))
}

// ---------- 纯文本渲染 ----------

fn render_doc_search_text(v: &Value, _tty: bool) -> String {
    let mut lines = Vec::new();
    let total = v["total"].as_u64().unwrap_or(0);
    let offset = v["offset"].as_u64().unwrap_or(0);
    let sort = str_or(v, "sort", "relevance");
    let took = v["took_ms"].as_f64().unwrap_or(0.0);
    lines.push(format!("文书检索：共命中 {total} 篇（排序 {sort}，耗时 {took:.1} ms）"));
    if let Some(notes) = v.get("notes").and_then(|x| x.as_array()) {
        for n in notes {
            if let Some(msg) = n.get("msg").and_then(|x| x.as_str()) {
                lines.push(format!("提示：{msg}"));
            }
        }
    }
    if let Some(hits) = v.get("hits").and_then(|x| x.as_array()) {
        if hits.is_empty() {
            lines.push("（无命中结果）".into());
        }
        for (i, h) in hits.iter().enumerate() {
            let pkg = str_or(h, "pkg", "");
            let rid = h["rid"].as_u64().unwrap_or(0);
            let title = opt_str(h, "display_title").or_else(|| opt_str(h, "title")).unwrap_or("（无标题）");
            let case_no = opt_str(h, "case_no").unwrap_or("—");
            let court = opt_str(h, "court").unwrap_or("—");
            let level = opt_str(h, "court_level").unwrap_or("");
            let date = opt_str(h, "judge_date").unwrap_or("—");
            let cause = opt_str(h, "cause").unwrap_or("");
            let url = str_or(h, "web_url", "");
            lines.push(format!(
                "\n{}. {}  [{pkg}/{rid}]",
                offset as usize + i + 1,
                title
            ));
            let mut meta = vec![case_no.to_string(), court.to_string()];
            if !level.is_empty() && level != "未知" {
                meta.push(level.to_string());
            }
            meta.push(date.to_string());
            if !cause.is_empty() {
                meta.push(cause.to_string());
            }
            lines.push(format!("   {}", meta.join(" | ")));
            let snip = format_snippets_inline(h);
            if !snip.is_empty() {
                lines.push(format!("   摘要：{snip}"));
            }
            if !url.is_empty() {
                lines.push(format!("   链接：{url}"));
            }
        }
    }
    lines.join("\n")
}

fn render_case_search_text(v: &Value, _tty: bool) -> String {
    let mut lines = Vec::new();
    let total = v["total"].as_u64().unwrap_or(0);
    let took = v["took_ms"].as_f64().unwrap_or(0.0);
    lines.push(format!("权威案例检索：共命中 {total} 篇（耗时 {took:.1} ms）"));
    if let Some(counts) = v.get("category_counts").and_then(|x| x.as_object()) {
        let parts: Vec<String> = counts
            .iter()
            .map(|(k, n)| format!("{k}:{}", n.as_u64().unwrap_or(0)))
            .collect();
        if !parts.is_empty() {
            lines.push(format!("分类计数：{}", parts.join(" · ")));
        }
    }
    if let Some(hits) = v.get("hits").and_then(|x| x.as_array()) {
        for (i, h) in hits.iter().enumerate() {
            let s = &h["summary"];
            let cid = str_or(s, "case_id", "");
            let cat = opt_str(s, "category").unwrap_or("案例");
            let title = str_or(s, "title", "（无标题）");
            let court = opt_str(s, "court").unwrap_or("—");
            let date = opt_str(s, "published").or_else(|| opt_str(s, "judge_date")).unwrap_or("—");
            let url = str_or(h, "web_url", "");
            lines.push(format!("\n{}. [{}] {}  [case/{cid}]", i + 1, cat, title));
            lines.push(format!("   {court} | {date}"));
            let preview = str_or(h, "preview", "").replace('\n', " ");
            if !preview.is_empty() {
                let cut: String = preview.chars().take(160).collect();
                lines.push(format!("   摘要：{cut}"));
            }
            if let Some(judgments) = h.get("judgments").and_then(|x| x.as_array())
                && !judgments.is_empty()
            {
                let linked: Vec<String> = judgments
                    .iter()
                    .take(3)
                    .map(|j| format!("{}/{}({})", str_or(j, "pkg", ""), j["rid"].as_u64().unwrap_or(0), str_or(j, "case_no", "")))
                    .collect();
                lines.push(format!("   关联裁判文书：{}", linked.join("、")));
            }
            if !url.is_empty() {
                lines.push(format!("   链接：{url}"));
            }
        }
    }
    lines.join("\n")
}

fn render_lookup_text(v: &Value, _tty: bool) -> String {
    let mut lines = Vec::new();
    let total = v["total"].as_u64().unwrap_or(0);
    lines.push(format!("文书定位：共匹配 {total} 篇"));
    if let Some(note) = opt_str(v, "note") {
        lines.push(format!("说明：{note}"));
    }
    if let Some(matches) = v.get("matches").and_then(|x| x.as_array()) {
        for (i, m) in matches.iter().enumerate() {
            let pkg = str_or(m, "pkg", "");
            let rid = m["rid"].as_u64().unwrap_or(0);
            let title = opt_str(m, "display_title").or_else(|| opt_str(m, "title")).unwrap_or("（无标题）");
            let case_no = opt_str(m, "case_no").unwrap_or("—");
            let court = opt_str(m, "court").unwrap_or("—");
            let date = opt_str(m, "judge_date").unwrap_or("—");
            let withheld = if m["body_withheld"].as_bool() == Some(true) { " [正文未公开]" } else { "" };
            let url = str_or(m, "web_url", "");
            lines.push(format!("{}. {pkg}/{rid} | {title} | {case_no} | {court} | {date}{withheld}", i + 1));
            if !url.is_empty() {
                lines.push(format!("   链接：{url}"));
            }
        }
    }
    lines.join("\n")
}

fn render_judgment_doc_text(v: &Value, show_cites: bool, show_repairs: bool) -> String {
    let mut lines = Vec::new();
    let pkg = str_or(v, "pkg", "");
    let rid = v["rid"].as_u64().unwrap_or(0);
    let title = opt_str(v, "display_title").or_else(|| opt_str(v, "title")).unwrap_or("（无标题）");
    lines.push(format!("# {title}"));
    lines.push(format!(
        "定位：{pkg}/{rid} | 案号：{} | 法院：{}（{}） | 裁判日期：{}",
        opt_str(v, "case_no").unwrap_or("—"),
        opt_str(v, "court").unwrap_or("—"),
        opt_str(v, "court_level").unwrap_or("—"),
        opt_str(v, "judge_date").unwrap_or("—")
    ));
    let mut meta2 = Vec::new();
    if let Some(c) = opt_str(v, "cause") {
        meta2.push(format!("案由：{c}"));
    }
    if let Some(p) = opt_str(v, "procedure") && p != "未知" {
        meta2.push(format!("程序：{p}"));
    }
    if let Some(dt) = opt_str(v, "doc_type") && dt != "未知" {
        meta2.push(format!("类型：{dt}"));
    }
    meta2.push(format!("全文 {} 字", v["total_chars"].as_u64().unwrap_or(0)));
    lines.push(meta2.join(" | "));
    if let Some(url) = opt_str(v, "web_url") {
        lines.push(format!("链接：{url}"));
    }
    if v["body_withheld"].as_bool() == Some(true) {
        lines.push("提示：该文书正文未公开（withheld）。".into());
    }

    // 八段结构概览
    if let Some(spans) = v.get("section_spans").and_then(|x| x.as_array())
        && !spans.is_empty()
    {
        let overview: Vec<String> = spans
            .iter()
            .map(|sp| {
                let name = str_or(sp, "name", "");
                let s = sp["start"].as_u64().unwrap_or(0);
                let e = sp["end"].as_u64().unwrap_or(0);
                format!("{name}({}字)", e.saturating_sub(s))
            })
            .collect();
        lines.push(format!("结构分段：{}", overview.join(" · ")));
    }

    let mode = str_or(v, "mode", "full");
    if show_cites || show_repairs {
        if show_cites {
            lines.push("\n== 文书引用法条（按裁判日历史版本解析） ==".into());
            if let Some(cites) = v.get("dedup_cites").and_then(|x| x.as_array()) {
                if cites.is_empty() {
                    lines.push("  （未解析到法条引用）".into());
                }
                for c in cites {
                    let lbl = str_or(c, "label", "");
                    let eff = opt_str(c, "effective").unwrap_or("—");
                    let vid = opt_str(c, "version_id").unwrap_or("未绑定版本");
                    let st = opt_str(c, "version_status").unwrap_or("");
                    let inferred = if c["inferred_previous"].as_bool() == Some(true) {
                        " [推定适用修正前文本]"
                    } else {
                        ""
                    };
                    lines.push(format!("  - {lbl}  版本:{vid}  施行:{eff}  状态:{st}{inferred}"));
                }
            }
        }
        if show_repairs {
            lines.push("\n== 正文修复标注 ==".into());
            if let Some(repairs) = v.get("repairs").and_then(|x| x.as_array()) {
                if repairs.is_empty() {
                    lines.push("  （无修复标注）".into());
                }
                for r in repairs {
                    let s = r["start"].as_u64().unwrap_or(0);
                    let e = r["end"].as_u64().unwrap_or(0);
                    let t = str_or(r, "text", "");
                    let b = opt_str(r, "basis").unwrap_or("");
                    lines.push(format!("  - [{s}..{e}] “{t}” ({b})"));
                }
            }
        }
        return lines.join("\n");
    }

    lines.push(format!("\n== 正文（模式：{mode}） =="));
    let body = str_or(v, "selected_text", "");
    lines.push(body.to_string());

    if mode == "brief" {
        if let Some(cites) = v.get("dedup_cites").and_then(|x| x.as_array())
            && !cites.is_empty()
        {
            lines.push("\n== 引用法条概览 ==".into());
            for c in cites.iter().take(12) {
                let lbl = str_or(c, "label", "");
                let eff = opt_str(c, "effective").unwrap_or("—");
                lines.push(format!("  - {lbl}（施行 {eff}）"));
            }
        }
        lines.push(format!(
            "\n切片提示：`lith doc show {pkg}/{rid} --sec 查明` | `--full` | `--cites` | `--chars 0..4000`"
        ));
    } else if let Some(nxt) = opt_str(v, "next_cmd") {
        lines.push(format!("\n续读命令：{nxt}"));
    }

    lines.join("\n")
}

fn render_case_detail_text(v: &Value, _tty: bool) -> String {
    let mut lines = Vec::new();
    let s = &v["summary"];
    let title = str_or(s, "title", "（无标题）");
    let cid = str_or(s, "case_id", "");
    let cat = opt_str(s, "category").unwrap_or("权威案例");
    lines.push(format!("# [{cat}] {title}"));
    lines.push(format!(
        "定位：case/{cid} | 法院：{} | 日期：{}",
        opt_str(s, "court").unwrap_or("—"),
        opt_str(s, "published").or_else(|| opt_str(s, "judge_date")).unwrap_or("—")
    ));
    if let Some(url) = opt_str(v, "web_url") {
        lines.push(format!("链接：{url}"));
    }
    if let Some(holding) = opt_str(v, "holding") {
        lines.push(format!("\n== 裁判要旨 ==\n{holding}"));
    }
    lines.push(format!("\n== 正文 ==\n{}", str_or(v, "selected_text", "")));
    if let Some(judgments) = v.get("judgments").and_then(|x| x.as_array())
        && !judgments.is_empty()
    {
        lines.push("\n== 关联裁判文书 ==".into());
        for j in judgments {
            lines.push(format!(
                "  - {}/{} | {} | {}",
                str_or(j, "pkg", ""),
                j["rid"].as_u64().unwrap_or(0),
                str_or(j, "case_no", ""),
                opt_str(j, "court").unwrap_or("—")
            ));
        }
    }
    lines.join("\n")
}

fn render_related_text(v: &Value, _tty: bool) -> String {
    let mut lines = Vec::new();
    lines.push(format!("相关文书（源文书：{}）", str_or(v, "source", "")));
    if let Some(hits) = v.get("hits").and_then(|x| x.as_array()) {
        if hits.is_empty() {
            lines.push("（未找到相关文书）".into());
        }
        for (i, h) in hits.iter().enumerate() {
            let pkg = str_or(h, "pkg", "");
            let rid = h["rid"].as_u64().unwrap_or(0);
            let title = str_or(h, "title", "（无标题）");
            let reason = str_or(h, "reason", "");
            let url = str_or(h, "web_url", "");
            lines.push(format!("{}. {title}  [{pkg}/{rid}]", i + 1));
            if !reason.is_empty() {
                lines.push(format!("   理由：{reason}"));
            }
            if !url.is_empty() {
                lines.push(format!("   链接：{url}"));
            }
        }
    }
    lines.join("\n")
}

fn render_similar_text(v: &Value, _tty: bool) -> String {
    let mut lines = Vec::new();
    let took = v["took_ms"].as_f64().unwrap_or(0.0);
    lines.push(format!("类案检索结果（耗时 {took:.1} ms）"));
    if let Some(cause) = opt_str(v, "cause") {
        lines.push(format!("推定案由：{cause}"));
    }
    if let Some(hits) = v.get("hits").and_then(|x| x.as_array()) {
        if hits.is_empty() {
            lines.push("（未检索到高相关类案）".into());
        }
        for (i, h) in hits.iter().enumerate() {
            let pkg = str_or(h, "pkg", "");
            let rid = h["rid"].as_u64().unwrap_or(0);
            let title = opt_str(h, "title").unwrap_or("（无标题）");
            let case_no = opt_str(h, "case_no").unwrap_or("—");
            let court = opt_str(h, "court").unwrap_or("—");
            let date = opt_str(h, "judge_date").unwrap_or("—");
            let reason = opt_str(h, "reason").unwrap_or("");
            let url = str_or(h, "web_url", "");
            lines.push(format!("\n{}. {title}  [{pkg}/{rid}]", i + 1));
            lines.push(format!("   {case_no} | {court} | {date}"));
            if !reason.is_empty() {
                lines.push(format!("   相似说明：{reason}"));
            }
            if !url.is_empty() {
                lines.push(format!("   链接：{url}"));
            }
        }
    }
    lines.join("\n")
}

pub fn render_facets_text(v: &Value, top_n: usize) -> String {
    let mut lines = Vec::new();
    let total = v["total"].as_u64().unwrap_or(0);
    let took = v["took_ms"].as_f64().unwrap_or(0.0);
    lines.push(format!("统计分布：匹配文书共 {total} 篇（耗时 {took:.1} ms）"));
    if let Some(facets) = v.get("facets").and_then(|x| x.as_array()) {
        for f in facets {
            let dim = str_or(f, "dim", "");
            let dim_cn = match dim {
                "f_year" => "裁判年份 (f_year)",
                "f_level" => "法院审级 (f_level)",
                "f_prov" => "省份 (f_prov)",
                "f_city" => "地市 (f_city)",
                "f_county" => "区县 (f_county)",
                "f_doctype" => "文书类型 (f_doctype)",
                "f_type" => "案件类型 (f_type)",
                "f_proc" => "审理程序 (f_proc)",
                "f_c1" => "一级案由 (f_c1)",
                "f_c2" => "二级案由 (f_c2)",
                "f_c3" => "三级案由 (f_c3)",
                "f_c4" => "四级案由 (f_c4)",
                other => other,
            };
            lines.push(format!("\n[{dim_cn}]"));
            if let Some(vals) = f.get("values").and_then(|x| x.as_array()) {
                for item in vals.iter().take(top_n.max(1)) {
                    let name = str_or(item, "name", "");
                    let count = item["count"].as_u64().unwrap_or(0);
                    let pct = if total > 0 { (count as f64 / total as f64) * 100.0 } else { 0.0 };
                    lines.push(format!("  {name:<24} {count:>10}  ({pct:4.1}%)"));
                }
            }
        }
    }
    lines.join("\n")
}

fn render_cites_rank_text(v: &Value, _tty: bool) -> String {
    let mut lines = Vec::new();
    let total = v["total"].as_u64().unwrap_or(0);
    let took = v["took_ms"].as_f64().unwrap_or(0.0);
    lines.push(format!("高频法条榜：匹配文书共 {total} 篇（耗时 {took:.1} ms）"));
    lines.push("\n== 法院实际适用（applied） ==".into());
    if let Some(arr) = v.get("applied").and_then(|x| x.as_array()) {
        for (i, item) in arr.iter().enumerate() {
            let lbl = format_article_cn(
                str_or(item, "law_key", ""),
                item["art"].as_u64().unwrap_or(0) as u32,
                item["suf"].as_u64().unwrap_or(0) as u32,
            );
            let cnt = item["count"].as_u64().unwrap_or(0);
            lines.push(format!("  {:>2}. {:<28} {cnt:>10} 篇", i + 1, lbl));
        }
    }
    lines.push("\n== 其他提及（other） ==".into());
    if let Some(arr) = v.get("other").and_then(|x| x.as_array()) {
        for (i, item) in arr.iter().enumerate() {
            let lbl = format_article_cn(
                str_or(item, "law_key", ""),
                item["art"].as_u64().unwrap_or(0) as u32,
                item["suf"].as_u64().unwrap_or(0) as u32,
            );
            let cnt = item["count"].as_u64().unwrap_or(0);
            lines.push(format!("  {:>2}. {:<28} {cnt:>10} 篇", i + 1, lbl));
        }
    }
    lines.join("\n")
}

fn render_courts_rank_text(v: &Value, _tty: bool) -> String {
    let mut lines = Vec::new();
    let took = v["took_ms"].as_f64().unwrap_or(0.0);
    lines.push(format!("高频法院榜（耗时 {took:.1} ms）"));
    if let Some(arr) = v.get("courts").and_then(|x| x.as_array()) {
        for (i, item) in arr.iter().enumerate() {
            let name = str_or(item, "name", "");
            let cnt = item["count"].as_u64().unwrap_or(0);
            lines.push(format!("  {:>2}. {:<28} {cnt:>10} 篇", i + 1, name));
        }
    }
    lines.join("\n")
}
