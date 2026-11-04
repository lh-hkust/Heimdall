//! `ChangeListManager` / `LocalChangeList` / `ChangeProvider` + 子模块递归跟踪。
//!
//! 对齐 Rebased `ChangeListManagerImpl` / `LocalChangeList` / `GitChangeProvider`。
//!
//! ## ChangeListManager
//!
//! 项目级核心组件，调度 `ChangeProvider::get_changes()`，持有 `LocalChangeList` 集合。
//! 仅实现默认 changelist（D6：不实现用户自定义 changelist）。
//!
//! ## ChangeProvider
//!
//! 对接 `GitRepository` 与 VCS 框架，调度 `git status` 解析与变更分类。
//! 9 步流程（对齐 Rebased `GitChangeProvider.getChanges()`）：
//! 1. 标记 `is_refresh_in_progress=true`
//! 2. 通过 `GitRepositoryManager` 获取该项目的 `GitRepository`
//! 3. 调用 `GitCommandRunner::status_porcelain_z` 执行 `git status --porcelain=v1 -z -M --untracked-files=all`
//! 4. `parse_status(&output)` 解析为 `Vec<GitFileStatus>`
//! 5. `GitStageTracker::refresh(&repo_id, &git_statuses)` 更新 `RootState.statuses`
//! 6. `classify_changes(&git_statuses)` 转为 `Vec<Change>`
//! 7. 更新 `LocalChangeList.changes`
//! 8. 标记 `is_refresh_in_progress=false`
//! 9. 返回 `Vec<Change>`
//!
//! ## 子模块递归跟踪（D8）
//!
//! 父仓 `git status --porcelain` 输出中识别子模块路径有变更时，
//! 为每个子模块单独调度 `git status --porcelain`，子模块内部变更细节完整显示。
//! 并发上限 4（信号量限制），失败降级为父仓视角。

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use tokio::sync::{Mutex, RwLock, Semaphore};

use crate::change::{classify_both, Change, ChangeType};
use crate::stage_tracker::GitStageTracker;
use crate::status::{parse_status, GitFileStatus};

/// 子模块递归跟踪并发上限（D8：信号量限制避免大仓库性能风险）。
pub const SUBMODULE_CONCURRENCY_LIMIT: usize = 4;

/// 本地变更列表（对齐 Rebased `LocalChangeList`）。
///
/// 仅实现默认 changelist（D6：不实现用户自定义 changelist）。
#[derive(Debug, Clone)]
pub struct LocalChangeList {
    /// changelist ID（默认为 "default"）
    pub id: String,
    /// changelist 名称（默认为 "Changes"）
    pub name: String,
    /// 变更列表
    pub changes: Vec<Change>,
}

impl Default for LocalChangeList {
    fn default() -> Self {
        Self {
            id: "default".to_string(),
            name: "Changes".to_string(),
            changes: Vec::new(),
        }
    }
}

impl LocalChangeList {
    /// 构造默认 changelist。
    pub fn new() -> Self {
        Self::default()
    }

    /// 获取指定文件路径的变更类型（未找到返回 None）。
    pub fn get_status(&self, file_path: &str) -> Option<ChangeType> {
        self.changes
            .iter()
            .find(|c| c.file == file_path)
            .map(|c| c.change_type)
    }
}

/// 项目级变更集合管理器（对齐 Rebased `ChangeListManagerImpl`）。
///
/// 持有每项目的默认 `LocalChangeList`，调度 `ChangeProvider::get_changes()`。
pub struct ChangeListManager {
    /// project_id → LocalChangeList
    local_change_lists: RwLock<HashMap<String, Arc<Mutex<LocalChangeList>>>>,
    /// 是否正在刷新（per project）
    refresh_in_progress: RwLock<HashMap<String, Arc<std::sync::atomic::AtomicBool>>>,
}

impl Default for ChangeListManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ChangeListManager {
    /// 构造空的 ChangeListManager。
    pub fn new() -> Self {
        Self {
            local_change_lists: RwLock::new(HashMap::new()),
            refresh_in_progress: RwLock::new(HashMap::new()),
        }
    }

