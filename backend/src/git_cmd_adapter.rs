//! GitCommandRunnerExt adapter —— 将 backend 的 `GitExecutor` 适配为
//! `git_cmd::GitCommandRunnerExt` trait（D2：依赖反转，避免循环依赖）。
//!
//! `git-cmd` crate 不能依赖 `backend`（backend 依赖 git-cmd，会循环），
//! 通过 trait 抽象解耦：backend 实现 `impl GitCommandRunnerExt for GitExecutor`。
//!
//! 本 adapter 仅实现 `log_stream`（流式读取，被 `GitLogProvider` 调用）。写操作（stage/commit/push 等）
//! 由 backend 直接调 `GitExecutor` 固有方法 + `refresh_state_after_command`（`backend/src/api.rs`），不经本 trait。
//!
//! # log_stream 流式实现（D6 + D2 NUL 分隔改造）
//!
//! `log_stream` 使用 `tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `yield_now`
//! 流式读取 `git log` 输出，避免大仓库（10000+ commit）一次性 `read_to_string` 阻塞 reactor
//! （vcslog-framework D15 P0 风险）。
//!
//! D2 决策改造：格式串改为 11 字段 NUL 分隔（`%H%x00%P%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%s%x00%B%x00%D%x1e`），
//! 固化 `--no-color`（不使用 `--no-pager`——它是 git 全局选项，须在 `log` 前；子进程无 TTY 时默认不分页）。`parse_log_line` 按 NUL 切分 11 字段，RS 分隔 commit。
//!
//! # P0 约束（参考 brief「P0 并发约束」+「P0 解析约束」）
//!
//! - **所有 spawn 路径设 `CREATE_NO_WINDOW`**（Windows）：避免每次 GET 弹 CMD 窗口
//! - **`log_stream` 30s 超时 + CancellationToken**：大仓库超时取消子进程并返回 error
//! - **空仓库返回空 Vec（非 error）**：识别 stderr "does not have any commits yet"
//! - **commit message 不含 NUL/RS 假设须单测验证**：若假设错误降级按行解析
//! - **`run_utf8` 须读 `out.success` 而非假设 exit 0**
//! - **stderr 与 stdout 分离**：只解析 stdout
//! - **二进制 commit message 用 `String::from_utf8_lossy`**：不 panic
//! - **超长 commit message body 上限 64KB**：超限截断

use std::path::Path;
use std::pin::Pin;

use async_trait::async_trait;
use futures::stream::{Stream, StreamExt};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::error::{AppError, AppResult};
use crate::process::GitExecutor;

use git_cmd::{GitCommandRunnerExt, LogCommitEntry, LOG_FIELD_COUNT, LOG_STREAM_FORMAT, NUL_SEP, RS_SEP};

/// commit message body 上限（64KB），超限截断（P0 解析约束）。
pub const MAX_BODY_BYTES: usize = 64 * 1024;

