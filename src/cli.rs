use crate::client::Client;
use crate::cmd::{api, auth, doc, help, law, search};
use crate::config::RuntimeConfig;
use crate::error::{LithError, Result};
use crate::history;
use crate::project::{OutputOptions, parse_field_list};

#[derive(Debug, Default)]
pub struct GlobalArgs {
    pub out: OutputOptions,
    pub strict: bool,
    pub api_base: Option<String>,
    pub api_prefix: Option<String>,
}

/// 一次运行的输出及其排版方式
pub struct Output {
    pub text: String,
    /// 按终端阅读排版（`main` 据此决定是否用分页器）
    pub human: bool,
    /// 用户要求分页（`--pager`）
    pub pager: bool,
}

/// `main()` 的入口：返回输出文字与排版方式
pub fn run(raw_args: &[String]) -> Result<Output> {
    let pager = wants_pager(raw_args);
    let text = run_args(raw_args)?;
    Ok(Output {
        text,
        human: crate::render::took_human_layout(),
        pager,
    })
}

/// 默认不分页；`--pager` 与 `--no-pager` 都出现时以后出现的为准，`--` 之后的参数不算
pub fn wants_pager(raw_args: &[String]) -> bool {
    raw_args
        .iter()
        .take_while(|a| a.as_str() != "--")
        .filter_map(|a| match a.as_str() {
            "--pager" => Some(true),
            "--no-pager" => Some(false),
            _ => None,
        })
        .last()
        .unwrap_or(false)
}

/// 主分发函数（集成测试直接调用）
pub fn run_args(raw_args: &[String]) -> Result<String> {
    if raw_args.is_empty() {
        return Ok(help::OVERVIEW_HELP.to_string());
    }

    let mut global = GlobalArgs::default();
    let mut rest = Vec::new();
    let mut i = 0;
    let mut passthrough = false;
    while i < raw_args.len() {
        let a = &raw_args[i];
        if passthrough {
            rest.push(a.clone());
            i += 1;
            continue;
        }
        if a == "--" {
            passthrough = true;
            rest.push(a.clone());
            i += 1;
            continue;
        }
        if let Some(consumed) = try_parse_global(raw_args, i, &mut global)? {
            i += consumed;
            continue;
        }
        rest.push(a.clone());
        i += 1;
    }

    if rest.is_empty() {
        return Ok(help::OVERVIEW_HELP.to_string());
    }

    match rest[0].as_str() {
        "-h" | "--help" => return Ok(help::OVERVIEW_HELP.to_string()),
        "-V" | "--version" => {
            return Ok(format!(
                "lith {} ({}/{})",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH
            ));
        }
        "help" => {
            return help::run_help(rest.get(1).map(String::as_str));
        }
        _ => {}
    }

    let cfg = RuntimeConfig::load(global.api_base.as_deref(), global.api_prefix.as_deref())?;
    let client = Client::new(cfg);
    history::begin(raw_args, &client.cfg.api_base);

    match rest[0].as_str() {
        "more" => {
            if rest.len() > 1 {
                return Err(LithError::Usage(
                    "`lith more` 不带参数：接着列出上一次结果的下一页。".into(),
                ));
            }
            // 这次给的输出选项（如 --json、--pretty）接在后面，覆盖上一次的
            let mut args = history::next_page_args(&client.cfg.api_base)?;
            args.extend(raw_args.iter().filter(|a| a.as_str() != "more").cloned());
            run_args(&args)
        }
        "search" => dispatch_search(&client, &rest[1..], &global),
        "doc" => dispatch_doc(&client, &rest[1..], &global),
        "law" => dispatch_law(&client, &rest[1..], &global),
        "auth" => dispatch_auth(&client, &rest[1..], &global),
        "api" => dispatch_api(&client, &rest[1..], &global),
        other => Err(LithError::Usage(format!(
            "未知命令“{other}”。运行 `lith --help` 查看全部命令。"
        ))),
    }
}

