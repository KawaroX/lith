use crate::config::RuntimeConfig;
use crate::error::{LithError, Result};
use serde_json::Value;
use std::time::Duration;
use url::Url;

pub struct Client {
    agent: ureq::Agent,
    pub cfg: RuntimeConfig,
    user_agent: String,
}

impl Client {
    pub fn new(cfg: RuntimeConfig) -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(90)))
            .build();
        let agent: ureq::Agent = config.into();
        let user_agent = format!(
            "lith/{} ({}/{})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        Self {
            agent,
            cfg,
            user_agent,
        }
    }

    pub fn build_api_url(&self, path: &str, params: &[(&str, String)]) -> Result<String> {
        let clean = if path.starts_with('/') {
            path.to_string()
        } else {
            format!("/{path}")
        };
        let full = if !self.cfg.api_prefix.is_empty()
            && !clean.starts_with(&format!("{}/", self.cfg.api_prefix))
            && clean != self.cfg.api_prefix
        {
            format!("{}{}{clean}", self.cfg.api_base, self.cfg.api_prefix)
        } else {
            format!("{}{clean}", self.cfg.api_base)
        };
        let mut url = Url::parse(&full)
            .map_err(|e| LithError::Usage(format!("无效的接口地址 {full}：{e}")))?;
        if !params.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (k, v) in params {
                pairs.append_pair(k, v);
            }
        }
        Ok(url.into())
    }

    pub fn build_root_url(&self, path: &str, params: &[(&str, String)]) -> Result<String> {
        let clean = if path.starts_with('/') {
            path.to_string()
        } else {
            format!("/{path}")
        };
        let full = format!("{}{clean}", self.cfg.api_base);
        let mut url =
            Url::parse(&full).map_err(|e| LithError::Usage(format!("无效的地址 {full}：{e}")))?;
        if !params.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (k, v) in params {
                pairs.append_pair(k, v);
            }
        }
        Ok(url.into())
    }

    pub fn get_json(&self, path: &str, params: &[(&str, String)]) -> Result<Value> {
        let url = self.build_api_url(path, params)?;
        let mut req = self
            .agent
            .get(&url)
            .header("User-Agent", &self.user_agent)
            .header("Accept", "application/json");
        if let Some(tok) = &self.cfg.token {
            req = req.header("Authorization", &format!("Bearer {tok}"));
        }
        let resp = req.call().map_err(map_transport_error)?;
        parse_api_response(resp, &self.cfg)
    }

    pub fn get_json_anonymous(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<(u16, Value)> {
        let url = self.build_api_url(path, params)?;
        let resp = self
            .agent
            .get(&url)
            .header("User-Agent", &self.user_agent)
            .header("Accept", "application/json")
            .call()
            .map_err(map_transport_error)?;
        read_status_and_json(resp)
    }

    pub fn post_json(&self, path: &str, params: &[(&str, String)], body: &Value) -> Result<Value> {
        let url = self.build_api_url(path, params)?;
        let mut req = self
            .agent
            .post(&url)
            .header("User-Agent", &self.user_agent)
            .header("Accept", "application/json");
        if let Some(tok) = &self.cfg.token {
            req = req.header("Authorization", &format!("Bearer {tok}"));
        }
        let payload = serde_json::to_string(body)
            .map_err(|e| LithError::Internal(format!("序列化请求体失败：{e}")))?;
        let resp = req
            .header("Content-Type", "application/json")
            .send(payload.as_str())
            .map_err(map_transport_error)?;
        parse_api_response(resp, &self.cfg)
    }

    pub fn post_bytes(
        &self,
        path: &str,
        params: &[(&str, String)],
        content_type: &str,
        body: &[u8],
    ) -> Result<Value> {
        let url = self.build_api_url(path, params)?;
        let mut req = self
            .agent
            .post(&url)
            .header("User-Agent", &self.user_agent)
            .header("Accept", "application/json")
            .header("Content-Type", content_type);
        if let Some(tok) = &self.cfg.token {
            req = req.header("Authorization", &format!("Bearer {tok}"));
        }
        let resp = req.send(body).map_err(map_transport_error)?;
        parse_api_response(resp, &self.cfg)
    }

    pub fn post_root_json(&self, path: &str, body: &Value) -> Result<(u16, Value)> {
        let url = self.build_root_url(path, &[])?;
        let payload = serde_json::to_string(body)
            .map_err(|e| LithError::Internal(format!("序列化请求体失败：{e}")))?;
        let resp = self
            .agent
            .post(&url)
            .header("User-Agent", &self.user_agent)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .send(payload.as_str())
            .map_err(map_transport_error)?;
        read_status_and_json(resp)
    }

    pub fn raw_request(
        &self,
        method: &str,
        path: &str,
        params: &[(&str, String)],
        body: Option<&str>,
    ) -> Result<Value> {
        let m = method.to_ascii_uppercase();
        match m.as_str() {
            "GET" => self.get_json(path, params),
            "POST" => {
                if let Some(raw) = body {
                    let parsed: Value = serde_json::from_str(raw)
                        .map_err(|e| LithError::Usage(format!("POST 请求体不是合法 JSON：{e}")))?;
                    self.post_json(path, params, &parsed)
                } else {
                    self.post_json(path, params, &serde_json::json!({}))
                }
            }
            other => Err(LithError::Usage(format!(
                "暂只支持 GET 或 POST，不支持 {other}"
            ))),
        }
    }
}

