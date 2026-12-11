use crate::client::Client;
use crate::error::{LithError, Result};
use crate::parse::{
    DocTarget, clean_case_query, format_article_cn, parse_case_type, parse_doc_target,
};
use crate::project::{FieldSpec, OutputOptions};
use crate::render::{
    Mode, case_hit, clip, doc_hit, doc_title, emit, facet_blocks, facet_dim_name, known, mode,
    one_line, opt_str, plain_terms, rid_of, shell_quote, sort_label, str_or,
};
use crate::slice::{apply_doc_slice, char_len, deduplicated_cites, slice_chars};
use crate::term::{Rich, Style, str_width};
use crate::view::{Align, Block, DistRow, Hit, Para, ParaKind, Table, Tag, View, fmt_ms, fmt_n};
use serde_json::{Value, json};
use std::io::{IsTerminal, Read};
use std::path::Path;

pub const DOC_SEARCH_SPEC: FieldSpec = FieldSpec {
    command: "doc search",
    top_fields: &[
        "total",
        "offset",
        "limit",
        "sort",
        "notes",
        "publication",
        "hits",
        "groups",
        "grouping",
        "took_ms",
    ],
    item_key: Some("hits"),
    item_fields: &[
        "pkg",
        "year",
        "rid",
        "doc_id",
        "web_url",
        "score",
        "case_no",
        "title",
        "display_title",
        "title_source",
        "court",
        "court_level",
        "judge_date",
        "cause",
        "cause_path",
        "doc_type",
        "case_type",
        "procedure",
        "province",
        "city",
        "county",
        "body_withheld",
        "snippets",
    ],
    computed_fields: &[],
};

pub const CASE_SEARCH_SPEC: FieldSpec = FieldSpec {
    command: "doc search --type",
    top_fields: &[
        "total",
        "took_ms",
        "collections",
        "categories",
        "category_counts",
        "ignored_filters",
        "hits",
    ],
    item_key: Some("hits"),
    item_fields: &[
        "summary",
        "preview",
        "judgments",
        "web_url",
        "case_id",
        "title",
        "category",
        "court",
        "judge_date",
        "published",
    ],
    computed_fields: &["ignored_filters"],
};

pub const DOC_SHOW_SPEC: FieldSpec = FieldSpec {
    command: "doc show",
    top_fields: &[
        "took_ms",
        "pkg",
        "year",
        "rid",
        "doc_id",
        "body_withheld",
        "case_no",
        "title",
        "display_title",
        "title_source",
        "court",
        "court_inferred",
        "case_no_inferred",
        "judge_date",
        "cause",
        "cause_path",
        "causes",
        "doc_type",
        "case_type",
        "procedure",
        "court_level",
        "province",
        "city",
        "county",
        "text",
        "paragraphs",
        "paragraph_breaks",
        "sections",
        "section_spans",
        "cites",
        "repairs",
        "redirected_from",
        "summary",
        "source_url",
        "kind_note",
        "holding",
        "details",
        "references",
        "judgments",
    ],
    item_key: None,
    item_fields: &[],
    computed_fields: &[
        "web_url",
        "mode",
        "selected_text",
        "selected_sections",
        "slice_range",
        "total_chars",
        "next_cmd",
        "dedup_cites",
    ],
};

pub const DOC_META_SPEC: FieldSpec = FieldSpec {
    command: "doc show --meta",
    top_fields: &[
        "took_ms",
        "total",
        "truncated",
        "duplicate_doc_id",
        "note",
        "publication",
        "redirected_from",
        "matches",
    ],
    item_key: Some("matches"),
    item_fields: &[
        "pkg",
        "year",
        "rid",
        "doc_id",
        "web_url",
        "body_withheld",
        "case_no",
        "title",
        "display_title",
        "court",
        "judge_date",
    ],
    computed_fields: &[],
};

pub const DOC_RELATED_SPEC: FieldSpec = FieldSpec {
    command: "doc related",
    top_fields: &["source", "hits"],
    item_key: Some("hits"),
    item_fields: &[
        "pkg",
        "rid",
        "web_url",
        "title",
        "reason",
        "similar_count",
        "confidence",
    ],
    computed_fields: &["source"],
};

