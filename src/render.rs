use crate::error::Result;
use crate::project::{FieldSpec, OutputOptions, render_projected};
use crate::slice::apply_text_budget;
use serde_json::Value;
use std::io::IsTerminal;

/// 非终端（被 Agent / 管道捕获）默认字符预算
pub const DEFAULT_NON_TTY_BUDGET: usize = 8_000;

/// 统一输出分发器：
/// - `--json` / `--fields` / `--jsonl` / `--raw` → 走字段投影引擎
/// - 终端（TTY）且未传 `--plain` → 人类友好排版（默认不截断，除非显式传 `--max-chars`）
/// - 非终端或显式 `--plain` → 紧凑纯文本，默认 8,000 字预算截断（`--no-truncate` 可关闭）
pub fn emit(
    value: &Value,
    spec: &FieldSpec,
    opts: &OutputOptions,
    text_renderer: impl FnOnce(&Value, bool) -> String,
    next_hint: Option<&str>,
) -> Result<String> {
    if opts.wants_structured() {
        return render_projected(value, spec, opts);
    }
    let is_tty = std::io::stdout().is_terminal() && !opts.plain;
    let rendered = text_renderer(value, is_tty);
    let budget = if opts.no_truncate {
        None
    } else if let Some(n) = opts.max_chars {
        Some(n)
    } else if !is_tty {
        Some(DEFAULT_NON_TTY_BUDGET)
    } else {
        None
    };
    Ok(apply_text_budget(&rendered, budget, next_hint))
}

pub fn str_or<'a>(v: &'a Value, key: &str, fallback: &'a str) -> &'a str {
    v.get(key)
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
}

pub fn opt_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(|x| x.as_str()).filter(|s| !s.is_empty())
}

pub fn format_snippets_inline(hit: &Value) -> String {
    let Some(arr) = hit.get("snippets").and_then(|v| v.as_array()) else {
        return String::new();
    };
    let mut parts = Vec::new();
    for s in arr.iter().take(2) {
        if let Some(t) = s.get("text").and_then(|v| v.as_str()) {
            let clean = t.replace('\n', " ").trim().to_string();
            if !clean.is_empty() {
                parts.push(clean);
            }
        } else if let Some(segs) = s.get("segments").and_then(|v| v.as_array()) {
            let joined: String = segs
                .iter()
                .filter_map(|seg| seg.get("text").and_then(|v| v.as_str()))
                .collect();
            let clean = joined.replace('\n', " ").trim().to_string();
            if !clean.is_empty() {
                parts.push(clean);
            }
        }
    }
    parts.join(" | ")
}
