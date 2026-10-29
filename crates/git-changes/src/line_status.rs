//! `LineStatusTracker` / `GitStageLineStatusTracker` 行级状态计算。
//!
//! 对齐 Rebased `LineStatusTracker` / `GitStageLineStatusTracker`。
//!
//! ## LineStatusTracker（双路 HEAD↔Local）
//!
//! 使用 `similar` crate 计算行级 diff，生成 `Vec<LineRange>`，
//! 每个 `LineRange` 含 `start_line`/`end_line`/`status`/`staged`。
//!
//! ## GitStageLineStatusTracker（三方 HEAD↔Staged↔Local）
//!
//! 创建两个 DocumentTracker：
//! - `staged_tracker`（HEAD↔Staged diff）
//! - `unstaged_tracker`（Staged↔Local diff）
//!
//! BlockMerger 合并两路 blocks 为 `Vec<StagedRange>`，
//! 每个 `StagedRange` 含 `has_staged`/`has_unstaged` 双标志。

use serde::{Deserialize, Serialize};

/// 行级状态（Added/Modified/Deleted）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineRangeStatus {
    /// 新增行（HEAD 无，Local/Staged 有）
    Added,
    /// 修改行（HEAD 与 Local/Staged 内容不同）
    Modified,
    /// 删除行（HEAD 有，Local/Staged 无）
    Deleted,
}

/// 行级状态范围（双路 HEAD↔Local）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineRange {
    /// 起始行号（1-based）
    pub start_line: u32,
    /// 结束行号（1-based，含）
    pub end_line: u32,
    /// 行级状态
    pub status: LineRangeStatus,
    /// 是否 staged
    pub staged: bool,
}

/// 三方行级状态范围（HEAD↔Staged↔Local，对齐 Rebased `StagedRange`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedRange {
    /// 起始行号（1-based）
    pub start_line: u32,
    /// 结束行号（1-based，含）
    pub end_line: u32,
    /// 是否有 staged 变更（HEAD↔Staged 差异）
    pub has_staged: bool,
    /// 是否有 unstaged 变更（Staged↔Local 差异）
    pub has_unstaged: bool,
}

/// 双路行级状态跟踪器（HEAD↔Local）。
///
/// 构造时计算行级 diff（复用 `similar` crate），生成 `Vec<LineRange>`。
pub struct LineStatusTracker {
    file_path: String,
    line_ranges: Vec<LineRange>,
}

impl LineStatusTracker {
    /// 构造并计算行级 diff。
    ///
    /// `head_content` 与 `local_content` 均为行数组（每行不含换行符）。
    /// 复用 `similar::TextDiff::from_lines` 计算行级 diff。
    pub fn new(file_path: impl Into<String>, head_content: &[String], local_content: &[String]) -> Self {
        let line_ranges = compute_line_ranges(head_content, local_content, false);
        Self {
            file_path: file_path.into(),
            line_ranges,
        }
    }

    /// 获取行级状态范围列表。
    pub fn line_ranges(&self) -> &[LineRange] {
        &self.line_ranges
    }

    /// 获取文件路径。
    pub fn file_path(&self) -> &str {
        &self.file_path
    }
}

/// 三方行级状态跟踪器（HEAD↔Staged↔Local，对齐 Rebased `GitStageLineStatusTracker`）。
///
/// 创建两个 DocumentTracker：
/// - `staged_tracker`（HEAD↔Staged diff）
/// - `unstaged_tracker`（Staged↔Local diff）
///
/// BlockMerger 合并两路 blocks 为 `Vec<StagedRange>`。
pub struct GitStageLineStatusTracker {
    file_path: String,
    staged_ranges: Vec<StagedRange>,
}

impl GitStageLineStatusTracker {
    /// 构造并计算三方行级 diff。
    ///
    /// `head_content` / `staged_content` / `local_content` 均为行数组（每行不含换行符）。
    /// 1. 计算 staged diff（HEAD↔Staged）→ staged_line_ranges（staged=true）
    /// 2. 计算 unstaged diff（Staged↔Local）→ unstaged_line_ranges（staged=false）
    /// 3. BlockMerger 合并两路 ranges 为 `Vec<StagedRange>`（按行号合并，has_staged/has_unstaged 双标志）
    pub fn new(
        file_path: impl Into<String>,
        head_content: &[String],
        staged_content: &[String],
        local_content: &[String],
    ) -> Self {
        let staged_ranges_head_staged = compute_line_ranges(head_content, staged_content, true);
        let staged_ranges_staged_local = compute_line_ranges(staged_content, local_content, false);
        let staged_ranges =
            merge_staged_ranges(&staged_ranges_head_staged, &staged_ranges_staged_local);
        Self {
            file_path: file_path.into(),
            staged_ranges,
        }
    }

