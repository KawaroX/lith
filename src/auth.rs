use crate::client::Client;
use crate::config::{StoredCredentials, remove_credentials, save_credentials};
use crate::error::{LithError, Result};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};
use url::Url;

const CLIENT_ID: &str = "lith-cli";

pub fn random_urlsafe(n_bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; n_bytes];
    getrandom::fill(&mut buf).map_err(|e| LithError::Internal(format!("生成随机数失败：{e}")))?;
    Ok(URL_SAFE_NO_PAD.encode(&buf))
}

pub fn pkce_s256(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

fn try_open_browser(url: &str) -> bool {
    #[cfg(target_os = "macos")]
    let res = std::process::Command::new("open").arg(url).status();
    #[cfg(target_os = "windows")]
    let res = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .status();
    #[cfg(all(unix, not(target_os = "macos")))]
    let res = std::process::Command::new("xdg-open").arg(url).status();

    matches!(res, Ok(status) if status.success())
}

/// 检查当前网络是否处于北航/北师大免登录校园网
pub fn check_campus_direct(client: &Client) -> Option<Value> {
    match client.get_json_anonymous("/auth/whoami", &[]) {
        Ok((200, v)) if v.get("authenticated").and_then(|b| b.as_bool()) == Some(true) => Some(v),
        _ => None,
    }
}

/// 方式 1：使用个人访问码直换令牌（非交互 / CI / Agent 场景）
pub fn login_with_code(client: &Client, access_code: &str) -> Result<Value> {
    let (status, body) = client.post_root_json(
        "/oauth/token",
        &json!({
            "grant_type": "urn:lithica:access_code",
            "client_id": CLIENT_ID,
            "access_code": access_code.trim(),
        }),
    )?;
    save_token_response(client, status, &body, "access_code")
}

/// 方式 2：OAuth 2.0 Device Flow（RFC 8628，适合 SSH / 无浏览器终端）
pub fn login_with_device(client: &Client) -> Result<Value> {
    let (status, dev) =
        client.post_root_json("/oauth/device", &json!({ "client_id": CLIENT_ID }))?;
    if status != 200 {
        let msg = dev
            .get("error_description")
            .or_else(|| dev.get("error"))
            .and_then(|v| v.as_str())
            .unwrap_or("发起设备授权失败");
        return Err(if status == 429 {
            LithError::Busy(msg.to_string())
        } else {
            LithError::Auth(msg.to_string())
        });
    }

    let device_code = dev
        .get("device_code")
        .and_then(|v| v.as_str())
        .ok_or_else(|| LithError::Internal("服务端未返回 device_code".into()))?;
    let user_code = dev
        .get("user_code")
        .and_then(|v| v.as_str())
        .ok_or_else(|| LithError::Internal("服务端未返回 user_code".into()))?;
    let verify_uri = dev
        .get("verification_uri")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let verify_complete = dev
        .get("verification_uri_complete")
        .and_then(|v| v.as_str())
        .unwrap_or(verify_uri);
    let expires_in = dev
        .get("expires_in")
        .and_then(|v| v.as_u64())
        .unwrap_or(300);
    let interval = dev
        .get("interval")
        .and_then(|v| v.as_u64())
        .unwrap_or(3)
        .max(1);

    eprintln!("请在浏览器打开以下地址并输入设备码完成授权：");
    eprintln!("  地址：{verify_complete}");
    eprintln!("  设备码：{user_code}");
    eprintln!("正在等待浏览器确认（有效期 {expires_in} 秒）...");

    let deadline = Instant::now() + Duration::from_secs(expires_in);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_secs(interval));
        let (st, body) = client.post_root_json(
            "/oauth/token",
            &json!({
                "grant_type": "urn:ietf:params:oauth:grant-type:device_code",
                "client_id": CLIENT_ID,
                "device_code": device_code,
            }),
        )?;
        if st == 200 {
            return save_token_response(client, st, &body, "device");
        }
        let err_code = body.get("error").and_then(|v| v.as_str()).unwrap_or("");
        match err_code {
            "authorization_pending" => continue,
            "slow_down" => {
                std::thread::sleep(Duration::from_secs(interval));
                continue;
            }
            "expired_token" => {
                return Err(LithError::Auth(
                    "设备授权码已过期，请重新运行 `lith auth login --device`".into(),
                ));
            }
            _ => {
                let desc = body
                    .get("error_description")
                    .and_then(|v| v.as_str())
                    .unwrap_or("设备授权失败");
                return Err(LithError::Auth(desc.to_string()));
            }
        }
    }
    Err(LithError::Auth("等待浏览器确认超时，请重试".into()))
}

