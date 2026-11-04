//! 集成测试辅助模块：只引入 `process::executor`（含 `ProcessOutput`）。
//!
//! 为什么不直接 `#[path = "../../src/process/mod.rs"]`：该模块会引入
//! `process::git_executor`，其中既有测试（`git_executor_clears_git_env_vars`）
//! 会临时设置进程级 `GIT_DIR=/nonexistent/path`，与并行执行的其他 git 测试
//! 产生进程环境竞态（pre-existing flaky，见审计整改报告）。本测试只需执行器，
//! 因此用本 shim 避免把该竞态复制进新测试二进制。
//!
//! `git_executor` 子模块只提供 `executor.rs` 内联单测引用的 3 个常量占位——
//! 这些单测是"编译期引用检查"，真实值断言在 backend 单元测试与
//! `git_cmd_framework_integration`（引入真实 `process/mod.rs`）中覆盖。

#[path = "../../src/process/output.rs"]
pub mod output;

#[path = "../../src/process/executor.rs"]
pub mod executor;

/// 占位：满足 `executor.rs` 内联单测对 `crate::process::git_executor` 的引用。
pub mod git_executor {
    pub const GIT_ENV_REMOVES: &[&str] = &["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"];
    pub const SIMPLE_OP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
    pub const COMPLEX_OP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);
}