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

fn route_mock(method: &str, target: &str, raw_req: &str) -> (u16, Value) {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));

    // 测试错误状态码路由
    if path == "/api/test/unauth" {
        return (401, json!({"error": "登录已过期，请刷新页面重新输入访问码。"}));
    }
    if path == "/api/test/notfound" {
        return (404, json!({"error": "目标不存在", "code": "not_found"}));
    }
    if path == "/api/test/ratelimit" {
        return (429, json!({"error": "请求过于频繁，请稍后再试。", "code": "rate_limited", "retry_after": 12}));
    }

    match (method, path) {
        ("POST", "/oauth/token") => {
            if raw_req.contains("GOOD-12345") {
                (200, json!({"access_token": "lt_c.page01.1999999999.sig", "token_type": "Bearer", "expires_in": 2592000, "expires_at": 1999999999}))
            } else {
                (401, json!({"error": "invalid_grant", "error_description": "访问码不正确。"}))
            }
        }
        ("GET", "/api/auth/whoami") => (
            200,
            json!({"authenticated": true, "mode": "token", "kind": "code", "campus": false, "expires_at": 1999999999}),
        ),
        ("GET", "/api/health") => (
            200,
            json!({"took_ms": 0.2, "docs": 102000000, "laws": {"articles": 1300000}, "law_documents": {"documents": 31000}, "cases": {"docs": 22000}}),
        ),
        ("GET", "/api/search") => (
            200,
            json!({
                "took_ms": 12.3,
                "total": 18605,
                "offset": 0,
                "limit": 5,
                "sort": "relevance",
                "notes": [],
                "hits": [
                    {
                        "pkg": "2019",
                        "year": "2019",
                        "rid": 7082777,
                        "doc_id": "0123456789abcdef0123456789abcdef",
                        "score": 15.2,
                        "case_no": "（2019）闽0104刑初413号",
                        "title": "某民间借贷判决书",
                        "display_title": "某民间借贷判决书",
                        "court": "福州市仓山区人民法院",
                        "court_level": "基层",
                        "judge_date": "2019-06-18",
                        "cause": "民间借贷纠纷",
                        "snippets": [{"text": "……扣除砍头息后按实际出借本金计算……"}]
                    },
                    {
                        "pkg": "2020",
                        "year": "2020",
                        "rid": 88,
                        "doc_id": "fedcba9876543210fedcba9876543210",
                        "score": 11.0,
                        "case_no": "（2020）京01民终12号",
                        "title": "二审民事判决书",
                        "display_title": "二审民事判决书",
                        "court": "北京市第一中级人民法院",
                        "court_level": "中级",
                        "judge_date": "2020-08-01",
                        "cause": "民间借贷纠纷",
                        "snippets": []
                    }
                ]
            }),
        ),
        ("GET", "/api/cases/search") => (
            200,
            json!({
                "total": 12,
                "took_ms": 3.1,
                "collections": ["guiding_spc"],
                "categories": ["指导性案例"],
                "category_counts": {"指导性案例": 5, "公报案例": 7},
                "hits": [{
                    "summary": {
                        "case_id": "guiding_spc:1",
                        "title": "指导案例1号：上海中原物业顾问有限公司诉陶德华居间合同纠纷案",
                        "category": "指导性案例",
                        "court": "最高人民法院",
                        "published": "2011-12-20",
                        "judge_date": "2011-12-20"
                    },
                    "preview": "裁判要点：跳单违约的认定标准。",
                    "judgments": []
                }]
            }),
        ),
        ("GET", "/api/cases/record/guiding_spc:1") => (
            200,
            json!({
                "took_ms": 1.2,
                "summary": {
                    "case_id": "guiding_spc:1",
                    "title": "指导案例1号",
                    "category": "指导性案例",
                    "court": "最高人民法院",
                    "published": "2011-12-20"
                },
                "holding": "卖方通过其他中介成交不构成跳单违约。",
                "text": "完整权威案例正文内容示例。",
                "details": [],
                "references": [],
                "judgments": []
            }),
        ),
        ("GET", "/api/lookup") => {
            if query.contains("multi") {
                (
                    200,
                    json!({
                        "took_ms": 2.0,
                        "total": 2,
                        "truncated": false,
                        "duplicate_doc_id": false,
                        "matches": [
                            {"pkg": "2019", "year": "2019", "rid": 1, "doc_id": "aaa", "body_withheld": false, "case_no": "multi", "display_title": "文书一", "court": "甲院", "judge_date": "2019-01-01"},
                            {"pkg": "2019", "year": "2019", "rid": 2, "doc_id": "bbb", "body_withheld": false, "case_no": "multi", "display_title": "文书二", "court": "乙院", "judge_date": "2019-01-02"}
                        ]
                    }),
                )
            } else {
                (
                    200,
                    json!({
                        "took_ms": 1.5,
                        "total": 1,
                        "truncated": false,
                        "duplicate_doc_id": false,
                        "matches": [
                            {"pkg": "2019", "year": "2019", "rid": 7082777, "doc_id": "0123456789abcdef0123456789abcdef", "body_withheld": false, "case_no": "（2019）闽0104刑初413号", "display_title": "某判决书", "court": "福州市仓山区人民法院", "judge_date": "2019-06-18"}
                        ]
                    }),
                )
            }
        }
        ("GET", "/api/doc/2019/7082777") => {
            // 注意包含生僻字 𠀀（4字节 UTF-8，1个 Unicode 码点），验证 char 码点切片！
            let text = "首部：原告张三。\n本院认为：构成𠀀砍头息。\n主文：驳回诉请。";
            let chars: Vec<char> = text.chars().collect();
            let s1_end = chars.iter().position(|&c| c == '\n').unwrap();
            let s2_start = s1_end + 1;
            let s2_end = s2_start + chars[s2_start..].iter().position(|&c| c == '\n').unwrap();
            let s3_start = s2_end + 1;
            let s3_end = chars.len();
            (
                200,
                json!({
                    "took_ms": 4.2,
                    "pkg": "2019",
                    "year": "2019",
                    "rid": 7082777,
                    "doc_id": "0123456789abcdef0123456789abcdef",
                    "body_withheld": false,
                    "case_no": "（2019）闽0104刑初413号",
                    "title": "民间借贷判决书",
                    "display_title": "民间借贷判决书",
                    "court": "福州市仓山区人民法院",
                    "court_level": "基层",
                    "judge_date": "2019-06-18",
                    "cause": "民间借贷纠纷",
                    "doc_type": "判决书",
                    "procedure": "民事一审",
                    "text": text,
                    "paragraphs": [[0, s1_end], [s2_start, s2_end], [s3_start, s3_end]],
                    "paragraph_breaks": [],
                    "sections": [],
                    "section_spans": [
                        {"field": "head", "name": "首部", "start": 0, "end": s1_end, "norm_start": 0, "norm_end": s1_end},
                        {"field": "s_reason", "name": "本院认为", "start": s2_start, "end": s2_end, "norm_start": s2_start, "norm_end": s2_end},
                        {"field": "s_holding", "name": "主文", "start": s3_start, "end": s3_end, "norm_start": s3_start, "norm_end": s3_end}
                    ],
                    "cites": [
                        {"law_key": "刑法", "art": 264, "suf": 0, "version_id": "flk:刑法:2015", "effective": "2015-11-01", "version_status": "effective", "inferred_previous": false},
                        {"law_key": "刑法", "art": 264, "suf": 0, "version_id": "flk:刑法:2015", "effective": "2015-11-01", "version_status": "effective", "inferred_previous": false}
                    ],
                    "repairs": []
                }),
            )
        }
        ("GET", "/api/doc/2019/7082777/related") => (
            200,
            json!({"hits": [{"pkg": "2019", "rid": 7082778, "title": "关联二审", "reason": "同批案件", "similar_count": 3}]}),
        ),
        ("POST", "/api/search/similar") => (
            200,
            json!({"took_ms": 18.0, "cause": "民间借贷纠纷", "hits": [{"pkg": "2019", "rid": 7082777, "title": "类案一", "case_no": "（2019）闽0104刑初413号", "court": "仓山法院", "judge_date": "2019-06-18", "reason": "共引法条与争议焦点一致"}]}),
        ),
        ("GET", "/api/facets") => (
            200,
            json!({"took_ms": 9.1, "total": 1000, "facets": [{"dim": "f_year", "values": [{"id": 2020, "name": "2020", "count": 600}, {"id": 2019, "name": "2019", "count": 400}]}]}),
        ),
        ("GET", "/api/stats/citations") => (
            200,
            json!({"took_ms": 11.2, "total": 1000, "applied": [{"law_key": "民法典", "art": 577, "suf": 0, "count": 520}], "other": [{"law_key": "合同法", "art": 107, "suf": 0, "count": 120}]}),
        ),
        ("GET", "/api/stats/courts") => (
            200,
            json!({"took_ms": 8.0, "courts": [{"name": "北京市朝阳区人民法院", "count": 210}]}),
        ),
        ("GET", "/api/law/search") => (
            200,
            json!({"took_ms": 4.0, "total": 1, "hits": [{"score": 9.5, "article": {"law_key": "民法典", "title": "中华人民共和国民法典", "version_id": "flk:民法典:2020", "art": 577, "suf": 0, "label": "第五百七十七条", "effective": "2021-01-01", "status": "现行有效", "text": "当事人一方不履行合同义务或者履行合同义务不符合约定的，应当承担违约责任。"}}]}),
        ),
        ("GET", "/api/law/documents/search") => (
            200,
            json!({"took_ms": 5.0, "total": 1, "offset": 0, "limit": 10, "hits": [{"score": 8.0, "document": {"version_id": "flk:民法典:2020", "title": "中华人民共和国民法典", "effective": "2021-01-01", "status": "现行有效"}, "snippets": [], "snippets_truncated": false}]}),
        ),
        ("GET", "/api/law/filters") => (
            200,
            json!({"levels": [{"value": "法律", "count": 300}], "domains": [], "types": [], "regions": []}),
        ),
        ("GET", "/api/law/article") => (
            200,
            json!({"took_ms": 2.1, "reason": "选用 2011 版", "inferred_previous": false, "article": {"law_key": "刑法", "title": "中华人民共和国刑法", "version_id": "flk:刑法:2011", "art": 133, "suf": 1, "label": "第一百三十三条之一", "effective": "2011-05-01", "expires": "2015-11-01", "status": "已修改", "text": "在道路上驾驶机动车追逐竞驶，情节恶劣的，或者在道路上醉酒驾驶机动车的，处拘役，并处罚金。"}}),
        ),
        ("GET", "/api/law/resolve") => {
            if query.contains("%E5%90%88%E5%90%8C%E6%B3%95") {
                (
                    200,
                    json!({
                        "took_ms": 0.4,
                        "law_key": "合同法",
                        "query_date": "2026-12-10",
                        "reason": "“合同法”目前无现行有效版本",
                        "chosen": null,
                        "candidates": [{"version_id": "flk:合同法:1999", "law_key": "合同法", "title": "中华人民共和国合同法", "status": "已废止", "effective": "1999-10-01", "expires": "2021-01-01", "n_articles": 428, "document_available": true}]
                    }),
                )
            } else {
                (
                    200,
                    json!({
                        "took_ms": 0.4,
                        "law_key": "民法典",
                        "query_date": "2026-12-10",
                        "reason": "选用 flk:民法典:2020",
                        "chosen": {"version_id": "flk:民法典:2020", "law_key": "民法典", "title": "中华人民共和国民法典", "status": "现行有效", "effective": "2021-01-01", "expires": null, "n_articles": 1260, "document_available": true},
                        "candidates": [{"version_id": "flk:民法典:2020", "law_key": "民法典", "title": "中华人民共和国民法典", "status": "现行有效", "effective": "2021-01-01", "expires": null, "n_articles": 1260, "document_available": true}]
                    }),
                )
            }
        }
        ("GET", "/api/law/document") => (
            200,
            json!({
                "took_ms": 3.0,
                "document": {"version_id": "flk:民法典:2020", "title": "中华人民共和国民法典", "effective": "2021-01-01", "status": "现行有效"},
                "text": "第一编 总则\n第一条 为了保护民事主体的合法权益。",
                "toc": [{"depth": 1, "label": "第一编 总则", "block_id": "b1"}],
                "blocks": [
                    {"id": "b1", "kind": "heading", "text": "第一编 总则"},
                    {"id": "b2", "kind": "article", "text": "第一条 为了保护民事主体的合法权益。"}
                ]
            }),
        ),
        ("GET", "/api/law/history") => (
            200,
            json!({
                "took_ms": 3.2,
                "law_key": "刑法",
                "art": 133,
                "suf": 1,
                "lineage_id": "lin-133-1",
                "note": "",
                "slots": [
                    {"version_id": "flk:刑法:2011", "law_key": "刑法", "title": "刑法", "effective": "2011-05-01", "expires": "2015-11-01", "status": "已修改", "art": 133, "suf": 1, "label": "第一百三十三条之一", "text": "在道路上驾驶机动车追逐竞驶，情节恶劣的，处拘役。"},
                    {"version_id": "flk:刑法:2015", "law_key": "刑法", "title": "刑法", "effective": "2015-11-01", "expires": null, "status": "现行有效", "art": 133, "suf": 1, "label": "第一百三十三条之一", "text": "在道路上驾驶机动车追逐竞驶，情节恶劣的，处拘役。违反危险化学品安全管理规定运输危险化学品的，亦同。"}
                ]
            }),
        ),
        ("GET", "/api/law/cases") => (
            200,
            json!({"took_ms": 8.0, "artkey": "刑法#266", "applied": true, "role": "applied", "version_id": null, "scope": "number", "note": "", "unassigned": 0, "total": 100, "offset": 0, "limit": 10, "sort": "relevance", "counts": [], "hits": [{"pkg": "2019", "year": "2019", "rid": 7082777, "case_no": "（2019）闽0104刑初413号", "display_title": "诈骗罪判决书", "judge_date": "2019-06-18", "snippets": []}]}),
        ),
        ("GET", "/api/law/co-citations") => (
            200,
            json!({"network": {"article": {"law": "民法典", "art": 577, "suf": 0, "documents": 50000, "undated": 10}, "corpus_documents": 10000000, "hits": [{"article": {"law": "民法典", "art": 584, "suf": 0, "documents": 30000, "undated": 5}, "together": 12000, "lift": 80.5, "score": 9.9}]}}),
        ),
        ("GET", "/api/law/application-trends") => (
            200,
            json!({"network": {"years": [{"year": 2021, "documents": 1000000}, {"year": 2022, "documents": 1100000}], "series": [{"article": {"law": "民法典", "art": 577, "suf": 0, "documents": 50000, "undated": 12}, "counts": [20000, 30000]}, {"article": {"law": "民法典", "art": 584, "suf": 0, "documents": 30000, "undated": 4}, "counts": [12000, 18000]}, {"article": {"law": "合同法", "art": 107, "suf": 0, "documents": 90000, "undated": 20}, "counts": [8000, 2000]}]}}),
        ),
        _ => (404, json!({"error": format!("mock 404: {method} {path}")})),
    }
}

