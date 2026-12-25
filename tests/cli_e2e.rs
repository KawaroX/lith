use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

struct MockServer {
    base_url: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MockServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();

        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut buf = [0u8; 16384];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let first_line = req.lines().next().unwrap_or("");
                        let mut parts = first_line.split_whitespace();
                        let method = parts.next().unwrap_or("GET");
                        let target = parts.next().unwrap_or("/");
                        let (status, body) = route_mock(method, target, &req);
                        let body_str = body.to_string();
                        let resp = format!(
                            "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body_str.len(),
                            body_str
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            base_url: format!("http://127.0.0.1:{}", addr.port()),
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// 测试数据取自试用服务的真实响应（`tests/fixtures/`），只替换了律师、审判人员等姓名
fn fx(name: &str) -> Value {
    let p = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}")))
        .unwrap()
}

fn qparam(query: &str, key: &str) -> Option<String> {
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

const MFD_VERSION: &str = "ff808081729d1efe01729d50b5c500bf";

fn route_mock(method: &str, target: &str, raw_req: &str) -> (u16, Value) {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let q = |k: &str| qparam(query, k);

    // 错误状态码（401 的原文是登录网关写给网页用户的，CLI 应换成自己的说明）
    if path == "/api/test/unauth" {
        return (
            401,
            json!({"error": "登录已过期，请刷新页面重新输入访问码。"}),
        );
    }
    if path == "/api/test/notfound" {
        return (404, json!({"error": "目标不存在", "code": "not_found"}));
    }
    if path == "/api/test/ratelimit" {
        return (
            429,
            json!({"error": "请求过于频繁，请稍后再试。", "code": "rate_limited", "retry_after": 12}),
        );
    }

    match (method, path) {
        ("POST", "/oauth/token") => {
            if raw_req.contains("GOOD-12345") {
                (
                    200,
                    json!({"access_token": "lt_c.page01.1999999999.sig", "token_type": "Bearer", "expires_in": 2592000, "expires_at": 1999999999}),
                )
            } else {
                (
                    401,
                    json!({"error": "invalid_grant", "error_description": "访问码不正确。"}),
                )
            }
        }
        // 与 deploy/trial-gate/gate.py 的 auth_whoami 一致
        ("GET", "/api/auth/whoami") => {
            if raw_req
                .to_ascii_lowercase()
                .contains("authorization: bearer")
            {
                (
                    200,
                    json!({"authenticated": true, "mode": "token", "kind": "code", "campus": false, "expires_at": 1999999999,
                        "usage": {"day": "2026-12-10", "docs": 12, "docs_limit": 2000, "searches": 1234, "searches_limit": 2000}}),
                )
            } else {
                (401, json!({"authenticated": false, "error": "未认证"}))
            }
        }
        ("GET", "/api/health") => (200, fx("health.json")),
        // 载入了综合检索包的服务：按 offset、limit 取一页
        ("GET", "/api/search/combined") if q("q").as_deref() == Some("民法典") && q("v").as_deref() == Some("7") => {
            let all = [
                json!({"kind":"law","hit":fx("law_whole.json")["hits"][0],"reason":"名称匹配","same_total":12}),
                json!({"kind":"case","hit":fx("cases_search.json")["hits"][0],"reason":"未出现“民法典”","missing":["民法典"]}),
                json!({"kind":"document","hit":fx("search.json")["hits"][0],"reason":"含全部检索词","same_total":3}),
            ];
            let n = |k: &str| q(k).and_then(|v| v.parse::<usize>().ok()).unwrap();
            let (from, to) = (n("offset").min(3), (n("offset") + n("limit")).min(3));
            (
                200,
                json!({"query": "民法典", "literal": q("literal").as_deref()==Some("true"), "strict": false,
                    "replay": q("replay"), "warnings": [], "interpretation": "“民典”已按“民法典”检索。",
                    "routes": [{"route": {"source": "document"}}, {"route": {"source": "case"}, "total": 1234}],
                    "more": to < 3, "hits": all[from..to]}),
            )
        }
        // 没有载入的：不认得 v=7，另按原来的做法返回全部
        ("GET", "/api/search/combined") if q("q").as_deref() == Some("劳动法") && q("v").is_none() => (
            200,
            json!({"query": "劳动法", "literal": false, "warnings": [], "hits": [
                {"kind":"law","hit":fx("law_whole.json")["hits"][0],"reason":"法规名称完整匹配"},
                {"kind":"case","hit":fx("cases_search.json")["hits"][0],"reason":"裁判要旨"}
            ]}),
        ),
        ("GET", "/api/search") => {
            // 按请求的 offset 回显，便于检查 `lith more`
            let mut v = fx("search.json");
            if let Some(off) = q("offset").and_then(|o| o.parse::<u64>().ok()) {
                v["offset"] = json!(off);
                if let Some(sort) = q("sort") {
                    v["sort"] = json!(sort);
                }
            }
            (200, v)
        }
        ("GET", "/api/cases/search") => (200, fx("cases_search.json")),
        ("GET", "/api/cases/record/2024-08-2-103-008") => (200, fx("case_record.json")),
        ("GET", "/api/lookup") => {
            if q("case_no").as_deref() == Some("multi") {
                let m = fx("lookup.json")["matches"][0].clone();
                let mut a = m.clone();
                let mut b = m;
                a["rid"] = json!(1);
                b["rid"] = json!(2);
                (
                    200,
                    json!({"took_ms": 1.0, "total": 2, "truncated": false, "duplicate_doc_id": false, "note": null, "matches": [a, b]}),
                )
            } else {
                (200, fx("lookup.json"))
            }
        }
        ("GET", "/api/doc/2024/2453205") => (200, fx("doc.json")),
        // 经试用站网关时，rid 是 13 位编码
        ("GET", "/api/doc/2024/k3vq8x2m9tpa4") => {
            let mut d = fx("doc.json");
            d["rid"] = json!("k3vq8x2m9tpa4");
            (200, d)
        }
        ("GET", "/api/doc/2024/2453205/related") => (200, fx("related.json")),
        ("POST", "/api/search/similar") => (200, fx("similar.json")),
        ("GET", "/api/facets") => {
            // 对比用：按检索式给不同的总数
            let mut v = fx("facets.json");
            if q("q").as_deref() == Some("套路贷") {
                v["total"] = json!(200);
            }
            (200, v)
        }
        ("GET", "/api/facets/cross") => (
            200,
            json!({
                "took_ms": 3.0,
                "total": 100,
                "rows": {"dim": q("rows"), "size": 3, "values": [
                    {"id": 19, "name": "广东省", "count": 60},
                    {"id": 10, "name": "河南省", "count": 30}
                ]},
                "cols": {"dim": q("cols"), "size": 2, "values": [
                    {"id": 2020, "name": "2020", "count": 55},
                    {"id": 2021, "name": "2021", "count": 45}
                ]},
                "cells": [[40, 20], [10, 20]]
            }),
        ),
        ("GET", "/api/stats/citations") => (200, fx("stats_citations.json")),
        ("GET", "/api/stats/courts") => (200, fx("stats_courts.json")),
        ("GET", "/api/law/search") => (200, fx("law_search.json")),
        ("GET", "/api/law/documents/search") => (200, fx("law_whole.json")),
        ("GET", "/api/law/filters") => (200, fx("law_filters.json")),
        ("GET", "/api/law/article") => {
            if q("date").as_deref() == Some("2020-12-31") {
                (200, fx("law_article_htf.json"))
            } else if q("law").as_deref() == Some("合同法") {
                (200, fx("law_article_none.json"))
            } else {
                (200, fx("law_article.json"))
            }
        }
        ("GET", "/api/law/resolve") => {
            if q("law").as_deref() == Some("合同法") {
                (200, fx("law_resolve_repealed.json"))
            } else {
                (200, fx("law_resolve_ok.json"))
            }
        }
        // 民法典用真实正文（截取开头）；其他版本统一返回另一部法规的正文，只用于检查流程
        ("GET", "/api/law/document") => {
            if q("version_id").as_deref() == Some(MFD_VERSION) {
                (200, fx("law_document.json"))
            } else {
                (200, fx("law_document_other.json"))
            }
        }
        ("GET", "/api/law/history") => (200, fx("law_history.json")),
        ("GET", "/api/law/cases") => (200, fx("law_cases.json")),
        ("GET", "/api/law/co-citations") => (200, fx("law_cocite.json")),
        ("GET", "/api/law/application-trends") => (200, fx("law_trends.json")),
        _ => (404, json!({"error": format!("mock 404: {method} {path}")})),
    }
}

/// 文字输出（`--plain`）：测试进程的标准输出可能是终端，固定为给程序读的格式
fn run(base: &str, args: &[&str]) -> lith::error::Result<String> {
    let mut full: Vec<String> = vec!["--api-base".into(), base.into(), "--plain".into()];
    full.extend(args.iter().map(|s| s.to_string()));
    lith::cli::run_args(&full)
}

fn section_text(doc: &Value, field: &str) -> String {
    let sp = doc["section_spans"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["field"] == field)
        .unwrap();
    let (s, e) = (
        sp["start"].as_u64().unwrap() as usize,
        sp["end"].as_u64().unwrap() as usize,
    );
    doc["text"]
        .as_str()
        .unwrap()
        .chars()
        .skip(s)
        .take(e - s)
        .collect()
}

#[test]
fn end_to_end_cli_flows_and_projection_and_exit_codes() {
    let srv = MockServer::start();
    let b = &srv.base_url;
    let search = fx("search.json");
    let doc = fx("doc.json");

    let ranked = run(b, &["search", "民法典", "--literal", "--replay", "record", "--json"]).unwrap();
    let ranked:Value=serde_json::from_str(&ranked).unwrap();
    assert_eq!(ranked["literal"],true);
    assert_eq!(ranked["replay"],"record");
    assert_eq!(ranked["hits"][0]["kind"],"law");
    assert!(ranked["hits"][2]["hit"]["web_url"].as_str().unwrap().contains("/doc/"), "{ranked}");
    let text = run(b, &["search", "民法典", "-n", "1"]).unwrap();
    assert!(text.contains("名称匹配") && !text.contains("未出现"), "{text}");
    for part in ["含全部检索词：权威案例 1,234 篇", "“民典”已按“民法典”检索。", "各地的相应规定 12 部", "lith more"] {
        assert!(text.contains(part), "缺 {part}：{text}");
    }
    let text = run(b, &["search", "民法典", "--offset", "1"]).unwrap();
    assert!(text.contains("未出现“民法典”") && text.contains("内容几乎相同的另有 3 篇") && !text.contains("lith more"), "{text}");
    let text = run(b, &["search", "劳动法", "-n", "1"]).unwrap();
    assert!(text.contains("法规名称完整匹配") && !text.contains("裁判要旨"), "{text}");
    assert!(run(b, &["search", "民法典", "--offset", "300"]).is_err());

    // 1. 旧服务兼容：三个小节，数字带千分位，没有装饰符号
    let out = run(b, &["search", "砍头息"]).unwrap();
    let docs_total = lith::view::fmt_n(search["total"].as_u64().unwrap());
    assert!(out.contains("## 法条（共 3 条）"), "{out}");
    assert!(out.contains("## 权威案例（共 10 篇）"), "{out}");
    assert!(
        out.contains(&format!("## 裁判文书（共 {docs_total} 篇）")),
        "{out}"
    );
    assert!(!out.contains("=="), "{out}");

    // 2. 文书检索：列表简写 --json=pkg,rid,case_no 保留 {"total", "hits"}，且不吞位置参数
    let out = run(
        b,
        &[
            "doc",
            "search",
            "--json=pkg,rid,case_no,web_url",
            "本院认为:砍头息",
        ],
    )
    .unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["total"], search["total"]);
    assert_eq!(v["hits"].as_array().unwrap().len(), 3);
    assert_eq!(v["hits"][0]["pkg"], "2024");
    assert_eq!(v["hits"][0]["rid"], 2360314);
    assert!(
        v["hits"][0]["web_url"]
            .as_str()
            .unwrap()
            .ends_with("/doc/2024/2360314")
    );
    assert!(v["hits"][0].get("court").is_none());

    // 文字输出：编号、可直接打开的编号、合并后的摘要
    let text = run(b, &["doc", "search", "本院认为:砍头息"]).unwrap();
    assert!(
        text.starts_with(&format!("# 共 {docs_total} 篇文书")),
        "{text}"
    );
    assert!(
        text.contains("1. 金某与方某民间借贷纠纷二审民事判决书"),
        "{text}"
    );
    assert!(
        text.contains("   2024/2360314 · （2024）京03民终716号"),
        "{text}"
    );

    // 3. --jsonl 与 --raw
    let jsonl = run(
        b,
        &[
            "doc",
            "search",
            "砍头息",
            "--fields",
            "pkg,case_no",
            "--jsonl",
        ],
    )
    .unwrap();
    assert_eq!(jsonl.lines().count(), 3);
    let raw = run(
        b,
        &["doc", "search", "砍头息", "--fields", "case_no", "--raw"],
    )
    .unwrap();
    let expect: Vec<&str> = search["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["case_no"].as_str().unwrap())
        .collect();
    assert_eq!(raw, expect.join("\n"));

    // 4. --list-fields 不发请求（连无效端口也能成功）
    let fields_help = run("http://127.0.0.1:1", &["doc", "search", "--list-fields"]).unwrap();
    assert!(fields_help.contains("case_no"));

    // 5. 未知字段退出码 2 + 可用字段提示
    let err = run(b, &["doc", "search", "砍头息", "--json=caseno"]).unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(err.to_string().contains("case_no"));

    // 6. 权威案例 --type 与 --strict；计数为 0 的类别不列出
    let case_out = run(
        b,
        &["doc", "search", "砍头息", "--type", "权威案例", "--counts"],
    )
    .unwrap();
    assert!(case_out.contains("典型案例 5"), "{case_out}");
    assert!(!case_out.contains("公报案例 0"), "{case_out}");
    let strict_err = run(
        b,
        &[
            "doc",
            "search",
            "本院认为:砍头息",
            "--type",
            "指导性案例",
            "--strict",
        ],
    )
    .unwrap_err();
    assert_eq!(strict_err.exit_code(), 2);

    // 7. doc show：默认（给程序读）只给本院认为和主文——0.1.0 因段名写错漏掉了主文
    let coded = run(
        b,
        &[
            "doc",
            "show",
            "https://lithica.kawaro.space/doc/2024/k3vq8x2m9tpa4",
        ],
    )
    .unwrap();
    assert!(coded.contains("2024/k3vq8x2m9tpa4"), "{coded}");
    assert!(
        coded.contains("`lith doc show 2024/k3vq8x2m9tpa4 --full`"),
        "{coded}"
    );
    let brief = run(b, &["doc", "show", "2024/2453205"]).unwrap();
    assert!(brief.contains("## 本院认为"), "{brief}");
    assert!(brief.contains("## 主文"), "{brief}");
    let holding = section_text(&doc, "s_judg");
    assert!(brief.contains(holding.trim()), "{brief}");
    assert!(brief.contains("## 引用法条"), "{brief}");
    assert!(
        brief.contains("全文：`lith doc show 2024/2453205 --full`"),
        "{brief}"
    );

    // 旧的英文段名仍然可用
    let raw_reason = run(
        b,
        &[
            "doc",
            "show",
            "2024/2453205",
            "--sec",
            "本院认为",
            "--fields",
            "selected_text",
            "--raw",
        ],
    )
    .unwrap();
    assert_eq!(raw_reason, section_text(&doc, "s_reason"));
    let raw_judg = run(
        b,
        &[
            "doc",
            "show",
            "2024/2453205",
            "--sec",
            "s_holding",
            "--fields",
            "selected_text",
            "--raw",
        ],
    )
    .unwrap();
    assert_eq!(raw_judg, holding);

    // 点路径穿透 cites 数组
    let cites_proj = run(
        b,
        &[
            "doc",
            "show",
            "2024/2453205",
            "--fields",
            "case_no,cites.law_key,cites.art",
        ],
    )
    .unwrap();
    let cv: Value = serde_json::from_str(&cites_proj).unwrap();
    assert_eq!(cv["cites"][0], json!({"law_key": "民事诉讼法", "art": 211}));

    // 案号对应多篇文书返回退出码 5，并列出编号
    let amb = run(b, &["doc", "show", "multi"]).unwrap_err();
    assert_eq!(amb.exit_code(), 5);
    assert!(amb.to_string().contains("2024/1"), "{amb}");
    assert!(amb.to_string().contains("2024/2"), "{amb}");

    // 权威案例打开 + 网页 URL 粘贴直开
    let case_detail = run(
        b,
        &["doc", "show", &format!("{b}/doc/case/2024-08-2-103-008")],
    )
    .unwrap();
    assert!(
        case_detail.starts_with("# 张某诉某物流公司等借款合同纠纷案（参考案例）"),
        "{case_detail}"
    );
    assert!(case_detail.contains("## 裁判要旨"), "{case_detail}");
    assert!(case_detail.contains("2015/549012"), "{case_detail}");

    // 字数上限 + 接着读的提示
    let trunc = run(
        b,
        &[
            "doc",
            "show",
            "2024/2453205",
            "--full",
            "--max-chars",
            "200",
        ],
    )
    .unwrap();
    assert!(trunc.contains("（输出较长，只显示了前"), "{trunc}");

    // 8. doc related / similar / stats
    assert!(
        run(b, &["doc", "related", "2024/2453205"])
            .unwrap()
            .contains("2025/2260848")
    );
    assert!(
        run(
            b,
            &["doc", "similar", "--text", "原告借款给被告并预先扣除利息"]
        )
        .unwrap()
        .contains("苏某与李某民间借贷纠纷一审民事判决书")
    );
    let years = run(b, &["doc", "stats", "砍头息", "--by", "year"]).unwrap();
    assert!(years.contains("## 裁判年份"), "{years}");
    assert!(
        years.find("\n2015 ").unwrap() < years.find("\n2020 ").unwrap(),
        "年份应按时间顺序：{years}"
    );
    assert!(years.contains("2020 2,834（24.5%）"), "{years}");
    let cites = run(b, &["doc", "stats", "砍头息", "--by", "cites"]).unwrap();
    assert!(
        cites.contains("最高人民法院关于适用中华人民共和国民事诉讼法的解释第395条 113"),
        "{cites}"
    );
    assert!(
        run(b, &["doc", "stats", "砍头息", "--by", "courts"])
            .unwrap()
            .contains("福建省高级人民法院 39")
    );
    // courts 响应没有 total，简写投影不应强塞 total
    let courts_json = run(b, &["doc", "stats", "--by", "courts", "--json=name,count"]).unwrap();
    let cv2: Value = serde_json::from_str(&courts_json).unwrap();
    assert!(cv2.get("total").is_none());
    assert_eq!(cv2["courts"][0]["name"], "福建省高级人民法院");

    // 9. law show：单条、整部、目录、按编号取块
    let art = run(b, &["law", "show", "刑法", "133之1", "--at", "2012-01-01"]).unwrap();
    assert!(
        art.starts_with("# 中华人民共和国刑法 第一百三十三条之一（已修改）"),
        "{art}"
    );
    let toc = run(b, &["law", "show", "民法典", "--toc"]).unwrap();
    assert!(toc.contains("第一编 总 则"), "{toc}");
    let ldoc = fx("law_document.json");
    let blk = ldoc["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["kind"] == "para")
        .unwrap();
    let blk_out = run(
        b,
        &[
            "law",
            "show",
            "民法典",
            "--blocks",
            blk["id"].as_str().unwrap(),
            "--fields",
            "selected_text",
            "--raw",
        ],
    )
    .unwrap();
    assert_eq!(blk_out, blk["text"].as_str().unwrap());
    let whole = run(b, &["law", "show", "民法典"]).unwrap();
    assert!(whole.contains("## 第一编 总 则"), "{whole}");
    assert!(
        whole.contains("第一条　为了保护民事主体的合法权益"),
        "{whole}"
    );

    // 已废止的法规：不给日期时取废止前最后施行的版本，并说明
    let htf = run(b, &["law", "show", "合同法", "52"]).unwrap();
    assert!(htf.contains("第五十二条"), "{htf}");
    assert!(htf.contains("已于 2021-01-01 废止"), "{htf}");
    let htf_whole = run(b, &["law", "show", "合同法"]).unwrap();
    assert!(htf_whole.contains("已于 2021-01-01 废止"), "{htf_whole}");

    // 10. law history --diff / docs / related / stats
    let diff_out = run(b, &["law", "history", "刑法", "133之1", "--diff"]).unwrap();
    assert!(
        diff_out
            .lines()
            .any(|l| l.starts_with("+ ") && l.contains("危险化学品")),
        "{diff_out}"
    );
    let hist = run(b, &["law", "history", "刑法", "133之1"]).unwrap();
    assert!(hist.contains("这一时期的版本中没有这一条"), "{hist}");
    assert!(hist.contains("施行至 2011-05-01 · 11 个版本）"), "{hist}");
    assert!(hist.contains("现行有效 · 4 个版本文字相同"), "{hist}");
    let ldocs = run(b, &["law", "docs", "民法典", "670"]).unwrap();
    assert!(ldocs.contains("无法确定所引版本"), "{ldocs}");
    assert!(
        ldocs.contains("杨某2、郑某某、某公司民间借贷纠纷二审民事案"),
        "{ldocs}"
    );
    let rel = run(b, &["law", "related", "民法典", "670"]).unwrap();
    assert!(rel.contains("民法典第669条"), "{rel}");
    assert!(rel.contains("提升度"), "{rel}");

    let single_stat = run(b, &["law", "stats", "民法典", "577", "--json"]).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&single_stat).unwrap()["source"],
        "facets"
    );
    let trend_stat = run(
        b,
        &["law", "stats", "民法典", "577", "合同法", "107", "--json"],
    )
    .unwrap();
    let tv: Value = serde_json::from_str(&trend_stat).unwrap();
    assert_eq!(tv["source"], "citation_network");
    assert_eq!(
        tv["series"].as_array().unwrap().len(),
        fx("law_trends.json")["network"]["series"]
            .as_array()
            .unwrap()
            .len()
    );
    let trend_text = run(b, &["law", "stats", "民法典", "577", "合同法", "107"]).unwrap();
    assert!(trend_text.contains("| 年份 |"), "{trend_text}");

    // 11. 退出码 3 / 4 / 6 / 7；401 用客户端自己的说明
    let unauth = run(b, &["api", "GET", "/test/unauth"]).unwrap_err();
    assert_eq!(unauth.exit_code(), 3);
    assert!(unauth.to_string().contains("lith auth login"), "{unauth}");
    assert!(!unauth.to_string().contains("刷新页面"), "{unauth}");
    assert_eq!(
        run(b, &["api", "GET", "/test/notfound"])
            .unwrap_err()
            .exit_code(),
        4
    );
    assert_eq!(
        run(b, &["api", "GET", "/test/ratelimit"])
            .unwrap_err()
            .exit_code(),
        6
    );
    assert_eq!(
        run("http://127.0.0.1:1", &["api", "GET", "/health"])
            .unwrap_err()
            .exit_code(),
        7
    );
}

#[test]
fn binary_auth_code_login_permissions_and_exit_codes() {
    let srv = MockServer::start();
    let other = MockServer::start();
    let cfg_dir = std::env::temp_dir().join(format!("lith-e2e-cfg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cfg_dir);
    let bin = env!("CARGO_BIN_EXE_lith");

    let run_bin = |base: &str, args: &[&str]| {
        std::process::Command::new(bin)
            .env("LITH_CONFIG_DIR", &cfg_dir)
            .env("LITH_API_BASE", base)
            .env_remove("LITH_TOKEN")
            .args(args)
            .output()
            .unwrap()
    };
    let b = srv.base_url.as_str();

    // 未登录：401 的说明由客户端生成
    let anon = run_bin(b, &["auth", "status"]);
    assert_eq!(anon.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&anon.stderr).contains("需要登录"));

    // 错误访问码返回退出码 3
    let bad = run_bin(b, &["auth", "login", "--code", "BAD-00000"]);
    assert_eq!(bad.status.code(), Some(3));

    // 正确访问码登录成功并写入 0600 凭证
    let ok = run_bin(b, &["auth", "login", "--code", "GOOD-12345", "--json"]);
    assert_eq!(ok.status.code(), Some(0));
    let v: Value = serde_json::from_slice(&ok.stdout).unwrap();
    assert_eq!(v["logged_in"], true);

    let cred_file = cfg_dir.join("credentials.json");
    assert!(cred_file.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&cred_file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    // auth status
    let st = run_bin(b, &["auth", "status", "--json=authenticated,mode"]);
    assert_eq!(st.status.code(), Some(0));
    let sv: Value = serde_json::from_slice(&st.stdout).unwrap();
    assert_eq!(sv["authenticated"], true);
    assert_eq!(sv["mode"], "token");
    let st_text = String::from_utf8_lossy(&run_bin(b, &["auth", "status"]).stdout).to_string();
    assert!(st_text.contains("身份：已登录"), "{st_text}");
    assert!(st_text.contains("裁判文书 101,994,272 篇"), "{st_text}");
    assert!(
        st_text
            .contains("今日用量：全文 12 / 2,000 篇 · 检索 1,234 / 2,000 次（北京时间 0 点清零）"),
        "{st_text}"
    );
    assert!(st_text.contains("权威案例 29,038 篇"), "{st_text}");

    // 保存的令牌只发给签发它的服务
    let elsewhere = run_bin(&other.base_url, &["auth", "status"]);
    assert_eq!(elsewhere.status.code(), Some(3));

    // 退出码 5（歧义）
    let amb = run_bin(b, &["doc", "show", "multi"]);
    assert_eq!(amb.status.code(), Some(5));

    // auth logout 清除凭证
    let lo = run_bin(b, &["auth", "logout"]);
    assert_eq!(lo.status.code(), Some(0));
    assert!(!cred_file.exists());

    let _ = std::fs::remove_dir_all(&cfg_dir);
}

#[test]
fn binary_numbered_results_and_more() {
    let srv = MockServer::start();
    let cache = std::env::temp_dir().join(format!("lith-e2e-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache);
    let bin = env!("CARGO_BIN_EXE_lith");
    let run_bin = |args: &[&str]| {
        let out = std::process::Command::new(bin)
            .env("LITH_CACHE_DIR", &cache)
            .env("LITH_API_BASE", &srv.base_url)
            .env_remove("LITH_TOKEN")
            .env_remove("LITH_NO_HISTORY")
            .args(args)
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).to_string(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    };

    // 还没有检索过
    let (code, _, err) = run_bin(&["doc", "show", "1"]);
    assert_eq!(code, Some(4), "{err}");
    assert!(err.contains("还没有可以按编号打开的结果"), "{err}");

    let (code, out, _) = run_bin(&["doc", "search", "砍头息", "--sort", "date_desc", "-n", "3"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("3. "), "{out}");

    // 第 3 条是 2024/2453205；打开时说明来源，其余选项照传
    let (code, out, err) = run_bin(&["doc", "show", "3", "--cites"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.starts_with("（上一次 `lith doc search 砍头息 --sort date_desc -n 3` 的第 3 条："),
        "{out}"
    );
    assert!(out.contains("引用法条"), "{out}");

    // 打开单篇不覆盖检索记录；超出范围给出说明
    let (code, _, err) = run_bin(&["doc", "show", "7"]);
    assert_eq!(code, Some(4));
    assert!(err.contains("列出的是第 1–3 条，没有第 7 条"), "{err}");

    // 一次最多 10 条
    let (code, _, err) = run_bin(&["doc", "show", "1-11"]);
    assert_eq!(code, Some(2), "{err}");

    // lith more：同样的检索式和选项，offset 往后移
    let (code, out, err) = run_bin(&["more", "--json=offset,sort"]);
    assert_eq!(code, Some(0), "{err}");
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["offset"], 3);
    assert_eq!(v["sort"], "date_desc");

    // 关闭记录
    let out = std::process::Command::new(bin)
        .env("LITH_CACHE_DIR", &cache)
        .env("LITH_API_BASE", &srv.base_url)
        .env("LITH_NO_HISTORY", "1")
        .args(["doc", "show", "1"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));

    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn stats_cross_compare_and_random_sampling() {
    let srv = MockServer::start();
    let cache = std::env::temp_dir().join(format!("lith-e2e-stats-{}", std::process::id()));
    let bin = env!("CARGO_BIN_EXE_lith");
    let run_bin = |args: &[&str]| {
        let out = std::process::Command::new(bin)
            .env("LITH_CACHE_DIR", &cache)
            .env("LITH_API_BASE", &srv.base_url)
            .env_remove("LITH_TOKEN")
            .args(args)
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).to_string(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    };

    // 交叉统计：维度名照中文、英文映射，表格带合计行，并说明没列全
    let (code, out, err) = run_bin(&["doc", "stats", "砍头息", "--cross", "省份,year", "-n", "2"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.starts_with("# 省份 × 裁判年份"), "{out}");
    assert!(out.contains("| 省份 | 合计 | 2020 | 2021 |"), "{out}");
    assert!(out.contains("| 全部 | 100 | 55 | 45 |"), "{out}");
    assert!(out.contains("| 广东省 | 60 | 40 | 20 |"), "{out}");
    assert!(out.contains("共 3 项"), "{out}");
    let (code, out, _) = run_bin(&[
        "doc",
        "stats",
        "砍头息",
        "--cross",
        "prov,year",
        "--json=cells",
    ]);
    assert_eq!(code, Some(0));
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["cells"][1][1], 20);
    let (code, _, err) = run_bin(&["doc", "stats", "砍头息", "--cross", "prov"]);
    assert_eq!(code, Some(2), "{err}");
    let (code, _, err) = run_bin(&[
        "doc",
        "stats",
        "砍头息",
        "--cross",
        "prov,year",
        "--by",
        "level",
    ]);
    assert_eq!(code, Some(2), "{err}");

    // 对比两个检索式：每个检索式各给总数，各维度并排列出占比
    let (code, out, err) = run_bin(&["doc", "stats", "砍头息", "--vs", "套路贷", "--by", "year"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("检索一：砍头息（"), "{out}");
    assert!(out.contains("检索二：套路贷（200 篇）"), "{out}");
    assert!(
        out.contains("|  | 检索一 | 占比 | 检索二 | 占比 |"),
        "{out}"
    );
    let (code, out, _) = run_bin(&["doc", "stats", "砍头息", "--vs", "套路贷", "--json=queries"]);
    assert_eq!(code, Some(0));
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["queries"], json!(["砍头息", "套路贷"]));
    let (code, _, err) = run_bin(&["doc", "stats", "砍头息", "--vs", "套路贷", "--by", "cites"]);
    assert_eq!(code, Some(2), "{err}");

    // 随机抽样：--seed 并进排序方式；与别的排序一起用时报错
    let (code, out, err) = run_bin(&["doc", "search", "砍头息", "--seed", "7", "--json=sort"]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap()["sort"],
        "random:7"
    );
    let (code, out, _) = run_bin(&["doc", "search", "砍头息", "--sort", "random", "--seed", "9"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("随机顺序（种子 9）"), "{out}");
    let (code, _, err) = run_bin(&[
        "doc",
        "search",
        "砍头息",
        "--sort",
        "date_desc",
        "--seed",
        "9",
    ]);
    assert_eq!(code, Some(2), "{err}");

    let _ = std::fs::remove_dir_all(&cache);
}
