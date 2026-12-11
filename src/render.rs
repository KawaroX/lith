use crate::error::Result;
use crate::project::{FieldSpec, OutputOptions, render_projected};
use crate::slice::apply_text_budget;
use crate::term::{Rich, Style, Term};
use crate::view::{Block, DistRow, Hit, Tag, View, fmt_n};
use serde_json::Value;
use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};

/// 给 AI 的文字输出默认字数预算
pub const DEFAULT_NON_TTY_BUDGET: usize = 8_000;

/// 本次输出是否按终端阅读排版（`main` 据此决定是否交给分页器）
static HUMAN_OUTPUT: AtomicBool = AtomicBool::new(false);

pub fn took_human_layout() -> bool {
    HUMAN_OUTPUT.load(Ordering::Relaxed)
}

/// 三种输出方式
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// 终端里给人读：排版、颜色、分页
    Human,
    /// 被管道或 Agent 读取：紧凑 Markdown，按预算截断
    Text,
    /// `--json` / `--jsonl` / `--raw` / `--fields`
    Data,
}

pub fn mode(opts: &OutputOptions) -> Mode {
    if opts.wants_structured() {
        Mode::Data
    } else if opts.pretty || (!opts.plain && std::io::stdout().is_terminal()) {
        Mode::Human
    } else {
        Mode::Text
    }
}

/// 统一输出：结构化走字段投影；文字输出由 `build` 描述结构，再按去向排版。
/// 文书编号：直连检索服务时是整数，经试用站网关是 13 位编码，一律当作文本处理
pub fn rid_of(v: &Value) -> String {
    match v {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => String::new(),
    }
}

pub fn emit(
    value: &Value,
    spec: &FieldSpec,
    opts: &OutputOptions,
    build: impl FnOnce(&Value) -> View,
    next_hint: Option<&str>,
) -> Result<String> {
    match mode(opts) {
        Mode::Data => render_projected(value, spec, opts),
        Mode::Human => {
            let view = build(value);
            crate::history::record(&view);
            HUMAN_OUTPUT.store(true, Ordering::Relaxed);
            let text = view.render_tty(&Term::detect());
            Ok(match opts.max_chars {
                Some(n) if !opts.no_truncate => apply_text_budget(&text, Some(n), next_hint),
                _ => text,
            })
        }
        Mode::Text => {
            let view = build(value);
            crate::history::record(&view);
            let text = view.render_md();
            let budget = if opts.no_truncate {
                None
            } else {
                Some(opts.max_chars.unwrap_or(DEFAULT_NON_TTY_BUDGET))
            };
            Ok(apply_text_budget(&text, budget, next_hint))
        }
    }
}

pub fn str_or<'a>(v: &'a Value, key: &str, fallback: &'a str) -> &'a str {
    v.get(key)
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
}

pub fn opt_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
}

/// 取字段值，空串与“未知”视为缺失
pub fn known<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    opt_str(v, key).filter(|s| *s != "未知" && *s != "其他")
}

/// 法规效力状态的标签与颜色
pub fn status_tag(status: &str) -> Option<Tag> {
    let s = status.trim();
    if s.is_empty() {
        return None;
    }
    let style = match s {
        "有效" | "现行有效" => Style::Good,
        "已修改" | "尚未施行" | "尚未生效" | "未生效" => Style::Warn,
        "已废止" | "失效" | "已失效" => Style::Bad,
        _ => Style::Dim,
    };
    Some(Tag::new(s, style))
}

/// 排序方式的中文说明
pub fn sort_label(sort: &str) -> String {
    if let Some(seed) = sort.strip_prefix("random:") {
        return format!("随机顺序（种子 {seed}）");
    }
    match sort {
        "date_desc" => "按裁判日期从新到旧",
        "date_asc" => "按裁判日期从旧到新",
        "level_desc" => "按法院层级从高到低",
        "typical" => "典型文书优先",
        "random" => "随机顺序",
        _ => "按相关度",
    }
    .into()
}

