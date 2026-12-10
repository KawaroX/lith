use crate::error::{LithError, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

pub const DEFAULT_API_BASE: &str = "https://lithica.kawaro.space";
pub const DEFAULT_API_PREFIX: &str = "/api";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StoredCredentials {
    #[serde(default)]
    pub api_base: Option<String>,
    pub access_token: String,
    #[serde(default)]
    pub expires_at: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub api_base: String,
    pub api_prefix: String,
    pub token: Option<String>,
    pub expires_at: Option<i64>,
    pub token_source: Option<&'static str>,
}

impl RuntimeConfig {
    pub fn load(cli_api_base: Option<&str>, cli_api_prefix: Option<&str>) -> Result<Self> {
        let creds = load_credentials()?;

        let api_base = cli_api_base
            .map(|s| s.to_string())
            .or_else(|| {
                std::env::var("LITH_API_BASE")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| {
                creds
                    .as_ref()
                    .and_then(|c| c.api_base.clone())
                    .filter(|s| !s.trim().is_empty())
            })
            .unwrap_or_else(|| DEFAULT_API_BASE.to_string());
        let api_base = api_base.trim_end_matches('/').to_string();

        let api_prefix = if let Some(p) = cli_api_prefix {
            normalize_prefix(p)
        } else if let Ok(p) = std::env::var("LITH_API_PREFIX") {
            normalize_prefix(&p)
        } else {
            DEFAULT_API_PREFIX.to_string()
        };

        let env_token = std::env::var("LITH_TOKEN")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let (token, expires_at, token_source) = if let Some(t) = env_token {
            (Some(t.trim().to_string()), None, Some("env"))
        } else if let Some(c) = creds {
            // 保存的令牌只发给签发它的服务；用 --api-base 或 LITH_API_BASE 换了地址时不带令牌
            let issued_for = c
                .api_base
                .as_deref()
                .filter(|b| !b.trim().is_empty())
                .unwrap_or(DEFAULT_API_BASE);
            if !c.access_token.trim().is_empty() && same_origin(issued_for, &api_base) {
                (Some(c.access_token), c.expires_at, Some("file"))
            } else {
                (None, None, None)
            }
        } else {
            (None, None, None)
        };

        Ok(Self {
            api_base,
            api_prefix,
            token,
            expires_at,
            token_source,
        })
    }

    pub fn web_url(&self, path: &str) -> String {
        let clean = path.trim_start_matches('/');
        format!("{}/{clean}", self.api_base.trim_end_matches('/'))
    }
}

/// 协议、主机、端口都相同
pub fn same_origin(a: &str, b: &str) -> bool {
    match (url::Url::parse(a.trim()), url::Url::parse(b.trim())) {
        (Ok(x), Ok(y)) => x.origin() == y.origin(),
        _ => a.trim().trim_end_matches('/') == b.trim().trim_end_matches('/'),
    }
}

fn normalize_prefix(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        String::new()
    } else if trimmed.starts_with('/') {
        trimmed.to_string()
    } else {
        format!("/{trimmed}")
    }
}

pub fn config_dir() -> Result<PathBuf> {
    if let Ok(dir) = std::env::var("LITH_CONFIG_DIR") {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return Ok(PathBuf::from(appdata).join("lithica"));
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            return Ok(PathBuf::from(profile).join(".config").join("lithica"));
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            let trimmed = xdg.trim();
            if !trimmed.is_empty() {
                return Ok(PathBuf::from(trimmed).join("lithica"));
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            return Ok(PathBuf::from(home).join(".config").join("lithica"));
        }
    }
    Err(LithError::Internal(
        "无法确定配置目录，请设置 LITH_CONFIG_DIR 或 HOME".into(),
    ))
}

pub fn credentials_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("credentials.json"))
}

pub fn load_credentials() -> Result<Option<StoredCredentials>> {
    let path = credentials_path()?;
    if !path.is_file() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| LithError::Internal(format!("读取凭证文件失败（{}）：{e}", path.display())))?;
    let creds: StoredCredentials = serde_json::from_str(&raw)
        .map_err(|e| LithError::Internal(format!("凭证文件格式异常（{}）：{e}", path.display())))?;
    Ok(Some(creds))
}

pub fn save_credentials(creds: &StoredCredentials) -> Result<PathBuf> {
    let dir = config_dir()?;
    fs::create_dir_all(&dir)
        .map_err(|e| LithError::Internal(format!("创建配置目录失败（{}）：{e}", dir.display())))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    let path = dir.join("credentials.json");
    let tmp = dir.join(format!(".credentials-{}.tmp", std::process::id()));
    let body = serde_json::to_string_pretty(creds)
        .map_err(|e| LithError::Internal(format!("序列化凭证失败：{e}")))?;
    fs::write(&tmp, body.as_bytes())
        .map_err(|e| LithError::Internal(format!("写入临时凭证文件失败：{e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))
            .map_err(|e| LithError::Internal(format!("设置凭证权限 0600 失败：{e}")))?;
    }
    fs::rename(&tmp, &path)
        .map_err(|e| LithError::Internal(format!("保存凭证文件失败（{}）：{e}", path.display())))?;
    Ok(path)
}

pub fn remove_credentials() -> Result<bool> {
    let path = credentials_path()?;
    if !path.exists() {
        return Ok(false);
    }
    fs::remove_file(&path)
        .map_err(|e| LithError::Internal(format!("删除凭证文件失败（{}）：{e}", path.display())))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::same_origin;

    #[test]
    fn token_is_bound_to_its_server() {
        assert!(same_origin(
            "https://lithica.kawaro.space",
            "https://lithica.kawaro.space/"
        ));
        assert!(!same_origin(
            "https://lithica.kawaro.space",
            "http://lithica.kawaro.space"
        ));
        assert!(!same_origin(
            "https://lithica.kawaro.space",
            "https://example.com"
        ));
        assert!(!same_origin(
            "http://127.0.0.1:8810",
            "http://127.0.0.1:8811"
        ));
    }
}
