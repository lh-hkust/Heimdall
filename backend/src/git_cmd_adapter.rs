//! GitCommandRunnerExt adapter —— 将 backend 的 `GitExecutor` 适配为
//! `git_cmd::GitCommandRunnerExt` trait（D2：依赖反转，避免循环依赖）。
//!
//! `git-cmd` crate 不能依赖 `backend`（backend 依赖 git-cmd，会循环），
//! 通过 trait 抽象解耦：`GitCommandExecutor` 持有 `Arc<dyn GitCommandRunnerExt>`，
//! backend 实现 `impl GitCommandRunnerExt for GitExecutor`。
//!
//! # log_stream 流式实现（D6）
//!
//! `log_stream` 使用 `tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `yield_now`
//! 流式读取 `git log` 输出，避免大仓库（10000+ commit）一次性 `read_to_string` 阻塞 reactor
//! （vcslog-framework D15 P0 风险）。复用既有 `GitExecutor::log` 命令参数格式：
//! `log --pretty=format:%H%x09%P%x09%an%x09%ar%x09%s --skip <skip> --max-count <per_page>`。

use std::path::{Path, PathBuf};
use std::pin::Pin;

use async_trait::async_trait;
use futures::stream::{Stream, StreamExt};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::error::{AppError, AppResult};
use crate::process::GitExecutor;

use git_cmd::{GitCommandRunnerExt, LogCommitEntry};