fn try_parse_global(args: &[String], i: usize, g: &mut GlobalArgs) -> Result<Option<usize>> {
    let a = &args[i];
    if a == "--json" {
        g.out.json = true;
        return Ok(Some(1));
    }
    if let Some(val) = a.strip_prefix("--json=") {
        g.out.json = true;
        if val.trim() == "?" {
            g.out.list_fields = true;
        } else {
            g.out.fields.extend(parse_field_list(val));
        }
        return Ok(Some(1));
    }
    if a == "--fields" {
        let val = next_val(args, i, "--fields")?;
        if val.trim() == "?" {
            g.out.list_fields = true;
        } else {
            g.out.fields.extend(parse_field_list(val));
        }
        return Ok(Some(2));
    }
    if let Some(val) = a.strip_prefix("--fields=") {
        if val.trim() == "?" {
            g.out.list_fields = true;
        } else {
            g.out.fields.extend(parse_field_list(val));
        }
        return Ok(Some(1));
    }
    if a == "--jsonl" {
        g.out.jsonl = true;
        return Ok(Some(1));
    }
    if a == "--raw" {
        g.out.raw = true;
        return Ok(Some(1));
    }
    if a == "--list-fields" {
        g.out.list_fields = true;
        return Ok(Some(1));
    }
    if a == "--plain" {
        g.out.plain = true;
        return Ok(Some(1));
    }
    if a == "--pretty" {
        g.out.pretty = true;
        return Ok(Some(1));
    }
    if a == "--pager" {
        g.out.pager = true;
        return Ok(Some(1));
    }
    // 0.4.0 及以前默认分页时的开关，保留以免已有的命令报错
    if a == "--no-pager" {
        g.out.pager = false;
        return Ok(Some(1));
    }
    if a == "--no-truncate" {
        g.out.no_truncate = true;
        return Ok(Some(1));
    }
    if a == "--strict" {
        g.strict = true;
        return Ok(Some(1));
    }
    if a == "--max-chars" {
        let val = next_val(args, i, "--max-chars")?;
        let n = val
            .parse::<usize>()
            .map_err(|_| LithError::Usage(format!("--max-chars 应为正整数：{val}")))?;
        g.out.max_chars = Some(n);
        return Ok(Some(2));
    }
    if let Some(val) = a.strip_prefix("--max-chars=") {
        let n = val
            .parse::<usize>()
            .map_err(|_| LithError::Usage(format!("--max-chars 应为正整数：{val}")))?;
        g.out.max_chars = Some(n);
        return Ok(Some(1));
    }
    if a == "--api-base" {
        g.api_base = Some(next_val(args, i, "--api-base")?.to_string());
        return Ok(Some(2));
    }
    if let Some(val) = a.strip_prefix("--api-base=") {
        g.api_base = Some(val.to_string());
        return Ok(Some(1));
    }
    if a == "--api-prefix" {
        g.api_prefix = Some(next_val(args, i, "--api-prefix")?.to_string());
        return Ok(Some(2));
    }
    if let Some(val) = a.strip_prefix("--api-prefix=") {
        g.api_prefix = Some(val.to_string());
        return Ok(Some(1));
    }
    Ok(None)
}

fn next_val<'a>(args: &'a [String], i: usize, flag: &str) -> Result<&'a str> {
    args.get(i + 1)
        .map(String::as_str)
        .ok_or_else(|| LithError::Usage(format!("选项 {flag} 缺少参数值")))
}

fn opt_eq_or_next<'a>(
    args: &'a [String],
    i: usize,
    flag: &str,
) -> Result<Option<(&'a str, usize)>> {
    let a = &args[i];
    if a == flag {
        return Ok(Some((next_val(args, i, flag)?, 2)));
    }
    if let Some(rest) = a.strip_prefix(flag)
        && let Some(val) = rest.strip_prefix('=')
    {
        return Ok(Some((val, 1)));
    }
    Ok(None)
}

fn parse_usize(raw: &str, name: &str) -> Result<usize> {
    raw.parse::<usize>()
        .map_err(|_| LithError::Usage(format!("{name} 应为非负整数：{raw}")))
}

// ---------- `lith search` ----------

fn dispatch_search(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    let mut limit = 10usize;
    let mut offset = 0usize;
    let mut literal = false;
    let mut replay = None;
    let mut pos = Vec::new();
    let mut i = 0;
    let mut after_dd = false;
    while i < args.len() {
        let a = &args[i];
        if !after_dd {
            if a == "--" {
                after_dd = true;
                i += 1;
                continue;
            }
            if a == "--literal" {
                literal = true;
                i += 1;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--replay")? {
                replay = Some(v.to_string());
                i += step;
                continue;
            }
            if a == "-h" || a == "--help" {
                return Ok("用法：lith search <检索式> [-n <条数，默认10>] [--offset <从第几条起>] [--literal] [--replay <摘要>]\n裁判文书、权威案例、法规和条文按相关程度排成一列，最多列出前 300 条，`lith more` 看下一页。\n几个词用空格隔开时，词都有的在前，缺词的写明缺哪个。写了检索语法的按原式执行。\n--literal 不写语法也按原文执行，--replay 核对上次返回的检索摘要。".into());
            }
            if let Some((v, step)) =
                opt_eq_or_next(args, i, "-n")?.or(opt_eq_or_next(args, i, "--limit")?)
            {
                limit = parse_usize(v, "--limit")?;
                i += step;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--offset")? {
                offset = parse_usize(v, "--offset")?;
                i += step;
                continue;
            }
            if a.starts_with("--") {
                return Err(LithError::Usage(format!("`lith search` 不支持选项 {a}")));
            }
        }
        pos.push(a.clone());
        i += 1;
    }
    search::run_combined_search(
        client,
        &search::SearchArgs {
            query: pos.join(" "),
            limit,
            offset,
            literal,
            replay,
        },
        &g.out,
    )
}

