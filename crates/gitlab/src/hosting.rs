//! 从 git remote URL 识别 GitLab 仓库（账户绑定 / MR 工具窗口的数据入口）。
//!
//! 支持 HTTPS、SSH（`ssh://`）与 SCP 风格（`git@host:group/repo.git`）三种远程地址；
//! 自建 GitLab 通过主机名区分，与 [`GitlabServer`] 比较时忽略大小写。

use serde::{Deserialize, Serialize};

use crate::server::{GitlabServer, GITLAB_COM};

/// 远程地址解析出的仓库标识。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteProject {
    /// 主机名（小写，如 `gitlab.com` / `gitlab.example.com`）
    pub host: String,
    /// 仓库完整路径（如 `group/subgroup/repo`）
    pub full_path: String,
    /// 仓库名（不含 `.git`）
    pub name: String,
}

impl RemoteProject {
    /// URL 编码后的项目路径（GitLab API 的 `{id}` 路径参数）。
    pub fn encoded_path(&self) -> String {
        self.full_path.replace('/', "%2F")
    }

    /// 对应的服务器对象（主机名合法时）。
    pub fn server(&self) -> Option<GitlabServer> {
        GitlabServer::parse(&self.host).ok()
    }

    /// 该远程是否属于指定服务器。
    pub fn is_on(&self, server: &GitlabServer) -> bool {
        self.host.eq_ignore_ascii_case(server.host())
    }

    /// HTTPS 克隆地址。
    pub fn https_clone_url(&self) -> String {
        format!("https://{}/{}.git", self.host, self.full_path)
    }

    /// SSH 克隆地址。
    pub fn ssh_clone_url(&self) -> String {
        format!("git@{}:{}.git", self.host, self.full_path)
    }

    /// GitLab 网页地址。
    pub fn web_url(&self) -> String {
        format!("https://{}/{}", self.host, self.full_path)
    }
}

/// 解析 git remote URL，非 GitLab 形态（本地路径 / file:// / 无法识别）返回 `None`。
pub fn parse_remote(url: &str) -> Option<RemoteProject> {
    let raw = url.trim();
    if raw.is_empty() || raw.starts_with("file://") {
        return None;
    }
    // 本地路径（Windows `C:\...` / POSIX `/srv/...` / `./repo`）不是远程地址。
    if !raw.contains("://") && !raw.contains('@') && !raw.contains(':') {
        return None;
    }

    let (host, path) = if let Some((_scheme, rest)) = raw.split_once("://") {
        // https://[user@]host[:port]/group/repo.git
        let rest = match rest.split_once('@') {
            Some((_user, after)) => after,
            None => rest,
        };
        let (host, path) = rest.split_once('/')?;
        (host.split(':').next().unwrap_or(host), path)
    } else if let Some((user_host, path)) = raw.split_once(':') {
        // git@host:group/repo.git（SCP 风格）
        if !user_host.contains('@') {
            return None;
        }
        let host = user_host.rsplit('@').next()?;
        (host, path)
    } else {
        return None;
    };

    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || !host.contains('.') {
        return None;
    }

    let segments: Vec<&str> = path
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    if segments.is_empty() {
        return None;
    }
    let name = segments[segments.len() - 1].trim_end_matches(".git");
    if name.is_empty() {
        return None;
    }
    if !is_valid_segment(name) {
        return None;
    }
    // 去除最后一段的 .git 后缀，使 full_path 不含 .git。
    let mut clean_segments = segments.clone();
    if let Some(last) = clean_segments.last_mut() {
        *last = last.trim_end_matches(".git");
    }
    // 验证每组路径段
    for seg in &clean_segments {
        if !is_valid_segment(seg) {
            return None;
        }
    }
    let full_path = clean_segments.join("/");
    Some(RemoteProject {
        host,
        full_path,
        name: name.to_string(),
    })
}

fn is_valid_segment(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        && !s.starts_with('.')
}

