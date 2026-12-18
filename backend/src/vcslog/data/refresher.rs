//! 3.3.4-a VcsLog 框架——VcsLogData + VcsLogRefresher（refresh 增量对齐算法 + CancellationToken）
//!
//! refresh 增量对齐算法（对齐 D17 决策）：
//! 1. 比较新旧 refs 的 commit_hash，hash 变化的 ref 触发该 ref 可达 commits 的增量加载
//! 2. 新 refs 触发可达 commits 加载
//! 3. 删除 refs 仅移除 ref 标签，不删 commit 节点
//! 4. 全量重建触发条件：commit 数增长 > 10% 或 PermanentGraph 内存超限
//! 5. refresh 任务带版本号，旧 refresh 结果（版本号不匹配）丢弃
//! 6. refresh 任务支持 CancellationToken，用户切换分支时旧 refresh 取消
//!
//! refresh 触发条件：VFS watcher 检测 .git/refs 变化 + debounce 防抖。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use crate::vcslog::api::types::VcsRef;
use crate::vcslog::graph::permanent::PermanentGraph;

/// VcsLogData：Log 数据容器（含 PermanentGraph + refs + current_branch）。
#[derive(Debug, Clone)]
pub struct VcsLogData {
    pub permanent_graph: Option<Arc<PermanentGraph>>,
    pub refs: Vec<VcsRef>,
    pub current_branch: Option<String>,
    /// refresh 版本号（旧 refresh 结果丢弃，对齐 D17 决策）
    pub version: u64,
}

/// P0-3b：按 repo 分片的数据容器（key = repo_id 字符串）。
///
/// 原实现 `AppState.vcslog_data` 为单一 `VcsLogData`，多项目并发时互相串扰
/// （后请求的 PermanentGraph/refs 覆盖先请求，分页 page=2 把图缩成该页节点）。
/// 改为按 repo_id 分片后，每个仓库的 PermanentGraph / refs / current_branch / 版本号
/// 相互独立（对齐 brief D6「PermanentGraph 跨 Tab 共享、按 project_key」契约）。
#[derive(Debug, Default, Clone)]
pub struct VcsLogDataStore {
    inner: HashMap<String, VcsLogData>,
}

impl VcsLogDataStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// 读取指定 repo 的数据（不存在返回 None）。
    pub fn get(&self, repo_id: &str) -> Option<&VcsLogData> {
        self.inner.get(repo_id)
    }

    /// 取得指定 repo 的数据，不存在则创建默认值。
    pub fn get_or_create(&mut self, repo_id: &str) -> &mut VcsLogData {
        self.inner
            .entry(repo_id.to_string())
            .or_insert_with(VcsLogData::new)
    }

    /// 移除指定 repo 的数据（项目关闭 / 注销时清理）。
    pub fn remove(&mut self, repo_id: &str) {
        self.inner.remove(repo_id);
    }

    /// 清空全部 repo 的数据（cache invalidate）。
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    /// 已注册的 repo 数量（cache invalidate 时统计清空的分片数）。
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// 是否为空。
    #[allow(dead_code)] // 与 len 成对提供（clippy len_without_is_empty），测试亦使用
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }
}

impl Default for VcsLogData {
    fn default() -> Self {
        Self {
            permanent_graph: None,
            refs: vec![],
            current_branch: None,
            version: 0,
        }
    }
}

impl VcsLogData {
    pub fn new() -> Self {
        Self::default()
    }

    /// 更新 PermanentGraph + 版本号递增。
    pub fn update_permanent_graph(&mut self, graph: Arc<PermanentGraph>) {
        self.permanent_graph = Some(graph);
        self.version = self.version.wrapping_add(1);
    }

    /// 更新 refs（增量对齐，对齐 D17 决策）。
    pub fn update_refs(&mut self, new_refs: Vec<VcsRef>) {
        self.refs = new_refs;
        self.version = self.version.wrapping_add(1);
    }
}

/// VcsLogRefresher：refresh 调度器（含 CancellationToken + 版本号比对）。
///
/// refresh 触发条件：VFS watcher 检测 .git/refs 变化 + debounce 防抖。
/// 旧 refresh 任务取消（CancellationToken）+ 版本号比对丢弃旧结果。
pub struct VcsLogRefresher {
    /// 取消标志（AtomicBool，用户切换分支时置 true）
    cancel_flag: Arc<AtomicBool>,
    /// 当前 refresh 版本号
    current_version: Arc<AtomicU64>,
}

impl VcsLogRefresher {
    pub fn new() -> Self {
        Self {
            cancel_flag: Arc::new(AtomicBool::new(false)),
            current_version: Arc::new(AtomicU64::new(0)),
        }
    }

