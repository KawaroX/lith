use crate::error::{LithError, Result};
use serde_json::{Map, Value};

/// 每个命令声明式注册的可用字段，供 `--list-fields` 与未知字段自愈提示使用
#[derive(Debug, Clone, Copy)]
pub struct FieldSpec {
    pub command: &'static str,
    pub top_fields: &'static [&'static str],
    pub item_key: Option<&'static str>,
    pub item_fields: &'static [&'static str],
    pub computed_fields: &'static [&'static str],
}

impl FieldSpec {
    pub fn format_list(&self) -> String {
        let mut out = format!("命令 `{}` 可用字段：\n", self.command);
        if !self.top_fields.is_empty() {
            out.push_str(&format!("  顶层字段: {}\n", self.top_fields.join(", ")));
        }
        if let Some(key) = self.item_key
            && !self.item_fields.is_empty()
        {
            out.push_str(&format!(
                "  列表条目({key}): {}\n",
                self.item_fields.join(", ")
            ));
        }
        if !self.computed_fields.is_empty() {
            out.push_str(&format!(
                "  客户端计算字段: {}\n",
                self.computed_fields.join(", ")
            ));
        }
        out.push_str("提示：可用点路径穿透对象与数组（如 `cites.law_key,cites.art`），也可用 `--jsonl` 逐行输出或 `--raw` 去引号输出标量。");
        out
    }

    pub fn is_known_top(&self, root: &str) -> bool {
        self.top_fields.contains(&root) || self.computed_fields.contains(&root)
    }

    pub fn is_known_item(&self, root: &str) -> bool {
        self.item_fields.contains(&root)
    }

    /// 校验字段列表；若不合法返回退出码 2 与可用字段清单
    pub fn validate(&self, fields: &[String]) -> Result<bool> {
        if self.top_fields.is_empty() && self.item_fields.is_empty() {
            // 动态命令（如 `lith api`）不做静态白名单限制
            return Ok(false);
        }
        let mut all_item_shorthand = self.item_key.is_some();
        for f in fields {
            let root = f.split('.').next().unwrap_or("");
            let in_top = self.is_known_top(root);
            let in_item = self.is_known_item(root);
            if !in_top && !in_item {
                return Err(LithError::Usage(format!(
                    "未知字段“{f}”。\n{}",
                    self.format_list()
                )));
            }
            if !in_item || in_top {
                all_item_shorthand = false;
            }
        }
        Ok(all_item_shorthand)
    }
}

#[derive(Debug, Clone, Default)]
pub struct OutputOptions {
    pub json: bool,
    pub fields: Vec<String>,
    pub jsonl: bool,
    pub raw: bool,
    pub list_fields: bool,
    pub plain: bool,
    /// 输出被管道读取时也按终端阅读排版
    pub pretty: bool,
    /// 终端里内容超过一屏时用分页器显示（`--pager`）
    pub pager: bool,
    pub max_chars: Option<usize>,
    pub no_truncate: bool,
}

impl OutputOptions {
    pub fn wants_structured(&self) -> bool {
        self.json || !self.fields.is_empty() || self.jsonl || self.raw
    }
}

/// 解析逗号分隔的字段列表
pub fn parse_field_list(raw: &str) -> Vec<String> {
    raw.split([',', '，'])
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect()
}

/// 根据字段列表对 JSON 值进行投影，并按 `--jsonl` / `--raw` / 标准 JSON 格式化输出
pub fn render_projected(value: &Value, spec: &FieldSpec, opts: &OutputOptions) -> Result<String> {
    let fields = &opts.fields;
    let use_shorthand = if fields.is_empty() {
        false
    } else {
        spec.validate(fields)?
    };

    if opts.jsonl {
        return render_jsonl(value, spec, fields, use_shorthand);
    }

    let projected = if fields.is_empty() {
        value.clone()
    } else if use_shorthand {
        project_list_shorthand(value, spec.item_key.unwrap(), fields)
    } else {
        project_value(value, fields)
    };

    if opts.raw {
        return render_raw(&projected, spec.item_key);
    }

    serde_json::to_string_pretty(&projected)
        .map_err(|e| LithError::Internal(format!("序列化 JSON 失败：{e}")))
}

