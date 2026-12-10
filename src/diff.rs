/// 纯 Rust 轻量文本行/句对比（供 `lith law history --diff` 使用，零外部依赖）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffOp<'a> {
    Equal(&'a str),
    Delete(&'a str),
    Insert(&'a str),
}

/// 将条文按换行与中文句号切分为适合法律条文对比的最小语义行
pub fn split_law_units(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut start = 0usize;
        for (idx, ch) in trimmed.char_indices() {
            if ch == '。' || ch == '；' {
                let end = idx + ch.len_utf8();
                let seg = trimmed[start..end].trim();
                if !seg.is_empty() {
                    out.push(seg.to_string());
                }
                start = end;
            }
        }
        if start < trimmed.len() {
            let tail = trimmed[start..].trim();
            if !tail.is_empty() {
                out.push(tail.to_string());
            }
        }
    }
    out
}

/// 标准 LCS diff
pub fn diff_lines<'a>(old: &'a [String], new: &'a [String]) -> Vec<DiffOp<'a>> {
    let n = old.len();
    let m = new.len();
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if old[i] == new[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let mut ops = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if old[i] == new[j] {
            ops.push(DiffOp::Equal(&old[i]));
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            ops.push(DiffOp::Delete(&old[i]));
            i += 1;
        } else {
            ops.push(DiffOp::Insert(&new[j]));
            j += 1;
        }
    }
    while i < n {
        ops.push(DiffOp::Delete(&old[i]));
        i += 1;
    }
    while j < m {
        ops.push(DiffOp::Insert(&new[j]));
        j += 1;
    }
    ops
}

/// 逐句对比，返回 (增删类别, 句子) 序列；两版相同时返回 None
pub fn unit_diff(old_text: &str, new_text: &str) -> Option<Vec<(crate::view::DiffKind, String)>> {
    use crate::view::DiffKind;
    let old_u = split_law_units(old_text);
    let new_u = split_law_units(new_text);
    if old_u == new_u {
        return None;
    }
    Some(
        diff_lines(&old_u, &new_u)
            .into_iter()
            .map(|op| match op {
                DiffOp::Equal(s) => (DiffKind::Same, s.to_string()),
                DiffOp::Delete(s) => (DiffKind::Del, s.to_string()),
                DiffOp::Insert(s) => (DiffKind::Add, s.to_string()),
            })
            .collect(),
    )
}

pub fn format_unit_diff(old_text: &str, new_text: &str) -> Option<String> {
    let old_u = split_law_units(old_text);
    let new_u = split_law_units(new_text);
    if old_u == new_u {
        return None;
    }
    let ops = diff_lines(&old_u, &new_u);
    let mut lines = Vec::new();
    for op in ops {
        match op {
            DiffOp::Equal(s) => lines.push(format!("  {s}")),
            DiffOp::Delete(s) => lines.push(format!("- {s}")),
            DiffOp::Insert(s) => lines.push(format!("+ {s}")),
        }
    }
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diffs_amended_article_clauses() {
        let v1 = "在道路上驾驶机动车追逐竞驶，情节恶劣的，或者在道路上醉酒驾驶机动车的，处拘役，并处罚金。";
        let v2 = "在道路上驾驶机动车，有下列情形之一的，处拘役，并处罚金：（一）追逐竞驶，情节恶劣的；（二）醉酒驾驶机动车的。";
        let diff = format_unit_diff(v1, v2).unwrap();
        assert!(diff.contains("- "));
        assert!(diff.contains("+ "));
        assert!(format_unit_diff(v1, v1).is_none());
    }
}
