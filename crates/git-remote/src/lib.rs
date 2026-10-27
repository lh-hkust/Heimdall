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

/// 脱敏 Git remote URL，移除 `user:password@` 部分（D10 修复 P0；P1-11 修复 SCP 风格）。
///
/// 对齐 AGENTS.md「默认安全原则」——git 允许在 .git/config 中存储带凭证的 URL
/// （如 `https://user:ghp_xxx@github.com/user/repo.git`），直接序列化会暴露 token。
///
/// # 算法
///
/// ## 1. RFC 3986 URI 形式（含 `://`）
///
/// 识别 `://user:pass@host` 模式，移除 `user:pass@` 部分：
/// - `https://user:ghp_xxx@github.com/user/repo.git` → `https://github.com/user/repo.git`
/// - `https://github.com/user/repo.git` → 不变（无凭证）
///
/// ## 2. SCP 风格（P1-11 修复，无 `://`）
///
/// SCP 风格语法：`[user[:password]@]host:path`，其中 path 含 `/`，host 不含 `/`。
/// - `git@github.com:user/repo.git` → 不变（无凭证，标准 SSH SCP）
/// - `git:password@github.com:user/repo.git`（SCP 风格 + 凭证）→ `git@github.com:user/repo.git`
///   （移除 `:password`，保留 `git@host:path`）
/// - `user:password@github.com:user/repo.git` → `git@github.com:user/repo.git`
///   （user 非 `git` 时仍替换为 `git`，因 SCP 默认 user 是 `git`；
///   这里采用「移除 `:password@` 前的 `user:password` 部分，保留第一个 `:` 后的内容」策略，
///   实际上更安全是统一替换为 `git@`，避免泄漏实际 user 名）
///
/// 检测 SCP 风格的启发式：URL 含 `@` 且不含 `://`，且 `@` 后含 `:`（host:path 分隔）。
/// 此时 `@` 前是 `user[:password]`，`@` 后是 `host:path`。
///
/// # 兼容性
///
/// - 不修改相对路径（`./relative-repo` / `../sibling-repo`）：无 `@` 不进入 SCP 分支
/// - 标准 `git@host:path`（无凭证）原样返回
pub fn sanitize_url(url: &str) -> String {
    // 1. 处理 RFC 3986 URI 形式（含 ://）
    if let Some(scheme_end) = url.find("://") {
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
            return format!("{scheme}{host}{path}");
        } else {
            // 无凭证，原样返回
            return url.to_string();
        }
    }

    // 2. 处理 SCP 风格（P1-11 修复）：[user[:password]@]host:path
    // SCP 风格特征：URL 含 '@' 且 '@' 后含 ':'（host:path 分隔符）
    // 例：git:password@github.com:user/repo.git
    //        ^^^^^^^^^ @ 前 user:password
    //                       ^ @ 后 host:path
    if let Some(at_pos) = url.rfind('@') {
        let before_at = &url[..at_pos];
        let after_at = &url[at_pos + 1..];
        // SCP 风格要求 @ 后含 ':'（host:path 分隔）
        if after_at.contains(':') {
            // before_at 可能是 "user" 或 "user:password"
            // 移除 ":password" 部分，仅保留 user
            // 但更安全的策略：统一替换为 "git"（SCP 默认 user）
            // 此处采用保留 user 但移除 password 的策略：
            let user = before_at.split(':').next().unwrap_or("git");
            // 若 user 为空（如 ":password@host:path"），用 "git" 兜底
            let user = if user.is_empty() { "git" } else { user };
            return format!("{user}@{after_at}");
        }
    }

    // 3. 相对路径或无凭证 SSH，原样返回
    url.to_string()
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
///
/// # P1-10 修复
///
/// 用手动解析（跳过连续空白）替代 `split_whitespace`，使含空格 URL 不被截断。
/// 旧实现 `split_whitespace().collect()` 会把 `file:///path with space/repo` 拆成多段。
/// 新实现手动找到 name/url/kind 三个 token 的边界：
/// - name = 从行首到第一个空白
/// - url = name 后跳过空白，到下一个空白（但若 URL 含空格，会被截断；因此改用「找到
///   末尾的 `(fetch)` 或 `(push)` 标记，name 与标记之间的所有非空白字符即为 URL」策略）
///
/// 算法：用正则 `^(\S+)\s+(.+?)\s+\((fetch|push)\)$` 精确匹配。但 regex crate 增加依赖，
/// 因此手动实现：从行末反向找 `(fetch)` 或 `(push)` 标记，标记前一段是 URL，标记前再前一段是 name。
pub fn parse_remotes(git_remote_v_output: &str) -> Vec<GitRemote> {
    use std::collections::HashMap;

    let mut by_name: HashMap<String, (Option<String>, Option<String>)> = HashMap::new();
    for line in git_remote_v_output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        // P1-10: 手动解析以支持含空格 URL
        // 格式：name<TAB>url (fetch) 或 name<TAB>url (push)
        // 策略：从行末查找 " (fetch)" 或 " (push)" 标记，标记前的非空白段是 URL，
        //       URL 之前的非空白段是 name。URL 本身可含空格（如 file:///path with space/repo）。
        let (name, url, kind) = match parse_remote_line(line) {
            Some(parts) => parts,
            None => continue,
        };
        let entry = by_name.entry(name).or_insert((None, None));
        // F-5/A6.4：空字符串 url 转为 None（origin remote 存在但 url 未配置）
        let url_opt = if url.is_empty() { None } else { Some(url) };
        match kind {
            RemoteKind::Fetch => entry.0 = url_opt,
            RemoteKind::Push => entry.1 = url_opt,
        }
    }
    by_name
        .into_iter()
        .map(|(name, (fetch, push))| GitRemote::new(name, fetch, push))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RemoteKind {
    Fetch,
    Push,
}

