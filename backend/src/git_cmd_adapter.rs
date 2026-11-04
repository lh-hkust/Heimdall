//! GitCommandRunnerExt adapter —— 将 backend 的 `GitExecutor` 适配为
//! `git_cmd::GitCommandRunnerExt` trait（D2：依赖反转，避免循环依赖）。
//!
//! `git-cmd` crate 不能依赖 `backend`（backend 依赖 git-cmd，会循环），
//! 通过 trait 抽象解耦：backend 实现 `impl GitCommandRunnerExt for GitExecutor`。
//!
//! 本 adapter 仅实现 `log_stream`（流式读取，被 `GitLogProvider` 调用）。写操作（stage/commit/push 等）
//! 由 backend 直接调 `GitExecutor` 固有方法 + `refresh_state_after_command`（`backend/src/api.rs`），不经本 trait。
//!
//! # log_stream 流式实现（D6 + 审计 G-02）
//!
//! `log_stream` 使用 `tokio::process::Command` + 字节流解析 + 每块 `yield_now`
//! 流式读取 `git log` 输出，避免大仓库（10000+ commit）一次性 `read_to_string` 阻塞 reactor
//! （vcslog-framework D15 P0 风险）。
//!
//! **审计 G-02 解析边界修正**：git commit object 只禁止 NUL（`\x00`），`0x1E` 是合法字节。
//! 因此格式串不再以 `%x1e` 作记录边界，而是：
//! - 字段分隔 = NUL（`%x00`，git 保证 commit 内容无 NUL）
//! - 记录分隔 = NUL（`git log -z`）
//! - 解析按"每 `LOG_FIELD_COUNT`（12）个 NUL 字段 = 1 条记录"切分
//!
//! 单条记录解析失败只 `tracing::warn!` 并跳过，绝不 `yield Err` 终止整页（旧实现会让
//! 一条含 `0x1E` 的 commit 把整个 Log 列表变成 500）。
//!
//! # P0 约束（参考 brief「P0 并发约束」+「P0 解析约束」）
//!
//! - **所有 spawn 路径设 `CREATE_NO_WINDOW`**（Windows）：统一经 `process::spawn::base_command`
//! - **`log_stream` 30s 空闲超时**：纳入 `GitCommandBudget::LogStream`（审计 G-05）
//! - **空仓库返回空 Vec（非 error）**：识别 stderr "does not have any commits yet"
//! - **`run_utf8` 须读 `out.success` 而非假设 exit 0**
//! - **stderr 与 stdout 分离**：只解析 stdout，stderr 进错误分类/detail
//! - **二进制 commit message 用 `String::from_utf8_lossy`**：不 panic
//! - **超长 commit message body 上限 64KB**：超限截断

use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures::stream::{Stream, StreamExt};
use tokio::io::AsyncReadExt;
use tokio::process::{Child, ChildStderr, ChildStdout};

use crate::error::{AppError, AppResult};
use crate::process::spawn;
use crate::process::GitExecutor;

use git_cmd::{
    GitCommandRunnerExt, LogCommitEntry, LogStreamError, LOG_FIELD_COUNT, LOG_STREAM_FORMAT,
};

// 注：MAX_BODY_BYTES 由 git_cmd 统一提供（测试经 `git_cmd::MAX_BODY_BYTES` 引用）。
/// `log_stream` 超时（30s），纳入 `GitCommandBudget::LogStream`（审计 G-05）。
pub use crate::process::git_executor::LOG_STREAM_TIMEOUT;

/// git-cmd-framework P0 修复 + 审计 G-06：持有 child 句柄的流式读取器。
///
/// `Drop` 时 `start_kill()` + 专用 reaper 任务 `timeout(3s, child.wait())`（真正 reap），
/// 与 `GitCommandBudget::LogStream` 的超时语义区分开：本 reaper 只保证"drop 后 3s 内回收"。
pub(crate) struct GitStream {
    /// git 子进程句柄（`Option` 以便 Drop 中 move 进 reaper 任务）。
    child: Option<Child>,
    /// 子进程 stdout（字节流读取）。
    stdout: Option<ChildStdout>,
    /// 子进程 stderr（EOF 后读取，用于错误分类；审计 G-03）。
    stderr: Option<ChildStderr>,
    /// reaper 完成标志（测试用于观察 3s reap 是否真的发生；审计 G-06 受控实验）。
    reap_done: Arc<AtomicBool>,
}