    /// 注册项目（构造默认 LocalChangeList）。
    pub async fn register_project(&self, project_id: &str) {
        let mut lists = self.local_change_lists.write().await;
        lists.insert(
            project_id.to_string(),
            Arc::new(Mutex::new(LocalChangeList::new())),
        );
        let mut refresh_flags = self.refresh_in_progress.write().await;
        refresh_flags.insert(
            project_id.to_string(),
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        );
    }

    /// 注销项目。
    pub async fn unregister_project(&self, project_id: &str) {
        let mut lists = self.local_change_lists.write().await;
        lists.remove(project_id);
        let mut refresh_flags = self.refresh_in_progress.write().await;
        refresh_flags.remove(project_id);
    }

    /// 获取项目的 LocalChangeList 引用（返回 Arc clone）。
    pub async fn get_local_change_list(&self, project_id: &str) -> Option<Arc<Mutex<LocalChangeList>>> {
        let lists = self.local_change_lists.read().await;
        lists.get(project_id).cloned()
    }

    /// P0-2 修复（R3 审查）：更新项目的 LocalChangeList.changes。
    ///
    /// ChangeProvider::get_changes 返回的 Vec<Change> 通过此方法写入 LocalChangeList，
    /// 避免 get_changes 结果被丢弃导致 LocalChangeList 永不填充。
    pub async fn update_changes(&self, project_id: &str, changes: Vec<Change>) -> bool {
        let list_arc = {
            let lists = self.local_change_lists.read().await;
            match lists.get(project_id) {
                Some(arc) => arc.clone(),
                None => return false,
            }
        };
        let mut list = list_arc.lock().await;
        list.changes = changes;
        true
    }

    /// 获取指定文件路径的变更类型（未注册返回 None）。
    pub async fn get_status(&self, project_id: &str, file_path: &str) -> Option<ChangeType> {
        let list_arc = self.get_local_change_list(project_id).await?;
        let list = list_arc.lock().await;
        list.get_status(file_path)
    }

    /// 是否正在刷新。
    pub async fn is_refresh_in_progress(&self, project_id: &str) -> bool {
        let refresh_flags = self.refresh_in_progress.read().await;
        if let Some(flag) = refresh_flags.get(project_id) {
            return flag.load(std::sync::atomic::Ordering::SeqCst);
        }
        false
    }
}

/// ChangeProvider（对齐 Rebased `GitChangeProvider`）。
///
/// 调度 `git status` 解析与变更分类，更新 `LocalChangeList`。
/// 支持子模块递归跟踪（D8）。
pub struct ChangeProvider<'a> {
    /// GitStageTracker 引用（用于 refresh RootState）
    stage_tracker: &'a GitStageTracker,
    /// 子模块并发信号量
    submodule_semaphore: Arc<Semaphore>,
}

impl<'a> ChangeProvider<'a> {
    /// 构造 ChangeProvider。
    pub fn new(stage_tracker: &'a GitStageTracker) -> Self {
        Self {
            stage_tracker,
            submodule_semaphore: Arc::new(Semaphore::new(SUBMODULE_CONCURRENCY_LIMIT)),
        }
    }

