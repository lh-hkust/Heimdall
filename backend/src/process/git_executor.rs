//! Git 命令执行器（`GitExecutor`）
//!
//! 基于 [`ProcessExecutor`](crate::process::executor::ProcessExecutor) 的 Git 专用执行器。
//! 管理 git 可执行文件路径、`-c` 参数前缀（`core.quotepath=false` / `core.autocrlf=false`）、
//! 并发信号量、环境变量清理（`GIT_DIR` / `GIT_WORK_TREE` / `GIT_INDEX_FILE` /
//! `GIT_TERMINAL_PROMPT`）、UTF-8 / raw 两种输出模式。
//!
//! 从 `git.rs` 迁移而来，方法签名与行为完全一致。

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::error::{AppError, AppResult};
use crate::process::executor::ProcessExecutor;
use crate::state::AppState;

/// 简单操作超时（commit / checkout / stage 等）。
pub const SIMPLE_OP_TIMEOUT: Duration = Duration::from_secs(15);
/// 复杂操作超时（fetch / push / pull / clone 等）。
pub const COMPLEX_OP_TIMEOUT: Duration = Duration::from_secs(120);
/// 二进制文件检测前缀长度（NUL 字节存在性嗅探）。
pub const BINARY_SNIFF_SIZE: usize = 8192;

/// Raw (byte-exact) git invocation result. Unlike [`GitOutput`], stdout is kept
/// as raw bytes so binary blob content (e.g. for the `file/raw` endpoint) is
/// never mangled by a lossy UTF-8 conversion.
pub struct GitRawOutput {
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub success: bool,
}

/// Single git invocation result.
pub struct GitOutput {
    pub stdout: String,
    pub stderr: String,
    pub success: bool,
}

/// Git command executor: parameter-array mode, no shell string interpolation.
///
/// 持有 `Arc<AppState>` 引用以访问锁注册表（信号量从 `LockRegistry` 迁移到此处）。
pub struct GitExecutor {
    pub state: Arc<AppState>,
    executor: ProcessExecutor,
}

impl GitExecutor {
    pub fn new(state: Arc<AppState>) -> Self {
        Self {
            state,
            executor: ProcessExecutor::new(),
        }
    }

    /// Run git with args in the repo dir, with timeout and env hardening.
    pub async fn run(
        &self,
        repo_root: &Path,
        args: &[&str],
        complex: bool,
    ) -> AppResult<GitOutput> {
        let budget = if complex {
            COMPLEX_OP_TIMEOUT
        } else {
            SIMPLE_OP_TIMEOUT
        };
        self.run_with_stdin(repo_root, args, None, budget).await
    }

    /// Run git with optional stdin input.
    pub async fn run_with_stdin(
        &self,
        repo_root: &Path,
        args: &[&str],
        stdin_data: Option<&[u8]>,
        budget: Duration,
    ) -> AppResult<GitOutput> {
        let out = self.run_raw(repo_root, args, stdin_data, budget).await?;
        Ok(GitOutput {
            stdout: String::from_utf8_lossy(&out.stdout).to_string(),
            stderr: out.stderr,
            success: out.success,
        })
    }

    /// Run git keeping stdout as raw bytes (byte-exact, no lossy UTF-8
    /// conversion). Used by blob-reading endpoints such as `file/raw` where
    /// binary content must round-trip unchanged. stdout is drained to a byte
    /// vector instead of a String.
    pub async fn run_raw(
        &self,
        repo_root: &Path,
        args: &[&str],
        stdin_data: Option<&[u8]>,
        budget: Duration,
    ) -> AppResult<GitRawOutput> {
        // Acquire a concurrency permit so we never spawn more than the
        // configured number of git processes at once.
        let _permit = self
            .state
            .locks
            .semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| AppError::internal("信号量已关闭"))?;

        // Build the full command: "git" + args
        let mut full_args = vec!["git"];
        full_args.extend_from_slice(args);

