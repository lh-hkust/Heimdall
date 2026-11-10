//! GitHub 认证：令牌校验与 OAuth 设备码流程。
//!
//! 决策（对齐提案 §4.1 决策 3）：**不依赖 JetBrains 中间代理**，改为
//! GitHub 官方 OAuth Device Flow（PKCE 的等价安全目标：不落地 client_secret、
//! 不把用户密码交给第三方），因此只需要一个公开的 OAuth App client_id，
//! 由部署方通过 `HEIMDALL_GITHUB_OAUTH_CLIENT_ID` 提供；未配置时 UI 只提供令牌登录。
//!
//! GHE 仅支持令牌登录（GitHub Enterprise Server 的 OAuth App 需服务器管理员配置，
//! 且端点不同），对齐提案 §3.10「OAuth 仅支持 github.com」。

use serde::Deserialize;
use serde_json::Value;

use crate::client::GithubClient;
use crate::error::{GithubError, GithubResult};
use crate::models::GithubUser;
use crate::server::GithubServer;

/// 令牌校验结果。
#[derive(Debug, Clone)]
pub struct TokenCheck {
    /// 令牌对应的登录用户
    pub user: GithubUser,
    /// OAuth scopes（细粒度令牌可能为空）
    pub scopes: Vec<String>,
    /// 是否具备写权限（`repo` / `public_repo`，或细粒度令牌的仓库级授权）
    pub can_write: bool,
    /// 缺失的推荐 scope（仅经典令牌且 header 存在时计算；空表示未发现缺失）
    pub missing_scopes: Vec<String>,
}

/// 校验令牌并返回登录用户与权限范围。
pub async fn verify_token(client: &GithubClient) -> GithubResult<TokenCheck> {
    let user = client.get_user().await?;
    let scopes = client.token_scopes().await.unwrap_or_default();
    let can_write = scopes.is_empty()
        || scopes.iter().any(|s| {
            s.eq_ignore_ascii_case("repo")
                || s.eq_ignore_ascii_case("public_repo")
                || s.eq_ignore_ascii_case("write:repo_hook")
        });
    // 经典令牌会返回 x-oauth-scopes；细粒度令牌为空（按仓库授权，不做缺失提示）。
    let required = ["repo", "read:user"];
    let missing_scopes: Vec<String> = if scopes.is_empty() {
        Vec::new()
    } else {
        required
            .iter()
            .filter(|scope| {
                !scopes
                    .iter()
                    .any(|actual| actual.eq_ignore_ascii_case(scope))
            })
            .map(|scope| scope.to_string())
            .collect()
    };
    Ok(TokenCheck {
        user,
        scopes,
        can_write,
        missing_scopes,
    })
}

/// 设备码流程：第一步返回的用户可见信息。
#[derive(Debug, Clone, Deserialize)]
pub struct DeviceCodeInfo {
    /// 内部轮询用（不可展示给用户）
    #[serde(default)]
    pub device_code: String,
    /// 用户输入的短码
    #[serde(default)]
    pub user_code: String,
    /// 用户在浏览器打开的地址
    #[serde(default)]
    pub verification_uri: String,
    /// 有效期（秒）
    #[serde(default)]
    pub expires_in: u64,
    /// 建议轮询间隔（秒）
    #[serde(default)]
    pub interval: u64,
}

/// 设备码轮询结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevicePoll {
    /// 用户尚未完成授权，继续等待
    Pending {
        /// 下一次轮询建议间隔（秒）
        interval_secs: u64,
    },
    /// GitHub 要求放慢轮询
    SlowDown {
        /// 下一次轮询建议间隔（秒）
        interval_secs: u64,
    },
    /// 授权完成，拿到令牌
    Authorized { token: String, scopes: Vec<String> },
    /// 设备码已过期
    Expired,
    /// 用户拒绝授权
    Denied,
}

const DEVICE_CODE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// OAuth 设备码流程的 HTTP 客户端（无令牌，短超时）。
fn oauth_client() -> GithubResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("Heimdall/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| GithubError::network(e.to_string()))
}