/// 列表简写保留精简外层 `{"total": N, "<item_key>": [...]}`；
/// 若响应本身没有 `total`（例如不需要 total 的接口），则只保留 `{"<item_key>": [...]}`。
fn project_list_shorthand(value: &Value, item_key: &str, fields: &[String]) -> Value {
    let mut out = Map::new();
    if let Some(total) = value.get("total") {
        out.insert("total".to_string(), total.clone());
    }
    let items = value
        .get(item_key)
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|item| project_value(item, fields))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    out.insert(item_key.to_string(), Value::Array(items));
    Value::Object(out)
}

fn render_jsonl(
    value: &Value,
    spec: &FieldSpec,
    fields: &[String],
    use_shorthand: bool,
) -> Result<String> {
    let items: Vec<Value> = if let Some(key) = spec.item_key
        && let Some(arr) = value.get(key).and_then(|v| v.as_array())
    {
        arr.iter()
            .map(|item| {
                if fields.is_empty() {
                    item.clone()
                } else if use_shorthand {
                    project_value(item, fields)
                } else {
                    // 用户写了 `hits.pkg` 这种带前缀路径，剥掉前缀再对每条投影
                    let stripped: Vec<String> = fields
                        .iter()
                        .map(|f| f.strip_prefix(&format!("{key}.")).unwrap_or(f).to_string())
                        .collect();
                    project_value(item, &stripped)
                }
            })
            .collect()
    } else if let Some(arr) = value.as_array() {
        arr.iter()
            .map(|item| {
                if fields.is_empty() {
                    item.clone()
                } else {
                    project_value(item, fields)
                }
            })
            .collect()
    } else {
        vec![if fields.is_empty() {
            value.clone()
        } else {
            project_value(value, fields)
        }]
    };

    let mut lines = Vec::with_capacity(items.len());
    for item in items {
        let line = serde_json::to_string(&item)
            .map_err(|e| LithError::Internal(format!("序列化 JSONL 失败：{e}")))?;
        lines.push(line);
    }
    Ok(lines.join("\n"))
}

fn render_raw(projected: &Value, item_key: Option<&str>) -> Result<String> {
    if let Some(s) = scalar_to_raw(projected) {
        return Ok(s);
    }
    if let Some(obj) = projected.as_object() {
        // 单字段对象：如 {"selected_text": "..."}
        if obj.len() == 1 {
            let only = obj.values().next().unwrap();
            if let Some(s) = scalar_to_raw(only) {
                return Ok(s);
            }
            if let Some(arr) = only.as_array() {
                return array_to_raw(arr);
            }
        }
        // 列表简写包装：如 {"total": 5, "hits": [{"case_no": "..."}]}
        if let Some(k) = item_key
            && let Some(arr) = obj.get(k).and_then(|v| v.as_array())
        {
            return array_to_raw(arr);
        }
    }
    if let Some(arr) = projected.as_array() {
        return array_to_raw(arr);
    }
    Err(LithError::Usage(
        "--raw 仅适用于单个标量字段或标量数组（例如 `--fields selected_text --raw`）；多字段请改用 `--json` 或 `--jsonl`".into(),
    ))
}

fn array_to_raw(arr: &[Value]) -> Result<String> {
    let mut lines = Vec::with_capacity(arr.len());
    for item in arr {
        if let Some(s) = scalar_to_raw(item) {
            lines.push(s);
        } else if let Some(obj) = item.as_object()
            && obj.len() == 1
            && let Some(s) = scalar_to_raw(obj.values().next().unwrap())
        {
            lines.push(s);
        } else {
            return Err(LithError::Usage(
                "--raw 仅适用于单列标量输出；当前结果包含多个字段，请去掉 `--raw` 或改用 `--jsonl`"
                    .into(),
            ));
        }
    }
    Ok(lines.join("\n"))
}

fn scalar_to_raw(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Null => Some(String::new()),
        _ => None,
    }
}

/// 递归字段投影树：支持点路径穿透对象与数组（如 `cites.law_key,cites.art`）
#[derive(Default)]
struct FieldTree {
    select_all: bool,
    children: Vec<(String, FieldTree)>,
}

impl FieldTree {
    fn from_paths(paths: &[String]) -> Self {
        let mut root = FieldTree::default();
        for p in paths {
            let parts: Vec<&str> = p.split('.').filter(|s| !s.is_empty()).collect();
            if !parts.is_empty() {
                root.insert(&parts);
            }
        }
        root
    }

