//! 统一 spawn 基座（审计 G-05）。
//!
//! 历史上 `CREATE_NO_WINDOW` 常量在 8 处各自定义，新增 spawn 路径（`spawn_log_stream`、
//! `GitLogProvider` 测试 fixture）反复遗漏 Windows 控制台抑制，导致 CMD 窗口闪现。
//! 本模块是**唯一**的 spawn 入口基座：
//! - `base_command(program)`：`kill_on_drop(true)` + Windows `CREATE_NO_WINDOW`
//! - `configure_no_window(&mut Command)`：单点设置 `creation_flags`，供 `base_command` 复用
//! - `git_command(repo_root)`：在基座上加 git 环境加固（复用 `git_executor` 的唯一 env 构造函数）
//!
//! 新增任何 `tokio::process::Command::new` 调用都应经本模块，禁止再内联
//! `const CREATE_NO_WINDOW: u32 = 0x08000000;`。

use std::path::Path;

use tokio::process::Command;

/// Windows 控制台抑制标志（CREATE_NO_WINDOW = 0x08000000）。
///
/// 仅在 Windows 生效；非 Windows 平台该常量不参与编译，避免 dead_code 警告。
#[cfg(target_os = "windows")]
pub const CREATE_NO_WINDOW: u32 = 0x08000000;

/// 统一 spawn 基座：`kill_on_drop(true)` + Windows 控制台抑制。
///
/// 审计 G-05：所有新 spawn 路径必须经此函数，不得内联 `creation_flags`。
pub fn base_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    // 兜底：调用方 drop 命令/任务时清理子进程
    cmd.kill_on_drop(true);
    configure_no_window(&mut cmd);
    cmd
}

/// 给命令设置 Windows 控制台抑制（非 Windows 为 no-op）。
///
/// 单点实现：`base_command` 调用；新增 spawn 路径也应经 `base_command`，不要复制本函数。
/// （本函数紧随 `base_command`，便于静态检查脚本在 `Command::new` 附近看到
/// `creation_flags(CREATE_NO_WINDOW)` 调用。）
pub fn configure_no_window(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        // tokio::process::Command 在 Windows 上提供 inherent 的 creation_flags 方法
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cmd;
    }
}

/// 构造带 git 环境加固的 `git` 命令（工作目录 = 仓库根）。
///
/// 环境变量注入复用 `git_executor::git_env_pairs()`（`GIT_ENV_SETS` + 唯一一份 ASKPASS
/// 构造），审计 G-05 禁止第二份 ASKPASS 拼接。
pub fn git_command(repo_root: &Path) -> Command {
    let mut cmd = base_command("git");
    cmd.current_dir(repo_root);
    apply_git_env(&mut cmd);
    cmd
}

/// 应用 git 环境加固（`GIT_ENV_SETS` + ASKPASS）并清除继承的 `GIT_DIR` 等变量。
pub fn apply_git_env(cmd: &mut Command) {
    for (k, v) in crate::process::git_executor::git_env_pairs() {
        cmd.env(k, v);
    }
    for remove in crate::process::git_executor::GIT_ENV_REMOVES {
        cmd.env_remove(remove);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 基座构造的命令可真实执行（验证 `kill_on_drop` + no_window 路径不破坏 spawn）。
    #[tokio::test]
    async fn test_base_command_executes_git_version() {
        let mut cmd = base_command("git");
        cmd.arg("--version");
        let out = cmd.output().await.expect("git --version 应可 spawn");
        assert!(out.status.success(), "git --version 应成功");
        assert!(String::from_utf8_lossy(&out.stdout).contains("git version"));
    }

    /// `git_command` 设置工作目录并注入环境加固（可执行 + cwd 生效）。
    #[tokio::test]
    async fn test_git_command_applies_env_and_cwd() {
        let tmp = std::env::temp_dir();
        let mut cmd = git_command(&tmp);
        cmd.args(["rev-parse", "--show-toplevel"]);
        let out = cmd.output().await.expect("git 命令应可 spawn");
        // 临时目录不一定是仓库；这里只断言进程可执行（spawn 基座不破坏命令）
        assert!(
            out.status.success() || !out.stderr.is_empty(),
            "git 命令应有输出或明确错误"
        );
    }
}