//! `git status --porcelain=v1 -z` 解析器 + `GitFileStatus` 数据模型。
//!
//! 对齐 Rebased `GitIndexStatusUtil` / `GitFileStatus.kt`。
//!
//! ## porcelain v1 -z 行格式
//!
//! - 普通条目：`XY<space>path\0`（XY 状态码 + 空格 + 路径 + NUL）
//! - rename/copy 条目：`XY<space>new\0old\0`（两个 NUL 分隔的路径，第一个是 new path，第二个是 old path）
//! - `-z` 模式下 git 不转义路径，直接 NUL 分隔
//!
//! ## XY 字符集
//!
//! | 字符 | 含义 |
//! |---|---|
//! | ` ` | 无变更 |
//! | `M` | 已修改 |
//! | `A` | 已添加 |
//! | `D` | 已删除 |
//! | `C` | 复制 |
//! | `R` | 重命名 |
//! | `T` | 类型变更 |
//! | `U` | 未合并（unmerged） |
//! | `!` | 被忽略 |
//! | `?` | 未跟踪 |
//!
//! **X 表示 index/staged 状态，Y 表示 worktree/unstaged 状态**。

use serde::{Deserialize, Serialize};

/// 单文件状态（对齐 Rebased `GitFileStatus.kt`）。
///
/// `index` 与 `work_tree` 分别对应 porcelain v1 的 XY 双字符状态码。
/// `path` 统一使用 `/` 分隔符（Windows `\` 自动转换）。
/// `orig_path` 仅在 rename（`R`）/ copy（`C`）时填充，指向源路径。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitFileStatus {
    /// X 位置：index/staged 状态
    pub index: char,
    /// Y 位置：worktree/unstaged 状态
    pub work_tree: char,
    /// 仓库相对路径（统一 `/` 分隔符）
    pub path: String,
    /// rename/copy 时的源路径
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orig_path: Option<String>,
}

impl GitFileStatus {
    /// 构造一个普通条目（无 orig_path）。
    pub fn new(index: char, work_tree: char, path: impl Into<String>) -> Self {
        Self {
            index,
            work_tree,
            path: path.into(),
            orig_path: None,
        }
    }

    /// 构造一个 rename/copy 条目（含 orig_path）。
    pub fn with_orig_path(
        index: char,
        work_tree: char,
        path: impl Into<String>,
        orig_path: impl Into<String>,
    ) -> Self {
        Self {
            index,
            work_tree,
            path: path.into(),
            orig_path: Some(orig_path.into()),
        }
    }

    /// 是否为冲突状态（DD/AA/CC 或任一位置为 U）。
    pub fn is_conflicted(&self) -> bool {
        is_conflicted_xy(self.index, self.work_tree).is_some()
    }

    /// 是否为未跟踪（`??`）。
    pub fn is_untracked(&self) -> bool {
        self.index == '?' && self.work_tree == '?'
    }

    /// 是否为被忽略（`!!`）。
    pub fn is_ignored(&self) -> bool {
        self.index == '!' && self.work_tree == '!'
    }

    /// 是否为已跟踪（index 非 `!` 且非 `?`）。
    pub fn is_tracked(&self) -> bool {
        self.index != '!' && self.index != '?'
    }

    /// 是否无变更（全空格且无 orig_path）。
    pub fn is_not_changed(&self) -> bool {
        self.index == ' ' && self.work_tree == ' ' && self.orig_path.is_none()
    }

    /// 是否有 staged 变更（index 非 ` `/`?`/`!`）。
    pub fn has_staged(&self) -> bool {
        self.index != ' ' && self.index != '?' && self.index != '!'
    }

    /// 是否有 unstaged 变更（work_tree 非 ` `/`?`/`!`）。
    pub fn has_unstaged(&self) -> bool {
        self.work_tree != ' ' && self.work_tree != '?' && self.work_tree != '!'
    }
}