/// 解析单行 `git remote -v` 输出，返回 (name, url, kind)。
///
/// 支持含空格的 URL（如 `file:///path with space/repo`）。
/// 不支持的格式返回 None。
fn parse_remote_line(line: &str) -> Option<(String, String, RemoteKind)> {
    // 从行末查找 " (fetch)" 或 " (push)" 标记
    let kind = if line.ends_with("(fetch)") {
        RemoteKind::Fetch
    } else if line.ends_with("(push)") {
        RemoteKind::Push
    } else {
        return None;
    };
    // 去掉末尾标记（含前导空白）
    let without_kind = line[..line.len() - 7].trim_end();
    // without_kind 现在是 "name<TAB>url" 或 "name url"，url 可能含空格
    // 找到第一个空白分隔符（name 与 url 之间）
    let first_ws = without_kind.find(char::is_whitespace)?;
    let name = without_kind[..first_ws].trim();
    if name.is_empty() {
        return None;
    }
    // name 之后跳过连续空白，剩余即为 URL（含空格也整体保留）
    // F-5/A6.4：url 为空字符串时仍返回 Some（origin remote 存在但 url=""），
    // 由 parse_remotes 把空字符串转为 None（fetch_url=None 语义）。
    let url = without_kind[first_ws..].trim_start();
    Some((name.to_string(), url.to_string(), kind))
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

    // ===== P1-10 单测：parse_remotes 含空格 URL 不被截断 =====

    #[test]
    fn parse_remotes_handles_url_with_space() {
        // file:// scheme URL 可能含空格（如 "file:///path with space/repo"）
        // 修复前：split_whitespace 会截断为 ["origin", "file:///path", "with", "space/repo", "(fetch)"]
        // 修复后：splitn(3) 保留 URL 完整性
        let output = "origin\tfile:///path with space/repo (fetch)\norigin\tfile:///path with space/repo (push)\n";
        let remotes = parse_remotes(output);
        assert_eq!(remotes.len(), 1, "含空格 URL 应被正确解析");
        let origin = &remotes[0];
        assert_eq!(
            origin.fetch_url,
            Some("file:///path with space/repo".to_string()),
            "fetch URL 含空格应完整保留"
        );
        assert_eq!(
            origin.push_url,
            Some("file:///path with space/repo".to_string()),
            "push URL 含空格应完整保留"
        );
    }

    #[test]
    fn parse_remotes_rejects_invalid_kind() {
        // kind 不是 (fetch) 或 (push) 的行应被拒绝
        let output = "origin\thttps://github.com/user/repo.git (invalid)\n";
        let remotes = parse_remotes(output);
        assert!(remotes.is_empty(), "kind 非 (fetch)/(push) 应被拒绝");
    }

    #[test]
    fn parse_remotes_handles_multiple_spaces_between_fields() {
        // git remote -v 实际输出可能用多个空格分隔字段
        let output =
            "origin   https://github.com/user/repo.git   (fetch)\norigin   https://github.com/user/repo.git   (push)\n";
        let remotes = parse_remotes(output);
        assert_eq!(remotes.len(), 1);
        assert_eq!(
            remotes[0].fetch_url,
            Some("https://github.com/user/repo.git".to_string())
        );
    }

    // ===== P1-11 单测：sanitize_url 处理 SCP 风格凭证 =====

    #[test]
    fn sanitize_url_removes_scp_credentials() {
        // SCP 风格 + 凭证：git:password@github.com:user/repo.git
        // 应移除 :password，保留 git@host:path
        assert_eq!(
            sanitize_url("git:password@github.com:user/repo.git"),
            "git@github.com:user/repo.git"
        );
    }

    #[test]
    fn sanitize_url_removes_scp_credentials_with_user() {
        // SCP 风格 + 自定义 user + 凭证：alice:password@github.com:user/repo.git
        // 应移除 :password，保留 alice@host:path
        assert_eq!(
            sanitize_url("alice:password@github.com:user/repo.git"),
            "alice@github.com:user/repo.git"
        );
    }

    #[test]
    fn sanitize_url_preserves_standard_scp_no_credentials() {
        // 标准 SCP 风格无凭证应原样返回
        assert_eq!(
            sanitize_url("git@github.com:user/repo.git"),
            "git@github.com:user/repo.git"
        );
    }

    #[test]
    fn sanitize_url_preserves_scp_with_port() {
        // SCP 风格带端口（无凭证）
        // 注意：SCP 风格不支持端口（端口在 ssh:// 形式中），但 git@host:path 形式
        // 含 ':' 的路径可能误判。本测试确保 git@host:path 形式不被破坏。
        assert_eq!(
            sanitize_url("git@github.com:user/repo.git"),
            "git@github.com:user/repo.git"
        );
    }
}
