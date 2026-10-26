//! Git 仓库状态机检测（git-repo-model change §Requirement: Repository State）
//!
//! 对齐 Rebased `GitRepositoryState` + `GitRepositoryStateProvider`（git4idea/README.md §2.18）。
//! 状态通过检测 `.git/` 目录下的元数据文件确定（D9：从 backend/src/git.rs 的 `op_in_progress`
//! 迁移并扩展，增加 BISECT_LOG 检测）。
//!
//! ## 状态优先级
//!
//! 同时存在多个状态文件时（罕见但理论可能），按优先级返回首个匹配（D9）：
//! Rebasing > Merging > CherryPicking > Reverting > Bisecting > Normal

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Git 仓库状态机枚举（对齐 Rebased `GitRepositoryState`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitRepositoryState {
    /// 正常状态（无进行中操作）
    Normal,
    /// merge 进行中（`.git/MERGE_HEAD` 存在）
    Merging,
    /// rebase 进行中（`.git/rebase-merge` 或 `.git/rebase-apply` 目录存在）
    Rebasing,
    /// revert 进行中（`.git/REVERT_HEAD` 存在）
    Reverting,
    /// cherry-pick 进行中（`.git/CHERRY_PICK_HEAD` 存在）
    CherryPicking,
    /// bisect 进行中（`.git/BISECT_LOG` 存在，D9 扩展）
    Bisecting,
}

impl Default for GitRepositoryState {
    fn default() -> Self {
        Self::Normal
    }
}

impl GitRepositoryState {
    /// 状态机字符串表示（用于 API JSON 响应的 state 字段）。
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Merging => "merging",
            Self::Rebasing => "rebasing",
            Self::Reverting => "reverting",
            Self::CherryPicking => "cherry_picking",
            Self::Bisecting => "bisecting",
        }
    }
}