impl GitStream {
    /// 读取下一块字节（异步，让出 reactor）。
    async fn read_chunk(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.stdout.as_mut() {
            Some(out) => out.read(buf).await,
            None => Ok(0),
        }
    }

    /// EOF 后收尾：读取 stderr、等待子进程并返回（退出状态, stderr）。
    ///
    /// 审计 G-03：原实现把 stderr 丢到 `Stdio::null()` 且从不检查退出码，
    /// "空仓库 / 不是仓库 / 坏 revision" 统一表现为空列表 + 200。
    async fn finish(&mut self) -> (Option<std::process::ExitStatus>, String) {
        // 先读 stderr（有界 5s，避免异常 git 进程卡住收尾）
        let stderr = if let Some(mut err) = self.stderr.take() {
            let mut buf: Vec<u8> = Vec::new();
            let _ = tokio::time::timeout(Duration::from_secs(5), err.read_to_end(&mut buf)).await;
            String::from_utf8_lossy(&buf).to_string()
        } else {
            String::new()
        };
        // 关闭 stdout
        self.stdout.take();
        // 等待子进程（3s 有界 reap）
        let status = if let Some(mut child) = self.child.take() {
            let waited = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
            self.reap_done.store(true, Ordering::SeqCst);
            waited.ok().and_then(|r| r.ok())
        } else {
            None
        };
        (status, stderr)
    }

    /// 子进程 pid（测试用于观察进程回收；审计 G-06）。
    #[cfg(test)]
    fn pid(&self) -> Option<u32> {
        self.child.as_ref().and_then(|c| c.id())
    }

    /// reaper 完成标志句柄（测试用）。
    #[cfg(test)]
    fn reap_done_handle(&self) -> Arc<AtomicBool> {
        self.reap_done.clone()
    }
}

impl Drop for GitStream {
    fn drop(&mut self) {
        // 审计 G-06：原实现 `start_kill()` 后立即 `try_wait()`（几乎总是 None，从未 reap），
        // 与验收文案"child.wait() 被调用（最多等 3s）"矛盾。现改为：
        // start_kill() → 专用 reaper 任务 timeout(3s, child.wait())，真正回收。
        self.stdout.take();
        self.stderr.take();
        let Some(mut child) = self.child.take() else {
            return;
        };
        let _ = child.start_kill();
        let reap_done = self.reap_done.clone();
        if tokio::runtime::Handle::try_current().is_ok() {
            // reaper task：child move 进任务，wait 完成后置标志；kill_on_drop(true) 兜底。
            tokio::spawn(async move {
                let _ = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
                reap_done.store(true, Ordering::SeqCst);
            });
        } else {
            // 无运行时（极少数同步 drop 场景）：非阻塞兜底 + kill_on_drop
            let _ = child.try_wait();
            reap_done.store(true, Ordering::SeqCst);
        }
    }
}

/// spawn `git log` 流式进程（兼容既有 `git.rs::log(page, per_page)` 调用点）。
///
/// 审计 L-01：内部分页语义改为 `skip = (page-1)*per_page`，与 `--skip/--max-count` 一一对应。
pub(crate) async fn spawn_log_stream(
    repo_root: &Path,
    page: u32,
    per_page: u32,
) -> AppResult<GitStream> {
    let skip = page.saturating_sub(1).saturating_mul(per_page);
    spawn_log_stream_with_skip(repo_root, skip, per_page).await
}

