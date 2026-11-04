//! 3.4.1 Git4Idea 命令框架——GitCommandRunnerExt trait + LogCommitEntry
//!
//! 本 crate 为 Heimdall VCS 平台抽象层建立 Git4Idea 命令框架：
//! - `GitCommandRunnerExt` trait：扩展 `git_repo::GitCommandRunner`（只读探测）增加 `log_stream` 流式读取
//! - `LogCommitEntry`：log 命令返回的 commit 数据模型（git-cmd 独立类型，backend adapter 负责转换）
//! - `relative_time`：epoch 秒 → 中文相对时间（`api.rs` / `git.rs` / adapter 共用的唯一实现）
//! - `LogStreamError`：流式读取错误分类（timeout / io / parse / child-failed），供上层映射 504/500
//!
//! 依赖反转（D2）：`git-cmd` 不能依赖 `backend`（backend 依赖 git-cmd），
//! 通过 `GitCommandRunnerExt` trait 抽象解耦，backend `GitExecutor` 实现该 trait。
//!
//! 关键约束：
//! - 所有方法为 `async fn`（tokio current_thread 兼容）
//! - `log_stream` 流式读取使用 `tokio::process::Command` + 字节流解析 + 每块 `yield_now`
//!   （避免大仓库阻塞 reactor，vcslog-framework D15 P0 风险）
//!
//! 注：写操作（stage/commit/push 等）由 backend 直接调用 `GitExecutor` 固有方法 + `refresh_state_after_command`
//! （`backend/src/api.rs`），不经本 trait。本 trait 仅承载 `log_stream` 流式读取（被 `GitLogProvider` 调用）。

use std::fmt;
use std::path::Path;
use std::pin::Pin;

use async_trait::async_trait;
use futures::stream::Stream;
use serde::{Deserialize, Serialize};

use git_repo::GitCommandRunner;

/// commit message body 上限（64KB），超限截断（P0 解析约束）。
pub const MAX_BODY_BYTES: usize = 64 * 1024;

/// log 命令返回的 commit 数据模型（git-cmd 独立类型，backend adapter 负责与 `CommitEntry` 转换）。
///
/// # 字段说明（D2 决策：NUL 分隔 12 字段）
///
/// 既有字段（向后兼容 `backend/src/model.rs::CommitEntry`）：
/// - `hash`：完整 commit hash
/// - `short_hash`：前 7 位短 hash
/// - `parents`：父 commit hash 列表（merge commit 有 2+ 个）
/// - `author`：作者名
/// - `date`：提交日期（相对时间字符串，如 "2 天前"，对齐既有 `CommitEntry.date`）
/// - `relative_date`：相对日期（与 `date` 一致，保留字段兼容）
/// - `message`：commit 主题（subject，首行）
///
/// 新增字段（3.4.2 Git Log 集成 + 审计修复）：
/// - `author_email`：作者邮箱（`%ae`）
/// - `committer`：提交者名（`%cn`）
/// - `committer_email`：提交者邮箱（`%ce`）
/// - `author_time`：作者时间（epoch 秒，`%at`）——审计 G-01：时间列回归修复依赖它计算相对时间
/// - `commit_time`：提交时间（epoch 秒，`%ct`）——修复 MVP `timestamp=0` 占位
/// - `body`：commit body（`%B`，含 subject + 正文）
/// - `decoration`：ref 装饰原始输出（`%D`，如 `HEAD -> main, tag: v1.0, origin/main`）
/// - `signature`：签名状态（`%G?` 归一化，审计 L-10）。`None` = 未签名/不可判定；否则
///   `Some("Verified" | "Unverified" | "Unknown")`
///
/// # 解析边界（审计 G-02 修正）
///
/// git 的 commit object **只禁止 NUL（`\x00`）**，`0x1E`（RS）在 commit message/body 中是合法字节。
/// 因此本 crate 不再假设"`%B` 不含 RS"，而是：
/// - 字段分隔符 = NUL（git 保证 commit 内容不含 NUL → 无歧义）
/// - 记录分隔符 = NUL（`git log -z`，git 用它替代记录间的换行）
/// - 解析按"每 12 个 NUL 字段 = 1 条记录"切分，`0x1E` 无论出现在 body 何处都只是普通内容。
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
    // ---- 新增字段（3.4.2 Git Log 集成 + 审计修复）----
    /// 作者邮箱（`%ae`）。
    pub author_email: String,
    /// 提交者名（`%cn`）。
    pub committer: String,
    /// 提交者邮箱（`%ce`）。
    pub committer_email: String,
    /// 作者时间（epoch 秒，`%at`）——审计 G-01：`date`/`relative_date` 由它计算。
    pub author_time: i64,
    /// 提交时间（epoch 秒，`%ct`）——修复 MVP `timestamp=0` 占位。
    pub commit_time: i64,
    /// commit body（`%B`，含 subject + 正文）。
    pub body: String,
    /// ref 装饰原始输出（`%D`，如 `HEAD -> main, tag: v1.0, origin/main`）。
    pub decoration: String,
    /// 签名状态（`%G?` 归一化：Verified / Unverified / Unknown），未签名为 `None`。
    pub signature: Option<String>,
}

