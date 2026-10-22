//! 通用进程执行器（`ProcessExecutor`）
//!
//! 封装 `tokio::process::Command`，提供与具体命令无关的通用进程执行能力：
//! - 超时控制（`tokio::time::timeout`）
//! - 环境加固（调用方通过 `env` / `env_remove` 设置）
//! - Windows 控制台抑制（`CREATE_NO_WINDOW`）
//! - stdout / stderr 并发读取（防管道死锁）
//! - 进程清理（`kill_on_drop` + 超时强杀）
//!
//! 不限于 git——后续可复用执行 SSH、GPG 等外部命令。

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::time::timeout;

use crate::error::{AppError, AppResult};
use crate::process::output::ProcessOutput;

/// 通用进程执行器：参数数组模式，无 shell 字符串拼接。
///
/// 封装 `tokio::process::Command`，提供超时控制、管道死锁防护、/// Windows 控制台抑制、进程清理。
pub struct ProcessExecutor;

impl ProcessExecutor {
    pub fn new() -> Self {
        Self
    }

    /// Run a command with timeout. `args[0]` is the executable, `args[1..]` are arguments.
    pub async fn run(
        &self,
        working_dir: &Path,
        args: &[&str],
        timeout_duration: Duration,
    ) -> AppResult<ProcessOutput> {
        self.run_with_stdin(working_dir, args, None, timeout_duration)
            .await
    }

    /// Run a command with optional stdin data and timeout.
    pub async fn run_with_stdin(
        &self,
        working_dir: &Path,
        args: &[&str],
        stdin_data: Option<&[u8]>,
        timeout_duration: Duration,
    ) -> AppResult<ProcessOutput> {
        let mut cmd = Command::new(args[0]);
        cmd.args(&args[1..])
            .current_dir(working_dir)
            .stdin(if stdin_data.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        // Windows: prevent child console windows from flashing when the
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
            .map_err(|e| AppError::git_error(format!("进程启动失败: {e}")))?;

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

        let (_, _, status_res) = match timeout(timeout_duration, drain_and_wait).await {
            Ok(res) => res,
            Err(_) => {
                // Timeout: explicitly kill the child and reap it so we do not
                // leak a runaway process. The drain futures are dropped
                // (cancelled) together with the timed-out future, so no further
                // output is read; kill_on_drop(true) is set on spawn as a
                // backstop.
                let _ = child.start_kill();
                let _ = child.wait().await;
                return Err(AppError::git_timeout(format!(
                    "命令超时: {args:?}"
                )));
            }
        };

        let status =
            status_res.map_err(|e| AppError::git_error(format!("输出读取失败: {e}")))?;

        Ok(ProcessOutput {
            stdout: stdout_buf,
            stderr: String::from_utf8_lossy(&stderr_buf).to_string(),
            exit_code: status.code(),
            success: status.success(),
        })
    }
}
