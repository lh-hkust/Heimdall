//! `GitStageTracker` 项目级状态跟踪器 + `RootState` + 三方投影。
//!
//! 对齐 Rebased `GitStageTracker.kt` / `RootState`。
//!
//! ## 数据模型
//!
//! ```text
//! GitStageTracker (项目级)
//!   └── root_states: HashMap<RepoId, Arc<RwLock<RootState>>>
//!         └── RootState
//!               ├── root: PathBuf
//!               ├── initialized: bool
//!               └── statuses: HashMap<String, GitFileStatus> # path → status
//! ```
//!
//! ## 三方投影
//!
//! - `staged_statuses`：index 非 ` `/`?`/`!` 的条目（HEAD↔Staged 差异）
//! - `unstaged_statuses`：work_tree 非 ` `/`?`/`!` 的条目（Staged↔Local 差异）
//! - `has_head(path)`：tracked 且 index 非 'A' 且非 (index=' ' 且 work_tree='A')
//! - `has_staged(path)`：tracked 且 index 非 'D'
//! - `has_local(path)`：work_tree 非 'D'

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::RwLock;

use crate::status::GitFileStatus;

/// 单仓库的状态根（对齐 Rebased `RootState`）。
#[derive(Debug, Clone)]
pub struct RootState {
    /// 仓库根路径（canonical）
    pub root: PathBuf,
    /// 是否已初始化（首次 `git status` 后为 true）
    pub initialized: bool,
    /// path → GitFileStatus 映射
    pub statuses: HashMap<String, GitFileStatus>,
}

impl RootState {
    /// 构造未初始化的 RootState。
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            initialized: false,
            statuses: HashMap::new(),
        }
    }
}

/// 项目级 GitStageTracker（对齐 Rebased `GitStageTracker.kt`）。
///
/// 维护每仓库的 `HashMap<path, GitFileStatus>`，提供三方状态投影。
/// 使用 `RwLock` 保护并发读写（多读单写）。
pub struct GitStageTracker {
    /// repo_id → RootState（Arc<RwLock> 允许并发读）
    root_states: RwLock<HashMap<String, Arc<RwLock<RootState>>>>,
}

impl Default for GitStageTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl GitStageTracker {
    /// 构造空的 GitStageTracker。
    pub fn new() -> Self {
        Self {
            root_states: RwLock::new(HashMap::new()),
        }
    }

    /// 注册项目（构造未初始化的 RootState）。
    pub async fn register_project(&self, repo_id: &str, root: PathBuf) {
        let mut states = self.root_states.write().await;
        states.insert(repo_id.to_string(), Arc::new(RwLock::new(RootState::new(root))));
    }

    /// 注销项目（移除 RootState）。
    pub async fn unregister_project(&self, repo_id: &str) {
        let mut states = self.root_states.write().await;
        states.remove(repo_id);
    }

    /// 刷新仓库状态（整体替换 statuses，标记 initialized=true）。
    ///
    /// P2-1 修复：先 clone Arc 后 drop 读锁再获取写锁，避免持读锁 await 写锁
    /// （同构 experience_holding-lock-await-subprocess-blocks-get-60s.md）。
    pub async fn refresh(&self, repo_id: &str, git_statuses: Vec<GitFileStatus>) -> bool {
        let state_arc = {
            let states = self.root_states.read().await;
            match states.get(repo_id) {
                Some(arc) => arc.clone(),
                None => return false,
            }
        };
        // 读锁已释放，安全获取内层写锁
        let mut state = state_arc.write().await;
        // 整体替换（非合并），与 Rebased `doUpdateState` 一致
        state.statuses.clear();
        for s in git_statuses {
            state.statuses.insert(s.path.clone(), s);
        }
        state.initialized = true;
        true
    }

    /// 是否已初始化。
    pub async fn is_initialized(&self, repo_id: &str) -> bool {
        let states = self.root_states.read().await;
        let Some(state_arc) = states.get(repo_id) else {
            return false;
        };
        let state = state_arc.read().await;
        state.initialized
    }

