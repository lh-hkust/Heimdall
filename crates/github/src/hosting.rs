//! 从 git remote URL 识别 GitHub 仓库（账户绑定 / PR 工具窗口的数据入口）。
//!
//! 支持 HTTPS、SSH（`ssh://`）与 SCP 风格（`git@host:owner/repo.git`）三种远程地址；
//! GitHub Enterprise 通过主机名区分，与 [`GithubServer`] 比较时忽略大小写。

use serde::{Deserialize, Serialize};

use crate::server::{GithubServer, GITHUB_COM};

/// 远程地址解析出的仓库标识。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteRepo {
    /// 主机名（小写，如 `github.com` / `ghe.example.com`）
    pub host: String,
    /// 仓库所有者（用户或组织）
    pub owner: String,
    /// 仓库名（不含 `.git`）
    pub name: String,
}

impl RemoteRepo {
    /// `owner/name` 形式（GitHub API 的 `{owner}/{repo}` 路径参数）。
    pub fn full_name(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    /// 对应的服务器对象（主机名合法时）。
    pub fn server(&self) -> Option<GithubServer> {
        GithubServer::parse(&self.host).ok()
    }

    /// 该远程是否属于指定服务器。
    pub fn is_on(&self, server: &GithubServer) -> bool {
        self.host.eq_ignore_ascii_case(server.host())
    }

    /// HTTPS 克隆地址（分享项目 / 克隆对话框复用）。
    pub fn https_clone_url(&self) -> String {
        format!("https://{}/{}/{}.git", self.host, self.owner, self.name)
    }

    /// SSH 克隆地址。
    pub fn ssh_clone_url(&self) -> String {
        format!("git@{}:{}/{}.git", self.host, self.owner, self.name)
    }

    /// GitHub 网页地址。
    pub fn web_url(&self) -> String {
        format!("https://{}/{}/{}", self.host, self.owner, self.name)
    }
}

/// 解析 git remote URL，非 GitHub 形态（本地路径 / file:// / 无法识别）返回 `None`。
///
/// 不校验主机是否真的是 GitHub 实例——由调用方拿 [`RemoteRepo::server`] 与已登录账户
/// 的服务器比对决定；这样 GHE 自定义域名也能直接识别。
pub fn parse_remote(url: &str) -> Option<RemoteRepo> {
    let raw = url.trim();
    if raw.is_empty() || raw.starts_with("file://") {
        return None;
    }
    // 本地路径（Windows `C:\...` / POSIX `/srv/...` / `./repo`）不是远程地址。
    if !raw.contains("://") && !raw.contains('@') && !raw.contains(':') {
        return None;
    }

    let (host, path) = if let Some((_scheme, rest)) = raw.split_once("://") {
        // https://[user@]host[:port]/owner/repo.git
        let rest = match rest.split_once('@') {
            Some((_user, after)) => after,
            None => rest,
        };
        let (host, path) = rest.split_once('/')?;
        (host.split(':').next().unwrap_or(host), path)
    } else if let Some((user_host, path)) = raw.split_once(':') {
        // git@host:owner/repo.git（SCP 风格）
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
    if segments.len() < 2 {
        return None;
    }
    // 取最后两段：兼容 GHE 上带组织前缀的路径（`group/sub/repo`）。
    let name = segments[segments.len() - 1].trim_end_matches(".git");
    let owner = segments[segments.len() - 2];
    if owner.is_empty() || name.is_empty() {
        return None;
    }
    // 拒绝可疑的路径注入字符（远程 URL 来自用户配置，仍做最小防御）。
    if !is_valid_segment(owner) || !is_valid_segment(name) {
        return None;
    }
    Some(RemoteRepo {
        host,
        owner: owner.to_string(),
        name: name.to_string(),
    })
}

fn is_valid_segment(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        && !s.starts_with('.')
}

/// 从一组 remote URL 中挑选 GitHub 形态的地址。
///
/// 优先匹配已登录账户的服务器；**未匹配时只允许回退到 `github.com`**，
/// 绝不把 GitLab/Gitea 等第三方远程当作 GitHub（否则会用 GitHub 账户去查询
/// 同名仓库，可能展示/操作别人的仓库）。
pub fn detect_remote<'a, I>(urls: I, servers: &[GithubServer]) -> Option<RemoteRepo>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut fallback: Option<RemoteRepo> = None;
    for url in urls {
        if let Some(repo) = parse_remote(url) {
            if servers.iter().any(|s| repo.is_on(s)) {
                return Some(repo);
            }
            if fallback.is_none() && repo.host == GITHUB_COM {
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
            "https://github.com/acme/app.git",
            "https://github.com/acme/app",
            "https://token@github.com/acme/app.git",
            "http://github.com/acme/app.git/",
        ] {
            let repo = parse_remote(url).unwrap_or_else(|| panic!("应解析: {url}"));
            assert_eq!(repo.host, "github.com");
            assert_eq!(repo.full_name(), "acme/app");
        }
    }

    #[test]
    fn parses_ssh_forms() {
        for url in [
            "git@github.com:acme/app.git",
            "ssh://git@github.com/acme/app.git",
            "ssh://git@github.com:22/acme/app.git",
        ] {
            let repo = parse_remote(url).unwrap_or_else(|| panic!("应解析: {url}"));
            assert_eq!(repo.host, "github.com");
            assert_eq!(repo.ssh_clone_url(), "git@github.com:acme/app.git");
        }
    }

    #[test]
    fn supports_enterprise_hosts() {
        let repo = parse_remote("https://ghe.example.com/acme/app.git").unwrap();
        assert_eq!(repo.host, "ghe.example.com");
        assert!(repo.is_on(&GithubServer::parse("ghe.example.com").unwrap()));
        assert!(!repo.is_on(&GithubServer::github_com()));
    }

    #[test]
    fn strips_git_suffix_and_trailing_slash() {
        let repo = parse_remote("https://github.com/acme/app.git/").unwrap();
        assert_eq!(repo.name, "app");
    }

    #[test]
    fn takes_last_two_path_segments() {
        let repo = parse_remote("https://ghe.example.com/group/sub/app.git").unwrap();
        assert_eq!(repo.full_name(), "sub/app");
    }

    #[test]
    fn rejects_non_remote_urls() {
        for url in [
            "",
            "file:///tmp/repo",
            "C:\\work\\repo",
            "/srv/git/repo",
            "../repo",
            "https://github.com/acme",
            "not-a-remote",
        ] {
            assert!(parse_remote(url).is_none(), "不应解析: {url}");
        }
    }

    #[test]
    fn detect_prefers_logged_in_server() {
        let servers = vec![GithubServer::parse("ghe.example.com").unwrap()];
        let found = detect_remote(
            [
                "https://gitlab.com/acme/app.git",
                "https://ghe.example.com/acme/app.git",
            ],
            &servers,
        )
        .unwrap();
        assert_eq!(found.host, "ghe.example.com");
    }

    #[test]
    fn detect_rejects_non_github_when_no_server_matches() {
        // W-04：GitLab / 第三方托管不得回退成 GitHub（否则会查询同名 GitHub 仓库）。
        let servers = vec![GithubServer::github_com()];
        assert!(detect_remote(["https://gitlab.com/acme/app.git"], &servers).is_none());
        assert!(detect_remote(["https://gitea.example.com/acme/app.git"], &servers).is_none());
    }

    #[test]
    fn detect_falls_back_to_github_com_only() {
        // 未登录时允许识别 github.com（克隆对话框在登录前也能用）。
        assert!(detect_remote(["https://github.com/acme/app.git"], &[]).is_some());
        assert!(detect_remote(["https://gitlab.com/acme/app.git"], &[]).is_none());
    }
}
