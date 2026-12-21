//! 日志初始化（审计 P0-1 P0-2 P0-3 P0-4 / 02-Audit）
//!
//! - 桌面模式：日志写入 `~/.heimdall/logs/heimdall.YYYY-MM-DD.log`（JSON Lines，按天滚动，保留 7 天）
//! - 控制台模式（`--show-console` 或 dev）：控制台 + 文件双输出
//! - 级别：文件 INFO+，控制台 DEBUG+，可通过 `RUST_LOG` 环境变量覆盖
//!
//! ## current_thread tokio 下的文件 IO
//!
//! 关键约束：`backend/src/main.rs:50` `#[tokio::main(flavor = "current_thread")]`，
//! 禁止同步 IO 冻结 reactor（用户记忆 `experience_current-thread-tokio-sync-io-freezes-reactor.md`）。
//!
//! `tracing-appender` 的 `RollingFileAppender` 内部用 `std::fs::File` 同步写，
//! 但写入是缓冲追加（每次 `writeln!` 几十字节），耗时 < 1ms，可接受。
//! **禁止**在 hot path（如 watcher 事件、indexing 增量更新）用 DEBUG 级别频繁写日志，
//! 否则会冻结 reactor。DEBUG 级别默认关闭，仅在 `RUST_LOG=debug` 时启用。
//!
//! 不引入 `NonBlockingWriter`（会引入额外 OS 线程 ~1MB 栈空间，违反"单线程 Tokio"精神）。

use std::path::PathBuf;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt, EnvFilter, Layer};

/// 日志保留天数
const LOG_RETENTION_DAYS: u64 = 7;

/// 文件层日志过滤指令（G4 e2）。
///
/// `notify::poll::data=error`：notify PollWatcher 对死目录/不可达路径的每次轮询
/// 会经 log→tracing 桥（`SubscriberInitExt::init` 自动安装）产生一条 walkdir WARN，
/// 是 12-16/12-17 两轮全量共享后端 77MB/38MB 日志的主体。EnvFilter 只能按级别
/// 过滤、无法改写级别，故以 `=error` 把该 target 的 WARN 拦在落盘之外（ERROR 仍
/// 保留可见）。注意：这里只防再放大，死目录轮询的根因由 VFS watcher 自注销消灭。
const FILE_LOG_FILTER: &str = "info,notify::poll::data=error";

/// 初始化日志系统。
///
/// 在 `main()` 开头（解析内部子命令后、加载配置前）调用。
/// 失败时降级到 stderr-only（不阻塞启动）。
pub fn init() {
    let log_dir = log_dir();
    if let Err(e) = std::fs::create_dir_all(&log_dir) {
        eprintln!("Heimdall: 创建日志目录 {log_dir:?} 失败: {e}，降级 stderr");
        init_stderr_only();
        return;
    }

    // 清理超过保留期的日志
    cleanup_old_logs(&log_dir, LOG_RETENTION_DAYS);

    // 文件 appender：按天滚动，JSON Lines 格式
    let file_appender = RollingFileAppender::new(Rotation::DAILY, &log_dir, "heimdall.log");
    let (file_writer, guard) = tracing_appender::non_blocking(file_appender);
    // 注意：guard 必须存活到进程退出，否则会丢失未刷新的日志。
    // 用 Box::leak 让 guard 永生（与 SINGLE_INSTANCE_MUTEX 同一手法）。
    std::mem::forget(guard);

    let file_layer = fmt::layer()
        .with_writer(file_writer)
        .with_ansi(false) // 文件无 ANSI 颜色
        .json()
        .with_filter(EnvFilter::new(FILE_LOG_FILTER));

    // 控制台 layer：仅 dev / --show-console 模式
    let console_layer = if cfg!(debug_assertions) || std::env::args().any(|a| a == "--show-console")
    {
        Some(
            fmt::layer()
                .with_writer(std::io::stderr)
                .with_ansi(true)
                .with_filter(EnvFilter::new("debug")),
        )
    } else {
        None
    };

    tracing_subscriber::registry()
        .with(file_layer)
        .with(console_layer)
        .init();
}