pub const DOC_SIMILAR_SPEC: FieldSpec = FieldSpec {
    command: "doc similar",
    top_fields: &[
        "took_ms",
        "causes",
        "covered_packages",
        "total_packages",
        "curated_available",
        "authority_count",
        "hits",
    ],
    item_key: Some("hits"),
    item_fields: &[
        "group",
        "pkg",
        "rid",
        "case_id",
        "web_url",
        "title",
        "court",
        "cause",
        "date",
        "reason",
        "excerpt",
        "similarity_rank",
        "similar_count",
    ],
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

pub fn run_doc_search(
    client: &Client,
    args: DocSearchArgs,
    opts: &OutputOptions,
) -> Result<String> {
    if args.case_type.is_some() || args.counts {
        return run_case_search(client, args, opts);
    }
    if opts.list_fields {
        return Ok(DOC_SEARCH_SPEC.format_list());
    }
    let q = args.query.trim();
    if q.is_empty() {
        return Err(LithError::Usage(
            "请输入检索式，例如：`lith doc search '本院认为:\"砍头息\" 审级:高级'`".into(),
        ));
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
            let rid = rid_of(&h["rid"]);
            if !pkg.is_empty() {
                let url = client.cfg.web_url(&format!("doc/{pkg}/{rid}"));
                if let Some(obj) = h.as_object_mut() {
                    obj.insert("web_url".into(), json!(url));
                }
            }
        }
    }

    let next_hint = {
        // 合并同批案件时按组分页，组数只算排序靠前的聚合窗口内
        let total = val["grouping"]["groups"]
            .as_u64()
            .or_else(|| val["total"].as_u64())
            .unwrap_or(0) as usize;
        let shown = val["hits"].as_array().map(|a| a.len()).unwrap_or(0);
        let next_off = args.offset + shown;
        crate::history::set_next_offset((next_off < total && shown > 0).then_some(next_off));
        if next_off < total && shown > 0 {
            let mut cmd = format!("lith doc search {}", shell_quote(q));
            if let Some(s) = &args.sort {
                cmd.push_str(&format!(" --sort {s}"));
            }
            if group != "batch" {
                cmd.push_str(&format!(" --group {group}"));
            }
            if let Some(p) = &args.publication {
                cmd.push_str(&format!(" --pub {p}"));
            }
            Some(format!("{cmd} --offset {next_off} -n {}", args.limit))
        } else {
            None
        }
    };

    emit(
        &val,
        &DOC_SEARCH_SPEC,
        opts,
        |v| render_doc_search(v, next_hint.as_deref()),
        next_hint.as_deref(),
    )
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
        // 文字输出里会写明；结构化输出没有这句说明，改在标准错误里提示
        if mode(opts) == Mode::Data {
            eprintln!(
                "提示：案例库只按词语检索，已忽略这些条件：{}（加 --strict 时改为报错）",
                ignored.join("、")
            );
        }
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
    crate::history::note_page(&val, args.offset);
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
            let title = h
                .get("summary")
                .and_then(|s| s.get("title"))
                .cloned()
                .unwrap_or(Value::Null);
            let category = h
                .get("summary")
                .and_then(|s| s.get("category"))
                .cloned()
                .unwrap_or(Value::Null);
            let court = h
                .get("summary")
                .and_then(|s| s.get("court"))
                .cloned()
                .unwrap_or(Value::Null);
            let judge_date = h
                .get("summary")
                .and_then(|s| s.get("judge_date"))
                .cloned()
                .unwrap_or(Value::Null);
            let published = h
                .get("summary")
                .and_then(|s| s.get("published"))
                .cloned()
                .unwrap_or(Value::Null);
            if let Some(obj) = h.as_object_mut() {
                if !cid.is_empty() {
                    obj.insert(
                        "web_url".into(),
                        json!(client.cfg.web_url(&format!("doc/case/{cid}"))),
                    );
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

    let terms = plain_terms(&cleaned);
    emit(
        &val,
        &CASE_SEARCH_SPEC,
        opts,
        |v| render_case_search(v, &terms),
        None,
    )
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
                return Err(LithError::Usage(
                    "权威案例不支持 `--meta` 反查，请直接打开 `lith doc show case/<编号>`".into(),
                ));
            }
            let mut val = client.get_json(&format!("/cases/record/{case_id}"), &[])?;
            let text = val
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let total_chars = char_len(&text);
            let (selected_text, slice_range, next_cmd) = if let Some(ref c) = args.chars {
                let (s, e_opt) = crate::parse::parse_range(c)?;
                let e = e_opt.unwrap_or(total_chars).min(total_chars);
                let sc = s.min(total_chars);
                let nxt = if e < total_chars {
                    Some(format!(
                        "lith doc show case/{case_id} --chars {e}..{}",
                        (e + 4000).min(total_chars)
                    ))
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
            emit(
                &val,
                &DOC_SHOW_SPEC,
                opts,
                render_case_detail,
                next_cmd.as_deref(),
            )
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
                return emit(&meta, &DOC_META_SPEC, opts, render_lookup, None);
            }
            open_judgment_doc(client, &pkg, rid, &args, opts)
        }
        DocTarget::DocId(doc_id) => {
            let mut lk = client.get_json("/lookup", &[("doc_id", doc_id.clone())])?;
            enrich_lookup_urls(client, &mut lk);
            if args.meta_only {
                return emit(&lk, &DOC_META_SPEC, opts, render_lookup, None);
            }
            let (pkg, rid) = resolve_unique_lookup(&lk, &doc_id)?;
            open_judgment_doc(client, &pkg, rid, &args, opts)
        }
        DocTarget::CaseNo(case_no) => {
            let mut lk = client.get_json("/lookup", &[("case_no", case_no.clone())])?;
            enrich_lookup_urls(client, &mut lk);
            if args.meta_only {
                return emit(&lk, &DOC_META_SPEC, opts, render_lookup, None);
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
            let rid = rid_of(&m["rid"]);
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
fn resolve_unique_lookup(lk: &Value, query_label: &str) -> Result<(String, String)> {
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
        let rid = rid_of(&matches[0]["rid"]);
        return Ok((pkg, rid));
    }
    let mut msg = format!(
        "“{query_label}”对应 {} 篇文书，请用编号打开其中一篇：\n",
        lk["total"].as_u64().unwrap_or(matches.len() as u64)
    );
    if lk["duplicate_doc_id"].as_bool() == Some(true)
        && let Some(note) = lk["note"].as_str()
    {
        msg.push_str(&format!("（{note}）\n"));
    }
    for m in &matches {
        let id = format!("{}/{}", str_or(m, "pkg", ""), rid_of(&m["rid"]));
        let mut parts = vec![doc_title(m)];
        parts.extend(
            ["court", "judge_date"]
                .iter()
                .filter_map(|k| known(m, k).map(String::from)),
        );
        if m["body_withheld"].as_bool() == Some(true) {
            parts.push("正文未公开".into());
        }
        msg.push_str(&format!("  {id}  {}\n", parts.join(" · ")));
    }
    let first = format!(
        "{}/{}",
        str_or(&matches[0], "pkg", ""),
        rid_of(&matches[0]["rid"])
    );
    msg.push_str(&format!("例如：lith doc show {first}"));
    Err(LithError::Ambiguous(msg))
}

fn open_judgment_doc(
    client: &Client,
    pkg: &str,
    rid: String,
    args: &DocShowArgs,
    opts: &OutputOptions,
) -> Result<String> {
    let mut val = client.get_json(&format!("/doc/{pkg}/{rid}"), &[])?;
    let target_hint = format!("{pkg}/{rid}");
    // 在终端里阅读默认给全文；交给程序读取时默认只给「本院认为」和「主文」
    let reading =
        mode(opts) == Mode::Human || (opts.wants_structured() && std::io::stdout().is_terminal());
    let use_brief = args.brief
        || (!args.full
            && args.sec.is_none()
            && args.para.is_none()
            && args.chars.is_none()
            && !reading);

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
        |v| render_judgment(v, args.cites, args.repairs),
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
            return Err(LithError::Usage(
                "权威案例暂无 `/related` 接口；请使用裁判文书的案号或 `pkg/rid`".into(),
            ));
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
            let r = rid_of(&h["rid"]);
            if !p.is_empty() {
                let url = client.cfg.web_url(&format!("doc/{p}/{r}"));
                if let Some(obj) = h.as_object_mut() {
                    obj.insert("web_url".into(), json!(url));
                }
            }
        }
    }

    emit(&val, &DOC_RELATED_SPEC, opts, render_related, None)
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
    let sources =
        usize::from(text_arg.is_some()) + usize::from(file_arg.is_some()) + usize::from(from_stdin);
    if sources == 0 {
        return Err(LithError::Usage(
            "请通过 `--text <案情>`、`--file <路径>` 或 `-`（标准输入）提供案情文本".into(),
        ));
    }
    if sources > 1 {
        return Err(LithError::Usage(
            "--text、--file 和 `-` 只能选一种输入来源".into(),
        ));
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
            "docx" | "pdf" | "txt" | "md" => {
                if ext == "md" {
                    "txt"
                } else {
                    ext.as_str()
                }
            }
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
            let r = rid_of(&h["rid"]);
            if !p.is_empty() {
                let url = client.cfg.web_url(&format!("doc/{p}/{r}"));
                if let Some(obj) = h.as_object_mut() {
                    obj.insert("web_url".into(), json!(url));
                }
            }
        }
    }

    emit(&val, &DOC_SIMILAR_SPEC, opts, render_similar, None)
}