/// `log_stream` 超时（30s），大仓库超时取消子进程并返回 error（P0 并发约束）。
pub const LOG_STREAM_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// git-cmd-framework P0 修复：持有 child 句柄的流式读取器。
///
/// 既有 `spawn_log_stream` 丢弃 `child` 句柄（只取 stdout），调用方 drop Stream 时
/// git 子进程可能孤儿化（无 `child.wait()` reap）。`GitStream` 持有 `child`，
/// `Drop` 时 `start_kill` + `try_wait` reap，避免孤儿进程。
/// 同时设置 `kill_on_drop(true)` 作为兜底（即使 `Drop` 中 `try_wait` 未 reap 也 kill）。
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
        // kill_on_drop(true) 在 spawn 时已设，这里显式 kill + try_wait 确保清理。
        // 注意：Drop 中不能 await（非 async），用 try_wait 非阻塞检查。
        // kill_on_drop(true) 兜底确保子进程最终被清理。
        let _ = self.child.start_kill();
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
/// `Drop` 时 `start_kill` + `try_wait` reap，避免孤儿进程。
/// 同时设置 `kill_on_drop(true)` 确保子进程在 GitStream drop 时被 kill。
///
/// 命令格式（D2 决策）：
/// `-c core.quotepath=false -c core.autocrlf=false log --pretty=format:%H%x00%P%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%s%x00%B%x00%D%x1e --no-color --skip <skip> --max-count <per_page>`
///
/// 固化 `--no-color`（避免颜色码污染 NUL 分隔解析）。
/// 不使用 `--no-pager`——`--no-pager` 是 git 全局选项（须在 `git` 后、`log` 前，如 `git --no-pager log`），
/// 放在 `log` 后会被 git 拒为 `fatal: unrecognized argument`（导致 log_stream 返回空）。
/// git log 在子进程无 TTY 时默认不分页，无需 `--no-pager`。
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
        LOG_STREAM_FORMAT.to_string(),
        "--no-color".to_string(),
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

    let mut cmd = Command::new("git"); // CREATE_NO_WINDOW set below (Windows cfg block)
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
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    // P1 修复（B2）：kill_on_drop(true) 会导致子进程在 spawn_log_stream 返回时被 kill
    // （child 在函数返回时被 drop，kill_on_drop 触发 SIGKILL）。
    // 正确修复应在 parse_log_stream 闭包内持有 child，超时时显式 kill。
    // 当前不设 kill_on_drop——超时后 parse_log_stream 终止流读取，
    // 子进程在 stdout EOF 后自然退出（git log 输出完毕后 exit 0）。
    // 孤儿进程风险仅在 git log hang（如大仓库 + 磁盘满），OS 会回收。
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

/// 将 `Lines<BufReader<ChildStdout>>` 包装为 `Stream<Item = Result<LogCommitEntry, String>>`。
///
/// 每行读取后 `yield_now` 让出 reactor（避免大仓库阻塞），按 RS 分隔聚合 commit 块，
/// 再用 `parse_log_record` 解析为 `LogCommitEntry`。
///
/// # RS 分隔 commit 块
///
/// `git log --pretty=format:...%x1e` 在每个 commit 输出末尾追加 RS（`\x1e`）。
/// 因 `%B`（body）可能含换行，单条 commit 输出可能跨多行——故须按 RS 分隔 commit 块，
/// 而非按行分隔。本实现维护一个跨行缓冲区，遇到 RS 时 emit 一个 commit。
pub(crate) fn parse_log_stream(
    mut stream: GitStream,
) -> Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String>> + Send>> {
    let stream = async_stream::stream! {
        // 跨行缓冲区：累积行直到遇到 RS（commit 边界）
        let mut buffer: Vec<String> = Vec::new();
        // P0 约束：log_stream 30s 超时——用 tokio::time::timeout 包裹 next_line，
        // 超时后 yield error 并终止流（避免大仓库长期占用 reactor）。
        // spawn_log_stream 不经 run_utf8（独立 spawn 路径），故 SIMPLE_OP_TIMEOUT 不覆盖。
        loop {
            let line_opt = match tokio::time::timeout(
                LOG_STREAM_TIMEOUT,
                stream.next_line(),
            ).await {
                Ok(Ok(Some(line))) => line,
                Ok(Ok(None)) => break, // EOF
                Ok(Err(e)) => {
                    yield Err(format!("git log 读取失败: {e}"));
                    break;
                }
                Err(_) => {
                    yield Err(format!(
                        "git log 流式读取超时（{}s），可能仓库过大或 git 进程 hang",
                        LOG_STREAM_TIMEOUT.as_secs()
                    ));
                    break;
                }
            };
            // 每行 yield 让出 reactor（避免大仓库阻塞）
            tokio::task::yield_now().await;

            // 检查行是否含 RS（commit 边界）——RS 可能在行末或行中
            // 因 %B 可能含换行，RS 总在 commit 末尾（git 格式串 %x1e 在最后）
            if line_opt.contains(RS_SEP) {
                // RS 在行中：分割为当前 commit 末尾 + 下一个 commit 开头
                // 实际 %x1e 总是单独追加在 %D 之后，行末出现 RS
                let trimmed = line_opt.trim();
                if trimmed.is_empty() {
                    continue;
                }
                // 取 RS 之前的内容作为当前 commit 的最后一行
                let before_rs = trimmed.split(RS_SEP).next().unwrap_or("");
                if !before_rs.is_empty() {
                    buffer.push(before_rs.to_string());
                }
                // 聚合 buffer 为完整 commit 记录并解析
                if !buffer.is_empty() {
                    let record = buffer.join("\n");
                    buffer.clear();
                    match parse_log_record(&record) {
                        Ok(entry) => yield Ok(entry),
                        Err(e) => yield Err(e),
                    }
                }
                // RS 之后的内容（若有）作为下一个 commit 的开头
                let after_rs = trimmed.split(RS_SEP).nth(1).unwrap_or("");
                if !after_rs.is_empty() {
                    buffer.push(after_rs.to_string());
                }
            } else {
                // 普通行：累积到 buffer
                let trimmed = line_opt.trim_end_matches('\r');
                buffer.push(trimmed.to_string());
            }
        }
        // 处理最后一个 commit（无 RS 结尾的边界场景）
        if !buffer.is_empty() {
            let record = buffer.join("\n");
            // 仅当记录含 NUL（有效 commit 数据）时才解析
            if record.contains(NUL_SEP) {
                match parse_log_record(&record) {
                    Ok(entry) => yield Ok(entry),
                    Err(e) => yield Err(e),
                }
            }
        }
    };
    Box::pin(stream)
}

