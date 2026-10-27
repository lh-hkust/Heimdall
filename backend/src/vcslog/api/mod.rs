//! 3.3.4-a VcsLog 框架核心基座——API 子模块
//!
//! Log 数据模型（TimedVcsCommit / VcsShortCommitDetails / VcsCommitMetadata /
//! VcsFullCommitDetails / VcsRef / VcsRefType / VcsUser / CommitId）、
//! VcsLogProvider trait（async 方法，接收 repo_id）、RefsLoadingPolicy、
//! DetailedLogData、VcsLogFilter、VcsChange。

pub mod mock;
pub mod provider;
pub mod types;

pub use provider::{
    DetailedLogData, LogDataRequirements, RefsLoadingPolicy, VcsLogProvider, VcsLogRefresher,
};
pub use types::{
    CommitHash, CommitId, FilterKind, GraphOptions, SignatureStatus, TimedVcsCommit, VcsChange,
    VcsChangeType, VcsCommitMetadata, VcsFullCommitDetails, VcsLogFilter, VcsRef, VcsRefType,
    VcsRoot, VcsShortCommitDetails, VcsUser, VcsUserRegistry,
};

/// Mock VcsLogProvider 工厂函数（AppState 构造点调用，对齐 D25 决策）。
///
/// 3.4.2 GitLogProvider 实现前用 Mock VcsLogProvider 验证 UI 框架。
/// 3.4.2 交付时替换为 `GitLogProvider` 实例，AppState 构造点单点修改。
pub fn mock_provider() -> Box<dyn VcsLogProvider> {
    provider::mock_provider()
}