impl std::fmt::Display for GitRepositoryState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 检测 gitdir 下的状态文件，返回当前 GitRepositoryState（D9 + A3.7-A3.9）。
///
/// 优先级（A3.7 多状态并存时按优先级）：Rebasing > Merging > CherryPicking > Reverting > Bisecting > Normal
///
/// # 参数
///
/// - `gitdir`：canonical gitdir 路径（standard 仓库是 `.git/` 目录；
///   linked worktree 是主仓 `.git/worktrees/<name>/`；bare 仓库与 root 相同）
///
/// # 算法
///
/// 1. 检测 `gitdir/rebase-merge` 或 `gitdir/rebase-apply` 目录存在 → Rebasing
/// 2. 检测 `gitdir/MERGE_HEAD` 文件存在 → Merging
/// 3. 检测 `gitdir/CHERRY_PICK_HEAD` 文件存在 → CherryPicking
/// 4. 检测 `gitdir/REVERT_HEAD` 文件存在 → Reverting
/// 5. 检测 `gitdir/BISECT_LOG` 文件存在 → Bisecting
/// 6. 无上述元数据 → Normal
pub fn detect_state(gitdir: &Path) -> GitRepositoryState {
    // 优先级 1：Rebasing（rebase-merge 或 rebase-apply 目录存在）
    if gitdir.join("rebase-merge").is_dir() || gitdir.join("rebase-apply").is_dir() {
        return GitRepositoryState::Rebasing;
    }
    // 优先级 2：Merging（MERGE_HEAD 文件存在）
    if gitdir.join("MERGE_HEAD").is_file() {
        return GitRepositoryState::Merging;
    }
    // 优先级 3：CherryPicking（CHERRY_PICK_HEAD 文件存在）
    if gitdir.join("CHERRY_PICK_HEAD").is_file() {
        return GitRepositoryState::CherryPicking;
    }
    // 优先级 4：Reverting（REVERT_HEAD 文件存在）
    if gitdir.join("REVERT_HEAD").is_file() {
        return GitRepositoryState::Reverting;
    }
    // 优先级 5：Bisecting（BISECT_LOG 文件存在，D9 扩展）
    if gitdir.join("BISECT_LOG").is_file() {
        return GitRepositoryState::Bisecting;
    }
    // 默认：Normal
    GitRepositoryState::Normal
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn detects_normal_state() {
        let dir = tempdir().unwrap();
        let gitdir = dir.path();
        assert_eq!(detect_state(gitdir), GitRepositoryState::Normal);
    }

    #[test]
    fn detects_merging_state() {
        let dir = tempdir().unwrap();
        let gitdir = dir.path();
        fs::write(gitdir.join("MERGE_HEAD"), "abc123\n").unwrap();
        assert_eq!(detect_state(gitdir), GitRepositoryState::Merging);
    }

    #[test]
    fn detects_rebasing_state_via_rebase_merge() {
        let dir = tempdir().unwrap();
        let gitdir = dir.path();
        fs::create_dir_all(gitdir.join("rebase-merge")).unwrap();
        assert_eq!(detect_state(gitdir), GitRepositoryState::Rebasing);
    }

    #[test]
    fn detects_rebasing_state_via_rebase_apply() {
        let dir = tempdir().unwrap();
        let gitdir = dir.path();
        fs::create_dir_all(gitdir.join("rebase-apply")).unwrap();
        assert_eq!(detect_state(gitdir), GitRepositoryState::Rebasing);
    }

    #[test]
    fn detects_cherry_picking_state() {
        let dir = tempdir().unwrap();
        let gitdir = dir.path();
        fs::write(gitdir.join("CHERRY_PICK_HEAD"), "abc123\n").unwrap();
        assert_eq!(detect_state(gitdir), GitRepositoryState::CherryPicking);
    }

    #[test]
    fn detects_reverting_state() {
        let dir = tempdir().unwrap();
        let gitdir = dir.path();
        fs::write(gitdir.join("REVERT_HEAD"), "abc123\n").unwrap();
        assert_eq!(detect_state(gitdir), GitRepositoryState::Reverting);
    }

    #[test]
    fn detects_bisecting_state() {
        let dir = tempdir().unwrap();
        let gitdir = dir.path();
        fs::write(gitdir.join("BISECT_LOG"), "abc123\n").unwrap();
        assert_eq!(detect_state(gitdir), GitRepositoryState::Bisecting);
    }

    #[test]
    fn rebasing_takes_priority_over_merging() {
        // A3.7 多状态并存时按优先级：Rebasing > Merging
        let dir = tempdir().unwrap();
        let gitdir = dir.path();
        fs::create_dir_all(gitdir.join("rebase-merge")).unwrap();
        fs::write(gitdir.join("MERGE_HEAD"), "abc123\n").unwrap();
        assert_eq!(detect_state(gitdir), GitRepositoryState::Rebasing);
    }

    #[test]
    fn merging_takes_priority_over_cherry_picking() {
        // A3.7 优先级：Merging > CherryPicking
        let dir = tempdir().unwrap();
        let gitdir = dir.path();
        fs::write(gitdir.join("MERGE_HEAD"), "abc123\n").unwrap();
        fs::write(gitdir.join("CHERRY_PICK_HEAD"), "def456\n").unwrap();
        assert_eq!(detect_state(gitdir), GitRepositoryState::Merging);
    }

    #[test]
    fn cherry_picking_takes_priority_over_reverting() {
        // A3.7 优先级：CherryPicking > Reverting
        let dir = tempdir().unwrap();
        let gitdir = dir.path();
        fs::write(gitdir.join("CHERRY_PICK_HEAD"), "abc123\n").unwrap();
        fs::write(gitdir.join("REVERT_HEAD"), "def456\n").unwrap();
        assert_eq!(detect_state(gitdir), GitRepositoryState::CherryPicking);
    }

    #[test]
    fn reverting_takes_priority_over_bisecting() {
        // A3.7 优先级：Reverting > Bisecting
        let dir = tempdir().unwrap();
        let gitdir = dir.path();
        fs::write(gitdir.join("REVERT_HEAD"), "abc123\n").unwrap();
        fs::write(gitdir.join("BISECT_LOG"), "def456\n").unwrap();
        assert_eq!(detect_state(gitdir), GitRepositoryState::Reverting);
    }

    #[test]
    fn state_serializes_to_snake_case() {
        // A1.1 序列化字段：state 取值为 "normal" | "merging" | ... 之一
        assert_eq!(GitRepositoryState::Normal.as_str(), "normal");
        assert_eq!(GitRepositoryState::Merging.as_str(), "merging");
        assert_eq!(GitRepositoryState::Rebasing.as_str(), "rebasing");
        assert_eq!(GitRepositoryState::Reverting.as_str(), "reverting");
        assert_eq!(
            GitRepositoryState::CherryPicking.as_str(),
            "cherry_picking"
        );
        assert_eq!(GitRepositoryState::Bisecting.as_str(), "bisecting");
    }

    #[test]
    fn state_serializes_via_serde_json() {
        let json = serde_json::to_string(&GitRepositoryState::Merging).unwrap();
        assert_eq!(json, "\"merging\"");
        let json = serde_json::to_string(&GitRepositoryState::CherryPicking).unwrap();
        assert_eq!(json, "\"cherry_picking\"");
    }
}