/// 第一步：申请设备码。
///
/// `scope` 默认 `"repo read:user"`（PR 读写 + 用户信息）。
pub async fn start_device_flow(
    server: &GithubServer,
    client_id: &str,
    scope: &str,
) -> GithubResult<DeviceCodeInfo> {
    if !server.supports_oauth() {
        return Err(GithubError::config(
            "GitHub Enterprise 不支持 OAuth 登录，请使用个人访问令牌登录",
        ));
    }
    if client_id.trim().is_empty() {
        return Err(GithubError::config(
            "未配置 GitHub OAuth App，请改用个人访问令牌登录或联系管理员配置后再试",
        ));
    }
    let http = oauth_client()?;
    let resp = http
        .post(format!("{}/login/device/code", server.web_base()))
        .header(reqwest::header::ACCEPT, "application/json")
        .form(&[("client_id", client_id), ("scope", scope)])
        .send()
        .await
        .map_err(|e| GithubError::network(e.to_string()))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| GithubError::network(e.to_string()))?;
    if !status.is_success() {
        return Err(GithubError::config(
            "GitHub 未接受本次 OAuth 申请，请检查 OAuth App 配置后重试",
        )
        .with_detail(format!("HTTP {}: {}", status.as_u16(), text)));
    }
    let info: DeviceCodeInfo = serde_json::from_str(&text)
        .map_err(|e| GithubError::parse(format!("设备码响应无法解析: {e}: {text}")))?;
    if info.device_code.is_empty() || info.user_code.is_empty() {
        return Err(GithubError::parse("设备码响应缺少必要字段"));
    }
    Ok(info)
}

/// 第二步：轮询授权结果。
///
/// GitHub 的返回约定：`authorization_pending` 继续轮询；`slow_down` 增加间隔；
/// `expired_token` / `access_denied` 终止。
pub async fn poll_device_flow(
    server: &GithubServer,
    client_id: &str,
    device_code: &str,
    current_interval_secs: u64,
) -> GithubResult<DevicePoll> {
    if !server.supports_oauth() {
        return Err(GithubError::config(
            "GitHub Enterprise 不支持 OAuth 登录，请使用个人访问令牌登录",
        ));
    }
    let http = oauth_client()?;
    let resp = http
        .post(format!("{}/login/oauth/access_token", server.web_base()))
        .header(reqwest::header::ACCEPT, "application/json")
        .form(&[
            ("client_id", client_id),
            ("device_code", device_code),
            ("grant_type", DEVICE_CODE_GRANT),
        ])
        .send()
        .await
        .map_err(|e| GithubError::network(e.to_string()))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| GithubError::network(e.to_string()))?;
    if !status.is_success() {
        return Err(
            GithubError::config("GitHub 未返回授权结果，请稍后重试").with_detail(format!(
                "HTTP {}: {}",
                status.as_u16(),
                text
            )),
        );
    }
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| GithubError::parse(format!("授权响应无法解析: {e}: {text}")))?;

    if let Some(token) = value.get("access_token").and_then(|v| v.as_str()) {
        let scopes = value
            .get("scope")
            .and_then(|v| v.as_str())
            .map(|raw| {
                raw.split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if token.is_empty() {
            return Err(GithubError::parse("授权响应中的令牌为空"));
        }
        return Ok(DevicePoll::Authorized {
            token: token.to_string(),
            scopes,
        });
    }

    match value.get("error").and_then(|v| v.as_str()) {
        Some("authorization_pending") => Ok(DevicePoll::Pending {
            interval_secs: current_interval_secs.max(1),
        }),
        Some("slow_down") => Ok(DevicePoll::SlowDown {
            interval_secs: current_interval_secs.saturating_add(5).max(5),
        }),
        Some("expired_token") => Ok(DevicePoll::Expired),
        Some("access_denied") => Ok(DevicePoll::Denied),
        Some(other) => Err(
            GithubError::config("GitHub OAuth 授权失败，请重新发起登录后重试")
                .with_detail(format!("OAuth error: {other}")),
        ),
        None => Err(GithubError::parse(format!(
            "授权响应既无令牌也无错误码: {text}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_oauth_on_enterprise() {
        let ghe = GithubServer::parse("ghe.example.com").unwrap();
        let err = start_device_flow(&ghe, "client", "repo").await.unwrap_err();
        assert!(err.message.contains("个人访问令牌"));
        let poll = poll_device_flow(&ghe, "client", "device", 5)
            .await
            .unwrap_err();
        assert!(poll.message.contains("令牌"));
    }

    #[tokio::test]
    async fn rejects_missing_client_id() {
        let err = start_device_flow(&GithubServer::github_com(), "  ", "repo")
            .await
            .unwrap_err();
        assert!(err.message.contains('请'));
    }
}
