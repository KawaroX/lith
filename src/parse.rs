use crate::error::{LithError, Result};

/// 文书定位标识（统一 `doc show` 入口，接受网页路径、案号、文书网编号）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocTarget {
    /// rid 直连检索服务时是整数，经试用站网关是 13 位编码
    PkgRid {
        pkg: String,
        rid: String,
    },
    Case(String),
    DocId(String),
    CaseNo(String),
}

/// 法条定位（规范化前的法规名 + 条号 + “之几”后缀）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LawArticleRef {
    pub law: String,
    pub art: u32,
    pub suf: u32,
}

impl LawArticleRef {
    pub fn display_cn(&self) -> String {
        format_article_cn(&self.law, self.art, self.suf)
    }
}

pub fn format_article_cn(law: &str, art: u32, suf: u32) -> String {
    if suf == 0 {
        format!("{law}第{art}条")
    } else {
        format!("{law}第{art}条之{}", int_to_cn_small(suf))
    }
}

fn int_to_cn_small(n: u32) -> String {
    const DIGITS: [&str; 10] = ["零", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
    if n < 10 {
        DIGITS[n as usize].to_string()
    } else if n < 20 {
        if n == 10 {
            "十".to_string()
        } else {
            format!("十{}", DIGITS[(n - 10) as usize])
        }
    } else if n < 100 {
        let tens = n / 10;
        let ones = n % 10;
        if ones == 0 {
            format!("{}十", DIGITS[tens as usize])
        } else {
            format!("{}十{}", DIGITS[tens as usize], DIGITS[ones as usize])
        }
    } else {
        n.to_string()
    }
}

/// 解析文书标识：
/// - 网页 URL `https://.../doc/2019/7082777` 或 `https://.../doc/case/<id>`
/// - 相对路径 `/doc/2019/7082777`、`2019/7082777`、`2021s/12`、`case/<id>`
/// - 32 位十六进制文书网编号 `doc_id`
/// - 案号（如 `（2019）闽0104刑初413号`）
pub fn parse_doc_target(raw: &str, force_case_no: bool, force_doc_id: bool) -> Result<DocTarget> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(LithError::Usage(
            "请提供文书标识（案号、pkg/rid、case/<编号> 或 32 位文书编号）".into(),
        ));
    }
    if force_case_no && force_doc_id {
        return Err(LithError::Usage(
            "--case-no 和 --doc-id 不能同时使用".into(),
        ));
    }
    if force_case_no {
        return Ok(DocTarget::CaseNo(trimmed.to_string()));
    }
    if force_doc_id {
        return Ok(DocTarget::DocId(trimmed.to_string()));
    }

    // 剥离完整网页地址的协议/域名与 `/doc/` 前缀
    let mut s = trimmed;
    if let Some(rest) = s
        .strip_prefix("http://")
        .or_else(|| s.strip_prefix("https://"))
        && let Some((_, path)) = rest.split_once('/')
    {
        s = path.split(['?', '#']).next().unwrap_or(path);
    }
    s = s.trim_start_matches('/');
    if let Some(rest) = s.strip_prefix("doc/") {
        s = rest;
    }

    if let Some(case_id) = s.strip_prefix("case/") {
        let cid = case_id.trim();
        if cid.is_empty() {
            return Err(LithError::Usage(
                "案例编号为空，示例：case/guiding_spc:...".into(),
            ));
        }
        return Ok(DocTarget::Case(cid.to_string()));
    }

    if let Some((pkg, rid_s)) = s.split_once('/')
        && !pkg.is_empty()
        && !rid_s.contains('/')
        && pkg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && is_rid(rid_s)
    {
        return Ok(DocTarget::PkgRid {
            pkg: pkg.to_string(),
            rid: rid_s.to_string(),
        });
    }

    if is_hex_doc_id(trimmed) {
        return Ok(DocTarget::DocId(trimmed.to_string()));
    }

    Ok(DocTarget::CaseNo(trimmed.to_string()))
}

/// 包内编号：整数，或试用站网关发出的 13 位编码（数字与小写字母）
fn is_rid(s: &str) -> bool {
    (!s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit()))
        || (s.len() == 13
            && s.bytes()
                .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase()))
}