    /// 获取单文件状态（未初始化返回 None，无记录返回 None）。
    pub async fn status(&self, repo_id: &str, path: &str) -> Option<GitFileStatus> {
        let states = self.root_states.read().await;
        let state_arc = states.get(repo_id)?;
        let state = state_arc.read().await;
        if !state.initialized {
            return None;
        }
        state.statuses.get(path).cloned()
    }

    /// staged 投影：index 非 ` `/`?`/`!` 的条目（HEAD↔Staged 差异）。
    pub async fn staged_statuses(&self, repo_id: &str) -> Vec<GitFileStatus> {
        let states = self.root_states.read().await;
        let Some(state_arc) = states.get(repo_id) else {
            return vec![];
        };
        let state = state_arc.read().await;
        state
            .statuses
            .values()
            .filter(|s| s.has_staged())
            .cloned()
            .collect()
    }

    /// unstaged 投影：work_tree 非 ` `/`?`/`!` 的条目（Staged↔Local 差异）。
    pub async fn unstaged_statuses(&self, repo_id: &str) -> Vec<GitFileStatus> {
        let states = self.root_states.read().await;
        let Some(state_arc) = states.get(repo_id) else {
            return vec![];
        };
        let state = state_arc.read().await;
        state
            .statuses
            .values()
            .filter(|s| s.has_unstaged())
            .cloned()
            .collect()
    }

    /// 三方状态查询：是否含 HEAD 版本。
    ///
    /// `has(HEAD)`：tracked 且 index 非 'A' 且非 (index=' ' 且 work_tree='A')。
    pub async fn has_head(&self, repo_id: &str, path: &str) -> bool {
        let Some(s) = self.status(repo_id, path).await else {
            return false;
        };
        s.is_tracked() && s.index != 'A' && !(s.index == ' ' && s.work_tree == 'A')
    }

    /// 三方状态查询：是否含 Staged 版本。
    ///
    /// `has(STAGED)`：tracked 且 index 非 'D'。
    pub async fn has_staged_version(&self, repo_id: &str, path: &str) -> bool {
        let Some(s) = self.status(repo_id, path).await else {
            return false;
        };
        s.is_tracked() && s.index != 'D'
    }

    /// 三方状态查询：是否含 Local 版本。
    ///
    /// `has(LOCAL)`：work_tree 非 'D'。
    pub async fn has_local(&self, repo_id: &str, path: &str) -> bool {
        let Some(s) = self.status(repo_id, path).await else {
            return false;
        };
        s.work_tree != 'D'
    }

    /// 获取所有有变更的根（statuses 非空）。
    pub async fn changed_roots(&self) -> Vec<String> {
        let states = self.root_states.read().await;
        let mut result = vec![];
        for (repo_id, state_arc) in states.iter() {
            let state = state_arc.read().await;
            if !state.statuses.is_empty() {
                result.push(repo_id.clone());
            }
        }
        result
    }

    /// 获取所有有 staged 变更的根。
    pub async fn staged_roots(&self) -> Vec<String> {
        let states = self.root_states.read().await;
        let mut result = vec![];
        for (repo_id, state_arc) in states.iter() {
            let state = state_arc.read().await;
            if state.statuses.values().any(|s| s.has_staged()) {
                result.push(repo_id.clone());
            }
        }
        result
    }

