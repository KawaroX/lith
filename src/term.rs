//! 终端排版的底层：显示宽度、带样式的文字、中文折行与颜色。
//!
//! 中文字符在终端里占两列，西文占一列，所以对齐和折行都按“显示宽度”计算，
//! 不按字符数。折行时中文逐字可断，西文单词尽量不断；逗号、句号、右括号等
//! 不放在行首，左括号、左引号不放在行尾（避头尾规则）。

use unicode_width::UnicodeWidthChar;

/// 文字样式。只用终端的 16 色基本色，跟随用户的配色方案，浅色和深色背景都能看清。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Style {
    #[default]
    Plain,
    Bold,
    Dim,
    /// 检索命中的词
    Mark,
    /// 可以拿去用的东西：编号、命令
    Accent,
    Good,
    Warn,
    Bad,
}

impl Style {
    fn sgr(self) -> &'static str {
        match self {
            Style::Plain => "",
            Style::Bold => "1",
            Style::Dim => "2",
            Style::Mark => "1;33",
            Style::Accent => "36",
            Style::Good => "32",
            Style::Warn => "33",
            Style::Bad => "31",
        }
    }
}

/// 当前终端的尺寸与是否着色
#[derive(Clone, Copy, Debug)]
pub struct Term {
    pub width: usize,
    pub height: usize,
    pub color: bool,
}

impl Term {
    pub fn detect() -> Term {
        let env_num = |k: &str| {
            std::env::var(k)
                .ok()
                .and_then(|v| v.trim().parse::<usize>().ok())
        };
        let (w, h) = terminal_size::terminal_size()
            .map(|(w, h)| (w.0 as usize, h.0 as usize))
            .unwrap_or_else(|| {
                (
                    env_num("COLUMNS").unwrap_or(100),
                    env_num("LINES").unwrap_or(40),
                )
            });
        Term {
            width: w.clamp(40, 400),
            height: h.max(10),
            color: color_enabled(),
        }
    }

    /// 测试用：固定宽度、不着色
    pub fn fixed(width: usize) -> Term {
        Term {
            width,
            height: 40,
            color: false,
        }
    }
}

/// 遵守 NO_COLOR 约定（https://no-color.org）与 TERM=dumb
pub fn color_enabled() -> bool {
    let no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
    let dumb = std::env::var("TERM").is_ok_and(|t| t == "dumb");
    !no_color && !dumb
}

pub fn char_width(c: char) -> usize {
    UnicodeWidthChar::width(c).unwrap_or(0)
}

pub fn str_width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

pub fn paint(s: &str, st: Style, color: bool) -> String {
    if !color || st == Style::Plain || s.is_empty() {
        s.to_string()
    } else {
        format!("\x1b[{}m{s}\x1b[0m", st.sgr())
    }
}

/// 一段带样式的文字：若干 (文字, 样式) 片段
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rich(pub Vec<(String, Style)>);

impl Rich {
    pub fn new() -> Rich {
        Rich(Vec::new())
    }

    pub fn styled(s: impl Into<String>, st: Style) -> Rich {
        let mut r = Rich::new();
        r.push(s, st);
        r
    }

    pub fn push(&mut self, s: impl Into<String>, st: Style) -> &mut Self {
        let s = s.into();
        if s.is_empty() {
            return self;
        }
        match self.0.last_mut() {
            Some((prev, pst)) if *pst == st => prev.push_str(&s),
            _ => self.0.push((s, st)),
        }
        self
    }

    pub fn append(&mut self, other: &Rich) -> &mut Self {
        for (s, st) in &other.0 {
            self.push(s.clone(), *st);
        }
        self
    }

    pub fn text(&self) -> String {
        self.0.iter().map(|(s, _)| s.as_str()).collect()
    }

    pub fn width(&self) -> usize {
        self.0.iter().map(|(s, _)| str_width(s)).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|(s, _)| s.is_empty())
    }

    pub fn render(&self, color: bool) -> String {
        self.0.iter().map(|(s, st)| paint(s, *st, color)).collect()
    }

    /// 截到指定显示宽度，超出部分用“…”代替
    pub fn truncate(&self, max_w: usize) -> Rich {
        if self.width() <= max_w {
            return self.clone();
        }
        let mut out = Rich::new();
        let mut used = 0;
        let budget = max_w.saturating_sub(1);
        'outer: for (s, st) in &self.0 {
            let mut piece = String::new();
            for c in s.chars() {
                let w = char_width(c);
                if used + w > budget {
                    out.push(piece, *st);
                    break 'outer;
                }
                used += w;
                piece.push(c);
            }
            out.push(piece, *st);
        }
        out.push("…", Style::Dim);
        out
    }
}