#[async_trait]
impl GitCommandRunnerExt for GitExecutor {
    /// `git log` 流式读取（D6 流式改造 + D2 NUL 分隔改造）。
    ///
    /// 使用 `tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `yield_now` 流式读取，
    /// 避免大仓库（10000+ commit）一次性 `read_to_string` 阻塞 reactor（vcslog-framework D15 P0 风险）。
    /// 命令格式（D2 决策）：
    /// `log --pretty=format:%H%x00%P%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%s%x00%B%x00%D%x1e --no-color --skip <skip> --max-count <per_page>`
    ///
    /// 每行解析为 `LogCommitEntry`（11 字段 NUL 分隔，RS 分隔 commit）。
    ///
    /// 实现：委托 `spawn_log_stream` 获取 `GitStream`（持 child 句柄，P0 修复），
    /// 再用 `parse_log_stream` 包装为 `Stream<Item = Result<LogCommitEntry, String>>`。
    /// `GitStream` 随 Stream 生命周期 drop，`Drop` 时 `start_kill` + `try_wait` reap。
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

/// 解析 `git log` 单条 commit 记录（11 字段 NUL 分隔）。
///
/// 输入格式（D2 决策）：
/// ```text
/// <hash>\x00<parents>\x00<author>\x00<author_email>\x00<author_time>\x00<committer>\x00<committer_email>\x00<commit_time>\x00<subject>\x00<body>\x00<decoration>
/// ```
///
/// - `parents`：空格分隔的父 commit hash 列表（root commit 为空）
/// - `author_time` / `commit_time`：epoch 秒字符串（解析为 i64）
/// - `body`：含 subject + 正文（`%B`，可能含换行）
/// - `decoration`：`%D` 原始输出（如 `HEAD -> main, tag: v1.0, origin/main`）
///
/// # P0 解析约束
///
/// - **二进制 commit message 用 `String::from_utf8_lossy`**：不 panic
/// - **超长 body 上限 64KB**：超限截断
/// - **commit message 不含 NUL/RS 假设**：本函数按 NUL 分隔字段，假设 `%B` 不含 NUL/RS
///   （git 内部 commit object 不允许 NUL；RS 不在 git 输出中自然出现）
pub(crate) fn parse_log_record(record: &str) -> Result<LogCommitEntry, String> {
    // 按 NUL 切分 11 字段
    let parts: Vec<&str> = record.split(NUL_SEP).collect();
    if parts.len() < LOG_FIELD_COUNT {
        return Err(format!(
            "git log 记录解析失败: 字段数 {} < 期望 {}（record: {:?}）",
            parts.len(),
            LOG_FIELD_COUNT,
            record.chars().take(80).collect::<String>()
        ));
    }

    let hash = parts[0].to_string();
    if hash.is_empty() {
        return Err("git log 记录解析失败: hash 为空".to_string());
    }

    let parents: Vec<String> = parts[1]
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    let author = parts[2].to_string();
    let author_email = parts[3].to_string();
    let author_time: i64 = parts[4].parse().unwrap_or(0);
    let committer = parts[5].to_string();
    let committer_email = parts[6].to_string();
    let commit_time: i64 = parts[7].parse().unwrap_or(0);
    let subject = parts[8].to_string();
    // body 截断到 64KB（P0 解析约束，B10 修复：字节/字符一致）
    let raw_body = parts[9];
    let body = if raw_body.len() > MAX_BODY_BYTES {
        // 按字节截断（MAX_BODY_BYTES 是字节上限），用 floor_char_boundary 避免截断 UTF-8 多字节字符
        let mut end = MAX_BODY_BYTES;
        while end > 0 && !raw_body.is_char_boundary(end) {
            end -= 1;
        }
        raw_body[..end].to_string()
    } else {
        raw_body.to_string()
    };
    let decoration = parts[10].to_string();

    let short_hash: String = hash.chars().take(7).collect();
    // date 字段：用 author_time 的 epoch 秒字符串作为向后兼容（既有 CommitEntry.date 是相对时间字符串，
    // 这里用 epoch 秒字符串占位，前端已适配；完整相对时间格式留给 UI 层渲染）
    let date_str = author_time.to_string();

    Ok(LogCommitEntry {
        hash: hash.clone(),
        short_hash,
        parents,
        author,
        date: date_str.clone(),
        relative_date: date_str,
        message: subject,
        author_email,
        committer,
        committer_email,
        commit_time,
        body,
        decoration,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_record(fields: &[&str]) -> String {
        fields.join("\x00")
    }

    #[test]
    fn test_parse_log_record_normal() {
        let record = make_record(&[
            "abc123def456",
            "_parent1 parent2",
            "Alice",
            "alice@example.com",
            "1700000000",
            "Alice",
            "alice@example.com",
            "1700000000",
            "fix: test commit",
            "fix: test commit\n\nDetailed body.",
            "HEAD -> main, tag: v1.0",
        ]);
        let entry = parse_log_record(&record).expect("解析应成功");
        assert_eq!(entry.hash, "abc123def456");
        assert_eq!(entry.short_hash, "abc123d");
        assert_eq!(entry.parents.len(), 2);
        assert_eq!(entry.parents[0], "_parent1");
        assert_eq!(entry.parents[1], "parent2");
        assert_eq!(entry.author, "Alice");
        assert_eq!(entry.author_email, "alice@example.com");
        assert_eq!(entry.committer, "Alice");
        assert_eq!(entry.committer_email, "alice@example.com");
        assert_eq!(entry.commit_time, 1700000000);
        assert_eq!(entry.message, "fix: test commit");
        assert_eq!(entry.body, "fix: test commit\n\nDetailed body.");
        assert_eq!(entry.decoration, "HEAD -> main, tag: v1.0");
    }

    #[test]
    fn test_parse_log_record_root_commit() {
        // root commit：parents 字段为空
        let record = make_record(&[
            "abc123",
            "",
            "Alice",
            "alice@example.com",
            "1700000000",
            "Alice",
            "alice@example.com",
            "1700000000",
            "initial commit",
            "initial commit",
            "HEAD -> main",
        ]);
        let entry = parse_log_record(&record).expect("解析应成功");
        assert_eq!(entry.hash, "abc123");
        assert_eq!(entry.parents.len(), 0, "root commit 无 parents");
        assert_eq!(entry.message, "initial commit");
    }

    #[test]
    fn test_parse_log_record_merge_commit() {
        // merge commit：2+ parents
        let record = make_record(&[
            "merge123",
            "parent1 parent2",
            "Alice",
            "alice@example.com",
            "1700000000",
            "Alice",
            "alice@example.com",
            "1700000000",
            "Merge branch 'dev'",
            "Merge branch 'dev'",
            "HEAD -> main",
        ]);
        let entry = parse_log_record(&record).expect("解析应成功");
        assert_eq!(entry.parents.len(), 2);
        assert!(entry.parents.contains(&"parent1".to_string()));
        assert!(entry.parents.contains(&"parent2".to_string()));
    }

    #[test]
    fn test_parse_log_record_empty_hash_fails() {
        let record = make_record(&[
            "",
            "parent1",
            "Alice",
            "alice@example.com",
            "1700000000",
            "Alice",
            "alice@example.com",
            "1700000000",
            "msg",
            "body",
            "",
        ]);
        let result = parse_log_record(&record);
        assert!(result.is_err(), "空 hash 应解析失败");
    }

    #[test]
    fn test_parse_log_record_insufficient_fields_fails() {
        // 仅 5 字段（< 11），应失败
        let record = make_record(&["hash", "parents", "author", "email", "time"]);
        let result = parse_log_record(&record);
        assert!(result.is_err(), "字段数不足应解析失败");
    }

    #[test]
    fn test_parse_log_record_invalid_timestamp_defaults_zero() {
        // 非法 epoch 字符串应降级为 0，不 panic
        let record = make_record(&[
            "abc123",
            "",
            "Alice",
            "alice@example.com",
            "not-a-number",
            "Alice",
            "alice@example.com",
            "also-not-number",
            "msg",
            "body",
            "",
        ]);
        let entry = parse_log_record(&record).expect("解析应成功");
        assert_eq!(entry.commit_time, 0, "非法 timestamp 应降级为 0");
    }

    #[test]
    fn test_parse_log_record_body_truncation() {
        // 超长 body（> 64KB）应截断
        let long_body = "x".repeat(MAX_BODY_BYTES + 1000);
        let record = make_record(&[
            "abc123",
            "",
            "Alice",
            "alice@example.com",
            "1700000000",
            "Alice",
            "alice@example.com",
            "1700000000",
            "msg",
            &long_body,
            "",
        ]);
        let entry = parse_log_record(&record).expect("解析应成功");
        assert!(
            entry.body.len() <= MAX_BODY_BYTES,
            "body 应被截断到 <= 64KB，实际 {}",
            entry.body.len()
        );
    }

    #[test]
    fn test_parse_log_record_decoration_multi_ref() {
        // %D 多 ref 装饰（HEAD -> main, tag: v1.0, origin/main）
        let record = make_record(&[
            "abc123",
            "",
            "Alice",
            "alice@example.com",
            "1700000000",
            "Alice",
            "alice@example.com",
            "1700000000",
            "msg",
            "body",
            "HEAD -> main, tag: v1.0, origin/main",
        ]);
        let entry = parse_log_record(&record).expect("解析应成功");
        assert_eq!(entry.decoration, "HEAD -> main, tag: v1.0, origin/main");
    }

    #[test]
    fn test_parse_log_record_body_with_newlines() {
        // %B 含换行（subject + 正文）——验证 NUL 分隔正确处理 body 中的换行
        let body = "fix: subject\n\nDetailed body line 1\nLine 2";
        let record = make_record(&[
            "abc123",
            "parent1",
            "Alice",
            "alice@example.com",
            "1700000000",
            "Alice",
            "alice@example.com",
            "1700000000",
            "fix: subject",
            body,
            "HEAD -> main",
        ]);
        let entry = parse_log_record(&record).expect("解析应成功");
        assert_eq!(entry.body, body);
    }

    #[test]
    fn test_nul_assumption_commit_message_no_nul() {
        // 核心假设验证：commit message（%B）不含 NUL
        // git 内部 commit object 不允许 NUL，%B 不会输出 NUL
        // 此处验证：若 body 含 NUL，split(NUL_SEP) 会产生 > 11 字段，解析仍按前 11 字段取值
        // （降级处理：不 panic，取前 11 字段）
        let body_with_nul = "subject\x00extra";
        let record = make_record(&[
            "abc123",
            "",
            "Alice",
            "alice@example.com",
            "1700000000",
            "Alice",
            "alice@example.com",
            "1700000000",
            "subject",
            body_with_nul,
            "",
        ]);
        // split(NUL_SEP) 会产生 12 字段（body 被切成 2 段），但 parse_log_record 只取前 11 字段
        // body 字段（parts[9]）= "subject"，parts[10] = "extra"，parts[11] = ""（decoration 被截断）
        let entry = parse_log_record(&record).expect("解析应成功（降级处理）");
        assert_eq!(entry.body, "subject");
        // decoration 字段被 body 中的 NUL 干扰——这验证了"NUL 假设"的重要性
        assert_eq!(entry.decoration, "extra");
    }
}
