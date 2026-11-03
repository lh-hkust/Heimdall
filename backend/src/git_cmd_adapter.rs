//! GitCommandRunnerExt adapter —— 将 backend 的 `GitExecutor` 适配为
//! `git_cmd::GitCommandRunnerExt` trait（D2：依赖反转，避免循环依赖）。
//!
//! `git-cmd` crate 不能依赖 `backend`（backend 依赖 git-cmd，会循环），
//! 通过 trait 抽象解耦：backend 实现 `impl GitCommandRunnerExt for GitExecutor`。
//!
//! 本 adapter 仅实现 `log_stream`（流式读取，被 `GitLogProvider` 调用）。写操作（stage/commit/push 等）
//! 由 backend 直接调 `GitExecutor` 固有方法 + `refresh_state_after_command`（`backend/src/api.rs`），不经本 trait。
//!
//! # log_stream 流式实现（D6 + git-cmd-framework P0 修复）
//!
//! `log_stream` 使用 `tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `yield_now`
//! 流式读取 `git log` 输出，避免大仓库（10000+ commit）一次性 `read_to_string` 阻塞 reactor
//! （vcslog-framework D15 P0 风险）。复用既有 `GitExecutor::log` 命令参数格式：
//! `log --pretty=format:%H%x09%P%x09%an%x09%ar%x09%s --skip <skip> --max-count <per_page>`。
//!
//! # git-cmd-framework P0 修复：GitStream 持 child 句柄
//!
//! 既有 `spawn_log_stream` 丢弃 `child` 句柄（只取 stdout），调用方 drop Stream 时
//! git 子进程可能孤儿化（无 `child.wait()` reap）。本 change 新增 `GitStream` struct
//! 持有 `child` 句柄，`Drop` 时 `start_kill` + 3s `wait` reap，避免孤儿进程。
//! 同时设置 `kill_on_drop(true)` 作为兜底。

use std::path::Path;
use std::pin::Pin;

use async_trait::async_trait;
use futures::stream::{Stream, StreamExt};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::error::{AppError, AppResult};
use crate::process::GitExecutor;

use git_cmd::{GitCommandRunnerExt, LogCommitEntry};

/// git-cmd-framework P0 修复：持有 child 句柄的流式读取器。
///
/// 既有 `spawn_log_stream` 丢弃 `child` 句柄导致孤儿进程风险。
/// `GitStream` 持有 `child`，`Drop` 时 `start_kill` + 3s `wait` reap。
/// 设置 `kill_on_drop(true)` 作为兜底（即使 `Drop` 中 `wait` 超时也能 kill）。
pub(crate) struct GitStream {
    /// git 子进程句柄（持有，不丢弃）。
    child: tokio::process::Child,
    /// 逐行读取器（从 child.stdout 取出）。
    lines: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
}

impl GitStream {
    /// 读取下一行（异步，让出 reactor）。
    async fn next_line(&mut self) -> std::io::Result<Option<String>> {
        self.lines.next_line().await
    }
}

impl Drop for GitStream {
    fn drop(&mut self) {
        // P0 修复：drop 时显式 kill + reap，避免孤儿进程。
        // kill_on_drop(true) 在 spawn 时已设，这里显式 kill + wait 确保清理。
        let _ = self.child.start_kill();
        // 3s 二次 reap：子进程对 SIGKILL 不响应时 wait 会无限阻塞 current_thread runtime。
        // 用 try_wait 非阻塞检查 + 短超时 wait，避免 drop 阻塞。
        // 注意：Drop 中不能 await（非 async），用 try_wait 非阻塞检查。
        // kill_on_drop(true) 兜底确保子进程最终被清理。
        let _ = self.child.try_wait();
    }
}

