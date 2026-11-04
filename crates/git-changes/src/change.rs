//! `Change` / `ChangeType` / `ConflictType` + XY → ChangeType 分类 + 冲突识别。
//!
//! 对齐 Rebased `GitChangesCollector` / `GitChangeType` / `Change` / `ConflictType`。

use serde::{Deserialize, Serialize};

use crate::status::GitFileStatus;

/// 变更类型枚举（对齐 Rebased `ChangeType`）。
///
/// 序列化为单字符字符串（"M"/"A"/"D"/"R"/"C"/"T"/"U"）保持与 MVP `ChangeEntry.status: String`
/// 的 JSON 向后兼容。
///
/// P0-3 修复：自定义 Serialize/Deserialize 实现单字符序列化（替代 `#[serde(rename_all = "UPPERCASE")]`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeType {
    /// 已添加（C/A → ADDED，beforePath=null）
    Added,
    /// 已修改（M/T → MODIFIED）
    Modified,
    /// 已删除（D → DELETED，afterPath=null）
    Deleted,
    /// 重命名（R → RENAMED，beforePath=origPath, afterPath=path）
    Renamed,
    /// 复制（C → COPIED，beforePath=origPath, afterPath=path）
    Copied,
    /// 类型变更（T → TYPE_CHANGED）
    TypeChanged,
    /// 冲突（U → MERGED_WITH_CONFLICTS）
    MergedWithConflicts,
}

impl Serialize for ChangeType {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.as_char().to_string())
    }
}

impl<'de> Deserialize<'de> for ChangeType {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        if s.is_empty() {
            return Err(serde::de::Error::custom("ChangeType 字符串为空"));
        }
        ChangeType::from_char(s.chars().next().unwrap())
            .ok_or_else(|| serde::de::Error::custom(format!("未知 ChangeType 字符: {}", s)))
    }
}

impl ChangeType {
    /// 序列化为单字符（与 MVP `ChangeEntry.status` 字符串字面值兼容）。
    pub fn as_char(&self) -> char {
        match self {
            ChangeType::Added => 'A',
            ChangeType::Modified => 'M',
            ChangeType::Deleted => 'D',
            ChangeType::Renamed => 'R',
            ChangeType::Copied => 'C',
            ChangeType::TypeChanged => 'T',
            ChangeType::MergedWithConflicts => 'U',
        }
    }

    /// 从单字符反序列化（与 MVP `ChangeEntry.status` 字符串字面值兼容）。
    pub fn from_char(c: char) -> Option<Self> {
        match c {
            'A' => Some(ChangeType::Added),
            'M' => Some(ChangeType::Modified),
            'D' => Some(ChangeType::Deleted),
            'R' => Some(ChangeType::Renamed),
            'C' => Some(ChangeType::Copied),
            'T' => Some(ChangeType::TypeChanged),
            'U' => Some(ChangeType::MergedWithConflicts),
            _ => None,
        }
    }
}

/// 冲突类型枚举（对齐 Rebased `ConflictType`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictType {
    /// 默认冲突（DD/CC/TT）
    Default,
    /// 双方新增（AA/U*/*U）
    AddedAdded,
    /// 删除-修改（DU/UD）
    DeletedModified,
    /// 修改-删除（UD/DU）
    ModifiedDeleted,
}

/// 单文件变更（对齐 Rebased `Change`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// 文件路径（仓库相对路径，统一 `/` 分隔符）
    pub file: String,
    /// 变更前版本路径（ADDED 时为 None，DELETED 时为 Some(path)）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_revision: Option<String>,
    /// 变更后版本路径（DELETED 时为 None，其他为 Some(path)）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_revision: Option<String>,
    /// 变更类型
    pub change_type: ChangeType,
    /// 冲突类型（仅 MergedWithConflicts 时填充）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict_type: Option<ConflictType>,
    /// 是否已 staged（index 有变更）
    #[serde(default)]
    pub staged: bool,
    /// 变更所属仓库 ID（审计 F2-08：多仓库项目下区分来源）。
    ///
    /// `None` 表示单仓库场景 / 旧数据（序列化时跳过，保持 JSON 向后兼容）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_id: Option<String>,
    /// 变更实际所在的文件系统根（审计 F2-09：子模块变更用子模块根，父仓变更用父仓根）。
    ///
    /// 子模块内部路径是**相对子模块根**的，仅有 `file` 无法区分「父仓的 x.rs」与
    /// 「子模块里的 x.rs」；`root` 提供分桶键，避免给 `file` 加强制前缀破坏
    /// `git show HEAD:<path>` 语义（审计建议的"分桶"方案）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
}

