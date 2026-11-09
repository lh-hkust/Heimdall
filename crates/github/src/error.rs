//! GitHub 集成统一错误类型。
//!
//! 设计约束（对齐 `docs/engineering/delivery-gates.md` M4 错误文案门禁）：
//! - `message` 是**用户可见**的中文摘要，必须包含动作词（请/重试/检查/…），
//!   且不得携带 GitHub 原始响应体、令牌、堆栈等技术串；
//! - `detail` 保留排障信息（HTTP 状态、GitHub 返回的 message），只进日志/详情，
//!   由后端 `AppError::with_detail` 承载，不直接展示给用户；
//! - 错误分类稳定（`GithubErrorKind`），后端据此映射到 `AppError` 的 HTTP 状态码。

use std::fmt;

/// GitHub 调用失败分类（稳定枚举，供后端/前端分流）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GithubErrorKind {
    /// 网络不可达、DNS/TLS 失败或请求超时
    Network,
    /// 令牌无效 / 已过期（HTTP 401）
    Auth,
    /// 权限不足或被 GitHub 拒绝（HTTP 403，且不是限流）
    Forbidden,
    /// 资源不存在（HTTP 404）
    NotFound,
    /// 触发 GitHub API 限流（HTTP 403/429 + `x-ratelimit-remaining: 0` 或 `retry-after`）
    RateLimited,
    /// 请求参数被 GitHub 拒绝（HTTP 422）
    Validation,
    /// GitHub 服务端错误（5xx）
    Server,
    /// 本地配置问题（服务器地址非法、GHE 不支持 OAuth 等）
    Config,
    /// 响应体无法解析为预期结构
    Parse,
}

impl GithubErrorKind {
    /// 稳定的机器可读标识（写入日志，不直接展示给用户）。
    pub fn as_str(self) -> &'static str {
        match self {
            GithubErrorKind::Network => "network",
            GithubErrorKind::Auth => "auth",
            GithubErrorKind::Forbidden => "forbidden",
            GithubErrorKind::NotFound => "not_found",
            GithubErrorKind::RateLimited => "rate_limited",
            GithubErrorKind::Validation => "validation",
            GithubErrorKind::Server => "server",
            GithubErrorKind::Config => "config",
            GithubErrorKind::Parse => "parse",
        }
    }
}

/// GitHub 调用错误。
#[derive(Debug, Clone)]
pub struct GithubError {
    pub kind: GithubErrorKind,
    /// HTTP 状态码（本地配置/网络错误时为 None）
    pub status: Option<u16>,
    /// 用户可见中文摘要（含动作词）
    pub message: String,
    /// 排障细节（GitHub 原始 message / 传输层错误），不直接展示
    pub detail: Option<String>,
    /// 限流场景建议等待秒数（来自 `retry-after` 或 `x-ratelimit-reset`）
    pub retry_after_secs: Option<u64>,
}

impl GithubError {
    fn new(kind: GithubErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            status: None,
            message: message.into(),
            detail: None,
            retry_after_secs: None,
        }
    }

    /// 附加 HTTP 状态码。
    pub fn with_status(mut self, status: u16) -> Self {
        self.status = Some(status);
        self
    }

    /// 附加排障细节（只进 detail，不进用户文案）。
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// 网络不可达 / 超时。
    pub fn network(detail: impl Into<String>) -> Self {
        Self::new(
            GithubErrorKind::Network,
            "无法连接到 GitHub，请检查网络（或代理）设置后重试",
        )
        .with_detail(detail)
    }

    /// 令牌无效或过期。
    pub fn auth() -> Self {
        Self::new(
            GithubErrorKind::Auth,
            "GitHub 令牌无效或已过期，请重新登录账户后再试",
        )
    }

    /// 权限不足。
    pub fn forbidden() -> Self {
        Self::new(
            GithubErrorKind::Forbidden,
            "当前 GitHub 账户没有该操作权限，请检查仓库权限后重试",
        )
    }

    /// 资源不存在。
    pub fn not_found(what: &str) -> Self {
        Self::new(
            GithubErrorKind::NotFound,
            format!("GitHub 上未找到该{what}，请确认名称与访问权限后重试"),
        )
    }

    /// 触发限流。
    pub fn rate_limited(retry_after_secs: Option<u64>) -> Self {
        let mut err = Self::new(
            GithubErrorKind::RateLimited,
            match retry_after_secs {
                Some(secs) if secs > 0 => {
                    format!("GitHub API 请求过于频繁，请等待约 {secs} 秒后重试")
                }
                _ => "GitHub API 请求过于频繁，请稍后重试".to_string(),
            },
        );
        err.retry_after_secs = retry_after_secs;
        err
    }

    /// 请求参数不合法（GitHub 422）。
    pub fn validation(message: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::new(GithubErrorKind::Validation, message).with_detail(detail)
    }

    /// GitHub 服务端错误。
    pub fn server(status: u16, detail: impl Into<String>) -> Self {
        Self::new(GithubErrorKind::Server, "GitHub 服务暂时不可用，请稍后重试")
            .with_status(status)
            .with_detail(detail)
    }

    /// 本地配置问题。
    pub fn config(message: impl Into<String>) -> Self {
        Self::new(GithubErrorKind::Config, message)
    }

    /// 响应解析失败。
    pub fn parse(detail: impl Into<String>) -> Self {
        Self::new(
            GithubErrorKind::Parse,
            "GitHub 返回的数据无法识别，请确认服务器地址与版本后重试",
        )
        .with_detail(detail)
    }
}

impl fmt::Display for GithubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for GithubError {}

/// GitHub 调用结果别名。
pub type GithubResult<T> = Result<T, GithubError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_facing_messages_are_actionable() {
        // M4 门禁的同构约束：每条用户可见错误都包含动作词。
        let errors = [
            GithubError::network("connection refused"),
            GithubError::auth(),
            GithubError::forbidden(),
            GithubError::not_found("仓库"),
            GithubError::rate_limited(Some(30)),
            GithubError::server(502, "bad gateway"),
            GithubError::parse("unexpected token"),
        ];
        for err in errors {
            assert!(
                err.message.contains('请'),
                "错误文案缺少动作词: {}",
                err.message
            );
        }
    }

    #[test]
    fn detail_never_leaks_into_message() {
        let err = GithubError::network("schannel: AcquireCredentialsHandle failed");
        assert!(!err.message.contains("schannel"));
        assert!(err.detail.unwrap_or_default().contains("schannel"));
    }

    #[test]
    fn rate_limited_message_mentions_wait() {
        let err = GithubError::rate_limited(Some(42));
        assert_eq!(err.retry_after_secs, Some(42));
        assert!(err.message.contains("42"));
    }
}
