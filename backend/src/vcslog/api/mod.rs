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

/// Mock VcsLogProvider 工厂函数（仅测试环境，对齐 D25 决策）。
///
/// 3.4.2 git4idea-cmd-framework 交付后，生产环境注入 `GitLogProvider`（`state.rs`），
/// `mock_provider` 仅保留供测试环境使用（`#[cfg(test)]` 限制，避免生产路径误回退到 Mock）。
#[cfg(test)]
pub fn mock_provider() -> Box<dyn VcsLogProvider> {
    provider::mock_provider()
}
