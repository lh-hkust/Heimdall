//! Git 变更跟踪（Git Change Tracking）—— 3.3.2 git-change-track change。
//!
//! 对齐 Rebased `GitChangeProvider` / `GitIndexStatusUtil` / `GitFileStatus` /
//! `GitStageTracker` / `GitStageLineStatusTracker` / `ChangeListManagerImpl` 抽象。
//!
//! ## 模块结构
//!
//! - `status`：`git status --porcelain=v1 -z` 解析器 + `GitFileStatus` 数据模型
//! - `change`：`Change` / `ChangeType` / `ConflictType` + XY → ChangeType 分类 + 冲突识别
//! - `stage_tracker`：`GitStageTracker` 项目级状态跟踪 + `RootState` + 三方投影
//! - `line_status`：`LineStatusTracker` / `GitStageLineStatusTracker` 行级状态计算
//! - `manager`：`ChangeListManager` / `LocalChangeList` / `ChangeProvider`
//!
//! ## 设计约束
//!
//! - **不直接依赖 backend**：通过 `git_repo::GitCommandRunner` trait 调用 `GitExecutor`
//!   （backend 实现 `impl GitCommandRunner for GitExecutor`，避免循环依赖）。
//! - **单一权威 porcelain 解析**：替换 MVP 三处重复实现（`git.rs::parse_status` /
//!   `process/output.rs::GitStatusParser` / `project/tree.rs::parse_porcelain_status`）。
//! - **`ChangeType` 枚举化**：`ChangeEntry.status: String` → `ChangeType`（枚举），
//!   序列化为单字符保持 JSON 向后兼容。

pub mod change;
pub mod line_status;
pub mod manager;
pub mod stage_tracker;
pub mod status;

pub use change::{classify, classify_both, is_conflicted, Change, ChangeType, ConflictType};
pub use line_status::{
    GitStageLineStatusTracker, LineRange, LineRangeStatus, LineStatusTracker, StagedRange,
};
pub use manager::{
    merge_repo_changes, ChangeListManager, ChangeProvider, LocalChangeList,
    SUBMODULE_CONCURRENCY_LIMIT,
};
pub use stage_tracker::{GitStageTracker, RootState};
pub use status::{parse_status, GitFileStatus};