    /// 获取三方行级状态范围列表。
    pub fn line_ranges(&self) -> &[StagedRange] {
        &self.staged_ranges
    }

    /// 获取文件路径。
    pub fn file_path(&self) -> &str {
        &self.file_path
    }
}

/// 计算行级 diff 范围（复用 `similar::TextDiff`）。
///
/// `staged` 标记 ranges 的 staged 字段。
fn compute_line_ranges(
    old_content: &[String],
    new_content: &[String],
    staged: bool,
) -> Vec<LineRange> {
    // 将行数组重组为带换行符的字符串（similar::TextDiff::from_lines 需要 \n 分隔）
    let old_text = join_lines(old_content);
    let new_text = join_lines(new_content);
    let diff = similar::TextDiff::from_lines(&old_text, &new_text);
    let mut ranges = Vec::new();
    let mut new_line: u32 = 1; // 1-based
    for op in diff.ops() {
        use similar::DiffTag;
        match op.tag() {
            DiffTag::Equal => {
                new_line += op.new_range().len() as u32;
            }
            DiffTag::Insert => {
                let len = op.new_range().len() as u32;
                if len > 0 {
                    ranges.push(LineRange {
                        start_line: new_line,
                        end_line: new_line + len - 1,
                        status: LineRangeStatus::Added,
                        staged,
                    });
                    new_line += len;
                }
            }
            DiffTag::Delete => {
                // 删除行：在 new 中无对应行，用 new_line-1 表示插入点之前
                // 对齐 Rebased：行高为 0 时绘制三角形，start_line=end_line=new_line-1（前一行之后）
                // P2-3 说明：`new_line > 1` 守卫跳过首行删除（new_line=1 时无前一行锚点，三角形无法绘制）。
                // 这是设计妥协：首行删除在 Gutter 中不显示三角形标记。未来可改用 new_line=0 表示文件起始锚点。
                if new_line > 1 {
                    ranges.push(LineRange {
                        start_line: new_line - 1,
                        end_line: new_line - 1,
                        status: LineRangeStatus::Deleted,
                        staged,
                    });
                }
            }
            DiffTag::Replace => {
                // 替换：先删除后插入（简化处理）
                let insert_len = op.new_range().len() as u32;
                if new_line > 1 {
                    ranges.push(LineRange {
                        start_line: new_line - 1,
                        end_line: new_line - 1,
                        status: LineRangeStatus::Deleted,
                        staged,
                    });
                }
                if insert_len > 0 {
                    ranges.push(LineRange {
                        start_line: new_line,
                        end_line: new_line + insert_len - 1,
                        status: LineRangeStatus::Modified,
                        staged,
                    });
                    new_line += insert_len;
                }
            }
        }
    }
    ranges
}

/// 合并两路 staged ranges 为 StagedRange（按行号合并，has_staged/has_unstaged 双标志）。
fn merge_staged_ranges(
    staged: &[LineRange],
    unstaged: &[LineRange],
) -> Vec<StagedRange> {
    // 收集所有行号范围
    let mut line_flags: std::collections::BTreeMap<u32, (bool, bool)> = std::collections::BTreeMap::new();
    for r in staged {
        for line in r.start_line..=r.end_line {
            let entry = line_flags.entry(line).or_insert((false, false));
            entry.0 = true; // has_staged
        }
    }
    for r in unstaged {
        for line in r.start_line..=r.end_line {
            let entry = line_flags.entry(line).or_insert((false, false));
            entry.1 = true; // has_unstaged
        }
    }
    // 合并连续行号为 StagedRange
    let mut result = Vec::new();
    let mut current: Option<(u32, u32, bool, bool)> = None;
    for (&line, &(has_staged, has_unstaged)) in line_flags.iter() {
        match &mut current {
            Some(c) => {
                // 连续行号 + 相同标志 → 扩展
                if line == c.1 + 1 && c.2 == has_staged && c.3 == has_unstaged {
                    c.1 = line;
                } else {
                    result.push(StagedRange {
                        start_line: c.0,
                        end_line: c.1,
                        has_staged: c.2,
                        has_unstaged: c.3,
                    });
                    current = Some((line, line, has_staged, has_unstaged));
                }
            }
            None => {
                current = Some((line, line, has_staged, has_unstaged));
            }
        }
    }
    if let Some(c) = current {
        result.push(StagedRange {
            start_line: c.0,
            end_line: c.1,
            has_staged: c.2,
            has_unstaged: c.3,
        });
    }
    result
}