/// 方式 3：标准 OAuth 2.0 Authorization Code + PKCE (S256)
pub fn login_with_pkce(client: &Client, no_browser: bool) -> Result<Value> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| LithError::Internal(format!("无法在本机 127.0.0.1 绑定临时回调端口：{e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| LithError::Internal(format!("读取本机回调端口失败：{e}")))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    let verifier = random_urlsafe(48)?;
    let challenge = pkce_s256(&verifier);
    let state = random_urlsafe(24)?;

    let auth_url = client.build_root_url(
        "/oauth/authorize",
        &[
            ("response_type", "code".into()),
            ("client_id", CLIENT_ID.into()),
            ("redirect_uri", redirect_uri.clone()),
            ("code_challenge", challenge),
            ("code_challenge_method", "S256".into()),
            ("state", state.clone()),
        ],
    )?;

    if !no_browser && try_open_browser(&auth_url) {
        eprintln!("已在浏览器打开授权页面，请在浏览器中完成确认...");
        eprintln!("如未自动弹出，请手动打开：{auth_url}");
    } else {
        eprintln!(
            "请在浏览器打开以下链接完成授权（无浏览器环境可改用 `lith auth login --device`）："
        );
        eprintln!("  {auth_url}");
    }

    listener
        .set_nonblocking(false)
        .map_err(|e| LithError::Internal(format!("设置回调监听失败：{e}")))?;

    let (code, got_state) = wait_for_callback(listener, Duration::from_secs(180))?;
    if got_state != state {
        return Err(LithError::Auth("回调 state 校验不一致，已取消登录".into()));
    }

    let (status, body) = client.post_root_json(
        "/oauth/token",
        &json!({
            "grant_type": "authorization_code",
            "client_id": CLIENT_ID,
            "code": code,
            "redirect_uri": redirect_uri,
            "code_verifier": verifier,
        }),
    )?;
    save_token_response(client, status, &body, "pkce")
}

fn wait_for_callback(listener: TcpListener, timeout: Duration) -> Result<(String, String)> {
    listener
        .set_nonblocking(true)
        .map_err(|e| LithError::Internal(format!("配置回调超时失败：{e}")))?;
    let deadline = Instant::now() + timeout;
    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]);
                let target = req_str
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");

                let fake = format!("http://127.0.0.1{target}");
                if let Ok(parsed) = Url::parse(&fake)
                    && parsed.path() == "/callback"
                {
                    let mut code = None;
                    let mut state = String::new();
                    for (k, v) in parsed.query_pairs() {
                        if k == "code" {
                            code = Some(v.into_owned());
                        } else if k == "state" {
                            state = v.into_owned();
                        }
                    }
                    if let Some(c) = code {
                        let html = "<!doctype html><meta charset=\"utf-8\"><title>授权完成 · 刻律 Lithica</title><body style=\"font-family:sans-serif;max-width:420px;margin:80px auto;line-height:1.6\"><h2>授权完成</h2><p>已成功登录 <strong>lith</strong> 命令行，可以关闭此页面并返回终端。</p></body>";
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            html.len(),
                            html
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                        return Ok((c, state));
                    }
                }
                let resp = "HTTP/1.1 400 Bad Request\r\nContent-Length: 11\r\nConnection: close\r\n\r\nBad Request";
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err(LithError::Auth(
                        "等待浏览器回调超时（180 秒），请重试或改用 `--device`".into(),
                    ));
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(e) => return Err(LithError::Internal(format!("接收本机回调失败：{e}"))),
        }
    }
}

fn save_token_response(client: &Client, status: u16, body: &Value, flow: &str) -> Result<Value> {
    if status != 200 {
        let msg = body
            .get("error_description")
            .or_else(|| body.get("error"))
            .and_then(|v| v.as_str())
            .unwrap_or("登录失败");
        return Err(if status == 429 {
            LithError::Busy(msg.to_string())
        } else {
            LithError::Auth(msg.to_string())
        });
    }
    let access_token = body
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| LithError::Internal("服务端未返回 access_token".into()))?
        .to_string();
    let expires_at = body.get("expires_at").and_then(|v| v.as_i64());
    let path = save_credentials(&StoredCredentials {
        api_base: Some(client.cfg.api_base.clone()),
        access_token,
        expires_at,
    })?;
    Ok(json!({
        "logged_in": true,
        "flow": flow,
        "api_base": client.cfg.api_base,
        "expires_at": expires_at,
        "credentials_path": path.display().to_string(),
    }))
}

pub fn logout() -> Result<Value> {
    let removed = remove_credentials()?;
    Ok(json!({
        "logged_out": true,
        "removed_file": removed,
    }))
}

pub fn format_unix_cst(ts: i64) -> String {
    // 简明 UTC+8 日期格式化（Howard Hinnant civil_from_days）
    let secs = ts + 8 * 3600;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02} CST")
}