// ---------- `lith doc` ----------

fn dispatch_doc(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        return Ok(
            "用法：lith doc <search|show|related|similar|stats> ...\n  search   文书检索（--type 切到权威案例库）\n  show     打开文书（案号 / pkg/rid / case/<id> / doc_id，支持 --sec/--para/--chars/--brief/--full/--cites/--meta）\n  related  相关文书\n  similar  类案检索（--text / --file / -）\n  stats    亿级分面统计与榜单（--by year,level,... | cites | courts）"
                .into(),
        );
    }
    match args[0].as_str() {
        "search" => dispatch_doc_search(client, &args[1..], g),
        "show" => dispatch_doc_show(client, &args[1..], g),
        "related" => dispatch_doc_related(client, &args[1..], g),
        "similar" => dispatch_doc_similar(client, &args[1..], g),
        "stats" => dispatch_doc_stats(client, &args[1..], g),
        other => Err(LithError::Usage(format!(
            "未知子命令 `lith doc {other}`；可用：search、show、related、similar、stats"
        ))),
    }
}

fn dispatch_doc_search(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    let mut case_type = None;
    let mut counts = false;
    let mut sort = None;
    let mut group = None;
    let mut publication = None;
    let mut seed = None;
    let mut limit = 10usize;
    let mut offset = 0usize;
    let mut pos = Vec::new();
    let mut i = 0;
    let mut after_dd = false;
    while i < args.len() {
        let a = &args[i];
        if !after_dd {
            if a == "--" {
                after_dd = true;
                i += 1;
                continue;
            }
            if a == "-h" || a == "--help" {
                return Ok("用法：lith doc search <检索式> [选项]\n  --type <案例类型>   切到权威案例库（指导性案例|公报案例|参考案例|典型案例|其他资料|权威案例）\n  --counts            返回各案例类型命中计数\n  --sort <方式>       relevance|date_desc|date_asc|level_desc|random|typical\n  --seed <N>          随机顺序的种子（配合 --sort random；同一检索式、同一种子总是同一批）\n  --group <模式>      batch（默认同批折叠）|none\n  --pub <范围>        published|withheld\n  -n, --limit <N>     返回条数（默认 10，最大 50）\n  --offset <N>        分页偏移".into());
            }
            if a == "--counts" {
                counts = true;
                i += 1;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--type")? {
                case_type = Some(v.to_string());
                i += step;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--sort")? {
                sort = Some(v.to_string());
                i += step;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--seed")? {
                seed = Some(parse_usize(v, "--seed")?);
                i += step;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--group")? {
                group = Some(v.to_string());
                i += step;
                continue;
            }
            if let Some((v, step)) =
                opt_eq_or_next(args, i, "--pub")?.or(opt_eq_or_next(args, i, "--publication")?)
            {
                publication = Some(v.to_string());
                i += step;
                continue;
            }
            if let Some((v, step)) =
                opt_eq_or_next(args, i, "-n")?.or(opt_eq_or_next(args, i, "--limit")?)
            {
                limit = parse_usize(v, "--limit")?;
                i += step;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--offset")? {
                offset = parse_usize(v, "--offset")?;
                i += step;
                continue;
            }
            if a.starts_with("--") {
                return Err(LithError::Usage(format!(
                    "`lith doc search` 不支持选项 {a}"
                )));
            }
        }
        pos.push(a.clone());
        i += 1;
    }
    let sort = with_seed(sort, seed)?;
    doc::run_doc_search(
        client,
        doc::DocSearchArgs {
            query: pos.join(" "),
            case_type,
            counts,
            sort,
            group,
            publication,
            limit,
            offset,
            strict: g.strict,
        },
        &g.out,
    )
}

