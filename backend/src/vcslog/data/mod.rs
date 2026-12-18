//! 3.3.4-a VcsLog 框架——Data 子模块
//!
//! VcsLogData + VcsLogRefresher（含 refresh 增量对齐算法 + CancellationToken）
//! + VcsLogFilterer（两层降级 Memory → VCS）+ VcsLogSorter（Kahn 算法 BFS 拓扑序）
//! + TopCommitsCache（环形缓冲 N=1000）+ MiniDetailsGetter（lru crate LRU 5000）
//! + CommitDetailsGetter（lru crate LRU 100）。
//!
//! 内存上限保护（对齐 D16 决策）：
//! - 与 IndexingService 共享 200MB 全局索引内存上限（GLOBAL_INDEX_MEMORY_LIMIT_BYTES）
//! - PermanentGraph 内存上限：PERMANENT_GRAPH_MAX_NODES=10000（~1MB 上限）+ 滑动窗口
//! - vcslog LRU 优先淘汰（CommitDetailsGetter → MiniDetailsGetter → TopCommitsCache）

pub mod cache;
pub mod filterer;
pub mod refresher;
pub mod sorter;

pub use cache::{CommitDetailsGetter, MiniDetailsGetter, TopCommitsCache};
pub use filterer::{FilterResult, VcsLogFilterer};
pub use refresher::{VcsLogData, VcsLogDataStore, VcsLogRefresher};
pub use sorter::VcsLogSorter;

/// 全局索引内存上限（与 IndexingService 共享，对齐 D16 决策）。
///
/// IndexingService 与 vcslog 都是"索引/缓存"类内存，应共享 200MB 上限而非各自 200MB。
/// vcslog LRU 优先淘汰（CommitDetailsGetter → MiniDetailsGetter → TopCommitsCache），
/// IndexingService 标 dirty 全量重建。
// L4 告警清理：D16 内存上限契约常量（内存压力治理接线时移除）。
#[allow(dead_code)]
pub const GLOBAL_INDEX_MEMORY_LIMIT_BYTES: usize = 200 * 1024 * 1024; // 200 MB
