//! 阶段 0 基础设施 / 阶段 1 平台持久化 专项修复集成测试。
//!
//! 覆盖（审计 `03-阶段0基础设施` / `04-阶段1平台核心` / `05-阶段2VCS平台`）：
//! 1. **R7 配置目录全量派生**：`HeimdallDirs` 的每个状态路径都在 `<config_dir>` 下，
//!    且 `AppConfig::config_dir()` 是唯一派生源（不再有第二套 `~/.heimdall`）。
//! 2. **输出上限截断**：`read_capped` 超限只保留 cap 字节、标记 truncated、并继续
//!    排空管道（不因停止读取造成子进程死锁）。
//! 3. **进程树超时回收**：git 网络操作会派生孙进程；超时后孙进程必须被级联终止
//!    （Windows：`taskkill /T`；Unix：`kill -KILL -pgid`）。
//!
//! 与 `git_cmd_framework_integration.rs` 相同，本仓库 backend 是 bin-only crate，
//! 因此通过 `#[path]` 引入 src 源文件作为模块（不依赖 lib target）。
//!
//! 测试约束（docs/testing-guidelines.md）：
//! - 所有子进程 `CREATE_NO_WINDOW`（复用 `process::executor::CREATE_NO_WINDOW` 单一常量）；
//! - 不触发认证弹窗（不克隆远端，只用本地命令）；
//! - 不残留进程（进程树测试在断言前显式清理）。

// 与 git_cmd_framework_integration.rs 相同的模块引入方式。
#[path = "../src/error.rs"]
mod error;
#[path = "../src/process/mod.rs"]
mod process;
#[path = "../src/config/mod.rs"]
mod config;

// ---------------------------------------------------------------------------
// 1. R7：配置/状态目录全量派生
// ---------------------------------------------------------------------------

#[test]
fn all_state_paths_derive_from_single_config_dir() {
    // 纯函数（不读进程环境变量，可与其它测试并行）：以 config.toml 父目录为唯一根。
    let base = std::env::temp_dir().join("heimdall-infra-fix-state-root");
    let dirs = config::HeimdallDirs::from_config_file(&base.join("config.toml"));

    assert_eq!(dirs.base(), base.as_path(), "状态根必须是 config.toml 的父目录");

    // 审计 R7 点名的 5 类硬编码路径 + 既有 projects.json：全部必须落在 base 下。
    let paths = [
        ("config.toml", dirs.config_file()),
        ("projects.json", dirs.projects_file()),
        ("ui-config.json", dirs.ui_config_file()),
        ("view-states/", dirs.view_states_dir()),
        ("diff-cache/", dirs.diff_cache_dir()),
        ("locks/", dirs.locks_dir()),
        ("logs/", dirs.logs_dir()),
        ("credentials.json", dirs.credentials_file()),
    ];
    for (name, path) in &paths {
        assert!(
            path.starts_with(&base),
            "{name} 必须派生到 {} 下，实际 {}",
            base.display(),
            path.display()
        );
    }

    // 具体值（防止「都在 base 下但目录名写错」的弱断言）
    assert_eq!(dirs.ui_config_file(), base.join("ui-config.json"));
    assert_eq!(dirs.view_states_dir(), base.join("view-states"));
    assert_eq!(dirs.diff_cache_dir(), base.join("diff-cache"));
    assert_eq!(dirs.locks_dir(), base.join("locks"));
    assert_eq!(dirs.logs_dir(), base.join("logs"));
}

#[test]
fn app_config_dir_is_the_single_derivation_source() {
    // 生产入口 `AppConfig::dirs()` 必须与 `config_dir()` 同源（不再各自拼 ~/.heimdall）。
    let dirs = config::AppConfig::dirs();
    assert_eq!(dirs.base(), config::AppConfig::config_dir());
    // 便捷入口全部等价于 dirs() 的对应项
    assert_eq!(config::AppConfig::log_dir(), dirs.logs_dir());
    assert_eq!(config::AppConfig::locks_dir(), dirs.locks_dir());
    assert_eq!(config::AppConfig::diff_cache_dir(), dirs.diff_cache_dir());
    assert_eq!(config::AppConfig::view_states_dir(), dirs.view_states_dir());
    assert_eq!(config::AppConfig::ui_config_path(), dirs.ui_config_file());
    assert_eq!(config::AppConfig::projects_path(), dirs.projects_file());
}

// ---------------------------------------------------------------------------
// 2. 输出上限截断（审计 03 §4）
// ---------------------------------------------------------------------------

/// 超限：只保留 cap 字节 + truncated=true + 剩余字节被读走（管道不会堵）。
#[tokio::test]
async fn read_capped_truncates_to_cap_and_drains_pipe() {
    use process::executor::read_capped;
    // 200 字节 >> cap=16；duplex 缓冲 64 字节，若 read_capped 在 cap 后停止读取，
    // writer 会阻塞 → 本测试会超时失败（这正是防死锁分支的鉴别力）。
    let (mut writer, mut reader) = tokio::io::duplex(64);
    let payload = vec![b'x'; 200];
    let writer_task = tokio::spawn(async move {
        use tokio::io::AsyncWriteExt;
        let _ = writer.write_all(&payload).await;
        // writer drop → EOF
    });

    let mut out = Vec::new();
    let truncated = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        read_capped(&mut reader, 16, &mut out),
    )
    .await
    .expect("read_capped 不应因管道背压挂住");

    writer_task.await.expect("writer task");
    assert!(truncated, "超限必须标记 truncated");
    assert_eq!(out.len(), 16, "只保留 cap 字节，实际 {}", out.len());
}