/// 文书类结果的标题
pub fn doc_title(h: &Value) -> String {
    opt_str(h, "display_title")
        .or_else(|| opt_str(h, "title"))
        .unwrap_or("（无标题）")
        .to_string()
}

/// 把服务端的检索摘要合成可读的片段。
///
/// 服务端对同一篇文书常给出位置重叠的两三段摘要（`start`/`end` 是原文码点位置），
/// 逐段列出会大段重复。这里按位置把重叠、相接的摘要拼成一段，命中词（`match_start`
/// /`match_end`）标记为 `Style::Mark`。整部法规检索的摘要是 `segments` 形式，
/// 直接按 `highlight` 标记。最多返回两段，段与段之间用“ … ”连接。
pub fn snippet_rich(hit: &Value) -> Option<Rich> {
    let arr = hit.get("snippets").and_then(|v| v.as_array())?;
    let mut pieces: Vec<Rich> = Vec::new();

    // 带原文位置的摘要
    struct Span {
        start: usize,
        end: usize,
        chars: Vec<char>,
        marks: Vec<(usize, usize)>,
    }
    let mut spans: Vec<Span> = Vec::new();
    for s in arr {
        if let Some(segs) = s.get("segments").and_then(|v| v.as_array()) {
            let mut r = Rich::new();
            for seg in segs {
                let t = seg
                    .get("text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .replace('\n', " ");
                let hl = seg
                    .get("highlight")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                r.push(t, if hl { Style::Mark } else { Style::Plain });
            }
            if !r.is_empty() {
                pieces.push(r);
            }
            continue;
        }
        let Some(text) = s.get("text").and_then(|v| v.as_str()) else {
            continue;
        };
        let chars: Vec<char> = text
            .chars()
            .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
            .collect();
        let start = s.get("start").and_then(|v| v.as_u64()).map(|x| x as usize);
        match start {
            Some(st) => {
                let end = st + chars.len();
                let mut marks = Vec::new();
                if let (Some(a), Some(b)) = (
                    s.get("match_start").and_then(|v| v.as_u64()),
                    s.get("match_end").and_then(|v| v.as_u64()),
                ) {
                    marks.push((a as usize, b as usize));
                }
                spans.push(Span {
                    start: st,
                    end,
                    chars,
                    marks,
                });
            }
            None => {
                let t: String = chars.into_iter().collect();
                if !t.trim().is_empty() {
                    pieces.push(Rich::from(t.trim().to_string()));
                }
            }
        }
    }

    spans.sort_by_key(|s| s.start);
    let mut merged: Vec<Span> = Vec::new();
    for s in spans {
        if let Some(last) = merged.last_mut()
            && s.start <= last.end
        {
            if s.end > last.end {
                let skip = last.end - s.start;
                last.chars.extend(s.chars.iter().skip(skip));
                last.end = s.end;
            }
            last.marks.extend(s.marks);
            continue;
        }
        merged.push(s);
    }
    // 每段只留命中词前后一小段：命中词前 SNIP_BEFORE 字，整段最多 SNIP_LEN 字
    const SNIP_BEFORE: usize = 16;
    const SNIP_LEN: usize = 56;
    for s in &merged {
        let first_mark = s
            .marks
            .iter()
            .map(|(a, _)| a.saturating_sub(s.start))
            .min()
            .unwrap_or(0);
        let lo = first_mark.saturating_sub(SNIP_BEFORE).min(s.chars.len());
        let hi = (lo + SNIP_LEN).min(s.chars.len());
        let mut r = Rich::new();
        if s.start + lo > 0 {
            r.push("…", Style::Dim);
        }
        let mut cur = String::new();
        let mut cur_marked = false;
        for (i, c) in s.chars.iter().enumerate().take(hi).skip(lo) {
            let pos = s.start + i;
            let marked = s.marks.iter().any(|(a, b)| pos >= *a && pos < *b);
            if marked != cur_marked && !cur.is_empty() {
                r.push(
                    std::mem::take(&mut cur),
                    if cur_marked {
                        Style::Mark
                    } else {
                        Style::Plain
                    },
                );
            }
            cur_marked = marked;
            cur.push(*c);
        }
        r.push(
            cur,
            if cur_marked {
                Style::Mark
            } else {
                Style::Plain
            },
        );
        r.push("…", Style::Dim);
        pieces.push(r);
    }

    let mut out = Rich::new();
    for (i, p) in pieces.iter().take(2).enumerate() {
        if i > 0 {
            out.push(" ", Style::Plain);
        }
        out.append(p);
    }
    (!out.is_empty()).then_some(out)
}

/// 截取前若干字（按码点），超出时加“…”
pub fn clip(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        format!("{t}…")
    } else {
        t
    }
}

