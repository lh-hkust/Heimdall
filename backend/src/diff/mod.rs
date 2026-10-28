//! Diff 框架（3.3.3）
//!
//! 本模块为 Heimdall VCS 平台抽象提供统一的文件内容比对框架，
//! 对齐 Rebased `platform/diff-api/` 与 `platform/diff-impl/` 设计。
//!
//! 模块拆分：
//! - `model`：DiffContent / ContentRevision / DiffRequest / DiffRequestChain / Fragment / Policy
//! - `algo`：基于 `similar` crate 的行级 / Word 级 / 字符级 / 三方合并算法
//! - `cache`：ContentRevisionCache（内存 LRU + 磁盘 SHA-256 持久化）+ SoftHardCacheMap
//! - `manager`：DiffManager 入口协调器
//!
//! 后端 API 调用流程：
//! ```text
//! HTTP /repos/:id/diff?path=xxx
//!   → resolve_repo_root
//!   → DiffManager.diff_unstaged(repo_root, path, highlight)
//!   → 调用 GitExecutor 拉取 git diff 文本
//!   → parse_diff 解析为 left_lines / right_lines
//!   → enrich_inner_fragments（按 HighlightPolicy 计算行内 fragments）
//!   → 返回 DiffResponse
//! ```

pub mod algo;
pub mod cache;
pub mod manager;
pub mod model;

// Re-export 是 diff 模块的**公开 API 面**（供下游 change / 后续集成引用），
// 模块内部不一定全部使用，故显式豁免 unused_imports：
// 删除它们会破坏 `crate::diff::Xxx` 的对外契约。
#[allow(unused_imports)]
pub use algo::{
    compare_chars, compare_lines, compare_lines_three_way, compare_words,
    diff3_blocks, DiffAlgoError, DiffTooBigException, ThreeWayBlock, ThreeWayBlockType,
    DIFF_TOO_BIG_LINE_THRESHOLD,
};
#[allow(unused_imports)]
pub use cache::{
    is_full_sha, sha256_hex, ContentCacheError, ContentRevisionCache,
    SoftHardCacheMap, DIFF_CACHE_DIR,
};
pub use manager::DiffManager;
#[allow(unused_imports)]
pub use model::{
    ComparisonPolicy, ContentRevision, DiffContent, DiffContentRef,
    DiffContentType, DiffFragment, DiffLine, DiffProducerError, DiffRequest, DiffRequestChain,
    DiffRequestKind, DiffRequestProducer, DiffRequestProducerSpec, DiffResponse, HighlightPolicy,
    LineFragment, MergeResult, SimpleDiffRequestProducer,
};