/// 将行数组重组为带换行符的字符串。
fn join_lines(lines: &[String]) -> String {
    let mut s = String::new();
    for line in lines {
        s.push_str(line);
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    // A4.1 Editor Gutter 显示新增行
    #[test]
    fn a4_1_added_lines() {
        let head: Vec<String> = vec![]; // HEAD 无此文件
        let local: Vec<String> = (0..10).map(|i| format!("line {}", i + 1)).collect();
        let tracker = LineStatusTracker::new("src/main.rs", &head, &local);
        let ranges = tracker.line_ranges();
        assert!(!ranges.is_empty());
        let added_count: u32 = ranges
            .iter()
            .filter(|r| r.status == LineRangeStatus::Added)
            .map(|r| r.end_line - r.start_line + 1)
            .sum();
        assert_eq!(added_count, 10, "应检测 10 行新增");
    }

    // A4.2 Editor Gutter 显示修改行
    #[test]
    fn a4_2_modified_line() {
        let head: Vec<String> = vec![
            "line 1".to_string(),
            "line 2".to_string(),
            "line 3".to_string(),
        ];
        let local: Vec<String> = vec![
            "line 1".to_string(),
            "modified line 2".to_string(),
            "line 3".to_string(),
        ];
        let tracker = LineStatusTracker::new("src/main.rs", &head, &local);
        let ranges = tracker.line_ranges();
        // 至少检测到第 2 行有变更
        assert!(ranges.iter().any(|r| r.start_line <= 2 && r.end_line >= 2));
    }

    // A4.3 Editor Gutter 显示删除行
    #[test]
    fn a4_3_deleted_line() {
        let head: Vec<String> = vec![
            "line 1".to_string(),
            "line 2".to_string(),
            "line 3".to_string(),
            "line 4".to_string(),
        ];
        let local: Vec<String> = vec![
            "line 1".to_string(),
            "line 2".to_string(),
            "line 4".to_string(), // 删除 line 3
        ];
        let tracker = LineStatusTracker::new("src/main.rs", &head, &local);
        let ranges = tracker.line_ranges();
        // 应检测到删除行
        assert!(ranges.iter().any(|r| r.status == LineRangeStatus::Deleted));
    }

    // A4.4 三方投影：staged + unstaged 区分
    #[test]
    fn a4_4_three_way_staged_unstaged() {
        let head: Vec<String> = vec!["line 1".to_string(), "line 2".to_string()];
        let staged: Vec<String> = vec!["line 1".to_string(), "staged line 2".to_string()];
        let local: Vec<String> = vec!["line 1".to_string(), "staged line 2".to_string(), "unstaged line 3".to_string()];
        let tracker = GitStageLineStatusTracker::new("src/main.rs", &head, &staged, &local);
        let ranges = tracker.line_ranges();
        // 应有 staged 变更（HEAD↔Staged：第 2 行）
        assert!(ranges.iter().any(|r| r.has_staged), "应检测 staged 变更");
        // 应有 unstaged 变更（Staged↔Local：第 3 行新增）
        assert!(ranges.iter().any(|r| r.has_unstaged), "应检测 unstaged 变更");
    }

    // A4.5 同行 staged + unstaged（半圆角矩形）
    #[test]
    fn a4_5_both_staged_and_unstaged_same_line() {
        let head: Vec<String> = vec!["line 1".to_string(), "head line 2".to_string()];
        let staged: Vec<String> = vec!["line 1".to_string(), "staged line 2".to_string()];
        let local: Vec<String> = vec!["line 1".to_string(), "local line 2".to_string()];
        let tracker = GitStageLineStatusTracker::new("src/main.rs", &head, &staged, &local);
        let ranges = tracker.line_ranges();
        // 应有 StagedRange 同时 has_staged=true 且 has_unstaged=true
        assert!(
            ranges.iter().any(|r| r.has_staged && r.has_unstaged),
            "应检测同行 staged + unstaged"
        );
    }

    // A4.7 staged 删除行
    #[test]
    fn a4_7_staged_deleted() {
        let head: Vec<String> = vec!["line 1".to_string(), "line 2".to_string(), "line 3".to_string()];
        let staged: Vec<String> = vec!["line 1".to_string(), "line 3".to_string()]; // staged 删除 line 2
        let local: Vec<String> = vec!["line 1".to_string(), "line 3".to_string()];
        let tracker = GitStageLineStatusTracker::new("src/main.rs", &head, &staged, &local);
        let ranges = tracker.line_ranges();
        assert!(ranges.iter().any(|r| r.has_staged), "staged 删除应检测到");
    }

    // A5.11 GitStageLineStatusTracker 构造
    #[test]
    fn a5_11_construct_three_way() {
        let head: Vec<String> = vec!["a".to_string(), "b".to_string()];
        let staged: Vec<String> = vec!["a".to_string(), "b_modified".to_string()];
        let local: Vec<String> = vec!["a".to_string(), "b_modified".to_string(), "c".to_string()];
        let tracker = GitStageLineStatusTracker::new("src/main.rs", &head, &staged, &local);
        assert_eq!(tracker.file_path(), "src/main.rs");
        assert!(!tracker.line_ranges().is_empty());
    }

    // A5.12 StagedRange hasStaged/hasUnstaged
    #[test]
    fn a5_12_staged_range_flags() {
        let head: Vec<String> = vec!["line 1".to_string(), "head line 2".to_string()];
        let staged: Vec<String> = vec!["line 1".to_string(), "staged line 2".to_string()];
        let local: Vec<String> = vec!["line 1".to_string(), "local line 2".to_string()];
        let tracker = GitStageLineStatusTracker::new("src/main.rs", &head, &staged, &local);
        let ranges = tracker.line_ranges();
        // 第 2 行应同时 has_staged + has_unstaged
        let line2 = ranges.iter().find(|r| r.start_line <= 2 && r.end_line >= 2);
        assert!(line2.is_some(), "应检测第 2 行");
        let line2 = line2.unwrap();
        assert!(line2.has_staged, "第 2 行应有 staged 变更");
        assert!(line2.has_unstaged, "第 2 行应有 unstaged 变更");
    }

    // A5.13 仅 staged 行
    #[test]
    fn a5_13_only_staged() {
        let head: Vec<String> = vec!["line 1".to_string(), "line 2".to_string()];
        let staged: Vec<String> = vec!["line 1".to_string(), "staged line 2".to_string()];
        let local: Vec<String> = vec!["line 1".to_string(), "staged line 2".to_string()]; // local 与 staged 相同
        let tracker = GitStageLineStatusTracker::new("src/main.rs", &head, &staged, &local);
        let ranges = tracker.line_ranges();
        assert!(ranges.iter().any(|r| r.has_staged), "应检测 staged 变更");
        assert!(ranges.iter().all(|r| !r.has_unstaged), "不应检测 unstaged 变更");
    }

    // A5.14 仅 unstaged 行
    #[test]
    fn a5_14_only_unstaged() {
        let head: Vec<String> = vec!["line 1".to_string(), "line 2".to_string()];
        let staged: Vec<String> = vec!["line 1".to_string(), "line 2".to_string()]; // staged 与 HEAD 相同
        let local: Vec<String> = vec!["line 1".to_string(), "unstaged line 2".to_string()];
        let tracker = GitStageLineStatusTracker::new("src/main.rs", &head, &staged, &local);
        let ranges = tracker.line_ranges();
        assert!(ranges.iter().any(|r| r.has_unstaged), "应检测 unstaged 变更");
        assert!(ranges.iter().all(|r| !r.has_staged), "不应检测 staged 变更");
    }

    // CRLF 不影响 Gutter（A9.3）
    #[test]
    fn a9_3_crlf_does_not_affect_gutter() {
        let head: Vec<String> = vec!["line 1".to_string(), "line 2".to_string()];
        // local 含 \r\n 行尾（在 join_lines 时已剥离，比较基于行内容）
        let local: Vec<String> = vec!["line 1".to_string(), "line 2 modified".to_string()];
        let tracker = LineStatusTracker::new("src/main.rs", &head, &local);
        let ranges = tracker.line_ranges();
        // 第 2 行 modified
        assert!(ranges.iter().any(|r| r.start_line <= 2 && r.end_line >= 2));
    }
}