        let mut cmd = tokio::process::Command::new(&full_args[0]);
        cmd.args(&full_args[1..])
            .current_dir(repo_root)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env(
                "GIT_SSH_COMMAND",
                "ssh -o BatchMode=yes -o ConnectTimeout=5",
            )
            // Clear inherited git env vars: if Heimdall is started from inside
            // a git work tree, GIT_DIR/GIT_WORK_TREE/GIT_INDEX_FILE would leak
            // into every child and make it operate on the wrong repository.
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .stdin(if stdin_data.is_some() {
                std::process::Stdio::piped()
            } else {
                std::process::Stdio::null()
            })
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);

        // On Windows, prevent child console windows from flashing when the
        // parent is a GUI-subsystem binary (windows_subsystem = "windows").
        // CREATE_NO_WINDOW (0x08000000) suppresses the implicit console that
        // a console-subsystem child (git.exe) would otherwise allocate.
        // tokio::process::Command inherits std's CommandExt on Windows, so
        // creation_flags is available without an explicit trait import.
        #[cfg(target_os = "windows")]
        {
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        // spawn() is sync (returns Result), so time-bounding the whole
        // invocation below is what matters; wrap the spawn error here.
        let mut child = cmd
            .spawn()
            .map_err(|e| AppError::git_error(format!("git 进程启动失败: {e}")))?;

        if let Some(data) = stdin_data {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(data).await;
                let _ = stdin.flush().await;
            }
        }

        // Take stdout/stderr handles and drain them CONCURRENTLY with waiting
        // for the child to exit. This is mandatory: if output exceeds the pipe
        // buffer (64KB on Windows), git blocks writing to the full pipe and
        // never exits — a classic pipe deadlock that previously surfaced as a
        // spurious 120s GIT_TIMEOUT on large diffs/logs. `tokio::join!` polls
        // wait + both reads together so all make progress; once the child exits
        // the write ends close and the reads hit EOF. This mirrors tokio's own
        // Child::wait_with_output() semantics but keeps `child` borrowable so
        // the timeout branch can still kill and reap the process.
        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        let mut stdout_buf: Vec<u8> = Vec::new();
        let mut stderr_buf: Vec<u8> = Vec::new();

        let drain_and_wait = async {
            let read_stdout = async {
                if let Some(out) = stdout.as_mut() {
                    let _ = out.read_to_end(&mut stdout_buf).await;
                }
            };
            let read_stderr = async {
                if let Some(err) = stderr.as_mut() {
                    let _ = err.read_to_end(&mut stderr_buf).await;
                }
            };
            let wait = child.wait();
            tokio::join!(read_stdout, read_stderr, wait)
        };

        let (_, _, status_res) = match tokio::time::timeout(budget, drain_and_wait).await {
            Ok(res) => res,
            Err(_) => {
                // Timeout: explicitly kill the child and reap it so we do not
                // leak a runaway git process. The drain futures are dropped
                // (cancelled) together with the timed-out future, so no further
                // output is read; kill_on_drop(true) is set on spawn as a
                // backstop.
                let _ = child.start_kill();
                let _ = child.wait().await;
                return Err(AppError::git_timeout(format!("git 命令超时: {args:?}")));
            }
        };

        let status =
            status_res.map_err(|e| AppError::git_error(format!("git 输出读取失败: {e}")))?;

        Ok(GitRawOutput {
            stdout: stdout_buf,
            stderr: String::from_utf8_lossy(&stderr_buf).to_string(),
            success: status.success(),
        })
    }

    /// Run a git command with `-c` prefix (UTF-8 paths + LF-safe byte-exact
    /// semantics). Pinning `core.autocrlf=false` keeps write commands such as
    /// `git restore` byte-exact: on machines with system/global
    /// `core.autocrlf=true`, a checkout/restore would otherwise rewrite LF
    /// blobs to CRLF, leaving the working tree "modified" after a discard.
    pub async fn run_utf8(
        &self,
        repo_root: &Path,
        args: &[&str],
        complex: bool,
    ) -> AppResult<GitOutput> {
        let prefixed: Vec<&str> = ["-c", "core.quotepath=false", "-c", "core.autocrlf=false"]
            .into_iter()
            .chain(args.iter().copied())
            .collect();
        self.run(repo_root, &prefixed, complex).await
    }

    /// Like `run_utf8` but passes stdin data (used by `git apply` for line staging).
    pub async fn run_utf8_with_stdin(
        &self,
        repo_root: &Path,
        args: &[&str],
        stdin_data: &[u8],
        complex: bool,
    ) -> AppResult<GitOutput> {
        let prefixed: Vec<&str> = ["-c", "core.quotepath=false", "-c", "core.autocrlf=false"]
            .into_iter()
            .chain(args.iter().copied())
            .collect();
        let budget = if complex {
            COMPLEX_OP_TIMEOUT
        } else {
            SIMPLE_OP_TIMEOUT
        };
        self.run_with_stdin(repo_root, &prefixed, Some(stdin_data), budget)
            .await
    }

    /// Run a continuation-style command with `core.editor=true` so the commit
    /// message editor never blocks (cherry-pick --continue, revert --continue).
    pub async fn run_utf8_with_stdin_editor(
        &self,
        repo_root: &Path,
        args: &[&str],
        complex: bool,
    ) -> AppResult<GitOutput> {
        let prefixed: Vec<&str> = [
            "-c",
            "core.quotepath=false",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.editor=true",
        ]
        .into_iter()
        .chain(args.iter().copied())
        .collect();
        self.run(repo_root, &prefixed, complex).await
    }
}

// ---- tokio io traits (used by run_raw) ----
use tokio::io::{AsyncReadExt, AsyncWriteExt};