/// 未超限：内容完整，不标记截断。
#[tokio::test]
async fn read_capped_keeps_output_under_cap() {
    use process::executor::read_capped;
    let (mut writer, mut reader) = tokio::io::duplex(64);
    let writer_task = tokio::spawn(async move {
        use tokio::io::AsyncWriteExt;
        let _ = writer.write_all(b"git version 2.0").await;
    });
    let mut out = Vec::new();
    let truncated = read_capped(&mut reader, 4096, &mut out).await;
    writer_task.await.expect("writer task");
    assert!(!truncated);
    assert_eq!(out, b"git version 2.0");
}

/// ProcessExecutor 真实子进程：小输出不截断（端到端接线，而不只是纯函数）。
#[tokio::test]
async fn process_executor_marks_small_output_untruncated() {
    use process::executor::{ProcessConfig, ProcessExecutor};
    let tmp = std::env::temp_dir();
    let config = ProcessConfig {
        working_dir: &tmp,
        args: &["git", "--version"],
        stdin_data: None,
        timeout: std::time::Duration::from_secs(10),
        envs: &[],
        env_removes: &[],
        sensitive_args: &[],
    };
    let out = ProcessExecutor::new().execute(&config).await.expect("git --version");
    assert!(out.success);
    assert!(!out.stdout_truncated, "小输出不得标记截断");
    assert!(!out.stderr_truncated);
    assert!(String::from_utf8_lossy(&out.stdout).contains("git version"));
}

// ---------------------------------------------------------------------------
// 3. 进程树超时回收（审计 03 §3）
// ---------------------------------------------------------------------------

/// Windows：超时后孙进程（cmd → sentinel.exe）必须被 `taskkill /T` 级联终止。
///
/// 鉴别力：只 kill 直接子进程（旧实现）时 sentinel.exe 仍在 `tasklist` 中 → 断言失败。
#[cfg(target_os = "windows")]
#[tokio::test]
async fn process_tree_timeout_kills_grandchild_on_windows() {
    use process::executor::{ProcessConfig, ProcessExecutor};

    // 用 ping.exe 的副本做哨兵：镜像名唯一，便于 tasklist 精确判定，且不会误杀其它进程。
    let sentinel_name = format!("heimdall-tree-probe-{}.exe", std::process::id());
    let probe_dir = tempfile::tempdir().expect("创建探针目录");
    let probe_path = probe_dir.path().join(&sentinel_name);
    let system_ping = std::path::Path::new("C:\\Windows\\System32\\PING.EXE");
    std::fs::copy(system_ping, &probe_path).expect("复制 ping.exe 作为哨兵");

    // cmd /C <sentinel> -n 60 127.0.0.1：cmd 是直接子进程，sentinel 是孙进程。
    let probe_arg = probe_path.to_string_lossy().to_string();
    let config = ProcessConfig {
        working_dir: probe_dir.path(),
        args: &["cmd", "/C", &probe_arg, "-n", "60", "127.0.0.1"],
        stdin_data: None,
        timeout: std::time::Duration::from_millis(600),
        envs: &[],
        env_removes: &[],
        sensitive_args: &[],
    };
    let result = ProcessExecutor::new().execute(&config).await;
    assert!(result.is_err(), "长跑命令应在 600ms 超时");

    // 轮询 ≤5s 等待 taskkill 生效（taskkill 本身是异步子进程）。
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let mut cmd = std::process::Command::new("tasklist");
        cmd.args(["/FI", &format!("IMAGENAME eq {sentinel_name}"), "/NH"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        {
            use std::os::windows::process::CommandExt;
            // 复用 process::executor 的唯一常量（不新增副本）
            use process::executor::CREATE_NO_WINDOW;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let output = cmd.output().expect("tasklist");
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        if !stdout.contains(&sentinel_name) {
            return; // 孙进程已消失
        }
        if std::time::Instant::now() > deadline {
            // 兜底清理，避免测试留下 60s 的 ping 进程，然后判失败
            let mut kill = std::process::Command::new("taskkill");
            kill.args(["/T", "/F", "/IM", &sentinel_name])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            {
                use std::os::windows::process::CommandExt;
                use process::executor::CREATE_NO_WINDOW;
                kill.creation_flags(CREATE_NO_WINDOW);
            }
            let _ = kill.status();
            panic!(
                "超时后孙进程仍在运行（进程树未被级联终止）: {}",
                stdout.trim()
            );
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
}

/// Unix：超时后进程组内的孙进程必须被 `kill -KILL -pgid` 终止。
#[cfg(unix)]
#[tokio::test]
async fn process_tree_timeout_kills_grandchild_on_unix() {
    use process::executor::{ProcessConfig, ProcessExecutor};

    // 唯一时长（61s）便于 pgrep 精确匹配，避免误判系统里其它 sleep。
    let config = ProcessConfig {
        working_dir: &std::env::temp_dir(),
        args: &["sh", "-c", "sleep 61; echo done"],
        stdin_data: None,
        timeout: std::time::Duration::from_millis(500),
        envs: &[],
        env_removes: &[],
        sensitive_args: &[],
    };
    let result = ProcessExecutor::new().execute(&config).await;
    assert!(result.is_err(), "sleep 61 应在 500ms 超时");
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    // 鉴别力：旧实现只 kill sh（直接子进程），sleep 61 仍在进程组里存活 → 断言失败。
    // cfg(not(target_os = "windows")): pgrep 仅在 Unix 使用，无控制台窗口概念
    if let Ok(out) = std::process::Command::new("pgrep")
        .args(["-f", "sleep 61"])
        .output()
    {
        assert!(
            out.stdout.is_empty(),
            "超时后进程组内 sleep 61 应被终止，实际残留: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
}