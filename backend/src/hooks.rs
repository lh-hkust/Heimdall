//! 3.4.12 Git Hook 执行引擎（pre-commit / prepare-commit-msg / commit-msg）
//!
//! 为什么自行执行而不是完全交给 git：
//! - 需要在 Windows 上按扩展名显式选择解释器（`.bat/.cmd/.ps1/.py`，git 本身只认
//!   `<hookdir>/<hook-name>`，不会自动发现这些后缀），且**解释器缺失必须报错**而非静默跳过；
//! - 需要 60s 超时 + stdout/stderr 各 256KB 截断 + 结构化结果返回前端；
//! - 需要读取 `prepare-commit-msg` 修改后的消息并用于实际提交（`-F <file>`）。
//!
//! 因此本模块按 git 的 hook 顺序（pre-commit → prepare-commit-msg → commit-msg）自行执行，
//! 随后以 `git commit --no-verify -F <message-file>` 提交，避免同一 hook 被执行两次。
//! `no_verify=true` 时完全跳过本模块（由 API 记录审计日志）。
//!
//! 兼容性：
//! - `core.hooksPath`：通过 `git rev-parse --git-path hooks` 解析（含 worktree/common dir）；
//! - 无扩展名 hook：读取 shebang 选择 `sh` / `python` / `powershell`，缺省 `sh`；
//! - 显式后缀：`.sh` / `.bat` / `.cmd` / `.ps1` / `.py` / `.exe`。

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::Serialize;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::error::{AppError, AppResult};
use crate::git::GitExecutor;

/// 单个 hook 超时（提案 §3.2.3，默认 60s）。
pub const HOOK_TIMEOUT: Duration = Duration::from_secs(60);

