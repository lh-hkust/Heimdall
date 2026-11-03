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
/// # 字段说明（D2 决策：NUL 分隔 11 字段）
///
/// 既有 5 字段（向后兼容 `backend/src/model.rs::CommitEntry`）：
/// - `hash`：完整 commit hash
/// - `short_hash`：前 7 位短 hash
/// - `parents`：父 commit hash 列表（merge commit 有 2+ 个）
/// - `author`：作者名
/// - `date`：提交日期（相对时间字符串，如 "2 days ago"，对齐既有 `CommitEntry.date`）
/// - `relative_date`：相对日期（与 `date` 一致，保留字段兼容）
/// - `message`：commit 主题（subject，首行）
///
/// 新增 6 字段（3.4.2 Git Log 集成，D2 决策）：
/// - `author_email`：作者邮箱（`%ae`）
/// - `committer`：提交者名（`%cn`）
/// - `committer_email`：提交者邮箱（`%ce`）
/// - `commit_time`：提交时间（epoch 秒，`%ct`）——修复 MVP `timestamp=0` 占位
/// - `body`：commit body（`%B`，含 subject + 正文）
/// - `decoration`：ref 装饰原始输出（`%D`，如 `HEAD -> main, tag: v1.0, origin/main`）
///
/// # 核心假设（D2 P0 约束）
///
/// git 内部 commit object 不允许 NUL（`\x00`）与 RS（`\x1e`）字符，`%B` 不会输出 NUL/RS。
/// 解析器按 NUL 分隔字段、RS 分隔 commit。该假设须由单测验证（参考 brief「P0 解析约束」）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LogCommitEntry {
    // ---- 既有字段（向后兼容 `CommitEntry`）----
    pub hash: String,
    pub short_hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub date: String,
    pub relative_date: String,
    pub message: String,
    // ---- 新增字段（D2 决策：3.4.2 Git Log 集成）----
    /// 作者邮箱（`%ae`）。
    pub author_email: String,
    /// 提交者名（`%cn`）。
    pub committer: String,
    /// 提交者邮箱（`%ce`）。
    pub committer_email: String,
    /// 提交时间（epoch 秒，`%ct`）——修复 MVP `timestamp=0` 占位。
    pub commit_time: i64,
    /// commit body（`%B`，含 subject + 正文）。
    pub body: String,
    /// ref 装饰原始输出（`%D`，如 `HEAD -> main, tag: v1.0, origin/main`）。
    pub decoration: String,
}

impl LogCommitEntry {
    /// 兼容构造：仅指定既有 7 字段，新增 6 字段用空/0 填充（向后兼容旧调用点）。
    pub fn legacy(
        hash: String,
        short_hash: String,
        parents: Vec<String>,
        author: String,
        date: String,
        relative_date: String,
        message: String,
    ) -> Self {
        Self {
            hash,
            short_hash,
            parents,
            author,
            date,
            relative_date,
            message,
            author_email: String::new(),
            committer: String::new(),
            committer_email: String::new(),
            commit_time: 0,
            body: String::new(),
            decoration: String::new(),
        }
    }
}

/// `log_stream` 使用的 `--pretty=format` 格式串（D2 决策）。
///
/// 11 字段按 NUL（`%x00`）分隔，commit 之间按 RS（`%x1e`）分隔：
/// `%H%x00%P%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%s%x00%B%x00%D%x1e`
///
/// 字段顺序：
/// 1. `%H` 完整 commit hash
/// 2. `%P` 父 commit hash 列表（空格分隔）
/// 3. `%an` 作者名
/// 4. `%ae` 作者邮箱
/// 5. `%at` 作者时间（epoch 秒）
/// 6. `%cn` 提交者名
/// 7. `%ce` 提交者邮箱
/// 8. `%ct` 提交者时间（epoch 秒）
/// 9. `%s` commit 主题（subject，首行）
/// 10. `%B` commit body（含 subject + 正文）
/// 11. `%D` ref 装饰（如 `HEAD -> main, tag: v1.0`）
///
/// 固化 `--no-color`（避免颜色码污染 NUL 分隔解析）。不使用 `--no-pager`——它是 git 全局选项
/// （须在 `git` 后、`log` 前，如 `git --no-pager log`），放在 `log` 后会被 git 拒为
/// `fatal: unrecognized argument`；git log 在子进程无 TTY 时默认不分页。
pub const LOG_STREAM_FORMAT: &str =
    "--pretty=format:%H%x00%P%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%s%x00%B%x00%D%x1e";

