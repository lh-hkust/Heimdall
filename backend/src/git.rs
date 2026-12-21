use std::path::Path;
use std::time::Duration;

use tokio::io::AsyncReadExt;

use crate::error::{AppError, AppResult};
use crate::model::{
    BranchInfo, ChangeEntry, CommitEntry, FileHistoryEntry, RemoteInfo, StashEntry, StatusResponse,
};
// Re-export from process module for backward compatibility.
use crate::process::event::ConflictDetector;
use crate::process::event::EventDetector;
pub(crate) use crate::process::event::CONFLICT_SIGNALS;
pub use crate::process::git_executor::{
    GitCommandBudget, GitExecutor, GitOutput, BINARY_SNIFF_SIZE, COMPLEX_OP_TIMEOUT,
    SIMPLE_OP_TIMEOUT,
};

/// 还原 `git` 引用路径（`"..."` + `\\`/八进制转义，core.quotePath 行为）。
fn unquote_git_path(raw: &str) -> String {
    let s = raw.trim();
    if s.len() < 2 || !s.starts_with('"') || !s.ends_with('"') {
        return s.to_string();
    }
    let inner = &s.as_bytes()[1..s.len() - 1];
    let mut out: Vec<u8> = Vec::with_capacity(inner.len());
    let mut i = 0usize;
    while i < inner.len() {
        if inner[i] == b'\\' && i + 1 < inner.len() {
            let n = inner[i + 1];
            if (b'0'..=b'7').contains(&n) {
                let mut val = 0u32;
                let mut k = i + 1;
                while k < inner.len() && k < i + 4 && (b'0'..=b'7').contains(&inner[k]) {
                    val = val * 8 + (inner[k] - b'0') as u32;
                    k += 1;
                }
                out.push(val as u8);
                i = k;
                continue;
            }
            match n {
                b'\\' => out.push(b'\\'),
                b'"' => out.push(b'"'),
                b't' => out.push(b'\t'),
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                other => out.push(other),
            }
            i += 2;
            continue;
        }
        out.push(inner[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

// P0-2 R1 整改：op_in_progress 委托 crates/git-repo/src/state.rs::detect_state,
// 统一优先级为 spec A3.7。detect_state 是纯 fs 检测函数,返回 GitRepositoryState,
// 由 op_in_progress 转换为 Option<String>（向后兼容 13 处 api.rs 调用点）。
//
// remotes/is_git_repo/worktrees/submodules 4 个方法保留在 GitExecutor 不迁移：
// 它们依赖 GitExecutor.run_utf8 等 GitExecutor 内部状态（并发控制、超时、UTF-8 解码）,
// crate 化会破坏封装；crates/git-repo 提供 parse_remotes / parse_worktree_list_porcelain
// /parse_gitmodules_content 等纯解析函数,backend 调用 GitExecutor 方法获取 git 子进程输出后
// 调用 crate 解析函数（D9 已在 git-repo/src/lib.rs refresh_state 接线）。
use git_repo::{detect_state, GitRepositoryState};

/// T0: 3.1.5 凭证存储——认证失败 stderr 模式（git 401/凭证过期）
/// 注意：不含 "Host key verification failed"（known_hosts 问题，非凭证问题）。
/// 注意：不含 "Permission denied"（文件系统权限，见 [`PERMISSION_DENIED_SIGNALS`]）。
pub(crate) const AUTH_FAILURE_SIGNALS: &[&str] = &[
    "Authentication failed",
    "authentication failed",
    "could not read Username",
    "Invalid username or password",
    "fatal: could not read Password",
    "Permission denied (publickey)",
];

/// 检查 git stderr 是否包含认证失败模式。
pub fn is_auth_failure(stderr: &str) -> bool {
    AUTH_FAILURE_SIGNALS.iter().any(|s| stderr.contains(s))
}

/// git-cmd-framework：磁盘满 stderr 模式。
pub(crate) const DISK_FULL_SIGNALS: &[&str] =
    &["No space left", "no space left", "disk full", "Disk full"];

/// 检查 git stderr 是否包含磁盘满模式。
pub fn is_disk_full(stderr: &str) -> bool {
    DISK_FULL_SIGNALS.iter().any(|s| stderr.contains(s))
}

/// git-cmd-framework：仓库损坏 stderr 模式。
pub(crate) const REPO_CORRUPT_SIGNALS: &[&str] = &[
    "bad ref",
    "bad ref HEAD",
    "corrupt",
    "not a git repository",
    "not a git dir",
    "fatal: bad object",
    "loose object",
    "missing object",
];

/// 检查 git stderr 是否包含仓库损坏模式。
pub fn is_repo_corrupt(stderr: &str) -> bool {
    REPO_CORRUPT_SIGNALS.iter().any(|s| stderr.contains(s))
}

/// git-cmd-framework：网络重置 stderr 模式（非超时的网络中断）。
pub(crate) const NETWORK_RESET_SIGNALS: &[&str] = &[
    "Connection reset",
    "connection reset",
    "Connection refused",
    "SSL error",
    "ssl error",
    "RPC failed",
    "rpc failed",
    "Could not resolve host",
    "Could not connect to host",
    "Connection timed out",
];

/// 检查 git stderr 是否包含网络重置模式。
pub fn is_network_reset(stderr: &str) -> bool {
    NETWORK_RESET_SIGNALS.iter().any(|s| stderr.contains(s))
}

/// git-cmd-framework：文件系统权限拒绝 stderr 模式。
/// 注意：不含 "Permission denied (publickey)"（属认证失败，见 [`AUTH_FAILURE_SIGNALS`]）。
pub(crate) const PERMISSION_DENIED_SIGNALS: &[&str] = &[
    "Permission denied",
    "permission denied",
    "Operation not permitted",
    "Access denied",
];

/// 检查 git stderr 是否包含文件系统权限拒绝模式。
/// 注意：与 [`is_auth_failure`] 互斥——"Permission denied (publickey)" 归认证失败，
/// 纯 "Permission denied"（无 publickey 后缀）归文件系统权限。
pub fn is_permission_denied(stderr: &str) -> bool {
    // 先排除认证失败的 "Permission denied (publickey)"，再匹配文件系统权限
    if is_auth_failure(stderr) {
        return false;
    }
    PERMISSION_DENIED_SIGNALS.iter().any(|s| stderr.contains(s))
}

/// 提取 git 失败的可诊断细节（R3 P2）。
///
/// 子进程异常终止（被信号杀死 / spawn 后立即退出 / Windows 0x800700e8 等）时
/// stderr 常为空，直接拼接 `out.stderr.trim()` 会产出不可诊断的
/// `"git status 失败: "`（R3 实测 A3.3 → 500 `{"message":"git status 失败: "}`）。
/// 此时退化为携带 exit_code 的说明，便于定位。
///
/// 注意：调用点若同时用返回值做语义匹配（`contains(...)` / `is_auth_failure`
/// / `detect_conflict`），stderr 为空时返回的诊断文案不会误命中这些模式，
/// 与原始空串行为一致（它们都不会匹配诊断前缀）。
pub(crate) fn stderr_detail(out: &GitOutput) -> String {
    let stderr = out.stderr.trim();
    if !stderr.is_empty() {
        return stderr.to_string();
    }
    let code = match out.exit_code {
        Some(c) => format!("exit_code={c}"),
        None => "exit_code=None(被信号终止)".to_string(),
    };
    // 只有“无退出码”才可能是异常终止；正常非零退出且 stderr 为空不应恐吓用户。
    if out.exit_code.is_none() {
        format!("{code} (stderr 为空，进程可能被信号终止)")
    } else {
        code
    }
}

/// git-cmd-framework P0 修复（D1/D5）：统一 git 错误分类。
///
/// 将 `GitOutput`（success=false）分类为对应的 `AppError` 变体：
/// - `exit_code=None` → `SignalTerminated`（信号终止）
/// - stderr 含认证失败模式 → `AuthenticationFailed`（既有接线，保留兼容）
/// - stderr 含磁盘满模式 → `DiskFull`
/// - stderr 含仓库损坏模式 → `RepoCorrupt`
/// - stderr 含网络重置模式 → `NetworkReset`
/// - stderr 含文件系统权限模式 → `PermissionDenied`
/// - 其他 exit_code!=0 → `GitError`（笼统兜底）
///
/// 调用方在 `!out.success` 时调用此函数替代笼统 `AppError::git_error`，
/// 实现错误分类体系接线（审查报告 D1/D5 P0 修复）。
pub fn classify_git_error(out: &GitOutput) -> AppError {
    // 信号终止（exit_code=None）：子进程被信号杀死，非正常退出
    if out.exit_code.is_none() {
        return AppError::signal_terminated(format!(
            "git 进程被信号终止 (stderr: {})",
            stderr_detail(out)
        ));
    }
    let stderr = out.stderr.trim();
    // 按特异性排序检查错误模式
    if is_auth_failure(stderr) {
        return AppError::authentication_failed(format!("git 认证失败: {stderr}"));
    }
    if is_disk_full(stderr) {
        return AppError::disk_full(format!("git 磁盘满: {stderr}"));
    }
    if is_repo_corrupt(stderr) {
        return AppError::repo_corrupt(format!("git 仓库损坏: {stderr}"));
    }
    if is_network_reset(stderr) {
        return AppError::network_reset(format!("git 网络中断: {stderr}"));
    }
    if is_permission_denied(stderr) {
        return AppError::permission_denied(format!("git 权限拒绝: {stderr}"));
    }
    // 兜底：笼统 git_error
    AppError::git_error(format!("git 失败: {}", stderr_detail(out)))
}

#[cfg(test)]
mod auth_failure_tests {
    use super::*;

    #[test]
    fn detects_authentication_failed() {
        assert!(is_auth_failure(
            "fatal: Authentication failed for 'https://github.com/'"
        ));
        assert!(is_auth_failure("remote: Invalid username or password"));
        assert!(is_auth_failure(
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled"
        ));
        assert!(is_auth_failure("Permission denied (publickey)."));
    }

    #[test]
    fn does_not_detect_host_key_verification() {
        // R1 审查问题 2.2.1：Host key verification failed 是 known_hosts 问题，
        // 不是凭证问题，不应归类为认证失败。
        assert!(!is_auth_failure("Host key verification failed."));
    }

    #[test]
    fn does_not_detect_network_errors() {
        assert!(!is_auth_failure(
            "fatal: unable to access 'https://github.com/': Could not resolve host"
        ));
        assert!(!is_auth_failure(
            "fatal: unable to access 'https://github.com/': Operation timed out"
        ));
    }

    #[test]
    fn empty_stderr_is_not_auth_failure() {
        assert!(!is_auth_failure(""));
    }

    /// 验证 is_auth_failure → AUTHENTICATION_FAILED 错误码转换路径。
    /// fetch/pull/push/clone 在检测到认证失败 stderr 后应返回
    /// AppError::authentication_failed（code="AUTHENTICATION_FAILED"，HTTP 401）。
    #[test]
    fn auth_failure_produces_authentication_failed_error() {
        let err = crate::error::AppError::authentication_failed("认证失败，凭证可能已过期");
        assert_eq!(err.code(), "AUTHENTICATION_FAILED");
        assert_eq!(err.status(), axum::http::StatusCode::UNAUTHORIZED);
        assert!(err.message().contains("认证失败"));
    }

    /// 验证 is_auth_failure 对各种 git 认证失败 stderr 的识别，
    /// 确保与 AUTH_FAILURE_SIGNALS 列表一致。
    #[test]
    fn auth_failure_signals_all_match() {
        // 每个 AUTH_FAILURE_SIGNALS 项都应被识别
        for signal in AUTH_FAILURE_SIGNALS {
            let stderr = format!("fatal: {signal} for 'https://github.com/'");
            assert!(
                is_auth_failure(&stderr),
                "AUTH_FAILURE_SIGNALS 项未被识别: {signal}"
            );
        }
    }
}

#[cfg(test)]
mod error_pattern_tests {
    use super::*;

    #[test]
    fn detects_disk_full() {
        assert!(is_disk_full("fatal: write error: No space left on device"));
        assert!(is_disk_full("error: disk full"));
        assert!(!is_disk_full("fatal: Authentication failed"));
        assert!(!is_disk_full(""));
    }

    #[test]
    fn detects_repo_corrupt() {
        assert!(is_repo_corrupt("fatal: bad ref HEAD"));
        assert!(is_repo_corrupt("fatal: not a git repository"));
        assert!(is_repo_corrupt("error: corrupt loose object"));
        assert!(is_repo_corrupt("fatal: bad object HEAD"));
        assert!(!is_repo_corrupt("fatal: Authentication failed"));
        assert!(!is_repo_corrupt(""));
    }

    #[test]
    fn detects_network_reset() {
        assert!(is_network_reset(
            "fatal: unable to access: Connection reset by peer"
        ));
        assert!(is_network_reset("SSL error: certificate verify failed"));
        assert!(is_network_reset("RPC failed; HTTP 503"));
        assert!(is_network_reset("Could not resolve host"));
        assert!(!is_network_reset("fatal: Authentication failed"));
        assert!(!is_network_reset(""));
    }

    #[test]
    fn detects_permission_denied() {
        // 纯文件系统权限
        assert!(is_permission_denied("fatal: Permission denied"));
        assert!(is_permission_denied(
            "error: cannot open '.git/index.lock': Permission denied"
        ));
        assert!(is_permission_denied("Operation not permitted"));
        // 认证失败的 "Permission denied (publickey)" 不归文件系统权限
        assert!(!is_permission_denied("Permission denied (publickey)"));
        assert!(!is_permission_denied("fatal: Authentication failed"));
        assert!(!is_permission_denied(""));
    }

    #[test]
    fn error_pattern_signals_all_match() {
        for signal in DISK_FULL_SIGNALS {
            assert!(is_disk_full(signal), "DISK_FULL_SIGNALS 项未识别: {signal}");
        }
        for signal in REPO_CORRUPT_SIGNALS {
            assert!(
                is_repo_corrupt(signal),
                "REPO_CORRUPT_SIGNALS 项未识别: {signal}"
            );
        }
        for signal in NETWORK_RESET_SIGNALS {
            assert!(
                is_network_reset(signal),
                "NETWORK_RESET_SIGNALS 项未识别: {signal}"
            );
        }
        // PERMISSION_DENIED_SIGNALS 中 "Permission denied" 单独测试（需排除 publickey）
        assert!(is_permission_denied("Permission denied"));
        assert!(is_permission_denied("Operation not permitted"));
        assert!(is_permission_denied("Access denied"));
    }

    #[test]
    fn new_apperror_variants_codes() {
        let err = crate::error::AppError::signal_terminated("被信号终止");
        assert_eq!(err.code(), "SIGNAL_TERMINATED");
        let err = crate::error::AppError::disk_full("磁盘满");
        assert_eq!(err.code(), "DISK_FULL");
        let err = crate::error::AppError::repo_corrupt("仓库损坏");
        assert_eq!(err.code(), "REPO_CORRUPT");
        let err = crate::error::AppError::network_reset("网络重置");
        assert_eq!(err.code(), "NETWORK_RESET");
        let err = crate::error::AppError::permission_denied("权限拒绝");
        assert_eq!(err.code(), "PERMISSION_DENIED");
    }

    // R2 鉴别力测试：classify_git_error 对各错误模式的分类
    // 剥离 classify_git_error 接线（改回笼统 git_error）后，以下测试变红

    /// 审计 R2-08：porcelain v1 `--branch` 头解析（ahead/behind/upstream）。
    #[test]
    fn parse_status_branch_header_matrix() {
        let i = parse_status_branch_header(Some("## main...origin/main [ahead 1, behind 2]"));
        assert_eq!(i.ahead, Some(1));
        assert_eq!(i.behind, Some(2));
        assert_eq!(i.upstream.as_deref(), Some("origin/main"));
        let i = parse_status_branch_header(Some("## main"));
        assert_eq!(i, StatusBranchInfo::default());
        let i = parse_status_branch_header(Some("## HEAD (no branch)"));
        assert_eq!(i, StatusBranchInfo::default());
        let i = parse_status_branch_header(Some("## No commits yet on main"));
        assert_eq!(i, StatusBranchInfo::default());
        let i = parse_status_branch_header(Some("## feat...origin/feat [ahead 3]"));
        assert_eq!(i.ahead, Some(3));
        assert_eq!(i.behind, None);
        let i = parse_status_branch_header(Some("## main...origin/main [behind 5]"));
        assert_eq!(i.ahead, None);
        assert_eq!(i.behind, Some(5));
        // 上游 `[gone]`
        let i = parse_status_branch_header(Some("## main...origin/main [gone]"));
        assert_eq!(i.upstream.as_deref(), Some("origin/main"));
        assert_eq!(i.ahead, None);
    }

    #[test]
    fn split_status_branch_header_strips_nul_record() {
        let raw = b"## main...origin/main [ahead 1] M  a.txt ";
        let (header, body) = split_status_branch_header(raw);
        assert_eq!(header.as_deref(), Some("## main...origin/main [ahead 1]"));
        assert_eq!(body, b"M  a.txt ");
        // 无 header：原样返回
        let raw2 = b"M  a.txt ";
        let (h2, b2) = split_status_branch_header(raw2);
        assert!(h2.is_none());
        assert_eq!(b2, raw2);
    }

    #[test]
    fn classify_signal_terminated() {
        let out = GitOutput {
            stdout: String::new(),
            stderr: String::new(),
            exit_code: None,
            success: false,
            stdout_truncated: false,
            stderr_truncated: false,
        };
        let err = classify_git_error(&out);
        assert_eq!(err.code(), "SIGNAL_TERMINATED");
    }

    #[test]
    fn classify_disk_full() {
        let out = GitOutput {
            stdout: String::new(),
            stderr: "fatal: No space left on device".to_string(),
            exit_code: Some(1),
            success: false,
            stdout_truncated: false,
            stderr_truncated: false,
        };
        let err = classify_git_error(&out);
        assert_eq!(err.code(), "DISK_FULL");
    }

    #[test]
    fn classify_repo_corrupt() {
        let out = GitOutput {
            stdout: String::new(),
            stderr: "fatal: bad ref HEAD".to_string(),
            exit_code: Some(128),
            success: false,
            stdout_truncated: false,
            stderr_truncated: false,
        };
        let err = classify_git_error(&out);
        assert_eq!(err.code(), "REPO_CORRUPT");
    }

    #[test]
    fn classify_network_reset() {
        let out = GitOutput {
            stdout: String::new(),
            stderr: "fatal: Connection reset by peer".to_string(),
            exit_code: Some(1),
            success: false,
            stdout_truncated: false,
            stderr_truncated: false,
        };
        let err = classify_git_error(&out);
        assert_eq!(err.code(), "NETWORK_RESET");
    }

    #[test]
    fn classify_permission_denied() {
        let out = GitOutput {
            stdout: String::new(),
            stderr: "fatal: Permission denied".to_string(),
            exit_code: Some(1),
            success: false,
            stdout_truncated: false,
            stderr_truncated: false,
        };
        let err = classify_git_error(&out);
        assert_eq!(err.code(), "PERMISSION_DENIED");
    }

    #[test]
    fn classify_auth_failure() {
        let out = GitOutput {
            stdout: String::new(),
            stderr: "fatal: Authentication failed".to_string(),
            exit_code: Some(1),
            success: false,
            stdout_truncated: false,
            stderr_truncated: false,
        };
        let err = classify_git_error(&out);
        assert_eq!(err.code(), "AUTHENTICATION_FAILED");
    }

    #[test]
    fn classify_fallback_git_error() {
        let out = GitOutput {
            stdout: String::new(),
            stderr: "fatal: unknown error".to_string(),
            exit_code: Some(1),
            success: false,
            stdout_truncated: false,
            stderr_truncated: false,
        };
        let err = classify_git_error(&out);
        assert_eq!(err.code(), "GIT_ERROR");
    }
}

/// 3.4.5: push outcome (porcelain ref lines + remote messages).
#[derive(Debug, Clone, Default)]
pub struct PushOutcome {
    /// e.g. `*\trefs/heads/main:refs/heads/main\t[new branch]`（保留原始行兼容）
    pub refs: Vec<String>,
    /// 3.4.5 补全：结构化 ref 更新（UI 直接展示，无需再解析英文串）。
    pub ref_updates: Vec<PushRefUpdate>,
    /// `remote:` lines (PR links, hook output, server hints)
    pub remote_messages: Vec<String>,
    /// 从 remote_messages 提取的 PR / MR 链接。
    pub pull_request_links: Vec<String>,
    pub forced: bool,
    pub rejected: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct PushRefUpdate {
    pub flag: String,
    pub from: String,
    pub to: String,
    pub summary: String,
}

/// 从 remote 输出提取 PR/MR 链接（GitHub/GitLab/Gitea/Gitee 等常见路径）。
pub(crate) fn extract_pull_request_links(messages: &[String]) -> Vec<String> {
    let mut links = Vec::new();
    for message in messages {
        for token in message.split_whitespace() {
            let trimmed = token.trim_matches(|c: char| {
                matches!(
                    c,
                    '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';' | '.' | '"' | '\''
                )
            });
            if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            if lower.contains("/pull/")
                || lower.contains("/pull-request/")
                || lower.contains("/merge_requests/")
                || lower.contains("/pulls/")
            {
                if !links.iter().any(|l| l == trimmed) {
                    links.push(trimmed.to_string());
                }
            }
        }
    }
    links
}

impl GitExecutor {
    // ---- status ----

    /// `git status --porcelain=v1 -z -M` with raw bytes（P1-2：直接使用 `-z` NUL 分隔输出，
    /// 替代原非-z模式 + 模拟转换逻辑，由 `git_changes::parse_status` 单一权威解析器直接处理）。
    /// P1-1 修复（R3 审查）：注入 `GIT_OPTIONAL_LOCKS=0`，避免与测试侧 `git add` 竞争 index.lock。
    pub async fn status(&self, repo_root: &Path) -> AppResult<StatusResponse> {
        let out = self
            .run_raw_with_env(
                repo_root,
                &[
                    "status",
                    "--porcelain=v1",
                    "-z",
                    "-M",
                    "--untracked-files=all",
                    // 审计 R2-08：一次 status 同时拿 upstream/ahead/behind，
                    // 避免额外 `git rev-list --left-right --count` 子进程。
                    "--branch",
                ],
                None,
                SIMPLE_OP_TIMEOUT,
                &[("GIT_OPTIONAL_LOCKS", "0".to_string())],
            )
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git status 失败: {}",
                out.stderr.trim()
            )));
        }
        // 审计 R2-04：截断的 porcelain 绝不能当完整结果解析（会丢文件/错分类）。
        if out.stdout_truncated {
            return Err(AppError::payload_too_large(
                "git status 输出超过 32MB 上限，已截断，无法可靠解析",
            ));
        }
        let (header, body) = split_status_branch_header(&out.stdout);
        let info = parse_status_branch_header(header.as_deref());
        let mut resp = parse_status(body, repo_root).await?;
        // 3.4.15：冲突文件的二进制判定需要看 stage2/stage3（工作区可能只剩一侧且无 NUL）。
        for entry in resp.conflicted.iter_mut() {
            if !entry.binary {
                entry.binary = conflict_stages_binary(self, repo_root, &entry.path).await;
            }
        }
        resp.ahead = info.ahead;
        resp.behind = info.behind;
        resp.upstream = info.upstream;
        resp.truncated = out.stdout_truncated || out.stderr_truncated;
        Ok(resp)
    }

    /// `git status` with branch info (for merge/rebase in-progress detection).
    pub async fn status_with_branch(&self, repo_root: &Path) -> AppResult<StatusResponse> {
        let mut resp = self.status(repo_root).await?;
        // Merge/rebase in progress: check MERGE_HEAD / rebase-merge dirs.
        resp.merge_in_progress = is_merge_or_rebase_in_progress(repo_root);
        resp.rebase_in_progress = is_rebase_in_progress(repo_root);
        // Unified op-in-progress discriminator（优先级 A3.7：rebase > merge > cherry-pick > revert > bisect），
        // 委托 crates/git-repo/src/state.rs::detect_state，详见 op_in_progress 文档。
        resp.op_in_progress = self.op_in_progress(repo_root).await;
        // Current branch —— 直接读 `<gitdir>/HEAD`（纯文件 IO），不再额外 spawn
        // `git symbolic-ref`。A14 刷新预算：status_with_branch 原先固定 3 个 git
        // 子进程（status / rev-parse gitdir / symbolic-ref），实测 270ms；
        // 分支与 gitdir 都可从文件系统零成本得到。
        if let Some(branch) = read_head_branch(repo_root) {
            match branch {
                Some(name) => {
                    resp.branch = Some(name);
                    resp.detached = false;
                }
                None => resp.detached = true,
            }
        } else if let Ok(head) = self
            .run_utf8(repo_root, &["symbolic-ref", "--short", "HEAD"], false)
            .await
        {
            // 兜底（非常规 gitdir 布局）：保持原行为
            let branch = head.stdout.trim();
            if !branch.is_empty() && branch != "HEAD" {
                resp.branch = Some(branch.to_string());
                resp.detached = false;
            } else {
                resp.detached = true;
            }
        }
        resp.clean = resp.staged.is_empty()
            && resp.unstaged.is_empty()
            && resp.untracked.is_empty()
            && resp.conflicted.is_empty();
        Ok(resp)
    }

    /// Detect which Git operation is currently in progress for this repo.
    ///
    /// 委托 `crates/git-repo/src/state.rs::detect_state`,统一优先级为 spec A3.7：
    /// rebase > merge > cherry-pick > revert > bisect > normal。
    ///
    /// 旧实现优先级「rebase > revert > cherry-pick > merge」与 `detect_state` 冲突,
    /// 当 `MERGE_HEAD` + `CHERRY_PICK_HEAD` 同时存在时旧实现返回 `merge` 而 `detect_state`
    /// 返回 `Merging`,但 `MERGE_HEAD` + `REVERT_HEAD` 同时存在时旧实现返回 `revert` 而
    /// `detect_state` 返回 `Merging` —— 委托 `detect_state` 后两者一致返回 `merge`。
    ///
    /// 优先级与 `detect_state` 一致,对齐 spec A3.7。
    /// 签名返回 `Option<String>` 向后兼容 backend/src/api.rs 13 处调用点
    /// （line 1007/1454/1736/2687/2766/2789/2828/2859/2937/2960/2998/3052）。
    ///
    /// Uses `git rev-parse --git-path` so linked worktrees (where `.git` is a
    /// file pointing at the real gitdir) resolve the correct state files.
    pub async fn op_in_progress(&self, repo_root: &Path) -> Option<String> {
        // 优先纯文件 IO 解析 gitdir（`<root>/.git` 目录或 `gitdir:` 文件），
        // 避免状态热路径上再 spawn 一个 `git rev-parse`（A14 刷新预算）。
        // 非常规布局才回退到 git。
        let gitdir_buf = match worktree_gitdir(repo_root) {
            Some(p) => p,
            None => std::path::PathBuf::from(self.git_dir(repo_root).await?),
        };
        let gitdir = gitdir_buf.as_path();
        // 委托 detect_state，统一优先级为 Rebasing > Merging > CherryPicking > Reverting > Bisecting > Normal（A3.7）。
        let state = detect_state(gitdir);
        match state {
            GitRepositoryState::Merging => Some("merge".to_string()),
            GitRepositoryState::Rebasing => Some("rebase".to_string()),
            GitRepositoryState::CherryPicking => Some("cherry-pick".to_string()),
            GitRepositoryState::Reverting => Some("revert".to_string()),
            GitRepositoryState::Bisecting => Some("bisect".to_string()),
            GitRepositoryState::Normal => None,
        }
    }

    /// Resolve the real git directory (`.git` file or directory) for a repo.
    pub async fn git_dir(&self, repo_root: &Path) -> Option<String> {
        let out = self
            .run_utf8(repo_root, &["rev-parse", "--absolute-git-dir"], false)
            .await
            .ok()?;
        if out.success {
            let p = out.stdout.trim();
            if !p.is_empty() {
                return Some(p.to_string());
            }
        }
        None
    }

    // ---- branches ----

    /// 3.4.4/3.4.20: 列出本地分支（一次 `for-each-ref` 携带元信息）。
    // L4 告警清理：本地分支便捷包装（branches_all/branches_scoped 已接线，
    // 本入口暂无调用方）；分支浏览端点接线时移除。
    #[allow(dead_code)]
    pub async fn branches(&self, repo_root: &Path) -> AppResult<Vec<BranchInfo>> {
        self.branches_scoped(repo_root, "local").await
    }

    /// 3.4.20：一次 `for-each-ref` 拉取本地 + 远程分支及元信息（禁止 N+1）。
    ///
    /// 元信息（`last_commit` / `last_author` / `last_date`）与分支名同批返回，
    /// 1000 分支仍只有一次子进程；字段用 `	` 分隔，subject 理论上可能含制表符，
    /// 故 `splitn(7)` 截断，subject 不参与响应。
    pub async fn branches_all(&self, repo_root: &Path) -> AppResult<Vec<BranchInfo>> {
        let out = self
            .run_utf8(
                repo_root,
                &[
                    "for-each-ref",
                    "--format=%(refname)%09%(HEAD)%09%(upstream:short)%09%(objectname:short)%09%(authorname)%09%(committerdate:relative)%09%(subject)",
                    "refs/heads",
                    "refs/remotes",
                ],
                false,
            )
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git branch 列表失败: {}",
                stderr_detail(&out)
            )));
        }
        let mut result = Vec::new();
        for line in out.stdout.lines() {
            let mut parts = line.splitn(7, '\t');
            let full = parts.next().unwrap_or("").trim();
            if full.is_empty() || full.ends_with("/HEAD") {
                continue;
            }
            let (kind, name, remote) = if let Some(short) = full.strip_prefix("refs/heads/") {
                ("local", short.to_string(), None)
            } else if let Some(short) = full.strip_prefix("refs/remotes/") {
                let remote = short.split('/').next().map(|s| s.to_string());
                ("remote", short.to_string(), remote)
            } else {
                continue;
            };
            let current = parts.next().unwrap_or("") == "*";
            let upstream = parts.next().unwrap_or("").trim();
            let commit = parts.next().unwrap_or("").trim();
            let author = parts.next().unwrap_or("").trim();
            let date = parts.next().unwrap_or("").trim();
            let remote_field = if kind == "local" {
                if upstream.is_empty() {
                    None
                } else {
                    Some(upstream.to_string())
                }
            } else {
                remote
            };
            result.push(BranchInfo {
                name,
                current,
                remote: remote_field,
                last_commit: if commit.is_empty() {
                    None
                } else {
                    Some(commit.to_string())
                },
                last_author: if author.is_empty() {
                    None
                } else {
                    Some(author.to_string())
                },
                last_date: if date.is_empty() {
                    None
                } else {
                    Some(date.to_string())
                },
                kind: Some(kind.to_string()),
            });
        }
        // 本地在前、远程在后；组内按名称排序（UTF-8 字节序，稳定可预期）。
        result.sort_by(|a, b| {
            let ka = if a.kind.as_deref() == Some("local") {
                0
            } else {
                1
            };
            let kb = if b.kind.as_deref() == Some("local") {
                0
            } else {
                1
            };
            ka.cmp(&kb).then_with(|| a.name.cmp(&b.name))
        });
        Ok(result)
    }

    /// 3.4.4/3.4.20: list branches by scope (local | remote | all).
    pub async fn branches_scoped(
        &self,
        repo_root: &Path,
        scope: &str,
    ) -> AppResult<Vec<BranchInfo>> {
        let scope = match scope {
            "remote" | "all" => scope,
            _ => "local",
        };
        let mut all = self.branches_all(repo_root).await?;
        if scope != "all" {
            all.retain(|b| b.kind.as_deref() == Some(scope));
        }
        Ok(all)
    }

    /// 3.4.4: rename a local branch (git branch -m).
    pub async fn branch_rename(&self, repo_root: &Path, old: &str, new: &str) -> AppResult<()> {
        if old.trim().is_empty() || new.trim().is_empty() {
            return Err(AppError::bad_request("branch name must not be empty"));
        }
        for name in [old, new] {
            if name.starts_with('-')
                || name.chars().any(char::is_whitespace)
                || name.contains("..")
                || name.ends_with('/')
            {
                return Err(AppError::bad_request(format!(
                    "invalid branch name: {name}"
                )));
            }
        }
        let out = self
            .run_utf8(repo_root, &["branch", "-m", old, new], false)
            .await?;
        if !out.success {
            let stderr = stderr_detail(&out);
            if stderr.contains("not found") {
                return Err(AppError::branch_not_found(format!(
                    "branch {old} not found"
                )));
            }
            if stderr.contains("already exists") {
                return Err(AppError::bad_request(format!(
                    "branch {new} already exists"
                )));
            }
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    pub async fn current_branch(&self, repo_root: &Path) -> AppResult<String> {
        let out = self
            .run_utf8(repo_root, &["symbolic-ref", "--short", "HEAD"], false)
            .await?;
        Ok(out.stdout.trim().to_string())
    }

    // ---- raw blob read (Phase 3: file/raw) ----

    /// Read the blob at `<ref>:<path>` as raw bytes (byte-exact, binary-safe).
    ///
    /// Uses `git cat-file blob` instead of `git show`: `show` applies smudge
    /// filters and (on some configs) line-ending conversions, while `cat-file`
    /// returns the stored object bytes untouched. Combined with
    /// `-c core.autocrlf=false`, the returned bytes are identical to the
    /// committed blob.
    ///
    /// Returns `Ok(None)` when the ref or path does not resolve to a blob
    /// (caller decides the HTTP mapping, typically 404).
    pub async fn raw_blob(
        &self,
        repo_root: &Path,
        reference: &str,
        path: &str,
    ) -> AppResult<Option<Vec<u8>>> {
        let spec = format!("{reference}:{path}");
        let out = self
            .run_raw(
                repo_root,
                &["cat-file", "blob", &spec],
                None,
                Duration::from_secs(15),
            )
            .await?;
        if !out.success {
            return Ok(None);
        }
        Ok(Some(out.stdout))
    }

    // ---- staging / commit ----

    pub async fn stage_files(&self, repo_root: &Path, files: &[String]) -> AppResult<()> {
        let mut args = vec!["add", "--"];
        args.extend(files.iter().map(|s| s.as_str()));
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            // git-cmd-framework R3 修复：classify_git_error 接入写操作
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    pub async fn unstage_files(&self, repo_root: &Path, files: &[String]) -> AppResult<()> {
        let mut args = vec!["reset", "--"];
        args.extend(files.iter().map(|s| s.as_str()));
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    // L4 告警清理：基础提交便捷包装（3.4.12 提交统一走 commit_spec/CommitSpec
    // 路径，本入口暂无调用方）；简化提交端点接线时移除。
    #[allow(dead_code)]
    pub async fn commit(
        &self,
        repo_root: &Path,
        message: &str,
        description: Option<&str>,
    ) -> AppResult<()> {
        self.commit_opts(
            repo_root,
            message,
            description,
            false,
            None,
            false,
            false,
            false,
        )
        .await
    }

    /// 3.4.3: full commit options (amend / fixup / sign / signoff / skip hooks).
    // L4 告警清理：全参数提交包装，仅被同类便捷包装 commit 消费（3.4.12 提交
    // 统一走 CommitSpec 路径）；接线改写时一并移除。
    #[allow(dead_code)]
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_opts(
        &self,
        repo_root: &Path,
        message: &str,
        description: Option<&str>,
        amend: bool,
        fixup: Option<&str>,
        sign: bool,
        signoff: bool,
        no_verify: bool,
    ) -> AppResult<()> {
        let spec = CommitSpec {
            message: Some(message),
            message_file: None,
            description,
            amend,
            fixup,
            sign,
            signing_key: None,
            signoff,
            no_verify,
            author: None,
        };
        self.commit_spec(repo_root, &spec).await
    }

    // ---- discard ----

    pub async fn discard(&self, repo_root: &Path, files: &[String]) -> AppResult<()> {
        // Only unstaged tracked files: restore from HEAD.
        let mut args = vec!["restore", "--source=HEAD", "--worktree", "--"];
        args.extend(files.iter().map(|s| s.as_str()));
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    pub async fn discard_untracked(&self, repo_root: &Path, files: &[String]) -> AppResult<()> {
        for f in files {
            let path = repo_root.join(f);
            if path.is_dir() {
                tokio::fs::remove_dir_all(&path)
                    .await
                    .map_err(|e| AppError::git_error(format!("删除目录失败: {e}")))?;
            } else if path.exists() {
                tokio::fs::remove_file(&path)
                    .await
                    .map_err(|e| AppError::git_error(format!("删除文件失败: {e}")))?;
            }
        }
        Ok(())
    }

    // ---- diff ----
    // P0-4：旧 diff_unstaged / diff_staged / parse_diff 已删除，
    // 统一由 `crate::diff::DiffManager` 提供（含 ContentRevisionCache + 算法层）。

    // ---- line staging (Phase 2) ----

    /// Generate an unidiff-zero patch for the given absolute line ranges, then
    /// apply it. Direction per action:
    /// - stage:   old = index (:0:), new = worktree, `git apply --cached`.
    ///   Patch describes index→worktree so the selected worktree lines are
    ///   added to / removed from the index. Basing the old side on the current
    ///   index (not HEAD) keeps partially-staged index and worktree consistent
    ///   (P0 fix #1): added lines (side=right) become pure insertions, deleted
    ///   lines (side=left) pure deletions, so trailing context lines are never
    ///   consumed by a positional replace hunk.
    /// - unstage: old = index (:0:), new = HEAD, `git apply --cached` (no -R).
    ///   Patch describes index→HEAD: the staged lines in the range are replaced
    ///   by their HEAD content instead of reversing an add-patch (P0 fix #2),
    ///   which used to duplicate the line.
    /// - revert:  old = HEAD, new = worktree, `git apply -R` (worktree).
    pub async fn line_stage(
        &self,
        repo_root: &Path,
        path: &str,
        action: &str,
        ranges: &[crate::model::LineRange],
    ) -> AppResult<()> {
        if path.is_empty() || ranges.is_empty() {
            return Err(AppError::bad_request("缺少 path 或行范围"));
        }
        // Reject binary files: detect via git diff --numstat (binary shows "-\t-\t").
        let full_path = repo_root.join(path);
        if full_path.exists() {
            let bin_check = self
                .run_utf8(
                    repo_root,
                    &["diff", "--numstat", "--cached", "HEAD", "--", path],
                    false,
                )
                .await;
            if let Ok(o) = &bin_check {
                // numstat for binary: "-\t-\tpath"
                if o.success && o.stdout.lines().any(|l| l.starts_with("-\t-\t")) {
                    return Err(AppError::bad_request("二进制文件不支持行级操作"));
                }
            }
            // Also check worktree binary via file content
            let bytes = tokio::fs::read(&full_path).await.unwrap_or_default();
            if bytes.contains(&0u8) {
                return Err(AppError::bad_request("二进制文件不支持行级操作"));
            }
        }
        // Reject untracked files: git ls-files --error-unmatch <path> fails for untracked
        let tracked = self
            .run_utf8(repo_root, &["ls-files", "--error-unmatch", path], false)
            .await;
        if !tracked.map(|o| o.success).unwrap_or(false) {
            return Err(AppError::bad_request("未跟踪文件不支持行级操作"));
        }
        // Build the patch from the appropriate side content.
        let (patch, apply_args): (Vec<u8>, Vec<&str>) = match action {
            "stage" => {
                let patch = self
                    .build_unidiff_patch(repo_root, path, ranges, "stage")
                    .await?;
                (
                    patch,
                    vec![
                        "apply",
                        "--cached",
                        "--unidiff-zero",
                        "--whitespace=nowarn",
                        "-",
                    ],
                )
            }
            "unstage" => {
                // index → HEAD direction, applied forward (no -R): the staged
                // lines are replaced by their HEAD content rather than
                // reversed, which would duplicate the line.
                let patch = self
                    .build_unidiff_patch(repo_root, path, ranges, "unstage")
                    .await?;
                (
                    patch,
                    vec![
                        "apply",
                        "--cached",
                        "--unidiff-zero",
                        "--whitespace=nowarn",
                        "-",
                    ],
                )
            }
            "revert" => {
                // Revert needs the worktree side patch reversed against HEAD.
                let patch = self
                    .build_unidiff_patch(repo_root, path, ranges, "revert")
                    .await?;
                (
                    patch,
                    vec!["apply", "-R", "--unidiff-zero", "--whitespace=nowarn", "-"],
                )
            }
            _ => return Err(AppError::bad_request("未知的行级操作类型")),
        };
        let out = self
            .run_utf8_with_stdin(repo_root, &apply_args, &patch, false)
            .await?;
        if !out.success {
            let stderr = stderr_detail(&out);
            if ConflictDetector::detect_conflict(&stderr).is_some() {
                return Err(AppError::conflict("行级操作冲突：请先解决冲突再继续"));
            }
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    /// Build an unidiff-zero patch covering absolute line ranges.
    /// `action` is one of "stage" / "unstage" / "revert"; it selects the old
    /// and new blobs and how each range maps onto them.
    ///
    /// Range coordinates come from the diff view the frontend shows:
    /// - stage/revert operate on the unstaged diff, so from/to refer to
    ///   worktree line numbers. The `side` field on each range tells whether
    ///   the selected lines are additions (side=right, + lines) or deletions
    ///   (side=left, - lines).
    /// - unstage operates on the staged diff (HEAD vs index), where from/to
    ///   refer to index (right) / HEAD (left) line numbers.
    ///
    /// To keep partially-staged index and worktree consistent, stage emits
    /// pure insertion/deletion hunks driven by `side` instead of a positional
    /// replace hunk: a replace hunk would delete the index line at the same
    /// absolute position (which may be trailing context, not the line the user
    /// selected), corrupting the index when index and worktree differ in size.
    /// Unstage/revert keep the positional replace shape (the task scope).
    async fn build_unidiff_patch(
        &self,
        repo_root: &Path,
        path: &str,
        ranges: &[crate::model::LineRange],
        action: &str,
    ) -> AppResult<Vec<u8>> {
        // Read the old and new content depending on the action.
        // - stage:    old = index (:0:), new = worktree
        // - unstage:  old = index (:0:), new = HEAD
        // - revert:   old = HEAD, new = worktree
        let (old_content, new_content): (Vec<u8>, Vec<u8>) = match action {
            "unstage" => {
                let old = self
                    .run_utf8(repo_root, &["show", &format!(":0:{}", path)], false)
                    .await;
                let old_bytes = match old {
                    Ok(o) if o.success => o.stdout.into_bytes(),
                    _ => tokio::fs::read(repo_root.join(path))
                        .await
                        .unwrap_or_default(),
                };
                let new = self
                    .run_utf8(repo_root, &["show", &format!("HEAD:{}", path)], false)
                    .await;
                let new_bytes = match new {
                    Ok(o) if o.success => o.stdout.into_bytes(),
                    _ => old_bytes.clone(),
                };
                (old_bytes, new_bytes)
            }
            "stage" => {
                // Old side = the current index, so the patch completes the
                // partially-staged index up to the worktree state instead of
                // replaying the HEAD→worktree delta (P0 fix #1).
                let old = self
                    .run_utf8(repo_root, &["show", &format!(":0:{}", path)], false)
                    .await;
                let old_bytes = match old {
                    Ok(o) if o.success => o.stdout.into_bytes(),
                    _ => tokio::fs::read(repo_root.join(path))
                        .await
                        .unwrap_or_default(),
                };
                let new_bytes = tokio::fs::read(repo_root.join(path))
                    .await
                    .map_err(|e| AppError::not_found(format!("无法读取文件 {path}: {e}")))?;
                (old_bytes, new_bytes)
            }
            _ => {
                // revert: old = HEAD, new = worktree.
                let old = self
                    .run_utf8(repo_root, &["show", &format!("HEAD:{}", path)], false)
                    .await;
                let old_bytes = match old {
                    Ok(o) if o.success => o.stdout.into_bytes(),
                    _ => Vec::new(),
                };
                let new_bytes = tokio::fs::read(repo_root.join(path))
                    .await
                    .map_err(|e| AppError::not_found(format!("无法读取文件 {path}: {e}")))?;
                (old_bytes, new_bytes)
            }
        };

        // 审计 F2-12 ③（P1）：行级 patch 必须处理 CRLF。
        //
        // stage/revert 的 new 侧来自工作区文件，Windows 默认 `core.autocrlf=true` 时是
        // CRLF；old 侧是 index/HEAD blob（git 已按 autocrlf/.gitattributes clean 过，为 LF）。
        // 直接按 `\n` split 会让每个 `+` 行携带 `\r`，`git apply --cached` 把 `\r` 原样
        // 写进 index blob → index 与 worktree 行尾不一致 → 重复 diff / 无法 stage。
        //
        // 以 old 侧（index/HEAD blob）的行尾约定为准做归一化；两端同约定时不动
        // （`.gitattributes -text`/binary 或仓库本身存 CRLF 的场景）。
        let new_content = normalize_worktree_side_for_index(&old_content, new_content);

        let old_text = String::from_utf8_lossy(&old_content);
        let new_text = String::from_utf8_lossy(&new_content);
        let old_lines: Vec<&str> = old_text.split('\n').collect();
        let new_lines: Vec<&str> = new_text.split('\n').collect();

        // Remove trailing empty element from split (file ends with \n).
        let old_lines = if old_lines.last() == Some(&"") && old_lines.len() > 1 {
            &old_lines[..old_lines.len() - 1]
        } else {
            &old_lines[..]
        };
        let new_lines = if new_lines.last() == Some(&"") && new_lines.len() > 1 {
            &new_lines[..new_lines.len() - 1]
        } else {
            &new_lines[..]
        };

        let mut out_lines: Vec<String> = Vec::new();
        out_lines.push(format!("diff --git a/{} b/{}", path, path));
        out_lines.push(format!("--- a/{}", path));
        out_lines.push(format!("+++ b/{}", path));

        // For stage, decide per range whether the worktree lines *replace*
        // existing index lines or are pure insertions. The index line at the
        // same position is part of the replacement only when it is not retained
        // anywhere in the worktree; otherwise it is trailing context that must
        // be kept (a positional replace hunk would delete it and corrupt the
        // index when index and worktree differ in size — P0 fix #1).
        let worktree_set: std::collections::HashSet<&str> = if action == "stage" {
            new_lines.iter().copied().collect()
        } else {
            std::collections::HashSet::new()
        };
        // Sort ranges by position so that pure-insert hunks are applied in
        // ascending order against the evolving index.
        let mut ranges: Vec<&crate::model::LineRange> = ranges.iter().collect();
        ranges.sort_by_key(|r| r.from);

        for range in ranges {
            let from = range.from;
            let to = range.to;
            // Reject out-of-range or inverted ranges instead of silently
            // clamping them (P1 fix #3).
            if from == 0 || to < from {
                return Err(AppError::bad_request("非法行范围"));
            }

            // Select the `-` and `+` lines for this hunk.
            let (sel_old, sel_new): (Vec<&str>, Vec<&str>) = if action == "stage" {
                let side = range.side.as_deref().unwrap_or("right");
                if side == "left" {
                    // Deletion: pure removal of the index lines.
                    (Self::take_lines(old_lines, from, to), Vec::new())
                } else {
                    // Addition/replacement: take the worktree lines, and pair
                    // them with the index lines at the same positions only when
                    // those index lines were consumed (not present in the
                    // worktree). Retained context lines are omitted so the
                    // hunk is a pure insertion.
                    let new_sel = Self::take_lines(new_lines, from, to);
                    let old_sel: Vec<&str> = Self::take_lines(old_lines, from, to)
                        .into_iter()
                        .filter(|l| !worktree_set.contains(l))
                        .collect();
                    (old_sel, new_sel)
                }
            } else {
                // unstage (index→HEAD) / revert (HEAD→worktree): positional
                // replace hunk — old lines at from..=to replaced by the new
                // lines at from..=to.
                (
                    Self::take_lines(old_lines, from, to),
                    Self::take_lines(new_lines, from, to),
                )
            };

            let old_count = sel_old.len() as u32;
            let new_count = sel_new.len() as u32;

            // Hunk header: @@ -from,old_count +from,new_count @@
            // If old_count == 0, it's a pure insertion at `from`.
            // If new_count == 0, it's a pure deletion at `from`.
            if old_count == 0 {
                out_lines.push(format!("@@ -{from},0 +{from},{new_count} @@"));
            } else if new_count == 0 {
                out_lines.push(format!("@@ -{from},{old_count} +{from},0 @@"));
            } else {
                out_lines.push(format!("@@ -{from},{old_count} +{from},{new_count} @@"));
            }
            for line in &sel_old {
                out_lines.push(format!("-{}", line));
            }
            for line in &sel_new {
                out_lines.push(format!("+{}", line));
            }
        }
        out_lines.push(String::new());
        Ok(out_lines.join("\n").into_bytes())
    }

    /// Collect the lines of `lines` whose 1-based absolute position falls in
    /// `from..=to` (inclusive). Missing positions simply contribute nothing.
    fn take_lines<'a>(lines: &[&'a str], from: u32, to: u32) -> Vec<&'a str> {
        lines
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                let ln = (*i as u32) + 1;
                ln >= from && ln <= to
            })
            .map(|(_, l)| *l)
            .collect()
    }

    // ---- tags (Phase 2) ----

    pub async fn tags(&self, repo_root: &Path) -> AppResult<Vec<crate::model::TagInfo>> {
        let out = self
            .run_utf8(
                repo_root,
                &[
                    "for-each-ref",
                    "--format=%(refname:short)%09%(objectname:short)%09%(objecttype)%09%(upstream:short)%09%(*objectname:short)",
                    "refs/tags",
                ],
                false,
            )
            .await?;
        if !out.success {
            return Err(AppError::git_error(format!(
                "git tag 列表失败: {}",
                stderr_detail(&out)
            )));
        }
        // Determine which tags exist on the remote (origin).
        let remote_tags = self.remote_tags(repo_root).await;
        let mut tags = Vec::new();
        for line in out.stdout.lines() {
            let mut parts = line.split('\t');
            let name = parts.next().unwrap_or("").to_string();
            let object_short = parts.next().unwrap_or("").to_string();
            let objtype = parts.next().unwrap_or("").to_string();
            let _upstream = parts.next().unwrap_or("").to_string();
            let peeled = parts.next().unwrap_or("").trim().to_string();
            // annotated tag 的 objectname 是 tag 对象；展示/跳转应使用 peel 后的 commit。
            let target = if peeled.is_empty() {
                object_short
            } else {
                peeled
            };
            if name.is_empty() {
                continue;
            }
            tags.push(crate::model::TagInfo {
                name: name.clone(),
                target,
                annotated: objtype == "tag",
                pushed: remote_tags.contains(&name),
            });
        }
        Ok(tags)
    }

    async fn remote_tags(&self, repo_root: &Path) -> Vec<String> {
        // Best effort; may fail offline. Skip entirely when there is no
        // remote (otherwise every tags() call would hang on ls-remote).
        let remotes = self
            .run_utf8(repo_root, &["remote"], false)
            .await
            .map(|o| o.stdout.trim().to_string())
            .unwrap_or_default();
        if remotes.is_empty() {
            return Vec::new();
        }
        // git ls-remote origin refs/tags/* — quick-fail on offline/unreachable:
        // wrap in a short timeout so a dead remote cannot stall the tags view.
        let out = self
            .run_with_stdin(
                repo_root,
                &["ls-remote", "origin", "refs/tags/*"],
                None,
                Duration::from_secs(5),
            )
            .await;
        match out {
            Ok(o) if o.success => o
                .stdout
                .lines()
                .filter_map(|l| l.split_whitespace().nth(1))
                .map(|s| s.trim_start_matches("refs/tags/").to_string())
                .collect(),
            _ => Vec::new(),
        }
    }

    // L4 告警清理：建标签便捷包装（api.rs 已接线 tag_create_opts 全参路径），
    // 本入口暂无调用方；简化标签端点接线时移除。
    #[allow(dead_code)]
    pub async fn tag_create(
        &self,
        repo_root: &Path,
        name: &str,
        reference: Option<&str>,
    ) -> AppResult<()> {
        self.tag_create_opts(repo_root, name, reference, false, None)
            .await
    }

    /// 3.4.3: whether the repository has any active (non-.sample) hook scripts.
    fn has_git_hooks(repo_root: &Path) -> bool {
        let gitdir = worktree_gitdir(repo_root).unwrap_or_else(|| repo_root.join(".git"));
        let hooks = gitdir.join("hooks");
        let Ok(entries) = std::fs::read_dir(&hooks) else {
            return false;
        };
        entries.flatten().any(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            !name.ends_with(".sample") && e.path().is_file()
        })
    }

    /// 3.4.4: create lightweight / annotated tag.
    pub async fn tag_create_opts(
        &self,
        repo_root: &Path,
        name: &str,
        reference: Option<&str>,
        annotated: bool,
        message: Option<&str>,
    ) -> AppResult<()> {
        // git tag <name> [ref] 无 `--` 分隔符支持：name/ref 以 `-` 开头会被
        // 当作选项（审计 D10），显式拒绝。
        if name.starts_with('-') {
            return Err(AppError::bad_request("名称不能以 - 开头"));
        }
        if let Some(r) = reference {
            if r.starts_with('-') {
                return Err(AppError::bad_request("ref 不能以 - 开头"));
            }
            // 3.4.20：Tag 目标即时校验（HEAD / 分支 / commit），非法 ref 不再交给
            // git 产生难懂的 stderr（自由文本 ref 入口已由前端选择器替代）。
            let trimmed = r.trim();
            if !trimmed.is_empty() {
                let verify = self
                    .run_utf8(
                        repo_root,
                        &[
                            "rev-parse",
                            "--verify",
                            "--quiet",
                            &format!("{trimmed}^{{commit}}"),
                        ],
                        false,
                    )
                    .await?;
                if !verify.success {
                    return Err(AppError::bad_request(format!(
                        "Tag 目标不存在或不是提交: {trimmed}"
                    )));
                }
            }
        }
        let mut args = vec!["tag"];
        if annotated {
            args.push("-a");
        }
        args.push(name);
        if let Some(msg) = message {
            args.push("-m");
            args.push(msg);
        }
        if let Some(r) = reference {
            args.push(r);
        }
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            let stderr = stderr_detail(&out);
            if stderr.contains("already exists") {
                return Err(AppError::tag_exists(format!("Tag {} 已存在", name)));
            }
            if stderr.contains("is not a valid tag name")
                || stderr.contains("isn't a valid tag name")
                || stderr.contains("fatal: '\"'")
            {
                return Err(AppError::tag_invalid(format!("Tag 名称不合法: {name}")));
            }
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    pub async fn tag_delete(&self, repo_root: &Path, name: &str) -> AppResult<()> {
        // git tag -d 无 `--` 分隔符支持：`-` 前缀 name 会被当作选项（审计 D10）。
        if name.starts_with('-') {
            return Err(AppError::bad_request("名称不能以 - 开头"));
        }
        let out = self
            .run_utf8(repo_root, &["tag", "-d", name], false)
            .await?;
        if !out.success {
            let stderr = stderr_detail(&out);
            if stderr.contains("not found") || stderr.contains("not exist") {
                return Err(AppError::not_found(format!("Tag {} 不存在", name)));
            }
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    pub async fn tag_push(&self, repo_root: &Path, name: &str) -> AppResult<()> {
        // git push origin <name> 无 `--` 分隔符支持：`-` 前缀 name 会被当作选项（审计 D10）。
        if name.starts_with('-') {
            return Err(AppError::bad_request("名称不能以 - 开头"));
        }
        let out = self
            .run_utf8(repo_root, &["push", "origin", name], true)
            .await?;
        if !out.success {
            let stderr = stderr_detail(&out);
            if stderr.contains("already exists")
                || stderr.contains("rejected")
                || stderr.contains("fetch first")
                || stderr.contains("non-fast-forward")
            {
                return Err(AppError::conflict(format!(
                    "远程已存在同名 Tag {name}，推送被拒绝"
                )));
            }
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    // ---- graph (Phase 2) ----

    pub async fn graph(
        &self,
        repo_root: &Path,
        page: u32,
        per_page: u32,
    ) -> AppResult<crate::model::GraphResponse> {
        let skip = (page.saturating_sub(1)) * per_page;
        let fetch = per_page + 1; // fetch one extra to detect has_more
        let args = [
            "log",
            "--branches",
            "--tags",
            "HEAD",
            "--date-order",
            "--pretty=format:%H%x09%P%x09%an%x09%ar%x09%s",
            "--skip",
            &skip.to_string(),
            "--max-count",
            &fetch.to_string(),
        ];
        let out = self.run_utf8(repo_root, &args, true).await?; // complex (120s)
        if !out.success {
            return Err(AppError::git_error(format!(
                "git log --graph 失败: {}",
                stderr_detail(&out)
            )));
        }
        // Current HEAD hash for highlighting.
        let head_hash = self
            .run_utf8(repo_root, &["rev-parse", "HEAD"], false)
            .await
            .map(|o| o.stdout.trim().to_string())
            .unwrap_or_default();

        let mut nodes = Vec::new();
        let mut has_more = false;
        for (idx, line) in out.stdout.lines().enumerate() {
            // Strip the graph prefix: find the first occurrence of a commit
            // marker followed by the record. The record starts after the last
            // graph-prefix column. Simplest robust approach: take substring
            // after the first `* ` node marker on the line.
            let rec = strip_graph_prefix(line);
            let rec = rec.trim();
            if rec.is_empty() {
                continue;
            }
            let mut parts = rec.split('\t');
            let hash = parts.next().unwrap_or("").to_string();
            let parents = parts.next().unwrap_or("").to_string();
            let author = parts.next().unwrap_or("").to_string();
            let relative = parts.next().unwrap_or("").to_string();
            let message = parts.next().unwrap_or("").to_string();
            if hash.is_empty() {
                continue;
            }
            if idx as u32 >= per_page {
                has_more = true;
                break;
            }
            let parent_list: Vec<String> = if parents.is_empty() {
                Vec::new()
            } else {
                parents.split_whitespace().map(|s| s.to_string()).collect()
            };
            nodes.push(crate::model::GraphNode {
                short_hash: hash.chars().take(7).collect(),
                hash: hash.clone(),
                parents: parent_list,
                author,
                relative_date: relative,
                message,
                is_current: hash == head_hash,
            });
        }
        Ok(crate::model::GraphResponse {
            nodes,
            has_more,
            cursor: if has_more {
                Some((page + 1).to_string())
            } else {
                None
            },
        })
    }

    // ---- blame (Phase 2) ----

    pub async fn blame(
        &self,
        repo_root: &Path,
        path: &str,
        from: Option<u32>,
        to: Option<u32>,
    ) -> AppResult<Vec<crate::model::BlameLine>> {
        // Reject binary files: git blame succeeds on binary files but the
        // output is meaningless, so detect NUL bytes in the file content.
        let full_path = repo_root.join(path);
        if full_path.exists() {
            let bytes = tokio::fs::read(&full_path).await.unwrap_or_default();
            if bytes.contains(&0u8) {
                return Err(AppError::bad_request("二进制文件无法 Blame"));
            }
        }
        let range_str: Option<String> = match (from, to) {
            (Some(f), Some(t)) => Some(format!("{f},{t}")),
            _ => None,
        };
        let mut args: Vec<&str> = vec!["blame", "--line-porcelain"];
        if let Some(r) = range_str.as_deref() {
            args.push("-L");
            args.push(r);
        }
        args.push("--");
        args.push(path);
        let out = self.run_utf8(repo_root, &args, true).await?;
        if !out.success {
            let stderr = stderr_detail(&out);
            if stderr.contains("does not exist") || stderr.contains("No such") {
                return Err(AppError::not_found(format!("文件不存在: {path}")));
            }
            if stderr.contains("binary") || stderr.contains("Binary") {
                return Err(AppError::bad_request("二进制文件无法 Blame"));
            }
            // `-L from,to` 的 to 超过文件末尾时 git 报
            // "fatal: file X has only N lines"，属于范围越界而非服务端错误：
            // 返回空数组（前端据此把 hasMore 置 false，避免分页死循环）。
            if stderr.contains("has only") && stderr.contains("line") {
                return Ok(Vec::new());
            }
            // 审计 G-08：读路径统一走 classify_git_error（信号终止/Auth/DiskFull 等不再笼统 500）
            return Err(classify_git_error(&out));
        }
        parse_blame(&out.stdout)
    }

    // ---- conflict resolution (Phase 2) ----

    /// Read the three conflict versions via git show :1:/:2:/:3:.
    /// Returns (base, ours, theirs) — the caller swaps for rebase orientation.
    pub async fn conflict_versions(
        &self,
        repo_root: &Path,
        path: &str,
    ) -> AppResult<crate::model::ConflictContent> {
        let kind = self.conflict_kind_async(repo_root, path).await;
        let base = self.read_stage(repo_root, 1, path).await?;
        let ours = self.read_stage(repo_root, 2, path).await?;
        let theirs = self.read_stage(repo_root, 3, path).await?;
        // Binary detection via NUL sniff.
        let binary = base
            .as_ref()
            .map(|s| s.as_bytes().contains(&0))
            .unwrap_or(false)
            || ours
                .as_ref()
                .map(|s| s.as_bytes().contains(&0))
                .unwrap_or(false)
            || theirs
                .as_ref()
                .map(|s| s.as_bytes().contains(&0))
                .unwrap_or(false);
        // Compute line-level three-way alignment blocks for non-binary conflicts.
        let blocks = if !binary {
            let b = base.as_deref().unwrap_or("");
            let o = ours.as_deref().unwrap_or("");
            let t = theirs.as_deref().unwrap_or("");
            Some(diff3_blocks(b, o, t))
        } else {
            None
        };
        // 3.4.15：中栏初值 = 工作区当前文件（含冲突标记；二进制不读）。
        let merged = if binary {
            None
        } else {
            tokio::fs::read(repo_root.join(path))
                .await
                .ok()
                .map(|bytes| String::from_utf8_lossy(&bytes).to_string())
        };
        Ok(crate::model::ConflictContent {
            path: path.to_string(),
            kind,
            base,
            ours,
            theirs,
            binary,
            blocks,
            merged,
        })
    }

    /// Async conflict kind detection using `git ls-files -u`.
    async fn conflict_kind_async(&self, repo_root: &Path, path: &str) -> String {
        let out = self
            .run_utf8(repo_root, &["ls-files", "-u", "--", path], false)
            .await;
        let mut stages = std::collections::HashSet::new();
        if let Ok(o) = out {
            for line in o.stdout.lines() {
                // Format: "<mode> <object> <stage>\t<path>"
                if let Some(tab_idx) = line.find('\t') {
                    let meta = &line[..tab_idx];
                    if let Some(stage) = meta.split_whitespace().nth(2) {
                        if let Ok(s) = stage.parse::<u8>() {
                            stages.insert(s);
                        }
                    }
                }
            }
        }
        match (
            stages.contains(&1),
            stages.contains(&2),
            stages.contains(&3),
        ) {
            (true, true, true) => "UU".to_string(),    // both modified
            (true, false, true) => "DU".to_string(),   // deleted by us: base+theirs, no ours
            (true, true, false) => "UD".to_string(),   // deleted by them: base+ours, no theirs
            (true, false, false) => "DD".to_string(),  // both deleted: base only
            (false, true, true) => "AA".to_string(),   // both added: ours+theirs, no base
            (false, false, false) => "AA".to_string(), // fallback: treat as both added
            _ => "UU".to_string(),
        }
    }

    async fn read_stage(
        &self,
        repo_root: &Path,
        stage: u8,
        path: &str,
    ) -> AppResult<Option<String>> {
        let out = self
            .run_utf8(repo_root, &["show", &format!(":{}:{}", stage, path)], false)
            .await?;
        if out.success {
            Ok(Some(out.stdout))
        } else {
            // Stage missing (e.g. DU: no ours stage) — treat as empty/None.
            Ok(None)
        }
    }

    pub async fn conflict_resolve(
        &self,
        repo_root: &Path,
        path: &str,
        content: &str,
    ) -> AppResult<()> {
        // D-3 修复（第二层防护）：写入前复核该 path 仍有 unmerged stage。
        // 重复 resolve / 对非冲突文件 resolve 时 `git ls-files -u` 为空，
        // 修复前会写入空内容把用户的文件清空（实测 0 字节）。
        self.ensure_unmerged_stage(repo_root, path).await?;
        // Write the resolved content to the worktree file, then git add.
        let full = repo_root.join(path);
        if let Some(parent) = full.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| AppError::git_error(format!("创建目录失败: {e}")))?;
        }
        tokio::fs::write(&full, content.as_bytes())
            .await
            .map_err(|e| AppError::git_error(format!("写入解决结果失败: {e}")))?;
        let out = self
            .run_utf8(repo_root, &["add", "--", path], false)
            .await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    /// D-4 修复：以「接受删除」方式解决冲突。
    ///
    /// 修复前 UD 场景选 theirs（对方删除了文件）会写入 0 字节文件并 `git add`，
    /// 留下错误的空文件。正确语义是删除工作区文件并清除索引项。
    pub async fn conflict_resolve_delete(&self, repo_root: &Path, path: &str) -> AppResult<()> {
        self.ensure_unmerged_stage(repo_root, path).await?;
        let full = repo_root.join(path);
        if full.exists() {
            let _ = tokio::fs::remove_file(&full).await;
        }
        let out = self
            .run_utf8(repo_root, &["rm", "--cached", "--force", "--", path], false)
            .await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    /// 复核 path 仍有 unmerged stage（D-3 防护）。
    async fn ensure_unmerged_stage(&self, repo_root: &Path, path: &str) -> AppResult<()> {
        let out = self
            .run_utf8(repo_root, &["ls-files", "-u", "--", path], false)
            .await?;
        if out.stdout.trim().is_empty() {
            return Err(AppError::conflict(
                "该文件当前没有未解决的冲突（可能已解决），拒绝重复解决以避免破坏文件",
            ));
        }
        Ok(())
    }

    pub async fn rebase_abort(&self, repo_root: &Path) -> AppResult<()> {
        let out = self
            .run_utf8(repo_root, &["rebase", "--abort"], false)
            .await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    pub async fn rebase_continue(&self, repo_root: &Path) -> AppResult<()> {
        // Inject `-c core.editor=true -c sequence.editor=true` so that rebase
        // steps needing an editor (reword/squash during continue) are skipped
        // instead of hanging until timeout. `git rebase --abort` never opens an
        // editor, so rebase_abort needs no such injection.
        let out = self
            .run_utf8(
                repo_root,
                &[
                    "-c",
                    "core.editor=true",
                    "-c",
                    "sequence.editor=true",
                    "rebase",
                    "--continue",
                ],
                false,
            )
            .await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    // ---- branch delete (Phase 2) ----

    pub async fn branch_delete(&self, repo_root: &Path, name: &str) -> AppResult<()> {
        // `-` 前缀 name 会被 git 当作选项（审计 D10）；显式拒绝。
        if name.starts_with('-') {
            return Err(AppError::bad_request("分支名不能以 - 开头"));
        }
        // Pre-check: cannot delete current branch.
        let current = self.current_branch(repo_root).await.unwrap_or_default();
        if current == name {
            return Err(AppError::branch_in_use("不能删除当前分支"));
        }
        // Check merged state relative to the current branch.
        let merged = self
            .run_utf8(
                repo_root,
                &["branch", "--merged", &current, "--format=%(refname:short)"],
                false,
            )
            .await;
        let is_merged = merged
            .map(|o| o.stdout.lines().any(|l| l.trim() == name))
            .unwrap_or(false);
        if is_merged {
            // Safe delete.
            let out = self
                .run_utf8(repo_root, &["branch", "-d", name], false)
                .await?;
            if !out.success {
                return Err(classify_git_error(&out));
            }
            return Ok(());
        }
        // Unmerged: return the unmerged commit list and require force flag.
        let commits = self
            .run_utf8(
                repo_root,
                &["log", &format!("{current}..{name}"), "--oneline"],
                false,
            )
            .await
            .map(|o| o.stdout.lines().map(|l| l.to_string()).collect::<Vec<_>>())
            .unwrap_or_default();
        Err(AppError::branch_unmerged(format!(
            "分支 {name} 未合并，包含 {} 个未合并提交，强制删除需确认",
            commits.len()
        )))
    }

    pub async fn branch_delete_force(&self, repo_root: &Path, name: &str) -> AppResult<()> {
        // `-` 前缀 name 会被 git 当作选项（审计 D10）；显式拒绝。
        if name.starts_with('-') {
            return Err(AppError::bad_request("分支名不能以 - 开头"));
        }
        let current = self.current_branch(repo_root).await.unwrap_or_default();
        if current == name {
            return Err(AppError::branch_in_use("不能删除当前分支"));
        }
        let out = self
            .run_utf8(repo_root, &["branch", "-D", name], false)
            .await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    // ---- stash show (Phase 2) ----

    pub async fn stash_show(
        &self,
        repo_root: &Path,
        id: u32,
    ) -> AppResult<crate::model::StashShowEntry> {
        let stash_ref = format!("stash@{{{}}}", id);
        // `-p --stat`：--stat 输出 "path | N ++--" 行供 files 解析；-p 输出 diff 正文。
        let out = self
            .run_utf8(
                repo_root,
                &["stash", "show", "-p", "--stat", &stash_ref],
                false,
            )
            .await?;
        if !out.success {
            let stderr = stderr_detail(&out);
            // stash@{N} 不存在（越界）时返回 not_found 而非 500 GIT_ERROR。
            // git 在仓库无 stash / 请求越界时输出：
            //   "fatal: log for 'stash' only has N entries"
            // 或（stash 为空时）
            //   "stash@{N} is not a valid reference"
            if stderr.contains("log for 'stash' only has")
                || (stderr.contains("stash@{") && stderr.contains("is not a valid reference"))
            {
                return Err(AppError::not_found(format!(
                    "stash@{id} 不存在（可能已被删除）"
                )));
            }
            return Err(AppError::git_error(format!(
                "git stash show 失败: {stderr}"
            )));
        }
        // Parse stat lines (" path | N ++--" or "path | N +") and diff body.
        let diff = out.stdout.clone();
        let mut files = Vec::new();
        for line in out.stdout.lines() {
            // stat lines look like: " src/foo.rs | 12 +++++-----"
            if let Some(pipe_idx) = line.rfind('|') {
                let path = line[..pipe_idx].trim().to_string();
                if path.is_empty() || path.starts_with("stash@") {
                    continue;
                }
                // Count +/- chars in the tail.
                let tail = &line[pipe_idx + 1..];
                let additions = tail.chars().filter(|c| *c == '+').count() as u32;
                let deletions = tail.chars().filter(|c| *c == '-').count() as u32;
                if additions == 0 && deletions == 0 && !tail.contains("Bin") {
                    continue;
                }
                files.push(crate::model::StashFileEntry {
                    status: "M".to_string(),
                    path,
                    additions,
                    deletions,
                });
            }
        }
        Ok(crate::model::StashShowEntry { id, files, diff })
    }

    // ---- log ----

    pub async fn log(
        &self,
        repo_root: &Path,
        page: u32,
        per_page: u32,
    ) -> AppResult<Vec<CommitEntry>> {
        // 3.4.2 git4idea-cmd-framework（D6 流式改造）：
        // 改用 spawn_log_stream + parse_log_stream 流式读取，避免大仓库一次性 read_to_string
        // 阻塞 reactor（vcslog-framework D15 P0 风险）。既有 CommitEntry 结构向后兼容。
        use futures::StreamExt;
        let lines = crate::git_cmd_adapter::spawn_log_stream(repo_root, page, per_page).await?;
        let mut stream = crate::git_cmd_adapter::parse_log_stream(lines);
        let mut commits = Vec::new();
        while let Some(entry) = stream.next().await {
            let entry = entry.map_err(AppError::git_error)?;
            commits.push(CommitEntry {
                hash: entry.hash.clone(),
                short_hash: entry.short_hash,
                parents: entry.parents,
                author: entry.author,
                date: entry.date,
                relative_date: entry.relative_date,
                message: entry.message,
            });
        }
        Ok(commits)
    }

    // ---- remotes ----

    pub async fn remotes(&self, repo_root: &Path) -> AppResult<Vec<RemoteInfo>> {
        // D-6 修复（R2 跨 change 对接）：改用 `git_remote::parse_remotes` 解析，
        // 复用 crate 的 `sanitize_url` 脱敏逻辑（D10：原始 URL 不通过任何 API 暴露）。
        // 旧实现直接 `split_whitespace` 解析 `git remote -v` 输出，未调用 `sanitize_url`，
        // `.git/config` 含 `https://user:token@host` 时活跃路由 `/repos/:id/remotes`
        // 原样返回 `RemoteInfo{url}` 泄漏凭证。新实现经 `parse_remotes` → `GitRemote::new`
        // → `sanitize_url` 脱敏后再转换为 `RemoteInfo`（字段名向后兼容）。
        let out = self.run_utf8(repo_root, &["remote", "-v"], false).await?;
        let git_remotes = git_remote::parse_remotes(&out.stdout);
        // 转换为 RemoteInfo（向后兼容字段名：RemoteInfo.url ← GitRemote.fetch_url）
        Ok(git_remotes
            .into_iter()
            .map(|gr| RemoteInfo {
                name: gr.name,
                url: gr.fetch_url.unwrap_or_default(), // 已脱敏
            })
            .collect())
    }

    // ---- stash ----

    pub async fn stash_list(&self, repo_root: &Path) -> AppResult<Vec<StashEntry>> {
        let out = self
            .run_utf8(
                repo_root,
                &["stash", "list", "--pretty=format:%gd%x09%H%x09%at%x09%s"],
                false,
            )
            .await?;
        let mut stashes = Vec::new();
        for line in out.stdout.lines().filter(|l| !l.trim().is_empty()) {
            // Format like: stash@{0}  2 hours ago  message
            let first_tab = line.find('\t').unwrap_or(line.len());
            let id_text = &line[..first_tab]; // stash@{0}
                                              // Strip the leading tab so splitn's first element is the relative
                                              // time (previously the leading '\t' produced an empty first part,
                                              // leaving `message` empty and `date` holding the relative time).
            let rest = line[first_tab..].trim_start_matches('\t');
            let mut rest_parts = rest.splitn(4, '\t');
            let commit_hash = rest_parts.next().unwrap_or("").trim().to_string();
            let timestamp = rest_parts
                .next()
                .unwrap_or("")
                .trim()
                .parse::<i64>()
                .unwrap_or(0);
            let relative = if timestamp > 0 {
                relative_time(timestamp)
            } else {
                String::new()
            };
            let message = rest_parts.next().unwrap_or("").trim().to_string();
            let num = id_text
                .trim_start_matches("stash@{")
                .trim_end_matches('}')
                .parse::<u32>()
                .unwrap_or(0);
            // "WIP on <branch>:" / "On <branch>:" -> branch name
            let branch = message
                .strip_prefix("WIP on ")
                .or_else(|| message.strip_prefix("On "))
                .and_then(|s| s.split(':').next())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            stashes.push(StashEntry {
                id: num,
                message,
                date: Some(relative),
                commit_hash: (!commit_hash.is_empty()).then_some(commit_hash),
                branch,
            });
        }
        Ok(stashes)
    }

    pub async fn stash_push(
        &self,
        repo_root: &Path,
        message: Option<&str>,
        include_untracked: bool,
    ) -> AppResult<()> {
        self.stash_push_opts(repo_root, message, include_untracked, false)
            .await
    }

    /// 3.4.8: stash push with optional --keep-index.
    pub async fn stash_push_opts(
        &self,
        repo_root: &Path,
        message: Option<&str>,
        include_untracked: bool,
        keep_index: bool,
    ) -> AppResult<()> {
        let mut args = vec!["stash", "push"];
        if include_untracked {
            args.push("-u");
        }
        if keep_index {
            args.push("--keep-index");
        }
        if let Some(msg) = message {
            args.push("-m");
            args.push(msg);
        }
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            // "No local changes to save" is not an error.
            if !out.stderr.contains("No local changes to save") {
                return Err(classify_git_error(&out));
            }
        }
        Ok(())
    }

    /// 3.4.8: drop all stash entries (git stash clear).
    pub async fn stash_clear(&self, repo_root: &Path) -> AppResult<()> {
        let out = self.run_utf8(repo_root, &["stash", "clear"], false).await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    pub async fn stash_pop(&self, repo_root: &Path) -> AppResult<()> {
        let out = self
            .run_utf8(repo_root, &["stash", "pop", "--index"], false)
            .await?;
        if !out.success && !out.stderr.contains("No stash entries found") {
            let stderr = stderr_detail(&out);
            if ConflictDetector::detect_conflict(&stderr).is_some() {
                return Err(AppError::conflict(
                    "Stash pop 冲突：stash 已保留，请解决冲突文件后重试",
                ));
            }
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    pub async fn stash_apply(&self, repo_root: &Path, id: u32, drop: bool) -> AppResult<()> {
        let stash_ref = format!("stash@{{{}}}", id);
        let mut args = vec!["stash"];
        if drop {
            args.push("pop");
        } else {
            args.push("apply");
        }
        args.push("--index");
        args.push(&stash_ref);
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            let stderr = stderr_detail(&out);
            // stash apply/pop 与工作区变更冲突时 git 在 stderr 输出 CONFLICT 信号；
            // 按审计要求返回 409 CONFLICT 而非 500 GIT_ERROR。
            if ConflictDetector::detect_conflict(&stderr).is_some() {
                return Err(AppError::conflict(
                    "Stash 应用冲突：stash 已保留，请解决冲突文件后重试",
                ));
            }
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    pub async fn stash_drop(&self, repo_root: &Path, id: u32) -> AppResult<()> {
        let stash_ref = format!("stash@{{{}}}", id);
        let out = self
            .run_utf8(repo_root, &["stash", "drop", &stash_ref], false)
            .await?;
        if !out.success {
            let stderr = stderr_detail(&out);
            // stash@{N} 不存在（越界）时返回 not_found 而非 500 GIT_ERROR。
            // git 在仓库有 stash 但请求越界时输出 "fatal: log for 'stash' only has N entries"。
            if stderr.contains("log for 'stash' only has")
                || (stderr.contains("stash@{") && stderr.contains("is not a valid reference"))
            {
                return Err(AppError::not_found(format!(
                    "stash@{id} 不存在（可能已被删除）"
                )));
            }
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    // ---- checkout ----

    pub async fn checkout(&self, repo_root: &Path, branch: &str, force: bool) -> AppResult<()> {
        let mut args = vec!["checkout"];
        if force {
            args.push("--force");
        }
        args.push(branch);
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    /// 3.4.20：创建分支，支持显式 upstream 跟踪。
    ///
    /// `track=Some(true)` → `--track`（仅接受远程分支起点，避免 `autoSetupMerge`
    /// 配置差异让「从远程创建」时有时无 upstream）；`Some(false)` → `--no-track`。
    pub async fn create_branch(
        &self,
        repo_root: &Path,
        name: &str,
        start: Option<&str>,
        checkout: bool,
        track: Option<bool>,
    ) -> AppResult<()> {
        if track == Some(true) {
            let start = start.ok_or_else(|| {
                AppError::bad_request("--track 需要指定远程分支起点（如 origin/main）")
            })?;
            let verify = self
                .run_utf8(
                    repo_root,
                    &[
                        "rev-parse",
                        "--verify",
                        "--quiet",
                        &format!("refs/remotes/{}", start.trim_start_matches("refs/remotes/")),
                    ],
                    false,
                )
                .await?;
            if !verify.success {
                return Err(AppError::bad_request(format!(
                    "远程分支不存在，无法建立跟踪: {start}"
                )));
            }
        }
        let track_flag = match track {
            Some(true) => Some("--track"),
            Some(false) if start.is_some() => Some("--no-track"),
            _ => None,
        };
        if checkout {
            // `git checkout -b <name> [--track] [start]` creates and switches in one step.
            let mut args = vec!["checkout", "-b", name];
            if let Some(flag) = track_flag {
                args.push(flag);
            }
            if let Some(s) = start {
                args.push(s);
            }
            let out = self.run_utf8(repo_root, &args, false).await?;
            if !out.success {
                return Err(classify_git_error(&out));
            }
        } else {
            // `git branch [--track] <name> [start]` creates without switching.
            let mut args = vec!["branch"];
            if let Some(flag) = track_flag {
                args.push(flag);
            }
            args.push(name);
            if let Some(s) = start {
                args.push(s);
            }
            let out = self.run_utf8(repo_root, &args, false).await?;
            if !out.success {
                return Err(classify_git_error(&out));
            }
        }
        Ok(())
    }

    // ---- fetch/pull/push ----

    /// 构造多账户鉴权环境变量（注入 askpass 子进程，使其按 remote 绑定解析账号）。
    fn remote_auth_envs(project_path: &str, remote: &str) -> Vec<(&'static str, String)> {
        vec![
            ("HEIMDALL_ASKPASS_PROJECT", project_path.to_string()),
            ("HEIMDALL_ASKPASS_REMOTE", remote.to_string()),
        ]
    }

    /// 多账户鉴权版 fetch_opts：注入 remote 绑定环境变量。
    pub async fn fetch_opts_with_auth(
        &self,
        repo_root: &Path,
        opts: &FetchOptions,
        project_path: &str,
    ) -> AppResult<Vec<FetchRefUpdate>> {
        let mut args: Vec<String> = vec!["fetch".to_string(), "--porcelain".to_string()];
        if opts.all {
            args.push("--all".to_string());
        }
        if opts.prune {
            args.push("--prune".to_string());
        }
        if let Some(r) = opts.refspec.as_deref().filter(|s| !s.trim().is_empty()) {
            if r.starts_with('-') {
                return Err(AppError::bad_request("refspec 不能以 - 开头"));
            }
            args.push(r.to_string());
        } else if !opts.all {
            args.push(opts.remote.clone().unwrap_or_else(|| "origin".to_string()));
        }
        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let remote_name = opts.remote.as_deref().unwrap_or("origin");
        let envs = Self::remote_auth_envs(project_path, remote_name);
        let out = self
            .run_utf8_with_budget_env(repo_root, &refs, GitCommandBudget::Network, &envs)
            .await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        Self::parse_fetch_porcelain(&out.stdout, opts.remote.as_deref(), opts.all)
    }

    /// 多账户鉴权版 push：注入 remote 绑定环境变量。
    pub async fn push_with_auth(
        &self,
        repo_root: &Path,
        remote: &str,
        branch: &str,
        force_with_lease: bool,
        project_path: &str,
    ) -> AppResult<PushOutcome> {
        let mut args = vec!["push", "--porcelain"];
        if force_with_lease {
            args.push("--force-with-lease");
        }
        args.push(remote);
        args.push(branch);
        let has_upstream = self
            .run_utf8(
                repo_root,
                &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
                false,
            )
            .await
            .map(|o| o.success && !o.stdout.trim().is_empty())
            .unwrap_or(false);
        if !has_upstream {
            args.push("--set-upstream");
        }
        let envs = Self::remote_auth_envs(project_path, remote);
        let timeout = GitCommandBudget::Network
            .timeout()
            .unwrap_or(Duration::from_secs(300));
        let out = self.run_with_env(repo_root, &args, timeout, &envs).await?;
        // D-20261216-02 遗留项（blocked-harness 夹具瘦身）暴露的真实缺陷：
        // push_with_auth 自 f287f62 引入起错误分支只走 classify_git_error，非快进
        // 推送被笼统归为 GIT_ERROR 500（A19 期望 409 PUSH_REJECTED）。此处镜像
        // 同文件 push() 的拒绝分类条件，保持两条 push 路径分类语义一致（同类模式）。
        let mut outcome = Self::parse_push_porcelain(&out.stdout, &out.stderr);
        // L6（遗留交付审查 MINOR-4）：镜像 push() 成功路径的 PR/MR 链接提取
        // （remote: 消息 → pull_request_links）——push_with_auth 自引入起漏接
        // 此步，API push 响应的 pull_request_links 恒空（同类分叉）。
        outcome.pull_request_links = extract_pull_request_links(&outcome.remote_messages);
        if !out.success {
            let stderr = stderr_detail(&out);
            if outcome.rejected
                || stderr.contains("non-fast-forward")
                || stderr.contains("rejected")
                || out.stdout.contains("rejected")
            {
                return Err(AppError::push_rejected(
                    "推送被拒绝，远程有新提交，请先 pull 或使用 force-with-lease",
                ));
            }
            // git-cmd-framework P0 修复（D1/D5）：错误分类接线（替代笼统 git_error）
            return Err(classify_git_error(&out));
        }
        Ok(outcome)
    }

    /// 多账户鉴权版 pull：注入 remote 绑定环境变量。
    pub async fn pull_with_auth(
        &self,
        repo_root: &Path,
        remote: &str,
        branch: &str,
        strategy: Option<&str>,
        project_path: &str,
    ) -> AppResult<()> {
        let mut args = vec!["pull"];
        match strategy.unwrap_or("") {
            "rebase" => args.push("--rebase"),
            "ff_only" => args.push("--ff-only"),
            _ => args.push("--no-rebase"),
        }
        args.push(remote);
        args.push(branch);
        let envs = Self::remote_auth_envs(project_path, remote);
        let out = self
            .run_utf8_with_budget_env(repo_root, &args, GitCommandBudget::Network, &envs)
            .await?;
        if !out.success {
            let stderr = stderr_detail(&out);
            let combined = format!("{} {}", stderr, out.stdout.trim());
            let merge_in_progress = repo_root.join(".git").join("MERGE_HEAD").exists();
            if merge_in_progress || ConflictDetector::detect_conflict(&combined).is_some() {
                return Err(AppError::conflict("Pull 产生冲突：请解决冲突文件后继续"));
            }
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    // L4 告警清理：单远端 fetch 入口暂无调用方（离线优先，无远程同步端点）；
    // 远程同步端点接线时移除。
    #[allow(dead_code)]
    pub async fn fetch(&self, repo_root: &Path, remote: &str) -> AppResult<()> {
        // git-cmd-framework R2 修复（D2/G7）：fetch 用 Network 档 300s（替代 complex=true 120s）
        let out = self
            .run_utf8_with_budget(repo_root, &["fetch", remote], GitCommandBudget::Network)
            .await?;
        if !out.success {
            // git-cmd-framework P0 修复（D1/D5）：错误分类接线——
            // classify_git_error 统一分类 signal_terminated/disk_full/repo_corrupt/
            // network_reset/permission_denied/authentication_failed，替代笼统 git_error。
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    /// 解析当前分支上游对应的 remote 名（M-3，D-20261216-04）。
    ///
    /// `git rev-parse --abbrev-ref --symbolic-full-name @{u}` 输出 `<remote>/<branch>`，
    /// 前半即 remote 名；无上游（或 detached HEAD）时返回 None。
    /// 兜底再查 `git config branch.<name>.remote`（checkout 分支未推过时 @{u} 不可用）。
    async fn upstream_remote_name(&self, repo_root: &Path) -> Option<String> {
        let upstream = self
            .run_utf8(
                repo_root,
                &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
                false,
            )
            .await
            .ok()?;
        let text = upstream.stdout.trim();
        if !upstream.success || text.is_empty() {
            // 兜底：读当前分支的 branch.<name>.remote 配置
            let branch = self
                .run_utf8(repo_root, &["symbolic-ref", "--short", "HEAD"], false)
                .await
                .ok()?;
            if !branch.success {
                return None;
            }
            let name = branch.stdout.trim();
            if name.is_empty() {
                return None;
            }
            let cfg = self
                .run_utf8(
                    repo_root,
                    &["config", "--get", &format!("branch.{name}.remote")],
                    false,
                )
                .await
                .ok()?;
            let remote = cfg.stdout.trim();
            if cfg.success && !remote.is_empty() {
                return Some(remote.to_string());
            }
            return None;
        }
        upstream_remote_from_abbrev(text)
    }

    /// 3.4.5: pull using the current branch upstream (no remote/branch args).
    ///
    /// M-3（D-20261216-04）：注入 remote 绑定环境变量。UI pull 主路径恒传
    /// branch='HEAD' 走本方法，此前无 envs 导致 remote 级鉴权退化为 host 级
    /// 偏好；现从 upstream 解析实际 remote 名，与 fetch_opts_with_auth /
    /// push_with_auth / pull_with_auth 的注入方式对齐。
    pub async fn pull_default(
        &self,
        repo_root: &Path,
        strategy: Option<&str>,
        project_path: &str,
    ) -> AppResult<()> {
        let mut args = vec!["pull"];
        match strategy.unwrap_or("") {
            "rebase" => args.push("--rebase"),
            "ff_only" => args.push("--ff-only"),
            _ => args.push("--no-rebase"),
        }
        let remote_name = self
            .upstream_remote_name(repo_root)
            .await
            .unwrap_or_else(|| "origin".to_string());
        let envs = Self::remote_auth_envs(project_path, &remote_name);
        let out = self
            .run_utf8_with_budget_env(repo_root, &args, GitCommandBudget::Network, &envs)
            .await?;
        if !out.success {
            let stderr = stderr_detail(&out);
            let combined = format!("{} {}", stderr, out.stdout.trim());
            let gitdir = worktree_gitdir(repo_root).unwrap_or_else(|| repo_root.join(".git"));
            if gitdir.join("MERGE_HEAD").exists()
                || ConflictDetector::detect_conflict(&combined).is_some()
            {
                return Err(AppError::conflict("Pull 产生冲突：请解决冲突文件后继续"));
            }
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    // L4 告警清理：远程同步（pull）入口暂无调用方（离线优先，无远程同步
    // 端点）；远程同步端点接线时移除。
    #[allow(dead_code)]
    pub async fn pull(
        &self,
        repo_root: &Path,
        remote: &str,
        branch: &str,
        strategy: Option<&str>,
    ) -> AppResult<()> {
        let mut args = vec!["pull"];
        match strategy.unwrap_or("") {
            "rebase" => args.push("--rebase"),
            "ff_only" => args.push("--ff-only"),
            // R2 复审 blocked-harness A20：未显式指定策略时 git 会因
            // `pull.rebase` 未配置而直接 fatal（divergent branches）。
            // 显式 `--no-rebase` 让默认行为确定为 merge（冲突时走 409 CONFLICT）。
            _ => args.push("--no-rebase"),
        }
        args.push(remote);
        args.push(branch);
        let out = self
            .run_utf8_with_budget(repo_root, &args, GitCommandBudget::Network)
            .await?;
        if !out.success {
            let stderr = stderr_detail(&out);
            let combined = format!("{} {}", stderr, out.stdout.trim());
            // git pull conflict: exit code 1 and MERGE_HEAD is created.
            let merge_in_progress = repo_root.join(".git").join("MERGE_HEAD").exists();
            if merge_in_progress || ConflictDetector::detect_conflict(&combined).is_some() {
                return Err(AppError::conflict("Pull 产生冲突：请解决冲突文件后继续"));
            }
            // git-cmd-framework P0 修复（D1/D5）：错误分类接线（替代笼统 git_error）
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    pub async fn push(
        &self,
        repo_root: &Path,
        remote: &str,
        branch: &str,
        force: bool,
        force_with_lease: bool,
    ) -> AppResult<PushOutcome> {
        let mut args = vec!["push", "--porcelain"];
        if force_with_lease {
            args.push("--force-with-lease");
        } else if force {
            args.push("--force");
        }
        args.push(remote);
        args.push(branch);
        // Only set upstream on first push: if the branch already has an
        // upstream configured, `--set-upstream` is redundant and can fail in
        // some server configurations. Probe `@{u}` first.
        let has_upstream = self
            .run_utf8(
                repo_root,
                &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
                false,
            )
            .await
            .map(|o| o.success && !o.stdout.trim().is_empty())
            .unwrap_or(false);
        if !has_upstream {
            args.push("--set-upstream");
        }
        // git-cmd-framework R2 修复（D2/D3/B2）：push 用 Network 档 300s + sensitive_args 脱敏 remote URL
        // args 中 remote（索引 1 或 2，取决于 force 标志）可能含 user:token@host 凭证
        let remote_idx = if force_with_lease || force { 2 } else { 1 };
        let out = self
            .run_utf8_with_sensitive(repo_root, &args, GitCommandBudget::Network, &[remote_idx])
            .await?;
        // 3.4.5: parse porcelain ref lines + remote messages (PR links / hooks).
        let mut outcome = PushOutcome::default();
        for line in out.stdout.lines() {
            let line = line.trim();
            if line.is_empty() || line == "Done" || line.starts_with("To ") {
                continue;
            }
            if line.starts_with('!') {
                outcome.rejected = true;
            }
            if line.starts_with('+') || line.contains("forced update") {
                outcome.forced = true;
            }
            if line.starts_with('=')
                || line.starts_with('*')
                || line.starts_with('!')
                || line.starts_with('+')
                || line.starts_with('-')
            {
                outcome.refs.push(line.to_string());
                let mut cols = line.split('\t');
                let flag = cols.next().unwrap_or("").trim().to_string();
                let refspec = cols.next().unwrap_or("").trim();
                let summary = cols.next().unwrap_or("").trim().to_string();
                let (from, to) = refspec
                    .split_once(':')
                    .map(|(a, b)| (a.to_string(), b.to_string()))
                    .unwrap_or_else(|| (refspec.to_string(), String::new()));
                outcome.ref_updates.push(PushRefUpdate {
                    flag,
                    from,
                    to,
                    summary,
                });
            }
        }
        for line in out.stderr.lines() {
            let line = line.trim_end();
            if let Some(rest) = line.strip_prefix("remote:") {
                let rest = rest.trim();
                if !rest.is_empty() {
                    outcome.remote_messages.push(rest.to_string());
                }
            }
        }
        outcome.pull_request_links = extract_pull_request_links(&outcome.remote_messages);
        if !out.success {
            let stderr = stderr_detail(&out);
            if outcome.rejected
                || stderr.contains("non-fast-forward")
                || stderr.contains("rejected")
                || out.stdout.contains("rejected")
            {
                return Err(AppError::push_rejected(
                    "推送被拒绝，远程有新提交，请先 pull 或使用 force-with-lease",
                ));
            }
            // git-cmd-framework P0 修复（D1/D5）：错误分类接线（替代笼统 git_error）
            return Err(classify_git_error(&out));
        }
        Ok(outcome)
    }

    /// 3.4.9: file history (`git log --follow --name-status`).
    pub async fn file_history(
        &self,
        repo_root: &Path,
        path: &str,
        follow: bool,
        limit: u32,
    ) -> AppResult<Vec<FileHistoryEntry>> {
        let limit = limit.clamp(1, 500);
        let mut args: Vec<String> = vec![
            "log".to_string(),
            format!("--max-count={limit}"),
            "--name-status".to_string(),
            "--format=%H%x09%an%x09%at%x09%s".to_string(),
        ];
        if follow {
            args.push("--follow".to_string());
        }
        args.push("--".to_string());
        args.push(path.to_string());
        let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let out = self.run_utf8(repo_root, &arg_refs, false).await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        let mut entries = Vec::new();
        let mut current: Option<(String, String, String, String)> = None;
        for line in out.stdout.lines() {
            if line.is_empty() {
                continue;
            }
            let fields: Vec<&str> = line.split('\t').collect();
            if fields.len() >= 4
                && fields[0].len() >= 7
                && fields[0].chars().all(|c| c.is_ascii_hexdigit())
            {
                let ts = fields[2].trim().parse::<i64>().unwrap_or(0);
                current = Some((
                    fields[0].to_string(),
                    fields[1].to_string(),
                    if ts > 0 {
                        relative_time(ts)
                    } else {
                        String::new()
                    },
                    fields[3..].join("\t"),
                ));
                continue;
            }
            let Some((hash, author, date, message)) = current.clone() else {
                continue;
            };
            let change_type = fields[0].chars().next().unwrap_or('M').to_string();
            let old_path = if change_type == "R" || change_type == "C" {
                fields.get(1).map(|s| s.to_string())
            } else {
                None
            };
            entries.push(FileHistoryEntry {
                short_hash: hash.chars().take(7).collect(),
                hash,
                author,
                date,
                message,
                change_type,
                old_path,
            });
            current = None;
        }
        Ok(entries)
    }

    /// 3.4.11: `git check-ignore -v` (single or batch).
    pub async fn check_ignore(
        &self,
        repo_root: &Path,
        paths: &[String],
    ) -> AppResult<Vec<serde_json::Value>> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let mut results: Vec<serde_json::Value> = paths
            .iter()
            .map(|p| {
                serde_json::json!({
                    "path": p,
                    "ignored": false,
                    "source": serde_json::Value::Null,
                    "pattern": serde_json::Value::Null,
                    "line": serde_json::Value::Null,
                })
            })
            .collect();
        let stdin = format!("{}\n", paths.join("\n"));
        let out = self
            .run_utf8_with_stdin(
                repo_root,
                &["check-ignore", "-v", "--stdin"],
                stdin.as_bytes(),
                false,
            )
            .await?;
        // exit code 1 = none ignored (not an error)
        if !out.success && out.exit_code != Some(1) {
            return Err(classify_git_error(&out));
        }
        for line in out.stdout.lines() {
            // <source>:<line>:<pattern>\t<path>
            let Some((meta, path)) = line.split_once('\t') else {
                continue;
            };
            let mut parts = meta.rsplitn(3, ':');
            let pattern = parts.next().unwrap_or("").to_string();
            let line_no = parts.next().and_then(|v| v.parse::<u32>().ok());
            // `check-ignore -v` 会引用含特殊字符/非 ASCII 的路径（core.quotePath），
            // 反引号包裹 + `\` 转义；还原成普通路径，前端/审计断言才能比对。
            let source = unquote_git_path(parts.next().unwrap_or(""));
            if let Some(entry) = results
                .iter_mut()
                .find(|e| e.get("path").and_then(|v| v.as_str()) == Some(path))
            {
                // 3.4.19：`git check-ignore -v` 也会输出「命中否定规则」的行（`!pattern`），
                // 此时路径并未被忽略（exit 0 但仍不是忽略）。必须显式区分为 ignored=false，
                // 否则 UI/调用方会把 `!keep.log` 误判为被忽略。
                let negated = pattern.starts_with('!');
                *entry = serde_json::json!({
                    "path": path,
                    "ignored": !negated,
                    "source": source,
                    "pattern": pattern,
                    "line": line_no,
                });
            }
        }
        Ok(results)
    }

    /// 3.4.19：批量判定哪些路径已被 Git 跟踪（`git ls-files`）。
    ///
    /// 用于「已跟踪文件加进 .gitignore 不生效」提示（需 `git rm --cached`）。
    /// 分块调用避免 Windows 命令行长度上限；单块 200 路径。
    pub async fn tracked_paths(
        &self,
        repo_root: &Path,
        paths: &[String],
    ) -> AppResult<std::collections::HashSet<String>> {
        let mut tracked = std::collections::HashSet::new();
        for chunk in paths.chunks(200) {
            if chunk.is_empty() {
                continue;
            }
            let mut args: Vec<&str> = vec!["ls-files", "-z", "--"];
            args.extend(chunk.iter().map(|s| s.as_str()));
            let out = self.run_utf8(repo_root, &args, false).await?;
            if !out.success {
                // 非致命：单个路径非法不应让整批失败（返回已知结果）。
                continue;
            }
            for item in out.stdout.split(' ') {
                if !item.is_empty() {
                    tracked.insert(item.replace('\\', "/"));
                }
            }
        }
        Ok(tracked)
    }

    // ---- merge/reset ----

    pub async fn merge(&self, repo_root: &Path, branch: &str, mode: Option<&str>) -> AppResult<()> {
        let mut args = vec!["merge"];
        match mode.unwrap_or("no_ff") {
            "ff" => {}
            "ff_only" => args.push("--ff-only"),
            // 3.4.6: squash leaves changes staged (no merge commit).
            "squash" => args.push("--squash"),
            _ => args.push("--no-ff"),
        }
        args.push(branch);
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            let stderr = stderr_detail(&out);
            let combined = format!("{} {}", stderr, out.stdout.trim());
            if ConflictDetector::detect_conflict(&combined).is_some() {
                return Err(AppError::conflict(
                    "合并冲突：请在变更面板解决冲突后继续（详情见 detail）",
                ));
            }
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    /// 3.4.6: continue a merge after conflicts are resolved.
    pub async fn merge_continue(&self, repo_root: &Path) -> AppResult<()> {
        let gitdir = worktree_gitdir(repo_root).unwrap_or_else(|| repo_root.join(".git"));
        if !gitdir.join("MERGE_HEAD").exists() {
            return Err(AppError::bad_request("no merge in progress"));
        }
        let out = self
            .run_utf8(repo_root, &["commit", "--no-edit"], false)
            .await?;
        if !out.success {
            let stderr = stderr_detail(&out);
            if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
                return Err(AppError::conflict("merge continue still has conflicts"));
            }
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    /// 3.4.6: skip current rebase commit (git rebase --skip).
    pub async fn rebase_skip(&self, repo_root: &Path) -> AppResult<()> {
        let out = self
            .run_utf8(repo_root, &["rebase", "--skip"], false)
            .await?;
        if !out.success {
            let stderr = stderr_detail(&out);
            if CONFLICT_SIGNALS.iter().any(|s| stderr.contains(s)) {
                return Err(AppError::conflict("rebase skip still has conflicts"));
            }
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    pub async fn merge_abort(&self, repo_root: &Path) -> AppResult<()> {
        let out = self
            .run_utf8(repo_root, &["merge", "--abort"], false)
            .await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    pub async fn reset(&self, repo_root: &Path, mode: &str, reference: &str) -> AppResult<()> {
        let flag = match mode {
            "soft" => "--soft",
            "hard" => "--hard",
            _ => "--mixed",
        };
        let out = self
            .run_utf8(repo_root, &["reset", flag, reference], false)
            .await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    // ---- init/clone ----

    pub async fn init(&self, repo_root: &Path) -> AppResult<()> {
        let out = self.run_utf8(repo_root, &["init"], false).await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    pub async fn clone(&self, url: &str, path: &Path) -> AppResult<()> {
        // Defense-in-depth: the API layer also validates, but enforce here too
        // so any internal caller is protected. Reject dangerous transports
        // (e.g. `ext::` which executes arbitrary commands) before spawning git.
        if !is_allowed_clone_url(url) {
            return Err(AppError::bad_request(
                "仅允许 http://、https://、git@、file://、ssh:// 协议的克隆地址",
            ));
        }
        // git-cmd-framework R2 修复（D2/D3/B2）：clone 用 LongRunning 档（无超时）+ sensitive_args 脱敏 URL
        // args = ["clone", url, path]，url 索引 1 可能含 user:token@host 凭证
        let out = self
            .run_utf8_with_sensitive(
                Path::new("."),
                &["clone", url, path.to_str().unwrap_or("")],
                GitCommandBudget::LongRunning,
                &[1],
            )
            .await?;
        if !out.success {
            // git-cmd-framework P0 修复（D1/D5）：错误分类接线（替代笼统 git_error）
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    /// Check whether a directory is a git repo.
    pub async fn is_git_repo(&self, path: &Path) -> bool {
        // 标准仓库：`.git` 目录或文件（linked worktree / submodule 的 .git 是文件）
        if path.join(".git").exists() {
            return true;
        }
        // bare 仓库：root 本身就是 gitdir（含 HEAD / config / objects / refs）——
        // 对齐 git-discovery is_bare_repo 判定（A2.1 修复：bare 仓库此前漏识别）
        path.join("HEAD").is_file()
            && path.join("config").is_file()
            && path.join("objects").is_dir()
            && path.join("refs").is_dir()
    }

    /// 轻量 `git status --porcelain=v1 -z`（T0: 3.1.2 D5）。
    ///
    /// 仅 XY + path，不跑 binary 检测/分支解析/op_in_progress 检测。
    /// 用于文件树 API 的 git_status 标注。复用 run_raw 的并发控制与环境加固。
    pub async fn run_porcelain_status(&self, root: &Path) -> AppResult<Vec<u8>> {
        let out = self
            .run_raw(
                root,
                &[
                    "status",
                    "--porcelain=v1",
                    "-z",
                    "-M",
                    "--untracked-files=all",
                ],
                None,
                SIMPLE_OP_TIMEOUT,
            )
            .await?;
        Ok(out.stdout)
    }
}

// ---- helpers ----

/// 按 index/HEAD blob 的行尾约定归一化工作区侧内容（审计 F2-12 ③）。
///
/// 语义对齐 git 的 clean 过滤（`core.autocrlf` / `.gitattributes` 的 `text`）：
/// - 参考侧（index/HEAD blob，已 clean）**没有** CRLF，而工作区侧有 → 把工作区侧的
///   `\r\n` 转成 `\n`（git 的 crlf→lf 只动 CRLF，孤立 `\r` 保持不变）；
/// - 参考侧本身含 CRLF（仓库存 CRLF / `-text` 二进制语义）或工作区侧无 CRLF → 原样返回。
///
/// 这样构造出的 `+` 行与 index blob 的行尾一致，`git apply --cached` 不会把 `\r`
/// 写进 index；同时不会误改 CRLF 仓库。
pub(crate) fn normalize_worktree_side_for_index(reference: &[u8], candidate: Vec<u8>) -> Vec<u8> {
    let reference_has_crlf = reference.windows(2).any(|w| w == b"\r\n");
    let candidate_has_crlf = candidate.windows(2).any(|w| w == b"\r\n");
    if reference_has_crlf || !candidate_has_crlf {
        return candidate;
    }
    let mut out = Vec::with_capacity(candidate.len());
    let mut i = 0;
    while i < candidate.len() {
        if candidate[i] == b'\r' && i + 1 < candidate.len() && candidate[i + 1] == b'\n' {
            out.push(b'\n');
            i += 2;
        } else {
            out.push(candidate[i]);
            i += 1;
        }
    }
    out
}

/// 解析工作树的 gitdir（纯文件 IO，不 spawn git）：
/// - 普通仓库：`<root>/.git` 是目录；
/// - linked worktree / submodule：`<root>/.git` 是 `gitdir: <path>` 文件（路径可为相对）。
pub(crate) fn worktree_gitdir(root: &Path) -> Option<std::path::PathBuf> {
    let dot = root.join(".git");
    let meta = std::fs::metadata(&dot).ok()?;
    if meta.is_dir() {
        return Some(dot);
    }
    let content = std::fs::read_to_string(&dot).ok()?;
    let rest = content.trim().strip_prefix("gitdir:")?.trim();
    if rest.is_empty() {
        return None;
    }
    let p = Path::new(rest);
    Some(if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.join(p)
    })
}

/// 读 `<gitdir>/HEAD`，零子进程解析当前分支：
/// `Some(Some(branch))` = 在分支上；`Some(None)` = detached HEAD；
/// `None` = 无法解析（调用方回退到 `git symbolic-ref`）。
pub(crate) fn read_head_branch(root: &Path) -> Option<Option<String>> {
    let gitdir = worktree_gitdir(root)?;
    let head = std::fs::read_to_string(gitdir.join("HEAD")).ok()?;
    let head = head.trim();
    match head.strip_prefix("ref: refs/heads/") {
        Some(name) if !name.is_empty() => Some(Some(name.to_string())),
        Some(_) => None,
        None => Some(None),
    }
}

/// True while a merge or rebase operation is in progress (detected via
/// git's on-disk state markers under `.git`).
pub(crate) fn is_merge_or_rebase_in_progress(root: &Path) -> bool {
    let gitdir = worktree_gitdir(root).unwrap_or_else(|| root.join(".git"));
    gitdir.join("MERGE_HEAD").exists() || is_rebase_in_progress(root)
}

/// Strip the `git log --graph` ASCII prefix from a line, returning the part
/// that carries the `%H\t%P\t...` record.
fn strip_graph_prefix(line: &str) -> &str {
    // Without --graph, each line is already the raw record (hash\tparents\t...).
    // With --graph, the line starts with graph chars (*, |, /, \, etc.) before
    // the record. We detect graph prefix by checking if the line starts with a
    // graph character; if not, return the line as-is.
    if line.is_empty() {
        return line;
    }
    // Graph prefix chars: *, |, /, \, >, <, space. If the first non-space char
    // is a hex digit (0-9a-f), this is a raw record without graph prefix.
    let trimmed = line.trim_start();
    if let Some(first_ch) = trimmed.chars().next() {
        if first_ch.is_ascii_hexdigit() {
            return trimmed;
        }
    }
    // Has graph prefix: find the record after the last `* ` node marker.
    if let Some(first_tab) = line.find('\t') {
        let rec_start = line[..first_tab]
            .rfind("* ")
            .map(|i| i + 2)
            .unwrap_or(first_tab);
        let rec_start = if rec_start <= first_tab {
            rec_start
        } else {
            first_tab
        };
        &line[rec_start.min(line.len())..]
    } else {
        line
    }
}

/// Parse `git blame --line-porcelain` output into BlameLine entries.
fn parse_blame(raw: &str) -> AppResult<Vec<crate::model::BlameLine>> {
    let mut lines = Vec::new();
    // --line-porcelain: each group starts with "<hash> <orig-line> <final-line> <num-lines>"
    // followed by metadata (author, author-time, ...) and the content line.
    let mut iter = raw.lines().peekable();
    while let Some(line) = iter.next() {
        if line.is_empty() {
            continue;
        }
        // Group header: 40-hex hash + 3 numbers.
        let mut parts = line.split_whitespace();
        let hash = parts.next().unwrap_or("").to_string();
        if hash.len() < 7 {
            continue;
        }
        let _orig = parts.next().unwrap_or("0");
        let final_line = parts.next().unwrap_or("0").parse::<u32>().unwrap_or(0);
        let _num = parts.next().unwrap_or("0");
        // Skip metadata lines (author/author-time/... until content).
        let mut author = String::new();
        let mut rel_date = String::new();
        let mut summary: Option<String> = None;
        loop {
            match iter.peek() {
                Some(next) if next.starts_with("author ") => {
                    author = next.trim_start_matches("author ").to_string();
                    iter.next();
                }
                Some(next) if next.starts_with("summary ") => {
                    summary = Some(next.trim_start_matches("summary ").to_string());
                    iter.next();
                }
                Some(next) if next.starts_with("author-time ") => {
                    let ts = next
                        .trim_start_matches("author-time ")
                        .trim()
                        .parse::<i64>()
                        .unwrap_or(0);
                    rel_date = relative_time(ts);
                    iter.next();
                }
                Some(next) if next.starts_with('\t') => {
                    // Content line.
                    let content = next.trim_start_matches('\t').to_string();
                    iter.next();
                    lines.push(crate::model::BlameLine {
                        short_hash: hash.chars().take(7).collect(),
                        hash: hash.clone(),
                        author,
                        relative_date: rel_date,
                        line_number: final_line,
                        content,
                        summary: summary.clone(),
                    });
                    break;
                }
                Some(_) => {
                    // Other metadata (summary, filename, boundary...) — skip.
                    iter.next();
                }
                None => break,
            }
        }
    }
    Ok(lines)
}

fn relative_time(ts: i64) -> String {
    // 审计 G-01：唯一实现已抽到 git_cmd（api/adapter 共用），此处委托避免文案分叉。
    git_cmd::relative_time(ts)
}

/// True while a rebase operation is in progress.
pub(crate) fn is_rebase_in_progress(root: &Path) -> bool {
    // 审计 F2-06（部分）：linked worktree / submodule 的 `.git` 是文件，
    // 状态目录在 gitdir 里；统一经 `worktree_gitdir` 解析（纯文件 IO）。
    let gitdir = match worktree_gitdir(root) {
        Some(p) => p,
        None => root.join(".git"),
    };
    gitdir.join("rebase-merge").exists() || gitdir.join("rebase-apply").exists()
}

// ---- parsers ----

/// 解析 `git status --porcelain=v1 -z` 输出为 `StatusResponse`。
///
/// 3.3.2 git-change-track：委托 `git_changes::parse_status` + `classify` 进行单一权威解析，
/// 替换 MVP 版逐行 `raw.lines()` 解析（不支持 `-z` NUL 分隔 + rename/copy 双路径）。
///
/// P1-2：输入是 `git status --porcelain=v1 -z -M --untracked-files=all` 的 `-z` NUL 分隔字节流
/// （`status()` 直接调用 `run_raw` 传 `-z`），无需模拟转换，直接传给 `git_changes::parse_status`。
/// `git status --porcelain=v1 -z --branch` 的分支头信息（审计 R2-08）。
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct StatusBranchInfo {
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    pub upstream: Option<String>,
}

/// 从 `-z` 输出中剥离 `## ... ` 分支头（porcelain v1 在 `--branch` 时首条为 NUL 结尾）。
///
/// 返回 `(header, 剩余 porcelain 字节流)`；无 header 时原样返回。
pub(crate) fn split_status_branch_header(raw: &[u8]) -> (Option<String>, &[u8]) {
    if !raw.starts_with(b"## ") {
        return (None, raw);
    }
    match raw.iter().position(|b| *b == 0) {
        Some(pos) => (
            Some(String::from_utf8_lossy(&raw[..pos]).into_owned()),
            &raw[pos + 1..],
        ),
        None => (None, raw),
    }
}

/// 解析 `## main...origin/main [ahead 1, behind 2]` / `## main` /
/// `## HEAD (no branch)` / `## No commits yet on main`。
/// M-3（D-20261216-04）：从 `@{u}` 的 `<remote>/<branch>` 缩写取 remote 名。
///
/// `origin/main` → `origin`；不含 `/` 的输出（如 detached `HEAD`）不产出 remote 名。
fn upstream_remote_from_abbrev(abbrev: &str) -> Option<String> {
    let first = abbrev.split('/').next().unwrap_or("");
    if first.is_empty() || first == "HEAD" {
        return None;
    }
    Some(first.to_string())
}

pub(crate) fn parse_status_branch_header(header: Option<&str>) -> StatusBranchInfo {
    let Some(header) = header else {
        return StatusBranchInfo::default();
    };
    let text = header.strip_prefix("## ").unwrap_or(header).trim();
    // detached / unborn：无 upstream、无 ahead/behind
    if text.starts_with("HEAD (no branch)") || text.starts_with("No commits yet") {
        return StatusBranchInfo::default();
    }
    let (main_part, bracket) = match text.find(" [") {
        Some(i) => (&text[..i], Some(&text[i + 1..])),
        None => (text, None),
    };
    let upstream = main_part
        .split_once("...")
        .map(|(_, u)| u.trim())
        .filter(|u| !u.is_empty())
        .map(|u| u.to_string());
    let mut info = StatusBranchInfo {
        upstream,
        ..Default::default()
    };
    if let Some(bracket) = bracket {
        let inner = bracket.trim().trim_start_matches('[').trim_end_matches(']');
        for part in inner.split(',') {
            let part = part.trim();
            if let Some(v) = part.strip_prefix("ahead ") {
                info.ahead = v.trim().parse().ok();
            } else if let Some(v) = part.strip_prefix("behind ") {
                info.behind = v.trim().parse().ok();
            }
        }
    }
    info
}

async fn parse_status(raw: &[u8], repo_root: &Path) -> AppResult<StatusResponse> {
    use git_changes::parse_status as parse_status_z;

    // 直接调用 git_changes::parse_status 处理 -z NUL 分隔字节流（单一权威解析器）
    let git_statuses = parse_status_z(raw);

    let mut staged = Vec::new();
    let mut unstaged = Vec::new();
    let mut untracked = Vec::new();
    let mut conflicted = Vec::new();

    for s in &git_statuses {
        let x = s.index;
        let y = s.work_tree;
        let path = &s.path;
        let conflicted_flag = s.is_conflicted();
        let binary = is_binary(repo_root, path).await;

        // XY → status 字符（保持与既有 MVP 契约一致）
        let status_char = if x == '?' {
            'U' // 未跟踪在 MVP 契约中用 'U' 表示
        } else if x == 'R' {
            'R'
        } else if x == 'D' {
            'D'
        } else if x == 'A' {
            'A'
        } else if x == 'C' {
            'C'
        } else if x == 'T' {
            'T'
        } else {
            'M'
        };

        // P0-3 修复：status 字段枚举化为 ChangeType（序列化为单字符保持 JSON 向后兼容）
        // 3.4.15：冲突类型与两侧存在性（供冲突列表类型徽标/二进制提示）。
        let (ours_exists, theirs_exists) = if !conflicted_flag {
            (true, true)
        } else {
            match (x, y) {
                ('D', 'D') => (false, false),
                ('D', _) => (false, true),
                (_, 'D') => (true, false),
                ('A', 'U') => (true, false), // added by us
                ('U', 'A') => (false, true), // added by them
                _ => (true, true),
            }
        };
        let entry = ChangeEntry {
            path: path.clone(),
            status: crate::model::ChangeType::from_char(status_char)
                .unwrap_or(crate::model::ChangeType::Modified),
            staged: x != ' ' && x != '?',
            conflicted: conflicted_flag,
            binary,
            conflict_type: if conflicted_flag {
                Some(format!("{x}{y}"))
            } else {
                None
            },
            ours_exists,
            theirs_exists,
        };

        if conflicted_flag {
            conflicted.push(entry);
        } else if x == '?' {
            untracked.push(entry);
        } else if x != ' ' && y == ' ' {
            staged.push(entry);
        } else if x != ' ' && y != ' ' {
            // Porcelain "XY" with both bits set (e.g. "MM"): the file is staged
            // AND has further worktree modifications. Per spec (A12), it must
            // appear in BOTH the staged and unstaged lists.
            staged.push(entry.clone());
            unstaged.push(entry);
        } else if y != ' ' {
            unstaged.push(entry);
        }
    }

    Ok(StatusResponse {
        branch: None,
        detached: false,
        merge_in_progress: false,
        rebase_in_progress: false,
        op_in_progress: None,
        staged,
        unstaged,
        untracked,
        conflicted,
        clean: false,
        ahead: None,
        behind: None,
        upstream: None,
        truncated: false,
    })
}

/// 3.4.15：冲突文件二进制探测（工作区可能只留下某一侧内容且不含 NUL）。
///
/// 仅对 conflicted 条目调用：并行读取 stage2/stage3 前 8KB 之外的完整 blob
/// （`git show :N:path`，raw 字节），任一含 NUL 即二进制。冲突文件通常极少，
/// 两次子进程可接受；非冲突路径仍走文件头嗅探，不增加热路径成本。
async fn conflict_stages_binary(git: &GitExecutor, repo_root: &Path, path: &str) -> bool {
    let stage2 = format!(":2:{path}");
    let stage3 = format!(":3:{path}");
    let args2 = ["show", stage2.as_str()];
    let args3 = ["show", stage3.as_str()];
    let a = git.run_raw(repo_root, &args2, None, SIMPLE_OP_TIMEOUT);
    let b = git.run_raw(repo_root, &args3, None, SIMPLE_OP_TIMEOUT);
    let (a, b) = tokio::join!(a, b);
    [a, b]
        .iter()
        .any(|r| matches!(r, Ok(o) if o.stdout.contains(&0)))
}

async fn is_binary(repo_root: &Path, path: &str) -> bool {
    // P1-4: only read the first 8KB to detect a NUL byte, instead of slurping
    // the entire (potentially huge) file into memory. Uses tokio::fs so the
    // read is async and never blocks the current_thread Tokio event loop.
    let full = repo_root.join(path);
    let mut file = match tokio::fs::File::open(&full).await {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut buf = [0u8; BINARY_SNIFF_SIZE];
    match file.read(&mut buf).await {
        Ok(0) => false,
        Ok(n) => buf[..n].contains(&0),
        Err(_) => false,
    }
}

/// Whitelist clone URL protocols: http(s)://, git@, file://, ssh://.
/// Rejects dangerous transports like `ext::` that execute arbitrary commands.
pub(crate) fn is_allowed_clone_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.starts_with("//") || trimmed.starts_with('\\') {
        return false;
    }
    // Reject ext:: protocol (command execution risk).
    if trimmed.to_ascii_lowercase().starts_with("ext::") {
        return false;
    }
    if trimmed.starts_with("git@") || trimmed.starts_with("ssh://") {
        return true;
    }
    if let Some((scheme, rest)) = trimmed.split_once(':') {
        let scheme = scheme.to_ascii_lowercase();
        match scheme.as_str() {
            "http" | "https" | "file" | "ssh" => return true,
            _ => {
                // Windows drive letter (e.g. drive-letter "X:/repos/foo" form)
                // — allow as local path
                if scheme.len() == 1
                    && scheme.chars().next().unwrap().is_ascii_alphabetic()
                    && (rest.starts_with('/') || rest.starts_with('\\'))
                {
                    return true;
                }
                return false;
            }
        }
    }
    // No colon — Unix absolute path or relative path; allow as local path
    trimmed.starts_with('/')
}

// ======================= Phase 3 commands =======================

impl GitExecutor {
    /// Pre-check a list of commits: all must resolve to commit objects, and
    /// none may be merge commits (parents > 1) — unless allow_merge is set.
    /// Returns the parent count for each commit (0 for root commits).
    pub async fn commit_parent_counts(
        &self,
        repo_root: &Path,
        hashes: &[String],
    ) -> AppResult<Vec<(String, usize)>> {
        let mut counts = Vec::with_capacity(hashes.len());
        for h in hashes {
            // Verify it resolves to a commit object.
            let verify = self
                .run_utf8(
                    repo_root,
                    &["rev-parse", "--verify", &format!("{h}^{{commit}}")],
                    false,
                )
                .await?;
            if !verify.success {
                return Err(AppError::not_found(format!("提交不存在: {h}")));
            }
            // Count parents.
            let out = self
                .run_utf8(repo_root, &["rev-list", "--parents", "-n", "1", h], false)
                .await?;
            let mut fields = out.stdout.split_whitespace();
            let _commit = fields.next();
            let parent_count = fields.count();
            counts.push((h.clone(), parent_count));
        }
        Ok(counts)
    }

    /// `git cherry-pick <hash>...` — apply one or more commits onto HEAD.
    /// Returns a classification of the failure via stderr signals.
    // L4 告警清理：多提交 cherry-pick 包装（API 端点已接线 cherry_pick_one
    // 单提交路径，abort/skip/continue 均有调用方）；多提交端点接线时移除。
    #[allow(dead_code)]
    pub async fn cherry_pick(&self, repo_root: &Path, commits: &[String]) -> AppResult<GitOutput> {
        let mut args = vec!["cherry-pick"];
        args.extend(commits.iter().map(|s| s.as_str()));
        self.run_utf8(repo_root, &args, true).await
    }

    pub async fn cherry_pick_abort(&self, repo_root: &Path) -> AppResult<()> {
        let out = self
            .run_utf8(repo_root, &["cherry-pick", "--abort"], false)
            .await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    pub async fn cherry_pick_skip(&self, repo_root: &Path) -> AppResult<GitOutput> {
        self.run_utf8(repo_root, &["cherry-pick", "--skip"], false)
            .await
    }

    /// `git revert <hash>...` — reverse commits onto HEAD.
    pub async fn revert(&self, repo_root: &Path, commits: &[String]) -> AppResult<GitOutput> {
        let mut args = vec!["revert"];
        args.extend(commits.iter().map(|s| s.as_str()));
        self.run_utf8(repo_root, &args, false).await
    }

    pub async fn revert_abort(&self, repo_root: &Path) -> AppResult<()> {
        let out = self
            .run_utf8(repo_root, &["revert", "--abort"], false)
            .await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        Ok(())
    }

    pub async fn revert_skip(&self, repo_root: &Path) -> AppResult<GitOutput> {
        self.run_utf8(repo_root, &["revert", "--skip"], false).await
    }

    /// Read-only rebase todo preview: `git rev-list --reverse --topo-order
    /// --no-merges <upstream>..HEAD` with `%H%x09%s`. Does NOT start a rebase.
    pub async fn rebase_todo(
        &self,
        repo_root: &Path,
        upstream: &str,
    ) -> AppResult<Vec<crate::model::RebaseTodoEntry>> {
        // Validate upstream resolves to a commit.
        let verify = self
            .run_utf8(
                repo_root,
                &["rev-parse", "--verify", &format!("{upstream}^{{commit}}")],
                false,
            )
            .await?;
        if !verify.success {
            return Err(AppError::branch_not_found(format!(
                "起点引用不存在: {upstream}"
            )));
        }
        let range = format!("{upstream}..HEAD");
        let out = self
            .run_utf8(
                repo_root,
                &[
                    "rev-list",
                    "--reverse",
                    "--topo-order",
                    "--no-merges",
                    &range,
                    "--pretty=format:%H%x09%s",
                ],
                false,
            )
            .await?;
        if !out.success {
            // 审计 G-08：读路径统一错误分类
            return Err(classify_git_error(&out));
        }
        let mut entries = Vec::new();
        // rev-list --pretty emits "commit <hash>" header lines interleaved with
        // the formatted line; filter to lines containing the tab separator.
        for line in out.stdout.lines() {
            if let Some((hash, subject)) = line.split_once('\t') {
                if hash.len() >= 7 {
                    entries.push(crate::model::RebaseTodoEntry {
                        action: "pick".to_string(),
                        hash: hash.to_string(),
                        message: None,
                        subject: subject.to_string(),
                    });
                }
            }
        }
        Ok(entries)
    }

    /// Validate rebase entries against the actual `rev-list` todo set.
    pub fn validate_rebase_entries(
        &self,
        entries: &[crate::model::RebaseTodoEntry],
        todo: &[crate::model::RebaseTodoEntry],
    ) -> AppResult<()> {
        // Hash sets must match exactly (drop rows keep the hash).
        let actual: std::collections::HashSet<&str> =
            todo.iter().map(|e| e.hash.as_str()).collect();
        let provided: std::collections::HashSet<&str> =
            entries.iter().map(|e| e.hash.as_str()).collect();
        if actual != provided {
            return Err(AppError::bad_request(
                "entries 提交集合与原始 todo 不一致（缺失或多余 hash）",
            ));
        }
        if entries.is_empty() {
            return Err(AppError::bad_request("entries 不能为空"));
        }
        // First entry must not be squash/fixup.
        if let Some(first) = entries.first() {
            if first.action == "squash" || first.action == "fixup" {
                return Err(AppError::bad_request(
                    "首项不得为 squash/fixup（git rebase -i 语义）",
                ));
            }
        }
        // Every squash/fixup must follow a pick/reword (allow chained squash).
        let mut prev_ok = false;
        for e in entries {
            match e.action.as_str() {
                "squash" | "fixup" => {
                    if !prev_ok {
                        return Err(AppError::bad_request(
                            "squash/fixup 的前驱必须是 pick/reword",
                        ));
                    }
                    prev_ok = true;
                }
                "pick" | "reword" => prev_ok = true,
                "drop" => prev_ok = false,
                other => {
                    return Err(AppError::bad_request(format!("未知 action: {other}")));
                }
            }
        }
        // At least one non-drop entry.
        if !entries.iter().any(|e| e.action != "drop") {
            return Err(AppError::bad_request("至少保留一个非 drop 项"));
        }
        Ok(())
    }

    /// Perform an interactive rebase with a pre-generated todo list and
    /// optional reword/squash message queue.
    ///
    /// Strategy: write the desired todo to a temp file; set GIT_SEQUENCE_EDITOR
    /// to a tiny script that copies it onto the file git passes as $1, and
    /// GIT_EDITOR to a script that feeds queued messages. Env injection only,
    /// no shell string interpolation.
    pub async fn rebase_interactive(
        &self,
        repo_root: &Path,
        upstream: &str,
        entries: &[crate::model::RebaseTodoEntry],
        work_dir: &Path,
    ) -> AppResult<GitOutput> {
        // Build todo text: `action <hash> <subject>` per line.
        let mut todo_text = String::new();
        for e in entries {
            let action = e.action.as_str();
            let subject = if e.subject.trim().is_empty() {
                "commit"
            } else {
                e.subject.trim()
            };
            todo_text.push_str(&format!("{action} {} {subject}\n", e.hash));
        }

        // Message queue for reword (one message per reword row, in order).
        let mut queue_text = String::new();
        for e in entries {
            if e.action == "reword" {
                if let Some(msg) = &e.message {
                    queue_text.push_str(msg);
                    queue_text.push('\0');
                } else {
                    // No new message supplied: keep the original subject by
                    // emitting an empty message (git keeps the existing one).
                    queue_text.push('\0');
                }
            }
        }

        let todo_file = work_dir.join("heimdall-todo.txt");
        let queue_file = work_dir.join("heimdall-msgq");
        std::fs::write(&todo_file, todo_text)
            .map_err(|e| AppError::internal(format!("写入 todo 临时文件失败: {e}")))?;
        std::fs::write(&queue_file, queue_text)
            .map_err(|e| AppError::internal(format!("写入消息队列临时文件失败: {e}")))?;

        // Editor injection: point GIT_SEQUENCE_EDITOR / GIT_EDITOR at our own
        // binary (current_exe) + internal subcommands. This is zero-dependency
        // (no python / sh script), cross-platform, and git invokes the editor
        // value as a command line with the target file appended as $1.
        let exe = std::env::current_exe()
            .map_err(|e| AppError::internal(format!("无法解析当前可执行文件路径: {e}")))?;
        let exe_str = exe.to_string_lossy().replace('\\', "/");
        // GIT_SEQUENCE_EDITOR: `<exe> _heimdall-seq-editor <source>`.
        // git appends the target todo path as $1 → args become:
        //   <exe> _heimdall-seq-editor <source> <git-todo>
        let seq_env = format!(
            "\"{}\" _heimdall-seq-editor \"{}\"",
            exe_str,
            todo_file.to_string_lossy().replace('\\', "/")
        );
        // GIT_EDITOR: `<exe> _heimdall-msg-editor <queue>`.
        // git appends the COMMIT_EDITMSG path as $1 → args become:
        //   <exe> _heimdall-msg-editor <queue> <git-target>
        let msg_env = format!(
            "\"{}\" _heimdall-msg-editor \"{}\"",
            exe_str,
            queue_file.to_string_lossy().replace('\\', "/")
        );
        let out = self
            .run_with_env(
                repo_root,
                &["rebase", "-i", upstream],
                COMPLEX_OP_TIMEOUT,
                &[
                    ("GIT_SEQUENCE_EDITOR", seq_env),
                    ("GIT_EDITOR", msg_env),
                    ("GIT_TERMINAL_PROMPT", "0".to_string()),
                ],
            )
            .await;

        // Always clean up the temp todo; keep the message queue when the rebase
        // is suspended by a conflict so `rebase --continue` can consume the
        // remaining reword/squash messages (spec: queue file bound to the
        // rebase state, survives across continue).
        let _ = std::fs::remove_file(&todo_file);
        match &out {
            Ok(o) if o.success => {
                let _ = std::fs::remove_file(&queue_file);
            }
            _ => {}
        }
        out
    }

    /// `git rebase --continue`, consuming the leftover reword/squash message
    /// queue if one exists from an interactive rebase that hit a conflict.
    /// Phase 3: unlike the Phase 2 continue (core.editor=true which would drop
    /// queued reword messages), this injects GIT_EDITOR to feed the queue.
    pub async fn rebase_continue_with_queue(
        &self,
        repo_root: &Path,
        git_dir: &Path,
    ) -> AppResult<GitOutput> {
        let queue_file = git_dir.join("heimdall-msgq");
        if queue_file.exists() {
            // Editor injection: point GIT_EDITOR at our own binary + the
            // `_heimdall-msg-editor` subcommand so continue consumes the
            // leftover reword/squash messages with zero external dependency.
            let exe = std::env::current_exe()
                .map_err(|e| AppError::internal(format!("无法解析当前可执行文件路径: {e}")))?;
            let exe_str = exe.to_string_lossy().replace('\\', "/");
            let msg_env = format!(
                "\"{}\" _heimdall-msg-editor \"{}\"",
                exe_str,
                queue_file.to_string_lossy().replace('\\', "/")
            );
            let out = self
                .run_with_env(
                    repo_root,
                    &["-c", "sequence.editor=true", "rebase", "--continue"],
                    SIMPLE_OP_TIMEOUT,
                    &[
                        ("GIT_EDITOR", msg_env),
                        ("GIT_TERMINAL_PROMPT", "0".to_string()),
                    ],
                )
                .await;
            // Consumed fully? Drop the queue when empty so a later continue
            // falls back to the plain editor skip.
            if out.as_ref().map(|o| o.success).unwrap_or(false)
                && queue_file.metadata().map(|m| m.len()).unwrap_or(0) == 0
            {
                let _ = std::fs::remove_file(&queue_file);
            }
            out
        } else {
            // No leftover queue: plain continue with editors skipped.
            self.rebase_continue(repo_root).await.map(|_| GitOutput {
                stdout: String::new(),
                stderr: String::new(),
                exit_code: Some(0),
                success: true,
                stdout_truncated: false,
                stderr_truncated: false,
            })
        }
    }

    /// `git worktree list --porcelain` → parsed entries.
    pub async fn worktrees(&self, repo_root: &Path) -> AppResult<Vec<crate::model::WorktreeEntry>> {
        // D-12 修复（R2 跨 change 对接）：改用 `git_worktree::parse_worktree_list_porcelain`
        // 解析，统一与 `git-repo` crate 的 `refresh_state` 走同一解析器（D9 承诺迁移）。
        // 旧实现手工 split_prefix 解析与 crate 解析器双份并存，行为差异：
        // - R3 D-R3-2 起 crate 解析器已识别 `locked` / `prunable`（旧实现能力已恢复，
        //   迁移不再降级字段契约；R2 迁移时曾硬编码 false 导致 WorktreeDialog 锁定入口失效）
        // - 旧实现默认 `main=false`，由后续 canonicalize 比对标记 main 字段
        // 新实现保留 main 标记逻辑（crate 解析器不识别 main，需 backend 补标记）。
        let out = self
            .run_utf8(repo_root, &["worktree", "list", "--porcelain"], false)
            .await?;
        if !out.success {
            // 审计 G-08：读路径统一错误分类
            return Err(classify_git_error(&out));
        }
        let git_worktrees = git_worktree::parse_worktree_list_porcelain(&out.stdout);
        let mut entries: Vec<crate::model::WorktreeEntry> = git_worktrees
            .into_iter()
            .map(|gw| {
                // GitWorktree 无 detached 字段，用 branch.is_none() 推断（先取 detached 再 move branch）
                // R3 D-R3-3: bare 仓库 porcelain 无 `branch` 行，但它是 bare 而非 detached HEAD
                let detached = gw.branch.is_none() && !gw.bare;
                crate::model::WorktreeEntry {
                    path: gw.path,
                    branch: gw.branch,
                    head: if gw.head.is_empty() {
                        None
                    } else {
                        Some(gw.head)
                    },
                    detached,
                    locked: gw.locked, // R3 D-R3-2: 直通解析器（不再硬编码 false）
                    prunable: gw.prunable, // R3 D-R3-2: 同上
                    bare: gw.bare,     // R3 D-R3-3
                    main: false,       // 后续 canonicalize 比对补标记
                }
            })
            .collect();
        // Mark the main worktree: path equals the repo root (canonicalized).
        let root_canon = crate::fsutil::canonicalize_quiet(repo_root);
        for e in &mut entries {
            if let Some(rc) = &root_canon {
                if crate::fsutil::canonicalize_quiet(Path::new(&e.path)).as_deref()
                    == Some(rc.as_str())
                {
                    e.main = true;
                }
            }
        }
        Ok(entries)
    }

    /// `git worktree add [-b <branch>] <path> <ref>`
    pub async fn worktree_add(
        &self,
        repo_root: &Path,
        path: &Path,
        reference: &str,
        new_branch: bool,
        branch_name: Option<&str>,
    ) -> AppResult<GitOutput> {
        let mut args: Vec<String> = vec!["worktree".into(), "add".into()];
        if new_branch {
            let bn = branch_name.unwrap_or(reference);
            args.push("-b".into());
            args.push(bn.to_string());
        }
        args.push(path.to_string_lossy().to_string());
        args.push(reference.to_string());
        let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        self.run_utf8(repo_root, &arg_refs, true).await
    }

    /// `git worktree remove [--force] <path>`
    pub async fn worktree_remove(
        &self,
        repo_root: &Path,
        path: &Path,
        force: bool,
    ) -> AppResult<GitOutput> {
        let mut args: Vec<String> = vec!["worktree".into(), "remove".into()];
        if force {
            args.push("--force".into());
        }
        args.push(path.to_string_lossy().to_string());
        let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        self.run_utf8(repo_root, &arg_refs, false).await
    }

    pub async fn worktree_lock(&self, repo_root: &Path, path: &Path) -> AppResult<GitOutput> {
        let p = path.to_string_lossy();
        self.run_utf8(repo_root, &["worktree", "lock", p.as_ref()], false)
            .await
    }

    pub async fn worktree_unlock(&self, repo_root: &Path, path: &Path) -> AppResult<GitOutput> {
        let p = path.to_string_lossy();
        self.run_utf8(repo_root, &["worktree", "unlock", p.as_ref()], false)
            .await
    }

    /// List submodules: parse .gitmodules (if present) + `git submodule status`.
    pub async fn submodules(
        &self,
        repo_root: &Path,
    ) -> AppResult<Vec<crate::model::SubmoduleEntry>> {
        // D-12 决策（R2 跨 change 对接）：submodules 保留既有实现，不迁移到
        // `git_discovery::parse_gitmodules_content`。
        //
        // 原因：本方法需要合并 `git submodule status` 输出（含 sha + status flag）与
        // `.gitmodules` 解析（含 path → url 映射），并按 path 合并两者；crate 解析器
        // 仅返回 `DiscoveredSubmodule{path, url, branch}`，不含 status/head 字段，
        // 无法直接替代。强行迁移会丢失 status_flag（normal/uninitialized/out-of-date/conflict）
        // 与 head sha，破坏 `/repos/:id/submodules` 端点的返回结构。
        //
        // D9 部分迁移：`git-repo` crate 的 `refresh_state` 已用 `parse_gitmodules_content`
        // 填充 `GitRepository.submodules`（SubmoduleRef 类型，仅 path/url/branch），
        // 与本方法返回的 `SubmoduleEntry`（含 status/head）是两种不同视图：
        // - `GitRepository.submodules`（crate）：仓库识别视图，仅 path/url/branch
        // - `SubmoduleEntry`（backend）：UI 详细视图，含 status/head
        // 两者并存是设计意图（D9 部分迁移），非双实现冲突。
        //
        // No .gitmodules => no submodules (the common case; must not 500).
        if !repo_root.join(".gitmodules").exists() {
            return Ok(Vec::new());
        }
        // Parse .gitmodules: path -> url.
        let cfg = self
            .run_utf8(
                repo_root,
                &["config", "-f", ".gitmodules", "--list", "--null"],
                false,
            )
            .await?;
        if !cfg.success {
            // Bad config line.
            let msg = stderr_detail(&cfg);
            if msg.contains("bad config") {
                return Err(AppError::bad_request(format!(
                    ".gitmodules 格式错误: {msg}"
                )));
            }
            return Err(AppError::git_error(format!("解析 .gitmodules 失败: {msg}")));
        }
        // Parse `submodule.<name>.path` / `submodule.<name>.url` entries into a
        // per-name map, then build path -> url. Keys are stable across the two
        // field kinds for the same submodule, so no ordering assumption.
        let mut by_name: std::collections::HashMap<String, (Option<String>, Option<String>)> =
            std::collections::HashMap::new();
        for field in cfg.stdout.split('\0').filter(|s| !s.is_empty()) {
            if let Some((k, v)) = field.split_once('=') {
                // Keys look like submodule.<name>.path / .url
                let rest = k.strip_prefix("submodule.").unwrap_or(k);
                if let Some(name) = rest.strip_suffix(".path") {
                    by_name.entry(name.to_string()).or_insert((None, None)).0 = Some(v.to_string());
                } else if let Some(name) = rest.strip_suffix(".url") {
                    by_name.entry(name.to_string()).or_insert((None, None)).1 = Some(v.to_string());
                }
            }
        }
        let mut urls = std::collections::HashMap::new();
        for (_name, (path, url)) in by_name {
            if let (Some(p), Some(u)) = (path, url) {
                urls.insert(p, u);
            }
        }
        // git submodule status for current commits/init state.
        let status = self
            .run_utf8(repo_root, &["submodule", "status"], false)
            .await;
        let mut entries: Vec<crate::model::SubmoduleEntry> = Vec::new();
        if let Ok(out) = status {
            if out.success {
                for line in out.stdout.lines() {
                    let (flag, rest) = line.split_at(1.min(line.len()));
                    let rest = rest.trim_start();
                    let mut parts = rest.splitn(2, char::is_whitespace);
                    let sha = parts.next().unwrap_or("").trim();
                    // `git submodule status` line: <sha> <path> (<branch>).
                    // Strip the trailing " (branch)" annotation; the path is
                    // everything before " (" (or the whole remainder).
                    let path_raw = parts.next().unwrap_or("").trim();
                    let path = path_raw.split(" (").next().unwrap_or(path_raw).trim();
                    let status_flag = match flag {
                        "-" => "uninitialized",
                        "+" => "out-of-date",
                        "U" => "conflict",
                        _ => "normal",
                    };
                    entries.push(crate::model::SubmoduleEntry {
                        path: path.to_string(),
                        url: urls.get(path).cloned(),
                        head: if sha.is_empty() {
                            None
                        } else {
                            Some(sha.to_string())
                        },
                        status: status_flag.to_string(),
                    });
                }
            }
        }
        // Include declared-but-not-cloned submodules.
        for (p, u) in &urls {
            if !entries.iter().any(|e| &e.path == p) {
                entries.push(crate::model::SubmoduleEntry {
                    path: p.clone(),
                    url: Some(u.clone()),
                    head: None,
                    status: "uninitialized".to_string(),
                });
            }
        }
        Ok(entries)
    }

    /// `git submodule update --init --recursive`
    pub async fn submodule_update(&self, repo_root: &Path) -> AppResult<GitOutput> {
        self.run_utf8(
            repo_root,
            &["submodule", "update", "--init", "--recursive"],
            true,
        )
        .await
    }

    /// `git submodule add <url> <path>`
    pub async fn submodule_add(
        &self,
        repo_root: &Path,
        url: &str,
        path: &str,
    ) -> AppResult<GitOutput> {
        // `protocol.file.allow=always`: git blocks file:// submodule clones by
        // default (CVE-2022-39253 hardening). The URL has already passed the
        // protocol whitelist; local file:// submodules are a valid workflow.
        //
        // 审计 G-04：`url`（args 索引 4）可含 `https://user:token@host`，必须声明
        // sensitive_args，避免 DEBUG/超时 WARN 日志把凭证写入磁盘。submodule add 内含
        // clone（网络操作），预算用 Network（300s）而非 Local，避免比原 complex=true(120s)
        // 更早误杀。
        self.run_utf8_with_sensitive(
            repo_root,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                url,
                path,
            ],
            GitCommandBudget::Network,
            &[4],
        )
        .await
    }

    /// `git remote add <name> <url>`
    pub async fn remote_add(
        &self,
        repo_root: &Path,
        name: &str,
        url: &str,
    ) -> AppResult<GitOutput> {
        // R6 修复（B13）：url 索引 3 可能含 user:token@host 凭证，声明 sensitive_args 脱敏
        self.run_utf8_with_sensitive(
            repo_root,
            &["remote", "add", name, url],
            GitCommandBudget::Local,
            &[3],
        )
        .await
    }

    /// `git remote rename <old> <new>`
    pub async fn remote_rename(
        &self,
        repo_root: &Path,
        old: &str,
        new: &str,
    ) -> AppResult<GitOutput> {
        self.run_utf8(repo_root, &["remote", "rename", old, new], false)
            .await
    }

    /// `git remote set-url <name> <url>`
    pub async fn remote_set_url(
        &self,
        repo_root: &Path,
        name: &str,
        url: &str,
    ) -> AppResult<GitOutput> {
        // R6 修复（B13）：url 索引 3 可能含 user:token@host 凭证，声明 sensitive_args 脱敏
        self.run_utf8_with_sensitive(
            repo_root,
            &["remote", "set-url", name, url],
            GitCommandBudget::Local,
            &[3],
        )
        .await
    }

    /// `git remote remove <name>`
    pub async fn remote_remove(&self, repo_root: &Path, name: &str) -> AppResult<GitOutput> {
        self.run_utf8(repo_root, &["remote", "remove", name], false)
            .await
    }

    /// Clean branch.<name>.remote entries pointing at a removed remote.
    pub async fn cleanup_branch_remote_refs(
        &self,
        repo_root: &Path,
        remote: &str,
    ) -> AppResult<()> {
        let out = self
            .run_utf8(
                repo_root,
                &["config", "--get-regexp", r"^branch\..*\.remote$"],
                false,
            )
            .await
            .ok();
        if let Some(out) = out {
            if out.success {
                for line in out.stdout.lines() {
                    let mut parts = line.splitn(2, ' ');
                    let key = parts.next().unwrap_or("").trim();
                    let val = parts.next().unwrap_or("").trim();
                    if val == remote && !key.is_empty() {
                        let _ = self
                            .run_utf8(repo_root, &["config", "--unset", key], false)
                            .await;
                    }
                }
            }
        }
        Ok(())
    }

    /// Delete a remote tag: `git push <remote> :refs/tags/<name>`
    pub async fn delete_remote_tag(
        &self,
        repo_root: &Path,
        remote: &str,
        tag: &str,
    ) -> AppResult<GitOutput> {
        let refspec = format!(":refs/tags/{tag}");
        self.run_utf8(repo_root, &["push", remote, &refspec], true)
            .await
    }

    /// Commit search: message/author via --grep/--author (--fixed-strings),
    /// hash via `<prefix> -1`. Returns entries plus has_more.
    pub async fn search(
        &self,
        repo_root: &Path,
        query: &str,
        search_type: &str,
        page: u32,
        per_page: u32,
    ) -> AppResult<crate::model::SearchResponse> {
        // Empty repo (no HEAD): empty result, not an error.
        let head_ok = self
            .run_utf8(repo_root, &["rev-parse", "--verify", "HEAD"], false)
            .await
            .map(|o| o.success)
            .unwrap_or(false);
        if !head_ok {
            return Ok(crate::model::SearchResponse {
                results: Vec::new(),
                has_more: false,
            });
        }
        let skip = (page.saturating_sub(1)) * per_page;
        let take = per_page + 1; // fetch one extra to compute has_more
        let mut args: Vec<String> = vec![];
        match search_type {
            "hash" => {
                // Validate hex prefix 7..40.
                if query.len() < 7
                    || query.len() > 40
                    || !query.chars().all(|c| c.is_ascii_hexdigit())
                {
                    return Err(AppError::bad_request("hash 搜索需为 7-40 位 hex 字符"));
                }
                // Hash search returns exactly one commit: `git log <prefix> -1`.
                // Do NOT combine with --max-count (it would override -1 and
                // list the whole reachable history).
                args.extend([
                    "log".into(),
                    query.to_string(),
                    "-1".into(),
                    "--pretty=format:%H%x09%P%x09%an%x09%ar%x09%s".into(),
                ]);
            }
            "author" => {
                if query.chars().count() < 3 {
                    return Err(AppError::bad_request("关键词至少 3 字符"));
                }
                args.extend([
                    "log".into(),
                    "--date-order".into(),
                    "--author".into(),
                    query.to_string(),
                    "--fixed-strings".into(),
                    "--regexp-ignore-case".into(),
                    format!("--skip={skip}"),
                    format!("--max-count={take}"),
                    "--pretty=format:%H%x09%P%x09%an%x09%ar%x09%s".into(),
                ]);
            }
            _ => {
                // message (default)
                if query.chars().count() < 3 {
                    return Err(AppError::bad_request("关键词至少 3 字符"));
                }
                args.extend([
                    "log".into(),
                    "--date-order".into(),
                    "--grep".into(),
                    query.to_string(),
                    "--fixed-strings".into(),
                    "--regexp-ignore-case".into(),
                    format!("--skip={skip}"),
                    format!("--max-count={take}"),
                    "--pretty=format:%H%x09%P%x09%an%x09%ar%x09%s".into(),
                ]);
            }
        }
        let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let out = self.run_utf8(repo_root, &arg_refs, false).await?;
        if !out.success {
            let msg = stderr_detail(&out);
            if msg.contains("ambiguous") {
                return Err(AppError::not_found("short object ID 有歧义"));
            }
            if msg.contains("unknown revision") {
                return Err(AppError::not_found("提交不存在"));
            }
            // 审计 G-08：读路径统一错误分类（保留 ambiguous/unknown revision 的 404 语义）
            return Err(classify_git_error(&out));
        }
        let mut results = Vec::new();
        for line in out.stdout.lines().filter(|l| !l.trim().is_empty()) {
            let mut parts = line.split('\t');
            let hash = parts.next().unwrap_or("").to_string();
            let parents = parts
                .next()
                .unwrap_or("")
                .split_whitespace()
                .map(|s| s.to_string())
                .collect();
            let author = parts.next().unwrap_or("").to_string();
            let rel = parts.next().unwrap_or("").to_string();
            let message = parts.next().unwrap_or("").to_string();
            if hash.is_empty() {
                continue;
            }
            results.push(crate::model::SearchEntry {
                hash: hash.clone(),
                short_hash: hash.chars().take(7).collect(),
                parents,
                author,
                relative_date: rel,
                message,
            });
            if results.len() as u32 >= per_page {
                break;
            }
        }
        let has_more = results.len() as u32 == per_page;
        Ok(crate::model::SearchResponse { results, has_more })
    }
}

/// Three-way diff producing alignment blocks. Each block is either "context"
/// (ours == theirs) or "conflict" (diverging sides). Line numbers are 1-based;
/// 0 means that side has no lines in the block (pure insertions/deletions).
/// P0-4：委托 `diff::algo::diff3_blocks`（唯一实现，避免双份 bug）。
pub(crate) fn diff3_blocks(
    base: &str,
    ours: &str,
    theirs: &str,
) -> Vec<crate::model::ConflictBlock> {
    // P0-4 修复：统一委托 `diff::algo::compare_lines_three_way`（公开算法入口，
    // 含 only_one_side_changed / both_sides_same 的正确 context 判定与阈值保护），
    // 避免旧实现 bug 双份存在，同时保证该算法入口被生产代码真实使用。
    use crate::diff::algo::{compare_lines_three_way, ThreeWayBlockType, ThreeWaySide};
    use crate::diff::model::ComparisonPolicy;
    let blocks = match compare_lines_three_way(base, ours, theirs, ComparisonPolicy::Default) {
        Ok(b) => b,
        Err(_) => return Vec::new(), // 超阈值：冲突视图降级为无块（前端回退原文三栏）
    };

    // 转换为 model::ConflictBlock，并回填 1-based 行号区间。
    // 游标按块顺序推进（算法保证块连续覆盖三侧）。
    let mut out = Vec::with_capacity(blocks.len());
    let (mut o_idx, mut t_idx, mut b_idx) = (0usize, 0usize, 0usize);
    for block in blocks {
        let block_type = match block.block_type {
            ThreeWayBlockType::Context => "context",
            ThreeWayBlockType::Conflict => "conflict",
        };
        // P0-A：把算法层的生效侧映射为字符串，供 reconstruct 正确取内容。
        let resolution_side = match block.resolution_side {
            Some(ThreeWaySide::Both) => Some("both".to_string()),
            Some(ThreeWaySide::Ours) => Some("ours".to_string()),
            Some(ThreeWaySide::Theirs) => Some("theirs".to_string()),
            None => None,
        };
        let o_len = block.ours.len();
        let t_len = block.theirs.len();
        let b_len = block.base.len();
        out.push(crate::model::ConflictBlock {
            block_type: block_type.to_string(),
            ours_start: if o_len == 0 { 0 } else { (o_idx + 1) as u32 },
            ours_end: (o_idx + o_len) as u32,
            theirs_start: if t_len == 0 { 0 } else { (t_idx + 1) as u32 },
            theirs_end: (t_idx + t_len) as u32,
            base_start: if b_len == 0 { 0 } else { (b_idx + 1) as u32 },
            base_end: (b_idx + b_len) as u32,
            ours: block.ours,
            theirs: block.theirs,
            base: block.base,
            resolution_side,
        });
        o_idx += o_len;
        t_idx += t_len;
        b_idx += b_len;
    }

    // 合并相邻 context 块以减少噪声（与原实现行为一致）。
    // P0-A：仅当两侧 context 的生效侧可合并时才合并——`ours` + `theirs` 合并后
    // 无单一侧能同时正确表达两段内容（会再次引入数据丢失），必须保留为两块。
    let mut merged: Vec<crate::model::ConflictBlock> = Vec::new();
    for block in out {
        if let Some(last) = merged.last_mut() {
            if last.block_type == "context" && block.block_type == "context" {
                if let Some(side) = merge_resolution_side(
                    last.resolution_side.as_deref(),
                    block.resolution_side.as_deref(),
                ) {
                    last.ours.extend(block.ours.clone());
                    last.theirs.extend(block.theirs.clone());
                    last.base.extend(block.base.clone());
                    last.ours_end = block.ours_end;
                    last.theirs_end = block.theirs_end;
                    last.base_end = block.base_end;
                    last.resolution_side = side.map(str::to_string);
                    continue;
                }
            }
        }
        merged.push(block);
    }
    merged
}

/// 合并两个相邻 context 块的生效侧；返回 `None` 表示不可合并。
///
/// - 相同生效侧 → 保持
/// - 任一侧为 `both`（三侧相同）→ 取另一侧（both 段在任一侧取值都正确）
/// - `ours` + `theirs` → 不可合并（无单一侧能同时正确表达）
fn merge_resolution_side(a: Option<&str>, b: Option<&str>) -> Option<Option<&'static str>> {
    match (a, b) {
        (Some(x), Some(y)) if x == y => match x {
            "both" => Some(Some("both")),
            "ours" => Some(Some("ours")),
            "theirs" => Some(Some("theirs")),
            _ => None,
        },
        (Some("both"), Some("ours")) | (Some("ours"), Some("both")) => Some(Some("ours")),
        (Some("both"), Some("theirs")) | (Some("theirs"), Some("both")) => Some(Some("theirs")),
        _ => None,
    }
}

/// Reconstruct file content from base/ours/theirs line arrays and per-block
/// choices. Each choice is (block_index, "ours"|"theirs"|"base"|"manual").
/// Blocks without an explicit choice default to keeping all three sides
/// concatenated in conflict-marker style (<<<<<<< / ======= / >>>>>>>) so the
/// user can still edit manually.
///
/// P0-A：context 块按 `resolution_side` 取实际生效侧，**绝不能只取 ours**——
/// 否则「仅 theirs 修改」的 context 块会被静默丢弃，落盘文件缺失对方改动。
pub(crate) fn reconstruct_from_choices(
    blocks: &[crate::model::ConflictBlock],
    choices: &[(usize, String, Option<String>)],
) -> String {
    // Build a lookup: block_index -> ("ours"|"theirs"|"base"|"manual", manual_text)
    use std::collections::HashMap;
    let mut choice_map: HashMap<usize, (String, Option<String>)> = HashMap::new();
    for (idx, choice, manual) in choices {
        choice_map.insert(*idx, (choice.clone(), manual.clone()));
    }
    let mut out: Vec<String> = Vec::new();
    for (i, block) in blocks.iter().enumerate() {
        if block.block_type == "context" {
            // P0-A：按 resolution_side 取实际生效侧，绝不只取 ours。
            match block.resolution_side.as_deref() {
                Some("theirs") => out.extend(block.theirs.clone()),
                Some("ours") | Some("both") => out.extend(block.ours.clone()),
                None => {
                    // 兼容旧数据 / 手工构造：context 块理论上必有生效侧，
                    // 缺省回退 ours（ours == theirs 时等价）。
                    debug_assert!(
                        block.ours == block.theirs || block.resolution_side.is_some(),
                        "context block without resolution_side must have ours == theirs"
                    );
                    out.extend(block.ours.clone());
                }
                _ => out.extend(block.ours.clone()),
            }
            continue;
        }
        match choice_map.get(&i) {
            Some((c, _)) if c == "ours" => out.extend(block.ours.clone()),
            Some((c, _)) if c == "theirs" => out.extend(block.theirs.clone()),
            Some((c, _)) if c == "base" => out.extend(block.base.clone()),
            Some((c, Some(m))) if c == "manual" => {
                for line in m.split('\n') {
                    out.push(line.to_string());
                }
            }
            _ => {
                // No choice: emit git conflict markers so the file remains
                // resolvable by a manual edit pass.
                out.push("<<<<<<< ours".to_string());
                out.extend(block.ours.clone());
                out.push("=======".to_string());
                out.extend(block.theirs.clone());
                out.push(">>>>>>> theirs".to_string());
            }
        }
    }
    // P2-1 修复：补尾随换行。修复前 `join("\n")` 输出无结尾 \n，
    // 导致 `git diff --cached` 出现 `\ No newline at end of file`，
    // 与 git 原生合并结果不一致。空内容（全部删除）保持为空串。
    if out.is_empty() {
        String::new()
    } else {
        let mut s = out.join("\n");
        s.push('\n');
        s
    }
}

#[cfg(test)]
mod conflict_reconstruct_tests {
    use super::*;
    use crate::model::ConflictBlock;

    /// 构造一个 context 块（1-based 行号，测试中不关心精确值）。
    fn context_block(
        base: &[&str],
        ours: &[&str],
        theirs: &[&str],
        side: Option<&str>,
    ) -> ConflictBlock {
        let to_vec = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        ConflictBlock {
            block_type: "context".to_string(),
            ours_start: 1,
            ours_end: ours.len() as u32,
            theirs_start: 1,
            theirs_end: theirs.len() as u32,
            base_start: 1,
            base_end: base.len() as u32,
            ours: to_vec(ours),
            theirs: to_vec(theirs),
            base: to_vec(base),
            resolution_side: side.map(str::to_string),
        }
    }

    /// P0-A 直接回归：仅 theirs 修改的 context 块必须取 theirs，而不是 ours。
    #[test]
    fn reconstruct_context_block_uses_theirs_when_only_theirs_changed() {
        let blocks = vec![context_block(&["l1"], &["l1"], &["Y"], Some("theirs"))];
        let out = reconstruct_from_choices(&blocks, &[]);
        assert_eq!(
            out, "Y\n",
            "仅 theirs 修改的 context 块必须保留 theirs，实际: {out:?}"
        );
    }

    /// 仅 ours 修改的 context 块取 ours。
    #[test]
    fn reconstruct_context_block_uses_ours_when_only_ours_changed() {
        let blocks = vec![context_block(&["l1"], &["X"], &["l1"], Some("ours"))];
        let out = reconstruct_from_choices(&blocks, &[]);
        assert_eq!(
            out, "X\n",
            "仅 ours 修改的 context 块应保留 ours，实际: {out:?}"
        );
    }

    /// 三侧相同的真 context 块取 ours（与 theirs 等价）。
    #[test]
    fn reconstruct_true_context_uses_ours() {
        let blocks = vec![context_block(&["l1"], &["l1"], &["l1"], Some("both"))];
        let out = reconstruct_from_choices(&blocks, &[]);
        assert_eq!(
            out,
            "l1
"
        );
    }

    /// 兼容旧数据：context 块无 resolution_side 且 ours == theirs 时回退 ours。
    #[test]
    fn reconstruct_context_without_side_falls_back_to_ours() {
        let blocks = vec![context_block(&["l1"], &["l1"], &["l1"], None)];
        let out = reconstruct_from_choices(&blocks, &[]);
        assert_eq!(
            out,
            "l1
"
        );
    }

    /// 端到端语义：context(theirs 改) + conflict(选 ours) 组合后两侧改动都保留。
    #[test]
    fn reconstruct_mixed_blocks_keeps_both_sides_changes() {
        let blocks = vec![
            // ours == base（ours 未改 l2），仅 theirs 改了 l2 → 必须保留 THEIRS2
            context_block(
                &["l1", "l2", "l3"],
                &["l1", "l2", "l3"],
                &["l1", "THEIRS2", "l3"],
                Some("theirs"),
            ),
            ConflictBlock {
                block_type: "conflict".to_string(),
                ours_start: 4,
                ours_end: 4,
                theirs_start: 4,
                theirs_end: 4,
                base_start: 4,
                base_end: 4,
                ours: vec!["OURS4".to_string()],
                theirs: vec!["THEIRS4".to_string()],
                base: vec!["l4".to_string()],
                resolution_side: None,
            },
            context_block(&["l5"], &["l5"], &["l5"], Some("both")),
        ];
        let out = reconstruct_from_choices(&blocks, &[(1, "ours".to_string(), None)]);
        // P2-1：输出含尾随换行，用 lines() 更准确
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(
            lines,
            vec!["l1", "THEIRS2", "l3", "OURS4", "l5"],
            "theirs 单侧修改不得丢失，实际: {out:?}"
        );
    }

    // ---- merge_resolution_side 分支覆盖 ----

    /// 相同生效侧可合并。
    #[test]
    fn merge_resolution_side_same_side_merges() {
        assert_eq!(
            merge_resolution_side(Some("both"), Some("both")),
            Some(Some("both"))
        );
        assert_eq!(
            merge_resolution_side(Some("ours"), Some("ours")),
            Some(Some("ours"))
        );
        assert_eq!(
            merge_resolution_side(Some("theirs"), Some("theirs")),
            Some(Some("theirs"))
        );
    }

    /// both + 单侧 → 取单侧（both 段任一侧取值都正确）。
    #[test]
    fn merge_resolution_side_both_with_one_side() {
        assert_eq!(
            merge_resolution_side(Some("both"), Some("ours")),
            Some(Some("ours"))
        );
        assert_eq!(
            merge_resolution_side(Some("ours"), Some("both")),
            Some(Some("ours"))
        );
        assert_eq!(
            merge_resolution_side(Some("both"), Some("theirs")),
            Some(Some("theirs"))
        );
        assert_eq!(
            merge_resolution_side(Some("theirs"), Some("both")),
            Some(Some("theirs"))
        );
    }

    /// ours + theirs 不可合并（否则再次丢数据）。
    #[test]
    fn merge_resolution_side_ours_and_theirs_not_mergeable() {
        assert_eq!(merge_resolution_side(Some("ours"), Some("theirs")), None);
        assert_eq!(merge_resolution_side(Some("theirs"), Some("ours")), None);
    }

    /// 任一侧缺失（None）不可合并；未知值不可合并。
    #[test]
    fn merge_resolution_side_none_or_unknown_not_mergeable() {
        assert_eq!(merge_resolution_side(None, Some("both")), None);
        assert_eq!(merge_resolution_side(Some("both"), None), None);
        assert_eq!(merge_resolution_side(Some("bogus"), Some("bogus")), None);
    }

    /// diff3_blocks 集成：同一文件里「仅 ours 改」与「仅 theirs 改」两段
    /// context 块各自按生效侧取内容，两侧改动都不丢失。
    #[test]
    fn diff3_blocks_keeps_ours_and_theirs_context_changes() {
        // base: a / mid / b；ours 改 a；theirs 改 b；mid 为共同锚点。
        let blocks = diff3_blocks("a\nmid\nb\n", "A\nmid\nb\n", "a\nmid\nB\n");
        let sides: Vec<Option<&str>> = blocks
            .iter()
            .filter(|b| b.block_type == "context")
            .map(|b| b.resolution_side.as_deref())
            .collect();
        assert!(
            sides.contains(&Some("ours")),
            "应存在仅 ours 修改的 context 块: {sides:?}"
        );
        assert!(
            sides.contains(&Some("theirs")),
            "应存在仅 theirs 修改的 context 块: {sides:?}"
        );
        let out = reconstruct_from_choices(&blocks, &[]);
        assert_eq!(out, "A\nmid\nB\n", "两侧单改都必须保留，实际: {out:?}");
    }
}

/// 行级暂存 CRLF 回归测试（审计 `05-阶段2VCS平台` F2-12 ③）。
///
/// 真实临时仓库 + 真实 `git apply --cached`，验证 `core.autocrlf=true` 工作区
/// （CRLF）上的行级暂存不会把 `\r` 写进 index blob。
#[cfg(test)]
mod line_staging_crlf_tests {
    use super::*;
    use std::path::Path;

    /// 运行 git（`CREATE_NO_WINDOW` 复用 process::executor 单一常量，不新增副本）。
    fn run_git(dir: &Path, args: &[&str]) -> std::process::Output {
        let mut cmd = std::process::Command::new("git");
        cmd.current_dir(dir)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            // 并行测试会临时设置 GIT_DIR 等变量（git_executor 环境清理测试），
            // 进程级 env 共享会让本测试的 git 指向错误仓库（实测 fatal: not a git
            // repository: '/nonexistent/path'）。显式清除，保证与生产 GitExecutor 一致。
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_OBJECT_DIRECTORY")
            .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            // 复用 process::executor 的唯一常量（审计 R10：不在测试里新增副本）
            use crate::process::executor::CREATE_NO_WINDOW;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd.output().expect("git 命令执行失败")
    }

    fn git_ok(dir: &Path, args: &[&str]) {
        let out = run_git(dir, args);
        assert!(
            out.status.success(),
            "git {:?} 失败: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// 建立 `core.autocrlf=true` 仓库：初始 LF 提交。
    fn setup_crlf_repo() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().expect("创建临时仓库目录");
        let root = tmp.path();
        git_ok(root, &["init", "-q"]);
        git_ok(root, &["config", "user.email", "test@example.com"]);
        git_ok(root, &["config", "user.name", "Heimdall Test"]);
        git_ok(root, &["config", "core.autocrlf", "true"]);
        git_ok(root, &["config", "commit.gpgsign", "false"]);
        std::fs::write(root.join("a.txt"), "line1\nline2\nline3\n").expect("写初始文件");
        git_ok(root, &["add", "a.txt"]);
        git_ok(root, &["commit", "-q", "-m", "init"]);
        tmp
    }

    /// 纯函数分支：参考侧 LF + 候选侧 CRLF → 候选侧转 LF。
    #[test]
    fn normalize_converts_crlf_when_reference_is_lf() {
        let out = normalize_worktree_side_for_index(b"a\nb\n", b"a\r\nb\r\n".to_vec());
        assert_eq!(out, b"a\nb\n");
    }

    /// 参考侧本身是 CRLF（仓库存 CRLF / -text 语义）→ 原样返回，不误改。
    #[test]
    fn normalize_keeps_crlf_when_reference_is_crlf() {
        let candidate = b"a\r\nb\r\n".to_vec();
        let out = normalize_worktree_side_for_index(b"a\r\nb\r\n", candidate.clone());
        assert_eq!(out, candidate);
    }

    /// 参考侧 LF + 候选侧 LF → 不变（无多余分配语义）。
    #[test]
    fn normalize_keeps_lf_unchanged() {
        let out = normalize_worktree_side_for_index(b"a\nb\n", b"a\nb\n".to_vec());
        assert_eq!(out, b"a\nb\n");
    }

    /// 混合候选：只转 CRLF，孤立 `\r` 保留（对齐 git crlf_to_lf）。
    #[test]
    fn normalize_preserves_lone_carriage_return() {
        let out = normalize_worktree_side_for_index(b"a\nb\n", b"a\rb\r\nc\n".to_vec());
        assert_eq!(out, b"a\rb\nc\n");
    }

    /// 真实仓库：CRLF 工作区行级 stage → index blob 为 LF，且文件不再残留 diff。
    ///
    /// 修复前：`+CHANGED\r` 写入 index → `git status` 仍显示 `MM`，且 index blob 含 `\r`。
    #[tokio::test]
    async fn line_stage_on_crlf_worktree_writes_lf_index_blob() {
        let tmp = setup_crlf_repo();
        let root = tmp.path();
        // Windows 编辑器保存后的形态：整文件 CRLF，第 2 行被改。
        std::fs::write(root.join("a.txt"), "line1\r\nCHANGED\r\nline3\r\n").expect("写 CRLF 文件");

        let executor = GitExecutor::new();
        let ranges = vec![crate::model::LineRange {
            side: Some("right".to_string()),
            from: 2,
            to: 2,
        }];
        executor
            .line_stage(root, "a.txt", "stage", &ranges)
            .await
            .expect("行级暂存应成功");

        // 1) index blob 必须是 LF（无 \r 残留）
        let blob = executor
            .run_utf8(root, &["show", ":0:a.txt"], false)
            .await
            .expect("git show");
        assert!(blob.success, "git show :0:a.txt 失败");
        assert_eq!(
            blob.stdout, "line1\nCHANGED\nline3\n",
            "index blob 必须是 LF（修复前会带 \\r）"
        );

        // 2) 暂存后工作区与 index 无差异（修复前 status 仍是 MM）。
        // 注意：必须用原始 git（继承仓库 core.autocrlf=true）而非 run_utf8——
        // run_utf8 注入 `-c core.autocrlf=false`，会把 CRLF 工作区与 LF index 判为差异。
        let status = run_git(root, &["status", "--porcelain=v1", "--", "a.txt"]);
        assert!(
            status.status.success(),
            "git status 失败: {}",
            String::from_utf8_lossy(&status.stderr)
        );
        let status_line = String::from_utf8_lossy(&status.stdout).trim().to_string();
        assert_eq!(
            status_line, "M  a.txt",
            "index 的修改已暂存（第一列 M）且工作区与 index 无差异（第二列空格）；\
             修复前为 \"MM a.txt\"（CLRF 写进 index 导致工作区仍显示修改）"
        );
    }
}

#[cfg(test)]
mod quote_path_tests {
    use super::unquote_git_path;

    #[test]
    fn unquotes_plain_and_windows_paths() {
        assert_eq!(unquote_git_path(".gitignore"), ".gitignore");
        assert_eq!(
            unquote_git_path(r#""D:\\Temp\\x\\global-ignore""#),
            concat!("D:", "\\", "Temp", "\\", "x", "\\", "global-ignore")
        );
    }

    #[test]
    fn unquotes_octal_encoded_unicode() {
        // "文" = UTF-8 E6 96 87 → git 引用为 \346\226\207
        assert_eq!(unquote_git_path(r#""\346\226\207.txt""#), "文.txt");
    }
}

// ============================================================================
// 3.4.12 提交签名 / 3.4.13 Push 预检 + Fetch 增强
// ============================================================================

/// 提交参数（3.4.12：支持 `-F <message-file>` 以采用 prepare-commit-msg 的修改，
/// 并支持按提交覆盖 `user.signingkey`）。
pub struct CommitSpec<'a> {
    /// 直接消息（`-m`）；与 `message_file` 二选一。
    pub message: Option<&'a str>,
    /// 消息文件（`-F`），用于 Hook 处理后消息。
    pub message_file: Option<&'a Path>,
    pub description: Option<&'a str>,
    pub amend: bool,
    pub fixup: Option<&'a str>,
    pub sign: bool,
    /// 本次提交覆盖 `user.signingkey`（不写入配置）。
    pub signing_key: Option<&'a str>,
    pub signoff: bool,
    pub no_verify: bool,
    /// 3.5.3 Modal Commit：本次提交覆盖作者（`姓名 <邮箱>`），不写入 git 配置。
    pub author: Option<&'a str>,
}

/// Push 预检的领先提交摘要（最多 50 条，另有 ahead_count 总数）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PushPreviewCommit {
    pub hash: String,
    pub short_hash: String,
    pub author: String,
    pub relative_date: String,
    pub subject: String,
}

/// Push 预检的大文件（> 50MB，出现在待推送对象中）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PushLargeFile {
    pub path: String,
    pub size: u64,
    pub oid: String,
}

/// Push 预检响应（`GET /repos/:id/push/preview`）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PushPreview {
    pub ahead_count: usize,
    pub ahead_commits: Vec<PushPreviewCommit>,
    pub large_files: Vec<PushLargeFile>,
    pub protected_branch: bool,
    pub requires_confirm: bool,
    /// 远程跟踪起点（`refs/remotes/<remote>/<branch>`）；新分支为 None。
    pub base: Option<String>,
    pub remote_branch_exists: bool,
    pub force_allowed: bool,
}

/// Fetch 选项（3.4.13：remote 与 all 互斥；prune/refspec 可选）。
#[derive(Debug, Clone, Default)]
pub struct FetchOptions {
    pub remote: Option<String>,
    pub all: bool,
    pub prune: bool,
    pub refspec: Option<String>,
}

/// 单个 ref 的 fetch 结果。
#[derive(Debug, Clone, serde::Serialize)]
pub struct FetchRefUpdate {
    pub remote: String,
    pub ref_name: String,
    pub old_hash: Option<String>,
    pub new_hash: Option<String>,
    /// new | updated | deleted
    pub kind: String,
}

/// 大文件阈值（50MB）。
pub const PUSH_LARGE_FILE_BYTES: u64 = 50 * 1024 * 1024;

fn zero_oid(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c == '0')
}

fn hash_or_none(s: &str) -> Option<String> {
    if s.is_empty() || zero_oid(s) {
        None
    } else {
        Some(s.to_string())
    }
}

/// 受保护分支匹配：精确 / `prefix/*` / `*suffix` / `*mid*`（仅首尾通配，够用且可预期）。
pub fn matches_protected_branch(branch: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|pattern| {
        let p = pattern.trim();
        if p.is_empty() {
            return false;
        }
        if let Some(prefix) = p.strip_suffix('*') {
            if let Some(suffix) = prefix.strip_prefix('*') {
                branch.contains(suffix)
            } else {
                branch.starts_with(prefix)
            }
        } else {
            branch == p
        }
    })
}

fn looks_like_signing_failure(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("gpg failed to sign")
        || lower.contains("gpg: signing failed")
        || lower.contains("failed to write commit object")
        || lower.contains("secret key")
        || lower.contains("signingkey")
        || lower.contains("pinentry")
        || lower.contains("passphrase")
        || lower.contains("ssh signing")
        || lower.contains("gpg.program")
}

/// 3.5.3：校验提交作者覆盖格式（`姓名 <邮箱>`）。
///
/// 规则（与 `git commit --author` 语法一致，但在前端可读的中文错误里先失败）：
/// - 非空、长度 ≤ 256（避免超长 argv / 日志污染）；
/// - 不含控制字符（换行会注入额外的 git 参数行）；
/// - 必须形如 `Name <email>`：name 非空、email 含 `@`、`>` 位于末尾；
/// - 拒绝以 `-` 开头的值（避免被 git 当成选项）。
/// 3.5.3 审查 M-03：提交参数组合校验（amend 与 fixup 互斥）。
///
/// 背景：`git commit --amend --fixup=<target>` 实测**不会报错**——git 静默按
/// fixup 提交（amend 被忽略，提交消息被丢弃）。工具窗 UI 已有互斥，但后端是
/// 所有调用方（UI / 脚本 / 未来的自动化）的唯一收口，必须同样拒绝非法组合，
/// 避免"用户以为在修正上次提交、实际生成一条 fixup"的语义错位。
pub fn validate_commit_options(amend: bool, fixup: Option<&str>) -> AppResult<()> {
    if amend && fixup.is_some() {
        return Err(AppError::bad_request(
            "不能同时指定 amend 与 fixup：请二选一（修正上次提交 / 生成 fixup 提交）",
        ));
    }
    Ok(())
}

pub fn validate_commit_author(author: &str) -> AppResult<&str> {
    let trimmed = author.trim();
    if trimmed.is_empty() {
        return Err(AppError::bad_request(
            "作者不能为空：请填写「姓名 <邮箱>」或留空使用默认作者",
        ));
    }
    if trimmed.chars().count() > 256 {
        return Err(AppError::bad_request("作者过长：请精简到 256 字符以内"));
    }
    if trimmed.starts_with('-') {
        return Err(AppError::bad_request(
            "作者格式无效：不能以 - 开头，请填写「姓名 <邮箱>」",
        ));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(AppError::bad_request(
            "作者不能包含换行或控制字符：请填写单行「姓名 <邮箱>」",
        ));
    }
    let Some(open) = trimmed.find('<') else {
        return Err(AppError::bad_request("作者格式无效：请填写「姓名 <邮箱>」"));
    };
    let Some(close) = trimmed.rfind('>') else {
        return Err(AppError::bad_request(
            "作者格式无效：邮箱缺少右尖括号，请填写「姓名 <邮箱>」",
        ));
    };
    if close <= open || close + 1 != trimmed.len() {
        return Err(AppError::bad_request(
            "作者格式无效：请填写「姓名 <邮箱>」（邮箱须在末尾的尖括号内）",
        ));
    }
    let name = trimmed[..open].trim();
    let email = trimmed[open + 1..close].trim();
    if name.is_empty() {
        return Err(AppError::bad_request(
            "作者姓名不能为空：请填写「姓名 <邮箱>」",
        ));
    }
    if !email.contains('@') || email.starts_with('@') || email.ends_with('@') {
        return Err(AppError::bad_request(
            "作者邮箱无效：请填写「姓名 <邮箱>」，邮箱需包含 @",
        ));
    }
    Ok(trimmed)
}

impl GitExecutor {
    /// 3.4.12：按 [`CommitSpec`] 提交（旧 [`commit_opts`] 保持为兼容包装）。
    pub async fn commit_spec(&self, repo_root: &Path, spec: &CommitSpec<'_>) -> AppResult<()> {
        validate_commit_options(spec.amend, spec.fixup)?;
        if spec.message_file.is_none() && spec.message.is_none() {
            return Err(AppError::bad_request("提交消息不能为空"));
        }
        let mut args: Vec<String> = Vec::new();
        if spec.sign {
            if let Some(key) = spec.signing_key {
                let key = key.trim();
                if key.is_empty() {
                    return Err(AppError::bad_request("signing_key 不能为空"));
                }
                // 仅本次命令生效：不修改用户仓库/全局配置。
                args.push("-c".to_string());
                args.push(format!("user.signingkey={key}"));
            }
        }
        args.push("commit".to_string());
        if spec.amend {
            args.push("--amend".to_string());
        }
        if let Some(target) = spec.fixup {
            if target.starts_with('-') || target.is_empty() {
                return Err(AppError::bad_request("fixup target commit is invalid"));
            }
            args.push("--fixup".to_string());
            args.push(target.to_string());
        } else if let Some(file) = spec.message_file {
            args.push("-F".to_string());
            args.push(file.to_string_lossy().to_string());
        } else if let Some(message) = spec.message {
            args.push("-m".to_string());
            args.push(message.to_string());
            if let Some(desc) = spec.description {
                if !desc.trim().is_empty() {
                    args.push("-m".to_string());
                    args.push(desc.to_string());
                }
            }
        }
        if let Some(author) = spec.author {
            // 先校验再拼参：非法值不得进入 argv（也避免把控制字符写进日志）。
            let author = validate_commit_author(author)?;
            args.push("--author".to_string());
            args.push(author.to_string());
        }
        if spec.sign {
            args.push("-S".to_string());
        }
        if spec.signoff {
            args.push("--signoff".to_string());
        }
        if spec.no_verify {
            args.push("--no-verify".to_string());
        }
        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let budget = if spec.sign {
            GitCommandBudget::Signing
        } else {
            GitCommandBudget::Local
        };
        let out = self.run_utf8_with_budget(repo_root, &refs, budget).await;
        let out = match out {
            Ok(out) => out,
            Err(err) => {
                if spec.sign && err.code() == "GIT_TIMEOUT" {
                    return Err(AppError::signing_timeout(
                        "签名提交超时（30s）：请确认 gpg/ssh 可非交互签名（pinentry/passphrase）",
                    ));
                }
                return Err(err);
            }
        };
        if out.success {
            return Ok(());
        }
        let stderr = stderr_detail(&out);
        let combined = format!("{} {}", stderr, out.stdout.trim());
        if spec.sign && looks_like_signing_failure(&combined) {
            return Err(crate::signing::classify_signing_error(&stderr));
        }
        let lower = combined.to_lowercase();
        let hook_signature = lower.contains("hook declined")
            || lower.contains(".git/hooks/")
            || lower.contains("pre-commit")
            || lower.contains("commit-msg")
            || lower.contains("prepare-commit-msg");
        let hook_silent_failure = !spec.no_verify
            && !lower.contains("fatal:")
            && !combined.trim().is_empty()
            && Self::has_git_hooks(repo_root);
        if hook_signature || hook_silent_failure {
            return Err(AppError::hook_failed(format!(
                "Git Hook rejected the commit: {}",
                combined.trim()
            )));
        }
        Err(classify_git_error(&out))
    }

    /// 3.4.13：Push 预检（领先 commit / 大文件 / 受保护分支）。
    ///
    /// 性能：4 个 git 子进程（rev-parse / rev-list count / log / rev-list objects+cat-file）。
    /// 本机单个子进程 ~170-250ms，故 <500ms 目标在 Windows 上受环境下限约束（见 verification）。
    pub async fn push_preview(
        &self,
        repo_root: &Path,
        remote: &str,
        branch: &str,
        protected: &[String],
    ) -> AppResult<PushPreview> {
        let remote_ref = format!("refs/remotes/{remote}/{branch}");
        let base = self
            .run_utf8(
                repo_root,
                &["rev-parse", "--verify", "--quiet", &remote_ref],
                false,
            )
            .await
            .ok()
            .filter(|o| o.success)
            .map(|o| o.stdout.trim().to_string())
            .filter(|s| !s.is_empty());
        let range = match &base {
            Some(b) => format!("{b}..{branch}"),
            None => branch.to_string(),
        };
        let count_out = self
            .run_utf8(repo_root, &["rev-list", "--count", &range], false)
            .await?;
        if !count_out.success {
            return Err(classify_git_error(&count_out));
        }
        let ahead_count: usize = count_out.stdout.trim().parse().unwrap_or(0);

        let log_out = self
            .run_utf8(
                repo_root,
                &[
                    "log",
                    "-n",
                    "50",
                    "--format=%H%x00%h%x00%an%x00%ar%x00%s",
                    &range,
                ],
                false,
            )
            .await?;
        let mut ahead_commits = Vec::new();
        if log_out.success {
            for line in log_out.stdout.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                let mut fields = line.split('\0');
                let hash = fields.next().unwrap_or("").to_string();
                if hash.is_empty() {
                    continue;
                }
                ahead_commits.push(PushPreviewCommit {
                    hash,
                    short_hash: fields.next().unwrap_or("").to_string(),
                    author: fields.next().unwrap_or("").to_string(),
                    relative_date: fields.next().unwrap_or("").to_string(),
                    subject: fields.next().unwrap_or("").to_string(),
                });
            }
        }

        // 大文件：一次 rev-list --objects + 一次 cat-file --batch-check（stdin 批处理）。
        let mut large_files: Vec<PushLargeFile> = Vec::new();
        let objects = self
            .run_utf8(repo_root, &["rev-list", "--objects", &range], false)
            .await?;
        if objects.success {
            let mut oid_to_path: Vec<(String, String)> = Vec::new();
            for line in objects.stdout.lines().take(20000) {
                let mut parts = line.splitn(2, ' ');
                let oid = parts.next().unwrap_or("").trim();
                let path = parts.next().unwrap_or("").trim();
                if oid.is_empty() || path.is_empty() {
                    continue;
                }
                oid_to_path.push((oid.to_string(), path.to_string()));
            }
            if !oid_to_path.is_empty() {
                let stdin = oid_to_path
                    .iter()
                    .map(|(oid, _)| oid.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
                    + "\n";
                if let Ok(sizes) = self
                    .run_utf8_with_stdin(
                        repo_root,
                        &["cat-file", "--batch-check"],
                        stdin.as_bytes(),
                        false,
                    )
                    .await
                {
                    let mut size_by_oid: std::collections::HashMap<&str, (u64, &str)> =
                        std::collections::HashMap::new();
                    for line in sizes.stdout.lines() {
                        let mut parts = line.split_whitespace();
                        let oid = parts.next().unwrap_or("");
                        let kind = parts.next().unwrap_or("");
                        let size = parts.next().and_then(|v| v.parse::<u64>().ok());
                        if let (false, Some(size)) = (oid.is_empty(), size) {
                            size_by_oid.insert(oid, (size, kind));
                        }
                    }
                    for (oid, path) in &oid_to_path {
                        if let Some((size, kind)) = size_by_oid.get(oid.as_str()) {
                            if *kind == "blob" && *size >= PUSH_LARGE_FILE_BYTES {
                                large_files.push(PushLargeFile {
                                    path: path.clone(),
                                    size: *size,
                                    oid: oid.clone(),
                                });
                            }
                        }
                    }
                }
            }
        }
        large_files.sort_by(|a, b| b.size.cmp(&a.size));
        large_files.truncate(100);

        let protected_branch = matches_protected_branch(branch, protected);
        Ok(PushPreview {
            ahead_count,
            ahead_commits,
            large_files,
            protected_branch,
            requires_confirm: protected_branch,
            base: base.clone(),
            remote_branch_exists: base.is_some(),
            force_allowed: base.is_some(),
        })
    }
}

// ============================================================================
// 3.4.14 历史重写补全 / 3.4.15 冲突增强
// ============================================================================

/// 3.4.15：检测文本中的冲突标记（行首 `<<<<<<<` / `|||||||` / `=======` / `>>>>>>>`）。
pub fn conflict_markers_remaining(content: &str) -> bool {
    content.lines().any(|line| {
        let l = line.trim_start();
        l.starts_with("<<<<<<<")
            || l.starts_with("|||||||")
            || l.starts_with("=======")
            || l.starts_with(">>>>>>>")
    })
}

impl GitExecutor {
    /// 3.4.15：未合并（冲突）文件数（`git ls-files -u` 去重路径）。
    pub async fn unmerged_count(&self, repo_root: &Path) -> AppResult<usize> {
        let out = self
            .run_utf8(repo_root, &["ls-files", "-u", "-z"], false)
            .await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        let mut paths = std::collections::HashSet::new();
        for record in out.stdout.split('\0') {
            if record.is_empty() {
                continue;
            }
            if let Some((_meta, path)) = record.split_once('\t') {
                paths.insert(path.to_string());
            }
        }
        Ok(paths.len())
    }

    /// 3.4.14：普通 rebase（无 todo 编辑），冲突时调用方负责返回 409。
    pub async fn rebase_plain(&self, repo_root: &Path, upstream: &str) -> AppResult<GitOutput> {
        if upstream.trim().is_empty() || upstream.starts_with('-') {
            return Err(AppError::bad_request("upstream 不能为空或以 - 开头"));
        }
        self.run_utf8(repo_root, &["rebase", upstream], true).await
    }

    /// 3.4.14：内存内 rebase 预览（只读、近似）。
    ///
    /// 算法（3 次子进程，100 commit 亦 <3s）：
    /// 1. `git merge-base <upstream> HEAD` 求分叉点；
    /// 2. `git diff --name-only <base> <upstream>` 得目标分支改动文件集合；
    /// 3. 一次 `git log --reverse --name-only` 取待重放 commit 及其改动文件；
    /// 4. 文件交集即“潜在冲突”（近似预览，不写 refs/index/worktree，不创建临时对象）。
    pub async fn rebase_preview(
        &self,
        repo_root: &Path,
        upstream: &str,
    ) -> AppResult<crate::model::RebasePreview> {
        if upstream.trim().is_empty() || upstream.starts_with('-') {
            return Err(AppError::bad_request("upstream 不能为空或以 - 开头"));
        }
        let verify = self
            .run_utf8(
                repo_root,
                &["rev-parse", "--verify", &format!("{upstream}^{{commit}}")],
                false,
            )
            .await?;
        if !verify.success {
            return Err(AppError::branch_not_found(format!(
                "起点引用不存在: {upstream}"
            )));
        }
        let base_out = self
            .run_utf8(repo_root, &["merge-base", upstream, "HEAD"], false)
            .await?;
        let base = if base_out.success {
            let b = base_out.stdout.trim();
            if b.is_empty() {
                None
            } else {
                Some(b.to_string())
            }
        } else {
            None
        };
        let Some(base_hash) = base.clone() else {
            // 无共同祖先（如 unrelated histories）：全部待重放、无法估计冲突。
            return Ok(crate::model::RebasePreview {
                upstream: upstream.to_string(),
                base: None,
                commits: Vec::new(),
                estimated_conflicts: Vec::new(),
                can_apply: false,
                approximate: true,
                total: 0,
            });
        };
        // 目标分支相对分叉点的改动文件
        let upstream_diff = self
            .run_utf8(
                repo_root,
                &["diff", "--name-only", &base_hash, upstream],
                false,
            )
            .await?;
        let upstream_files: std::collections::HashSet<String> = if upstream_diff.success {
            upstream_diff
                .stdout
                .lines()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        } else {
            std::collections::HashSet::new()
        };
        let range = format!("{upstream}..HEAD");
        let log = self
            .run_utf8(
                repo_root,
                &[
                    "log",
                    "--reverse",
                    "--topo-order",
                    "--no-merges",
                    "--name-only",
                    "--format=%x00%H%x00%s",
                    &range,
                ],
                false,
            )
            .await?;
        if !log.success {
            return Err(classify_git_error(&log));
        }
        let mut commits = Vec::new();
        let mut estimated: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        // 输出以 NUL 分段：["", hash, "subject\nfile1\nfile2...", "", hash, ...]
        let fields: Vec<&str> = log.stdout.split('\0').collect();
        let mut i = 0usize;
        while i < fields.len() {
            // 输出以 NUL 分段：空串、hash、subject+文件列表、空串……，空分段时仅前进一步。
            let hash = fields[i].trim();
            if hash.is_empty() {
                i += 1;
                continue;
            }
            let rest = fields.get(i + 1).copied().unwrap_or("");
            i += 2;
            if rest.trim().is_empty() {
                continue;
            }
            let mut lines = rest.split('\n');
            let subject = lines.next().unwrap_or("").trim().to_string();
            let mut conflicts_with: Vec<String> = Vec::new();
            for file in lines {
                let f = file.trim();
                if f.is_empty() {
                    continue;
                }
                if upstream_files.contains(f) {
                    conflicts_with.push(f.to_string());
                    estimated.insert(f.to_string());
                }
            }
            commits.push(crate::model::RebasePreviewCommit {
                old_hash: hash.to_string(),
                subject,
                action: "pick".to_string(),
                conflicts_with,
            });
        }
        let can_apply = estimated.is_empty();
        Ok(crate::model::RebasePreview {
            upstream: upstream.to_string(),
            base,
            total: commits.len(),
            commits,
            estimated_conflicts: estimated.into_iter().collect(),
            can_apply,
            approximate: true,
        })
    }

    /// 3.4.14：把任意顺序的 commit 选择归一化为 git 语义的旧→新（按 committer time）。
    pub async fn order_commits_old_to_new(
        &self,
        repo_root: &Path,
        commits: &[String],
    ) -> AppResult<Vec<String>> {
        if commits.is_empty() {
            return Ok(Vec::new());
        }
        let mut args: Vec<&str> = vec!["log", "--no-walk", "--format=%ct%x09%H"];
        args.extend(commits.iter().map(|s| s.as_str()));
        let out = self.run_utf8(repo_root, &args, false).await?;
        if !out.success {
            return Err(classify_git_error(&out));
        }
        let mut timed: Vec<(i64, usize, String)> = Vec::new();
        for (idx, line) in out.stdout.lines().enumerate() {
            let Some((ts, hash)) = line.split_once('\t') else {
                continue;
            };
            if let Ok(t) = ts.trim().parse::<i64>() {
                timed.push((t, idx, hash.trim().to_string()));
            }
        }
        if timed.is_empty() {
            // 无法解析时间（如 shallow/对象缺失）：保守保持输入顺序。
            return Ok(commits.to_vec());
        }
        timed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        // 同一秒创建的 commit（时间戳相同）无法用时间排序：用 topo-order 的祖先后代
        // 关系确定旧→新（一次 rev-list；该组通常只有 2 个提交）。
        let mut ordered: Vec<(i64, usize, String)> = Vec::with_capacity(timed.len());
        let mut idx = 0usize;
        while idx < timed.len() {
            let mut end = idx + 1;
            while end < timed.len() && timed[end].0 == timed[idx].0 {
                end += 1;
            }
            let mut group = timed[idx..end].to_vec();
            if group.len() > 1 && group.len() <= 16 {
                let mut args: Vec<&str> = vec!["rev-list", "--reverse", "--topo-order"];
                args.extend(group.iter().map(|(_, _, h)| h.as_str()));
                if let Ok(topo) = self.run_utf8(repo_root, &args, false).await {
                    if topo.success {
                        let pos: std::collections::HashMap<&str, usize> = topo
                            .stdout
                            .lines()
                            .filter(|l| !l.trim().is_empty())
                            .enumerate()
                            .map(|(i, l)| (l.trim(), i))
                            .collect();
                        group.sort_by_key(|(_, _, h)| {
                            pos.get(h.as_str()).copied().unwrap_or(usize::MAX)
                        });
                    }
                }
            }
            ordered.extend(group);
            idx = end;
        }
        Ok(ordered.into_iter().map(|(_, _, h)| h).collect())
    }

    /// 3.4.14：逐个 cherry-pick（用于返回已应用数量与冲突 commit）。
    pub async fn cherry_pick_one(&self, repo_root: &Path, hash: &str) -> AppResult<GitOutput> {
        if hash.trim().is_empty() || hash.starts_with('-') {
            return Err(AppError::bad_request("commit hash 无效"));
        }
        self.run_utf8(repo_root, &["cherry-pick", hash], true).await
    }

    /// 3.4.15：Skip 前展示将跳过的 commit（按操作类型读取 *_HEAD）。
    pub async fn skip_preview(&self, repo_root: &Path) -> serde_json::Value {
        let gitdir =
            crate::git::worktree_gitdir(repo_root).unwrap_or_else(|| repo_root.join(".git"));
        let (op, head_file) = if crate::git::is_rebase_in_progress(repo_root) {
            ("rebase", gitdir.join("REBASE_HEAD"))
        } else if gitdir.join("CHERRY_PICK_HEAD").exists() {
            ("cherry-pick", gitdir.join("CHERRY_PICK_HEAD"))
        } else if gitdir.join("REVERT_HEAD").exists() {
            ("revert", gitdir.join("REVERT_HEAD"))
        } else if gitdir.join("MERGE_HEAD").exists() {
            ("merge", gitdir.join("MERGE_HEAD"))
        } else {
            return serde_json::json!({ "op": null, "commit": null });
        };
        let hash = std::fs::read_to_string(&head_file)
            .ok()
            .map(|s| s.lines().next().unwrap_or("").trim().to_string())
            .filter(|s| !s.is_empty());
        let commit = match hash {
            Some(h) => {
                let subject = self
                    .run_utf8(repo_root, &["log", "-1", "--format=%s", &h], false)
                    .await
                    .ok()
                    .filter(|o| o.success)
                    .map(|o| o.stdout.trim().to_string())
                    .unwrap_or_default();
                serde_json::json!({ "hash": h, "subject": subject })
            }
            None => serde_json::Value::Null,
        };
        serde_json::json!({ "op": op, "commit": commit })
    }
    /// 解析 `git fetch --porcelain` 输出。
    fn parse_fetch_porcelain(
        stdout: &str,
        opts_remote: Option<&str>,
        opts_all: bool,
    ) -> AppResult<Vec<FetchRefUpdate>> {
        let mut updates = Vec::new();
        for line in stdout.lines() {
            let line = line.trim_end();
            if line.trim().is_empty() {
                continue;
            }
            let flag = line.chars().next().unwrap_or(' ');
            let rest = if matches!(flag, '*' | '+' | '-' | '=' | '!') {
                &line[1..]
            } else {
                line
            };
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() < 3 {
                continue;
            }
            let old_raw = parts[0];
            let new_raw = parts[1];
            let ref_name = parts[2].to_string();
            let (kind, old_hash, new_hash) =
                if flag == '-' || (zero_oid(new_raw) && !zero_oid(old_raw)) {
                    ("deleted", hash_or_none(old_raw), None)
                } else if flag == '*' || zero_oid(old_raw) {
                    ("new", None, hash_or_none(new_raw))
                } else {
                    ("updated", hash_or_none(old_raw), hash_or_none(new_raw))
                };
            if new_hash.is_none() && old_hash.is_none() {
                continue;
            }
            let remote = ref_name
                .strip_prefix("refs/remotes/")
                .and_then(|s| s.split('/').next())
                .map(|s| s.to_string())
                // N-2（D-20261216-04）：非 refs/remotes 前缀的 ref 回退到调用方
                // remote，再退 origin（--all 时标 "all"）——恢复 origin/main 旧
                // fetch_opts 的回退行为，替代会静默产出空串的 unwrap_or_default()。
                .or_else(|| opts_remote.map(str::to_string))
                .unwrap_or_else(|| {
                    if opts_all {
                        "all".to_string()
                    } else {
                        "origin".to_string()
                    }
                });
            updates.push(FetchRefUpdate {
                kind: kind.to_string(),
                old_hash,
                new_hash,
                ref_name,
                remote,
            });
        }
        Ok(updates)
    }

    /// 解析 `git push --porcelain` 输出为 PushOutcome。
    fn parse_push_porcelain(stdout: &str, stderr: &str) -> PushOutcome {
        let mut outcome = PushOutcome::default();
        for line in stdout.lines() {
            let line = line.trim();
            if line.is_empty() || line == "Done" || line.starts_with("To ") {
                continue;
            }
            if line.starts_with('!') {
                outcome.rejected = true;
            }
            if line.starts_with('+') || line.contains("forced update") {
                outcome.forced = true;
            }
            if line.starts_with('=')
                || line.starts_with('*')
                || line.starts_with('!')
                || line.starts_with('+')
                || line.starts_with('-')
            {
                outcome.refs.push(line.to_string());
                let mut cols = line.split('\t');
                let flag = cols.next().unwrap_or("").trim().to_string();
                let refspec = cols.next().unwrap_or("").trim();
                let summary = cols.next().unwrap_or("").trim().to_string();
                let (from, to) = refspec
                    .split_once(':')
                    .map(|(a, b)| (a.to_string(), b.to_string()))
                    .unwrap_or_else(|| (refspec.to_string(), String::new()));
                outcome.ref_updates.push(PushRefUpdate {
                    flag,
                    from,
                    to,
                    summary,
                });
            }
        }
        for line in stderr.lines() {
            let line = line.trim_end();
            if let Some(rest) = line.strip_prefix("remote:") {
                let rest = rest.trim();
                if !rest.is_empty() {
                    outcome.remote_messages.push(rest.to_string());
                }
            }
        }
        outcome
    }
}

#[cfg(test)]
mod commit_options_tests {
    use super::validate_commit_options;

    #[test]
    fn rejects_amend_combined_with_fixup() {
        // git 实测不会报错而是静默按 fixup 提交，因此必须在参数层拒绝
        assert!(validate_commit_options(true, Some("HEAD")).is_err());
        assert!(validate_commit_options(true, Some("abc1234")).is_err());
    }

    #[test]
    fn accepts_amend_or_fixup_alone() {
        assert!(validate_commit_options(true, None).is_ok());
        assert!(validate_commit_options(false, Some("HEAD")).is_ok());
        assert!(validate_commit_options(false, None).is_ok());
    }
}

#[cfg(test)]
mod commit_author_tests {
    use super::validate_commit_author;

    #[test]
    fn accepts_name_and_email() {
        let author = "Alice Doe <alice@example.com>";
        assert_eq!(validate_commit_author(author).expect("合法作者"), author);
        // 前后空白会被裁剪
        assert_eq!(
            validate_commit_author("  Bob <bob@example.com>  ").expect("合法作者"),
            "Bob <bob@example.com>"
        );
        // 姓名可含空格；邮箱允许 + / 子域
        assert!(validate_commit_author("Zhang San <z.san+git@mail.example.com>").is_ok());
        // 允许非 ASCII 姓名（中文）
        assert!(validate_commit_author("张三 <zhangsan@example.com>").is_ok());
    }

    #[test]
    fn rejects_empty_and_oversized() {
        assert!(validate_commit_author("").is_err());
        assert!(validate_commit_author("   ").is_err());
        let long = format!("{} <a@b.c>", "x".repeat(300));
        assert!(validate_commit_author(&long).is_err());
    }

    #[test]
    fn rejects_control_characters_and_option_like_values() {
        let nl = format!("Alice <a@b.c>{}--no-verify", '\n');
        assert!(validate_commit_author(&nl).is_err());
        let tab = format!("Alice{}<a@b.c>", '\t');
        assert!(validate_commit_author(&tab).is_err());
        assert!(validate_commit_author("--author=evil <a@b.c>").is_err());
    }

    #[test]
    fn rejects_malformed_shapes() {
        // 缺尖括号
        assert!(validate_commit_author("Alice a@b.c").is_err());
        // 缺右尖括号
        assert!(validate_commit_author("Alice <a@b.c").is_err());
        // 空姓名
        assert!(validate_commit_author(" <a@b.c>").is_err());
        // 邮箱无 @
        assert!(validate_commit_author("Alice <abc>").is_err());
        // email 以 @ 开头/结尾
        assert!(validate_commit_author("Alice <@b.c>").is_err());
        assert!(validate_commit_author("Alice <a@>").is_err());
        // 尖括号后还有内容（`>` 必须在末尾）
        assert!(validate_commit_author("Alice <a@b.c> extra").is_err());
        // 右尖括号在左尖括号之前
        assert!(validate_commit_author("Alice >a@b.c<").is_err());
    }
}

#[cfg(test)]
mod push_link_tests {
    use super::extract_pull_request_links;

    #[test]
    fn extracts_common_pull_request_links() {
        let messages = vec![
            "Create a pull request for 'feat' on GitHub by visiting: https://github.com/o/r/pull/new/feat".to_string(),
            "View merge request: https://gitlab.com/o/r/-/merge_requests/12.".to_string(),
            "no link here".to_string(),
        ];
        let links = extract_pull_request_links(&messages);
        assert_eq!(links.len(), 2);
        assert!(links[0].contains("/pull/new/feat"));
        assert!(links[1].ends_with("/merge_requests/12"));
    }
}

#[cfg(test)]
mod m3_pull_default_remote_tests {
    use super::{upstream_remote_from_abbrev, GitExecutor};

    #[test]
    fn abbrev_origin_main_yields_origin() {
        assert_eq!(
            upstream_remote_from_abbrev("origin/main").as_deref(),
            Some("origin")
        );
        assert_eq!(
            upstream_remote_from_abbrev("upstream/feature/x").as_deref(),
            Some("upstream")
        );
    }

    #[test]
    fn abbrev_detached_or_empty_yields_none() {
        assert!(upstream_remote_from_abbrev("HEAD").is_none());
        assert!(upstream_remote_from_abbrev("").is_none());
    }

    #[test]
    fn remote_auth_envs_carries_project_and_remote() {
        let envs = GitExecutor::remote_auth_envs("proj/m3-path", "workremote");
        assert_eq!(envs.len(), 2);
        assert_eq!(envs[0].0, "HEIMDALL_ASKPASS_PROJECT");
        assert_eq!(envs[0].1, "proj/m3-path");
        assert_eq!(envs[1].0, "HEIMDALL_ASKPASS_REMOTE");
        assert_eq!(envs[1].1, "workremote");
    }
}

#[cfg(test)]
mod n2_fetch_porcelain_remote_fallback_tests {
    use super::GitExecutor;

    #[test]
    fn non_refs_remotes_ref_falls_back_to_opts_remote_then_origin() {
        // 非 refs/remotes 前缀（如 refspec 直拉 tag refs/tags/v1）：
        // 回退到调用方 remote，缺省再退 origin（N-2 恢复旧 fetch_opts 行为）。
        let out = "!	3333333333333333333333333333333333333333	1111111111111111111111111111111111111111	refs/tags/v1";
        let with_opts = GitExecutor::parse_fetch_porcelain(out, Some("myremote"), false);
        assert_eq!(with_opts.unwrap()[0].remote, "myremote");
        let no_opts = GitExecutor::parse_fetch_porcelain(out, None, false);
        assert_eq!(no_opts.unwrap()[0].remote, "origin");
        let all_mode = GitExecutor::parse_fetch_porcelain(out, None, true);
        assert_eq!(all_mode.unwrap()[0].remote, "all");
    }

    #[test]
    fn refs_remotes_ref_keeps_parsed_remote() {
        // 常规 refs/remotes/<remote>/<branch> 仍按前缀解析 remote 名。
        let out = "*	0000000000000000000000000000000000000000	2222222222222222222222222222222222222222	refs/remotes/upstream/main";
        let updates = GitExecutor::parse_fetch_porcelain(out, Some("other"), false).unwrap();
        assert_eq!(updates[0].remote, "upstream");
    }
}

/// M-3（D-20261216-04）集成断言：pull_default 把 remote 绑定环境变量真正注入
/// git 子进程。
///
/// 机制：clone 一个 file:// bare 仓库并命名为非默认 remote（`workremote`），
/// 制造「本地有提交 + 远端有新提交」的真合并触发 post-merge hook；hook 把
/// 自身进程环境落盘。断言快照含 `HEIMDALL_ASKPASS_PROJECT` 与
/// `HEIMDALL_ASKPASS_REMOTE=workremote`（非 origin），证明 envs 注入与
/// upstream remote 名解析均真实生效。剥离 pull_default 的 envs 注入
/// （受控实验）后本断言变红。
#[cfg(test)]
mod m3_pull_default_env_injection_tests {
    use super::GitExecutor;
    use std::path::{Path, PathBuf};

    fn run_git(dir: &Path, args: &[&str]) {
        let mut cmd = std::process::Command::new("git");
        cmd.current_dir(dir)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .stdin(std::process::Stdio::null());
        #[cfg(target_os = "windows")]
        {
            use crate::process::spawn::CREATE_NO_WINDOW;
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let out = cmd.output().expect("spawn git");
        assert!(
            out.status.success(),
            "git {:?} 失败: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(tag: &str) -> TempDir {
        let dir =
            std::env::temp_dir().join(format!("heimdall-m3-pull-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }

    fn posix(path: &Path) -> String {
        path.to_string_lossy().replace('\\', "/")
    }

    #[tokio::test]
    async fn pull_default_injects_remote_binding_envs_into_git_process() {
        let base = temp_dir("env-dump");
        let root = base.0.clone();
        let src = root.join("src");
        let bare = root.join("bare.git");
        let repo_a = root.join("A");
        let repo_b = root.join("B");
        let dump = root.join("env-dump.txt");
        std::fs::create_dir_all(&src).expect("mkdir src");

        // 1) 种子仓库（file:// bare 链路，规避 credential 弹窗）
        run_git(&src, &["init", "-b", "main"]);
        run_git(&src, &["config", "user.email", "m3@test.local"]);
        run_git(&src, &["config", "user.name", "m3"]);
        std::fs::write(src.join("seed.txt"), "seed\n").expect("write seed");
        run_git(&src, &["add", "seed.txt"]);
        run_git(&src, &["commit", "-m", "seed"]);
        run_git(
            &src,
            &[
                "clone",
                "--bare",
                &format!("file:///{}", posix(&src)),
                &posix(&bare),
            ],
        );

        // 2) A：远端故意命名为 workremote（非 origin）→ upstream 解析出的 remote 名必须等于它
        run_git(
            &root,
            &[
                "clone",
                "--origin",
                "workremote",
                &format!("file:///{}", posix(&bare)),
                &posix(&repo_a),
            ],
        );
        run_git(&repo_a, &["config", "user.email", "a@test.local"]);
        run_git(&repo_a, &["config", "user.name", "A"]);
        run_git(&repo_a, &["config", "core.editor", "true"]); // 防 merge 编辑器挂起

        // 3) B：推一个新提交到 bare（远端前进）
        run_git(
            &root,
            &[
                "clone",
                &format!("file:///{}", posix(&bare)),
                &posix(&repo_b),
            ],
        );
        run_git(&repo_b, &["config", "user.email", "b@test.local"]);
        run_git(&repo_b, &["config", "user.name", "B"]);
        std::fs::write(repo_b.join("b.txt"), "b\n").expect("write b");
        run_git(&repo_b, &["add", "b.txt"]);
        run_git(&repo_b, &["commit", "-m", "b"]);
        run_git(&repo_b, &["push", "origin", "main"]);

        // 4) A：本地另一提交 → pull 必为真合并，post-merge hook 必触发
        std::fs::write(repo_a.join("a.txt"), "a\n").expect("write a");
        run_git(&repo_a, &["add", "a.txt"]);
        run_git(&repo_a, &["commit", "-m", "a"]);
        let hooks = repo_a.join(".git").join("hooks");
        std::fs::create_dir_all(&hooks).expect("mkdir hooks");
        // hook 内容仅 LF 行尾（sh 解释器不接受 CRLF shebang）
        let hook = format!("#!/bin/sh\nenv > \"{}\"\n", posix(&dump));
        std::fs::write(hooks.join("post-merge"), hook.as_bytes()).expect("write hook");

        // 5) 被测路径：pull_default（upstream 主路径）注入 envs
        let git = GitExecutor::new();
        git.pull_default(&repo_a, None, "proj/m3-path")
            .await
            .expect("pull_default 应成功（file:// 远端无认证需求）");

        // 6) 断言 env 快照：remote 绑定变量已进入 git 子进程环境
        let dumped = std::fs::read_to_string(&dump).expect("post-merge hook 应落盘 env 快照");
        let lines: Vec<&str> = dumped.lines().collect();
        assert!(
            lines
                .iter()
                .any(|l| *l == "HEIMDALL_ASKPASS_PROJECT=proj/m3-path"),
            "env 快照缺 HEIMDALL_ASKPASS_PROJECT（剥离 envs 注入时本断言变红）"
        );
        assert!(
            lines
                .iter()
                .any(|l| *l == "HEIMDALL_ASKPASS_REMOTE=workremote"),
            "env 快照 HEIMDALL_ASKPASS_REMOTE 应为 workremote（upstream 解析），实际:\n{dumped}"
        );
    }
}

/// L6（遗留交付审查 MINOR-4）集成断言：push_with_auth 成功路径提取 PR/MR 链接。
///
/// 机制：file:// bare 仓库的 pre-receive hook 输出会被 receive-pack 以
/// `remote:` 前缀回传给 push 方——与真实 GitHub 服务端推送时输出的
/// `remote: Create a pull request ...` 走完全相同的 stderr 链路。断言
/// `outcome.pull_request_links` 含 hook 注入的链接；剥离 push_with_auth 的
/// extract_pull_request_links 接线（受控实验）后本断言变红。
#[cfg(test)]
mod l6_push_with_auth_link_tests {
    use super::GitExecutor;
    use std::path::{Path, PathBuf};

    fn run_git(dir: &Path, args: &[&str]) {
        let mut cmd = std::process::Command::new("git");
        cmd.current_dir(dir)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .stdin(std::process::Stdio::null());
        #[cfg(target_os = "windows")]
        {
            use crate::process::spawn::CREATE_NO_WINDOW;
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let out = cmd.output().expect("spawn git");
        assert!(
            out.status.success(),
            "git {:?} 失败: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(tag: &str) -> TempDir {
        let dir =
            std::env::temp_dir().join(format!("heimdall-l6-push-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }

    fn posix(path: &Path) -> String {
        path.to_string_lossy().replace('\\', "/")
    }

    #[tokio::test]
    async fn push_with_auth_extracts_remote_hook_pr_link() {
        let base = temp_dir("link");
        let root = base.0.clone();
        let seed = root.join("seed");
        let bare = root.join("bare.git");
        let repo = root.join("work");
        std::fs::create_dir_all(&seed).expect("mkdir seed");

        // 1) 种子仓库（file:// bare 链路，规避 credential 弹窗）
        run_git(&seed, &["init", "-b", "main"]);
        run_git(&seed, &["config", "user.email", "l6@test.local"]);
        run_git(&seed, &["config", "user.name", "l6"]);
        std::fs::write(seed.join("seed.txt"), "seed\n").expect("write seed");
        run_git(&seed, &["add", "seed.txt"]);
        run_git(&seed, &["commit", "-m", "seed"]);
        run_git(
            &root,
            &[
                "clone",
                "--bare",
                &format!("file:///{}", posix(&seed)),
                &posix(&bare),
            ],
        );

        // 2) bare 端 pre-receive hook 输出 PR 链接提示——receive-pack 会把
        //    hook 输出以 remote: 前缀回传给 push 方（与 GitHub 服务端
        //    remote: Create a pull request ... 同链路）。hook 仅 LF 行尾
        //    （sh 解释器不接受 CRLF shebang）。
        let hooks = bare.join("hooks");
        std::fs::create_dir_all(&hooks).expect("mkdir hooks");
        let hook = "#!/bin/sh\necho \"Create a pull request for 'feat' on GitHub by visiting: https://github.com/o/r/pull/new/feat\"\n";
        std::fs::write(hooks.join("pre-receive"), hook.as_bytes()).expect("write hook");

        // 3) 工作仓库：新提交（up-to-date 推送不触发 pre-receive）
        run_git(
            &root,
            &["clone", &format!("file:///{}", posix(&bare)), &posix(&repo)],
        );
        run_git(&repo, &["config", "user.email", "w@test.local"]);
        run_git(&repo, &["config", "user.name", "W"]);
        std::fs::write(repo.join("w.txt"), "w\n").expect("write w");
        run_git(&repo, &["add", "w.txt"]);
        run_git(&repo, &["commit", "-m", "w"]);

        // 4) 被测路径：push_with_auth（多账户鉴权版 push）
        let git = GitExecutor::new();
        let outcome = git
            .push_with_auth(&repo, "origin", "main", false, "proj/l6-path")
            .await
            .expect("push_with_auth 应成功（file:// 远端无认证需求）");

        // 5) 断言：hook 注入的 PR 链接已被提取进 PushOutcome（剥离
        //    push_with_auth 的 extract_pull_request_links 接线时本断言变红）
        assert!(
            outcome
                .pull_request_links
                .iter()
                .any(|l| l.contains("/pull/new/feat")),
            "pull_request_links 应含 hook 注入的链接，实际: {:?}（remote_messages: {:?}）",
            outcome.pull_request_links,
            outcome.remote_messages
        );
    }
}
