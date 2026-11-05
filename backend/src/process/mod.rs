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

// 公共导出：供 `git.rs`、`api.rs` 等上层模块直接使用。
pub use event::{ConflictDetector, EventDetector};
pub(crate) use event::CONFLICT_SIGNALS;
pub use executor::ProcessExecutor;
pub use git_executor::{GitExecutor, GitOutput, GitRawOutput, BINARY_SNIFF_SIZE, COMPLEX_OP_TIMEOUT, SIMPLE_OP_TIMEOUT, SIGNING_OP_TIMEOUT};
pub use output::{OutputParser, ProcessOutput};
