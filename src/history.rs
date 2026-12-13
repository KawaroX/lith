//! 记住上一次列出的结果：`lith doc show 3` 打开第 3 条，`lith more` 接着看下一页。
//!
//! 每次输出带编号的列表（检索结果、相关文书、类案、引用某条的文书……）时，把每条的编号和
//! 打开它要用的标识写进本机缓存目录。在终端里按窗口分开记（以启动 lith 的那个 shell 区分），
//! 两个窗口互不覆盖；没有终端的调用（脚本、AI）共用一份。只记最近一次，`LITH_NO_HISTORY=1` 关闭。

use crate::error::{LithError, Result};
use crate::view::{Block, View};
use serde_json::{Value, json};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// 一次运行的上下文：原始参数（`lith more` 据此重跑）、服务地址、下一页从第几条开始
struct Context {
    args: Vec<String>,
    api_base: String,
    next_offset: Option<usize>,
    /// 打开单篇（`doc show`、`law show`）时不记，免得盖掉检索结果
    record: bool,
}

static CONTEXT: Mutex<Option<Context>> = Mutex::new(None);

/// 最多一次打开几条（`lith doc show 1-5`）
pub const MAX_OPEN: usize = 10;

pub fn begin(args: &[String], api_base: &str) {
    if let Ok(mut c) = CONTEXT.lock() {
        *c = Some(Context {
            args: args.to_vec(),
            api_base: api_base.to_string(),
            next_offset: None,
            record: true,
        });
    }
}

/// 这次运行不更新记录（打开单篇文书或法条时）
pub fn keep_previous() {
    if let Ok(mut c) = CONTEXT.lock()
        && let Some(ctx) = c.as_mut()
    {
        ctx.record = false;
    }
}

/// 按响应里的 `total` 和本页条数记下下一页从第几条开始
pub fn note_page(val: &Value, offset: usize) {
    let total = val["total"].as_u64().unwrap_or(0) as usize;
    let shown = val["hits"].as_array().map_or(0, Vec::len);
    let next = offset + shown;
    set_next_offset((shown > 0 && next < total).then_some(next));
}

/// 列表命令在还有下一页时告诉这里下一页从第几条开始
pub fn set_next_offset(n: Option<usize>) {
    if let Ok(mut c) = CONTEXT.lock()
        && let Some(ctx) = c.as_mut()
    {
        ctx.next_offset = n;
    }
}

fn enabled() -> bool {
    std::env::var("LITH_NO_HISTORY")
        .map(|v| v.is_empty() || v == "0")
        .unwrap_or(true)
}

fn cache_dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("LITH_CACHE_DIR")
        && !d.is_empty()
    {
        return Some(PathBuf::from(d));
    }
    if cfg!(windows) {
        return std::env::var("LOCALAPPDATA")
            .ok()
            .map(|d| PathBuf::from(d).join("lith").join("cache"));
    }
    let home = std::env::var("HOME").ok().map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return home.map(|h| h.join("Library/Caches/lith"));
    }
    if let Ok(x) = std::env::var("XDG_CACHE_HOME")
        && !x.is_empty()
    {
        return Some(PathBuf::from(x).join("lith"));
    }
    home.map(|h| h.join(".cache/lith"))
}

/// 在终端里按启动 lith 的 shell 分开记；没有终端时共用一份
fn history_file() -> Option<PathBuf> {
    let dir = cache_dir()?;
    let key = if std::io::stdin().is_terminal() {
        parent_key()
    } else {
        "shared".to_string()
    };
    Some(dir.join(format!("last-{key}.json")))
}

#[cfg(unix)]
fn parent_key() -> String {
    format!("tty-{}", std::os::unix::process::parent_id())
}

#[cfg(not(unix))]
fn parent_key() -> String {
    "console".to_string()
}

/// 列表里一条结果的打开方式：按编号的形式推出
/// - `2024/…`、`case/…` → `doc show`
/// - 32 位十六进制 → 整部法规 `law show --version`
/// - 其余（如 `民法典 670`、`民法典 670 --version …`）→ `law show`
fn open_args(id: &str) -> Vec<String> {
    let id = id.trim();
    if id.contains('/') && !id.contains(' ') {
        return vec!["doc".into(), "show".into(), id.into()];
    }
    if id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return vec!["law".into(), "show".into(), "--version".into(), id.into()];
    }
    let mut v = vec!["law".to_string(), "show".to_string()];
    v.extend(id.split_whitespace().map(String::from));
    v
}

