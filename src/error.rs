use std::fmt;

/// 统一退出码规范（0–7）
#[derive(Debug, Clone)]
pub enum LithError {
    /// 1: 客户端内部错误
    Internal(String),
    /// 2: 参数/检索语法/字段投影/--strict 错误（HTTP 400）
    Usage(String),
    /// 3: 认证失败（HTTP 401）
    Auth(String),
    /// 4: 目标不存在（HTTP 404 / 空版本）
    NotFound(String),
    /// 5: 存在歧义需明确选择（多命中案号 / 多候选法规版本）
    Ambiguous(String),
    /// 6: 限流或服务繁忙（HTTP 429 / 502 / 503 / 504）
    Busy(String),
    /// 7: 网络或连接错误（DNS / TLS / 超时）
    Network(String),
}

impl LithError {
    pub fn exit_code(&self) -> i32 {
        match self {
            LithError::Internal(_) => 1,
            LithError::Usage(_) => 2,
            LithError::Auth(_) => 3,
            LithError::NotFound(_) => 4,
            LithError::Ambiguous(_) => 5,
            LithError::Busy(_) => 6,
            LithError::Network(_) => 7,
        }
    }

    pub fn kind_name(&self) -> &'static str {
        match self {
            LithError::Internal(_) => "internal",
            LithError::Usage(_) => "usage",
            LithError::Auth(_) => "auth",
            LithError::NotFound(_) => "not_found",
            LithError::Ambiguous(_) => "ambiguous",
            LithError::Busy(_) => "busy",
            LithError::Network(_) => "network",
        }
    }
}

impl fmt::Display for LithError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LithError::Internal(m)
            | LithError::Usage(m)
            | LithError::Auth(m)
            | LithError::NotFound(m)
            | LithError::Ambiguous(m)
            | LithError::Busy(m)
            | LithError::Network(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for LithError {}

pub type Result<T> = std::result::Result<T, LithError>;
