//! GitLab 认证：令牌校验与 OAuth 直连流程。
//!
//! 决策（对齐提案 §4.1 决策 2）：**GitLab OAuth 直连**（不通过 JetBrains 中间代理，
//! 与 GitHub 的设备码流程不同）。GitLab 支持 OAuth 2.0 Authorization Code + PKCE
//! 流程，需要内置或用户提供 Client ID。未配置 Client ID 时 UI 只提供令牌登录。
//!
//! 所有 GitLab 实例（含自建）均支持 OAuth，区别在于 Client ID 由用户/管理员提供。

use serde::Deserialize;

use crate::client::GitlabClient;
use crate::error::{GitlabError, GitlabResult};
use crate::models::GitlabUser;
use crate::server::GitlabServer;

/// 令牌校验结果。
#[derive(Debug, Clone)]
pub struct TokenCheck {
    /// 令牌对应的登录用户
    pub user: GitlabUser,
    /// 令牌 scope（GitLab PAT 的 `api`/`read_user`/`write_repository` 等）
    pub scopes: Vec<String>,
    /// 是否具备写权限
    pub can_write: bool,
    /// 缺失的推荐 scope
    pub missing_scopes: Vec<String>,
}

/// 校验令牌并返回登录用户与权限范围。
///
/// GitLab 通过 `GET /user` 验证令牌，scope 信息通过 `X-OAuth-Scopes` 响应头获取。
pub async fn verify_token(client: &GitlabClient) -> GitlabResult<TokenCheck> {
    let user = client.get_user().await?;
    let scopes = client.token_scopes().await.unwrap_or_default();
    let can_write = scopes.is_empty()
        || scopes.iter().any(|s| {
            s.eq_ignore_ascii_case("api")
                || s.eq_ignore_ascii_case("write")
                || s.eq_ignore_ascii_case("write_repository")
        });
    let required = ["api"];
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

/// OAuth Authorization Code + PKCE 流程的回调结果。
#[derive(Debug, Clone, Deserialize)]
pub struct OAuthCallback {
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub token_type: String,
    #[serde(default)]
    pub expires_in: Option<u64>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub created_at: Option<u64>,
    /// OAuth 错误回调（用户拒绝/失败时由 GitLab 回传）
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub error_description: Option<String>,
}

impl OAuthCallback {
    /// 是否为错误回调。
    pub fn is_error(&self) -> bool {
        self.error.is_some()
    }
}

/// 构造 OAuth 授权 URL（Authorization Code + PKCE）。
///
/// 返回 `(authorize_url, state)`，调用方生成 `code_verifier` 与 `code_challenge`。
pub fn build_authorize_url(
    server: &GitlabServer,
    client_id: &str,
    redirect_uri: &str,
    code_challenge: &str,
    state: &str,
    scope: &str,
) -> GitlabResult<String> {
    if client_id.trim().is_empty() {
        return Err(GitlabError::config(
            "未配置 GitLab OAuth App，请改用个人访问令牌登录或联系管理员配置后再试",
        ));
    }
    let mut url = format!(
        "{}/oauth/authorize",
        server.web_base()
    );
    url.push_str("?client_id=");
    url.push_str(&urlencode(client_id));
    url.push_str("&redirect_uri=");
    url.push_str(&urlencode(redirect_uri));
    url.push_str("&response_type=code");
    url.push_str("&scope=");
    url.push_str(&urlencode(scope));
    url.push_str("&code_challenge=");
    url.push_str(&urlencode(code_challenge));
    url.push_str("&code_challenge_method=S256");
    url.push_str("&state=");
    url.push_str(&urlencode(state));
    Ok(url)
}

/// 用授权码换取令牌（OAuth 回调后第二步）。
pub async fn exchange_code(
    server: &GitlabServer,
    client_id: &str,
    redirect_uri: &str,
    code: &str,
    code_verifier: &str,
) -> GitlabResult<OAuthCallback> {
    let http = oauth_client()?;
    let resp = http
        .post(format!("{}/oauth/token", server.web_base()))
        .form(&[
            ("client_id", client_id),
            ("code", code),
            ("grant_type", "authorization_code"),
            ("redirect_uri", redirect_uri),
            ("code_verifier", code_verifier),
        ])
        .send()
        .await
        .map_err(|e| GitlabError::network(e.to_string()))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| GitlabError::network(e.to_string()))?;
    if !status.is_success() {
        return Err(GitlabError::config(
            "GitLab 未返回令牌，请检查 OAuth App 配置（Client ID / 回调地址）后重试",
        )
        .with_detail(format!("HTTP {}: {}", status.as_u16(), text)));
    }
    let callback: OAuthCallback = serde_json::from_str(&text)
        .map_err(|e| GitlabError::parse(format!("令牌响应无法解析: {e}: {text}")))?;
    if callback.is_error() {
        return Err(GitlabError::config(format!(
            "GitLab OAuth 授权失败: {}",
            callback
                .error_description
                .or(callback.error)
                .unwrap_or_default()
        )));
    }
    if callback.access_token.is_empty() {
        return Err(GitlabError::parse("令牌响应中的 access_token 为空"));
    }
    Ok(callback)
}

/// 用 Refresh Token 刷新令牌。
pub async fn refresh_token(
    server: &GitlabServer,
    client_id: &str,
    refresh_token: &str,
    redirect_uri: &str,
) -> GitlabResult<OAuthCallback> {
    let http = oauth_client()?;
    let resp = http
        .post(format!("{}/oauth/token", server.web_base()))
        .form(&[
            ("client_id", client_id),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("redirect_uri", redirect_uri),
        ])
        .send()
        .await
        .map_err(|e| GitlabError::network(e.to_string()))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| GitlabError::network(e.to_string()))?;
    if !status.is_success() {
        return Err(GitlabError::auth().with_detail(format!("HTTP {}: {}", status.as_u16(), text)));
    }
    let callback: OAuthCallback = serde_json::from_str(&text)
        .map_err(|e| GitlabError::parse(format!("刷新令牌响应无法解析: {e}: {text}")))?;
    if callback.access_token.is_empty() {
        return Err(GitlabError::parse("刷新令牌响应中的 access_token 为空"));
    }
    Ok(callback)
}

/// OAuth HTTP 客户端（无令牌，短超时）。
fn oauth_client() -> GitlabResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("Heimdall/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| GitlabError::network(e.to_string()))
}

/// URL 编码（form-urlencoded 风格）。
fn urlencode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3);
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_client_id() {
        let server = GitlabServer::gitlab_com();
        let err = build_authorize_url(&server, "  ", "http://localhost", "chal", "st", "api")
            .unwrap_err();
        assert!(err.message.contains('请'));
    }

    #[test]
    fn authorize_url_contains_pkce_params() {
        let server = GitlabServer::gitlab_com();
        let url = build_authorize_url(
            &server,
            "client123",
            "http://localhost:9876/gitlab/oauth",
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
            "xyz123",
            "api read_user",
        )
        .unwrap();
        assert!(url.contains("client_id=client123"));
        assert!(url.contains("response_type=code"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("state=xyz123"));
    }

    #[test]
    fn oauth_callback_detects_error() {
        let cb: OAuthCallback = serde_json::from_str(r#"{"error":"access_denied"}"#).unwrap();
        assert!(cb.is_error());
        let ok: OAuthCallback =
            serde_json::from_str(r#"{"access_token":"glpat-x","token_type":"Bearer"}"#).unwrap();
        assert!(!ok.is_error());
    }
}
