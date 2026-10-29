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
/// 3.3.2 git-change-track：委托 `git_changes::parse_status` 单一权威解析器，
/// 替换 MVP 版独立实现（与 `git.rs::parse_status` / `project/tree.rs::parse_porcelain_status` 三处重复）。
///
/// 每行格式 `XY path`（X=staged 状态，Y=unstaged 状态）。
/// 解析为 `Vec<ChangeEntry>`。
pub struct GitStatusParser;

impl OutputParser<ChangeEntry> for GitStatusParser {
    fn parse(input: &str) -> AppResult<Vec<ChangeEntry>> {
        // 将非 -z 输出转换为 -z 格式（每行末尾追加 NUL）。
        let mut z_output = Vec::new();
        for line in input.lines() {
            if line.is_empty() {
                continue;
            }
            let bytes = line.as_bytes();
            if bytes.len() < 3 {
                continue;
            }
            let x = bytes[0] as char;
            let path_part = &line[3..];
            // rename/copy：非 -z 格式 "R  old -> new" → -z 格式 "R  new\0old"
            // 非 -z 格式中 "old_name -> new_name"，-z 格式中是 "new_name\0old_name"
            if (x == 'R' || x == 'C') && path_part.contains(" -> ") {
                let parts: Vec<&str> = path_part.splitn(2, " -> ").collect();
                if parts.len() == 2 {
                    let old_name = parts[0].trim_matches('"');
                    let new_name = parts[1].trim_matches('"');
                    z_output.extend_from_slice(line[..3].as_bytes());
                    z_output.extend_from_slice(new_name.as_bytes()); // -z 格式第一个路径是 new
                    z_output.push(0);
                    z_output.extend_from_slice(old_name.as_bytes()); // -z 格式第二个路径是 old
                    z_output.push(0);
                    continue;
                }
            }
            z_output.extend_from_slice(line.as_bytes());
            z_output.push(0);
        }

        let git_statuses = git_changes::parse_status(&z_output);
        let mut entries = Vec::new();
        for s in &git_statuses {
            let x = s.index;
            let y = s.work_tree;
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
                path: s.path.clone(),
                status,
                staged: x != ' ' && x != '?',
                conflicted: s.is_conflicted(),
                binary: false,
            });
        }
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_simple_modified() {
        let input = " M src/main.rs\n";
        let entries = GitStatusParser::parse(input).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "src/main.rs");
        assert_eq!(entries[0].status, "M");
        assert!(!entries[0].staged);
        assert!(!entries[0].conflicted);
    }

    #[test]
    fn parse_staged_added() {
        let input = "A  new_file.rs\n";
        let entries = GitStatusParser::parse(input).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "new_file.rs");
        assert_eq!(entries[0].status, "A");
        assert!(entries[0].staged);
        assert!(!entries[0].conflicted);
    }

    #[test]
    fn parse_untracked() {
        let input = "?? untracked.txt\n";
        let entries = GitStatusParser::parse(input).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "untracked.txt");
        assert!(!entries[0].staged);
    }

    #[test]
    fn parse_multiple_entries() {
        let input = " M src/main.rs\n?? new.txt\nA  staged.rs\n";
        let entries = GitStatusParser::parse(input).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].path, "src/main.rs");
        assert_eq!(entries[1].path, "new.txt");
        assert_eq!(entries[2].path, "staged.rs");
    }

    #[test]
    fn parse_conflict_uu() {
        let input = "UU conflicted.rs\n";
        let entries = GitStatusParser::parse(input).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].conflicted);
    }

    #[test]
    fn parse_conflict_dd() {
        let input = "DD deleted_both.rs\n";
        let entries = GitStatusParser::parse(input).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].conflicted);
    }

    #[test]
    fn parse_conflict_aa() {
        let input = "AA added_both.rs\n";
        let entries = GitStatusParser::parse(input).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].conflicted);
    }

    #[test]
    fn parse_conflict_cc() {
        let input = "CC copied_both.rs\n";
        let entries = GitStatusParser::parse(input).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].conflicted);
    }

    #[test]
    fn parse_rename() {
        let input = "R  old_name.rs -> new_name.rs\n";
        let entries = GitStatusParser::parse(input).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "new_name.rs");
    }

    #[test]
    fn parse_empty() {
        let entries = GitStatusParser::parse("").unwrap();
        assert!(entries.is_empty());
    }
}
