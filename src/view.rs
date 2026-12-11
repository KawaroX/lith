//! 输出的中间结构与两种文字排版。
//!
//! 每个命令把结果描述成一串 `Block`（标题、元信息、正文段落、结果列表、分布、表格……），
//! 再由两个渲染器分别排版：
//! - `render_tty`：给人在终端里读。对齐、折行、首行缩进、颜色，不用装饰符号。
//! - `render_md`：给 AI 读。紧凑的 Markdown，不缩进不对齐，省 token。
//!
//! 结构化分析用 `--json`，不经过这里。

use crate::term::{Rich, Style, Term, bar, sparkline, str_width, wrap};

#[derive(Clone, Debug)]
pub struct Tag {
    pub text: String,
    pub style: Style,
}

impl Tag {
    pub fn new(text: impl Into<String>, style: Style) -> Tag {
        Tag {
            text: text.into(),
            style,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParaKind {
    /// 正文段落，首行缩进两字
    Indent,
    /// 不缩进
    Flush,
    /// 居中（文书抬头、法规章名）
    Center,
    /// 次要说明，终端里显示为暗色
    Quiet,
    /// 靠右（文书尾部的署名、日期）
    Right,
    /// 篇章标题（编、章、节），数字为层级，1 最高
    Head(u8),
}

#[derive(Clone, Debug)]
pub struct Para {
    pub text: Rich,
    pub kind: ParaKind,
}

impl Para {
    pub fn new(text: impl Into<Rich>, kind: ParaKind) -> Para {
        Para {
            text: text.into(),
            kind,
        }
    }
}

/// 一条检索结果
#[derive(Clone, Debug, Default)]
pub struct Hit {
    pub n: usize,
    pub title: String,
    pub tag: Option<Tag>,
    /// 打开这条结果要用的编号（如 `2019/7082777`、`case/…`、`民法典 670`）
    pub id: Option<String>,
    pub meta: Vec<String>,
    pub body: Option<Rich>,
    pub extra: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct DistRow {
    pub label: String,
    pub count: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Right,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub head: Vec<String>,
    pub align: Vec<Align>,
    pub rows: Vec<Vec<Rich>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Same,
    Del,
    Add,
}

#[derive(Clone, Debug)]
pub struct Series {
    pub label: String,
    pub values: Vec<u64>,
    pub note: String,
}

#[derive(Clone, Debug)]
pub enum Block {
    Title {
        text: String,
        tag: Option<Tag>,
    },
    Meta(Vec<String>),
    Fields(Vec<(String, Rich)>),
    Heading {
        text: String,
        aside: Option<String>,
    },
    Body(Vec<Para>),
    Hits(Vec<Hit>),
    /// 计数分布；`total` 用来算占比
    Dist {
        rows: Vec<DistRow>,
        total: Option<u64>,
    },
    Table(Table),
    Diff(Vec<(DiffKind, String)>),
    Series(Vec<Series>),
    Note(Rich),
    /// 后续可用的命令：(说明, 命令)
    Next(Vec<(String, String)>),
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub blocks: Vec<Block>,
}

impl View {
    pub fn new() -> View {
        View::default()
    }

    pub fn push(&mut self, b: Block) -> &mut Self {
        self.blocks.push(b);
        self
    }

    pub fn title(&mut self, text: impl Into<String>, tag: Option<Tag>) -> &mut Self {
        self.push(Block::Title {
            text: text.into(),
            tag,
        })
    }

    pub fn meta<I, S>(&mut self, items: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let v: Vec<String> = items
            .into_iter()
            .map(Into::into)
            .filter(|s: &String| !s.is_empty())
            .collect();
        if v.is_empty() {
            return self;
        }
        self.push(Block::Meta(v))
    }

    pub fn heading(&mut self, text: impl Into<String>, aside: Option<String>) -> &mut Self {
        self.push(Block::Heading {
            text: text.into(),
            aside,
        })
    }

    pub fn note(&mut self, text: impl Into<Rich>) -> &mut Self {
        let r: Rich = text.into();
        if r.is_empty() {
            return self;
        }
        self.push(Block::Note(r))
    }

    pub fn next(&mut self, items: Vec<(String, String)>) -> &mut Self {
        if items.is_empty() {
            return self;
        }
        self.push(Block::Next(items))
    }
}

fn no_gap(prev: &Block, cur: &Block) -> bool {
    matches!(
        (prev, cur),
        (Block::Title { .. }, Block::Meta(_))
            | (Block::Meta(_), Block::Meta(_))
            | (Block::Heading { .. }, _)
    )
}

fn pad(n: usize) -> String {
    " ".repeat(n)
}

fn dimmed(r: &Rich) -> Rich {
    Rich(
        r.0.iter()
            .map(|(s, st)| {
                (
                    s.clone(),
                    if *st == Style::Plain { Style::Dim } else { *st },
                )
            })
            .collect(),
    )
}

fn fmt_share(count: u64, total: u64) -> String {
    if total == 0 {
        return String::new();
    }
    let p = count as f64 * 100.0 / total as f64;
    if p > 0.0 && p < 0.1 {
        "<0.1%".into()
    } else {
        format!("{p:.1}%")
    }
}

// ---------------------------------------------------------------------------
// 终端排版
// ---------------------------------------------------------------------------

const MARGIN: usize = 2;
/// 正文阅读行宽（显示列），约 42 个汉字
const READ_MEASURE: usize = 84;

impl View {
    pub fn render_tty(&self, t: &Term) -> String {
        let w = t.width.min(120);
        let read = w.min(MARGIN + READ_MEASURE);
        let mut out: Vec<Rich> = Vec::new();
        let mut prev: Option<&Block> = None;
        for b in &self.blocks {
            if let Some(p) = prev
                && !no_gap(p, b)
            {
                out.push(Rich::new());
            }
            tty_block(b, w, read, &mut out);
            prev = Some(b);
        }
        let mut s: Vec<String> = out.iter().map(|r| r.render(t.color)).collect();
        while s.last().is_some_and(|l| l.is_empty()) {
            s.pop();
        }
        s.join("\n")
    }
}

fn tty_block(b: &Block, w: usize, read: usize, out: &mut Vec<Rich>) {
    let margin = Rich::from(pad(MARGIN));
    match b {
        Block::Title { text, tag } => {
            let mut r = Rich::styled(text.clone(), Style::Bold);
            if let Some(tg) = tag {
                r.push("  ", Style::Plain).push(tg.text.clone(), tg.style);
            }
            out.extend(wrap(&r, &Rich::new(), &Rich::new(), w));
        }
        Block::Meta(items) => {
            let r = Rich::styled(items.join(" · "), Style::Dim);
            out.extend(wrap(&r, &Rich::new(), &Rich::new(), w));
        }
        Block::Fields(fields) => {
            let lw = fields.iter().map(|(k, _)| str_width(k)).max().unwrap_or(0);
            for (k, v) in fields {
                let mut first = margin.clone();
                first
                    .push(k.clone(), Style::Dim)
                    .push(pad(lw - str_width(k) + 2), Style::Plain);
                let rest = Rich::from(pad(MARGIN + lw + 2));
                out.extend(wrap(v, &first, &rest, w));
            }
        }
        Block::Heading { text, aside } => {
            let mut r = Rich::styled(text.clone(), Style::Bold);
            if let Some(a) = aside {
                r.push("  ", Style::Plain).push(a.clone(), Style::Dim);
            }
            out.extend(wrap(&r, &Rich::new(), &Rich::new(), w));
        }
        Block::Body(paras) => {
            for p in paras {
                tty_para(p, read, out);
            }
        }
        Block::Hits(hits) => {
            let nw = hits
                .iter()
                .map(|h| h.n.to_string().len())
                .max()
                .unwrap_or(1);
            let indent = MARGIN + nw + 2;
            let rest = Rich::from(pad(indent));
            for (i, h) in hits.iter().enumerate() {
                if i > 0 {
                    out.push(Rich::new());
                }
                let mut first = margin.clone();
                first
                    .push(format!("{:>nw$}", h.n), Style::Dim)
                    .push("  ", Style::Plain);
                let mut title = Rich::styled(h.title.clone(), Style::Bold);
                if let Some(tg) = &h.tag {
                    title
                        .push("  ", Style::Plain)
                        .push(tg.text.clone(), tg.style);
                }
                out.extend(wrap(&title, &first, &rest, w));
                let mut meta = Rich::new();
                if let Some(id) = &h.id {
                    meta.push(id.clone(), Style::Accent);
                    if !h.meta.is_empty() {
                        meta.push(" · ", Style::Dim);
                    }
                }
                meta.push(h.meta.join(" · "), Style::Dim);
                if !meta.is_empty() {
                    out.extend(wrap(&meta, &rest, &rest, w));
                }
                if let Some(body) = &h.body
                    && !body.is_empty()
                {
                    out.extend(wrap(body, &rest, &rest, read.max(indent + 20)));
                }
                for e in &h.extra {
                    out.extend(wrap(&Rich::styled(e.clone(), Style::Dim), &rest, &rest, w));
                }
            }
        }
        Block::Dist { rows, total } => {
            let max = rows.iter().map(|r| r.count).max().unwrap_or(0);
            let cap = (w / 2).clamp(16, 44);
            let labels: Vec<Rich> = rows
                .iter()
                .map(|r| Rich::from(truncate_middle(&r.label, cap)))
                .collect();
            let lw = labels.iter().map(Rich::width).max().unwrap_or(0);
            let counts: Vec<String> = rows.iter().map(|r| fmt_n(r.count)).collect();
            let cw = counts.iter().map(|c| c.len()).max().unwrap_or(0);
            let bw = w.saturating_sub(MARGIN + lw + cw + 16).clamp(8, 24);
            for ((row, label), count) in rows.iter().zip(&labels).zip(&counts) {
                let mut r = margin.clone();
                r.append(label);
                r.push(pad(lw - label.width() + 2), Style::Plain);
                r.push(format!("{count:>cw$}"), Style::Plain)
                    .push("  ", Style::Plain);
                let frac = if max == 0 {
                    0.0
                } else {
                    row.count as f64 / max as f64
                };
                let b = bar(frac, bw);
                let bwid = str_width(&b);
                r.push(b, Style::Accent);
                if let Some(t) = total {
                    r.push(pad(bw - bwid + 2), Style::Plain)
                        .push(fmt_share(row.count, *t), Style::Dim);
                }
                out.push(r);
            }
        }
        Block::Table(t) => tty_table(t, w, out),
        Block::Diff(lines) => {
            for (k, text) in lines {
                let (mark, st) = match k {
                    DiffKind::Del => ("− ", Style::Bad),
                    DiffKind::Add => ("+ ", Style::Good),
                    DiffKind::Same => ("  ", Style::Dim),
                };
                let mut first = margin.clone();
                first.push(mark, st);
                let rest = Rich::from(pad(MARGIN + 2));
                out.extend(wrap(
                    &Rich::styled(text.clone(), st),
                    &first,
                    &rest,
                    read + 2,
                ));
            }
        }
        Block::Series(series) => {
            let lw = series
                .iter()
                .map(|s| str_width(&s.label))
                .max()
                .unwrap_or(0);
            for s in series {
                let mut r = margin.clone();
                r.push(s.label.clone(), Style::Bold)
                    .push(pad(lw - str_width(&s.label) + 2), Style::Plain);
                r.push(sparkline(&s.values), Style::Accent);
                r.push("  ", Style::Plain).push(s.note.clone(), Style::Dim);
                out.push(r);
            }
        }
        Block::Note(r) => out.extend(wrap(r, &margin, &margin, w)),
        Block::Next(items) => {
            let dw = items.iter().map(|(d, _)| str_width(d)).max().unwrap_or(0);
            for (d, cmd) in items {
                let mut r = margin.clone();
                r.push(d.clone(), Style::Dim)
                    .push(pad(dw - str_width(d) + 2), Style::Plain);
                r.push(cmd.clone(), Style::Accent);
                out.push(r);
            }
        }
    }
}

fn tty_para(p: &Para, read: usize, out: &mut Vec<Rich>) {
    let margin = Rich::from(pad(MARGIN));
    let inner = read.saturating_sub(MARGIN);
    match p.kind {
        ParaKind::Right => {
            let tw = p.text.width();
            if tw <= inner {
                let mut r = Rich::from(pad(MARGIN + inner - tw));
                r.append(&p.text);
                out.push(r);
            } else {
                out.extend(wrap(&p.text, &margin, &margin, read));
            }
        }
        ParaKind::Head(level) => {
            let st = if level <= 2 {
                Style::Bold
            } else {
                Style::Plain
            };
            let text = Rich(p.text.0.iter().map(|(s, _)| (s.clone(), st)).collect());
            tty_para(
                &Para {
                    text,
                    kind: ParaKind::Center,
                },
                read,
                out,
            );
        }
        ParaKind::Indent => {
            let mut first = margin.clone();
            first.push("　　", Style::Plain);
            out.extend(wrap(&p.text, &first, &margin, read));
        }
        ParaKind::Flush => out.extend(wrap(&p.text, &margin, &margin, read)),
        ParaKind::Quiet => out.extend(wrap(&dimmed(&p.text), &margin, &margin, read)),
        ParaKind::Center => {
            let tw = p.text.width();
            if tw <= inner {
                let mut r = Rich::from(pad(MARGIN + (inner - tw) / 2));
                r.append(&p.text);
                out.push(r);
            } else {
                out.extend(wrap(&p.text, &margin, &margin, read));
            }
        }
    }
}

fn tty_table(t: &Table, w: usize, out: &mut Vec<Rich>) {
    let mut ncol = t
        .head
        .len()
        .max(t.rows.iter().map(Vec::len).max().unwrap_or(0));
    if ncol == 0 {
        return;
    }
    let mut widths = vec![0usize; ncol];
    for (i, h) in t.head.iter().enumerate() {
        widths[i] = widths[i].max(str_width(h));
    }
    for row in &t.rows {
        for (i, c) in row.iter().enumerate() {
            widths[i] = widths[i].max(c.width());
        }
    }
    let gap = 2;
    let align = |i: usize| t.align.get(i).copied().unwrap_or(Align::Left);
    let total =
        |widths: &[usize], n: usize| MARGIN + widths[..n].iter().sum::<usize>() + gap * (n - 1);
    // 数字表（除第一列外都右对齐，如交叉统计）太宽时从右边去掉几列，不截断行名
    let full = ncol;
    if total(&widths, ncol) > w && ncol > 3 && (1..ncol).all(|i| align(i) == Align::Right) {
        while ncol > 3 && total(&widths, ncol) > w {
            ncol -= 1;
        }
    }
    // 仍然太宽时压缩最宽的一列（截断，末尾加“…”）
    if total(&widths, ncol) > w {
        let over = total(&widths, ncol) - w;
        let (wi, _) = widths[..ncol]
            .iter()
            .enumerate()
            .max_by_key(|(_, x)| **x)
            .unwrap();
        widths[wi] = widths[wi].saturating_sub(over).max(6);
    }
    let cell = |r: &mut Rich, c: &Rich, i: usize, last: bool| {
        let c = c.truncate(widths[i]);
        let space = widths[i] - c.width();
        if align(i) == Align::Right {
            r.push(pad(space), Style::Plain);
            r.append(&c);
        } else {
            r.append(&c);
            if !last {
                r.push(pad(space), Style::Plain);
            }
        }
        if !last {
            r.push(pad(gap), Style::Plain);
        }
    };
    if t.head.iter().any(|h| !h.is_empty()) {
        let mut r = Rich::from(pad(MARGIN));
        for (i, h) in t.head.iter().enumerate().take(ncol) {
            cell(
                &mut r,
                &Rich::styled(h.clone(), Style::Dim),
                i,
                i + 1 == ncol,
            );
        }
        out.push(r);
    }
    for row in &t.rows {
        let mut r = Rich::from(pad(MARGIN));
        for i in 0..ncol {
            let empty = Rich::new();
            cell(&mut r, row.get(i).unwrap_or(&empty), i, i + 1 == ncol);
        }
        out.push(r);
    }
    if ncol < full {
        let mut r = Rich::from(pad(MARGIN));
        r.push(
            format!(
                "终端宽度只够显示前 {ncol} 列，右边还有 {} 列；加 --plain 看完整的表格。",
                full - ncol
            ),
            Style::Dim,
        );
        out.push(r);
    }
}

// ---------------------------------------------------------------------------
// 给 AI 的紧凑 Markdown
// ---------------------------------------------------------------------------

impl View {
    pub fn render_md(&self) -> String {
        let mut out = String::new();
        let mut prev: Option<&Block> = None;
        for b in &self.blocks {
            if let Some(p) = prev {
                out.push_str(if no_gap(p, b) { "\n" } else { "\n\n" });
            }
            md_block(b, &mut out);
            prev = Some(b);
        }
        out.trim_end().to_string()
    }
}

fn md_block(b: &Block, out: &mut String) {
    let mut lines: Vec<String> = Vec::new();
    match b {
        Block::Title { text, tag } => {
            let tag = tag
                .as_ref()
                .map(|t| format!("（{}）", t.text))
                .unwrap_or_default();
            lines.push(format!("# {text}{tag}"));
        }
        Block::Meta(items) => lines.push(items.join(" · ")),
        Block::Fields(fields) => {
            for (k, v) in fields {
                lines.push(format!("{k}：{}", v.text()));
            }
        }
        Block::Heading { text, aside } => {
            let aside = aside
                .as_ref()
                .map(|a| format!("（{a}）"))
                .unwrap_or_default();
            lines.push(format!("## {text}{aside}"));
        }
        Block::Body(paras) => {
            for p in paras {
                match p.kind {
                    ParaKind::Head(level) => lines.push(format!(
                        "{} {}",
                        "#".repeat(level as usize + 1),
                        p.text.text()
                    )),
                    _ => lines.push(p.text.text()),
                }
            }
        }
        Block::Hits(hits) => {
            for h in hits {
                let tag = h
                    .tag
                    .as_ref()
                    .map(|t| format!("（{}）", t.text))
                    .unwrap_or_default();
                lines.push(format!("{}. {}{tag}", h.n, h.title));
                let mut meta: Vec<String> = Vec::new();
                if let Some(id) = &h.id {
                    meta.push(id.clone());
                }
                meta.extend(h.meta.iter().cloned());
                if !meta.is_empty() {
                    lines.push(format!("   {}", meta.join(" · ")));
                }
                if let Some(body) = &h.body
                    && !body.is_empty()
                {
                    lines.push(format!("   {}", body.text()));
                }
                for e in &h.extra {
                    lines.push(format!("   {e}"));
                }
            }
        }
        Block::Dist { rows, total } => {
            for r in rows {
                let share = total
                    .map(|t| format!("（{}）", fmt_share(r.count, t)))
                    .unwrap_or_default();
                lines.push(format!("{} {}{share}", r.label, fmt_n(r.count)));
            }
        }
        Block::Table(t) => {
            let esc = |s: String| s.replace('|', "\\|");
            if t.head.iter().any(|h| !h.is_empty()) {
                lines.push(format!("| {} |", t.head.join(" | ")));
                lines.push(format!(
                    "|{}|",
                    t.align
                        .iter()
                        .chain(std::iter::repeat(&Align::Left))
                        .take(t.head.len())
                        .map(|a| if *a == Align::Right { "--:" } else { "---" })
                        .collect::<Vec<_>>()
                        .join("|")
                ));
                for row in &t.rows {
                    lines.push(format!(
                        "| {} |",
                        row.iter()
                            .map(|c| esc(c.text()))
                            .collect::<Vec<_>>()
                            .join(" | ")
                    ));
                }
            } else {
                for row in &t.rows {
                    lines.push(
                        row.iter()
                            .map(|c| c.text())
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · "),
                    );
                }
            }
        }
        Block::Diff(ds) => {
            for (k, text) in ds {
                let mark = match k {
                    DiffKind::Del => "- ",
                    DiffKind::Add => "+ ",
                    DiffKind::Same => "  ",
                };
                lines.push(format!("{mark}{text}"));
            }
        }
        Block::Series(series) => {
            for s in series {
                lines.push(format!("{}：{}", s.label, s.note));
            }
        }
        Block::Note(r) => lines.push(r.text()),
        Block::Next(items) => {
            for (d, cmd) in items {
                lines.push(format!("{d}：`{cmd}`"));
            }
        }
    }
    out.push_str(&lines.join("\n"));
}

/// 从中间截断，保留开头和结尾（法条名称的条号在末尾，不能截掉）
pub fn truncate_middle(s: &str, max_w: usize) -> String {
    if str_width(s) <= max_w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let keep = max_w.saturating_sub(1);
    let tail_budget = keep / 2;
    let head_budget = keep - tail_budget;
    let mut head = String::new();
    let mut w = 0;
    for &c in &chars {
        let cw = crate::term::char_width(c);
        if w + cw > head_budget {
            break;
        }
        w += cw;
        head.push(c);
    }
    let mut tail: Vec<char> = Vec::new();
    let mut w = 0;
    for &c in chars.iter().rev() {
        let cw = crate::term::char_width(c);
        if w + cw > tail_budget {
            break;
        }
        w += cw;
        tail.push(c);
    }
    tail.reverse();
    format!("{head}…{}", tail.into_iter().collect::<String>())
}

/// 千分位：101994272 → 101,994,272
pub fn fmt_n(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// 耗时：毫秒 → “191 毫秒” / “2.4 秒”
pub fn fmt_ms(ms: f64) -> String {
    if ms >= 1000.0 {
        format!("{:.1} 秒", ms / 1000.0)
    } else {
        format!("{} 毫秒", ms.round() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 数字表太宽时从右边去掉几列并说明，行名不截断；表格里有文字列时仍压缩最宽的一列
    #[test]
    fn wide_numeric_table_drops_right_columns() {
        let mut head = vec!["地区".to_string(), "合计".to_string()];
        head.extend((2000..2020).map(|y| y.to_string()));
        let mut row = vec![Rich::from("广东省 广州市 天河区"), Rich::from("12,345")];
        row.extend((0..20).map(|_| Rich::from("1,234")));
        let mut align = vec![Align::Left];
        align.extend(std::iter::repeat_n(Align::Right, 21));
        let mut v = View::new();
        v.push(Block::Table(Table {
            head,
            align,
            rows: vec![row],
        }));
        let t = Term {
            width: 80,
            height: 40,
            color: false,
        };
        let out = v.render_tty(&t);
        assert!(out.contains("广东省 广州市 天河区"), "{out}");
        assert!(out.contains("终端宽度只够显示前"), "{out}");
        assert!(out.lines().all(|l| str_width(l) <= 80), "{out}");
    }

    fn sample() -> View {
        let mut v = View::new();
        v.title(
            "中华人民共和国刑法 第一百三十三条之一",
            Some(Tag::new("已修改", Style::Warn)),
        );
        v.meta(["2011-05-01 施行", "2015-11-01 失效"]);
        v.push(Block::Body(vec![Para::new(
            "在道路上驾驶机动车追逐竞驶，情节恶劣的，处拘役，并处罚金。",
            ParaKind::Indent,
        )]));
        v.push(Block::Dist {
            rows: vec![
                DistRow {
                    label: "2020".into(),
                    count: 2834,
                },
                DistRow {
                    label: "2021".into(),
                    count: 1000,
                },
            ],
            total: Some(11563),
        });
        v.next(vec![("沿革".into(), "lith law history 刑法 133之1".into())]);
        v
    }

    #[test]
    fn markdown_is_compact_and_plain() {
        let md = sample().render_md();
        assert!(md.starts_with("# 中华人民共和国刑法 第一百三十三条之一（已修改）\n2011-05-01 施行 · 2015-11-01 失效\n\n"));
        assert!(md.contains("2020 2,834（24.5%）"));
        assert!(md.contains("沿革：`lith law history 刑法 133之1`"));
        assert!(!md.contains("=="));
        assert!(!md.contains('\x1b'));
    }

    #[test]
    fn tty_layout_indents_and_aligns() {
        let s = sample().render_tty(&Term::fixed(60));
        assert!(!s.contains('\x1b'), "fixed() 不着色");
        assert!(s.contains("\n  　　在道路上驾驶机动车"), "{s}");
        assert!(s.contains("  2020  2,834  ") && s.contains("24.5%"), "{s}");
        for line in s.lines() {
            assert!(str_width(line) <= 60, "超宽：{line}");
        }
    }

    #[test]
    fn middle_truncation_keeps_article_number() {
        let s = truncate_middle(
            "最高人民法院关于适用中华人民共和国民事诉讼法的解释第395条",
            30,
        );
        assert!(s.ends_with("第395条"), "{s}");
        assert!(str_width(&s) <= 30);
    }

    #[test]
    fn number_format() {
        assert_eq!(fmt_n(101994272), "101,994,272");
        assert_eq!(fmt_n(999), "999");
        assert_eq!(fmt_ms(191.2), "191 毫秒");
        assert_eq!(fmt_ms(2373.0), "2.4 秒");
    }
}