impl Change {
    /// 构造一个普通变更。
    pub fn new(file: impl Into<String>, change_type: ChangeType) -> Self {
        Self {
            file: file.into(),
            before_revision: None,
            after_revision: None,
            change_type,
            conflict_type: None,
            staged: false,
            repo_id: None,
            root: None,
        }
    }
}

/// 冲突组合识别（对齐 Rebased `GitIndexStatusUtil.isConflicted`）。
///
/// 返回 `Some(ConflictType)` 表示冲突，`None` 表示非冲突。
///
/// | (X, Y) | ConflictType |
/// |---|---|
/// | (U, *) | AddedAdded（index 侧 unmerged） |
/// | (*, U) | AddedAdded（worktree 侧 unmerged） |
/// | (D, D) | Default（both deleted） |
/// | (A, A) | AddedAdded（both added） |
/// | (C, C) | Default（both copied） |
/// | (T, T) | Default（both type-changed） |
pub fn is_conflicted(index: char, work_tree: char) -> Option<ConflictType> {
    if index == 'U' || work_tree == 'U' {
        return Some(ConflictType::AddedAdded);
    }
    if index == 'D' && work_tree == 'D' {
        return Some(ConflictType::Default);
    }
    if index == 'A' && work_tree == 'A' {
        return Some(ConflictType::AddedAdded);
    }
    if (index == 'C' && work_tree == 'C') || (index == 'T' && work_tree == 'T') {
        return Some(ConflictType::Default);
    }
    None
}

/// XY → ChangeType 分类（对齐 Rebased `GitChangesCollector`）。
///
/// 分类规则：
/// - `C`/`A` → Added（beforePath=null, afterPath=path）
/// - `U` → MergedWithConflicts（beforePath=path, afterPath=path）
/// - `M` → Modified（beforePath=path, afterPath=path）
/// - `D` → Deleted（beforePath=path, afterPath=null）
/// - `R` → Renamed（beforePath=origPath, afterPath=path）
/// - `C` → Copied（beforePath=origPath, afterPath=path）
/// - `T` → TypeChanged（beforePath=path, afterPath=path）
/// - `?` → Added（未跟踪，beforePath=null, afterPath=path）
/// - `!` → 忽略，不进 ChangeList
///
/// # staged 标记
///
/// `staged` = index 非 ` `/`?`/`!`（即 X 位置有变更）。
pub fn classify(status: &GitFileStatus) -> Option<Change> {
    let x = status.index;
    let y = status.work_tree;
    let path = &status.path;
    // 忽略文件不进 ChangeList
    if x == '!' && y == '!' {
        return None;
    }
    // 未跟踪文件视为 Added
    if x == '?' && y == '?' {
        return Some(Change {
            file: path.clone(),
            before_revision: None,
            after_revision: Some(path.clone()),
            change_type: ChangeType::Added,
            conflict_type: None,
            staged: false,
            repo_id: None,
            root: None,
        });
    }
    // 冲突文件
    let conflict = is_conflicted(x, y);
    if let Some(ct) = conflict {
        return Some(Change {
            file: path.clone(),
            before_revision: Some(path.clone()),
            after_revision: Some(path.clone()),
            change_type: ChangeType::MergedWithConflicts,
            conflict_type: Some(ct),
            staged: x != ' ' && x != '?' && x != '!',
            repo_id: None,
            root: None,
        });
    }
    // staged 标记
    let staged = x != ' ' && x != '?' && x != '!';
    // XY → ChangeType（P1-3：显式分支表，去掉守卫 `if x == 'A'` 与死分支 `('A', ' ')`）
    // 原代码 `('A', _) | ('C', ' ') if x == 'A'` 的守卫使 `('A', ' ')` 被首条覆盖，
    // 后续 `('A', ' ')` 分支永不命中属于死代码；重构为 if-else 链消除死分支。
    let (change_type, before, after) = if x == 'A' {
        (ChangeType::Added, None, Some(path.clone()))
    } else if x == 'C' && y == ' ' {
        (
            ChangeType::Copied,
            status.orig_path.clone(),
            Some(path.clone()),
        )
    } else if x == 'R' && y == ' ' {
        (
            ChangeType::Renamed,
            status.orig_path.clone(),
            Some(path.clone()),
        )
    } else if x == 'M' || (x == ' ' && y == 'M') {
        (ChangeType::Modified, Some(path.clone()), Some(path.clone()))
    } else if x == 'D' || (x == ' ' && y == 'D') {
        (ChangeType::Deleted, Some(path.clone()), None)
    } else if x == 'T' || (x == ' ' && y == 'T') {
        (ChangeType::TypeChanged, Some(path.clone()), Some(path.clone()))
    } else if x == ' ' && y == 'A' {
        (ChangeType::Added, None, Some(path.clone()))
    } else {
        (ChangeType::Modified, Some(path.clone()), Some(path.clone()))
    };
    Some(Change {
        file: path.clone(),
        before_revision: before,
        after_revision: after,
        change_type,
        conflict_type: None,
        staged,
        repo_id: None,
        root: None,
    })
}

