//! 进程输出模型与解析器框架
//!
//! - [`ProcessOutput`] — 通用进程执行结果（stdout 原始字节 + stderr 文本 + exit_code）。
//! - [`OutputParser`] trait — 统一的输出解析接口，对齐 Rebased `GitLineHandler` / `GitLogParser` 概念。
//!
//! `GitStatusParser`（原 MVP 版 `git status --porcelain=v1` 解析器）已删除：
//! 生产路径 `git.rs::parse_status` 直接调用 `git_changes::parse_status` 单一权威解析器，
//! 原 `GitStatusParser` 仅自测调用属于 dead code（P1-1）。

use crate::error::AppResult;

/// 通用进程执行结果。
pub struct ProcessOutput {
    /// stdout 原始字节（不做 UTF-8 转换，保留二进制内容）。
    pub stdout: Vec<u8>,
    /// stderr 文本（UTF-8 lossy 转换）。
    pub stderr: String,
    /// 进程退出码（`None` 表示被信号终止）。
    pub exit_code: Option<i32>,
    /// 是否成功（exit code == 0）。
    pub success: bool,
    /// stdout 是否因超过上限被截断（审计 `03-阶段0基础设施` §4）。
    ///
    /// 为 `true` 时 `stdout` 只保留前 `MAX_STDOUT_BYTES` 字节；调用方若需
    /// 精确解析（如 porcelain 状态）应识别该标记并降级，不得把截断输出当完整结果。
    pub stdout_truncated: bool,
    /// stderr 是否因超过上限被截断。
    pub stderr_truncated: bool,
}

// L4 告警清理：输出解析器 trait 暂无实现与消费者（P1-1 已删 GitStatusParser，
// 生产路径走 git_changes::parse_status）。后续添加 GitBranchParser 等
// 实现时移除此 allow。
/// 输出解析器 trait：将文本输出解析为结构化数据。
///
/// 对齐 Rebased `GitLineHandler` / `GitLogParser` 等概念，但简化为 Rust trait。
/// 后续阶段可添加 `GitBranchParser`、`GitLogParser` 等实现。
#[allow(dead_code)]
pub trait OutputParser<T> {
    /// 将文本输出解析为结构化数据。
    fn parse(input: &str) -> AppResult<Vec<T>>;
}