impl Rich {
    /// 只留第一个标记（`Style::Mark`）前 `before` 字起、共 `len` 字的一段，两端被截时加“…”
    pub fn window_around_mark(&self, before: usize, len: usize) -> Rich {
        let chars: Vec<(char, Style)> = self
            .0
            .iter()
            .flat_map(|(s, st)| s.chars().map(move |c| (c, *st)))
            .collect();
        if chars.len() <= len {
            return self.clone();
        }
        let first = chars
            .iter()
            .position(|(_, st)| *st == Style::Mark)
            .unwrap_or(0);
        let lo = first
            .saturating_sub(before)
            .min(chars.len().saturating_sub(len));
        let hi = (lo + len).min(chars.len());
        let mut r = Rich::new();
        if lo > 0 {
            r.push("…", Style::Dim);
        }
        for (c, st) in &chars[lo..hi] {
            r.push(c.to_string(), *st);
        }
        if hi < chars.len() {
            r.push("…", Style::Dim);
        }
        r
    }
}

impl From<&str> for Rich {
    fn from(s: &str) -> Rich {
        Rich::styled(s, Style::Plain)
    }
}

impl From<String> for Rich {
    fn from(s: String) -> Rich {
        Rich::styled(s, Style::Plain)
    }
}

/// 不能出现在行首的标点
fn no_line_start(c: char) -> bool {
    "，。、；：？！）」』》〉】〕”’…·%,.;:?!)]}".contains(c)
}

/// 不能出现在行尾的标点
fn no_line_end(c: char) -> bool {
    "（「『《〈【〔“‘([{".contains(c)
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(
            c,
            '_' | '-' | '.' | '/' | '@' | '#' | ':' | '%' | '=' | '&' | '?' | '+'
        )
}

#[derive(Clone, Debug)]
struct Unit {
    chars: Vec<(char, Style)>,
    w: usize,
    space: bool,
}

impl Unit {
    fn first(&self) -> Option<char> {
        self.chars.first().map(|x| x.0)
    }
    fn last(&self) -> Option<char> {
        self.chars.last().map(|x| x.0)
    }
}

fn units(r: &Rich, max_word: usize) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    let mut in_word = false;
    for (s, st) in &r.0 {
        for c in s.chars() {
            let c = if c == '\n' || c == '\t' { ' ' } else { c };
            let w = char_width(c);
            if c == ' ' {
                out.push(Unit {
                    chars: vec![(c, *st)],
                    w,
                    space: true,
                });
                in_word = false;
            } else if c.is_ascii() && is_word_char(c) {
                match out.last_mut() {
                    Some(u) if in_word && u.w < max_word => {
                        u.chars.push((c, *st));
                        u.w += w;
                    }
                    _ => {
                        out.push(Unit {
                            chars: vec![(c, *st)],
                            w,
                            space: false,
                        });
                        in_word = true;
                    }
                }
            } else {
                out.push(Unit {
                    chars: vec![(c, *st)],
                    w,
                    space: false,
                });
                in_word = false;
            }
        }
    }
    out
}

fn units_to_rich(prefix: &Rich, us: &[Unit]) -> Rich {
    let mut r = prefix.clone();
    for u in us {
        for (c, st) in &u.chars {
            r.push(c.to_string(), *st);
        }
    }
    r
}

