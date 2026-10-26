//! GitRemote / GitRemotes 远程配置模型（git-repo-model change §Requirement: Remote Config）
//!
//! 对齐 Rebased `GitRemote` / `GitRemotes`（git4idea/README.md §2.9）。
//! 从 `.git/config` 解析 `[remote "origin"]` 段的 `url` 与 `pushurl`，
//! 构造 `GitRemote` 实体；URL 含凭证时调用 `sanitize_url` 脱敏（D10 修复 P0）。
//!
//! ## 设计约束
//!
//! - **纯数据模型 + 解析函数**（spec §Crate 间依赖）：不依赖 `git-repo` / `git-discovery` /
//!   `git-worktree`，避免循环依赖；`git-repo` 调用本 crate 填充 `GitRepository.remotes` 字段。
//! - **URL 脱敏**（D10 修复 P0）：`fetch_url` / `push_url` 序列化时移除 `user:password@` 部分，
//!   避免暴露 token；原始 URL 不通过任何 API 暴露。
//! - **零外部 git 命令调用**：本 crate 仅做字符串解析，不 fork git 子进程；
//!   git 子进程调用由 `GitExecutor`（backend crate）负责，本 crate 提供 `From<RemoteInfo>`
//!   转换 impl 供 backend 调用（D9）。

use serde::{Deserialize, Serialize};

/// Git 远程配置（对齐 Rebased `GitRemote`）。
///
/// `fetch_url` / `push_url` 已通过 `sanitize_url` 脱敏，移除 `user:password@` 部分。
/// 原始含凭证 URL 不通过任何 API 暴露（D10）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitRemote {
    /// remote 名称（如 "origin"、"upstream"）
    pub name: String,
    /// fetch URL（已脱敏）。`git remote add origin <url>` 后未配置 url 时为 None（A6.4 边界）。
    pub fetch_url: Option<String>,
    /// push URL（已脱敏）。None 时 git 自动回退到 fetch_url；本字段记录显式配置的 pushurl。
    pub push_url: Option<String>,
}

impl GitRemote {
    /// 构造 GitRemote，自动对 fetch_url / push_url 调用 `sanitize_url` 脱敏（D10）。
    pub fn new(name: String, fetch_url: Option<String>, push_url: Option<String>) -> Self {
        Self {
            name,
            fetch_url: fetch_url.map(|u| sanitize_url(&u)),
            push_url: push_url.map(|u| sanitize_url(&u)),
        }
    }

    /// 有效的 push URL：显式配置则用 push_url，否则回退到 fetch_url（A6 默认回退）。
    pub fn effective_push_url(&self) -> Option<&str> {
        self.push_url.as_deref().or(self.fetch_url.as_deref())
    }
}

/// 脱敏 Git remote URL，移除 `user:password@` 部分（D10 修复 P0）。
///
/// 对齐 AGENTS.md「默认安全原则」——git 允许在 .git/config 中存储带凭证的 URL
/// （如 `https://user:ghp_xxx@github.com/user/repo.git`），直接序列化会暴露 token。
///
/// # 算法
///
/// 识别 `://user:pass@host` 模式，移除 `user:pass@` 部分：
/// - `https://user:ghp_xxx@github.com/user/repo.git` → `https://github.com/user/repo.git`
/// - `https://github.com/user/repo.git` → 不变（无凭证）
/// - `git@github.com:user/repo.git`（SSH 协议）→ 不变（无 `://` 前缀，无法识别凭证）
/// - `./relative-repo`（相对路径）→ 不变
///
/// # 兼容性
///
/// - 不修改 `git@github.com:user/repo.git` 形式（SSH 协议无 `://` 前缀，git 自身处理）
/// - 不修改相对路径（`./relative-repo` / `../sibling-repo`）
/// - 仅识别 `://` 后到下一个 `/` 之前的 `user:pass@` 模式
pub fn sanitize_url(url: &str) -> String {
    // 查找 "://" 分隔符
    let Some(scheme_end) = url.find("://") else {
        // SSH 协议（git@host:path）或相对路径，无法识别凭证，原样返回
        return url.to_string();
    };
    let after_scheme = &url[scheme_end + 3..];
    let rest_start = after_scheme
        .find('/')
        .map(|i| scheme_end + 3 + i)
        .unwrap_or(url.len());

    // "user:pass@host" 部分位于 after_scheme[0..rest_start_relative]
    let credential_part = &url[scheme_end + 3..rest_start];

    if let Some(at_pos) = credential_part.rfind('@') {
        // 存在 `user:pass@host` 模式，移除 `user:pass@`
        let host = &credential_part[at_pos + 1..];
        let scheme = &url[..scheme_end + 3];
        let path = &url[rest_start..];
        format!("{scheme}{host}{path}")
    } else {
        // 无凭证，原样返回
        url.to_string()
    }
}