impl LogCommitEntry {
    /// 兼容构造：仅指定既有 7 字段，其余新增字段用空/0/None 填充（向后兼容旧调用点）。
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
            author_time: 0,
            commit_time: 0,
            body: String::new(),
            decoration: String::new(),
            signature: None,
        }
    }
}

/// `log_stream` 使用的 `--pretty=format` 格式串（D2 决策 + 审计 G-02/L-10）。
///
/// 12 字段按 NUL（`%x00`）分隔；**记录之间由 `git log -z` 追加的 NUL 分隔**（不再使用 `%x1e`）：
/// `%H%x00%P%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%s%x00%B%x00%D%x00%G?`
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
/// 12. `%G?` 签名状态（G/B/U/X/Y/R/E/N）
///
/// 调用方必须同时传 `-z`（记录分隔符 = NUL）。NUL 是 git commit object 唯一禁止的字节，
/// 因此该切分对任意 commit 内容（含 0x1E/换行）都无歧义（审计 G-02）。
///
/// 解析器也兼容"格式串末位追加 `%x00` 且不加 `-z`"的写法（此时首个 token 会带 git 自动插入的
/// 换行，解析层会 trim），但生产统一走 `-z`。
///
/// 固化 `--no-color`（避免颜色码污染解析）。不使用 `--no-pager`——它是 git 全局选项
/// （须在 `git` 后、`log` 前，如 `git --no-pager log`），放在 `log` 后会被 git 拒为
/// `fatal: unrecognized argument`；git log 在子进程无 TTY 时默认不分页。
pub const LOG_STREAM_FORMAT: &str =
    "--pretty=format:%H%x00%P%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%s%x00%B%x00%D%x00%G?";

/// NUL 分隔符（字段间 + 记录间，配合 `-z`）。
pub const NUL_SEP: char = '\x00';

/// 字段数（12）。
pub const LOG_FIELD_COUNT: usize = 12;

/// 相对时间（epoch 秒 → "刚刚"/"N 分钟前"/"N 小时前"/"N 天前"）。
///
/// 审计 G-01：这是唯一实现，`backend/src/api.rs` / `backend/src/git.rs` / adapter 均委托它，
/// 避免再出现"裸 epoch 数字被当前端相对时间渲染"的回归。未来时间戳（时钟漂移）用
/// `saturating_sub` 归 0 → "刚刚"，不 panic。
pub fn relative_time(epoch_secs: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let diff = now.saturating_sub(epoch_secs);
    if diff < 60 {
        "刚刚".to_string()
    } else if diff < 3600 {
        format!("{} 分钟前", diff / 60)
    } else if diff < 86400 {
        format!("{} 小时前", diff / 3600)
    } else {
        format!("{} 天前", diff / 86400)
    }
}