/// 从检索式里取出可以在结果文字里标记的词：去掉字段前缀、引号、排除项和运算符
pub fn plain_terms(q: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tok in q.split_whitespace() {
        if tok.starts_with('-')
            || tok.starts_with("@@")
            || matches!(tok, "OR" | "AND" | "NOT" | "或" | "且" | "非")
        {
            continue;
        }
        let body = tok.rsplit([':', '：']).next().unwrap_or(tok);
        let body = body.trim_matches(|c: char| "\"“”'‘’《》()（）".contains(c));
        if body.contains("..") || body.chars().count() < 2 {
            continue;
        }
        if body.chars().all(|c| c.is_alphanumeric()) && !out.iter().any(|t| t == body) {
            out.push(body.to_string());
        }
    }
    out
}

/// 把文字中出现的检索词标记出来
pub fn mark_terms(text: &str, terms: &[String]) -> Rich {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut marked = vec![false; chars.len()];
    for t in terms {
        for (b, _) in text.match_indices(t.as_str()) {
            let start = chars.partition_point(|(i, _)| *i < b);
            for m in marked.iter_mut().skip(start).take(t.chars().count()) {
                *m = true;
            }
        }
    }
    let mut r = Rich::new();
    let mut cur = String::new();
    let mut cur_m = false;
    for ((_, c), m) in chars.iter().zip(&marked) {
        if *m != cur_m && !cur.is_empty() {
            r.push(
                std::mem::take(&mut cur),
                if cur_m { Style::Mark } else { Style::Plain },
            );
        }
        cur_m = *m;
        cur.push(*c);
    }
    r.push(cur, if cur_m { Style::Mark } else { Style::Plain });
    r
}