fn dispatch_doc_show(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    history::keep_previous();
    let mut force_case_no = false;
    let mut force_doc_id = false;
    let mut sec = None;
    let mut para = None;
    let mut chars = None;
    let mut full = false;
    let mut brief = false;
    let mut cites = false;
    let mut repairs = false;
    let mut meta_only = false;
    let mut pos = Vec::new();
    let mut i = 0;
    let mut after_dd = false;
    while i < args.len() {
        let a = &args[i];
        if !after_dd {
            if a == "--" {
                after_dd = true;
                i += 1;
                continue;
            }
            if a == "-h" || a == "--help" {
                return Ok("用法：lith doc show <案号|pkg/rid|case/编号|doc_id|网页URL> [选项]\n  --sec <段名,...>    按八段切片（首部,诉辩,原审,查明,本院认为,主文,尾部,附录）\n  --para <起..止>     按阅读段区间切片（如 0..5）\n  --chars <起..止>    按原文码点区间切片（如 0..4000）\n  --brief             摘要视图（元信息+八段概览+本院认为+主文+引用法条；非终端默认）\n  --full              输出完整正文\n  --cites             只看去重引用法条与裁判日历史版本绑定\n  --repairs           只看正文修复标注\n  --meta              仅查元数据与存在性（不拉全文）\n  --case-no / --doc-id 显式指定按案号或文书网编号定位".into());
            }
            match a.as_str() {
                "--case-no" => {
                    force_case_no = true;
                    i += 1;
                    continue;
                }
                "--doc-id" => {
                    force_doc_id = true;
                    i += 1;
                    continue;
                }
                "--full" => {
                    full = true;
                    i += 1;
                    continue;
                }
                "--brief" => {
                    brief = true;
                    i += 1;
                    continue;
                }
                "--cites" => {
                    cites = true;
                    i += 1;
                    continue;
                }
                "--repairs" => {
                    repairs = true;
                    i += 1;
                    continue;
                }
                "--meta" => {
                    meta_only = true;
                    i += 1;
                    continue;
                }
                _ => {}
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--sec")? {
                sec = Some(v.to_string());
                i += step;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--para")? {
                para = Some(v.to_string());
                i += step;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--chars")? {
                chars = Some(v.to_string());
                i += step;
                continue;
            }
            if a.starts_with("--") {
                return Err(LithError::Usage(format!("`lith doc show` 不支持选项 {a}")));
            }
        }
        pos.push(a.clone());
        i += 1;
    }
    if pos.len() == 1 && history::is_number_ref(&pos[0]) {
        return open_by_number(client, &pos[0], args, g);
    }
    doc::run_doc_show(
        client,
        doc::DocShowArgs {
            target: pos.join(" "),
            force_case_no,
            force_doc_id,
            sec,
            para,
            chars,
            full,
            brief,
            cites,
            repairs,
            meta_only,
        },
        &g.out,
    )
}

/// `lith doc show 3`、`lith law show 1-3`：按上一次列表的编号打开，其余选项照传。
/// 编号对应法条就按法条打开，对应文书就按文书打开，与用的是 `doc show` 还是 `law show` 无关。
fn open_by_number(
    client: &Client,
    numbers: &str,
    args: &[String],
    g: &GlobalArgs,
) -> Result<String> {
    let items = history::resolve(numbers, &client.cfg.api_base)?;
    let options: Vec<String> = args
        .iter()
        .filter(|a| a.as_str() != numbers)
        .cloned()
        .collect();
    let human = crate::render::mode(&g.out) == crate::render::Mode::Human;
    let data = crate::render::mode(&g.out) == crate::render::Mode::Data;
    let mut outs = Vec::new();
    for it in items {
        let mut sub_args: Vec<String> = it.args[2..].to_vec();
        sub_args.extend(options.iter().cloned());
        let text = match (it.args[0].as_str(), it.args[1].as_str()) {
            ("law", "show") => dispatch_law_show(client, &sub_args, g)?,
            _ => dispatch_doc_show(client, &sub_args, g)?,
        };
        outs.push(if data {
            text
        } else if human {
            let origin = crate::term::paint(
                &it.origin,
                crate::term::Style::Dim,
                crate::term::color_enabled(),
            );
            format!("{origin}\n\n{text}")
        } else {
            format!("（{}）\n\n{text}", it.origin)
        });
    }
    Ok(if data && !g.out.jsonl && outs.len() > 1 {
        format!("[{}]", outs.join(",\n"))
    } else if data {
        outs.join("\n")
    } else if human {
        outs.join("\n\n\n")
    } else {
        outs.join("\n\n---\n\n")
    })
}