/// `%G?` 原始字符 → 前端签名字段（审计 L-10）。
///
/// - `G`（good signature）→ `Verified`
/// - `B`（bad signature）→ `Unverified`
/// - `U`/`X`/`Y`/`R`/`E`（good-but-untrusted / expired / revoked / cannot-check）→ `Unknown`
/// - `N`/空（无签名）→ `None`
pub fn signature_status(raw: &str) -> Option<String> {
    match raw.trim() {
        "G" => Some("Verified".to_string()),
        "B" => Some("Unverified".to_string()),
        "U" | "X" | "Y" | "R" | "E" => Some("Unknown".to_string()),
        _ => None,
    }
}

/// 日志流读取错误类别（审计 G-03/L-07：可区分 timeout / io / parse / 子进程失败）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogStreamErrorKind {
    /// 读取超时（映射 HTTP 504 `GIT_TIMEOUT`）。
    Timeout,
    /// stdout/stderr 读取 IO 错误（映射 500 `GIT_ERROR`）。
    Io,
    /// 单条记录解析失败（审计 G-02：调用方 warn + 跳过，不中断整页）。
    Parse,
    /// git 子进程非 0 退出（空仓库除外）。
    ChildFailed,
}

/// 日志流错误：携带类别 + 可展示 message + 原始 detail（stderr 原文）。
///
/// `message` 由上层做 URL userinfo 脱敏后返回 HTTP body；`detail` 只进日志（审计 L-07）。
#[derive(Debug, Clone)]
pub struct LogStreamError {
    kind: LogStreamErrorKind,
    message: String,
    detail: String,
}

impl LogStreamError {
    pub fn new(
        kind: LogStreamErrorKind,
        message: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            message: message.into(),
            detail: detail.into(),
        }
    }

    /// 超时错误（映射 504）。
    pub fn timeout(message: impl Into<String>) -> Self {
        Self::new(LogStreamErrorKind::Timeout, message, "")
    }

    /// IO 错误。
    pub fn io(message: impl Into<String>) -> Self {
        Self::new(LogStreamErrorKind::Io, message, "")
    }

    /// 单条解析错误。
    pub fn parse(message: impl Into<String>) -> Self {
        Self::new(LogStreamErrorKind::Parse, message, "")
    }

    /// 子进程非 0 退出（`detail` = stderr 原文）。
    pub fn child_failed(message: impl Into<String>, stderr: impl Into<String>) -> Self {
        Self::new(LogStreamErrorKind::ChildFailed, message, stderr)
    }

    pub fn kind(&self) -> LogStreamErrorKind {
        self.kind
    }

    /// 可展示 message（上层脱敏后返回 HTTP body）。
    pub fn message(&self) -> &str {
        &self.message
    }

    /// 原始 detail（stderr 原文 / 内部错误），供调用方写入结构化日志。
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for LogStreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for LogStreamError {}

/// 允许既有调用点 `err.map_err(AppError::git_error)` 继续编译（`AppError::git_error`
/// 接受 `impl Into<String>`）。
impl From<LogStreamError> for String {
    fn from(err: LogStreamError) -> Self {
        err.message
    }
}

