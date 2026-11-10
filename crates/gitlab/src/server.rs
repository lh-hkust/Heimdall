//! GitLab 服务器（gitlab.com / 自建 GitLab）抽象。
//!
//! 对齐 Rebased `GitLabServerPath`：
//! - `gitlab.com`：API `https://gitlab.com/api/v4`，GraphQL `https://gitlab.com/api/graphql`；
//! - 自建 GitLab：API `https://<host>/api/v4`，GraphQL `https://<host>/api/graphql`；
//! - OAuth 直连 GitLab（不通过 JetBrains 中间代理，与 GitHub 不同，提案 §3.1.2 决策 2）。

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::{GitlabError, GitlabResult};

/// gitlab.com 的规范主机名。
pub const GITLAB_COM: &str = "gitlab.com";

/// GitLab 服务器描述（仅存主机名，不含协议/路径/凭证）。
///
/// 序列化为裸字符串（`"gitlab.com"` / `"gitlab.example.com"`），使账户清单 JSON 可读且稳定。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GitlabServer {
    host: String,
}

impl Serialize for GitlabServer {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.host)
    }
}

impl<'de> Deserialize<'de> for GitlabServer {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::from_host(raw))
    }
}

impl Default for GitlabServer {
    fn default() -> Self {
        Self::gitlab_com()
    }
}

impl GitlabServer {
    /// gitlab.com。
    pub fn gitlab_com() -> Self {
        Self {
            host: GITLAB_COM.to_string(),
        }
    }

    /// 由已校验的主机名构造（账户清单反序列化与内部调用使用）。
    pub fn from_host(host: impl Into<String>) -> Self {
        Self {
            host: host.into().trim().to_ascii_lowercase(),
        }
    }

    /// 解析用户输入：`gitlab.com`、`https://gitlab.example.com/`、
    /// `gitlab.example.com/api/v4`、`git@gitlab.example.com:group/repo.git` 均可。
    ///
    /// 只保留主机名（小写、去掉端口与路径），拒绝空值与非主机字符，
    /// 避免把任意 URL 拼进请求地址造成 SSRF/路径注入。
    pub fn parse(raw: &str) -> GitlabResult<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(Self::gitlab_com());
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
            return Err(GitlabError::config(
                "GitLab 服务器地址不合法，请填写主机名（例如 gitlab.com）后重试",
            ));
        }
        if !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        {
            return Err(GitlabError::config(
                "GitLab 服务器地址只能包含字母、数字、点和短横线，请检查后重试",
            ));
        }
        if !host.contains('.') {
            return Err(GitlabError::config(
                "GitLab 服务器地址缺少域名后缀，请填写完整主机名后重试",
            ));
        }
        Ok(Self { host })
    }

    /// 主机名（如 `gitlab.com`）。
    pub fn host(&self) -> &str {
        &self.host
    }

    /// 是否为 gitlab.com。
    pub fn is_gitlab_com(&self) -> bool {
        self.host == GITLAB_COM
    }

    /// REST API v4 根地址（不带结尾斜杠）。
    pub fn api_base(&self) -> String {
        format!("https://{}/api/v4", self.host)
    }

    /// 网页 / OAuth 根地址（不带结尾斜杠）。
    pub fn web_base(&self) -> String {
        format!("https://{}", self.host)
    }

    /// GraphQL 端点。
    pub fn graphql_url(&self) -> String {
        format!("https://{}/api/graphql", self.host)
    }

    /// 克隆对话框里展示的服务器标签。
    pub fn label(&self) -> String {
        if self.is_gitlab_com() {
            "GitLab".to_string()
        } else {
            format!("GitLab（{}）", self.host)
        }
    }

    /// OAuth 直连可用性（所有 GitLab 实例均支持 OAuth，需提供 Client ID）。
    pub fn supports_oauth(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_gitlab_com() {
        assert_eq!(GitlabServer::parse("").unwrap(), GitlabServer::gitlab_com());
        assert_eq!(GitlabServer::parse("  ").unwrap().host(), "gitlab.com");
    }

    #[test]
    fn parses_self_hosted_inputs_to_host_only() {
        for raw in [
            "https://gitlab.example.com",
            "https://gitlab.example.com/",
            "http://gitlab.example.com/api/v4",
            "gitlab.example.com:8443",
            "git@gitlab.example.com:group/repo.git",
            "ssh://git@gitlab.example.com:22/group/repo.git",
        ] {
            let server = GitlabServer::parse(raw).unwrap();
            assert_eq!(server.host(), "gitlab.example.com", "输入: {raw}");
            assert!(!server.is_gitlab_com());
            assert_eq!(server.api_base(), "https://gitlab.example.com/api/v4");
            assert_eq!(
                server.graphql_url(),
                "https://gitlab.example.com/api/graphql"
            );
        }
    }

    #[test]
    fn normalizes_gitlab_com_variants() {
        for raw in [
            "gitlab.com",
            "https://gitlab.com/",
            "git@gitlab.com:group/repo.git",
        ] {
            let server = GitlabServer::parse(raw).unwrap();
            assert!(server.is_gitlab_com(), "输入: {raw}");
            assert_eq!(server.api_base(), "https://gitlab.com/api/v4");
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
            assert!(GitlabServer::parse(raw).is_err(), "应拒绝: {raw}");
        }
    }

    #[test]
    fn oauth_available_for_all_instances() {
        assert!(GitlabServer::gitlab_com().supports_oauth());
        assert!(GitlabServer::parse("gitlab.example.com")
            .unwrap()
            .supports_oauth());
    }

    #[test]
    fn serializes_as_host_string() {
        let server = GitlabServer::parse("gitlab.example.com").unwrap();
        let json = serde_json::to_string(&server).unwrap();
        assert_eq!(json, "\"gitlab.example.com\"");
    }
}