/// 把这次输出的带编号列表记下来（没有列表时不动上一次的记录）
pub fn record(view: &View) {
    if !enabled() {
        return;
    }
    let items: Vec<Value> = view
        .blocks
        .iter()
        .filter_map(|b| match b {
            Block::Hits(h) => Some(h),
            _ => None,
        })
        .flatten()
        .filter_map(|h| {
            h.id.as_ref()
                .map(|id| json!({"n": h.n, "id": id, "title": h.title}))
        })
        .collect();
    if items.is_empty() {
        return;
    }
    let Some(path) = history_file() else {
        return;
    };
    let ctx = CONTEXT.lock().ok().and_then(|c| {
        c.as_ref()
            .filter(|c| c.record)
            .map(|c| (c.args.clone(), c.api_base.clone(), c.next_offset))
    });
    let Some((args, api_base, next_offset)) = ctx else {
        return;
    };
    let data = json!({
        "args": args,
        "api_base": api_base,
        "next_offset": next_offset,
        "items": items,
    });
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
        prune(dir);
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    if std::fs::write(&tmp, data.to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// 删掉一周没用过的窗口记录
fn prune(dir: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let week = Duration::from_secs(7 * 86400);
    for e in rd.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if !(name.starts_with("last-") && name.ends_with(".json")) {
            continue;
        }
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age > week);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

struct Saved {
    args: Vec<String>,
    api_base: String,
    next_offset: Option<usize>,
    items: Vec<(usize, String, String)>,
}

fn load(api_base: &str) -> Result<Saved> {
    let none = || {
        LithError::NotFound(
            "还没有可以按编号打开的结果。先检索，例如 `lith doc search 砍头息`，再用 `lith doc show 3` 打开第 3 条。"
                .into(),
        )
    };
    if !enabled() {
        return Err(LithError::Usage(
            "已用 LITH_NO_HISTORY 关闭了结果记录，不能按编号打开。".into(),
        ));
    }
    let path = history_file().ok_or_else(none)?;
    let raw = std::fs::read_to_string(&path).map_err(|_| none())?;
    let v: Value = serde_json::from_str(&raw).map_err(|_| none())?;
    let saved = Saved {
        args: v["args"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default(),
        api_base: v["api_base"].as_str().unwrap_or("").to_string(),
        next_offset: v["next_offset"].as_u64().map(|n| n as usize),
        items: v["items"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .filter_map(|x| {
                Some((
                    x["n"].as_u64()? as usize,
                    x["id"].as_str()?.to_string(),
                    x["title"].as_str().unwrap_or("").to_string(),
                ))
            })
            .collect(),
    };
    if !saved.api_base.is_empty() && saved.api_base != api_base {
        return Err(LithError::Usage(format!(
            "上一次的结果来自 {}，现在连接的是 {api_base}，编号对不上。请重新检索。",
            saved.api_base
        )));
    }
    Ok(saved)
}

/// `3`、`1-5`、`1,3,5`、`2-4,7` 这类编号写法
pub fn is_number_ref(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_digit() || b == b'-' || b == b',')
        && s.bytes().next().is_some_and(|b| b.is_ascii_digit())
        && s.split([',', '-']).all(|p| !p.is_empty() && p.len() <= 4)
}

fn parse_numbers(s: &str) -> Result<Vec<usize>> {
    let bad = || LithError::Usage(format!("编号写法不对：{s}。例如 3、1-5、1,3,5"));
    let mut out = Vec::new();
    for part in s.split(',') {
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b): (usize, usize) =
                    (a.parse().map_err(|_| bad())?, b.parse().map_err(|_| bad())?);
                if a == 0 || b < a {
                    return Err(bad());
                }
                out.extend(a..=b);
            }
            None => out.push(part.parse().map_err(|_| bad())?),
        }
        if out.len() > MAX_OPEN {
            return Err(LithError::Usage(format!("一次最多打开 {MAX_OPEN} 条。")));
        }
    }
    out.dedup();
    Ok(out)
}

/// 按编号取出要打开的结果：每条给出打开它的参数（`doc show …` 或 `law show …`）和来源说明
pub struct Resolved {
    pub args: Vec<String>,
    pub origin: String,
}