fn is_hex_doc_id(s: &str) -> bool {
    (s.len() == 32 || s.len() == 36)
        && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        && s.bytes().filter(|b| b.is_ascii_hexdigit()).count() == 32
}

/// 解析中文数字（零一二三四五六七八九十百千）
pub fn cn2int(raw: &str) -> Option<u32> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let mut total: u32 = 0;
    let mut cur: u32 = 0;
    let mut seen = false;
    for ch in s.chars() {
        let digit = match ch {
            '零' | '〇' => Some(0),
            '一' => Some(1),
            '二' | '两' => Some(2),
            '三' => Some(3),
            '四' => Some(4),
            '五' => Some(5),
            '六' => Some(6),
            '七' => Some(7),
            '八' => Some(8),
            '九' => Some(9),
            _ => None,
        };
        if let Some(d) = digit {
            cur = d;
            seen = true;
            continue;
        }
        let unit = match ch {
            '十' => 10,
            '百' => 100,
            '千' => 1000,
            _ => return None,
        };
        if cur == 0 && !seen && unit == 10 {
            total = total.checked_add(10)?;
        } else {
            total = total.checked_add(cur.max(1).checked_mul(unit)?)?;
            cur = 0;
        }
        seen = true;
    }
    total.checked_add(cur)
}

fn parse_single_num(raw: &str) -> Option<u32> {
    let s = raw.trim().trim_start_matches('第').trim_end_matches('条');
    if s.is_empty() {
        return None;
    }
    if let Ok(n) = s.parse::<u32>() {
        return (n > 0).then_some(n);
    }
    let n = cn2int(s)?;
    (n > 0).then_some(n)
}

/// 解析条号：`577`、`133之1`、`133-1`、`第一百三十三条之一`、`第133条之一`
pub fn parse_art(raw: &str) -> Option<(u32, u32)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(n) = s.parse::<u32>() {
        return (n > 0).then_some((n, 0));
    }
    if let Some((a, b)) = s.split_once('之') {
        return Some((parse_single_num(a)?, parse_single_num(b)?));
    }
    if let Some((a, b)) = s.split_once('-')
        && a.chars().all(|c| c.is_ascii_digit())
        && b.chars().all(|c| c.is_ascii_digit())
    {
        let an: u32 = a.parse().ok()?;
        let bn: u32 = b.parse().ok()?;
        return (an > 0 && bn > 0).then_some((an, bn));
    }
    parse_single_num(s).map(|n| (n, 0))
}

/// 从单个词拆出法规名与条号：
/// 支持 `刑法第133条之一`、`刑法#133之1`、`民法典577`（不含纯条号）
pub fn split_combined_law_article(token: &str) -> Option<LawArticleRef> {
    let s = token.trim().trim_start_matches('《').trim_end_matches('》');
    if let Some((law, rest)) = s.split_once('#') {
        let law = law.trim().trim_matches(|c| c == '《' || c == '》');
        if !law.is_empty()
            && let Some((art, suf)) = parse_art(rest)
        {
            return Some(LawArticleRef {
                law: law.to_string(),
                art,
                suf,
            });
        }
    }
    if let Some(idx) = s.rfind('第') {
        let law = s[..idx].trim().trim_matches(|c| c == '《' || c == '》');
        let rest = &s[idx..];
        if !law.is_empty()
            && rest.contains('条')
            && let Some((art, suf)) = parse_art(rest)
        {
            return Some(LawArticleRef {
                law: law.to_string(),
                art,
                suf,
            });
        }
    }
    None
}