fn dispatch_doc_related(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    let mut force_case_no = false;
    let mut force_doc_id = false;
    let mut pos = Vec::new();
    for a in args {
        match a.as_str() {
            "-h" | "--help" => return Ok("用法：lith doc related <案号|pkg/rid|doc_id>".into()),
            "--case-no" => force_case_no = true,
            "--doc-id" => force_doc_id = true,
            s if s.starts_with("--") => {
                return Err(LithError::Usage(format!(
                    "`lith doc related` 不支持选项 {s}"
                )));
            }
            _ => pos.push(a.clone()),
        }
    }
    doc::run_doc_related(client, &pos.join(" "), force_case_no, force_doc_id, &g.out)
}

fn dispatch_doc_similar(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    let mut text = None;
    let mut file = None;
    let mut from_stdin = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "-h" || a == "--help" {
            return Ok(
                "用法：lith doc similar (--text <案情文本> | --file <txt/docx/pdf路径> | -)".into(),
            );
        }
        if a == "-" {
            from_stdin = true;
            i += 1;
            continue;
        }
        if let Some((v, step)) = opt_eq_or_next(args, i, "--text")? {
            text = Some(v.to_string());
            i += step;
            continue;
        }
        if let Some((v, step)) = opt_eq_or_next(args, i, "--file")? {
            file = Some(v.to_string());
            i += step;
            continue;
        }
        return Err(LithError::Usage(format!(
            "`lith doc similar` 不支持参数 {a}"
        )));
    }
    doc::run_doc_similar(client, text.as_deref(), file.as_deref(), from_stdin, &g.out)
}

/// `--seed N` 并进排序方式：`random` → `random:N`；只给种子时按随机顺序
fn with_seed(sort: Option<String>, seed: Option<usize>) -> Result<Option<String>> {
    match (sort, seed) {
        (s, None) => Ok(s),
        (None, Some(n)) => Ok(Some(format!("random:{n}"))),
        (Some(s), Some(n)) if s == "random" => Ok(Some(format!("random:{n}"))),
        (Some(s), Some(_)) => Err(LithError::Usage(format!(
            "--seed 只用于随机顺序（--sort random），不能与 --sort {s} 一起用"
        ))),
    }
}

fn dispatch_doc_stats(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    let mut by = None;
    let mut cross = None;
    let mut vs = None;
    let mut publication = None;
    let mut limit = None;
    let mut pos = Vec::new();
    let mut i = 0;
    let mut after_dd = false;
    while i < args.len() {
        let a = &args[i];
        if !after_dd {
            if a == "--" {
                after_dd = true;
                i += 1;
                continue;
            }
            if a == "-h" || a == "--help" {
                return Ok("用法：lith doc stats [<检索式>] [选项]\n  --by <维度,...>      分布：year,month,level,prov,city,county,type,proc,doctype,c1..c4,all；或榜单 cites / courts\n  --cross <行>,<列>    两个维度的交叉统计，如 --cross prov,year\n  --vs <检索式>        与另一个检索式对比分布（配合 --by）\n  -n, --limit <N>      每个维度列出的项数（默认 20；交叉统计时行、列各取前 N 项，默认 12）\n  --pub <范围>         published|withheld".into());
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--cross")? {
                cross = Some(v.to_string());
                i += step;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--vs")? {
                vs = Some(v.to_string());
                i += step;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--by")? {
                by = Some(v.to_string());
                i += step;
                continue;
            }
            if let Some((v, step)) =
                opt_eq_or_next(args, i, "--pub")?.or(opt_eq_or_next(args, i, "--publication")?)
            {
                publication = Some(v.to_string());
                i += step;
                continue;
            }
            if let Some((v, step)) =
                opt_eq_or_next(args, i, "-n")?.or(opt_eq_or_next(args, i, "--limit")?)
            {
                limit = Some(parse_usize(v, "--limit")?);
                i += step;
                continue;
            }
            if a.starts_with("--") {
                return Err(LithError::Usage(format!("`lith doc stats` 不支持选项 {a}")));
            }
        }
        pos.push(a.clone());
        i += 1;
    }
    let query = pos.join(" ");
    if let Some(cross) = cross {
        if by.is_some() || vs.is_some() {
            return Err(LithError::Usage("--cross 不能与 --by、--vs 一起用".into()));
        }
        return doc::run_doc_cross(
            client,
            &query,
            &cross,
            publication.as_deref(),
            limit.unwrap_or(12),
            &g.out,
        );
    }
    if let Some(vs) = vs {
        return doc::run_doc_compare(
            client,
            [&query, &vs],
            by.as_deref(),
            publication.as_deref(),
            limit.unwrap_or(20),
            &g.out,
        );
    }
    doc::run_doc_stats(
        client,
        &query,
        by.as_deref(),
        publication.as_deref(),
        limit.unwrap_or(20),
        &g.out,
    )
}

// ---------- `lith law` ----------