/// 从一组 remote URL 中挑选 GitLab 形态的地址。
///
/// 优先匹配已登录账户的服务器；**未匹配时只允许回退到 `gitlab.com`**，
/// 绝不把 GitHub/Gitea 等第三方远程当作 GitLab。
pub fn detect_remote<'a, I>(urls: I, servers: &[GitlabServer]) -> Option<RemoteProject>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut fallback: Option<RemoteProject> = None;
    for url in urls {
        if let Some(repo) = parse_remote(url) {
            if servers.iter().any(|s| repo.is_on(s)) {
                return Some(repo);
            }
            if fallback.is_none() && repo.host == GITLAB_COM {
                fallback = Some(repo);
            }
        }
    }
    fallback
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_https_forms() {
        for url in [
            "https://gitlab.com/group/repo.git",
            "https://gitlab.com/group/repo",
            "https://token@gitlab.com/group/repo.git",
            "http://gitlab.com/group/repo.git/",
        ] {
            let repo = parse_remote(url).unwrap_or_else(|| panic!("应解析: {url}"));
            assert_eq!(repo.host, "gitlab.com");
            assert_eq!(repo.full_path, "group/repo");
            assert_eq!(repo.name, "repo");
        }
    }

    #[test]
    fn parses_ssh_forms() {
        for url in [
            "git@gitlab.com:group/repo.git",
            "ssh://git@gitlab.com/group/repo.git",
            "ssh://git@gitlab.com:22/group/repo.git",
        ] {
            let repo = parse_remote(url).unwrap_or_else(|| panic!("应解析: {url}"));
            assert_eq!(repo.host, "gitlab.com");
            assert_eq!(repo.ssh_clone_url(), "git@gitlab.com:group/repo.git");
        }
    }

    #[test]
    fn supports_nested_groups() {
        let repo = parse_remote("https://gitlab.com/group/subgroup/repo.git").unwrap();
        assert_eq!(repo.host, "gitlab.com");
        assert_eq!(repo.full_path, "group/subgroup/repo");
        assert_eq!(repo.name, "repo");
        assert_eq!(repo.encoded_path(), "group%2Fsubgroup%2Frepo");
    }

    #[test]
    fn supports_self_hosted_hosts() {
        let repo = parse_remote("https://gitlab.example.com/group/repo.git").unwrap();
        assert_eq!(repo.host, "gitlab.example.com");
        assert!(repo.is_on(&GitlabServer::parse("gitlab.example.com").unwrap()));
        assert!(!repo.is_on(&GitlabServer::gitlab_com()));
    }

    #[test]
    fn rejects_non_remote_urls() {
        for url in [
            "",
            "file:///tmp/repo",
            "C:\\work\\repo",
            "/srv/git/repo",
            "../repo",
            "https://gitlab.com/",
            "not-a-remote",
        ] {
            assert!(parse_remote(url).is_none(), "不应解析: {url}");
        }
    }

    #[test]
    fn detect_prefers_logged_in_server() {
        let servers = vec![GitlabServer::parse("gitlab.example.com").unwrap()];
        let found = detect_remote(
            [
                "https://github.com/acme/app.git",
                "https://gitlab.example.com/group/app.git",
            ],
            &servers,
        )
        .unwrap();
        assert_eq!(found.host, "gitlab.example.com");
    }

    #[test]
    fn detect_rejects_non_gitlab_when_no_server_matches() {
        let servers = vec![GitlabServer::gitlab_com()];
        assert!(detect_remote(["https://github.com/acme/app.git"], &servers).is_none());
        assert!(detect_remote(["https://gitea.example.com/acme/app.git"], &servers).is_none());
    }

    #[test]
    fn detect_falls_back_to_gitlab_com_only() {
        assert!(detect_remote(["https://gitlab.com/group/repo.git"], &[]).is_some());
        assert!(detect_remote(["https://github.com/acme/app.git"], &[]).is_none());
    }
}