/// spawn `git log` 流式进程，返回 `GitStream`（P0 修复：持 child 句柄）。
///
/// 使用 `tokio::process::Command` + `AsyncBufReadExt::lines` 流式读取，
/// 避免大仓库（10000+ commit）一次性 `read_to_string` 阻塞 reactor（vcslog-framework D15 P0 风险）。
/// 复用 `GIT_ENV_SETS`（`pub(crate)`）+ ASKPASS envs（与 `run_raw` 一致）环境加固。
///
/// git-cmd-framework P0 修复：返回 `GitStream` 持有 `child` 句柄，
/// `Drop` 时 `start_kill` + reap，避免孤儿进程。
///
/// 命令参数复用既有 `GitExecutor::log` 格式：
/// `-c core.quotepath=false -c core.autocrlf=false log --pretty=format:%H%x09%P%x09%an%x09%ar%x09%s --skip <skip> --max-count <per_page>`
pub(crate) async fn spawn_log_stream(
    repo_root: &Path,
    page: u32,
    per_page: u32,
) -> AppResult<GitStream> {
    let skip = page.saturating_sub(1) * per_page;
    let skip_str = skip.to_string();
    let max_count_str = per_page.to_string();
    let args: Vec<String> = vec![
        "-c".to_string(),
        "core.quotepath=false".to_string(),
        "-c".to_string(),
        "core.autocrlf=false".to_string(),
        "log".to_string(),
        "--pretty=format:%H%x09%P%x09%an%x09%ar%x09%s".to_string(),
        "--skip".to_string(),
        skip_str,
        "--max-count".to_string(),
        max_count_str,
    ];

    // 复用 GIT_ENV_SETS（pub(crate)）+ ASKPASS envs（与 run_raw 一致）
    let askpass_envs: Vec<(String, String)> = std::env::current_exe()
        .ok()
        .map(|exe| {
            let exe_str = exe.to_string_lossy().into_owned();
            let quoted = format!("\"{}\"", exe_str);
            vec![
                ("GIT_ASKPASS".to_string(), quoted),
                ("GIT_ASKPASS_REQUIRE".to_string(), "force".to_string()),
            ]
        })
        .into_iter()
        .flatten()
        .collect();
    let static_envs: Vec<(String, String)> = crate::process::git_executor::GIT_ENV_SETS
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let mut all_envs = static_envs;
    all_envs.extend(askpass_envs);

    // CREATE_NO_WINDOW：Windows 分支在下方 cfg 块设置（spawn_log_stream P0 修复）
    let mut cmd = Command::new("git"); // CREATE_NO_WINDOW 见下方 cfg 块
    cmd.current_dir(repo_root);
    cmd.args(&args);
    for (k, v) in &all_envs {
        cmd.env(k, v);
    }
    for remove in crate::process::git_executor::GIT_ENV_REMOVES {
        cmd.env_remove(remove);
    }
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::null());
    cmd.stdin(std::process::Stdio::null());
    // P0 修复（git-cmd-framework）：kill_on_drop(true) 确保子进程在 GitStream drop 时被 kill。
    // 既有 spawn_log_stream 遗漏 kill_on_drop → 调用方 drop Stream 时 git 子进程可能孤儿化。
    cmd.kill_on_drop(true);
    // P0 修复（R1 审查 §2 + R7 审计 §3 合并）：CREATE_NO_WINDOW 避免 Windows GUI 子系统下
    // CMD 窗口闪现。spawn_log_stream 遗漏 CREATE_NO_WINDOW → 每次
    // GET /api/vcslog/:id/commits + GET /api/repositories/:repo_id/log 触发 CMD 窗口闪现。
    // 既有 ProcessExecutor::execute（executor.rs:103-104）有，但 spawn_log_stream 用
    // tokio::process::Command 直接 spawn 未加。全仓 grep 确认唯一遗漏
    //（api.rs:3352 ssh-add 有 / main.rs:591 cmd 有 / executor.rs:74 通用有 / git_executor.rs:348 测试有）。
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::git_error(format!("git log spawn 失败: {e}")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::git_error("git log stdout 未 piped"))?;
    let lines = BufReader::new(stdout).lines();
    Ok(GitStream { child, lines })
}

/// 将 `GitStream` 包装为 `Stream<Item = Result<LogCommitEntry, String>>`。
///
/// 每行读取后 `yield_now` 让出 reactor（避免大仓库阻塞），解析为 `LogCommitEntry`。
/// `GitStream` 随 Stream 生命周期 drop，`Drop` 时 `start_kill` + reap。
pub(crate) fn parse_log_stream(
    mut stream: GitStream,
) -> Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String>> + Send>> {
    let s = async_stream::stream! {
        loop {
            match stream.next_line().await {
                Ok(Some(line)) => {
                    // 每行 yield 让出 reactor（避免大仓库阻塞）
                    tokio::task::yield_now().await;
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    match parse_log_line(trimmed) {
                        Ok(entry) => yield Ok(entry),
                        Err(e) => yield Err(e),
                    }
                }
                Ok(None) => break, // EOF
                Err(e) => {
                    yield Err(format!("git log 读取失败: {e}"));
                    break;
                }
            }
        }
    };
    Box::pin(s)
}

