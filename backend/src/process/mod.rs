//! 进程执行框架（T0: 3.1.4）
//!
//! 模块化进程执行层，将原有 `git.rs` 内联的 `tokio::process::Command` 调用
//! 重构为独立的、可复用的进程执行基础设施。
//!
//! ## 模块结构
//!
//! - [`executor`] — 通用进程执行器（`ProcessExecutor`），封装超时控制、
//!   环境加固、Windows 控制台抑制、管道死锁防护、进程清理。
//! - [`git_executor`] — Git 专用执行器（`GitExecutor`），在 `ProcessExecutor`
//!   之上添加 `-c` 前缀、环境变量清理、并发信号量、UTF-8 / raw 双模式输出。
//! - [`output`] — 进程输出模型（`ProcessOutput`）与输出解析器框架
//!   （`OutputParser` trait）。`GitStatusParser` 已删除（P1-1：dead code，生产路径走 `git_changes::parse_status`）。
//! - [`event`] — 事件检测框架（`EventDetector` trait + `ConflictDetector`）。

pub mod event;
pub mod executor;
pub mod git_executor;
pub mod output;
/// 统一 spawn 基座（CREATE_NO_WINDOW + kill_on_drop + git env，审计 G-05）。
pub mod spawn;

// 公共导出：供上层模块直接使用（L4 告警清理：git.rs/git_cmd_adapter.rs 均走
// `crate::process::git_executor::...` 直达路径，mod.rs 仅保留真实被消费的项；
// ConflictDetector/EventDetector/CONFLICT_SIGNALS 走 `crate::process::event::...`
// 直达路径，见 git.rs:11-13；GitOutput/BINARY_SNIFF_SIZE/SIGNING_OP_TIMEOUT
// 仅在 git_executor 内部与 git.rs 直达导入使用，GitRawOutput 与
// NETWORK_OP_TIMEOUT 仅在 git_executor 内部使用）。
// 本 re-export 在 bin 编译中被大量消费方使用；但本模块经 #[path] 被
// backend/tests/git_cmd_framework_integration.rs 作为独立测试 crate 编译时，
// 测试直接走 git_executor 深路径导入，本行在该编译上下文未被消费（会触发
// unused_imports）。两上下文共存，故整体 allow。
#[allow(unused_imports)]
pub use git_executor::{GitExecutor, COMPLEX_OP_TIMEOUT, SIMPLE_OP_TIMEOUT};