fn map_transport_error(err: ureq::Error) -> LithError {
    LithError::Network(format!("网络请求失败：{err}"))
}

fn read_status_and_json(mut resp: ureq::http::Response<ureq::Body>) -> Result<(u16, Value)> {
    let status = resp.status().as_u16();
    let text = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| LithError::Network(format!("读取响应失败：{e}")))?;
    let val =
        serde_json::from_str::<Value>(&text).unwrap_or_else(|_| serde_json::json!({ "raw": text }));
    Ok((status, val))
}

/// 401 的说明由客户端按本次是否带了令牌、令牌从哪来生成（登录网关的原文是写给网页用户的）
fn unauthorized_message(cfg: &crate::config::RuntimeConfig) -> String {
    match cfg.token_source {
        Some("env") => "环境变量 LITH_TOKEN 里的令牌无效或已过期。请换一个令牌，或删除这个变量后运行 `lith auth login` 登录。".into(),
        Some(_) => "保存的登录凭证已过期或已被撤销。请运行 `lith auth login` 重新登录。".into(),
        None => format!(
            "访问 {} 需要登录。不在北航、北师大校园网内时，请先运行 `lith auth login`。",
            cfg.api_base
        ),
    }
}

fn parse_api_response(
    mut resp: ureq::http::Response<ureq::Body>,
    cfg: &crate::config::RuntimeConfig,
) -> Result<Value> {
    let status = resp.status().as_u16();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let text = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| LithError::Network(format!("读取响应失败：{e}")))?;

    if (200..300).contains(&status) {
        return serde_json::from_str::<Value>(&text).map_err(|e| {
            LithError::Internal(format!("服务端返回了非 JSON 内容（HTTP {status}）：{e}"))
        });
    }

    let parsed = serde_json::from_str::<Value>(&text).ok();
    let msg = parsed
        .as_ref()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()))
        .or_else(|| {
            parsed
                .as_ref()
                .and_then(|v| v.get("error_description").and_then(|e| e.as_str()))
        })
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                format!("服务端返回 HTTP {status}")
            } else {
                let preview: String = trimmed.chars().take(200).collect();
                format!("HTTP {status}：{preview}")
            }
        });
    let code = parsed
        .as_ref()
        .and_then(|v| v.get("code").and_then(|c| c.as_str()))
        .unwrap_or("");

    Err(match status {
        400 => LithError::Usage(msg),
        401 => LithError::Auth(unauthorized_message(cfg)),
        403 => LithError::Auth(format!("没有访问权限：{msg}")),
        404 => LithError::NotFound(msg),
        429 => {
            let suffix = retry_after
                .or_else(|| {
                    parsed
                        .as_ref()
                        .and_then(|v| v.get("retry_after").and_then(|n| n.as_u64()))
                        .map(|n| n.to_string())
                })
                .map(|s| format!("（建议 {s} 秒后重试）"))
                .unwrap_or_default();
            LithError::Busy(format!("{msg}{suffix}"))
        }
        502..=504 => LithError::Busy(msg),
        _ if code == "unavailable" => LithError::Busy(msg),
        _ => LithError::Internal(msg),
    })
}

/// 构造 multipart/form-data 请求体（用于 `/search/similar/upload`）
pub fn build_multipart_file(field_name: &str, filename: &str, bytes: &[u8]) -> (String, Vec<u8>) {
    let mut rand_bytes = [0u8; 12];
    let _ = getrandom::fill(&mut rand_bytes);
    let mut boundary = String::from("----LithBoundary");
    for b in rand_bytes {
        boundary.push_str(&format!("{b:02x}"));
    }
    let safe_name = filename.replace('"', "_").replace(['\r', '\n'], "");
    let mut out = Vec::with_capacity(bytes.len() + 256);
    out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    out.extend_from_slice(
        format!(
            "Content-Disposition: form-data; name=\"{field_name}\"; filename=\"{safe_name}\"\r\n"
        )
        .as_bytes(),
    );
    out.extend_from_slice(b"Content-Type: application/octet-stream\r\n\r\n");
    out.extend_from_slice(bytes);
    out.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), out)
}