    /// 触发新 refresh（取消旧 refresh + 版本号递增）。
    ///
    /// P0-4 修复：原实现三步（置 true → 版本号 +1 → 置 false）非原子，
    /// 且 `is_cancelled` 只看 `cancel_flag`——新 refresh 把标志重置为 false 后，
    /// 旧 refresh 任务再查会误判"未取消"，竞态下旧结果覆盖新结果。
    /// 现改为：先递增版本号（旧任务立刻通过版本号比对失效），再重置取消标志。
    /// 返回新版本号，旧 refresh 结果（版本号不匹配）丢弃。
    pub fn trigger_refresh(&self) -> u64 {
        // 1. 版本号递增（先递增：旧任务的 result_version 立即失配）
        let new_version = self.current_version.fetch_add(1, Ordering::SeqCst) + 1;
        // 2. 取消旧 refresh（短暂置 true 后立即重置，配合版本号比对保证正确性）
        self.cancel_flag.store(true, Ordering::SeqCst);
        // 3. 重置取消标志（新 refresh 开始）
        self.cancel_flag.store(false, Ordering::SeqCst);
        new_version
    }

    /// 检查指定版本号的 refresh 任务是否被取消（旧 refresh 任务调用）。
    ///
    /// P0-4 修复：同时检查 `cancel_flag` 与版本号失配——
    /// 只要传入的 `result_version` 不是当前版本，该任务即视为被取消（其结果应丢弃）。
    /// 仅看 `cancel_flag` 会被下一次 `trigger_refresh` 的重置操作掩盖。
    pub fn is_cancelled(&self, result_version: u64) -> bool {
        self.cancel_flag.load(Ordering::SeqCst)
            || result_version != self.current_version.load(Ordering::SeqCst)
    }

    /// 仅检查取消标志（无版本号语境，如 UI 主动取消当前 refresh）。
    // L4 告警清理：UI 取消按钮接线时移除。
    #[allow(dead_code)]
    pub fn is_cancel_flag_set(&self) -> bool {
        self.cancel_flag.load(Ordering::SeqCst)
    }

    /// 获取当前版本号。
    pub fn current_version(&self) -> u64 {
        self.current_version.load(Ordering::SeqCst)
    }

    /// 检查 refresh 结果是否有效（版本号匹配）。
    // L4 告警清理：D17 增量 refresh 结果校验接线时移除。
    #[allow(dead_code)]
    pub fn is_result_valid(&self, result_version: u64) -> bool {
        result_version == self.current_version.load(Ordering::SeqCst)
    }

    /// 增量对齐算法（对齐 D17 决策）：
    /// 1. 比较新旧 refs 的 commit_hash，hash 变化的 ref 触发该 ref 可达 commits 的增量加载
    /// 2. 新 refs 触发可达 commits 加载
    /// 3. 删除 refs 仅移除 ref 标签，不删 commit 节点
    /// 4. 全量重建触发条件：commit 数增长 > 10% 或 PermanentGraph 内存超限
    pub fn compute_incremental_refs(
        &self,
        old_refs: &[VcsRef],
        new_refs: &[VcsRef],
    ) -> IncrementalRefsResult {
        let mut added_refs: Vec<VcsRef> = vec![];
        let mut removed_refs: Vec<VcsRef> = vec![];
        let mut changed_refs: Vec<VcsRef> = vec![]; // commit_hash 变化的 ref

        // 新增 refs（new_refs 中有但 old_refs 中无）
        for new_ref in new_refs {
            let old_match = old_refs.iter().find(|old| old.name == new_ref.name);
            match old_match {
                None => added_refs.push(new_ref.clone()),
                Some(old) => {
                    // ref 名相同但 commit_hash 变化（branch fast-forward）
                    if old.commit_hash != new_ref.commit_hash {
                        changed_refs.push(new_ref.clone());
                    }
                }
            }
        }

        // 删除 refs（old_refs 中有但 new_refs 中无）
        for old_ref in old_refs {
            if !new_refs.iter().any(|new| new.name == old_ref.name) {
                removed_refs.push(old_ref.clone());
            }
        }

        // 全量重建触发条件：新增 + 变化 + 删除的 ref 数 > 10% 总 ref 数
        // P1-6 修复：removed_refs 也属于 ref 集合变化，须计入 changed_count
        let total_refs = old_refs.len().max(new_refs.len());
        let changed_count = added_refs.len() + changed_refs.len() + removed_refs.len();
        let needs_full_rebuild = if total_refs > 0 {
            changed_count * 10 > total_refs // > 10%
        } else {
            !new_refs.is_empty() // 首次加载触发全量
        };

        IncrementalRefsResult {
            added_refs,
            removed_refs,
            changed_refs,
            needs_full_rebuild,
        }
    }
}