/// spawn `git log` 流式进程，返回 `Lines<BufReader<ChildStdout>>`（D6 流式改造核心）。
///
/// 使用 `tokio::process::Command` + `AsyncBufReadExt::lines` 流式读取，
/// 避免大仓库（10000+ commit）一次性 `read_to_string` 阻塞 reactor（vcslog-framework D15 P0 风险）。
/// 复用 `GIT_ENV_SETS`（`pub(crate)`）+ ASKPASS envs（与 `run_raw` 一致）环境加固。
///
/// 命令参数复用既有 `GitExecutor::log` 格式：
/// `-c core.quotepath=false -c core.autocrlf=false log --pretty=format:%H%x09%P%x09%an%x09%ar%x09%s --skip <skip> --max-count <per_page>`
pub(crate) async fn spawn_log_stream(
    repo_root: &Path,
    page: u32,
    per_page: u32,
) -> AppResult<tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>> {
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

    let mut cmd = Command::new("git");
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
    // R8 P0 修复（R7 审计 §3）：spawn_log_stream 遗漏 CREATE_NO_WINDOW →
    // 每次 GET /api/vcslog/:id/commits + GET /api/repositories/:repo_id/log
    // 触发 CMD 窗口闪现。既有 ProcessExecutor::execute（executor.rs:103-104）有，
    // 但 spawn_log_stream 用 tokio::process::Command 直接 spawn 未加。
    // 全仓 grep 确认唯一遗漏（api.rs:3352 ssh-add 有 / main.rs:591 cmd 有 /
    // executor.rs:74 通用有 / git_executor.rs:348 测试有）。
    #[cfg(target_os = "windows")]
    {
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
    Ok(BufReader::new(stdout).lines())
}

/// 将 `Lines<BufReader<ChildStdout>>` 包装为 `Stream<Item = Result<LogCommitEntry, String>>`。
///
/// 每行读取后 `yield_now` 让出 reactor（避免大仓库阻塞），解析为 `LogCommitEntry`。
pub(crate) fn parse_log_stream(
    mut lines: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
) -> Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String>> + Send>> {
    let stream = async_stream::stream! {
        while let Some(line) = lines.next_line().await.transpose() {
            match line {
                Ok(line) => {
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
                Err(e) => {
                    yield Err(format!("git log 读取失败: {e}"));
                    break;
                }
            }
        }
    };
    Box::pin(stream)
}

#[async_trait]
impl GitCommandRunnerExt for GitExecutor {
    async fn stage_files(&self, repo_root: &Path, files: &[String]) -> Result<(), String> {
        GitExecutor::stage_files(self, repo_root, files)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn unstage_files(&self, repo_root: &Path, files: &[String]) -> Result<(), String> {
        GitExecutor::unstage_files(self, repo_root, files)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn commit(
        &self,
        repo_root: &Path,
        message: &str,
        description: Option<&str>,
    ) -> Result<(), String> {
        GitExecutor::commit(self, repo_root, message, description)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn discard(&self, repo_root: &Path, files: &[String]) -> Result<(), String> {
        GitExecutor::discard(self, repo_root, files)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn discard_untracked(&self, repo_root: &Path, files: &[String]) -> Result<(), String> {
        GitExecutor::discard_untracked(self, repo_root, files)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn fetch(&self, repo_root: &Path, remote: &str) -> Result<(), String> {
        GitExecutor::fetch(self, repo_root, remote)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn pull(
        &self,
        repo_root: &Path,
        remote: &str,
        branch: &str,
        strategy: Option<&str>,
    ) -> Result<(), String> {
        GitExecutor::pull(self, repo_root, remote, branch, strategy)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn push(
        &self,
        repo_root: &Path,
        remote: &str,
        branch: &str,
        force: bool,
        force_with_lease: bool,
    ) -> Result<(), String> {
        GitExecutor::push(self, repo_root, remote, branch, force, force_with_lease)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn merge(&self, repo_root: &Path, branch: &str, mode: Option<&str>) -> Result<(), String> {
        GitExecutor::merge(self, repo_root, branch, mode)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn merge_abort(&self, repo_root: &Path) -> Result<(), String> {
        GitExecutor::merge_abort(self, repo_root)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn reset(&self, repo_root: &Path, mode: &str, reference: &str) -> Result<(), String> {
        GitExecutor::reset(self, repo_root, mode, reference)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn init(&self, repo_root: &Path) -> Result<(), String> {
        GitExecutor::init(self, repo_root)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn checkout(&self, repo_root: &Path, branch: &str, force: bool) -> Result<(), String> {
        GitExecutor::checkout(self, repo_root, branch, force)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn create_branch(
        &self,
        repo_root: &Path,
        name: &str,
        start: Option<&str>,
        checkout: bool,
    ) -> Result<(), String> {
        GitExecutor::create_branch(self, repo_root, name, start, checkout)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn stash_push(
        &self,
        repo_root: &Path,
        message: Option<&str>,
        include_untracked: bool,
    ) -> Result<(), String> {
        GitExecutor::stash_push(self, repo_root, message, include_untracked)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn stash_pop(&self, repo_root: &Path) -> Result<(), String> {
        GitExecutor::stash_pop(self, repo_root)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn stash_apply(&self, repo_root: &Path, id: u32, drop: bool) -> Result<(), String> {
        GitExecutor::stash_apply(self, repo_root, id, drop)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn stash_drop(&self, repo_root: &Path, id: u32) -> Result<(), String> {
        GitExecutor::stash_drop(self, repo_root, id)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn rebase_abort(&self, repo_root: &Path) -> Result<(), String> {
        GitExecutor::rebase_abort(self, repo_root)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn rebase_continue(&self, repo_root: &Path) -> Result<(), String> {
        GitExecutor::rebase_continue(self, repo_root)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn cherry_pick(&self, repo_root: &Path, commits: &[String]) -> Result<(), String> {
        GitExecutor::cherry_pick(self, repo_root, commits)
            .await
            .map(|_| ())
            .map_err(|e| e.message().to_string())
    }

    async fn cherry_pick_abort(&self, repo_root: &Path) -> Result<(), String> {
        GitExecutor::cherry_pick_abort(self, repo_root)
            .await
            .map_err(|e| e.message().to_string())
    }

    async fn revert(&self, repo_root: &Path, commits: &[String]) -> Result<(), String> {
        GitExecutor::revert(self, repo_root, commits)
            .await
            .map(|_| ())
            .map_err(|e| e.message().to_string())
    }

    async fn revert_abort(&self, repo_root: &Path) -> Result<(), String> {
        GitExecutor::revert_abort(self, repo_root)
            .await
            .map_err(|e| e.message().to_string())
    }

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
            let lines = match spawn_log_stream(&repo_root, page, per_page).await {
                Ok(l) => l,
                Err(e) => {
                    yield Err(e.message().to_string());
                    return;
                }
            };
            let mut line_stream = parse_log_stream(lines);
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