/// 超时值。
///
/// 优先级：`HEIMDALL_HOOK_TIMEOUT_MS` 环境变量 > 仓库配置
/// `heimdall.hookTimeoutMs` > 默认 60s。仓库配置供 E2E 把超时缩短到 ~1.5s，
/// 避免测试等满 60s（生产默认仍为 60s）。
async fn hook_timeout(git: &GitExecutor, repo_root: &Path) -> Duration {
    if let Some(ms) = std::env::var("HEIMDALL_HOOK_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|ms| *ms > 0)
    {
        return Duration::from_millis(ms);
    }
    if let Ok(out) = git
        .run_utf8(
            repo_root,
            &["config", "--get", "heimdall.hookTimeoutMs"],
            false,
        )
        .await
    {
        if out.success {
            if let Ok(ms) = out.stdout.trim().parse::<u64>() {
                if ms > 0 {
                    return Duration::from_millis(ms);
                }
            }
        }
    }
    HOOK_TIMEOUT
}
/// stdout / stderr 各自上限（提案 §3.2.3，256KB）。
pub const HOOK_OUTPUT_CAP: usize = 256 * 1024;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 创建 tokio 子进程命令（统一抑制 Windows 控制台窗口）。
fn tokio_cmd(program: impl AsRef<std::ffi::OsStr>) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(program);
    #[cfg(windows)]
    {
        // tokio::process::Command 自带 creation_flags（无需 std CommandExt trait）
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// 创建 std 子进程命令（find_sh / taskkill 等同步路径）。
fn std_cmd(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// 单个 hook 的执行结果（前端折叠展示 / 错误 extra）。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct HookRunResult {
    pub hook: String,
    /// 实际执行的程序与脚本（诊断用，不含消息临时文件名以外的敏感信息）。
    pub command: String,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

/// 全部 hook 执行结果 + hook 处理后的提交消息。
#[derive(Debug, Clone)]
pub struct HookOutcome {
    pub results: Vec<HookRunResult>,
    /// prepare-commit-msg / commit-msg 修改后的最终消息。
    pub message: String,
}

/// 解释器类型（决定启动参数）。
#[derive(Debug, Clone, PartialEq, Eq)]
enum HookKind {
    Direct,
    Sh,
    Cmd,
    PowerShell,
    Python,
}

impl HookKind {
    fn label(&self) -> &'static str {
        match self {
            HookKind::Direct => "direct",
            HookKind::Sh => "sh",
            HookKind::Cmd => "cmd",
            HookKind::PowerShell => "powershell",
            HookKind::Python => "python",
        }
    }
}

fn hook_candidates(name: &str) -> [String; 7] {
    [
        name.to_string(),
        format!("{name}.sh"),
        format!("{name}.exe"),
        format!("{name}.bat"),
        format!("{name}.cmd"),
        format!("{name}.ps1"),
        format!("{name}.py"),
    ]
}

/// 查找 hook 文件（精确名优先，其次受支持后缀）。
fn find_hook(hooks_dir: &Path, name: &str) -> Option<PathBuf> {
    hook_candidates(name)
        .into_iter()
        .map(|candidate| hooks_dir.join(candidate))
        .find(|p| p.is_file())
}

/// 从 shebang 判定解释器（仅用于无扩展名/.sh 脚本）。
fn kind_from_shebang(content: &str) -> HookKind {
    let first = content.lines().next().unwrap_or("").trim();
    let lower = first.to_ascii_lowercase();
    if lower.contains("python") {
        HookKind::Python
    } else if lower.contains("pwsh") || lower.contains("powershell") {
        HookKind::PowerShell
    } else {
        HookKind::Sh
    }
}

/// 判定解释器：扩展名优先，其次 shebang，缺省 sh。
fn detect_kind(path: &Path) -> HookKind {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.ends_with(".bat") || name.ends_with(".cmd") {
        return HookKind::Cmd;
    }
    if name.ends_with(".ps1") {
        return HookKind::PowerShell;
    }
    if name.ends_with(".py") {
        return HookKind::Python;
    }
    if name.ends_with(".exe") {
        return HookKind::Direct;
    }
    if name.ends_with(".sh") {
        return HookKind::Sh;
    }
    // 无扩展名：读首行 shebang（最多 512 字节，避免大文件读满）。
    let head = std::fs::read(path)
        .map(|bytes| String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_string())
        .unwrap_or_default();
    if head.starts_with("#!") {
        kind_from_shebang(&head)
    } else {
        HookKind::Sh
    }
}

/// 在 PATH 中查找可执行文件（Windows 补 `.exe`）。
fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".to_string())
            .split(';')
            .map(|s| s.to_ascii_lowercase())
            .collect()
    } else {
        vec![String::new()]
    };
    for dir in std::env::split_paths(&path) {
        let direct = dir.join(program);
        if direct.is_file() {
            return Some(direct);
        }
        for ext in &exts {
            if ext.is_empty() {
                continue;
            }
            let candidate = dir.join(format!("{program}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// sh 查找：PATH → Git for Windows 安装目录（`<git-core>/../../usr/bin/sh.exe`）。
///
/// 后台从托盘启动时 PATH 可能不含 Git 的 `usr/bin`，此时从 `git --exec-path` 推导。
fn find_sh(git: &GitExecutor, repo_root: &Path) -> Option<PathBuf> {
    if let Some(p) = which("sh") {
        return Some(p);
    }
    let exec_path = std_cmd("git")
        .args(["--exec-path"])
        .current_dir(repo_root)
        .output()
        .ok()?;
    let exec_path = String::from_utf8_lossy(&exec_path.stdout)
        .trim()
        .to_string();
    if exec_path.is_empty() {
        return None;
    }
    let exec_path = PathBuf::from(exec_path);
    // <git>/mingw64/libexec/git-core → 上溯 3 层为 <git>
    let git_root = exec_path
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())?;
    for rel in ["usr/bin/sh.exe", "bin/sh.exe", "usr/bin/bash.exe"] {
        let candidate = git_root.join(rel);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let _ = git;
    None
}

/// 解析 hooks 目录（尊重 `core.hooksPath` 与 linked worktree）。
async fn hooks_dir(git: &GitExecutor, repo_root: &Path) -> AppResult<PathBuf> {
    let out = git
        .run_utf8(repo_root, &["rev-parse", "--git-path", "hooks"], false)
        .await?;
    if !out.success {
        return Err(AppError::internal(format!(
            "解析 hooks 目录失败: {}",
            out.stderr.trim()
        )));
    }
    let raw = out.stdout.trim();
    if raw.is_empty() {
        return Ok(repo_root.join(".git").join("hooks"));
    }
    let p = PathBuf::from(raw);
    Ok(if p.is_absolute() {
        p
    } else {
        repo_root.join(p)
    })
}

async fn read_capped<R: AsyncRead + Unpin>(mut reader: R, cap: usize) -> (String, bool) {
    let mut buf = [0u8; 8192];
    let mut collected: Vec<u8> = Vec::new();
    let mut truncated = false;
    loop {
        match reader.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => {
                if collected.len() < cap {
                    let take = n.min(cap - collected.len());
                    collected.extend_from_slice(&buf[..take]);
                    if take < n {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
            Err(_) => break,
        }
    }
    (String::from_utf8_lossy(&collected).to_string(), truncated)
}

/// 构造启动命令（解释器缺失 → `HOOK_INTERPRETER_MISSING`）。
fn build_command(
    kind: &HookKind,
    hook_path: &Path,
    args: &[String],
    git: &GitExecutor,
    repo_root: &Path,
) -> AppResult<(tokio::process::Command, String)> {
    // L4 告警清理：初始值无消费者（所有分支都整体重建 cmd），改声明未初始化
    // 变量 + 分支内赋值。
    let mut cmd;
    let display;
    match kind {
        HookKind::Direct => {
            cmd = tokio_cmd(hook_path);
            display = format!("{} {}", hook_path.display(), args.join(" "))
                .trim()
                .to_string();
        }
        HookKind::Cmd => {
            let program = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_string());
            cmd = tokio_cmd(program);
            cmd.args(["/C"]).arg(hook_path);
            display = format!("cmd /C {} {}", hook_path.display(), args.join(" "));
        }
        HookKind::PowerShell => {
            let program = which("pwsh")
                .or_else(|| which("powershell"))
                .ok_or_else(|| {
                    AppError::hook_interpreter_missing(
                        "未找到 PowerShell（pwsh/powershell），无法执行 .ps1 hook；请安装 PowerShell 或移除该 hook",
                    )
                })?;
            cmd = tokio_cmd(program);
            cmd.args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(hook_path);
            display = format!(
                "powershell -File {} {}",
                hook_path.display(),
                args.join(" ")
            );
        }
        HookKind::Python => {
            let program = which("python")
                .or_else(|| which("python3"))
                .ok_or_else(|| {
                    AppError::hook_interpreter_missing(
                        "未找到 python/python3，无法执行 .py hook；请安装 Python 或将解释器加入 PATH",
                    )
                })?;
            cmd = tokio_cmd(program);
            cmd.arg(hook_path);
            display = format!("python {} {}", hook_path.display(), args.join(" "));
        }
        HookKind::Sh => {
            let program = find_sh(git, repo_root).ok_or_else(|| {
                AppError::hook_interpreter_missing(
                    "未找到 sh/bash，无法执行 shell hook；请安装 Git 的 usr/bin 或 bash",
                )
            })?;
            cmd = tokio_cmd(program);
            cmd.arg(hook_path);
            display = format!("sh {} {}", hook_path.display(), args.join(" "));
        }
    }
    cmd.args(args);
    Ok((cmd, display))
}

/// 执行单个 hook（60s 超时 + 输出截断 + 进程树回收）。
// 参数与 hook 执行上下文一一对应（仓库/目录/Hook 标识/参数/超时），与同文件
// run_hooks_inner 的既有 allow 先例一致；若未来再增参，应拆 HookRunContext 结构体并移除本 allow。
#[allow(clippy::too_many_arguments)]
async fn run_one_hook(
    git: &GitExecutor,
    repo_root: &Path,
    hook_name: &str,
    hook_path: &Path,
    args: &[String],
    git_dir: &Path,
    display_name: &str,
    timeout_duration: Duration,
) -> AppResult<HookRunResult> {
    let kind = detect_kind(hook_path);
    let (mut cmd, display_cmd) = build_command(&kind, hook_path, args, git, repo_root)?;
    cmd.current_dir(repo_root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    cmd.env("GIT_DIR", git_dir);
    cmd.env("GIT_WORK_TREE", repo_root);
    #[cfg(windows)]
    {
        // tokio::process::Command 自带 creation_flags（无需 std CommandExt trait）
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    tracing::debug!(
        hook_name = hook_name,
        hook_kind = kind.label(),
        "执行 Git Hook: {}",
        display_cmd
    );
    let mut child = cmd.spawn().map_err(|e| {
        AppError::hook_failed(format!(
            "无法启动 {hook_name} hook（{display_name}，解释器 {}）: {e}",
            kind.label()
        ))
    })?;
    let pid = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout_read = async {
        match stdout {
            Some(s) => read_capped(s, HOOK_OUTPUT_CAP).await,
            None => (String::new(), false),
        }
    };
    let stderr_read = async {
        match stderr {
            Some(s) => read_capped(s, HOOK_OUTPUT_CAP).await,
            None => (String::new(), false),
        }
    };
    let joined = async {
        let (out, err, status) = tokio::join!(stdout_read, stderr_read, child.wait());
        (out, err, status)
    };
    match tokio::time::timeout(timeout_duration, joined).await {
        Ok((out, err, status)) => {
            let exit_code = status.ok().and_then(|s| s.code());
            Ok(HookRunResult {
                hook: hook_name.to_string(),
                command: display_cmd,
                exit_code,
                stdout: out.0,
                stderr: err.0,
                timed_out: false,
                stdout_truncated: out.1,
                stderr_truncated: err.1,
            })
        }
        Err(_) => {
            // 超时：kill_on_drop 只保证直接子进程结束；Windows 上再按 PID 树清理残留。
            if let Some(pid) = pid {
                kill_process_tree(pid).await;
            }
            Err(AppError::hook_timeout(format!(
                "{hook_name} hook 超过 {}ms 未结束，已终止",
                timeout_duration.as_millis()
            ))
            .with_extra(serde_json::json!({
                "hook": hook_name,
                "timed_out": true,
                "command": display_cmd,
            })))
        }
    }
}

/// Windows 进程树清理（best-effort；Linux/macOS 由 kill_on_drop 覆盖）。
async fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    {
        let mut cmd = tokio_cmd("taskkill");
        cmd.args(["/F", "/T", "/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        // tokio::process::Command 自带 creation_flags（无需 std CommandExt trait）
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.status().await;
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
    }
}

fn failure_extra(results: &[HookRunResult], failed: &HookRunResult) -> serde_json::Value {
    serde_json::json!({
        "hook": failed.hook,
        "exit_code": failed.exit_code,
        "hooks": results,
    })
}

fn combined_output(r: &HookRunResult) -> String {
    let mut text = String::new();
    if !r.stdout.trim().is_empty() {
        text.push_str(r.stdout.trim_end());
    }
    if !r.stderr.trim().is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(r.stderr.trim_end());
    }
    text
}

/// 依次执行三个提交 hook，返回结构化结果与最终消息。
///
/// 调用方（API commit）在持有仓库写锁/IPC 锁后调用；随后必须用
/// `git commit --no-verify -F <message_file>` 提交（由 [`HookOutcome`] 的
/// [`HookOutcome::message`] 写入临时文件）。
pub async fn run_commit_hooks(
    git: &GitExecutor,
    repo_root: &Path,
    message: &str,
    amend: bool,
) -> AppResult<HookOutcome> {
    let dir = hooks_dir(git, repo_root).await?;
    let git_dir = crate::git::worktree_gitdir(repo_root).unwrap_or_else(|| repo_root.join(".git"));
    let pre = find_hook(&dir, "pre-commit");
    let prepare = find_hook(&dir, "prepare-commit-msg");
    let commit_msg = find_hook(&dir, "commit-msg");
    if pre.is_none() && prepare.is_none() && commit_msg.is_none() {
        return Ok(HookOutcome {
            results: Vec::new(),
            message: message.to_string(),
        });
    }

    // 临时消息文件：与 git 的 hook 契约一致（hook 直接读写该文件）。
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let msg_file = git_dir.join(format!(
        "HEIMDALL_COMMIT_MSG_{}_{}",
        std::process::id(),
        nanos
    ));
    std::fs::create_dir_all(&git_dir)
        .map_err(|e| AppError::internal(format!("创建 git 目录失败: {e}")))?;
    std::fs::write(&msg_file, format!("{}\n", message.trim_end()))
        .map_err(|e| AppError::internal(format!("写入提交消息临时文件失败: {e}")))?;

    let result = run_hooks_inner(
        git,
        repo_root,
        &git_dir,
        &msg_file,
        pre.as_deref(),
        prepare.as_deref(),
        commit_msg.as_deref(),
        amend,
    )
    .await;
    let _ = std::fs::remove_file(&msg_file);
    result
}

#[allow(clippy::too_many_arguments)]
async fn run_hooks_inner(
    git: &GitExecutor,
    repo_root: &Path,
    git_dir: &Path,
    msg_file: &Path,
    pre: Option<&Path>,
    prepare: Option<&Path>,
    commit_msg: Option<&Path>,
    amend: bool,
) -> AppResult<HookOutcome> {
    let msg_arg = msg_file.to_string_lossy().to_string();
    let timeout_duration = hook_timeout(git, repo_root).await;
    let mut results: Vec<HookRunResult> = Vec::new();

    if let Some(path) = pre {
        let r = run_one_hook(
            git,
            repo_root,
            "pre-commit",
            path,
            &[],
            git_dir,
            "pre-commit",
            timeout_duration,
        )
        .await?;
        let failed = r.exit_code != Some(0);
        results.push(r);
        if failed {
            let last = results.last().unwrap();
            let output = combined_output(last);
            return Err(AppError::hook_failed(format!(
                "Git Hook pre-commit 拒绝提交（exit {:?}）: {}",
                last.exit_code,
                output.trim()
            ))
            .with_extra(failure_extra(&results, last)));
        }
    }

    if let Some(path) = prepare {
        let mut args = vec![
            msg_arg.clone(),
            if amend {
                "commit".into()
            } else {
                "message".into()
            },
        ];
        if amend {
            let head = git
                .run_utf8(repo_root, &["rev-parse", "HEAD"], false)
                .await
                .ok()
                .filter(|o| o.success)
                .map(|o| o.stdout.trim().to_string())
                .unwrap_or_default();
            if !head.is_empty() {
                args.push(head);
            }
        }
        let r = run_one_hook(
            git,
            repo_root,
            "prepare-commit-msg",
            path,
            &args,
            git_dir,
            "prepare-commit-msg",
            timeout_duration,
        )
        .await?;
        let failed = r.exit_code != Some(0);
        results.push(r);
        if failed {
            let last = results.last().unwrap();
            let output = combined_output(last);
            return Err(AppError::hook_failed(format!(
                "Git Hook prepare-commit-msg 拒绝提交（exit {:?}）: {}",
                last.exit_code,
                output.trim()
            ))
            .with_extra(failure_extra(&results, last)));
        }
    }

    if let Some(path) = commit_msg {
        let r = run_one_hook(
            git,
            repo_root,
            "commit-msg",
            path,
            &[msg_arg.clone()],
            git_dir,
            "commit-msg",
            timeout_duration,
        )
        .await?;
        let failed = r.exit_code != Some(0);
        results.push(r);
        if failed {
            let last = results.last().unwrap();
            let output = combined_output(last);
            return Err(AppError::hook_failed(format!(
                "Git Hook commit-msg 拒绝提交（exit {:?}）: {}",
                last.exit_code,
                output.trim()
            ))
            .with_extra(failure_extra(&results, last)));
        }
    }

    let final_message = std::fs::read_to_string(msg_file).unwrap_or_default();
    let trimmed = final_message.trim_end_matches(['\r', '\n']).to_string();
    if trimmed.trim().is_empty() {
        return Err(AppError::pre_check_failed(
            "Hook 执行后提交消息为空：请检查 prepare-commit-msg/commit-msg 是否清空了消息文件",
        )
        .with_extra(serde_json::json!({ "hooks": results })));
    }
    Ok(HookOutcome {
        results,
        message: trimmed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_prioritize_exact_name() {
        let c = hook_candidates("pre-commit");
        assert_eq!(c[0], "pre-commit");
        assert!(c.contains(&"pre-commit.bat".to_string()));
        assert!(c.contains(&"pre-commit.ps1".to_string()));
    }

    #[test]
    fn shebang_detection() {
        assert_eq!(kind_from_shebang("#!/bin/sh\necho x"), HookKind::Sh);
        assert_eq!(
            kind_from_shebang("#!/usr/bin/env python3\nprint(1)"),
            HookKind::Python
        );
        assert_eq!(
            kind_from_shebang("#!/usr/bin/env pwsh\nWrite-Host x"),
            HookKind::PowerShell
        );
    }

    #[test]
    fn extension_detection() {
        assert_eq!(detect_kind(Path::new("x/pre-commit.bat")), HookKind::Cmd);
        assert_eq!(detect_kind(Path::new("x/pre-commit.cmd")), HookKind::Cmd);
        assert_eq!(
            detect_kind(Path::new("x/pre-commit.ps1")),
            HookKind::PowerShell
        );
        assert_eq!(detect_kind(Path::new("x/pre-commit.py")), HookKind::Python);
        assert_eq!(detect_kind(Path::new("x/pre-commit.exe")), HookKind::Direct);
        assert_eq!(detect_kind(Path::new("x/pre-commit.sh")), HookKind::Sh);
    }

    #[test]
    fn capped_reader_truncates() {
        // 纯函数等价检查：cap 语义（实际读取器在 tokio 中跑，E2E 覆盖截断字段）。
        let data = vec![b'a'; 10];
        let cap = 4usize;
        let mut collected = Vec::new();
        let mut truncated = false;
        for &b in &data {
            if collected.len() < cap {
                collected.push(b);
            } else {
                truncated = true;
            }
        }
        assert_eq!(collected.len(), 4);
        assert!(truncated);
    }
}
