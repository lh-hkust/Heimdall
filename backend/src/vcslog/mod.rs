//! 3.3.4-a VcsLog 框架核心基座
//!
//! 为 Heimdall 实现 VcsLog 框架核心基座，提供与具体 VCS 解耦的 Log 数据模型、
//! VcsLogProvider 抽象、PermanentGraph/VisibleGraph 图表渲染、过滤两层降级
//! （Memory → VCS，Index 阶段后置到 3.3.4-b）、内存缓存与编辑器窗口模式 UI 集成契约，
//! 保留 Rebased "Log 默认在编辑器窗口" 的核心定制，
//! 为 3.4.2 Git Log 集成提供 Provider 实现契约。
//!
//! 模块拆分（对齐 D1 决策）：
//! - `vcslog/api/`：Log 数据模型、VcsLogProvider trait、CommitId、VcsRef、VcsUser、VcsChange
//! - `vcslog/graph/`：PermanentGraph、VisibleGraph、GraphLayout、分支线计算
//! - `vcslog/data/`：VcsLogData、VcsLogRefresher、VcsLogFilterer、VcsLogSorter、
//!   TopCommitsCache、MiniDetailsGetter、CommitDetailsGetter
//! - `vcslog/tabs/`：VcsLogTabsManager 契约（前端持有 logId + PermanentGraph 引用，后端无状态）
//!
//! 不引入的子模块（对齐 D5 + D9 决策）：
//! - `vcslog/editor/`：不引入 VcsLogVirtualFileSystem/VcsLogFile/VcsLogEditor 三层抽象
//!   （Web 端过度设计，改用 editor store tabType 判别）
//! - `vcslog/index/`：SQLite 索引后置到 3.3.4-b（本提案 Index 阶段空实现）
//!
//! 关键约束（对齐 D2 + D16 决策）：
//! - 保持 `tokio current_thread` flavor——不引入多线程 runtime
//! - 所有 IO 用 `tokio::fs` 或 `spawn_blocking`，禁止 `std::fs::read`（会冻结 reactor）
//! - 与 IndexingService 共享 200MB 全局索引内存上限（GLOBAL_INDEX_MEMORY_LIMIT_BYTES）
//! - PermanentGraph 内存上限：PERMANENT_GRAPH_MAX_NODES=10000（~1MB 上限）+ 滑动窗口

pub mod api;
pub mod data;
pub mod graph;
pub mod tabs;

// 公共 API 重新导出
pub use api::{
    CommitHash, CommitId, DetailedLogData, FilterKind, GraphOptions, LogDataRequirements,
    RefsLoadingPolicy, SignatureStatus, TimedVcsCommit, VcsChange, VcsChangeType,
    VcsCommitMetadata, VcsFullCommitDetails, VcsLogFilter, VcsLogProvider, VcsRef, VcsRefType,
    VcsRoot, VcsShortCommitDetails, VcsUser, VcsUserRegistry,
};
pub use data::{
    CommitDetailsGetter, FilterResult, GLOBAL_INDEX_MEMORY_LIMIT_BYTES, MiniDetailsGetter,
    TopCommitsCache, VcsLogData, VcsLogDataStore, VcsLogFilterer, VcsLogRefresher, VcsLogSorter,
};
pub use graph::{
    GraphColorGetter, GraphLayout, GraphLayoutBuilder, NodeId, PermanentGraph,
    EdgePrintElement, NodeDisplayMeta, NodePrintElement, PermanentGraphBuilder,
    PERMANENT_GRAPH_MAX_NODES, RootColorPalette, VisibleGraph,
};
pub use tabs::{VcsLogTabLocation, VcsLogTabState, VcsLogTabsManagerContract};

/// Mock VcsLogProvider 工厂函数（仅测试环境，对齐 D25 决策）。
///
/// 3.4.2 git4idea-cmd-framework 交付后，生产环境注入 `GitLogProvider`（`state.rs`），
/// `mock_provider` 仅保留供测试环境使用（`#[cfg(test)]` 限制，避免生产路径误回退到 Mock）。
#[cfg(test)]
pub fn mock_provider() -> Box<dyn VcsLogProvider> {
    api::mock_provider()
}

/// 检测 git 可执行文件是否存在（对齐 D18 边界场景 10：git 未安装显示引导）。
pub fn check_git_available() -> crate::error::AppResult<()> {
    api::mock::check_git_available()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_exports_complete() {
        // 确保所有公共 API 都已导出
        let _ = mock_provider();
        check_git_available().unwrap();
    }
}