    /// 获取所有有冲突的根。
    pub async fn conflicted_roots(&self) -> Vec<String> {
        let states = self.root_states.read().await;
        let mut result = vec![];
        for (repo_id, state_arc) in states.iter() {
            let state = state_arc.read().await;
            if state.statuses.values().any(|s| s.is_conflicted()) {
                result.push(repo_id.clone());
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_status(index: char, work_tree: char, path: &str) -> GitFileStatus {
        GitFileStatus::new(index, work_tree, path)
    }

    // A5.1 GitStageTracker 初始化
    #[tokio::test]
    async fn a5_1_register_project() {
        let tracker = GitStageTracker::new();
        tracker
            .register_project("repo1", PathBuf::from("/tmp/repo1"))
            .await;
        assert!(!tracker.is_initialized("repo1").await);
    }

    // A5.2 首次刷新
    #[tokio::test]
    async fn a5_2_first_refresh() {
        let tracker = GitStageTracker::new();
        tracker
            .register_project("repo1", PathBuf::from("/tmp/repo1"))
            .await;
        let statuses = vec![
            make_status('M', ' ', "src/main.rs"),
            make_status('A', ' ', "src/new.rs"),
        ];
        let ok = tracker.refresh("repo1", statuses).await;
        assert!(ok);
        assert!(tracker.is_initialized("repo1").await);
        let s = tracker.status("repo1", "src/main.rs").await;
        assert!(s.is_some());
    }

    // A5.3 增量刷新（整体替换）
    #[tokio::test]
    async fn a5_3_incremental_refresh_replaces() {
        let tracker = GitStageTracker::new();
        tracker
            .register_project("repo1", PathBuf::from("/tmp/repo1"))
            .await;
        tracker
            .refresh(
                "repo1",
                vec![make_status('M', ' ', "src/old.rs")],
            )
            .await;
        // 新刷新不含 src/old.rs，含 src/new.rs
        tracker
            .refresh(
                "repo1",
                vec![make_status('A', ' ', "src/new.rs")],
            )
            .await;
        let s_old = tracker.status("repo1", "src/old.rs").await;
        assert!(s_old.is_none(), "整体替换应移除旧条目");
        let s_new = tracker.status("repo1", "src/new.rs").await;
        assert!(s_new.is_some());
    }

    // A5.4 staged 投影
    #[tokio::test]
    async fn a5_4_staged_projection() {
        let tracker = GitStageTracker::new();
        tracker
            .register_project("repo1", PathBuf::from("/tmp/repo1"))
            .await;
        tracker
            .refresh(
                "repo1",
                vec![make_status('M', ' ', "src/staged.rs")],
            )
            .await;
        let staged = tracker.staged_statuses("repo1").await;
        assert_eq!(staged.len(), 1);
        assert_eq!(staged[0].path, "src/staged.rs");
    }

    // A5.5 unstaged 投影
    #[tokio::test]
    async fn a5_5_unstaged_projection() {
        let tracker = GitStageTracker::new();
        tracker
            .register_project("repo1", PathBuf::from("/tmp/repo1"))
            .await;
        tracker
            .refresh(
                "repo1",
                vec![make_status(' ', 'M', "src/unstaged.rs")],
            )
            .await;
        let unstaged = tracker.unstaged_statuses("repo1").await;
        assert_eq!(unstaged.len(), 1);
        assert_eq!(unstaged[0].path, "src/unstaged.rs");
    }

    // A5.6 MM 双路投影
    #[tokio::test]
    async fn a5_6_mm_dual_projection() {
        let tracker = GitStageTracker::new();
        tracker
            .register_project("repo1", PathBuf::from("/tmp/repo1"))
            .await;
        tracker
            .refresh(
                "repo1",
                vec![make_status('M', 'M', "src/both.rs")],
            )
            .await;
        let staged = tracker.staged_statuses("repo1").await;
        let unstaged = tracker.unstaged_statuses("repo1").await;
        assert_eq!(staged.len(), 1);
        assert_eq!(unstaged.len(), 1);
        assert_eq!(staged[0].path, "src/both.rs");
        assert_eq!(unstaged[0].path, "src/both.rs");
    }

    // A5.7 项目关闭清理
    #[tokio::test]
    async fn a5_7_unregister_project() {
        let tracker = GitStageTracker::new();
        tracker
            .register_project("repo1", PathBuf::from("/tmp/repo1"))
            .await;
        tracker.unregister_project("repo1").await;
        assert!(!tracker.is_initialized("repo1").await);
    }

    // A5.8 has_head
    #[tokio::test]
    async fn a5_8_has_head() {
        let tracker = GitStageTracker::new();
        tracker
            .register_project("repo1", PathBuf::from("/tmp/repo1"))
            .await;
        // M (staged modified) → has_head=true（tracked 且 index 非 A 且非 (空,A)）
        tracker
            .refresh("repo1", vec![make_status('M', ' ', "src/main.rs")])
            .await;
        assert!(tracker.has_head("repo1", "src/main.rs").await);
        // A (staged added) → has_head=false（index='A'）
        tracker
            .refresh("repo1", vec![make_status('A', ' ', "src/new.rs")])
            .await;
        assert!(!tracker.has_head("repo1", "src/new.rs").await);
    }

    // A5.9 has_staged_version
    #[tokio::test]
    async fn a5_9_has_staged_version() {
        let tracker = GitStageTracker::new();
        tracker
            .register_project("repo1", PathBuf::from("/tmp/repo1"))
            .await;
        // M → has_staged_version=true（tracked 且 index 非 D）
        tracker
            .refresh("repo1", vec![make_status('M', ' ', "src/main.rs")])
            .await;
        assert!(tracker.has_staged_version("repo1", "src/main.rs").await);
        // D (staged deleted) → has_staged_version=false（index='D'）
        tracker
            .refresh("repo1", vec![make_status('D', ' ', "src/deleted.rs")])
            .await;
        assert!(!tracker.has_staged_version("repo1", "src/deleted.rs").await);
    }

    // A5.10 has_local
    #[tokio::test]
    async fn a5_10_has_local() {
        let tracker = GitStageTracker::new();
        tracker
            .register_project("repo1", PathBuf::from("/tmp/repo1"))
            .await;
        //  M (unstaged modified) → has_local=true（work_tree 非 D）
        tracker
            .refresh("repo1", vec![make_status(' ', 'M', "src/main.rs")])
            .await;
        assert!(tracker.has_local("repo1", "src/main.rs").await);
        //  D (unstaged deleted) → has_local=false（work_tree='D'）
        tracker
            .refresh("repo1", vec![make_status(' ', 'D', "src/deleted.rs")])
            .await;
        assert!(!tracker.has_local("repo1", "src/deleted.rs").await);
    }

    // A5.11 GitStageLineStatusTracker 构造（在 line_status.rs 测试覆盖）
    // A5.12 StagedRange hasStaged/hasUnstaged（在 line_status.rs 测试覆盖）

    // 派生集合测试
    #[tokio::test]
    async fn derived_changed_roots() {
        let tracker = GitStageTracker::new();
        tracker
            .register_project("repo1", PathBuf::from("/tmp/repo1"))
            .await;
        tracker
            .register_project("repo2", PathBuf::from("/tmp/repo2"))
            .await;
        tracker
            .refresh("repo1", vec![make_status('M', ' ', "src/a.rs")])
            .await;
        // repo2 未 refresh，statuses 为空
        let changed = tracker.changed_roots().await;
        assert_eq!(changed.len(), 1);
        assert!(changed.contains(&"repo1".to_string()));
    }

    #[tokio::test]
    async fn derived_conflicted_roots() {
        let tracker = GitStageTracker::new();
        tracker
            .register_project("repo1", PathBuf::from("/tmp/repo1"))
            .await;
        tracker
            .refresh("repo1", vec![make_status('U', 'U', "src/conflict.rs")])
            .await;
        let conflicted = tracker.conflicted_roots().await;
        assert_eq!(conflicted.len(), 1);
    }

    #[tokio::test]
    async fn derived_status_uninitialized_returns_none() {
        let tracker = GitStageTracker::new();
        tracker
            .register_project("repo1", PathBuf::from("/tmp/repo1"))
            .await;
        // 未 refresh，未初始化
        let s = tracker.status("repo1", "src/main.rs").await;
        assert!(s.is_none());
    }
}
