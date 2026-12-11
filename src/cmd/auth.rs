use crate::auth;
use crate::client::Client;
use crate::config::credentials_path;
use crate::error::Result;
use crate::project::{FieldSpec, OutputOptions};
use crate::render::emit;
use crate::term::Rich;
use crate::view::{Block, View, fmt_n};
use serde_json::{Value, json};

pub const AUTH_LOGIN_SPEC: FieldSpec = FieldSpec {
    command: "auth login",
    top_fields: &[
        "logged_in",
        "flow",
        "campus",
        "api_base",
        "expires_at",
        "credentials_path",
        "note",
    ],
    item_key: None,
    item_fields: &[],
    computed_fields: &[],
};

pub const AUTH_LOGOUT_SPEC: FieldSpec = FieldSpec {
    command: "auth logout",
    top_fields: &["logged_out", "removed_file"],
    item_key: None,
    item_fields: &[],
    computed_fields: &[],
};

pub const AUTH_STATUS_SPEC: FieldSpec = FieldSpec {
    command: "auth status",
    top_fields: &[
        "api_base",
        "authenticated",
        "mode",
        "kind",
        "campus",
        "token_source",
        "expires_at",
        "expires_at_cst",
        "credentials_path",
        "usage",
        "server",
    ],
    item_key: None,
    item_fields: &[],
    computed_fields: &[],
};

pub fn run_login(
    client: &Client,
    device: bool,
    code: Option<&str>,
    force: bool,
    no_browser: bool,
    opts: &OutputOptions,
) -> Result<String> {
    if opts.list_fields {
        return Ok(AUTH_LOGIN_SPEC.format_list());
    }

    let val = if let Some(c) = code {
        auth::login_with_code(client, c)?
    } else if device {
        auth::login_with_device(client)?
    } else {
        if !force && let Some(who) = auth::check_campus_direct(client) {
            let campus_val = json!({
                "logged_in": false,
                "flow": "campus_direct",
                "campus": true,
                "api_base": client.cfg.api_base,
                "expires_at": Value::Null,
                "credentials_path": Value::Null,
                "note": "当前在北航、北师大校园网内，不登录也能直接使用。",
                "whoami": who,
            });
            return emit(&campus_val, &AUTH_LOGIN_SPEC, opts, render_campus, None);
        }
        auth::login_with_pkce(client, no_browser)?
    };
    emit(&val, &AUTH_LOGIN_SPEC, opts, render_login, None)
}

fn render_campus(v: &Value) -> View {
    let mut view = View::new();
    view.title("当前在校园网内，不需要登录", None);
    view.push(Block::Fields(vec![(
        "服务地址".into(),
        Rich::from(v["api_base"].as_str().unwrap_or("").to_string()),
    )]));
    view.next(vec![
        (
            "在校外使用，先登录".into(),
            "lith auth login --force".into(),
        ),
        (
            "或者用访问码登录".into(),
            "lith auth login --code <访问码>".into(),
        ),
    ]);
    view
}

fn render_login(v: &Value) -> View {
    let mut view = View::new();
    view.title("登录成功", None);
    let flow = match v["flow"].as_str().unwrap_or("") {
        "pkce" => "浏览器授权",
        "device" => "设备码授权",
        "access_code" => "访问码",
        other => other,
    };
    let mut fields = vec![
        ("方式".to_string(), Rich::from(flow.to_string())),
        (
            "服务地址".to_string(),
            Rich::from(v["api_base"].as_str().unwrap_or("").to_string()),
        ),
    ];
    if let Some(ts) = v["expires_at"].as_i64() {
        fields.push((
            "有效期至".into(),
            Rich::from(format!("{}（北京时间）", auth::format_unix_cst(ts))),
        ));
    }
    if let Some(p) = v["credentials_path"].as_str() {
        fields.push(("凭证保存在".into(), Rich::from(p.to_string())));
    }
    view.push(Block::Fields(fields));
    view
}

pub fn run_logout(opts: &OutputOptions) -> Result<String> {
    if opts.list_fields {
        return Ok(AUTH_LOGOUT_SPEC.format_list());
    }
    let val = auth::logout()?;
    emit(
        &val,
        &AUTH_LOGOUT_SPEC,
        opts,
        |v| {
            let mut view = View::new();
            if v["removed_file"].as_bool() == Some(true) {
                view.title("已退出登录，本机保存的凭证已删除", None);
            } else {
                view.title("本机没有保存的登录凭证", None);
            }
            view
        },
        None,
    )
}