fn run(base: &str, args: &[&str]) -> lith::error::Result<String> {
    let mut full: Vec<String> = vec!["--api-base".into(), base.into()];
    full.extend(args.iter().map(|s| s.to_string()));
    lith::cli::run_args(&full)
}

#[test]
fn end_to_end_cli_flows_and_projection_and_exit_codes() {
    let srv = MockServer::start();
    let b = &srv.base_url;

    // 1. 综合检索
    let out = run(b, &["search", "砍头息"]).unwrap();
    assert!(out.contains("相关法条（共 1 条）"));
    assert!(out.contains("权威案例（共 12 篇）"));
    assert!(out.contains("裁判文书（共 18605 篇）"));

    // 2. 文书检索：列表简写 --json=pkg,rid,case_no 保留 {"total", "hits"}，且不吞位置参数
    let out = run(b, &["doc", "search", "--json=pkg,rid,case_no,web_url", "本院认为:砍头息"]).unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["total"], 18605);
    assert_eq!(v["hits"].as_array().unwrap().len(), 2);
    assert_eq!(v["hits"][0]["pkg"], "2019");
    assert_eq!(v["hits"][0]["rid"], 7082777);
    assert!(v["hits"][0]["web_url"].as_str().unwrap().ends_with("/doc/2019/7082777"));
    assert!(v["hits"][0].get("court").is_none());

    // 3. --jsonl 与 --raw
    let jsonl = run(b, &["doc", "search", "砍头息", "--fields", "pkg,case_no", "--jsonl"]).unwrap();
    assert_eq!(jsonl.lines().count(), 2);
    let raw = run(b, &["doc", "search", "砍头息", "--fields", "case_no", "--raw"]).unwrap();
    assert_eq!(raw, "（2019）闽0104刑初413号\n（2020）京01民终12号");

    // 4. --list-fields 不发请求（连无效端口也能成功）
    let fields_help = run("http://127.0.0.1:1", &["doc", "search", "--list-fields"]).unwrap();
    assert!(fields_help.contains("case_no"));

    // 5. 未知字段退出码 2 + 可用字段提示
    let err = run(b, &["doc", "search", "砍头息", "--json=caseno"]).unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(err.to_string().contains("case_no"));

    // 6. 权威案例 --type 与 --strict
    let case_out = run(b, &["doc", "search", "醉酒驾驶", "--type", "指导性案例", "--counts"]).unwrap();
    assert!(case_out.contains("指导性案例:5"));
    let strict_err = run(b, &["doc", "search", "本院认为:砍头息", "--type", "指导性案例", "--strict"]).unwrap_err();
    assert_eq!(strict_err.exit_code(), 2);

    // 7. doc show：Unicode 码点切片（含 𠀀） + --fields selected_text --raw
    let raw_reason = run(b, &["doc", "show", "2019/7082777", "--sec", "本院认为", "--fields", "selected_text", "--raw"]).unwrap();
    assert_eq!(raw_reason, "本院认为：构成𠀀砍头息。");

    // 点路径穿透 cites 数组
    let cites_proj = run(b, &["doc", "show", "2019/7082777", "--fields", "case_no,cites.law_key,cites.art"]).unwrap();
    let cv: Value = serde_json::from_str(&cites_proj).unwrap();
    assert_eq!(cv["cites"][0], json!({"law_key": "刑法", "art": 264}));

    // 案号多命中返回退出码 5（Ambiguous），绝不盲选
    let amb = run(b, &["doc", "show", "multi"]).unwrap_err();
    assert_eq!(amb.exit_code(), 5);
    assert!(amb.to_string().contains("2019/1"));
    assert!(amb.to_string().contains("2019/2"));

    // 权威案例打开 + 网页 URL 粘贴直开
    let case_detail = run(b, &["doc", "show", &format!("{b}/doc/case/guiding_spc:1")]).unwrap();
    assert!(case_detail.contains("卖方通过其他中介成交不构成跳单违约"));

    // 预算截断 + 续读提示
    let trunc = run(b, &["doc", "show", "2019/7082777", "--full", "--plain", "--max-chars", "40"]).unwrap();
    assert!(trunc.contains("已按预算截断"));

    // 8. doc related / similar / stats
    assert!(run(b, &["doc", "related", "2019/7082777"]).unwrap().contains("同批案件"));
    assert!(run(b, &["doc", "similar", "--text", "原告借款给被告并预先扣除利息"]).unwrap().contains("类案一"));
    assert!(run(b, &["doc", "stats", "砍头息", "--by", "year"]).unwrap().contains("2020"));
    assert!(run(b, &["doc", "stats", "砍头息", "--by", "cites"]).unwrap().contains("民法典第577条"));
    assert!(run(b, &["doc", "stats", "砍头息", "--by", "courts"]).unwrap().contains("北京市朝阳区人民法院"));
    // courts 响应没有 total，简写投影不应强塞 total
    let courts_json = run(b, &["doc", "stats", "--by", "courts", "--json=name,count"]).unwrap();
    let cv2: Value = serde_json::from_str(&courts_json).unwrap();
    assert!(cv2.get("total").is_none());
    assert_eq!(cv2["courts"][0]["name"], "北京市朝阳区人民法院");

    // 9. law show（单条 + 整部 + 废止法规歧义码 5）
    assert!(run(b, &["law", "show", "刑法", "133之1", "--at", "2012-01-01"]).unwrap().contains("刑法第133条之一"));
    assert!(run(b, &["law", "show", "民法典", "--toc"]).unwrap().contains("第一编 总则"));
    let blk = run(b, &["law", "show", "民法典", "--blocks", "b2", "--fields", "selected_text", "--raw"]).unwrap();
    assert_eq!(blk, "第一条 为了保护民事主体的合法权益。");
    let rep_err = run(b, &["law", "show", "合同法"]).unwrap_err();
    assert_eq!(rep_err.exit_code(), 5);

    // 10. law history --diff / docs / related / stats (1条 vs 3条智能归属)
    let diff_out = run(b, &["law", "history", "刑法", "133之1", "--diff"]).unwrap();
    assert!(diff_out.contains("+ 违反危险化学品安全管理规定"));
    assert!(run(b, &["law", "docs", "刑法", "266", "--role", "applied"]).unwrap().contains("诈骗罪判决书"));
    assert!(run(b, &["law", "related", "民法典", "577"]).unwrap().contains("民法典第584条"));

    let single_stat = run(b, &["law", "stats", "民法典", "577", "--json"]).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&single_stat).unwrap()["source"], "facets");
    let trend_stat = run(b, &["law", "stats", "民法典", "577", "584", "合同法", "107", "--json"]).unwrap();
    let tv: Value = serde_json::from_str(&trend_stat).unwrap();
    assert_eq!(tv["source"], "citation_network");
    assert_eq!(tv["series"].as_array().unwrap().len(), 3);

    // 11. 退出码 3 / 4 / 6 / 7
    assert_eq!(run(b, &["api", "GET", "/test/unauth"]).unwrap_err().exit_code(), 3);
    assert_eq!(run(b, &["api", "GET", "/test/notfound"]).unwrap_err().exit_code(), 4);
    assert_eq!(run(b, &["api", "GET", "/test/ratelimit"]).unwrap_err().exit_code(), 6);
    assert_eq!(run("http://127.0.0.1:1", &["api", "GET", "/health"]).unwrap_err().exit_code(), 7);
}