/// 冲突组合识别（对齐 Rebased `GitIndexStatusUtil.isConflicted`）。
///
/// 返回 `Some(ConflictType)` 表示冲突，`None` 表示非冲突。
pub fn is_conflicted_xy(index: char, work_tree: char) -> Option<crate::change::ConflictType> {
    use crate::change::ConflictType;
    // (U, *) → index 侧 unmerged
    if index == 'U' {
        return Some(ConflictType::AddedAdded);
    }
    // (*, U) → workTree 侧 unmerged
    if work_tree == 'U' {
        return Some(ConflictType::AddedAdded);
    }
    // (D, D) → both deleted
    if index == 'D' && work_tree == 'D' {
        return Some(ConflictType::Default);
    }
    // (A, A) → both added
    if index == 'A' && work_tree == 'A' {
        return Some(ConflictType::AddedAdded);
    }
    // (C, C) → both copied
    if index == 'C' && work_tree == 'C' {
        return Some(ConflictType::Default);
    }
    // (T, T) → both type-changed
    if index == 'T' && work_tree == 'T' {
        return Some(ConflictType::Default);
    }
    None
}

/// 解析 `git status --porcelain=v1 -z` 输出为 `Vec<GitFileStatus>`。
///
/// 单一权威实现，替换 MVP 三处重复实现（`git.rs::parse_status` /
/// `process/output.rs::GitStatusParser` / `project/tree.rs::parse_porcelain_status`）。
///
/// # 格式
///
/// 输入是 NUL 分隔的字节流。每个条目格式：
/// - 普通条目：`XY<space>path\0`
/// - rename/copy 条目：`XY<space>new\0old\0`（第二个 NUL 后是旧路径，跳过不作为独立条目）
///
/// # 路径处理
///
/// - 路径统一转换为 `/` 分隔符（Windows `\` → `/`）
/// - UTF-8 路径直接保留（含中文/空格）
/// - `-z` 模式下 git 不引号转义路径
pub fn parse_status(output: &[u8]) -> Vec<GitFileStatus> {
    let text = String::from_utf8_lossy(output);
    // 按 NUL 分隔；用索引遍历以便跳过 rename/copy 的第二个路径
    let parts: Vec<&str> = text.split('\0').collect();
    let mut result = Vec::new();
    let mut i = 0;
    while i < parts.len() {
        let entry = parts[i];
        i += 1;
        if entry.len() < 3 {
            continue;
        }
        let bytes = entry.as_bytes();
        let x = bytes[0] as char;
        let y = bytes[1] as char;
        // porcelain v1 -z：第 3 个字符是空格分隔符，路径从第 4 字符开始
        let path_raw = &entry[3..];
        if path_raw.is_empty() {
            continue;
        }
        let path = normalize_path(path_raw);
        // rename (R) / copy (C) 条目：第二个 NUL 后是旧路径
        let orig_path = if x == 'R' || x == 'C' {
            if i < parts.len() {
                let old = parts[i];
                i += 1;
                Some(normalize_path(old))
            } else {
                None
            }
        } else {
            None
        };
        result.push(GitFileStatus {
            index: x,
            work_tree: y,
            path,
            orig_path,
        });
    }
    result
}