/// GitCommandRunnerExt trait：扩展 `GitCommandRunner`（只读探测）增加 `log_stream` 流式读取。
///
/// 依赖反转（D2）：`git-cmd` 定义 trait，backend `GitExecutor` 实现该 trait（`backend/src/git_cmd_adapter.rs`）。
///
/// # 流式读取（D6）
///
/// `log_stream` 返回 `Pin<Box<dyn Stream<Item = Result<LogCommitEntry, LogStreamError>> + Send>>`，
/// 使用 `tokio::process::Command` + 字节流解析 + 每读取一块 `yield_now` 流式读取，
/// 避免大仓库（10000+ commit）一次性 `read_to_string` 阻塞 reactor（vcslog-framework D15 P0 风险）。
///
/// # 错误类型
///
/// 返回 [`LogStreamError`]（携带类别），backend 按类别映射 HTTP 状态码（审计 L-07）：
/// timeout → 504 `GIT_TIMEOUT`，其余 → 500 `GIT_ERROR`。
///
/// 注：写操作（stage/commit/push 等）不经本 trait——backend 直接调 `GitExecutor` 固有方法 +
/// `refresh_state_after_command`（`backend/src/api.rs`）。本 trait 仅承载 `log_stream` 流式读取。
#[async_trait]
pub trait GitCommandRunnerExt: GitCommandRunner {
    /// `git log --pretty=format:... -z` 流式读取（D6 流式改造，避免大仓库阻塞 reactor）。
    ///
    /// 参数：
    /// - `skip`：跳过的 commit 数（`git log --skip`，分页透传；审计 L-01）
    /// - `max_count`：本次最多读取的 commit 数（`git log --max-count`）
    ///
    /// 返回 `Pin<Box<dyn Stream<Item = Result<LogCommitEntry, LogStreamError>> + Send>>`，
    /// 调用方通过 `StreamExt::next` 逐块消费，每块 yield 让出 reactor。
    ///
    /// 命令格式（D2 决策 + 审计 G-02）：`log <LOG_STREAM_FORMAT> --no-color -z --skip <skip> --max-count <max_count>`
    ///
    /// 实现要求：禁止 `std::process::Command` 或一次性 `read_to_string`（P0 风险，vcslog-framework D15）。
    fn log_stream(
        &self,
        repo_root: &Path,
        skip: u32,
        max_count: u32,
    ) -> Pin<Box<dyn Stream<Item = Result<LogCommitEntry, LogStreamError>> + Send + '_>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entry() -> LogCommitEntry {
        LogCommitEntry {
            hash: "abc123def456".to_string(),
            short_hash: "abc123d".to_string(),
            parents: vec!["parent1".to_string()],
            author: "Alice".to_string(),
            date: "2 天前".to_string(),
            relative_date: "2 天前".to_string(),
            message: "fix: test commit".to_string(),
            author_email: "alice@example.com".to_string(),
            committer: "Alice".to_string(),
            committer_email: "alice@example.com".to_string(),
            author_time: 1700000000,
            commit_time: 1700000000,
            body: "fix: test commit\n\nDetailed body.".to_string(),
            decoration: "HEAD -> main, tag: v1.0".to_string(),
            signature: None,
        }
    }

    #[test]
    fn test_log_commit_entry_fields() {
        // 验证 LogCommitEntry 字段完整性（向后兼容 CommitEntry 结构 + 新增字段）
        let entry = sample_entry();
        assert_eq!(entry.hash, "abc123def456");
        assert_eq!(entry.short_hash, "abc123d");
        assert_eq!(entry.parents.len(), 1);
        assert_eq!(entry.author, "Alice");
        assert_eq!(entry.message, "fix: test commit");
        assert_eq!(entry.author_email, "alice@example.com");
        assert_eq!(entry.committer, "Alice");
        assert_eq!(entry.committer_email, "alice@example.com");
        assert_eq!(entry.author_time, 1700000000);
        assert_eq!(entry.commit_time, 1700000000);
        assert_eq!(entry.decoration, "HEAD -> main, tag: v1.0");
        assert_eq!(entry.signature, None);
    }

    #[test]
    fn test_log_commit_entry_serde() {
        // 验证 LogCommitEntry 可序列化/反序列化（JSON 兼容，含新增 signature 字段）
        let mut entry = sample_entry();
        entry.signature = Some("Verified".to_string());
        let json = serde_json::to_string(&entry).expect("序列化失败");
        let deserialized: LogCommitEntry = serde_json::from_str(&json).expect("反序列化失败");
        assert_eq!(entry, deserialized);
        assert_eq!(deserialized.signature.as_deref(), Some("Verified"));
    }

    #[test]
    fn test_legacy_constructor_defaults_new_fields() {
        // legacy 构造器：新增字段用空/0/None 填充，向后兼容旧调用点
        let entry = LogCommitEntry::legacy(
            "abc123".to_string(),
            "abc123".to_string(),
            vec![],
            "Bob".to_string(),
            "1 小时前".to_string(),
            "1 小时前".to_string(),
            "feat: new feature".to_string(),
        );
        assert_eq!(entry.author_email, "");
        assert_eq!(entry.committer, "");
        assert_eq!(entry.committer_email, "");
        assert_eq!(entry.author_time, 0);
        assert_eq!(entry.commit_time, 0);
        assert_eq!(entry.body, "");
        assert_eq!(entry.decoration, "");
        assert_eq!(entry.signature, None);
    }

    #[test]
    fn test_format_string_constants() {
        // D2 决策 + 审计 G-02/L-10：12 字段，11 个 NUL 分隔符，1 个 %G?，不再含 %x1e
        let nul_count = LOG_STREAM_FORMAT.matches("%x00").count();
        assert_eq!(nul_count, LOG_FIELD_COUNT - 1, "应有 11 个 NUL 分隔符");
        assert_eq!(
            LOG_STREAM_FORMAT.matches("%x1e").count(),
            0,
            "审计 G-02：不得再用 %x1e 做记录边界（RS 是 commit body 合法字节）"
        );
        // 格式串含 %H %P %an %ae %at %cn %ce %ct %s %B %D %G?
        for placeholder in [
            "%H", "%P", "%an", "%ae", "%at", "%cn", "%ce", "%ct", "%s", "%B", "%D", "%G?",
        ] {
            assert!(
                LOG_STREAM_FORMAT.contains(placeholder),
                "格式串应含 {}",
                placeholder
            );
        }
    }

    /// 审计 G-01：相对时间不得是纯数字（前端直接渲染 relative_date）。
    #[test]
    fn test_relative_time_is_human_readable() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        assert_eq!(relative_time(now), "刚刚");
        assert_eq!(relative_time(now - 120), "2 分钟前");
        assert_eq!(relative_time(now - 3 * 3600), "3 小时前");
        let two_days = relative_time(now - 2 * 86400);
        assert_eq!(two_days, "2 天前");
        assert!(
            !two_days.chars().all(|c| c.is_ascii_digit()),
            "relative_date 绝不能是纯数字: {two_days}"
        );
        // 未来时间戳（时钟漂移）不 panic
        assert_eq!(relative_time(now + 3600), "刚刚");
    }

    #[test]
    fn test_signature_status_normalization() {
        assert_eq!(signature_status("G").as_deref(), Some("Verified"));
        assert_eq!(signature_status("B").as_deref(), Some("Unverified"));
        assert_eq!(signature_status("U").as_deref(), Some("Unknown"));
        assert_eq!(signature_status("E").as_deref(), Some("Unknown"));
        assert_eq!(signature_status("N"), None);
        assert_eq!(signature_status(""), None);
    }

    #[test]
    fn test_log_stream_error_kinds() {
        let t = LogStreamError::timeout("超时");
        assert_eq!(t.kind(), LogStreamErrorKind::Timeout);
        let c = LogStreamError::child_failed("失败", "fatal: not a git repository");
        assert_eq!(c.kind(), LogStreamErrorKind::ChildFailed);
        assert_eq!(c.detail(), "fatal: not a git repository");
        // 可转换为 String（兼容既有 map_err(AppError::git_error) 调用点）
        let s: String = c.into();
        assert_eq!(s, "失败");
    }
}