/// 解析单条法条参数：
/// - `["刑法", "133之1"]`
/// - `["刑法第133条之一"]`
/// - `["刑法#133之1"]`
pub fn parse_single_law_ref(args: &[String]) -> Result<LawArticleRef> {
    match args.len() {
        0 => Err(LithError::Usage(
            "请指定法规名与条号，例如：`刑法 133之1` 或 `刑法第133条之一`".into(),
        )),
        1 => split_combined_law_article(&args[0]).ok_or_else(|| {
            LithError::Usage(format!(
                "无法从“{}”解析条号；请写成 `刑法 133之1` 或 `刑法第133条之一`",
                args[0]
            ))
        }),
        2 => {
            let law = args[0].trim().trim_matches(|c| c == '《' || c == '》');
            if law.is_empty() {
                return Err(LithError::Usage("法规名为空".into()));
            }
            let (art, suf) = parse_art(&args[1]).ok_or_else(|| {
                LithError::Usage(format!(
                    "无法解析条号“{}”（示例：577、133之1、第一百三十三条之一）",
                    args[1]
                ))
            })?;
            Ok(LawArticleRef {
                law: law.to_string(),
                art,
                suf,
            })
        }
        _ => Err(LithError::Usage(format!(
            "参数过多：期望 `<法规> <条号>` 或 `<法规第N条>`，实际收到 {} 个参数",
            args.len()
        ))),
    }
}

/// 解析一条或多条法条（纯条号自动归到前面最近的法规名）：
/// 例如：`["民法典", "577", "584", "合同法", "107"]` -> 3 条！
/// 也支持混合单token：`["民法典第577条", "584", "合同法第107条"]`
pub fn parse_multi_law_refs(args: &[String]) -> Result<Vec<LawArticleRef>> {
    if args.is_empty() {
        return Err(LithError::Usage(
            "请至少指定一条法条，例如：`民法典 577` 或 `民法典 577 584 合同法 107`".into(),
        ));
    }
    let mut out = Vec::new();
    let mut current_law: Option<String> = None;
    for raw in args {
        let tok = raw.trim();
        if tok.is_empty() {
            continue;
        }
        if let Some(combined) = split_combined_law_article(tok) {
            current_law = Some(combined.law.clone());
            out.push(combined);
            continue;
        }
        if let Some((art, suf)) = parse_art(tok) {
            let law = current_law.clone().ok_or_else(|| {
                LithError::Usage(format!("条号“{tok}”前面缺少法规名，例如：`民法典 {tok}`"))
            })?;
            out.push(LawArticleRef { law, art, suf });
            continue;
        }
        // 不是纯条号，也不是带条号的组合词 -> 视为新的法规名
        let law = tok.trim_matches(|c| c == '《' || c == '》').to_string();
        current_law = Some(law);
    }
    if out.is_empty() {
        return Err(LithError::Usage(
            "未解析到条号；请提供 `<法规> <条号>`，例如：`民法典 577`".into(),
        ));
    }
    Ok(out)
}

/// 解析整数闭/半开区间：`0..5`、`4000..8000`、`3`（单点视为 `3..4`）、`..5`（`0..5`）
pub fn parse_range(raw: &str) -> Result<(usize, Option<usize>)> {
    let s = raw.trim();
    if let Some((a, b)) = s.split_once("..") {
        let start = if a.is_empty() {
            0
        } else {
            a.parse::<usize>()
                .map_err(|_| LithError::Usage(format!("无效的区间起点：{raw}")))?
        };
        let end = if b.is_empty() {
            None
        } else {
            let e = b
                .parse::<usize>()
                .map_err(|_| LithError::Usage(format!("无效的区间终点：{raw}")))?;
            if e < start {
                return Err(LithError::Usage(format!("区间终点不能小于起点：{raw}")));
            }
            Some(e)
        };
        return Ok((start, end));
    }
    let n = s
        .parse::<usize>()
        .map_err(|_| LithError::Usage(format!("区间应为 `起..止` 或单个非负整数：{raw}")))?;
    Ok((n, Some(n + 1)))
}