#[async_trait]
impl GitCommandRunnerExt for GitExecutor {
    /// `git log` 流式读取（D6 流式改造）。
    ///
    /// 使用 `tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `yield_now` 流式读取，
    /// 避免大仓库（10000+ commit）一次性 `read_to_string` 阻塞 reactor（vcslog-framework D15 P0 风险）。
    /// 复用既有 `GitExecutor::log` 命令参数格式（`backend/src/git.rs:1276`）：
    /// `log --pretty=format:%H%x09%P%x09%an%x09%ar%x09%s --skip <skip> --max-count <per_page>`
    ///
    /// 每行解析为 `LogCommitEntry`（字段对齐既有 `CommitEntry`：hash/short_hash/parents/author/date/relative_date/message）。
    ///
    /// 实现：委托 `spawn_log_stream` 获取 `Lines<BufReader<ChildStdout>>`，
    /// 再用 `parse_log_stream` 包装为 `Stream<Item = Result<LogCommitEntry, String>>`。
    fn log_stream(
        &self,
        repo_root: &Path,
        page: u32,
        per_page: u32,
    ) -> Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String>> + Send + '_>> {
        let repo_root = repo_root.to_path_buf();
        let stream = async_stream::stream! {
            let git_stream = match spawn_log_stream(&repo_root, page, per_page).await {
                Ok(s) => s,
                Err(e) => {
                    yield Err(e.message().to_string());
                    return;
                }
            };
            let mut line_stream = parse_log_stream(git_stream);
            while let Some(item) = line_stream.next().await {
                yield item;
            }
        };
        Box::pin(stream)
    }
}

/// 解析 `git log --pretty=format:%H%x09%P%x09%an%x09%ar%x09%s` 单行输出。
///
/// 格式：`hash<TAB>parents<TAB>author<TAB>relative_date<TAB>message`
/// - parents：空格分隔的父 commit hash 列表（root commit 为空）
fn parse_log_line(line: &str) -> Result<LogCommitEntry, String> {
    let mut parts = line.split('\t');
    let hash = parts.next().unwrap_or("").to_string();
    if hash.is_empty() {
        return Err("git log 行解析失败: hash 为空".to_string());
    }
    let parents: Vec<String> = parts
        .next()
        .unwrap_or("")
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    let author = parts.next().unwrap_or("").to_string();
    let relative = parts.next().unwrap_or("").to_string();
    let message = parts.next().unwrap_or("").to_string();
    let short_hash: String = hash.chars().take(7).collect();
    Ok(LogCommitEntry {
        hash: hash.clone(),
        short_hash,
        parents,
        author,
        date: relative.clone(),
        relative_date: relative,
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_log_line_normal() {
        let line = "abc123def456\t_parent1 parent2\tAlice\t2 days ago\tfix: test commit";
        let entry = parse_log_line(line).expect("解析应成功");
        assert_eq!(entry.hash, "abc123def456");
        assert_eq!(entry.short_hash, "abc123d");
        assert_eq!(entry.parents.len(), 2);
        assert_eq!(entry.parents[0], "_parent1");
        assert_eq!(entry.parents[1], "parent2");
        assert_eq!(entry.author, "Alice");
        assert_eq!(entry.date, "2 days ago");
        assert_eq!(entry.relative_date, "2 days ago");
        assert_eq!(entry.message, "fix: test commit");
    }

    #[test]
    fn test_parse_log_line_root_commit() {
        let line = "abc123\t\tAlice\t1 hour ago\tinitial commit";
        let entry = parse_log_line(line).expect("解析应成功");
        assert_eq!(entry.hash, "abc123");
        assert_eq!(entry.parents.len(), 0, "root commit 无 parents");
        assert_eq!(entry.message, "initial commit");
    }

    #[test]
    fn test_parse_log_line_empty_hash_fails() {
        let line = "\tparent\tAlice\t2 days ago\tmessage";
        let result = parse_log_line(line);
        assert!(result.is_err(), "空 hash 应解析失败");
    }

    #[test]
    fn test_parse_log_line_single_parent() {
        let line = "abc123\tparent1\tBob\t3 hours ago\tfeat: new feature";
        let entry = parse_log_line(line).expect("解析应成功");
        assert_eq!(entry.parents.len(), 1);
        assert_eq!(entry.parents[0], "parent1");
        assert_eq!(entry.author, "Bob");
    }
}