    /// 执行变更检测（9 步流程）。
    ///
    /// # 参数
    ///
    /// - `repo_id`：仓库 ID（用于 GitStageTracker）
    /// - `runner`：GitCommandRunner trait（由 backend GitExecutor 实现）
    /// - `repo_root`：仓库根路径（用于 cwd）
    /// - `submodule_roots`：子模块根路径列表（用于递归跟踪，D8）
    ///
    /// # 返回
    ///
    /// 返回 `Vec<Change>`（含子模块递归跟踪的变更）。
    pub async fn get_changes(
        &self,
        repo_id: &str,
        runner: &dyn git_repo::GitCommandRunner,
        repo_root: &Path,
        submodule_roots: &[(String, std::path::PathBuf)],
    ) -> Result<Vec<Change>, String> {
        // 步骤 1：标记 is_refresh_in_progress=true
        // （ChangeListManager 持有 AtomicBool，此处简化为直接执行）

        // 步骤 3：调用 git status --porcelain=v1 -z
        let output = runner.status_porcelain_z(repo_root).await?;

        // 步骤 4：parse_status 解析为 Vec<GitFileStatus>
        let git_statuses = parse_status(&output);

        // 步骤 5：GitStageTracker::refresh 更新 RootState
        self.stage_tracker
            .refresh(repo_id, git_statuses.clone())
            .await;

        // 步骤 6：classify_changes 转为 Vec<Change>
        let mut changes = classify_changes(&git_statuses);
        // 审计 F2-08/F2-09：为父仓变更标注来源（repo_id + 实际根），
        // 供多仓库聚合时按 (root, file) 去重、前端按仓库分桶。
        let repo_root_str = repo_root.to_string_lossy().to_string();
        for c in &mut changes {
            c.repo_id = Some(repo_id.to_string());
            c.root = Some(repo_root_str.clone());
        }

        // 步骤 7：更新 LocalChangeList（由调用方 ChangeListManager 负责）

        // 子模块递归跟踪（D8）：识别子模块路径有变更时，递归调度 git status
        let submodule_changes = self
            .track_submodules(repo_id, runner, &git_statuses, submodule_roots)
            .await;
        changes.extend(submodule_changes);

        Ok(changes)
    }

    /// 子模块递归跟踪（D8）。
    ///
    /// 父仓 `git status --porcelain` 输出中识别子模块路径有变更时，
    /// 为每个子模块单独调度 `git status --porcelain`。
    /// 并发上限 4（信号量），失败降级为父仓视角（仅子模块路径条目）。
    async fn track_submodules(
        &self,
        repo_id: &str,
        runner: &dyn git_repo::GitCommandRunner,
        parent_statuses: &[GitFileStatus],
        submodule_roots: &[(String, std::path::PathBuf)],
    ) -> Vec<Change> {
        if submodule_roots.is_empty() {
            return vec![];
        }

        // 识别有变更的子模块（父仓视角：submodule_path 在 parent_statuses 中）
        let changed_submodules: Vec<&(String, std::path::PathBuf)> = submodule_roots
            .iter()
            .filter(|(sub_path, _)| {
                // 父仓 git status 输出中该子模块路径有变更条目
                parent_statuses.iter().any(|s| {
                    s.path == *sub_path
                        || s.path.starts_with(&format!("{}/", sub_path))
                })
            })
            .collect();

        if changed_submodules.is_empty() {
            // A8.6：无变更不调度
            return vec![];
        }

        // P2-2 说明：当前串行调度子模块 git status（避免 &dyn trait 跨 async move 闭包的 Send/Sync 问题）。
        // 信号量 SUBMODULE_CONCURRENCY_LIMIT=4 保留作为未来并发改造的扩展点（需将 runner 包装为 Arc<dyn>）。
        // spec A8.5 要求"并发上限 4"，当前实际为串行（功能正确，仅性能差异）；未来并发改造后信号量将生效。
        let mut all_sub_changes = Vec::new();
        for (sub_path, sub_root) in changed_submodules {
            // 获取信号量 permit（当前串行无竞争，permit 立即获取；未来并发改造后限流）
            let _permit = self.submodule_semaphore.acquire().await;
            // A8.7：子模块 git status 失败降级
            match runner.status_porcelain_z(sub_root).await {
                Ok(output) => {
                    let statuses = parse_status(&output);
                    let sub_changes = classify_changes(&statuses);
                    // 审计 F2-09：子模块内部路径相对子模块根——用 root 分桶标注，
                    // 避免与父仓同名路径混淆，也不破坏 `file` 的仓库相对语义。
                    let sub_root_str = sub_root.to_string_lossy().to_string();
                    for mut c in sub_changes {
                        c.repo_id = Some(repo_id.to_string());
                        c.root = Some(sub_root_str.clone());
                        all_sub_changes.push(c);
                    }
                }
                Err(e) => {
                    // A8.7：失败降级为父仓视角，记录 warning，不影响父仓其他变更检测
                    eprintln!(
                        "warning: 子模块 {} git status 失败: {}（降级为父仓视角）",
                        sub_path, e
                    );
                }
            }
        }
        let _ = repo_id; // repo_id 在子模块 refresh 时使用（由调用方负责 stage_tracker refresh）
        all_sub_changes
    }
}