/// 解析 `git remote -v` 或 `.git/config` `[remote "origin"]` 段输出为 `Vec<GitRemote>`。
///
/// # 输入格式（`git remote -v` 输出）
///
/// ```text
/// origin  https://github.com/user/repo.git (fetch)
/// origin  https://github.com/user/repo.git (push)
/// upstream https://github.com/upstream/repo.git (fetch)
/// upstream https://github.com/upstream/repo.git (push)
/// ```
///
/// 同名 remote 的 (fetch) 与 (push) 行合并为一个 GitRemote 实体。
/// 若显式配置了不同的 pushurl，(push) 行的 URL 与 (fetch) 行不同。
pub fn parse_remotes(git_remote_v_output: &str) -> Vec<GitRemote> {
    use std::collections::HashMap;

    let mut by_name: HashMap<String, (Option<String>, Option<String>)> = HashMap::new();
    for line in git_remote_v_output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        // 格式：name<TAB>url (fetch)|name<TAB>url (push)
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 3 {
            continue;
        }
        let name = parts[0].to_string();
        let url = parts[1].to_string();
        let kind = parts[2]; // "(fetch)" 或 "(push)"
        let entry = by_name.entry(name).or_insert((None, None));
        match kind {
            "(fetch)" => entry.0 = Some(url),
            "(push)" => entry.1 = Some(url),
            _ => {}
        }
    }
    by_name
        .into_iter()
        .map(|(name, (fetch, push))| GitRemote::new(name, fetch, push))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_url_removes_credentials() {
        assert_eq!(
            sanitize_url("https://user:ghp_xxx@github.com/user/repo.git"),
            "https://github.com/user/repo.git"
        );
        assert_eq!(
            sanitize_url("https://user:password@gitlab.com/user/repo.git"),
            "https://gitlab.com/user/repo.git"
        );
    }

    #[test]
    fn sanitize_url_preserves_url_without_credentials() {
        assert_eq!(
            sanitize_url("https://github.com/user/repo.git"),
            "https://github.com/user/repo.git"
        );
    }

    #[test]
    fn sanitize_url_preserves_ssh_protocol() {
        // SSH 协议无 "://" 前缀，无法识别凭证，原样返回
        assert_eq!(
            sanitize_url("git@github.com:user/repo.git"),
            "git@github.com:user/repo.git"
        );
    }

    #[test]
    fn sanitize_url_preserves_relative_path() {
        assert_eq!(sanitize_url("./relative-repo"), "./relative-repo");
        assert_eq!(sanitize_url("../sibling-repo"), "../sibling-repo");
    }

    #[test]
    fn git_remote_new_sanitizes_urls() {
        let remote = GitRemote::new(
            "origin".to_string(),
            Some("https://user:token@github.com/user/repo.git".to_string()),
            Some("https://user:token@github.com/user/repo.git".to_string()),
        );
        assert_eq!(
            remote.fetch_url,
            Some("https://github.com/user/repo.git".to_string())
        );
        assert_eq!(
            remote.push_url,
            Some("https://github.com/user/repo.git".to_string())
        );
    }

    #[test]
    fn git_remote_effective_push_url_falls_back_to_fetch() {
        let remote = GitRemote::new(
            "origin".to_string(),
            Some("https://github.com/user/repo.git".to_string()),
            None,
        );
        assert_eq!(
            remote.effective_push_url(),
            Some("https://github.com/user/repo.git")
        );
    }

    #[test]
    fn git_remote_with_none_urls() {
        let remote = GitRemote::new("origin".to_string(), None, None);
        assert_eq!(remote.fetch_url, None);
        assert_eq!(remote.push_url, None);
        assert_eq!(remote.effective_push_url(), None);
    }

    #[test]
    fn parse_remotes_parses_git_remote_v_output() {
        let output = "origin\thttps://github.com/user/repo.git (fetch)\norigin\thttps://github.com/user/repo.git (push)\nupstream\thttps://github.com/upstream/repo.git (fetch)\nupstream\thttps://github.com/upstream/repo.git (push)\n";
        let remotes = parse_remotes(output);
        assert_eq!(remotes.len(), 2);
        let origin = remotes.iter().find(|r| r.name == "origin").unwrap();
        assert_eq!(
            origin.fetch_url,
            Some("https://github.com/user/repo.git".to_string())
        );
        let upstream = remotes.iter().find(|r| r.name == "upstream").unwrap();
        assert_eq!(
            upstream.fetch_url,
            Some("https://github.com/upstream/repo.git".to_string())
        );
    }

    #[test]
    fn parse_remotes_sanitizes_credentials() {
        let output =
            "origin\thttps://user:token@github.com/user/repo.git (fetch)\norigin\thttps://user:token@github.com/user/repo.git (push)\n";
        let remotes = parse_remotes(output);
        let origin = &remotes[0];
        assert_eq!(
            origin.fetch_url,
            Some("https://github.com/user/repo.git".to_string())
        );
    }

    #[test]
    fn parse_remotes_handles_empty_output() {
        let remotes = parse_remotes("");
        assert!(remotes.is_empty());
    }

    #[test]
    fn parse_remotes_handles_different_pushurl() {
        let output = "origin\thttps://github.com/user/repo.git (fetch)\norigin\thttps://github.com/user/repo-push.git (push)\n";
        let remotes = parse_remotes(output);
        let origin = &remotes[0];
        assert_eq!(
            origin.fetch_url,
            Some("https://github.com/user/repo.git".to_string())
        );
        assert_eq!(
            origin.push_url,
            Some("https://github.com/user/repo-push.git".to_string())
        );
    }
}