/// 把参数写成可以直接粘贴到 shell 的形式
pub fn shell_quote(s: &str) -> String {
    let safe = !s.is_empty()
        && s.chars()
            .all(|c| !c.is_whitespace() && !"'\"\\$`!*?[]{}()<>|&;#~".contains(c));
    if safe {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// 一行文字里的换行与多余空白压成一个空格
pub fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 裁判文书检索结果的一条
pub fn doc_hit(h: &Value, n: usize) -> Hit {
    let pkg = str_or(h, "pkg", "");
    let rid = rid_of(&h["rid"]);
    let meta = ["case_no", "court", "judge_date"]
        .iter()
        .filter_map(|k| known(h, k).map(String::from))
        .collect();
    Hit {
        n,
        title: doc_title(h),
        tag: (h["body_withheld"].as_bool() == Some(true))
            .then(|| Tag::new("正文未公开", Style::Warn)),
        id: (!pkg.is_empty()).then(|| format!("{pkg}/{rid}")),
        meta,
        body: snippet_rich(h),
        extra: Vec::new(),
    }
}

/// 权威案例检索结果的一条（`/cases/search` 的 hit）
pub fn case_hit(h: &Value, n: usize, terms: &[String]) -> Hit {
    let s = &h["summary"];
    let cid = str_or(s, "case_id", "");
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
    let preview = one_line(str_or(h, "preview", ""));
    let mut extra = Vec::new();
    if let Some(js) = h["judgments"].as_array().filter(|a| !a.is_empty()) {
        let ids: Vec<String> = js
            .iter()
            .take(3)
            .map(|j| format!("{}/{}", str_or(j, "pkg", ""), rid_of(&j["rid"])))
            .collect();
        extra.push(format!("对应裁判文书 {}", ids.join("、")));
    }
    Hit {
        n,
        title: str_or(s, "title", "（无标题）").to_string(),
        tag: opt_str(s, "category").map(|c| Tag::new(c, Style::Accent)),
        id: (!cid.is_empty()).then(|| format!("case/{cid}")),
        meta,
        body: (!preview.is_empty()).then(|| mark_terms(&clip(&preview, 100), terms)),
        extra,
    }
}

/// 统计维度的中文名
pub fn facet_dim_name(dim: &str) -> &str {
    match dim {
        "f_year" => "裁判年份",
        "f_level" => "法院层级",
        "f_prov" => "省份",
        "f_city" => "地市",
        "f_county" => "区县",
        "f_doctype" => "文书类型",
        "f_type" => "案件类型",
        "f_proc" => "审理程序",
        "f_c1" => "一级案由",
        "f_c2" => "二级案由",
        "f_c3" => "三级案由",
        "f_c4" => "四级案由",
        "f_month" => "月份",
        other => other,
    }
}

/// 把 `/facets` 的各维度排成分布。年份、月份按时间顺序全部列出，其余维度取前 `top_n` 项
pub fn facet_blocks(view: &mut View, v: &Value, top_n: usize) {
    let total = v["total"].as_u64().unwrap_or(0);
    for f in v["facets"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
        let dim = str_or(f, "dim", "");
        let mut vals: Vec<(String, u64)> = f["values"]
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
            .filter(|(_, c)| *c > 0)
            .collect();
        let n_items = vals.len();
        let shown = if dim == "f_year" || dim == "f_month" {
            vals.sort_by(|a, b| a.0.cmp(&b.0));
            n_items
        } else {
            top_n.max(1).min(n_items)
        };
        let rest: u64 = vals.iter().skip(shown).map(|x| x.1).sum();
        let rows = vals
            .iter()
            .take(shown)
            .map(|(label, count)| DistRow {
                label: label.clone(),
                count: *count,
            })
            .collect();
        view.heading(
            facet_dim_name(dim),
            Some(format!("{} 项", fmt_n(n_items as u64))),
        );
        view.push(Block::Dist {
            rows,
            total: Some(total),
        });
        if shown < n_items {
            view.push(Block::Note(Rich::styled(
                format!(
                    "其余 {} 项共 {} 篇",
                    fmt_n((n_items - shown) as u64),
                    fmt_n(rest)
                ),
                Style::Dim,
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn overlapping_snippets_merge_into_one() {
        let hit = json!({"snippets": [
            {"start": 10, "end": 16, "match_start": 12, "match_end": 15, "text": "其中砍头息为"},
            {"start": 12, "end": 19, "match_start": 12, "match_end": 15, "text": "砍头息为月利率"},
            {"start": 40, "end": 44, "match_start": 40, "match_end": 43, "text": "砍头息。"}
        ]});
        let r = snippet_rich(&hit).unwrap();
        assert_eq!(r.text(), "…其中砍头息为月利率… …砍头息。…");
        assert!(
            r.0.iter()
                .any(|(s, st)| s == "砍头息" && *st == Style::Mark)
        );
    }

    #[test]
    fn segment_snippets_keep_highlight() {
        let hit = json!({"snippets": [{"segments": [{"text": "审理", "highlight": false}, {"text": "民间借贷", "highlight": true}]}]});
        let r = snippet_rich(&hit).unwrap();
        assert_eq!(r.text(), "审理民间借贷");
        assert_eq!(r.0[1], ("民间借贷".to_string(), Style::Mark));
    }
}
