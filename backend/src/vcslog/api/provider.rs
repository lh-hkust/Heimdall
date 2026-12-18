//! 3.3.4-a VcsLog 框架——VcsLogProvider trait + RefsLoadingPolicy + DetailedLogData
//!
//! VcsLogProvider trait 使用 async-trait 定义 async 方法，所有方法返回 `Future<Output = AppResult<T>>`。
//! trait 对象须可被 Mock（`Box<dyn VcsLogProvider>`），3.4.2 GitLogProvider 实现前用 Mock VcsLogProvider 验证 UI 框架。
//! trait 须 `Send + Sync`（trait 对象通过 Arc 共享）。
//!
//! 关键约束：
//! - 所有方法为 `async fn`（tokio current_thread 兼容）
//! - 禁止 `std::fs::read` —— 用 `tokio::fs::read`（对齐 `vfs/mod.rs` 设计约束）
//! - 禁止 `std::thread::sleep` —— 用 `tokio::time::sleep`（项目记忆 experience_cancel-and-clear-tokio-sleep-replace-std-thread-sleep）
//! - 重 IO 操作（如 SQLite 查询、git 进程 spawn）必须 `tokio::task::spawn_blocking` 包裹
//!
//! 关键变更（对齐 D2 + D24 决策）：
//! - VcsLogProvider trait 方法接收 `repo_id: VcsRoot`（兼容 3.3.1 GitRepository.id）
//! - 3.3.1 交付前，API 端点 `:project_id` 直接作为 `repo_id` 传给 VcsLogProvider
//!   （即 `ProjectInfo.id` 充当 `repo_id`）
//! - 3.3.1 交付后，若 GitRepository.id 与 ProjectInfo.id 不同，需在 handler 内通过
//!   `GitRepositoryManager.get_by_project_id(project_id).id` 解析
//!
//! 注意：本提案不提前定义 `get_signature_status` 方法（3.4.2 时再添加，trait 可扩展非破坏性变更，
//! 对齐 D10 决策）。

use async_trait::async_trait;

use crate::error::AppResult;

use super::types::{
    CommitHash, GraphOptions, TimedVcsCommit, VcsCommitMetadata, VcsFullCommitDetails,
    VcsLogFilter, VcsRef, VcsRoot, VcsUser,
};

/// VcsLogProvider 接口（对齐 Rebased `VcsLogProvider.kt`）。
///
/// trait 须 `Send + Sync`（trait 对象通过 Arc 共享，对齐 D2 决策）。
// L4 告警清理：read_all_hashes/get_current_user/get_current_branch/
// resolve_reference/is_full_hash/subscribe_to_root_refresh_events 及
// supports_* 能力探测为对齐 Rebased 的完整接口面（生产仅接线
// read_recent_commits；GitLogProvider 实现了全量方法但调用方暂未接线），
// Log 深层功能接线时移除。
#[allow(dead_code)]
#[async_trait]
pub trait VcsLogProvider: Send + Sync {
    /// 推荐入口：读取最近 commits + refs（对齐 Rebased `readRecentCommits`）。
    async fn read_recent_commits(
        &self,
        repo_id: VcsRoot,
        requirements: LogDataRequirements,
        refs_policy: RefsLoadingPolicy,
    ) -> AppResult<DetailedLogData>;

    /// 全量 hash 扫描，用于持久索引构建（3.3.4-b 实现，本提案 Index 阶段空实现）。
    ///
    /// consumer 用 `Box<dyn FnMut + Send + Sync>` 回调（current_thread 下不阻塞 reactor，
    /// 对齐 P3-3 决策）。
    async fn read_all_hashes(
        &self,
        repo_id: VcsRoot,
        consumer: Box<dyn FnMut(CommitHash) + Send + Sync>,
    ) -> AppResult<()>;

    /// 按 hash 列表读取 `VcsCommitMetadata`。
    async fn read_metadata(
        &self,
        repo_id: VcsRoot,
        hashes: &[CommitHash],
    ) -> AppResult<Vec<VcsCommitMetadata>>;

    /// 读取完整 commit details（含 changes）。
    async fn read_full_details(
        &self,
        repo_id: VcsRoot,
        hashes: &[CommitHash],
    ) -> AppResult<Vec<VcsFullCommitDetails>>;

    /// 过滤条件下推到 VCS 命令（VCS 阶段降级，3.4.2 实现）。
    async fn get_commits_matching_filter(
        &self,
        repo_id: VcsRoot,
        filter: VcsLogFilter,
        graph_options: GraphOptions,
        max_count: usize,
    ) -> AppResult<Vec<CommitHash>>;

    /// 当前用户（轻量查询，可缓存）。
    async fn get_current_user(&self, repo_id: VcsRoot) -> AppResult<Option<VcsUser>>;

    /// 当前分支（detached HEAD 时返回 None，对齐 D18 边界场景 2）。
    async fn get_current_branch(&self, repo_id: VcsRoot) -> AppResult<Option<String>>;

    /// 包含指定 commit 的分支列表。
    async fn get_containing_branches(
        &self,
        repo_id: VcsRoot,
        hash: CommitHash,
    ) -> AppResult<Vec<VcsRef>>;