fn dispatch_law(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        return Ok(
            "用法：lith law <search|show|history|docs|related|stats> ...\n  search   条文检索（--whole 切到整部法规；--list-filters 查筛选项）\n  show     给条号读条文；不给条号读整部法规（--at / --version / --toc / --blocks）\n  history  条文历次修订沿革（--diff 逐版对比）\n  docs     法条反查引用文书（--role applied|other，--lineage 跨版本）\n  related  法条共引网络（常一起被适用的条文与提升度）\n  stats    1条：适用文书分布；2–3条：逐年适用趋势对比"
                .into(),
        );
    }
    match args[0].as_str() {
        "search" => dispatch_law_search(client, &args[1..], g),
        "show" => dispatch_law_show(client, &args[1..], g),
        "history" => dispatch_law_history(client, &args[1..], g),
        "docs" => dispatch_law_docs(client, &args[1..], g),
        "related" => dispatch_law_related(client, &args[1..], g),
        "stats" => dispatch_law_stats(client, &args[1..], g),
        other => Err(LithError::Usage(format!(
            "未知子命令 `lith law {other}`；可用：search、show、history、docs、related、stats"
        ))),
    }
}

fn dispatch_law_search(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    let mut whole = false;
    let mut list_filters = false;
    let mut at = None;
    let mut all_versions = false;
    let mut levels = None;
    let mut domains = None;
    let mut types = None;
    let mut regions = None;
    let mut offset = 0usize;
    let mut limit = 10usize;
    let mut pos = Vec::new();
    let mut i = 0;
    let mut after_dd = false;
    while i < args.len() {
        let a = &args[i];
        if !after_dd {
            if a == "--" {
                after_dd = true;
                i += 1;
                continue;
            }
            if a == "-h" || a == "--help" {
                return Ok("用法：lith law search <检索词> [--whole] [--at YYYY-MM-DD | --all-versions] [--levels ...] [--domains ...] [--types ...] [--regions ...] [--list-filters] [-n N]".into());
            }
            match a.as_str() {
                "--whole" => {
                    whole = true;
                    i += 1;
                    continue;
                }
                "--list-filters" => {
                    list_filters = true;
                    i += 1;
                    continue;
                }
                "--all-versions" => {
                    all_versions = true;
                    i += 1;
                    continue;
                }
                _ => {}
            }
            if let Some((v, step)) =
                opt_eq_or_next(args, i, "--at")?.or(opt_eq_or_next(args, i, "--date")?)
            {
                at = Some(v.to_string());
                i += step;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--levels")? {
                levels = Some(v.to_string());
                i += step;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--domains")? {
                domains = Some(v.to_string());
                i += step;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--types")? {
                types = Some(v.to_string());
                i += step;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--regions")? {
                regions = Some(v.to_string());
                i += step;
                continue;
            }
            if let Some((v, step)) =
                opt_eq_or_next(args, i, "-n")?.or(opt_eq_or_next(args, i, "--limit")?)
            {
                limit = parse_usize(v, "--limit")?;
                i += step;
                continue;
            }
            if let Some((v, step)) = opt_eq_or_next(args, i, "--offset")? {
                offset = parse_usize(v, "--offset")?;
                i += step;
                continue;
            }
            if a.starts_with("--") {
                return Err(LithError::Usage(format!(
                    "`lith law search` 不支持选项 {a}"
                )));
            }
        }
        pos.push(a.clone());
        i += 1;
    }
    law::run_law_search(
        client,
        law::LawSearchArgs {
            query: pos.join(" "),
            whole,
            list_filters,
            at,
            all_versions,
            levels,
            domains,
            types,
            regions,
            offset,
            limit,
        },
        &g.out,
    )
}

fn dispatch_law_show(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    history::keep_previous();
    let mut at = None;
    let mut version = None;
    let mut toc = false;
    let mut blocks = None;
    let mut full = false;
    let mut pos = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "-h" || a == "--help" {
            return Ok("用法：lith law show <法规> [条号] [--at YYYY-MM-DD | --version <id>] [--toc] [--blocks <id,...>] [--full]\n示例：`lith law show 刑法 133之1 --at 2012-01-01` 或 `lith law show 民法典 --toc`".into());
        }
        match a.as_str() {
            "--toc" => {
                toc = true;
                i += 1;
                continue;
            }
            "--full" => {
                full = true;
                i += 1;
                continue;
            }
            _ => {}
        }
        if let Some((v, step)) =
            opt_eq_or_next(args, i, "--at")?.or(opt_eq_or_next(args, i, "--date")?)
        {
            at = Some(v.to_string());
            i += step;
            continue;
        }
        if let Some((v, step)) = opt_eq_or_next(args, i, "--version")? {
            version = Some(v.to_string());
            i += step;
            continue;
        }
        if let Some((v, step)) = opt_eq_or_next(args, i, "--blocks")? {
            blocks = Some(v.to_string());
            i += step;
            continue;
        }
        if a.starts_with("--") {
            return Err(LithError::Usage(format!("`lith law show` 不支持选项 {a}")));
        }
        pos.push(a.clone());
        i += 1;
    }
    if pos.len() == 1 && history::is_number_ref(&pos[0]) {
        return open_by_number(client, &pos[0], args, g);
    }
    law::run_law_show(
        client,
        law::LawShowArgs {
            positional: pos,
            at,
            version,
            toc,
            blocks,
            full,
        },
        &g.out,
    )
}