/// spawn `git log` 流式进程（显式 skip/max_count，供 `GitLogProvider` 分页透传）。
///
/// 命令格式（D2 决策 + 审计 G-02）：
/// `log <LOG_STREAM_FORMAT> --no-color -z --skip <skip> --max-count <max_count>`
///
/// 统一经 `process::spawn::git_command`（CREATE_NO_WINDOW + kill_on_drop + 唯一 env 构造）。
pub(crate) async fn spawn_log_stream_with_skip(
    repo_root: &Path,
    skip: u32,
    max_count: u32,
) -> AppResult<GitStream> {
    let args: Vec<String> = vec![
        "log".to_string(),
        LOG_STREAM_FORMAT.to_string(),
        "--no-color".to_string(),
        "-z".to_string(),
        "--skip".to_string(),
        skip.to_string(),
        "--max-count".to_string(),
        max_count.to_string(),
    ];

    let mut cmd = spawn::git_command(repo_root);
    cmd.args(&args);
    cmd.stdout(std::process::Stdio::piped());
    // 审计 G-03：stderr piped（原 null 导致失败与空仓库不可区分）
    cmd.stderr(std::process::Stdio::piped());
    cmd.stdin(std::process::Stdio::null());

    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::git_error(format!("git log spawn 失败: {e}")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::git_error("git log stdout 未 piped"))?;
    let stderr = child.stderr.take();
    Ok(GitStream {
        child: Some(child),
        stdout: Some(stdout),
        stderr,
        reap_done: Arc::new(AtomicBool::new(false)),
    })
}

/// 空仓库 stderr 识别（P0 约束：空仓库返回空 Vec 而非 error）。
fn is_empty_repo_stderr(stderr: &str) -> bool {
    stderr.contains("does not have any commits yet")
}

/// 将 `GitStream` 包装为 `Stream<Item = Result<LogCommitEntry, LogStreamError>>`。
///
/// # 解析边界（审计 G-02）
///
/// 字节级状态机：以 NUL 切字段，累计 `LOG_FIELD_COUNT` 个字段即完成一条记录。
/// `%B` 中的 `0x1E`/换行都只是字段内容；NUL 由 git 禁止于 commit object，故无歧义。
///
/// # 容错（审计 G-02 ③）
///
/// 单条解析失败 `tracing::warn!` + 跳过，不 `yield Err`，不终止整页。
pub(crate) fn parse_log_stream(
    mut stream: GitStream,
) -> Pin<Box<dyn Stream<Item = Result<LogCommitEntry, LogStreamError>> + Send>> {
    let stream = async_stream::stream! {
        // 审计 G-05：超时预算统一取 GitCommandBudget::LogStream（30s），不再用 adapter 私有常量。
        let idle_timeout = crate::process::git_executor::GitCommandBudget::LogStream
            .timeout()
            .unwrap_or(LOG_STREAM_TIMEOUT);
        let mut buf = vec![0u8; 64 * 1024];
        let mut field_bytes: Vec<u8> = Vec::new();
        let mut fields: Vec<String> = Vec::with_capacity(LOG_FIELD_COUNT);

        loop {
            let read_res = tokio::time::timeout(idle_timeout, stream.read_chunk(&mut buf)).await;
            let n = match read_res {
                Ok(Ok(0)) => break, // EOF
                Ok(Ok(n)) => n,
                Ok(Err(e)) => {
                    yield Err(LogStreamError::io(format!("git log 读取失败: {e}")));
                    return;
                }
                Err(_) => {
                    yield Err(LogStreamError::timeout(format!(
                        "git log 流式读取超时（{}s），可能仓库过大或 git 进程 hang",
                        idle_timeout.as_secs()
                    )));
                    return;
                }
            };
            for &b in &buf[..n] {
                if b == 0 {
                    // NUL：字段结束（也是 -z 的记录结束标记）
                    let field = String::from_utf8_lossy(&field_bytes).into_owned();
                    field_bytes.clear();
                    fields.push(field);
                    if fields.len() == LOG_FIELD_COUNT {
                        match crate::git_log_parser::parse_log_fields(&fields) {
                            Ok(entry) => yield Ok(entry),
                            Err(e) => {
                                // 单条坏记录：warn + 跳过，不终止整页（审计 G-02）
                                tracing::warn!(
                                    error = %e,
                                    record_head = %fields.first().map(|s| s.chars().take(80).collect::<String>()).unwrap_or_default(),
                                    "git log 记录解析失败，已跳过该条 commit"
                                );
                            }
                        }
                        fields.clear();
                    }
                } else {
                    field_bytes.push(b);
                }
            }
            // 每块 yield 让出 reactor（避免大仓库阻塞）
            tokio::task::yield_now().await;
        }

        // EOF 后处理无记录分隔符的残余字段（异常截断场景；字段完整才解析）
        if !field_bytes.is_empty() {
            fields.push(String::from_utf8_lossy(&field_bytes).into_owned());
            field_bytes.clear();
        }
        if fields.len() >= LOG_FIELD_COUNT {
            match crate::git_log_parser::parse_log_fields(&fields) {
                Ok(entry) => yield Ok(entry),
                Err(e) => tracing::warn!(error = %e, "git log 尾部记录解析失败，已跳过"),
            }
        }

        // 审计 G-03/L-07：EOF 后读取 stderr + 退出码，区分"空仓库"与真实失败
        let (status, stderr) = stream.finish().await;
        if let Some(status) = status {
            if !status.success() {
                if is_empty_repo_stderr(&stderr) {
                    // P0 约束：空仓库返回空 Vec（非 error）
                    tracing::debug!("git log：仓库尚无 commit（返回空列表）");
                } else {
                    yield Err(LogStreamError::child_failed(
                        "git log 执行失败",
                        stderr,
                    ));
                }
            }
        } else if !stderr.trim().is_empty() {
            tracing::warn!(stderr = %stderr, "git log 收尾未能取得退出码");
        }
    };
    Box::pin(stream)
}