    /// 解析 ref 名称到 commit hash（ref 不存在时返回 None，对齐 D26 错误码 VCS_LOG_REF_RESOLUTION_FAILED）。
    async fn resolve_reference(
        &self,
        ref_name: &str,
        repo_id: VcsRoot,
    ) -> AppResult<Option<CommitHash>>;

    /// 是否为完整 hash（SHA-1 40 位或 SHA-256 64 位）。
    async fn is_full_hash(&self, repo_id: VcsRoot, hash: &str) -> AppResult<bool>;

    /// 订阅 VCS 变更事件（3.4.2 实现时明确事件源 = VFS watcher + git_executor 内部 hook）。
    async fn subscribe_to_root_refresh_events(
        &self,
        repo_ids: Vec<VcsRoot>,
        refresher: Box<dyn VcsLogRefresher + Send>,
    ) -> AppResult<()>;

    // ---- 属性查询（同步，无 IO）----

    /// 是否支持轻量级分支（lightweight branches）。
    fn supports_lightweight_branches(&self) -> bool {
        true
    }

    /// 是否支持持久索引（3.3.4-b 实现后返回 true，本提案返回 false）。
    fn supports_indexing(&self) -> bool {
        false
    }

    /// 是否支持 Log 目录历史。
    fn supports_log_directory_history(&self) -> bool {
        false
    }

    /// 是否有 committer 字段。
    fn has_committer(&self) -> bool {
        true
    }
}

/// Refs 加载策略（对齐 Rebased `RefsLoadingPolicy`）。
#[derive(Debug, Clone)]
pub enum RefsLoadingPolicy {
    /// 首屏：仅加载与已加载 commits 相关的 refs（快速首屏）。
    FromLoadedCommits,
    /// 全量：加载全部 refs，带 `previously_loaded` 用于增量对齐。
    // L4 告警清理：D17 增量对齐算法字段（生产 refs 全量加载未走增量路径），
    // 增量 refresh 接线时移除。
    LoadAllRefs {
        #[allow(dead_code)]
        previously_loaded: Vec<VcsRef>,
    },
}

/// Log 数据需求（控制返回字段深度）。
#[derive(Debug, Clone, Default)]
pub struct LogDataRequirements {
    /// 本次请求的每页条数（provider 按其决定 `--max-count`）。
    pub read_recent_commits_count: usize,
    /// 页码，从 1 开始（审计 L-01：provider 透传 `--skip=(page-1)*per_page`）。
    ///
    /// 默认 0 视为第 1 页，兼容既有 `LogDataRequirements::default()` 调用点。
    pub page: usize,
    pub read_all_hashes: bool,
    // L4 告警清理：变更读取需求开关（provider 未接线 changes 深读路径），
    // changes 集成接线时移除。
    #[allow(dead_code)]
    pub read_changes: bool,
}

/// 详细 Log 数据（commit + ref 集合）。
#[derive(Debug, Clone, Default)]
pub struct DetailedLogData {
    pub commits: Vec<TimedVcsCommit>,
    pub refs: Vec<VcsRef>,
    pub current_branch: Option<String>,
}

/// VcsLogRefresher：refresh 事件回调（对齐 D17 refresh 增量对齐算法）。
///
/// refresh 触发条件：VFS watcher 检测 .git/refs 变化 + debounce 防抖。
/// 旧 refresh 任务取消（CancellationToken）+ 版本号比对丢弃旧结果。
// L4 告警清理：refresh 回调接口（VcsLogRefresher 生产由 VFS watcher 触发路径
// 旁路，D17 增量 refresh 接线时移除）。
#[allow(dead_code)]
#[async_trait]
pub trait VcsLogRefresher: Send {
    /// refresh 触发（带版本号，旧 refresh 结果丢弃）。
    async fn refresh(&self, version: u64);
}

/// VcsLogProvider Mock 注入辅助（对齐 D25 决策）。
///
/// 3.4.2 git4idea-cmd-framework 交付后，生产环境注入 `GitLogProvider`（`state.rs`），
/// `mock_provider` 仅保留供测试环境使用（`#[cfg(test)]` 限制，避免生产路径误回退到 Mock）。
#[cfg(test)]
pub fn mock_provider() -> Box<dyn VcsLogProvider> {
    Box::new(super::mock::MockVcsLogProvider::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refs_loading_policy_variants() {
        let from_loaded = RefsLoadingPolicy::FromLoadedCommits;
        let load_all = RefsLoadingPolicy::LoadAllRefs {
            previously_loaded: vec![],
        };
        // 确保枚举可构造
        let _ = from_loaded;
        let _ = load_all;
    }

    #[test]
    fn log_data_requirements_default() {
        let req = LogDataRequirements::default();
        assert_eq!(req.read_recent_commits_count, 0);
        assert!(!req.read_all_hashes);
        assert!(!req.read_changes);
    }

    #[test]
    fn detailed_log_data_default_empty() {
        let data = DetailedLogData::default();
        assert!(data.commits.is_empty());
        assert!(data.refs.is_empty());
        assert!(data.current_branch.is_none());
    }

    #[test]
    fn mock_provider_returns_boxed() {
        // 确认 mock_provider 返回 Box<dyn VcsLogProvider>
        let _provider = mock_provider();
    }
}