/// 路径归一化：Windows 反斜杠转正斜杠。
fn normalize_path(path: &str) -> String {
    path.replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change::ConflictType;

    // A2.1 普通条目解析
    #[test]
    fn a2_1_parse_normal_entries() {
        let output = b"M  src/main.rs\0A  src/new.rs\0 D src/deleted.rs\0";
        let result = parse_status(output);
        assert_eq!(result.len(), 3);
        assert_eq!(result[0].index, 'M');
        assert_eq!(result[0].work_tree, ' ');
        assert_eq!(result[0].path, "src/main.rs");
        assert_eq!(result[1].index, 'A');
        assert_eq!(result[1].work_tree, ' ');
        assert_eq!(result[1].path, "src/new.rs");
        assert_eq!(result[2].index, ' ');
        assert_eq!(result[2].work_tree, 'D');
        assert_eq!(result[2].path, "src/deleted.rs");
    }

    // A2.2 rename 条目解析
    #[test]
    fn a2_2_parse_rename_entry() {
        let output = b"R  src/new.rs\0src/old.rs\0";
        let result = parse_status(output);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].index, 'R');
        assert_eq!(result[0].work_tree, ' ');
        assert_eq!(result[0].path, "src/new.rs");
        assert_eq!(result[0].orig_path.as_deref(), Some("src/old.rs"));
    }

    // A2.3 copy 条目解析
    #[test]
    fn a2_3_parse_copy_entry() {
        let output = b"C  src/copy.rs\0src/original.rs\0";
        let result = parse_status(output);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].index, 'C');
        assert_eq!(result[0].work_tree, ' ');
        assert_eq!(result[0].path, "src/copy.rs");
        assert_eq!(result[0].orig_path.as_deref(), Some("src/original.rs"));
    }

    // A2.4 未跟踪条目解析
    #[test]
    fn a2_4_parse_untracked_entry() {
        let output = b"?? src/untracked.rs\0";
        let result = parse_status(output);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].index, '?');
        assert_eq!(result[0].work_tree, '?');
        assert_eq!(result[0].path, "src/untracked.rs");
        assert!(result[0].is_untracked());
    }

    // A2.5 冲突条目解析
    #[test]
    fn a2_5_parse_conflict_entries() {
        let output = b"UU src/conflict.rs\0DD src/both_deleted.rs\0AA src/both_added.rs\0";
        let result = parse_status(output);
        assert_eq!(result.len(), 3);
        assert_eq!(result[0].index, 'U');
        assert_eq!(result[0].work_tree, 'U');
        assert_eq!(result[0].path, "src/conflict.rs");
        assert_eq!(result[1].index, 'D');
        assert_eq!(result[1].work_tree, 'D');
        assert_eq!(result[2].index, 'A');
        assert_eq!(result[2].work_tree, 'A');
        assert!(result[0].is_conflicted());
        assert!(result[1].is_conflicted());
        assert!(result[2].is_conflicted());
    }

    // A2.6 MM 双组条目解析
    #[test]
    fn a2_6_parse_mm_entry() {
        let output = b"MM src/both.rs\0";
        let result = parse_status(output);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].index, 'M');
        assert_eq!(result[0].work_tree, 'M');
        assert_eq!(result[0].path, "src/both.rs");
        assert!(result[0].has_staged());
        assert!(result[0].has_unstaged());
    }

    // A2.7 空输出解析
    #[test]
    fn a2_7_parse_empty_output() {
        let result = parse_status(b"");
        assert!(result.is_empty());
    }

    // A2.8 路径含空格
    #[test]
    fn a2_8_parse_path_with_space() {
        let output = b"M  src/my file.rs\0";
        let result = parse_status(output);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].path, "src/my file.rs");
    }

    // A2.9 路径含 Unicode
    #[test]
    fn a2_9_parse_path_with_unicode() {
        let output = "M  src/中文文件.rs\0".as_bytes();
        let result = parse_status(output);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].path, "src/中文文件.rs");
    }

    // A2.10 Windows 路径分隔符
    #[test]
    fn a2_10_parse_windows_path_separator() {
        let output = b"M  src\\main.rs\0";
        let result = parse_status(output);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].path, "src/main.rs");
    }

    // 派生判断测试
    #[test]
    fn derived_is_conflicted_u_variants() {
        assert_eq!(
            is_conflicted_xy('U', 'M'),
            Some(ConflictType::AddedAdded)
        );
        assert_eq!(
            is_conflicted_xy('M', 'U'),
            Some(ConflictType::AddedAdded)
        );
        assert_eq!(is_conflicted_xy('U', 'U'), Some(ConflictType::AddedAdded));
    }

    #[test]
    fn derived_is_conflicted_dd_aa_cc_tt() {
        assert_eq!(is_conflicted_xy('D', 'D'), Some(ConflictType::Default));
        assert_eq!(is_conflicted_xy('A', 'A'), Some(ConflictType::AddedAdded));
        assert_eq!(is_conflicted_xy('C', 'C'), Some(ConflictType::Default));
        assert_eq!(is_conflicted_xy('T', 'T'), Some(ConflictType::Default));
    }

    #[test]
    fn derived_is_conflicted_non_conflict() {
        assert_eq!(is_conflicted_xy('M', ' '), None);
        assert_eq!(is_conflicted_xy(' ', 'M'), None);
        assert_eq!(is_conflicted_xy('A', ' '), None);
    }

    #[test]
    fn derived_is_tracked_and_not_changed() {
        let s = GitFileStatus::new('M', ' ', "src/main.rs");
        assert!(s.is_tracked());
        assert!(!s.is_not_changed());
        let clean = GitFileStatus::new(' ', ' ', "src/clean.rs");
        assert!(clean.is_not_changed());
    }
}