#[async_trait]
impl GitCommandRunnerExt for GitExecutor {
    /// `git log` 流式读取（D6 流式改造 + 审计 G-02 NUL 记录分隔）。
    ///
    /// `skip`/`max_count` 由调用方（`GitLogProvider`）按分页计算，adapter 不再自行推导
    /// `page/per_page`（审计 L-01：原 provider 把 page 写死 1）。
    fn log_stream(
        &self,
        repo_root: &Path,
        skip: u32,
        max_count: u32,
    ) -> Pin<Box<dyn Stream<Item = Result<LogCommitEntry, LogStreamError>> + Send + '_>> {
        let repo_root = repo_root.to_path_buf();
        let stream = async_stream::stream! {
            let git_stream = match spawn_log_stream_with_skip(&repo_root, skip, max_count).await {
                Ok(s) => s,
                Err(e) => {
                    yield Err(LogStreamError::io(e.message().to_string()));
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

/// 校验 commit 引用形态（审计 L-09）。
///
/// 允许：
/// - 完整 commit hash：40 位（SHA-1）或 64 位（SHA-256）十六进制
/// - `HEAD`
/// - `refs/*` 全名（仅允许 ref 名合法字符，禁止 `..` / `@{` / 空白 / 控制字符 / 前导 `-`）
///
/// 短 hash / 任意 revision 表达式（如 `main~1`、`--output=x`）返回 `false` → API 层 400。
pub fn validate_commit_ref(hash: &str) -> bool {
    if hash.is_empty() {
        return false;
    }
    if matches!(hash.len(), 40 | 64) && hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return true;
    }
    if hash == "HEAD" {
        return true;
    }
    if let Some(rest) = hash.strip_prefix("refs/") {
        if rest.is_empty() || hash.contains("..") || hash.contains("@{") {
            return false;
        }
        return rest.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | '@' | '{' | '}')
        });
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git_log_parser::parse_log_record;

    fn make_fields(hash: &str, body: &str) -> Vec<String> {
        vec![
            hash.to_string(),
            String::new(),
            "Alice".to_string(),
            "alice@example.com".to_string(),
            "1700000000".to_string(),
            "Alice".to_string(),
            "alice@example.com".to_string(),
            "1700000000".to_string(),
            "subject".to_string(),
            body.to_string(),
            String::new(),
            "N".to_string(),
        ]
    }

    fn make_record(fields: &[String]) -> String {
        fields.join("\x00")
    }

    // ---- 审计 L-09：hash 校验 ----

    #[test]
    fn test_validate_commit_ref_accepts_full_hash() {
        assert!(validate_commit_ref(
            "0123456789abcdef0123456789abcdef01234567"
        ));
        assert!(validate_commit_ref(
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        ));
        assert!(validate_commit_ref("HEAD"));
        assert!(validate_commit_ref("refs/heads/feature/foo"));
    }

    #[test]
    fn test_validate_commit_ref_rejects_short_and_options() {
        assert!(!validate_commit_ref("abc123"), "短 hash 应拒绝（400 而非 500）");
        assert!(!validate_commit_ref("--output=evil.sh"));
        assert!(!validate_commit_ref("main~1"));
        assert!(!validate_commit_ref("refs/heads/../../x"));
        assert!(!validate_commit_ref(""));
        assert!(!validate_commit_ref(&"z".repeat(40)), "非 hex 40 位应拒绝");
    }

    // ---- 解析器（迁移到 git_log_parser 后仍保留 adapter 层回归） ----

    #[test]
    fn test_parse_log_record_normal() {
        let record = make_record(&make_fields("abc123def456", "subject\n\nbody"));
        let entry = parse_log_record(&record).expect("解析应成功");
        assert_eq!(entry.hash, "abc123def456");
        assert_eq!(entry.short_hash, "abc123d");
        assert_eq!(entry.body, "subject\n\nbody");
    }

    #[test]
    fn test_parse_log_record_body_with_rs() {
        // 审计 G-02：%B 含 0x1E 不再被当作记录边界
        let body = "subject\n\nbody-with-RS:\u{1e}here";
        let record = make_record(&make_fields("abc123", body));
        let entry = parse_log_record(&record).expect("含 RS 的 body 应正常解析");
        assert_eq!(entry.body, body);
    }

    #[test]
    fn test_parse_log_record_insufficient_fields_fails() {
        let record = ["hash", "parents", "author"].join("\x00");
        assert!(parse_log_record(&record).is_err());
    }

    #[test]
    fn test_parse_log_record_body_truncation() {
        let long_body = "x".repeat(git_cmd::MAX_BODY_BYTES + 1000);
        let record = make_record(&make_fields("abc123", &long_body));
        let entry = parse_log_record(&record).expect("解析应成功");
        assert!(entry.body.len() <= git_cmd::MAX_BODY_BYTES);
    }

    // ---- 审计 G-01：时间列回归 ----

    #[test]
    fn test_parse_log_record_relative_date_is_human_readable() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let mut fields = make_fields("abc123", "body");
        fields[4] = format!("{}", now - 2 * 86400);
        let entry = parse_log_record(&make_record(&fields)).expect("解析应成功");
        assert!(entry.relative_date.contains('天'), "{}", entry.relative_date);
        assert!(!entry.relative_date.chars().all(|c| c.is_ascii_digit()));
    }