fn dispatch_law_history(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    let mut version = None;
    let mut diff = false;
    let mut pos = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "-h" || a == "--help" {
            return Ok("用法：lith law history <法规> <条号> [--version <id>] [--diff]".into());
        }
        if a == "--diff" {
            diff = true;
            i += 1;
            continue;
        }
        if let Some((v, step)) = opt_eq_or_next(args, i, "--version")? {
            version = Some(v.to_string());
            i += step;
            continue;
        }
        if a.starts_with("--") {
            return Err(LithError::Usage(format!(
                "`lith law history` 不支持选项 {a}"
            )));
        }
        pos.push(a.clone());
        i += 1;
    }
    law::run_law_history(client, &pos, version.as_deref(), diff, &g.out)
}

fn dispatch_law_docs(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    let mut role = None;
    let mut version = None;
    let mut lineage = false;
    let mut year = None;
    let mut level = None;
    let mut cause = None;
    let mut sort = None;
    let mut offset = 0usize;
    let mut limit = 10usize;
    let mut pos = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "-h" || a == "--help" {
            return Ok("用法：lith law docs <法规> <条号> [--role applied|other|all] [--version <id>] [--lineage] [--year YYYY] [--level 审级] [--cause 案由] [--sort ...] [-n N] [--offset N]".into());
        }
        if a == "--lineage" {
            lineage = true;
            i += 1;
            continue;
        }
        if let Some((v, step)) = opt_eq_or_next(args, i, "--role")? {
            role = Some(v.to_string());
            i += step;
            continue;
        }
        if let Some((v, step)) = opt_eq_or_next(args, i, "--version")? {
            version = Some(v.to_string());
            i += step;
            continue;
        }
        if let Some((v, step)) = opt_eq_or_next(args, i, "--year")? {
            year = Some(v.to_string());
            i += step;
            continue;
        }
        if let Some((v, step)) = opt_eq_or_next(args, i, "--level")? {
            level = Some(v.to_string());
            i += step;
            continue;
        }
        if let Some((v, step)) = opt_eq_or_next(args, i, "--cause")? {
            cause = Some(v.to_string());
            i += step;
            continue;
        }
        if let Some((v, step)) = opt_eq_or_next(args, i, "--sort")? {
            sort = Some(v.to_string());
            i += step;
            continue;
        }
        if let Some((v, step)) =
            opt_eq_or_next(args, i, "-n")?.or(opt_eq_or_next(args, i, "--limit")?)
        {
            limit = parse_usize(v, "--limit")?;
            i += step;
            continue;
        }
        if let Some((v, step)) = opt_eq_or_next(args, i, "--offset")? {
            offset = parse_usize(v, "--offset")?;
            i += step;
            continue;
        }
        if a.starts_with("--") {
            return Err(LithError::Usage(format!("`lith law docs` 不支持选项 {a}")));
        }
        pos.push(a.clone());
        i += 1;
    }
    law::run_law_docs(
        client,
        law::LawDocsArgs {
            positional: pos,
            role,
            version,
            lineage,
            year,
            level,
            cause,
            sort,
            offset,
            limit,
        },
        &g.out,
    )
}

fn dispatch_law_related(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    let mut version = None;
    let mut pos = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "-h" || a == "--help" {
            return Ok("用法：lith law related <法规> <条号> [--version <id>]".into());
        }
        if let Some((v, step)) = opt_eq_or_next(args, i, "--version")? {
            version = Some(v.to_string());
            i += step;
            continue;
        }
        if a.starts_with("--") {
            return Err(LithError::Usage(format!(
                "`lith law related` 不支持选项 {a}"
            )));
        }
        pos.push(a.clone());
        i += 1;
    }
    law::run_law_related(client, &pos, version.as_deref(), &g.out)
}

