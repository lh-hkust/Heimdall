//! 3.4.1 Git4Idea 命令框架——GitCommandRunnerExt trait + LogCommitEntry
//!
//! 本 crate 为 Heimdall VCS 平台抽象层建立 Git4Idea 命令框架：
//! - `GitCommandRunnerExt` trait：扩展 `git_repo::GitCommandRunner`（只读探测）增加 `log_stream` 流式读取
//! - `LogCommitEntry`：log 命令返回的 commit 数据模型（git-cmd 独立类型，backend adapter 负责转换）
//!
//! 依赖反转（D2）：`git-cmd` 不能依赖 `backend`（backend 依赖 `git-cmd`），
//! 通过 `GitCommandRunnerExt` trait 抽象解耦，backend `GitExecutor` 实现该 trait。
//!
//! 关键约束：
//! - 所有方法为 `async fn`（tokio current_thread 兼容）
//! - `log_stream` 流式读取使用 `tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `yield_now`
//!   （避免大仓库阻塞 reactor，vcslog-framework D15 P0 风险）
//!
//! 注：写操作（stage/commit/push 等）由 backend 直接调用 `GitExecutor` 固有方法 + `refresh_state_after_command`
//! （`backend/src/api.rs`），不经本 trait。本 trait 仅承载 `log_stream` 流式读取（被 `GitLogProvider` 调用）。

use std::path::Path;
use std::pin::Pin;

use async_trait::async_trait;
use futures::stream::Stream;
use serde::{Deserialize, Serialize};

use git_repo::GitCommandRunner;

/// log 命令返回的 commit 数据模型（git-cmd 独立类型，backend adapter 负责与 `CommitEntry` 转换）。
///
/// 字段对齐既有 `backend/src/model.rs::CommitEntry`（向后兼容）：
/// - `hash`：完整 commit hash
/// - `short_hash`：前 7 位短 hash
/// - `parents`：父 commit hash 列表（merge commit 有 2+ 个）
/// - `author`：作者名
/// - `date`：提交日期（相对时间字符串，如 "2 days ago"）
/// - `relative_date`：相对日期（与 `date` 一致，保留字段兼容）
/// - `message`：commit 主题（subject，首行）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LogCommitEntry {
    pub hash: String,
    pub short_hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub date: String,
    pub relative_date: String,
    pub message: String,
}

/// GitCommandRunnerExt trait：扩展 `GitCommandRunner`（只读探测）增加 `log_stream` 流式读取。
///
/// 依赖反转（D2）：`git-cmd` 定义 trait，backend `GitExecutor` 实现该 trait（`backend/src/git_cmd_adapter.rs`）。
///
/// # 流式读取（D6）
///
/// `log_stream` 返回 `Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String>> + Send>>`，
/// 使用 `tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `yield_now` 流式读取，
/// 避免大仓库（10000+ commit）一次性 `read_to_string` 阻塞 reactor（vcslog-framework D15 P0 风险）。
///
/// # 错误类型
///
/// trait 方法返回 `Result<T, String>`（与 `GitCommandRunner` 一致），backend adapter 将 `AppError`
/// 转换为 `String`（`AppError::to_string()`），保持 trait 跨 crate 独立（不依赖 backend `AppError`）。
///
/// 注：写操作（stage/commit/push 等）不经本 trait——backend 直接调 `GitExecutor` 固有方法 +
/// `refresh_state_after_command`（`backend/src/api.rs`）。本 trait 仅承载 `log_stream` 流式读取。
#[async_trait]
pub trait GitCommandRunnerExt: GitCommandRunner {
    /// `git log --pretty=format:...` 流式读取（D6 流式改造，避免大仓库阻塞 reactor）。
    ///
    /// 返回 `Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String>> + Send>>`，
    /// 调用方通过 `StreamExt::next` 逐行消费，每行 yield 让出 reactor。
    ///
    /// 命令参数复用既有 `GitExecutor::log`（`backend/src/git.rs:1276`）：
    /// `log --pretty=format:%H%x09%P%x09%an%x09%ar%x09%s --skip <skip> --max-count <per_page>`
    ///
    /// 流式实现：`tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `yield_now`，
    /// 禁止 `std::process::Command` 或一次性 `read_to_string`（P0 风险，vcslog-framework D15）。
    fn log_stream(
        &self,
        repo_root: &Path,
        page: u32,
        per_page: u32,
    ) -> Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String>> + Send + '_>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_log_commit_entry_fields() {
        // 验证 LogCommitEntry 字段完整性（向后兼容 CommitEntry 结构）
        let entry = LogCommitEntry {
            hash: "abc123def456".to_string(),
            short_hash: "abc123d".to_string(),
            parents: vec!["parent1".to_string()],
            author: "Alice".to_string(),
            date: "2 days ago".to_string(),
            relative_date: "2 days ago".to_string(),
            message: "fix: test commit".to_string(),
        };
        assert_eq!(entry.hash, "abc123def456");
        assert_eq!(entry.short_hash, "abc123d");
        assert_eq!(entry.parents.len(), 1);
        assert_eq!(entry.author, "Alice");
        assert_eq!(entry.message, "fix: test commit");
    }

    #[test]
    fn test_log_commit_entry_serde() {
        // 验证 LogCommitEntry 可序列化/反序列化（JSON 兼容）
        let entry = LogCommitEntry {
            hash: "abc123".to_string(),
            short_hash: "abc123".to_string(),
            parents: vec![],
            author: "Bob".to_string(),
            date: "1 hour ago".to_string(),
            relative_date: "1 hour ago".to_string(),
            message: "feat: new feature".to_string(),
        };
        let json = serde_json::to_string(&entry).expect("序列化失败");
        let deserialized: LogCommitEntry = serde_json::from_str(&json).expect("反序列化失败");
        assert_eq!(entry, deserialized);
    }
}