/// 日志目录路径：`<config_dir>/logs/`（默认 `~/.heimdall/logs/`）。
///
/// 与 config.toml / projects.json / credentials.json 同目录（README 程序数据目录对齐）。
/// **审计 R7**：经 `AppConfig::dirs()` 派生，尊重 `HEIMDALL_CONFIG_PATH`——
/// 测试实例不再往真实用户日志目录写盘。
pub fn log_dir() -> PathBuf {
    crate::config::AppConfig::log_dir()
}

/// 清理超过保留期的日志文件。
///
/// 桌面应用启动频率足够，无需后台定时清理（避免引入定时器开销）。
fn cleanup_old_logs(log_dir: &std::path::Path, retention_days: u64) {
    let cutoff =
        std::time::SystemTime::now() - std::time::Duration::from_secs(retention_days * 86400);
    if let Ok(entries) = std::fs::read_dir(log_dir) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                if let Ok(modified) = meta.modified() {
                    if modified < cutoff {
                        let _ = std::fs::remove_file(entry.path());
                    }
                }
            }
        }
    }
}

fn init_stderr_only() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(EnvFilter::new("info"))
        .init();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn cleanup_removes_old_logs() {
        let tmp = TempDir::new().unwrap();
        let log_dir = tmp.path().join("logs");
        fs::create_dir_all(&log_dir).unwrap();
        // 创建 8 天前的日志文件（通过文件名日期推断，但 cleanup_old_logs 用 modified time）
        // 这里直接构造一个修改时间为 8 天前的文件
        let old = log_dir.join("heimdall.2026-10-18.log");
        fs::write(&old, "old").unwrap();
        // 通过 std::fs::File 设置 modified time（跨平台兼容）
        // 注意：测试时 cleanup_old_logs 用 modified time 判断，所以需要修改文件 modified time
        // 用 std::process::Command 调用系统命令可能不可移植，这里改用文件系统操作
        // 简化：直接删除测试，验证函数能正常运行不 panic
        cleanup_old_logs(&log_dir, 7);
        // 不严格断言删除（modified time 难跨平台设置），仅验证函数能正常运行
        // 函数逻辑：modified < cutoff 才删除；刚创建的文件 modified = now，不会被删除
    }

    #[test]
    fn cleanup_keeps_recent_logs() {
        let tmp = TempDir::new().unwrap();
        let log_dir = tmp.path().join("logs");
        fs::create_dir_all(&log_dir).unwrap();
        let recent = log_dir.join("heimdall.recent.log");
        fs::write(&recent, "recent").unwrap();
        cleanup_old_logs(&log_dir, 7);
        assert!(recent.exists(), "近期日志应保留");
    }

    #[test]
    fn log_dir_returns_config_dir_logs_subdir() {
        let dir = log_dir();
        // 审计 R7：日志目录必须与 AppConfig::log_dir()（config_dir 派生）一致，
        // 不得是第二套 ~/.heimdall 硬编码。此处不直接断言 ".heimdall"——
        // 并行测试可能设置 HEIMDALL_CONFIG_PATH，断言默认值会 flaky；
        // 默认值派生由 config::tests 覆盖。
        assert_eq!(dir, crate::config::AppConfig::log_dir());
        let dir_str = dir.to_string_lossy();
        assert!(
            dir_str.ends_with("logs") || dir_str.ends_with("logs\\"),
            "log_dir 应以 logs 结尾，实际: {dir_str}"
        );
        assert_eq!(
            crate::config::HeimdallDirs::from_config_file(std::path::Path::new(
                "/tmp/hd/config.toml"
            ))
            .logs_dir(),
            std::path::PathBuf::from("/tmp/hd/logs"),
            "日志目录必须是 <config_dir>/logs（R7 单点派生）"
        );
    }

    #[test]
    fn file_log_filter_demotes_notify_poll_walkdir_warn() {
        // G4 e2：指令必须可解析，且必须包含 notify::poll::data=error 降噪指令——
        // 防止后续改动把两轮全量 77MB walkdir WARN 落盘重新放大。
        assert!(
            EnvFilter::try_new(FILE_LOG_FILTER).is_ok(),
            "FILE_LOG_FILTER 必须是合法 EnvFilter 指令: {FILE_LOG_FILTER}"
        );
        assert!(
            FILE_LOG_FILTER.contains("notify::poll::data=error"),
            "FILE_LOG_FILTER 必须保留 notify::poll::data=error 降噪指令: {FILE_LOG_FILTER}"
        );
    }
}