/// 按显示宽度折行。`first` / `rest` 是首行与后续行的前缀（缩进、编号），
/// 返回的每一行都已带上前缀。
pub fn wrap(text: &Rich, first: &Rich, rest: &Rich, width: usize) -> Vec<Rich> {
    let first_w = first.width();
    let rest_w = rest.width();
    let avail = width.saturating_sub(rest_w).max(8);
    // 西文单词超过一整行时才拆开
    let us = units(text, avail);
    let mut lines: Vec<Vec<Unit>> = Vec::new();
    let mut cur: Vec<Unit> = Vec::new();
    let mut cur_w = first_w;

    for u in us {
        if u.space && cur.is_empty() {
            continue;
        }
        if cur_w + u.w > width && !cur.is_empty() {
            if u.space {
                lines.push(std::mem::take(&mut cur));
                cur_w = rest_w;
                continue;
            }
            // 避头尾：把上一行末尾的字带到下一行
            let mut carry: Vec<Unit> = Vec::new();
            if u.first().is_some_and(no_line_start) && cur.len() >= 2 {
                carry.push(cur.pop().unwrap());
            }
            while cur.len() >= 2 && cur.last().and_then(Unit::last).is_some_and(no_line_end) {
                carry.push(cur.pop().unwrap());
            }
            carry.reverse();
            while cur.last().is_some_and(|x| x.space) {
                cur.pop();
            }
            lines.push(std::mem::take(&mut cur));
            cur_w = rest_w + carry.iter().map(|x| x.w).sum::<usize>();
            cur = carry;
        }
        cur_w += u.w;
        cur.push(u);
    }
    while cur.last().is_some_and(|x| x.space) {
        cur.pop();
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
        .iter()
        .enumerate()
        .map(|(i, us)| units_to_rich(if i == 0 { first } else { rest }, us))
        .collect()
}

/// 用 Unicode 方块字符画一条比例条，`frac` 取 0..=1
pub fn bar(frac: f64, width: usize) -> String {
    const PARTS: [char; 8] = ['▏', '▎', '▍', '▌', '▋', '▊', '▉', '█'];
    let frac = frac.clamp(0.0, 1.0);
    let eighths = (frac * (width * 8) as f64).round() as usize;
    let mut s = "█".repeat(eighths / 8);
    if !eighths.is_multiple_of(8) {
        s.push(PARTS[eighths % 8 - 1]);
    }
    if s.is_empty() && frac > 0.0 {
        s.push('▏');
    }
    s
}

/// 一串数值的迷你走势图
pub fn sparkline(values: &[u64]) -> String {
    const TICKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let max = values.iter().copied().max().unwrap_or(0);
    values
        .iter()
        .map(|&v| {
            if v == 0 || max == 0 {
                ' '
            } else {
                let i = ((v as f64 / max as f64) * 7.0).round() as usize;
                TICKS[i.min(7)]
            }
        })
        .collect()
}

/// less 底部的提示行（`-Ps`）：未到末尾时显示已读百分比（已知时）和翻页按键，到末尾时显示「已到末尾」。
/// 提示行语法里 `?x…:….` 是条件，`%pB` 是底行所在位置的百分比，`\%` 是百分号本身。
const LESS_PROMPT: &str =
    "-Ps?e已到末尾　b 上一页 · q 退出:?pB%pB\\%　.空格 下一页 · b 上一页 · / 搜索 · q 退出.";

/// 把内容交给分页器（`--pager` 时调用；默认 `less -FRX`：一屏放得下就直接输出、保留颜色、退出后内容留在屏幕上）。
/// 用户没有自己配置 less（未设 `LESS`、命令里没有 `-P`）时，底部提示行写明翻页和退出的按键。
/// 分页器不可用时返回 false，由调用方直接打印。
pub fn page(text: &str) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let spec = std::env::var("LITH_PAGER")
        .ok()
        .or_else(|| std::env::var("PAGER").ok())
        .unwrap_or_else(|| {
            if cfg!(windows) {
                String::new()
            } else {
                "less -FRX".into()
            }
        });
    let mut parts = spec.split_whitespace();
    let Some(prog) = parts.next() else {
        return false;
    };
    if prog == "cat" {
        return false;
    }
    let args: Vec<&str> = parts.collect();
    let mut cmd = Command::new(prog);
    cmd.args(&args).stdin(Stdio::piped());
    if std::env::var_os("LESS").is_none() {
        cmd.env("LESS", "FRX");
        let is_less = std::path::Path::new(prog)
            .file_stem()
            .is_some_and(|s| s == "less");
        let has_prompt = args
            .iter()
            .any(|a| a.starts_with("-P") || a.starts_with("--prompt"));
        if is_less && !has_prompt {
            cmd.arg(LESS_PROMPT);
        }
    }
    let Ok(mut child) = cmd.spawn() else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        // 用户提前退出分页器时写入会失败，属正常情况
        let _ = stdin.write_all(text.as_bytes());
        let _ = stdin.write_all(b"\n");
    }
    let _ = child.wait();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str, width: usize) -> Vec<String> {
        wrap(&Rich::from(text), &Rich::new(), &Rich::new(), width)
            .iter()
            .map(Rich::text)
            .collect()
    }

    #[test]
    fn cjk_width_and_wrap() {
        assert_eq!(str_width("砍头息abc"), 9);
        let ls = lines(
            "借款的利息不得预先在本金中扣除。利息预先在本金中扣除的，应当按照实际借款数额返还借款并计算利息。",
            20,
        );
        for l in &ls {
            assert!(str_width(l) <= 20, "{l}");
        }
        assert_eq!(
            ls.concat(),
            "借款的利息不得预先在本金中扣除。利息预先在本金中扣除的，应当按照实际借款数额返还借款并计算利息。"
        );
    }

    #[test]
    fn punctuation_never_starts_a_line() {
        // 宽 10 正好在“，”前断开时，应把前一个字带下去
        let ls = lines("一二三四五，六七八九十", 10);
        assert!(ls.iter().all(|l| !l.starts_with('，')), "{ls:?}");
    }

    #[test]
    fn latin_words_stay_whole() {
        let ls = lines("运行 lith doc show 2019/7082777 查看", 16);
        assert!(ls.iter().any(|l| l.contains("2019/7082777")), "{ls:?}");
    }

    #[test]
    fn prefixes_and_truncate() {
        let ls = wrap(
            &Rich::from("甲乙丙丁戊己庚辛"),
            &Rich::from("1. "),
            &Rich::from("   "),
            9,
        );
        assert_eq!(ls[0].text(), "1. 甲乙丙");
        assert_eq!(ls[1].text(), "   丁戊己");
        assert_eq!(Rich::from("最高人民法院").truncate(7).text(), "最高人…");
    }

    #[test]
    fn bars_and_sparks() {
        assert_eq!(bar(1.0, 3), "███");
        assert_eq!(bar(0.0, 3), "");
        assert_eq!(sparkline(&[0, 5, 10]), " ▅█");
    }
}