pub fn run_status(client: &Client, opts: &OutputOptions) -> Result<String> {
    if opts.list_fields {
        return Ok(AUTH_STATUS_SPEC.format_list());
    }
    let cred_path = credentials_path().ok().map(|p| p.display().to_string());
    let (authenticated, mode, kind, campus, srv_exp, usage) =
        match client.get_json("/auth/whoami", &[]) {
            Ok(v) => (
                v.get("authenticated")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(true),
                v.get("mode").and_then(|s| s.as_str()).map(String::from),
                v.get("kind").and_then(|s| s.as_str()).map(String::from),
                v.get("campus").and_then(|b| b.as_bool()).unwrap_or(false),
                v.get("expires_at").and_then(|n| n.as_i64()),
                v.get("usage").cloned().unwrap_or(Value::Null),
            ),
            // 直连 lithica-server 时没有登录网关，也就没有 `/auth/whoami`
            Err(crate::error::LithError::NotFound(_)) => (
                true,
                Some("direct".into()),
                Some("direct".into()),
                false,
                None,
                Value::Null,
            ),
            Err(e) => return Err(e),
        };

    let health = client.get_json("/health", &[]).ok();
    let expires_at = srv_exp.or(client.cfg.expires_at);
    let expires_at_cst = expires_at.map(auth::format_unix_cst);

    let val = json!({
        "api_base": client.cfg.api_base,
        "authenticated": authenticated,
        "mode": mode,
        "kind": kind,
        "campus": campus,
        "token_source": client.cfg.token_source,
        "expires_at": expires_at,
        "expires_at_cst": expires_at_cst,
        "credentials_path": cred_path,
        "usage": usage,
        "server": health,
    });

    emit(&val, &AUTH_STATUS_SPEC, opts, render_status, None)
}

/// 登录网关按身份记的当天用量：「全文 12 / 2,000 篇 · 检索 30 / 2,000 次」
fn usage_line(u: &Value) -> Option<String> {
    let part = |used: &str, limit: &str, unit: &str, name: &str| {
        let n = u[used].as_u64()?;
        Some(match u[limit].as_u64() {
            Some(l) => format!("{name} {} / {} {unit}", fmt_n(n), fmt_n(l)),
            None => format!("{name} {} {unit}（不限）", fmt_n(n)),
        })
    };
    let parts: Vec<String> = [
        part("docs", "docs_limit", "篇", "全文"),
        part("searches", "searches_limit", "次", "检索"),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| format!("{}（北京时间 0 点清零）", parts.join(" · ")))
}

fn render_status(v: &Value) -> View {
    let mut view = View::new();
    view.title("连接正常", None);
    let who = match (
        v["mode"].as_str().unwrap_or(""),
        v["kind"].as_str().unwrap_or(""),
    ) {
        ("campus", _) => "校园网内，不需要登录".to_string(),
        ("token", "master") => "已登录（管理员令牌）".to_string(),
        ("token", _) => "已登录".to_string(),
        ("cookie", _) => "已登录（浏览器）".to_string(),
        ("direct", _) => "直接连接服务，不经过登录网关".to_string(),
        (m, _) => m.to_string(),
    };
    let mut fields = vec![
        (
            "服务地址".to_string(),
            Rich::from(v["api_base"].as_str().unwrap_or("").to_string()),
        ),
        ("身份".to_string(), Rich::from(who)),
    ];
    if v["mode"].as_str() == Some("token") {
        let src = match v["token_source"].as_str() {
            Some("env") => "环境变量 LITH_TOKEN".to_string(),
            Some("file") => v["credentials_path"]
                .as_str()
                .unwrap_or("凭证文件")
                .to_string(),
            _ => String::new(),
        };
        if !src.is_empty() {
            fields.push(("令牌来自".into(), Rich::from(src)));
        }
        if let Some(exp) = v["expires_at_cst"].as_str() {
            fields.push(("有效期至".into(), Rich::from(format!("{exp}（北京时间）"))));
        }
    }
    if let Some(line) = usage_line(&v["usage"]) {
        fields.push(("今日用量".into(), Rich::from(line)));
    }
    if let Some(h) = v.get("server").filter(|x| !x.is_null()) {
        let mut parts = Vec::new();
        if let Some(n) = h["docs"].as_u64() {
            parts.push(format!("裁判文书 {} 篇", fmt_n(n)));
        }
        // 旧版服务返回 {"docs": n}，新版直接是数字
        if let Some(n) = h["cases"].as_u64().or_else(|| h["cases"]["docs"].as_u64()) {
            parts.push(format!("权威案例 {} 篇", fmt_n(n)));
        }
        let laws = &h["laws"];
        match (laws["documents"].as_u64(), laws["articles"].as_u64()) {
            (Some(d), Some(a)) => {
                parts.push(format!("法规 {} 部（条文 {} 条）", fmt_n(d), fmt_n(a)))
            }
            (None, Some(a)) => parts.push(format!("法规条文 {} 条", fmt_n(a))),
            (Some(d), None) => parts.push(format!("法规 {} 部", fmt_n(d))),
            _ => {}
        }
        if !parts.is_empty() {
            fields.push(("数据".into(), Rich::from(parts.join(" · "))));
        }
        if let Some(dv) = h["data_version"].as_str() {
            fields.push((
                "数据版本".into(),
                Rich::from(dv.chars().take(12).collect::<String>()),
            ));
        }
    }
    view.push(Block::Fields(fields));
    view
}