fn dispatch_law_stats(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    let mut by = None;
    let mut limit = 20usize;
    let mut pos = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "-h" || a == "--help" {
            return Ok("用法：lith law stats <条文>... [--by year,level,c1,c2] [-n N]\n1条：适用文书分布；2–3条：逐年适用趋势对比（如 `lith law stats 民法典 577 584 合同法 107`）。".into());
        }
        if let Some((v, step)) = opt_eq_or_next(args, i, "--by")? {
            by = Some(v.to_string());
            i += step;
            continue;
        }
        if let Some((v, step)) =
            opt_eq_or_next(args, i, "-n")?.or(opt_eq_or_next(args, i, "--limit")?)
        {
            limit = parse_usize(v, "--limit")?;
            i += step;
            continue;
        }
        if a.starts_with("--") {
            return Err(LithError::Usage(format!("`lith law stats` 不支持选项 {a}")));
        }
        pos.push(a.clone());
        i += 1;
    }
    law::run_law_stats(client, &pos, by.as_deref(), limit, &g.out)
}

// ---------- `lith auth` ----------

fn dispatch_auth(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        return Ok("用法：lith auth <login|logout|status>\n  login [--device] [--code <访问码>] [--force] [--no-browser]\n  logout\n  status".into());
    }
    match args[0].as_str() {
        "login" => {
            let mut device = false;
            let mut code = None;
            let mut force = false;
            let mut no_browser = false;
            let mut i = 1;
            while i < args.len() {
                let a = &args[i];
                match a.as_str() {
                    "-h" | "--help" => return Ok("用法：lith auth login [--device] [--code <访问码>] [--force] [--no-browser]".into()),
                    "--device" => { device = true; i += 1; }
                    "--force" => { force = true; i += 1; }
                    "--no-browser" => { no_browser = true; i += 1; }
                    _ => {
                        if let Some((v, step)) = opt_eq_or_next(args, i, "--code")? {
                            code = Some(v.to_string());
                            i += step;
                        } else {
                            return Err(LithError::Usage(format!("`lith auth login` 不支持参数 {a}")));
                        }
                    }
                }
            }
            auth::run_login(client, device, code.as_deref(), force, no_browser, &g.out)
        }
        "logout" => auth::run_logout(&g.out),
        "status" => auth::run_status(client, &g.out),
        other => Err(LithError::Usage(format!(
            "未知子命令 `lith auth {other}`；可用：login、logout、status"
        ))),
    }
}

// ---------- `lith api` ----------

fn dispatch_api(client: &Client, args: &[String], g: &GlobalArgs) -> Result<String> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        return Ok("用法：lith api <GET|POST> <路径> [-q k=v]... [--data <JSON>]\n示例：`lith api GET /health` 或 `lith api GET /facets -q q=砍头息 -q dims=f_year`".into());
    }
    let mut query_pairs = Vec::new();
    let mut body = None;
    let mut pos = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some((v, step)) =
            opt_eq_or_next(args, i, "-q")?.or(opt_eq_or_next(args, i, "--query")?)
        {
            let (k, val) = v
                .split_once('=')
                .ok_or_else(|| LithError::Usage(format!("查询参数应为 key=value：{v}")))?;
            query_pairs.push((k.to_string(), val.to_string()));
            i += step;
            continue;
        }
        if let Some((v, step)) =
            opt_eq_or_next(args, i, "--data")?.or(opt_eq_or_next(args, i, "-d")?)
        {
            body = Some(v.to_string());
            i += step;
            continue;
        }
        if a.starts_with("--") {
            return Err(LithError::Usage(format!("`lith api` 不支持选项 {a}")));
        }
        pos.push(a.clone());
        i += 1;
    }
    if pos.len() < 2 {
        return Err(LithError::Usage(
            "用法：lith api <GET|POST> <路径> [-q k=v]... [--data <JSON>]".into(),
        ));
    }
    api::run_api(
        client,
        &pos[0],
        &pos[1],
        &query_pairs,
        body.as_deref(),
        &g.out,
    )
}

#[cfg(test)]
mod tests {
    use super::wants_pager;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn pager_is_opt_in() {
        assert!(!wants_pager(&args(&["doc", "show", "1"])));
        assert!(wants_pager(&args(&["doc", "show", "1", "--pager"])));
        assert!(!wants_pager(&args(&["doc", "show", "1", "--no-pager"])));
        assert!(!wants_pager(&args(&["--pager", "doc", "show", "1", "--no-pager"])));
        assert!(wants_pager(&args(&["--no-pager", "doc", "show", "1", "--pager"])));
        assert!(!wants_pager(&args(&["search", "--", "--pager"])));
    }
}