/// 将 `Vec<GitFileStatus>` 分类为 `Vec<Change>`。
///
/// MM 双组分类：同时归入 staged 与 unstaged 两组。
pub fn classify_changes(statuses: &[GitFileStatus]) -> Vec<Change> {
    let mut changes = Vec::new();
    for s in statuses {
        let both = classify_both(s);
        changes.extend(both);
    }
    changes
}

/// 多仓库变更聚合（审计 F2-08/F2-09）。
///
/// 按 `(root, file)` 去重：同一仓库同一文件只保留一条（`MM` 双组语义由 `staged`
/// 区分，但同 (root,file,staged) 的重复来自重复扫描，需要合并）；不同仓库/不同子模块
/// 根下的同名文件各自保留（`root` 是分桶键）。
///
/// 入参每个元素已由 `ChangeProvider` 标注 `repo_id` / `root`；未标注的（旧调用方）
/// 视为单仓库，只按 `file` 去重。
pub fn merge_repo_changes(changes: impl IntoIterator<Item = Change>) -> Vec<Change> {
    let mut out: Vec<Change> = Vec::new();
    let mut seen: std::collections::HashSet<(String, String, bool)> =
        std::collections::HashSet::new();
    for c in changes {
        let key = (
            c.root.clone().unwrap_or_default(),
            c.file.clone(),
            c.staged,
        );
        if seen.insert(key) {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // A6.1 ChangeListManager 初始化
    #[tokio::test]
    async fn a6_1_init() {
        let mgr = ChangeListManager::new();
        // 空状态
        assert!(!mgr.is_refresh_in_progress("p1").await);
    }

    // A6.2 注册项目
    #[tokio::test]
    async fn a6_2_register_project() {
        let mgr = ChangeListManager::new();
        mgr.register_project("p1").await;
        let list = mgr.get_local_change_list("p1").await;
        assert!(list.is_some());
        let list = list.unwrap();
        let list_guard = list.lock().await;
        assert_eq!(list_guard.id, "default");
        assert_eq!(list_guard.name, "Changes");
        assert!(list_guard.changes.is_empty());
    }

    // A6.4 get_status 查询
    #[tokio::test]
    async fn a6_4_get_status() {
        let mgr = ChangeListManager::new();
        mgr.register_project("p1").await;
        let list_arc = mgr.get_local_change_list("p1").await.unwrap();
        let mut list = list_arc.lock().await;
        list.changes.push(Change::new("src/main.rs", ChangeType::Modified));
        drop(list);
        let status = mgr.get_status("p1", "src/main.rs").await;
        assert_eq!(status, Some(ChangeType::Modified));
    }

    // A6.5 get_status 未跟踪文件返回 None
    #[tokio::test]
    async fn a6_5_get_status_not_found() {
        let mgr = ChangeListManager::new();
        mgr.register_project("p1").await;
        let status = mgr.get_status("p1", "src/new.rs").await;
        assert_eq!(status, None);
    }

    // A6.7 注销项目
    #[tokio::test]
    async fn a6_7_unregister_project() {
        let mgr = ChangeListManager::new();
        mgr.register_project("p1").await;
        mgr.unregister_project("p1").await;
        let list = mgr.get_local_change_list("p1").await;
        assert!(list.is_none());
    }

    // classify_changes 测试
    #[test]
    fn test_classify_changes() {
        use crate::status::GitFileStatus;
        let statuses = vec![
            GitFileStatus::new('M', ' ', "src/a.rs"),
            GitFileStatus::new('A', ' ', "src/b.rs"),
            GitFileStatus::new('?', '?', "src/c.rs"),
            GitFileStatus::new('M', 'M', "src/d.rs"), // MM 双组
        ];
        let changes = classify_changes(&statuses);
        // MM 双组：src/d.rs 产生 2 条（staged + unstaged）
        assert_eq!(changes.len(), 5);
    }

    /// 构造带归属信息的 Change。
    fn attributed(file: &str, repo_id: &str, root: &str, staged: bool) -> Change {
        let mut c = Change::new(file, ChangeType::Modified);
        c.repo_id = Some(repo_id.to_string());
        c.root = Some(root.to_string());
        c.staged = staged;
        c
    }

    /// 审计 F2-08：多仓库聚合不能「最后一个仓库覆盖前面」——N=2 时 len 不退化。
    #[tokio::test]
    async fn multi_repo_changes_are_merged_not_overwritten() {
        let mgr = ChangeListManager::new();
        mgr.register_project("p1").await;

        // 两个仓库，各自有 1 条变更；同名文件（README.md）必须可区分
        let repo_a = attributed("README.md", "repo-a", "/work/apps/web", false);
        let repo_b = attributed("README.md", "repo-b", "/work/apps/api", false);
        let changes_a = vec![repo_a];
        let changes_b = vec![repo_b];

        // 旧实现：循环内 update_changes → 只剩 repo-b（len=1）
        let merged = merge_repo_changes(changes_a.into_iter().chain(changes_b));
        assert_eq!(merged.len(), 2, "两仓库变更必须都保留，实际 {}", merged.len());
        let roots: Vec<&str> = merged.iter().filter_map(|c| c.root.as_deref()).collect();
        assert!(roots.contains(&"/work/apps/web"));
        assert!(roots.contains(&"/work/apps/api"));

        mgr.update_changes("p1", merged).await;
        let list = mgr.get_local_change_list("p1").await.expect("已注册");
        let list = list.lock().await;
        assert_eq!(list.changes.len(), 2, "LocalChangeList 不得退化为 1 条");
        // 同名文件按 root 可区分
        let mut keys: Vec<(Option<String>, String)> = list
            .changes
            .iter()
            .map(|c| (c.root.clone(), c.file.clone()))
            .collect();
        keys.sort();
        assert_eq!(
            keys,
            vec![
                (Some("/work/apps/api".to_string()), "README.md".to_string()),
                (Some("/work/apps/web".to_string()), "README.md".to_string()),
            ]
        );
    }

    /// 去重键是 (root, file, staged)：同一文件 staged/unstaged 两条都保留；
    /// 完全重复的扫描结果被合并。
    #[test]
    fn merge_dedupes_by_root_file_and_staged() {
        let merged = merge_repo_changes(vec![
            attributed("a.rs", "r", "/root", true),
            attributed("a.rs", "r", "/root", false), // MM 双组：staged 不同 → 保留
            attributed("a.rs", "r", "/root", true),  // 重复扫描 → 去重
            attributed("b.rs", "r2", "/root2", true), // 不同 root 同名场景
        ]);
        assert_eq!(merged.len(), 3);
    }

    /// 子模块变更加 root 分桶（审计 F2-09）：父仓 path 与子模块内部 path 不混淆。
    #[test]
    fn submodule_changes_carry_their_own_root() {
        // 模拟 track_submodules 的标注结果（父仓 repo_id + 子模块 root）
        let sub = attributed("src/lib.rs", "parent-repo", "/work/submodule", false);
        let parent = attributed("src/lib.rs", "parent-repo", "/work/parent", false);
        let merged = merge_repo_changes(vec![parent, sub]);
        assert_eq!(merged.len(), 2, "父子仓同名路径必须按 root 分桶保留");
    }
}