/// 案例库（`/cases/search`）检索式清洗：
/// 复刻 `web/src/lib/cases.ts` 逻辑，剥离裁判文书专用语法并记录被忽略的片段。
pub fn clean_case_query(q: &str) -> (String, Vec<String>) {
    const JUDGMENT_PREFIXES: &[&str] = &[
        "首部:",
        "诉辩:",
        "原审:",
        "查明:",
        "本院认为:",
        "主文:",
        "尾部:",
        "附录:",
        "首部：",
        "诉辩：",
        "原审：",
        "查明：",
        "本院认为：",
        "主文：",
        "尾部：",
        "附录：",
        "审级:",
        "层级:",
        "法院层级:",
        "地区:",
        "省份:",
        "地市:",
        "区县:",
        "程序:",
        "文书类型:",
        "案件类型:",
        "案由:",
        "法院:",
        "法院全名:",
        "日期:",
        "裁判日期:",
        "审级：",
        "层级：",
        "法院层级：",
        "地区：",
        "省份：",
        "地市：",
        "区县：",
        "程序：",
        "文书类型：",
        "案件类型：",
        "案由：",
        "法院：",
        "法院全名：",
        "日期：",
        "裁判日期：",
        "head:",
        "s_claims:",
        "s_lower:",
        "s_facts:",
        "s_reason:",
        "s_judg:",
        "s_tail:",
        "s_appx:",
        "s_head:",
        "s_party:",
        "s_prior:",
        "s_holding:",
        "s_appendix:",
    ];

    let mut kept = Vec::new();
    let mut ignored = Vec::new();

    for tok in split_shell_tokens(q) {
        let stripped = tok.trim_start_matches(['-', '+']);
        if stripped.starts_with("@@") || stripped.starts_with('@') {
            ignored.push(tok);
            continue;
        }
        if matches!(stripped, "/p" | "/s" | "AND" | "OR" | "NOT") {
            ignored.push(tok);
            continue;
        }
        if stripped.contains("~句") || stripped.contains("~段") || has_tilde_distance(stripped) {
            ignored.push(tok);
            continue;
        }
        if let Some(pref) = JUDGMENT_PREFIXES.iter().find(|p| stripped.starts_with(**p)) {
            let rest = &stripped[pref.len()..];
            // 如果是段落限定（如 本院认为:"砍头息"），保留词但报告段落限定被忽略；
            // 如果是分面/法院/案由/日期筛选，整项忽略
            let is_section = matches!(
                *pref,
                "首部:"
                    | "诉辩:"
                    | "原审:"
                    | "查明:"
                    | "本院认为:"
                    | "主文:"
                    | "尾部:"
                    | "附录:"
                    | "首部："
                    | "诉辩："
                    | "原审："
                    | "查明："
                    | "本院认为："
                    | "主文："
                    | "尾部："
                    | "附录："
                    | "head:"
                    | "s_claims:"
                    | "s_lower:"
                    | "s_facts:"
                    | "s_reason:"
                    | "s_judg:"
                    | "s_tail:"
                    | "s_appx:"
                    | "s_head:"
                    | "s_party:"
                    | "s_prior:"
                    | "s_holding:"
                    | "s_appendix:"
            );
            if is_section && !rest.is_empty() {
                ignored.push(pref.trim_end_matches([':', '：']).to_string() + ":");
                kept.push(rest.trim_matches('"').to_string());
            } else {
                ignored.push(tok);
            }
            continue;
        }
        kept.push(tok);
    }

    (kept.join(" "), ignored)
}

fn has_tilde_distance(s: &str) -> bool {
    if let Some((_, right)) = s.split_once('~') {
        !right.is_empty() && right.chars().take_while(|c| c.is_ascii_digit()).count() > 0
    } else {
        false
    }
}

fn split_shell_tokens(q: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in q.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                cur.push(ch);
            }
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

pub const COMBINED_CASE_CATEGORIES: &str = "指导性案例,公报案例,参考案例,典型案例,典型案例合辑";

/// 标准化 `--type` 案例类型参数，返回 `(category_opt, exclude_opt)`（与 `web/src/lib/cases.ts` 严格一致）
pub fn parse_case_type(raw: &str) -> Result<(Option<&'static str>, Option<&'static str>)> {
    match raw.trim() {
        "指导性案例" | "指导性" | "guiding" => Ok((Some("指导性案例"), None)),
        "公报案例" | "公报" | "gazette" => Ok((Some("公报案例"), None)),
        "参考案例" | "参考" | "reference" => Ok((Some("参考案例"), None)),
        "典型案例" | "典型" | "typical" => Ok((Some("典型案例,典型案例合辑"), None)),
        "其他资料" | "其他" | "other" => Ok((None, Some(COMBINED_CASE_CATEGORIES))),
        "权威案例" | "全部" | "all" => Ok((Some(COMBINED_CASE_CATEGORIES), None)),
        other => Err(LithError::Usage(format!(
            "未知的案例类型“{other}”；可选：指导性案例、公报案例、参考案例、典型案例、其他资料、权威案例"
        ))),
    }
}