/// NUL 分隔符（字段间）。
pub const NUL_SEP: char = '\x00';
/// RS 分隔符（commit 间）。
pub const RS_SEP: char = '\x1e';

/// 字段数（11）。
pub const LOG_FIELD_COUNT: usize = 11;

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
    /// 命令格式（D2 决策）：`log --pretty=format:%H%x00%P%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%s%x00%B%x00%D%x1e --no-color --skip <skip> --max-count <per_page>`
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
        // 验证 LogCommitEntry 字段完整性（向后兼容 CommitEntry 结构 + 新增 6 字段）
        let entry = LogCommitEntry {
            hash: "abc123def456".to_string(),
            short_hash: "abc123d".to_string(),
            parents: vec!["parent1".to_string()],
            author: "Alice".to_string(),
            date: "2 days ago".to_string(),
            relative_date: "2 days ago".to_string(),
            message: "fix: test commit".to_string(),
            author_email: "alice@example.com".to_string(),
            committer: "Alice".to_string(),
            committer_email: "alice@example.com".to_string(),
            commit_time: 1700000000,
            body: "fix: test commit\n\nDetailed body.".to_string(),
            decoration: "HEAD -> main, tag: v1.0".to_string(),
        };
        assert_eq!(entry.hash, "abc123def456");
        assert_eq!(entry.short_hash, "abc123d");
        assert_eq!(entry.parents.len(), 1);
        assert_eq!(entry.author, "Alice");
        assert_eq!(entry.message, "fix: test commit");
        assert_eq!(entry.author_email, "alice@example.com");
        assert_eq!(entry.committer, "Alice");
        assert_eq!(entry.committer_email, "alice@example.com");
        assert_eq!(entry.commit_time, 1700000000);
        assert_eq!(entry.decoration, "HEAD -> main, tag: v1.0");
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
            author_email: "bob@example.com".to_string(),
            committer: "Bob".to_string(),
            committer_email: "bob@example.com".to_string(),
            commit_time: 1700000000,
            body: "feat: new feature".to_string(),
            decoration: String::new(),
        };
        let json = serde_json::to_string(&entry).expect("序列化失败");
        let deserialized: LogCommitEntry = serde_json::from_str(&json).expect("反序列化失败");
        assert_eq!(entry, deserialized);
    }

    #[test]
    fn test_legacy_constructor_defaults_new_fields() {
        // legacy 构造器：新增 6 字段用空/0 填充，向后兼容旧调用点
        let entry = LogCommitEntry::legacy(
            "abc123".to_string(),
            "abc123".to_string(),
            vec![],
            "Bob".to_string(),
            "1 hour ago".to_string(),
            "1 hour ago".to_string(),
            "feat: new feature".to_string(),
        );
        assert_eq!(entry.author_email, "");
        assert_eq!(entry.committer, "");
        assert_eq!(entry.committer_email, "");
        assert_eq!(entry.commit_time, 0);
        assert_eq!(entry.body, "");
        assert_eq!(entry.decoration, "");
    }

    #[test]
    fn test_format_string_constants() {
        // D2 决策：格式串含 11 字段（10 个 %x00 + 1 个 %x1e）
        let nul_count = LOG_STREAM_FORMAT.matches("%x00").count();
        let rs_count = LOG_STREAM_FORMAT.matches("%x1e").count();
        assert_eq!(nul_count, LOG_FIELD_COUNT - 1, "应有 10 个 NUL 分隔符");
        assert_eq!(rs_count, 1, "应有 1 个 RS 分隔符");
        // 格式串含 %H %P %an %ae %at %cn %ce %ct %s %B %D
        for placeholder in ["%H", "%P", "%an", "%ae", "%at", "%cn", "%ce", "%ct", "%s", "%B", "%D"] {
            assert!(
                LOG_STREAM_FORMAT.contains(placeholder),
                "格式串应含 {}",
                placeholder
            );
        }
    }
}