    // ---- 真实 spawn：流式解析 + 错误分类 + 回收（受控实验载体） ----

    fn git_in(dir: &Path, args: &[&str]) {
        let mut cmd = std::process::Command::new("git");
        cmd.current_dir(dir);
        cmd.args(args);
        // 清除进程级 GIT_* 变量（其它并行测试可能设置 GIT_DIR，污染 fixture）
        for (k, _) in std::env::vars() {
            if k.starts_with("GIT_") {
                cmd.env_remove(&k);
            }
        }
        #[cfg(target_os = "windows")]
        {
            use crate::process::spawn::CREATE_NO_WINDOW;
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let out = cmd.output().expect("git 命令应可执行");
        assert!(
            out.status.success(),
            "git {:?} 失败: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// 构造含一条 "body 内含 0x1E" commit 的临时仓库。
    fn setup_repo_with_rs_commit() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("创建临时目录失败");
        let root = dir.path();
        git_in(root, &["init", "--initial-branch=main"]);
        git_in(root, &["config", "user.email", "a@b.c"]);
        git_in(root, &["config", "user.name", "A"]);
        std::fs::write(root.join("a.txt"), "a").unwrap();
        git_in(root, &["add", "a.txt"]);
        git_in(root, &["commit", "-m", "first"]);
        std::fs::write(root.join("a.txt"), "b").unwrap();
        git_in(root, &["add", "a.txt"]);
        // 用 -F 写入含 0x1E 的 body（git 允许，NUL 才禁止）
        let msg_path = root.join("msg.txt");
        std::fs::write(&msg_path, "second\n\nbody-with-RS:\u{1e}here\n").unwrap();
        git_in(root, &["commit", "-F", "msg.txt"]);
        dir
    }

    /// 审计 G-02 鉴别力：body 含 0x1E 时整页仍返回全部 commit（旧实现切错后该条丢失/整页 Err）。
    #[tokio::test]
    async fn test_log_stream_tolerates_rs_in_body() {
        let dir = setup_repo_with_rs_commit();
        let git_stream = spawn_log_stream_with_skip(dir.path(), 0, 10)
            .await
            .expect("spawn 应成功");
        let mut stream = parse_log_stream(git_stream);
        let mut entries = Vec::new();
        while let Some(item) = stream.next().await {
            match item {
                Ok(e) => entries.push(e),
                Err(e) => panic!("不应因 body 含 RS 而报错: {e}"),
            }
        }
        assert_eq!(entries.len(), 2, "两条 commit 都应返回");
        assert!(
            entries[0].body.contains('\u{1e}'),
            "含 RS 的 body 应原样保留: {:?}",
            entries[0].body
        );
        // G-01：真实 git 输出的 relative_date 不是纯数字
        assert!(
            !entries[0].relative_date.chars().all(|c| c.is_ascii_digit()),
            "relative_date 不得是 epoch 数字: {}",
            entries[0].relative_date
        );
    }

    /// 审计 L-01：skip/max_count 透传（第 2 页只返回第 2 条）。
    #[tokio::test]
    async fn test_log_stream_skip_pagination() {
        let dir = setup_repo_with_rs_commit();
        let git_stream = spawn_log_stream_with_skip(dir.path(), 1, 1).await.unwrap();
        let mut stream = parse_log_stream(git_stream);
        let mut entries = Vec::new();
        while let Some(item) = stream.next().await {
            entries.push(item.expect("分页读取应成功"));
        }
        assert_eq!(entries.len(), 1, "skip=1,max=1 应只返回 1 条");
        assert_eq!(entries[0].message, "first");
    }

    /// 审计 G-03：非仓库路径应返回 ChildFailed 错误，而不是静默空列表。
    #[tokio::test]
    async fn test_log_stream_reports_child_failure() {
        let dir = tempfile::tempdir().expect("创建临时目录失败");
        let git_stream = spawn_log_stream_with_skip(dir.path(), 0, 10)
            .await
            .expect("spawn 本身应成功");
        let mut stream = parse_log_stream(git_stream);
        let mut saw_err = false;
        while let Some(item) = stream.next().await {
            if let Err(e) = item {
                saw_err = true;
                assert_eq!(e.kind(), git_cmd::LogStreamErrorKind::ChildFailed);
            }
        }
        assert!(saw_err, "非 git 仓库应返回错误（旧实现静默空列表）");
    }

    /// 审计 G-03：空仓库返回空列表而非错误。
    #[tokio::test]
    async fn test_log_stream_empty_repo_is_ok() {
        let dir = tempfile::tempdir().expect("创建临时目录失败");
        git_in(dir.path(), &["init", "--initial-branch=main"]);
        let git_stream = spawn_log_stream_with_skip(dir.path(), 0, 10)
            .await
            .expect("spawn 应成功");
        let mut stream = parse_log_stream(git_stream);
        let mut entries = Vec::new();
        while let Some(item) = stream.next().await {
            match item {
                Ok(e) => entries.push(e),
                Err(e) => panic!("空仓库不应报错: {e}"),
            }
        }
        assert!(entries.is_empty(), "空仓库应返回空列表");
    }

    /// 审计 G-06 受控实验载体：drop GitStream 后 reaper 必须在 3s 内真正 `wait()` 回收。
    ///
    /// 缺陷植入方式：把 `Drop` 改回 `start_kill()+try_wait()`（不 spawn reaper），
    /// 本测试会在 5s 内等不到 `reap_done` 而变红。
    #[tokio::test]
    async fn test_drop_reaps_child_within_3s() {
        let dir = setup_repo_with_rs_commit();
        let stream = spawn_log_stream_with_skip(dir.path(), 0, 10).await.unwrap();
        assert!(stream.pid().is_some(), "spawn 后应有 pid");
        let reap_done = stream.reap_done_handle();
        drop(stream);
        let waited = tokio::time::timeout(Duration::from_secs(5), async {
            while !reap_done.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        assert!(
            waited.is_ok(),
            "Drop 后 reaper 未在 5s 内完成 child.wait()（G-06 回归）"
        );
    }
}