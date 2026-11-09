//! GitHub 服务器（github.com / GitHub Enterprise）抽象。
//!
//! 对齐 Rebased `GithubServerPath`：
//! - `github.com`：API `https://api.github.com`，GraphQL `https://api.github.com/graphql`；
//! - GHE：API `https://<host>/api/v3`，GraphQL `https://<host>/api/graphql`；
//! - OAuth（设备码流程）只在 github.com 可用，GHE 必须使用个人访问令牌。

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::{GithubError, GithubResult};

/// github.com 的规范主机名。
pub const GITHUB_COM: &str = "github.com";

/// GitHub 服务器描述（仅存主机名，不含协议/路径/凭证）。
///
/// 序列化为裸字符串（`"github.com"` / `"ghe.example.com"`），使账户清单 JSON 可读且稳定。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GithubServer {
    host: String,
}

impl Serialize for GithubServer {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.host)
    }
}

impl<'de> Deserialize<'de> for GithubServer {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::from_host(raw))
    }
}

impl Default for GithubServer {
    fn default() -> Self {
        Self::github_com()
    }
}

impl GithubServer {
    /// github.com。
    pub fn github_com() -> Self {
        Self {
            host: GITHUB_COM.to_string(),
        }
    }

    /// 由已校验的主机名构造（账户清单反序列化与内部调用使用）。
    pub fn from_host(host: impl Into<String>) -> Self {
        Self {
            host: host.into().trim().to_ascii_lowercase(),
        }
    }

    /// 解析用户输入：`github.com`、`https://ghe.example.com/`、
    /// `ghe.example.com/api/v3`、`git@ghe.example.com:owner/repo.git` 均可。
    ///
    /// 只保留主机名（小写、去掉端口与路径），拒绝空值与非主机字符，
    /// 避免把任意 URL 拼进请求地址造成 SSRF/路径注入。
    pub fn parse(raw: &str) -> GithubResult<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(Self::github_com());
        }
        // 去掉协议
        let without_scheme = match trimmed.split_once("://") {
            Some((_scheme, rest)) => rest,
            None => trimmed,
        };
        // 去掉 user@（含 SSH 的 git@）
        let without_user = match without_scheme.split_once('@') {
            Some((_user, rest)) => rest,
            None => without_scheme,
        };
        // 去掉 SCP 风格端口后缀 `host:path`
        let without_scp = match without_user.split_once(':') {
            Some((host, rest)) if !rest.starts_with("//") => host,
            _ => without_user,
        };
        // 去掉路径与端口
        let host = without_scp
            .split('/')
            .next()
            .unwrap_or("")
            .split(':')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if host.is_empty() {
            return Err(GithubError::config(
                "GitHub 服务器地址不合法，请填写主机名（例如 github.com）后重试",
            ));
        }
        if !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        {
            return Err(GithubError::config(
                "GitHub 服务器地址只能包含字母、数字、点和短横线，请检查后重试",
            ));
        }
        if !host.contains('.') {
            return Err(GithubError::config(
                "GitHub 服务器地址缺少域名后缀，请填写完整主机名后重试",
            ));
        }
        Ok(Self { host })
    }

    /// 主机名（如 `github.com`）。
    pub fn host(&self) -> &str {
        &self.host
    }

    /// 是否为 github.com（OAuth / GraphQL 行为分叉点）。
    pub fn is_github_com(&self) -> bool {
        self.host == GITHUB_COM
    }

    /// REST API 根地址（不带结尾斜杠）。
    pub fn api_base(&self) -> String {
        if self.is_github_com() {
            "https://api.github.com".to_string()
        } else {
            format!("https://{}/api/v3", self.host)
        }
    }

    /// 网页 / OAuth 根地址（不带结尾斜杠）。
    pub fn web_base(&self) -> String {
        format!("https://{}", self.host)
    }

    /// GraphQL 端点（仅供 PR Review 线程 resolve 等 REST 覆盖不到的能力使用）。
    pub fn graphql_url(&self) -> String {
        if self.is_github_com() {
            "https://api.github.com/graphql".to_string()
        } else {
            format!("https://{}/api/graphql", self.host)
        }
    }

    /// 克隆对话框里展示的服务器标签。
    pub fn label(&self) -> String {
        if self.is_github_com() {
            "GitHub".to_string()
        } else {
            format!("GitHub Enterprise（{}）", self.host)
        }
    }

    /// OAuth 设备码流程可用性（GHE 仅令牌登录）。
    pub fn supports_oauth(&self) -> bool {
        self.is_github_com()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_github_com() {
        assert_eq!(GithubServer::parse("").unwrap(), GithubServer::github_com());
        assert_eq!(GithubServer::parse("  ").unwrap().host(), "github.com");
    }

    #[test]
    fn parses_enterprise_inputs_to_host_only() {
        for raw in [
            "https://ghe.example.com",
            "https://ghe.example.com/",
            "http://ghe.example.com/api/v3",
            "ghe.example.com:8443",
            "git@ghe.example.com:acme/app.git",
            "ssh://git@ghe.example.com:22/acme/app.git",
        ] {
            let server = GithubServer::parse(raw).unwrap();
            assert_eq!(server.host(), "ghe.example.com", "输入: {raw}");
            assert!(!server.is_github_com());
            assert_eq!(server.api_base(), "https://ghe.example.com/api/v3");
            assert_eq!(server.graphql_url(), "https://ghe.example.com/api/graphql");
        }
    }

    #[test]
    fn normalizes_github_com_variants() {
        for raw in [
            "github.com",
            "https://github.com/",
            "git@github.com:o/r.git",
        ] {
            let server = GithubServer::parse(raw).unwrap();
            assert!(server.is_github_com(), "输入: {raw}");
            assert_eq!(server.api_base(), "https://api.github.com");
        }
    }

    #[test]
    fn rejects_unsafe_hosts() {
        for raw in [
            "not-a-domain",
            "host/../etc/passwd",
            "https://bad host.com",
            "://",
        ] {
            assert!(GithubServer::parse(raw).is_err(), "应拒绝: {raw}");
        }
    }

    #[test]
    fn oauth_only_for_github_com() {
        assert!(GithubServer::github_com().supports_oauth());
        assert!(!GithubServer::parse("ghe.example.com")
            .unwrap()
            .supports_oauth());
    }

    #[test]
    fn serializes_as_host_string() {
        let server = GithubServer::parse("ghe.example.com").unwrap();
        let json = serde_json::to_string(&server).unwrap();
        assert_eq!(json, "\"ghe.example.com\"");
    }
}