pub fn run_doc_stats(
    client: &Client,
    query: &str,
    by: Option<&str>,
    publication: Option<&str>,
    limit: usize,
    opts: &OutputOptions,
) -> Result<String> {
    let mode = by
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("year,level,doctype,c1");
    if mode.eq_ignore_ascii_case("cites") || mode.eq_ignore_ascii_case("citations") {
        if opts.list_fields {
            return Ok(DOC_STATS_CITES_SPEC.format_list());
        }
        let mut params = vec![
            ("q", query.trim().to_string()),
            ("limit", limit.clamp(1, 50).to_string()),
        ];
        if let Some(p) = publication {
            params.push(("publication", p.to_string()));
        }
        let val = client.get_json("/stats/citations", &params)?;
        return emit(&val, &DOC_STATS_CITES_SPEC, opts, render_cites_rank, None);
    }
    if mode.eq_ignore_ascii_case("courts") {
        if opts.list_fields {
            return Ok(DOC_STATS_COURTS_SPEC.format_list());
        }
        let mut params = vec![
            ("q", query.trim().to_string()),
            ("limit", limit.clamp(1, 50).to_string()),
        ];
        if let Some(p) = publication {
            params.push(("publication", p.to_string()));
        }
        let val = client.get_json("/stats/courts", &params)?;
        return emit(&val, &DOC_STATS_COURTS_SPEC, opts, render_courts_rank, None);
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
    emit(
        &val,
        &DOC_STATS_FACETS_SPEC,
        opts,
        |v| render_facets(v, limit, None),
        None,
    )
}

pub const DOC_STATS_CROSS_SPEC: FieldSpec = FieldSpec {
    command: "doc stats --cross",
    top_fields: &["took_ms", "total", "publication", "rows", "cols", "cells"],
    item_key: None,
    item_fields: &[],
    computed_fields: &[],
};

pub const DOC_STATS_COMPARE_SPEC: FieldSpec = FieldSpec {
    command: "doc stats --vs",
    top_fields: &["queries", "results"],
    item_key: Some("results"),
    item_fields: &["took_ms", "total", "publication", "facets"],
    computed_fields: &[],
};

/// 两个维度的交叉统计：`/facets/cross`
pub fn run_doc_cross(
    client: &Client,
    query: &str,
    cross: &str,
    publication: Option<&str>,
    limit: usize,
    opts: &OutputOptions,
) -> Result<String> {
    if opts.list_fields {
        return Ok(DOC_STATS_CROSS_SPEC.format_list());
    }
    let dims = map_facet_dims(cross)?;
    let dims: Vec<&str> = dims.split(',').collect();
    let [rows, cols] = dims[..] else {
        return Err(LithError::Usage(
            "--cross 要给两个不同的维度，如 --cross prov,year".into(),
        ));
    };
    let mut params = vec![
        ("q", query.trim().to_string()),
        ("rows", rows.to_string()),
        ("cols", cols.to_string()),
        ("limit", limit.clamp(1, 200).to_string()),
    ];
    if let Some(p) = publication {
        params.push(("publication", p.to_string()));
    }
    let val = client.get_json("/facets/cross", &params)?;
    emit(&val, &DOC_STATS_CROSS_SPEC, opts, render_cross, None)
}

/// 两个检索式的分布对比：各发一次 `/facets`，按维度并排
pub fn run_doc_compare(
    client: &Client,
    queries: [&str; 2],
    by: Option<&str>,
    publication: Option<&str>,
    limit: usize,
    opts: &OutputOptions,
) -> Result<String> {
    if opts.list_fields {
        return Ok(DOC_STATS_COMPARE_SPEC.format_list());
    }
    let mode = by
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("year,level,doctype,c1");
    if ["cites", "citations", "courts"]
        .iter()
        .any(|m| mode.eq_ignore_ascii_case(m))
    {
        return Err(LithError::Usage(
            "--vs 只对比分布（--by 年份、地区、案由等维度），不对比高频法条和法院".into(),
        ));
    }
    let dims = map_facet_dims(mode)?;
    let mut results = Vec::with_capacity(2);
    for q in queries {
        let mut params = vec![("q", q.trim().to_string()), ("dims", dims.clone())];
        if let Some(p) = publication {
            params.push(("publication", p.to_string()));
        }
        results.push(client.get_json("/facets", &params)?);
    }
    let val = serde_json::json!({ "queries": queries, "results": results });
    emit(
        &val,
        &DOC_STATS_COMPARE_SPEC,
        opts,
        |v| render_compare(v, limit),
        None,
    )
}

/// 篇数占比，保留一位小数
fn pct(n: u64, total: u64) -> String {
    if total == 0 {
        return "—".into();
    }
    format!("{:.1}%", n as f64 * 100.0 / total as f64)
}

fn axis_values(v: &Value) -> Vec<(String, u64)> {
    v["values"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .map(|x| {
            let name = str_or(x, "name", "");
            let name = if name == "未知" {
                "不详".to_string()
            } else {
                name.replace('|', " ")
            };
            (name, x["count"].as_u64().unwrap_or(0))
        })
        .collect()
}

fn render_cross(v: &Value) -> View {
    let mut view = View::new();
    let total = v["total"].as_u64().unwrap_or(0);
    let (rdim, cdim) = (str_or(&v["rows"], "dim", ""), str_or(&v["cols"], "dim", ""));
    view.title(
        format!("{} × {}", facet_dim_name(rdim), facet_dim_name(cdim)),
        None,
    );
    let mut meta = vec![format!("共 {} 篇文书", fmt_n(total))];
    if let Some(w) = v["publication"]["withheld"].as_u64().filter(|n| *n > 0) {
        meta.push(format!("其中正文未公开 {} 篇", fmt_n(w)));
    }
    meta.push(fmt_ms(v["took_ms"].as_f64().unwrap_or(0.0)));
    view.meta(meta);
    let rows = axis_values(&v["rows"]);
    let cols = axis_values(&v["cols"]);
    let mut head = vec![facet_dim_name(rdim).to_string(), "合计".into()];
    head.extend(cols.iter().map(|(n, _)| n.clone()));
    let mut align = vec![Align::Left];
    align.extend(std::iter::repeat_n(Align::Right, cols.len() + 1));
    let num = |n: u64| Rich::from(fmt_n(n));
    let mut table_rows = Vec::with_capacity(rows.len() + 1);
    let mut all = vec![Rich::styled("全部", Style::Dim), num(total)];
    all.extend(cols.iter().map(|(_, n)| num(*n)));
    table_rows.push(all);
    let cells = v["cells"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    for ((name, n), row) in rows.iter().zip(cells) {
        let mut r = vec![Rich::from(name.clone()), num(*n)];
        r.extend(
            row.as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[])
                .iter()
                .map(|c| num(c.as_u64().unwrap_or(0))),
        );
        table_rows.push(r);
    }
    view.push(Block::Table(Table {
        head,
        align,
        rows: table_rows,
    }));
    let size = |a: &Value| a["size"].as_u64().unwrap_or(0);
    let mut notes = Vec::new();
    if rows.len() < size(&v["rows"]) as usize || cols.len() < size(&v["cols"]) as usize {
        notes.push(format!(
            "行列出篇数最多的 {} 项（共 {} 项），列列出 {} 项（共 {} 项）；用 -n 调整。",
            rows.len(),
            fmt_n(size(&v["rows"])),
            cols.len(),
            fmt_n(size(&v["cols"]))
        ));
    }
    let dims = [rdim, cdim];
    let mut overlap = Vec::new();
    if dims.iter().any(|d| d.starts_with("f_c")) {
        overlap.push("一篇文书可能有几个案由");
    }
    if dims.contains(&"f_level") {
        overlap.push("专门法院同时计入实际层级和“专门”");
    }
    if !overlap.is_empty() {
        notes.push(format!(
            "{}，所以各格相加可能大于合计。",
            overlap.join("，")
        ));
    }
    if !notes.is_empty() {
        view.note(Rich::styled(notes.join(""), Style::Dim));
    }
    view
}

fn render_compare(v: &Value, top_n: usize) -> View {
    let mut view = View::new();
    let queries: Vec<&str> = v["queries"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .map(|q| q.as_str().unwrap_or(""))
        .collect();
    let results = v["results"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let show_q = |q: &str| {
        if q.trim().is_empty() {
            "全部文书".to_string()
        } else {
            q.to_string()
        }
    };
    view.title("分布对比", None);
    let totals: Vec<u64> = results
        .iter()
        .map(|r| r["total"].as_u64().unwrap_or(0))
        .collect();
    view.push(Block::Fields(
        queries
            .iter()
            .zip(&totals)
            .enumerate()
            .map(|(i, (q, n))| {
                (
                    if i == 0 { "检索一" } else { "检索二" }.to_string(),
                    Rich::from(format!("{}（{} 篇）", show_q(q), fmt_n(*n))),
                )
            })
            .collect(),
    ));
    let (Some(a), Some(b)) = (results.first(), results.get(1)) else {
        return view;
    };
    let facets = |r: &Value| r["facets"].as_array().cloned().unwrap_or_default();
    let (fa, fb) = (facets(a), facets(b));
    for f in &fa {
        let dim = str_or(f, "dim", "");
        let other = fb
            .iter()
            .find(|x| str_or(x, "dim", "") == dim)
            .cloned()
            .unwrap_or(Value::Null);
        let (va, vb) = (axis_values(f), axis_values(&other));
        let mut names: Vec<String> = va.iter().chain(&vb).map(|(n, _)| n.clone()).collect();
        names.sort();
        names.dedup();
        let get = |vals: &[(String, u64)], n: &str| {
            vals.iter().find(|(x, _)| x == n).map_or(0, |(_, c)| *c)
        };
        let share = |c: u64, t: u64| if t == 0 { 0.0 } else { c as f64 / t as f64 };
        let time = dim == "f_year" || dim == "f_month";
        if !time {
            // 两边占比之和从大到小，取前 top_n 项
            names.sort_by(|x, y| {
                let s = |n: &str| share(get(&va, n), totals[0]) + share(get(&vb, n), totals[1]);
                s(y).total_cmp(&s(x)).then(x.cmp(y))
            });
        }
        let n_items = names.len();
        if !time {
            names.truncate(top_n.max(1));
        }
        let rows = names
            .iter()
            .map(|n| {
                let (ca, cb) = (get(&va, n), get(&vb, n));
                vec![
                    Rich::from(n.clone()),
                    Rich::from(fmt_n(ca)),
                    Rich::styled(pct(ca, totals[0]), Style::Dim),
                    Rich::from(fmt_n(cb)),
                    Rich::styled(pct(cb, totals[1]), Style::Dim),
                ]
            })
            .collect();
        view.heading(
            facet_dim_name(dim),
            Some(format!("{} 项", fmt_n(n_items as u64))),
        );
        view.push(Block::Table(Table {
            head: vec![
                String::new(),
                "检索一".into(),
                "占比".into(),
                "检索二".into(),
                "占比".into(),
            ],
            align: vec![
                Align::Left,
                Align::Right,
                Align::Right,
                Align::Right,
                Align::Right,
            ],
            rows,
        }));
        if names.len() < n_items {
            view.note(Rich::styled(
                format!(
                    "按两边占比之和列出前 {} 项，其余 {} 项未列出。",
                    names.len(),
                    fmt_n((n_items - names.len()) as u64)
                ),
                Style::Dim,
            ));
        }
    }
    view
}

pub fn map_facet_dims(raw: &str) -> Result<String> {
    if raw.eq_ignore_ascii_case("all") {
        return Ok(
            "f_year,f_prov,f_city,f_county,f_level,f_type,f_proc,f_doctype,f_c1,f_c2,f_c3,f_c4"
                .into(),
        );
    }
    let mut out = Vec::new();
    for part in raw.split([',', '，']) {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let mapped = match p.to_ascii_lowercase().as_str() {
            "year" | "f_year" | "年份" => "f_year",
            "month" | "f_month" | "月份" => "f_month",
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
                    "未知统计维度“{p}”；可用维度：year,month,level,prov,city,county,type,proc,doctype,c1,c2,c3,c4,all，或榜单 cites / courts"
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

// ---------- 文字排版 ----------

/// 文书检索结果
fn render_doc_search(v: &Value, next: Option<&str>) -> View {
    let mut view = View::new();
    let total = v["total"].as_u64().unwrap_or(0);
    let offset = v["offset"].as_u64().unwrap_or(0) as usize;
    view.title(format!("共 {} 篇文书", fmt_n(total)), None);
    let mut meta = vec![sort_label(str_or(v, "sort", "relevance"))];
    if v.get("grouping").is_some_and(|g| !g.is_null()) {
        meta.push("同一批案件合并显示".into());
    }
    if let Some(w) = v["publication"]["withheld"].as_u64().filter(|n| *n > 0) {
        meta.push(format!("其中正文未公开 {} 篇", fmt_n(w)));
    }
    meta.push(fmt_ms(v["took_ms"].as_f64().unwrap_or(0.0)));
    view.meta(meta);
    for n in v["notes"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
        if let Some(msg) = opt_str(n, "msg") {
            view.note(Rich::styled(format!("提示：{msg}"), Style::Warn));
        }
    }
    let hits = v["hits"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if hits.is_empty() {
        view.note("没有命中的文书。");
        return view;
    }
    let groups = v["groups"].as_array();
    let items = hits
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let mut hit = doc_hit(h, offset + i + 1);
            if let Some(g) = groups.and_then(|g| g.get(i)) {
                let size = g["size"].as_u64().unwrap_or(1);
                if size > 1 {
                    let ids: Vec<String> = g["members"]
                        .as_array()
                        .map(Vec::as_slice)
                        .unwrap_or(&[])
                        .iter()
                        .take(3)
                        .map(|m| format!("{}/{}", str_or(m, "pkg", ""), rid_of(&m["rid"])))
                        .collect();
                    let mut s = format!("同一批案件另有 {} 篇", size - 1);
                    if !ids.is_empty() {
                        s.push_str(&format!("：{}", ids.join("、")));
                        if size - 1 > ids.len() as u64 {
                            s.push_str(" 等");
                        }
                    }
                    let parties: Vec<&str> = g["shared_parties"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
                        .unwrap_or_default();
                    if !parties.is_empty() {
                        s.push_str(&format!("（共同当事人 {}）", parties.join("、")));
                    }
                    hit.extra.push(s);
                }
            }
            hit
        })
        .collect();
    view.push(Block::Hits(items));
    if let Some(n) = next {
        view.next(vec![("下一页".into(), n.to_string())]);
    }
    view
}

/// 权威案例检索结果
fn render_case_search(v: &Value, terms: &[String]) -> View {
    let mut view = View::new();
    let total = v["total"].as_u64().unwrap_or(0);
    view.title(format!("共 {} 篇权威案例", fmt_n(total)), None);
    view.meta([fmt_ms(v["took_ms"].as_f64().unwrap_or(0.0))]);
    if let Some(ig) = v["ignored_filters"].as_array().filter(|a| !a.is_empty()) {
        let names: Vec<&str> = ig.iter().filter_map(|x| x.as_str()).collect();
        view.note(Rich::styled(
            format!("案例库只按词语检索，已忽略这些条件：{}", names.join("、")),
            Style::Warn,
        ));
    }
    if let Some(counts) = v["category_counts"].as_object().filter(|o| !o.is_empty()) {
        let rows = counts
            .iter()
            .map(|(k, n)| DistRow {
                label: k.clone(),
                count: n.as_u64().unwrap_or(0),
            })
            .filter(|r| r.count > 0)
            .collect();
        view.heading("各类案例命中数", None);
        view.push(Block::Dist { rows, total: None });
    }
    let hits = v["hits"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if hits.is_empty() {
        if v["category_counts"].is_null() {
            view.note("没有命中的案例。");
        }
        return view;
    }
    view.push(Block::Hits(
        hits.iter()
            .enumerate()
            .map(|(i, h)| case_hit(h, i + 1, terms))
            .collect(),
    ));
    view
}

/// 按案号、文书编号查到的文书
fn render_lookup(v: &Value) -> View {
    let mut view = View::new();
    let total = v["total"].as_u64().unwrap_or(0);
    view.title(format!("找到 {} 篇文书", fmt_n(total)), None);
    if let Some(note) = opt_str(v, "note") {
        view.note(Rich::styled(note.to_string(), Style::Dim));
    }
    let matches = v["matches"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let hits: Vec<Hit> = matches
        .iter()
        .enumerate()
        .map(|(i, m)| doc_hit(m, i + 1))
        .collect();
    if let Some(first) = hits.first().and_then(|h| h.id.clone()) {
        view.push(Block::Hits(hits));
        view.next(vec![("打开".into(), format!("lith doc show {first}"))]);
    }
    view
}

/// 把一段文书正文切成段落；首部开头的法院、文书名称、案号居中，尾部的署名与日期靠右
fn section_paras(field: &str, text: &str) -> Vec<Para> {
    let mut out = Vec::new();
    let mut heading_zone = field == "head";
    for (i, line) in text
        .split('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .enumerate()
    {
        let w = str_width(line);
        let kind = if heading_zone && i < 4 && w <= 40 && !line.contains(['：', ':']) {
            ParaKind::Center
        } else {
            heading_zone = false;
            if field == "s_tail" && w <= 32 {
                ParaKind::Right
            } else {
                ParaKind::Indent
            }
        };
        out.push(Para::new(line.to_string(), kind));
    }
    out
}

fn plain_paras(text: &str) -> Vec<Para> {
    section_paras("", text)
}

/// 文书引用的法条（去重后），每条注明适用的版本
fn cite_table(cites: &[Value], max: usize) -> Table {
    let rows = cites
        .iter()
        .take(max)
        .map(|c| {
            let label = str_or(c, "label", "");
            let version = match (opt_str(c, "version_id"), opt_str(c, "effective")) {
                (None, _) => Rich::styled("未能确定版本", Style::Dim),
                (Some(_), Some(eff)) => {
                    let mut r = Rich::from(format!("{eff} 施行的版本"));
                    if c["inferred_previous"].as_bool() == Some(true) {
                        r.push("（推定为修正前的文本）", Style::Warn);
                    }
                    r
                }
                (Some(vid), None) => Rich::styled(vid.to_string(), Style::Dim),
            };
            vec![Rich::from(label.to_string()), version]
        })
        .collect();
    Table {
        head: vec!["法条".into(), "适用的版本".into()],
        align: vec![],
        rows,
    }
}

/// 打开一篇裁判文书
fn render_judgment(v: &Value, show_cites: bool, show_repairs: bool) -> View {
    let mut view = View::new();
    let id = format!("{}/{}", str_or(v, "pkg", ""), rid_of(&v["rid"]));
    let withheld = v["body_withheld"].as_bool() == Some(true);
    view.title(
        doc_title(v),
        withheld.then(|| Tag::new("正文未公开", Style::Warn)),
    );
    view.meta(
        ["case_no", "court", "judge_date"]
            .iter()
            .filter_map(|k| known(v, k).map(String::from)),
    );
    let mut m2: Vec<String> = ["cause", "procedure", "doc_type"]
        .iter()
        .filter_map(|k| known(v, k).map(String::from))
        .collect();
    let total_chars = v["total_chars"].as_u64().unwrap_or(0);
    m2.push(format!("全文 {} 字", fmt_n(total_chars)));
    m2.push(id.clone());
    view.meta(m2);
    if withheld {
        view.note("这篇文书的正文未公开，只有标题和基本信息。");
    }
    let cites = v["dedup_cites"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    if show_cites || show_repairs {
        if show_cites {
            view.heading(
                "引用法条",
                Some(format!("{} 条，按裁判日期对应当时的版本", cites.len())),
            );
            if cites.is_empty() {
                view.note("没有识别出法条引用。");
            } else {
                view.push(Block::Table(cite_table(cites, usize::MAX)));
            }
        }
        if show_repairs {
            let repairs = v["repairs"].as_array().map(Vec::as_slice).unwrap_or(&[]);
            view.heading("正文修复记录", Some(format!("{} 处", repairs.len())));
            if repairs.is_empty() {
                view.note("没有修复记录。");
            } else {
                let rows = repairs
                    .iter()
                    .map(|r| {
                        vec![
                            Rich::styled(
                                format!(
                                    "{}–{}",
                                    r["start"].as_u64().unwrap_or(0),
                                    r["end"].as_u64().unwrap_or(0)
                                ),
                                Style::Dim,
                            ),
                            Rich::from(str_or(r, "text", "").to_string()),
                            Rich::styled(opt_str(r, "basis").unwrap_or("").to_string(), Style::Dim),
                        ]
                    })
                    .collect();
                view.push(Block::Table(Table {
                    head: vec!["位置（字）".into(), "修复后的文字".into(), "依据".into()],
                    align: vec![],
                    rows,
                }));
            }
        }
        return view;
    }

    let mode = str_or(v, "mode", "full");
    match mode {
        "full" => {
            let text = str_or(v, "text", "");
            let mut spans: Vec<&Value> = v["section_spans"]
                .as_array()
                .map(|a| a.iter().collect())
                .unwrap_or_default();
            spans.sort_by_key(|s| s["start"].as_u64().unwrap_or(0));
            let mut pos = 0usize;
            for sp in spans {
                let s = sp["start"].as_u64().unwrap_or(0) as usize;
                let e = sp["end"].as_u64().unwrap_or(0) as usize;
                if s > pos {
                    let gap = slice_chars(text, pos, s);
                    let paras = plain_paras(&gap);
                    if !paras.is_empty() {
                        view.push(Block::Body(paras));
                    }
                }
                let field = str_or(sp, "field", "");
                if field != "head" && field != "s_tail" {
                    view.heading(str_or(sp, "name", field), None);
                }
                view.push(Block::Body(section_paras(
                    field,
                    &slice_chars(text, s.max(pos), e),
                )));
                pos = pos.max(e);
            }
            let rest = slice_chars(text, pos, char_len(text));
            let paras = plain_paras(&rest);
            if !paras.is_empty() {
                view.push(Block::Body(paras));
            }
        }
        "brief" | "sec" => {
            let secs = v["selected_sections"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            if secs.is_empty() {
                if mode == "brief" {
                    view.note(Rich::styled(
                        "这篇文书没有识别出分段，以下是正文开头。",
                        Style::Dim,
                    ));
                }
                view.push(Block::Body(plain_paras(str_or(v, "selected_text", ""))));
            }
            for sec in secs {
                let field = str_or(sec, "field", "");
                view.heading(
                    str_or(sec, "name", field),
                    Some(format!("{} 字", fmt_n(sec["chars"].as_u64().unwrap_or(0)))),
                );
                view.push(Block::Body(section_paras(field, str_or(sec, "text", ""))));
            }
        }
        _ => {
            if let Some([a, b]) = v["slice_range"].as_array().map(|r| {
                [
                    r.first().and_then(|x| x.as_u64()).unwrap_or(0),
                    r.get(1).and_then(|x| x.as_u64()).unwrap_or(0),
                ]
            }) {
                let unit = if mode == "para" { "段" } else { "字" };
                view.note(Rich::styled(
                    format!("第 {}–{} {unit}", fmt_n(a), fmt_n(b)),
                    Style::Dim,
                ));
            }
            view.push(Block::Body(plain_paras(str_or(v, "selected_text", ""))));
        }
    }

    if matches!(mode, "brief" | "full") && !cites.is_empty() {
        let max = if mode == "brief" { 12 } else { usize::MAX };
        view.heading("引用法条", Some(format!("{} 条", cites.len())));
        view.push(Block::Table(cite_table(cites, max)));
        if cites.len() > max {
            view.note(Rich::styled(
                format!("另有 {} 条，加 --cites 查看全部", cites.len() - max),
                Style::Dim,
            ));
        }
    }

    let mut next: Vec<(String, String)> = Vec::new();
    match mode {
        "brief" => {
            next.push(("全文".into(), format!("lith doc show {id} --full")));
            next.push((
                "只读某一段".into(),
                format!("lith doc show {id} --sec 查明"),
            ));
            next.push((
                "引用法条与版本".into(),
                format!("lith doc show {id} --cites"),
            ));
        }
        "para" | "chars" => {
            if let Some(n) = opt_str(v, "next_cmd") {
                next.push(("接着读".into(), n.to_string()));
            }
        }
        _ => {}
    }
    next.push(("相关文书".into(), format!("lith doc related {id}")));
    if let Some(url) = opt_str(v, "web_url") {
        next.push(("网页".into(), url.to_string()));
    }
    view.next(next);
    view
}

/// 打开一篇权威案例
fn render_case_detail(v: &Value) -> View {
    let mut view = View::new();
    let s = &v["summary"];
    let cid = str_or(s, "case_id", "");
    view.title(
        str_or(s, "title", "（无标题）"),
        opt_str(s, "category").map(|c| Tag::new(c, Style::Accent)),
    );
    let mut meta: Vec<String> = Vec::new();
    if let Some(c) = known(s, "court") {
        meta.push(c.to_string());
    }
    if let Some(d) = opt_str(s, "judge_date") {
        meta.push(format!("{d} 裁判"));
    }
    if let Some(d) = opt_str(s, "published") {
        meta.push(format!("{d} 发布"));
    }
    view.meta(meta);
    let nos: Vec<&str> = s["case_numbers"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    let mut m2: Vec<String> = Vec::new();
    if !nos.is_empty() {
        m2.push(nos.join("、"));
    }
    m2.push(format!("case/{cid}"));
    view.meta(m2);

    if let Some(h) = opt_str(v, "holding") {
        view.heading("裁判要旨", None);
        view.push(Block::Body(plain_paras(h)));
    }
    let body = str_or(v, "selected_text", "");
    if !body.trim().is_empty() {
        view.heading(
            "正文",
            Some(format!(
                "{} 字",
                fmt_n(v["total_chars"].as_u64().unwrap_or(0))
            )),
        );
        view.push(Block::Body(plain_paras(body)));
    }
    let refs: Vec<String> = v["references"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter_map(|r| {
            r.as_str().map(String::from).or_else(|| {
                ["text", "title", "label"]
                    .iter()
                    .find_map(|k| opt_str(r, k).map(String::from))
            })
        })
        .collect();
    if !refs.is_empty() {
        view.heading("关联索引", None);
        view.push(Block::Body(
            refs.into_iter()
                .map(|r| Para::new(r, ParaKind::Flush))
                .collect(),
        ));
    }
    let js = v["judgments"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if !js.is_empty() {
        view.heading("对应的裁判文书", None);
        view.push(Block::Hits(
            js.iter()
                .enumerate()
                .map(|(i, j)| {
                    let mut h = doc_hit(j, i + 1);
                    if let Some(b) = opt_str(j, "basis") {
                        h.extra.push(format!("对应依据：{b}"));
                    }
                    h
                })
                .collect(),
        ));
    }
    // 登记信息放在正文之后：案例库的详情里已有案由、法院、日期等，没有时才用摘要里的字段
    let mut fields: Vec<(String, Rich)> = v["details"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter_map(|d| {
            Some((
                opt_str(d, "label")?.to_string(),
                Rich::from(one_line(opt_str(d, "value")?)),
            ))
        })
        .collect();
    if fields.is_empty() {
        if let Some(c) = known(s, "cause") {
            fields.push(("案由".into(), Rich::from(c.to_string())));
        }
        if let Some(p) = known(v, "procedure") {
            fields.push(("审理程序".into(), Rich::from(p.to_string())));
        }
    }
    if let Some(k) = opt_str(v, "kind_note") {
        fields.push(("收录说明".into(), Rich::from(k.to_string())));
    }
    if !fields.is_empty() {
        view.heading("登记信息", None);
        view.push(Block::Fields(fields));
    }
    let mut next = Vec::new();
    if let Some(n) = opt_str(v, "next_cmd") {
        next.push(("接着读".into(), n.to_string()));
    }
    if let Some(url) = opt_str(v, "web_url") {
        next.push(("网页".into(), url.to_string()));
    }
    view.next(next);
    view
}

/// 相关文书（同案的原审、再审、执行等）
fn render_related(v: &Value) -> View {
    let mut view = View::new();
    let hits = v["hits"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    view.title(format!("相关文书 {} 篇", hits.len()), None);
    view.meta([format!("源文书 {}", str_or(v, "source", ""))]);
    if hits.is_empty() {
        view.note("没有找到相关文书。");
        return view;
    }
    view.push(Block::Hits(
        hits.iter()
            .enumerate()
            .map(|(i, h)| {
                let mut hit = doc_hit(h, i + 1);
                hit.body = opt_str(h, "reason").map(|r| Rich::from(r.to_string()));
                hit
            })
            .collect(),
    ));
    view
}

/// 类案检索结果
fn render_similar(v: &Value) -> View {
    let mut view = View::new();
    let hits = v["hits"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    view.title(format!("类案 {} 篇", hits.len()), None);
    let mut meta: Vec<String> = Vec::new();
    let causes: Vec<&str> = v["causes"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    if !causes.is_empty() {
        meta.push(format!("推定案由 {}", causes.join("、")));
    }
    if let (Some(c), Some(t)) = (v["covered_packages"].as_u64(), v["total_packages"].as_u64())
        && c < t
    {
        meta.push(format!("只检索了 {c} / {t} 个年份"));
    }
    if let Some(ms) = v["took_ms"].as_f64() {
        meta.push(fmt_ms(ms));
    }
    view.meta(meta);
    if hits.is_empty() {
        view.note("没有找到相似的案件。");
        return view;
    }
    view.push(Block::Hits(
        hits.iter()
            .enumerate()
            .map(|(i, h)| {
                let cid = opt_str(h, "case_id");
                let id = match cid {
                    Some(c) => format!("case/{c}"),
                    None => format!("{}/{}", str_or(h, "pkg", ""), rid_of(&h["rid"])),
                };
                let meta = ["court", "date", "cause"]
                    .iter()
                    .filter_map(|k| known(h, k).map(String::from))
                    .collect();
                Hit {
                    n: i + 1,
                    title: doc_title(h),
                    tag: cid.map(|_| Tag::new("权威案例", Style::Accent)),
                    id: Some(id),
                    meta,
                    body: opt_str(h, "excerpt").map(|e| Rich::from(clip(&one_line(e), 100))),
                    extra: opt_str(h, "reason")
                        .map(|r| vec![r.to_string()])
                        .unwrap_or_default(),
                }
            })
            .collect(),
    ));
    view
}

/// 检索结果的分布统计
pub fn render_facets(v: &Value, top_n: usize, title: Option<String>) -> View {
    let mut view = View::new();
    let total = v["total"].as_u64().unwrap_or(0);
    view.title(
        title.unwrap_or_else(|| format!("共 {} 篇文书", fmt_n(total))),
        None,
    );
    let mut meta = Vec::new();
    if let Some(w) = v["publication"]["withheld"].as_u64().filter(|n| *n > 0) {
        meta.push(format!("其中正文未公开 {} 篇", fmt_n(w)));
    }
    meta.push(fmt_ms(v["took_ms"].as_f64().unwrap_or(0.0)));
    view.meta(meta);
    facet_blocks(&mut view, v, top_n);
    view
}

fn rank_rows(arr: &[Value]) -> Vec<DistRow> {
    arr.iter()
        .map(|item| DistRow {
            label: format_article_cn(
                str_or(item, "law_key", ""),
                item["art"].as_u64().unwrap_or(0) as u32,
                item["suf"].as_u64().unwrap_or(0) as u32,
            ),
            count: item["count"].as_u64().unwrap_or(0),
        })
        .collect()
}

/// 高频法条
fn render_cites_rank(v: &Value) -> View {
    let mut view = View::new();
    let total = v["total"].as_u64().unwrap_or(0);
    view.title("高频法条", None);
    view.meta([
        format!("统计范围：命中的 {} 篇文书", fmt_n(total)),
        fmt_ms(v["took_ms"].as_f64().unwrap_or(0.0)),
    ]);
    let applied = v["applied"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let other = v["other"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    view.heading("法院适用", Some("作为本院裁判依据引用".into()));
    view.push(Block::Dist {
        rows: rank_rows(applied),
        total: Some(total),
    });
    if !other.is_empty() {
        view.heading("其他引用", Some("当事人主张、原审判决等处提到".into()));
        view.push(Block::Dist {
            rows: rank_rows(other),
            total: Some(total),
        });
    }
    view
}

/// 高频法院
fn render_courts_rank(v: &Value) -> View {
    let mut view = View::new();
    view.title("高频法院", None);
    view.meta([fmt_ms(v["took_ms"].as_f64().unwrap_or(0.0))]);
    let rows = v["courts"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .map(|c| DistRow {
            label: str_or(c, "name", "").to_string(),
            count: c["count"].as_u64().unwrap_or(0),
        })
        .collect();
    view.push(Block::Dist { rows, total: None });
    view
}