#[test]
fn binary_auth_code_login_permissions_and_exit_codes() {
    let srv = MockServer::start();
    let cfg_dir = std::env::temp_dir().join(format!("lith-e2e-cfg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cfg_dir);
    let bin = env!("CARGO_BIN_EXE_lith");

    let run_bin = |args: &[&str]| {
        std::process::Command::new(bin)
            .env("LITH_CONFIG_DIR", &cfg_dir)
            .env("LITH_API_BASE", &srv.base_url)
            .env_remove("LITH_TOKEN")
            .args(args)
            .output()
            .unwrap()
    };

    // 错误访问码返回退出码 3
    let bad = run_bin(&["auth", "login", "--code", "BAD-00000"]);
    assert_eq!(bad.status.code(), Some(3));

    // 正确访问码登录成功并写入 0600 凭证
    let ok = run_bin(&["auth", "login", "--code", "GOOD-12345", "--json"]);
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
    let st = run_bin(&["auth", "status", "--json=authenticated,mode"]);
    assert_eq!(st.status.code(), Some(0));
    let sv: Value = serde_json::from_slice(&st.stdout).unwrap();
    assert_eq!(sv["authenticated"], true);
    assert_eq!(sv["mode"], "token");

    // 退出码 5（歧义）
    let amb = run_bin(&["doc", "show", "multi"]);
    assert_eq!(amb.status.code(), Some(5));

    // auth logout 清除凭证
    let lo = run_bin(&["auth", "logout"]);
    assert_eq!(lo.status.code(), Some(0));
    assert!(!cred_file.exists());

    let _ = std::fs::remove_dir_all(&cfg_dir);
}