/// 公历日期与 1970-01-01 起的天数互换（Howard Hinnant 的 days_from_civil / civil_from_days）
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// `YYYY-MM-DD` 的前一天
pub fn prev_day(date: &str) -> Option<String> {
    let mut it = date.trim().splitn(3, '-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    let d: i64 = it.next()?.get(..2)?.parse().ok()?;
    let (y, m, d) = civil_from_days(days_from_civil(y, m, d) - 1);
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previous_day() {
        assert_eq!(prev_day("2021-01-01").as_deref(), Some("2020-12-31"));
        assert_eq!(prev_day("2024-03-01").as_deref(), Some("2024-02-29"));
        assert_eq!(prev_day("2015-11-01").as_deref(), Some("2015-10-31"));
    }

    #[test]
    fn parses_gateway_document_codes() {
        assert_eq!(
            parse_doc_target(
                "https://lithica.kawaro.space/doc/2024/k3vq8x2m9tpa4",
                false,
                false
            )
            .unwrap(),
            DocTarget::PkgRid {
                pkg: "2024".into(),
                rid: "k3vq8x2m9tpa4".into()
            }
        );
        // 不是 13 位编码也不是整数的，按案号处理
        assert!(matches!(
            parse_doc_target("2024/abc", false, false).unwrap(),
            DocTarget::CaseNo(_)
        ));
    }

    #[test]
    fn parses_doc_targets() {
        assert_eq!(
            parse_doc_target("2019/7082777", false, false).unwrap(),
            DocTarget::PkgRid {
                pkg: "2019".into(),
                rid: "7082777".into()
            }
        );
        assert_eq!(
            parse_doc_target("https://lithica.kawaro.space/doc/2021s/42", false, false).unwrap(),
            DocTarget::PkgRid {
                pkg: "2021s".into(),
                rid: "42".into()
            }
        );
        assert_eq!(
            parse_doc_target("case/guiding_spc:1", false, false).unwrap(),
            DocTarget::Case("guiding_spc:1".into())
        );
        assert_eq!(
            parse_doc_target(
                "https://lithica.kawaro.space/doc/case/guiding_spc:1",
                false,
                false
            )
            .unwrap(),
            DocTarget::Case("guiding_spc:1".into())
        );
        assert_eq!(
            parse_doc_target("0123456789abcdef0123456789abcdef", false, false).unwrap(),
            DocTarget::DocId("0123456789abcdef0123456789abcdef".into())
        );
        assert_eq!(
            parse_doc_target("（2019）闽0104刑初413号", false, false).unwrap(),
            DocTarget::CaseNo("（2019）闽0104刑初413号".into())
        );
    }

    #[test]
    fn parses_multi_law_refs_with_grouping() {
        let args: Vec<String> = ["民法典", "577", "584", "合同法", "107"]
            .into_iter()
            .map(String::from)
            .collect();
        let refs = parse_multi_law_refs(&args).unwrap();
        assert_eq!(
            refs,
            vec![
                LawArticleRef {
                    law: "民法典".into(),
                    art: 577,
                    suf: 0
                },
                LawArticleRef {
                    law: "民法典".into(),
                    art: 584,
                    suf: 0
                },
                LawArticleRef {
                    law: "合同法".into(),
                    art: 107,
                    suf: 0
                },
            ]
        );

        let single = parse_single_law_ref(&["刑法第133条之一".into()]).unwrap();
        assert_eq!(
            single,
            LawArticleRef {
                law: "刑法".into(),
                art: 133,
                suf: 1
            }
        );
        assert_eq!(single.display_cn(), "刑法第133条之一");
    }

    #[test]
    fn cleans_case_query_and_reports_ignored() {
        let (clean, ignored) =
            clean_case_query("本院认为:\"砍头息\" @@刑法#133之1 审级:高级 醉酒驾驶");
        assert_eq!(clean, "砍头息 醉酒驾驶");
        assert_eq!(ignored, vec!["本院认为:", "@@刑法#133之1", "审级:高级"]);
    }
}