pub fn resolve(numbers: &str, api_base: &str) -> Result<Vec<Resolved>> {
    let wanted = parse_numbers(numbers)?;
    let saved = load(api_base)?;
    let listing = display_command(&saved.args);
    let (lo, hi) = (
        saved.items.iter().map(|i| i.0).min().unwrap_or(0),
        saved.items.iter().map(|i| i.0).max().unwrap_or(0),
    );
    wanted
        .iter()
        .map(|n| {
            let (_, id, title) = saved.items.iter().find(|i| i.0 == *n).ok_or_else(|| {
                LithError::NotFound(format!(
                    "上一次 `{listing}` 列出的是第 {lo}–{hi} 条，没有第 {n} 条。"
                ))
            })?;
            Ok(Resolved {
                args: open_args(id),
                origin: format!("上一次 `{listing}` 的第 {n} 条：{title}"),
            })
        })
        .collect()
}

/// `lith more`：上一次列表的下一页
pub fn next_page_args(api_base: &str) -> Result<Vec<String>> {
    let saved = load(api_base).map_err(|e| match e {
        LithError::NotFound(_) => LithError::NotFound("还没有可以接着看的结果。".into()),
        other => other,
    })?;
    let Some(next) = saved.next_offset else {
        return Err(LithError::NotFound(format!(
            "上一次 `{}` 的结果已经全部列出，或这类结果不分页。",
            display_command(&saved.args)
        )));
    };
    let mut args = Vec::new();
    let mut i = 0;
    while i < saved.args.len() {
        let a = &saved.args[i];
        if a == "--offset" {
            i += 2;
            continue;
        }
        if a.starts_with("--offset=") {
            i += 1;
            continue;
        }
        args.push(a.clone());
        i += 1;
    }
    args.push("--offset".into());
    args.push(next.to_string());
    Ok(args)
}

/// 记录里的命令，去掉连接与输出方式的选项，只留下人能认出来的部分
fn display_command(args: &[String]) -> String {
    const WITH_VALUE: [&str; 4] = ["--api-base", "--api-prefix", "--max-chars", "--fields"];
    const FLAGS: [&str; 6] = [
        "--plain",
        "--pretty",
        "--pager",
        "--no-pager",
        "--no-truncate",
        "--strict",
    ];
    let mut out = vec!["lith".to_string()];
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if WITH_VALUE.contains(&a.as_str()) {
            i += 2;
            continue;
        }
        if FLAGS.contains(&a.as_str()) || a.starts_with("--api-") || a.starts_with("--max-chars=") {
            i += 1;
            continue;
        }
        out.push(crate::render::shell_quote(a));
        i += 1;
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_refs() {
        assert!(is_number_ref("3"));
        assert!(is_number_ref("1-5"));
        assert!(is_number_ref("1,3,5"));
        assert!(!is_number_ref("2024/123"));
        assert!(!is_number_ref("（2024）新民申1962号"));
        assert!(!is_number_ref("-3"));
        assert_eq!(parse_numbers("2-4,7").unwrap(), vec![2, 3, 4, 7]);
        assert!(parse_numbers("1-11").is_err());
        assert!(parse_numbers("5-3").is_err());
    }

    #[test]
    fn open_args_by_id_shape() {
        assert_eq!(
            open_args("2024/k3vq8x2m9tpa4"),
            ["doc", "show", "2024/k3vq8x2m9tpa4"]
        );
        assert_eq!(
            open_args("case/2024-08-2-103-008"),
            ["doc", "show", "case/2024-08-2-103-008"]
        );
        assert_eq!(
            open_args("ff808181799df4000179b0988b7717e5"),
            [
                "law",
                "show",
                "--version",
                "ff808181799df4000179b0988b7717e5"
            ]
        );
        assert_eq!(open_args("民法典 670"), ["law", "show", "民法典", "670"]);
    }

    #[test]
    fn more_replaces_offset() {
        let shown = display_command(&[
            "--api-base".into(),
            "http://x".into(),
            "doc".into(),
            "search".into(),
            "砍头 息".into(),
            "--plain".into(),
            "--pager".into(),
        ]);
        assert_eq!(shown, "lith doc search '砍头 息'");
    }
}
