use crate::auth;
use crate::client::Client;
use crate::config::credentials_path;
use crate::error::Result;
use crate::project::{FieldSpec, OutputOptions};
use crate::render::emit;
use serde_json::{Value, json};

pub const AUTH_LOGIN_SPEC: FieldSpec = FieldSpec {
    command: "auth login",
    top_fields: &["logged_in", "flow", "campus", "api_base", "expires_at", "credentials_path", "note"],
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
        if !force {
            if let Some(who) = auth::check_campus_direct(client) {
                let campus_val = json!({
                    "logged_in": false,
                    "flow": "campus_direct",
                    "campus": true,
                    "api_base": client.cfg.api_base,
                    "expires_at": Value::Null,
                    "credentials_path": Value::Null,
                    "note": "当前位于北航/北师大校园网，无需登录即可直接使用 lith；如需校外使用请运行 `lith auth login --force` 或 `lith auth login --code <访问码>`。",
                    "whoami": who,
                });
                return emit(
                    &campus_val,
                    &AUTH_LOGIN_SPEC,
                    opts,
                    |v, _| {
                        format!(
                            "当前位于北航/北师大校园网（{}），无需登录即可直接使用 lith。\n如需在校外使用，请运行 `lith auth login --force` 或 `lith auth login --code <访问码>`。",
                            v["api_base"].as_str().unwrap_or("")
                        )
                    },
                    None,
                );
            }
        }
        auth::login_with_pkce(client, no_browser)?
    };

    emit(
        &val,
        &AUTH_LOGIN_SPEC,
        opts,
        |v, _| {
            let exp = v
                .get("expires_at")
                .and_then(|x| x.as_i64())
                .map(auth::format_unix_cst)
                .unwrap_or_else(|| "未知".into());
            format!(
                "登录成功（方式：{}）。\n服务端：{}\n凭证有效期至：{}\n保存位置：{}",
                v["flow"].as_str().unwrap_or(""),
                v["api_base"].as_str().unwrap_or(""),
                exp,
                v["credentials_path"].as_str().unwrap_or("")
            )
        },
        None,
    )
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
        |v, _| {
            if v["removed_file"].as_bool() == Some(true) {
                "已清除本地登录凭证。".to_string()
            } else {
                "本地没有已保存的登录凭证。".to_string()
            }
        },
        None,
    )
}

pub fn run_status(client: &Client, opts: &OutputOptions) -> Result<String> {
    if opts.list_fields {
        return Ok(AUTH_STATUS_SPEC.format_list());
    }
    let cred_path = credentials_path().ok().map(|p| p.display().to_string());
    let whoami = client.get_json("/auth/whoami", &[]);
    let (authenticated, mode, kind, campus, srv_exp) = match whoami {
        Ok(v) => (
            v.get("authenticated").and_then(|b| b.as_bool()).unwrap_or(true),
            v.get("mode").and_then(|s| s.as_str()).map(String::from),
            v.get("kind").and_then(|s| s.as_str()).map(String::from),
            v.get("campus").and_then(|b| b.as_bool()).unwrap_or(false),
            v.get("expires_at").and_then(|n| n.as_i64()),
        ),
        Err(crate::error::LithError::NotFound(_)) => {
            // 直连本机 lithica-server（无 gate.py `/auth/whoami`），改用 `/health` 探活
            (true, Some("direct".into()), Some("direct".into()), false, None)
        }
        Err(crate::error::LithError::Auth(msg)) => {
            return Err(crate::error::LithError::Auth(msg));
        }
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
        "server": health,
    });

    emit(
        &val,
        &AUTH_STATUS_SPEC,
        opts,
        |v, _| {
            let mut lines = Vec::new();
            lines.push(format!("服务端：{}", v["api_base"].as_str().unwrap_or("")));
            let mode_cn = match v["mode"].as_str().unwrap_or("") {
                "campus" => "北航/北师大校园网免登录",
                "token" => "个人访问码 / OAuth 令牌",
                "cookie" => "浏览器 Cookie",
                "direct" => "直连本地 lithica-server",
                other => other,
            };
            lines.push(format!("认证状态：已连通（{mode_cn}）"));
            if let Some(exp) = v["expires_at_cst"].as_str() {
                lines.push(format!("令牌有效期至：{exp}"));
            }
            if let Some(h) = v.get("server").filter(|x| !x.is_null()) {
                let docs = h.get("docs").and_then(|n| n.as_u64()).unwrap_or(0);
                let laws = h
                    .get("laws")
                    .and_then(|l| l.get("articles"))
                    .and_then(|n| n.as_u64())
                    .unwrap_or(0);
                let law_docs = h
                    .get("law_documents")
                    .and_then(|l| l.get("documents"))
                    .and_then(|n| n.as_u64());
                let cases = h
                    .get("cases")
                    .and_then(|c| c.get("docs"))
                    .and_then(|n| n.as_u64());
                let mut parts = vec![format!("裁判文书 {docs} 篇"), format!("法规条文 {laws} 条")];
                if let Some(ld) = law_docs {
                    parts.push(format!("整部法规 {ld} 部"));
                }
                if let Some(cs) = cases {
                    parts.push(format!("权威案例 {cs} 篇"));
                }
                lines.push(format!("库规模：{}", parts.join(" · ")));
            }
            lines.join("\n")
        },
        None,
    )
}
