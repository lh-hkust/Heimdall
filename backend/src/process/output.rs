//! 进程输出模型与解析器框架
//!
//! - [`ProcessOutput`] — 通用进程执行结果（stdout 原始字节 + stderr 文本 + exit_code）。
//! - [`OutputParser`] trait — 统一的输出解析接口，对齐 Rebased `GitLineHandler` / `GitLogParser` 概念。
//! - [`GitStatusParser`] — 解析 `git status --porcelain=v1` 输出。

use crate::error::AppResult;
use crate::model::ChangeEntry;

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
}

/// 输出解析器 trait：将文本输出解析为结构化数据。
///
/// 对齐 Rebased `GitLineHandler` / `GitLogParser` 等概念，但简化为 Rust trait。
/// 后续阶段可添加 `GitBranchParser`、`GitLogParser` 等实现。
pub trait OutputParser<T> {
    /// 将文本输出解析为结构化数据。
    fn parse(input: &str) -> AppResult<Vec<T>>;
}

/// `git status --porcelain=v1` 输出解析器。
///
/// 每行格式 `XY path`（X=staged 状态，Y=unstaged 状态）。
/// 解析为 `Vec<ChangeEntry>`。
pub struct GitStatusParser;

impl OutputParser<ChangeEntry> for GitStatusParser {
    fn parse(input: &str) -> AppResult<Vec<ChangeEntry>> {
        let mut entries = Vec::new();
        for line in input.lines() {
            if line.len() < 3 {
                continue;
            }
            let x = line.chars().next().unwrap_or(' ');
            let y = line.chars().nth(1).unwrap_or(' ');
            let path = line[3..].trim();
            if path.is_empty() {
                continue;
            }
            // Rename entries have format `XY old_name -> new_name`.
            let file = if let Some(idx) = path.find(" -> ") {
                path[idx + 4..].to_string()
            } else {
                path.to_string()
            };
            // Determine the primary status character (prefer staged over unstaged).
            let status_char = if x != ' ' && x != '?' {
                x
            } else {
                y
            };
            let status = match status_char {
                'M' => "M",
                'A' => "A",
                'D' => "D",
                'R' => "R",
                'C' => "C",
                'T' => "T",
                'U' => "U",
                '?' => "?",
                _ => "M",
            }
            .to_string();
            entries.push(ChangeEntry {
                path: file,
                status,
                staged: x != ' ' && x != '?',
                conflicted: x == 'U' || y == 'U' || x == 'A' && y == 'A',
                binary: false,
            });
        }
        Ok(entries)
    }
}