    fn insert(&mut self, parts: &[&str]) {
        if parts.is_empty() {
            self.select_all = true;
            return;
        }
        let head = parts[0];
        let child = if let Some((_, existing)) = self.children.iter_mut().find(|(k, _)| k == head) {
            existing
        } else {
            self.children.push((head.to_string(), FieldTree::default()));
            &mut self.children.last_mut().unwrap().1
        };
        if parts.len() == 1 {
            child.select_all = true;
        } else {
            child.insert(&parts[1..]);
        }
    }

    fn apply(&self, value: &Value) -> Value {
        if self.select_all || self.children.is_empty() {
            return value.clone();
        }
        match value {
            Value::Object(map) => {
                let mut out = Map::new();
                for (k, sub) in &self.children {
                    if let Some(v) = map.get(k) {
                        out.insert(k.clone(), sub.apply(v));
                    } else {
                        out.insert(k.clone(), Value::Null);
                    }
                }
                Value::Object(out)
            }
            Value::Array(arr) => Value::Array(arr.iter().map(|elem| self.apply(elem)).collect()),
            other => other.clone(),
        }
    }
}

pub fn project_value(value: &Value, fields: &[String]) -> Value {
    let tree = FieldTree::from_paths(fields);
    tree.apply(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SEARCH_SPEC: FieldSpec = FieldSpec {
        command: "doc search",
        top_fields: &["total", "offset", "limit", "hits"],
        item_key: Some("hits"),
        item_fields: &["pkg", "rid", "case_no", "court"],
        computed_fields: &[],
    };

    #[test]
    fn list_shorthand_preserves_total_wrapper() {
        let data = json!({
            "total": 42,
            "offset": 0,
            "limit": 2,
            "hits": [
                {"pkg": "2019", "rid": 1, "case_no": "A号", "court": "甲院", "extra": 123},
                {"pkg": "2020", "rid": 2, "case_no": "B号", "court": "乙院", "extra": 456}
            ]
        });
        let opts = OutputOptions {
            json: true,
            fields: vec!["pkg".into(), "rid".into(), "case_no".into()],
            ..Default::default()
        };
        let rendered = render_projected(&data, &SEARCH_SPEC, &opts).unwrap();
        let parsed: Value = serde_json::from_str(&rendered).unwrap();
        assert_eq!(parsed["total"], 42);
        assert_eq!(
            parsed["hits"][0],
            json!({"pkg": "2019", "rid": 1, "case_no": "A号"})
        );
        assert!(parsed.get("offset").is_none());
    }

    #[test]
    fn dot_path_maps_through_arrays() {
        let data = json!({
            "case_no": "A号",
            "cites": [
                {"law_key": "刑法", "art": 264, "effective": "2015-11-01", "reason": "ok"},
                {"law_key": "刑法", "art": 67, "effective": "2015-11-01", "reason": "ok"}
            ]
        });
        let proj = project_value(
            &data,
            &["case_no".into(), "cites.law_key".into(), "cites.art".into()],
        );
        assert_eq!(
            proj,
            json!({
                "case_no": "A号",
                "cites": [
                    {"law_key": "刑法", "art": 264},
                    {"law_key": "刑法", "art": 67}
                ]
            })
        );
    }

    #[test]
    fn jsonl_and_raw_and_unknown_field_error() {
        let data = json!({
            "total": 2,
            "hits": [
                {"pkg": "2019", "rid": 1, "case_no": "A号"},
                {"pkg": "2020", "rid": 2, "case_no": "B号"}
            ]
        });
        let jsonl = render_projected(
            &data,
            &SEARCH_SPEC,
            &OutputOptions {
                fields: vec!["pkg".into(), "case_no".into()],
                jsonl: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(jsonl.lines().count(), 2);

        let raw = render_projected(
            &data,
            &SEARCH_SPEC,
            &OutputOptions {
                fields: vec!["case_no".into()],
                raw: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(raw, "A号\nB号");

        let err = render_projected(
            &data,
            &SEARCH_SPEC,
            &OutputOptions {
                fields: vec!["caseno".into()],
                json: true,
                ..Default::default()
            },
        )
        .unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("未知字段"));
        assert!(err.to_string().contains("case_no"));
    }
}