/// MM 双组分类：同时归入 staged 与 unstaged 两组。
///
/// 当 `index='M'` 且 `work_tree='M'` 时，文件同时有 staged 修改和 unstaged 修改，
/// 返回两个 `Change`：一个 `staged=true`，一个 `staged=false`。
/// 其他情况返回单个 `Change`（与 `classify` 一致）。
pub fn classify_both(status: &GitFileStatus) -> Vec<Change> {
    let x = status.index;
    let y = status.work_tree;
    // MM 双组：同时归入 staged 与 unstaged
    if x == 'M' && y == 'M' {
        let path = &status.path;
        let staged_change = Change {
            file: path.clone(),
            before_revision: Some(path.clone()),
            after_revision: Some(path.clone()),
            change_type: ChangeType::Modified,
            conflict_type: None,
            staged: true,
            repo_id: None,
            root: None,
        };
        let unstaged_change = Change {
            file: path.clone(),
            before_revision: Some(path.clone()),
            after_revision: Some(path.clone()),
            change_type: ChangeType::Modified,
            conflict_type: None,
            staged: false,
            repo_id: None,
            root: None,
        };
        return vec![staged_change, unstaged_change];
    }
    // 其他情况返回单个（与 classify 一致）
    match classify(status) {
        Some(c) => vec![c],
        None => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::GitFileStatus;

    // A3.1 Added
    #[test]
    fn a3_1_classify_added() {
        let s = GitFileStatus::new('A', ' ', "src/new.rs");
        let c = classify(&s).unwrap();
        assert_eq!(c.change_type, ChangeType::Added);
        assert_eq!(c.before_revision, None);
        assert_eq!(c.after_revision.as_deref(), Some("src/new.rs"));
        assert_eq!(c.conflict_type, None);
        assert!(c.staged);
    }

    // A3.2 Modified
    #[test]
    fn a3_2_classify_modified() {
        let s = GitFileStatus::new('M', ' ', "src/main.rs");
        let c = classify(&s).unwrap();
        assert_eq!(c.change_type, ChangeType::Modified);
        assert_eq!(c.before_revision.as_deref(), Some("src/main.rs"));
        assert_eq!(c.after_revision.as_deref(), Some("src/main.rs"));
        assert_eq!(c.conflict_type, None);
        assert!(c.staged);
    }

    // A3.3 Deleted
    #[test]
    fn a3_3_classify_deleted() {
        let s = GitFileStatus::new(' ', 'D', "src/deleted.rs");
        let c = classify(&s).unwrap();
        assert_eq!(c.change_type, ChangeType::Deleted);
        assert_eq!(c.before_revision.as_deref(), Some("src/deleted.rs"));
        assert_eq!(c.after_revision, None);
        assert_eq!(c.conflict_type, None);
        assert!(!c.staged);
    }

    // A3.4 Renamed
    #[test]
    fn a3_4_classify_renamed() {
        let s = GitFileStatus::with_orig_path('R', ' ', "src/new.rs", "src/old.rs");
        let c = classify(&s).unwrap();
        assert_eq!(c.change_type, ChangeType::Renamed);
        assert_eq!(c.before_revision.as_deref(), Some("src/old.rs"));
        assert_eq!(c.after_revision.as_deref(), Some("src/new.rs"));
        assert_eq!(c.conflict_type, None);
    }

    // A3.5 Copied
    #[test]
    fn a3_5_classify_copied() {
        let s = GitFileStatus::with_orig_path('C', ' ', "src/copy.rs", "src/original.rs");
        let c = classify(&s).unwrap();
        assert_eq!(c.change_type, ChangeType::Copied);
        assert_eq!(c.before_revision.as_deref(), Some("src/original.rs"));
        assert_eq!(c.after_revision.as_deref(), Some("src/copy.rs"));
    }

    // A3.6 TypeChanged
    #[test]
    fn a3_6_classify_type_changed() {
        let s = GitFileStatus::new('T', ' ', "src/file");
        let c = classify(&s).unwrap();
        assert_eq!(c.change_type, ChangeType::TypeChanged);
        assert_eq!(c.before_revision.as_deref(), Some("src/file"));
        assert_eq!(c.after_revision.as_deref(), Some("src/file"));
    }

    // A3.7 MergedWithConflicts
    #[test]
    fn a3_7_classify_merged_with_conflicts() {
        let s = GitFileStatus::new('U', 'U', "src/conflict.rs");
        let c = classify(&s).unwrap();
        assert_eq!(c.change_type, ChangeType::MergedWithConflicts);
        assert_eq!(c.before_revision.as_deref(), Some("src/conflict.rs"));
        assert_eq!(c.after_revision.as_deref(), Some("src/conflict.rs"));
        assert_eq!(c.conflict_type, Some(ConflictType::AddedAdded));
    }

    // A3.8 未跟踪
    #[test]
    fn a3_8_classify_untracked() {
        let s = GitFileStatus::new('?', '?', "src/untracked.rs");
        let c = classify(&s).unwrap();
        assert_eq!(c.change_type, ChangeType::Added);
        assert_eq!(c.before_revision, None);
        assert_eq!(c.after_revision.as_deref(), Some("src/untracked.rs"));
        assert!(!c.staged);
    }

    // A3.9 冲突组合 DD
    #[test]
    fn a3_9_conflict_dd() {
        assert_eq!(is_conflicted('D', 'D'), Some(ConflictType::Default));
    }

    // A3.10 冲突组合 AA
    #[test]
    fn a3_10_conflict_aa() {
        assert_eq!(is_conflicted('A', 'A'), Some(ConflictType::AddedAdded));
    }

    // A3.11 冲突组合 U*
    #[test]
    fn a3_11_conflict_u_star() {
        assert_eq!(is_conflicted('U', 'M'), Some(ConflictType::AddedAdded));
    }

    // A3.12 冲突组合 *U
    #[test]
    fn a3_12_conflict_star_u() {
        assert_eq!(is_conflicted('M', 'U'), Some(ConflictType::AddedAdded));
    }

    // A3.13 冲突组合非冲突
    #[test]
    fn a3_13_conflict_non_conflict() {
        assert_eq!(is_conflicted('M', ' '), None);
    }

    // A3.14 MM 双组分类
    #[test]
    fn a3_14_classify_both_mm() {
        let s = GitFileStatus::new('M', 'M', "src/both.rs");
        let changes = classify_both(&s);
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].change_type, ChangeType::Modified);
        assert!(changes[0].staged);
        assert_eq!(changes[1].change_type, ChangeType::Modified);
        assert!(!changes[1].staged);
    }

    // ChangeType 序列化为单字符
    #[test]
    fn change_type_as_char_roundtrip() {
        for ct in [
            ChangeType::Added,
            ChangeType::Modified,
            ChangeType::Deleted,
            ChangeType::Renamed,
            ChangeType::Copied,
            ChangeType::TypeChanged,
            ChangeType::MergedWithConflicts,
        ] {
            let c = ct.as_char();
            assert_eq!(ChangeType::from_char(c), Some(ct));
        }
    }

    // 忽略文件不进 ChangeList
    #[test]
    fn classify_ignored_returns_none() {
        let s = GitFileStatus::new('!', '!', "src/ignored.rs");
        assert!(classify(&s).is_none());
    }
}