impl Default for VcsLogRefresher {
    fn default() -> Self {
        Self::new()
    }
}

/// 增量对齐算法结果。
// L4 告警清理：D17 增量对齐算法数据契约（refresh 增量路径接线时移除）。
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct IncrementalRefsResult {
    /// 新增 refs（触发可达 commits 加载）
    pub added_refs: Vec<VcsRef>,
    /// 删除 refs（仅移除 ref 标签，不删 commit 节点）
    pub removed_refs: Vec<VcsRef>,
    /// commit_hash 变化的 refs（branch fast-forward，触发可达 commits 增量加载）
    pub changed_refs: Vec<VcsRef>,
    /// 是否需要全量重建（commit 数增长 > 10%）
    pub needs_full_rebuild: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcslog::api::types::{CommitHash, VcsRef, VcsRefType, VcsRoot};

    fn make_ref(name: &str, hash: &str) -> VcsRef {
        VcsRef {
            commit_hash: CommitHash(hash.to_string()),
            name: name.to_string(),
            ref_type: VcsRefType::Branch,
            repo_id: VcsRoot("repo".to_string()),
        }
    }

    #[test]
    fn vcs_log_data_default_empty() {
        let data = VcsLogData::default();
        assert!(data.permanent_graph.is_none());
        assert!(data.refs.is_empty());
        assert!(data.current_branch.is_none());
        assert_eq!(data.version, 0);
    }

    #[test]
    fn vcs_log_data_update_version_increments() {
        let mut data = VcsLogData::new();
        assert_eq!(data.version, 0);
        data.update_refs(vec![]);
        assert_eq!(data.version, 1);
        data.update_refs(vec![]);
        assert_eq!(data.version, 2);
    }

    /// P0-3b 回归保护：不同 repo_id 的 VcsLogData 互不干扰。
    ///
    /// 原实现为全局单一 VcsLogData，多项目并发时 refs / PermanentGraph /
    /// current_branch / version 相互覆盖（串扰）。
    #[test]
    fn vcs_log_data_store_isolates_repos() {
        let mut store = VcsLogDataStore::new();
        assert!(store.is_empty());

        // repo-a 写入 refs + current_branch
        {
            let a = store.get_or_create("repo-a");
            a.update_refs(vec![make_ref("main", "a1")]);
            a.current_branch = Some("main".to_string());
        }
        // repo-b 写入不同 refs
        {
            let b = store.get_or_create("repo-b");
            b.update_refs(vec![make_ref("dev", "b1"), make_ref("feature/x", "b2")]);
            b.current_branch = Some("dev".to_string());
        }

        assert_eq!(store.len(), 2);
        let a = store.get("repo-a").expect("repo-a 应存在");
        let b = store.get("repo-b").expect("repo-b 应存在");
        assert_eq!(a.refs.len(), 1);
        assert_eq!(a.refs[0].name, "main");
        assert_eq!(a.current_branch.as_deref(), Some("main"));
        assert_eq!(b.refs.len(), 2);
        assert_eq!(b.current_branch.as_deref(), Some("dev"));
        // 版本号按 repo 独立递增（各自 1 次 update_refs）
        assert_eq!(a.version, 1);
        assert_eq!(b.version, 1);

        // 再更新 repo-a 不影响 repo-b
        store.get_or_create("repo-a").update_refs(vec![]);
        assert_eq!(store.get("repo-a").unwrap().version, 2);
        assert_eq!(store.get("repo-b").unwrap().version, 1);
        assert_eq!(store.get("repo-b").unwrap().refs.len(), 2);

        // 不存在的 repo 返回 None
        assert!(store.get("repo-c").is_none());

        // remove 只清理目标 repo
        store.remove("repo-a");
        assert!(store.get("repo-a").is_none());
        assert!(store.get("repo-b").is_some());

        // clear 清空全部
        store.clear();
        assert!(store.is_empty());
    }

    /// P0-3b：PermanentGraph 也按 repo 隔离（分页 page=2 不缩图）。
    #[test]
    fn vcs_log_data_store_per_repo_permanent_graph() {
        use crate::vcslog::api::types::{CommitId, VcsRoot};
        use crate::vcslog::graph::permanent::PermanentGraphBuilder;

        let mut store = VcsLogDataStore::new();
        let graph_a = Arc::new(
            PermanentGraphBuilder::new()
                .add_commit(
                    CommitId::new(CommitHash("a1".to_string()), VcsRoot("repo-a".to_string())),
                    1000,
                    vec![],
                )
                .build(),
        );
        let graph_b = Arc::new(
            PermanentGraphBuilder::new()
                .add_commit(
                    CommitId::new(CommitHash("b1".to_string()), VcsRoot("repo-b".to_string())),
                    2000,
                    vec![],
                )
                .add_commit(
                    CommitId::new(CommitHash("b2".to_string()), VcsRoot("repo-b".to_string())),
                    3000,
                    vec![],
                )
                .build(),
        );
        store
            .get_or_create("repo-a")
            .update_permanent_graph(graph_a);
        store
            .get_or_create("repo-b")
            .update_permanent_graph(graph_b);

        assert_eq!(
            store
                .get("repo-a")
                .unwrap()
                .permanent_graph
                .as_ref()
                .unwrap()
                .node_count(),
            1
        );
        assert_eq!(
            store
                .get("repo-b")
                .unwrap()
                .permanent_graph
                .as_ref()
                .unwrap()
                .node_count(),
            2
        );
    }

    #[test]
    fn refresher_trigger_refresh_cancels_old() {
        let refresher = VcsLogRefresher::new();
        let v1 = refresher.trigger_refresh();
        assert_eq!(v1, 1);

        // 触发新 refresh，旧 refresh 被取消
        let v2 = refresher.trigger_refresh();
        assert_eq!(v2, 2);
        assert!(
            !refresher.is_cancel_flag_set(),
            "新 refresh 启动后取消标志应重置"
        );
    }

    /// P0-4：旧版本 refresh 任务须被取消（版本号失配），新版本不被取消。
    ///
    /// 回归保护：原实现 is_cancelled() 只看 cancel_flag，trigger_refresh 重置标志后
    /// 旧任务会误判"未取消"，旧结果可能覆盖新结果。
    #[test]
    fn refresher_old_version_task_cancelled_by_version_mismatch() {
        let refresher = VcsLogRefresher::new();
        let v1 = refresher.trigger_refresh();
        assert_eq!(v1, 1);
        // 旧任务在 v1 时刻未被取消
        assert!(!refresher.is_cancelled(v1), "当前版本任务不应被取消");

        // 触发新 refresh（v2），旧 v1 任务须被取消
        let v2 = refresher.trigger_refresh();
        assert_eq!(v2, 2);
        assert!(refresher.is_cancelled(v1), "旧版本 v1 任务应被取消");
        assert!(!refresher.is_cancelled(v2), "新版本 v2 任务不应被取消");

        // 再触发一次（v3），v2 任务也须被取消
        let v3 = refresher.trigger_refresh();
        assert!(refresher.is_cancelled(v1));
        assert!(refresher.is_cancelled(v2));
        assert!(!refresher.is_cancelled(v3));
    }

    #[test]
    fn refresher_is_result_valid_version_match() {
        let refresher = VcsLogRefresher::new();
        let v1 = refresher.trigger_refresh();
        assert!(refresher.is_result_valid(v1));

        let v2 = refresher.trigger_refresh();
        assert!(!refresher.is_result_valid(v1), "旧版本号应无效");
        assert!(refresher.is_result_valid(v2));
    }

    #[test]
    fn refresher_incremental_added_refs() {
        // 新增 refs（new_refs 中有但 old_refs 中无）
        let refresher = VcsLogRefresher::new();
        let old_refs = vec![make_ref("main", "c1")];
        let new_refs = vec![make_ref("main", "c1"), make_ref("dev", "c2")];

        let result = refresher.compute_incremental_refs(&old_refs, &new_refs);
        assert_eq!(result.added_refs.len(), 1);
        assert_eq!(result.added_refs[0].name, "dev");
        assert!(result.removed_refs.is_empty());
        assert!(result.changed_refs.is_empty());
    }

    #[test]
    fn refresher_incremental_removed_refs() {
        // 删除 refs（old_refs 中有但 new_refs 中无）
        let refresher = VcsLogRefresher::new();
        let old_refs = vec![make_ref("main", "c1"), make_ref("dev", "c2")];
        let new_refs = vec![make_ref("main", "c1")];

        let result = refresher.compute_incremental_refs(&old_refs, &new_refs);
        assert!(result.added_refs.is_empty());
        assert_eq!(result.removed_refs.len(), 1);
        assert_eq!(result.removed_refs[0].name, "dev");
        assert!(result.changed_refs.is_empty());
    }

    #[test]
    fn refresher_incremental_changed_refs_fast_forward() {
        // branch fast-forward：ref 名相同但 commit_hash 变化
        let refresher = VcsLogRefresher::new();
        let old_refs = vec![make_ref("main", "c1")];
        let new_refs = vec![make_ref("main", "c2")]; // fast-forward

        let result = refresher.compute_incremental_refs(&old_refs, &new_refs);
        assert!(result.added_refs.is_empty());
        assert!(result.removed_refs.is_empty());
        assert_eq!(result.changed_refs.len(), 1);
        assert_eq!(result.changed_refs[0].name, "main");
        assert_eq!(result.changed_refs[0].commit_hash.as_str(), "c2");
    }

    #[test]
    fn refresher_needs_full_rebuild_over_10_percent() {
        // 全量重建触发条件：commit 数增长 > 10%
        let refresher = VcsLogRefresher::new();
        let old_refs: Vec<VcsRef> = (0..10)
            .map(|i| make_ref(&format!("b{}", i), "c1"))
            .collect();
        // 新增 2 个 ref（20% > 10%），触发全量重建
        let new_refs: Vec<VcsRef> = old_refs
            .iter()
            .cloned()
            .chain(std::iter::once(make_ref("new1", "c2")))
            .chain(std::iter::once(make_ref("new2", "c3")))
            .collect();

        let result = refresher.compute_incremental_refs(&old_refs, &new_refs);
        assert!(result.needs_full_rebuild, "新增 > 10% 应触发全量重建");
    }

    /// P1-6：删除 refs 也计入全量重建触发条件。
    ///
    /// 回归保护：原实现 changed_count 只算 added + changed，大量 ref 被删除
    /// （如批量删除分支）不会触发全量重建，留下已删除 ref 的可达 commit 残留。
    #[test]
    fn refresher_removed_refs_counted_for_full_rebuild() {
        let refresher = VcsLogRefresher::new();
        let old_refs: Vec<VcsRef> = (0..10)
            .map(|i| make_ref(&format!("b{}", i), "c1"))
            .collect();
        // 删除 2 个 ref（20% > 10%），无新增无变化——仅靠 removed_refs 触发全量重建
        let new_refs: Vec<VcsRef> = old_refs.iter().take(8).cloned().collect();

        let result = refresher.compute_incremental_refs(&old_refs, &new_refs);
        assert_eq!(result.removed_refs.len(), 2);
        assert!(result.added_refs.is_empty());
        assert!(result.changed_refs.is_empty());
        assert!(
            result.needs_full_rebuild,
            "删除 2/10 refs（20% > 10%）应触发全量重建"
        );
    }

    /// 删除 refs 未超 10% 时不触发全量重建（阈值边界不回归）。
    #[test]
    fn refresher_removed_refs_under_10_percent_no_full_rebuild() {
        let refresher = VcsLogRefresher::new();
        let old_refs: Vec<VcsRef> = (0..10)
            .map(|i| make_ref(&format!("b{}", i), "c1"))
            .collect();
        // 删除 1 个 ref（10% = 10%，不 > 10%）
        let new_refs: Vec<VcsRef> = old_refs.iter().take(9).cloned().collect();

        let result = refresher.compute_incremental_refs(&old_refs, &new_refs);
        assert_eq!(result.removed_refs.len(), 1);
        assert!(!result.needs_full_rebuild, "删除 10% 不应触发全量重建");
    }

    #[test]
    fn refresher_no_full_rebuild_under_10_percent() {
        // 新增 <= 10% 不触发全量重建
        let refresher = VcsLogRefresher::new();
        let old_refs: Vec<VcsRef> = (0..10)
            .map(|i| make_ref(&format!("b{}", i), "c1"))
            .collect();
        // 新增 1 个 ref（10% = 10%，不 > 10%）
        let new_refs: Vec<VcsRef> = old_refs
            .iter()
            .cloned()
            .chain(std::iter::once(make_ref("new1", "c2")))
            .collect();

        let result = refresher.compute_incremental_refs(&old_refs, &new_refs);
        assert!(!result.needs_full_rebuild, "新增 = 10% 不应触发全量重建");
    }

    #[test]
    fn refresher_first_load_triggers_full_rebuild() {
        // 首次加载（old_refs 为空）触发全量重建
        let refresher = VcsLogRefresher::new();
        let new_refs = vec![make_ref("main", "c1")];

        let result = refresher.compute_incremental_refs(&[], &new_refs);
        assert!(result.needs_full_rebuild, "首次加载应触发全量重建");
        assert_eq!(result.added_refs.len(), 1);
    }
}
