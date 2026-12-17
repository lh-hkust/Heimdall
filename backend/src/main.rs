// Release builds use the Windows GUI subsystem (no console window).
// Debug builds keep the console so `cargo run` output is visible.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use rust_embed::RustEmbed;
use tower_http::cors::CorsLayer;
use tower_http::limit::RequestBodyLimitLayer;
// 审计 P1-3（02-Audit）：TraceLayer 提供 HTTP access log（method/uri/status/latency）
use tower_http::trace::TraceLayer;

mod api;
mod auth;
mod branch_cache;
mod brand;
mod config;
mod credential;
mod diff;
mod error;
mod fsutil;
mod git;
mod git_cmd_adapter;
mod git_commit_signature_loader;
mod git_log_diff_handler;
mod git_log_indexer;
mod git_log_parser;
mod git_log_provider;
mod git_ref_manager;
mod git_repo_adapter;
mod github_actions;
mod github_api;
mod github_vault;
mod gitignore_mgr;
mod gitlab_api;
mod gitlab_vault;
mod hooks;
mod indexing;
mod lifecycle;
mod locks;
mod log_index;
mod logging;
mod model;
mod process;
mod project;
mod revision;
mod signing;
mod state;
mod trainer;
mod trainer_api;
#[cfg(target_os = "windows")]
mod tray;
mod vcslog;
mod vfs;
use crate::config::AppConfig;
use crate::state::AppState;

/// Embedded frontend static assets (built by the Vue project).
#[derive(RustEmbed)]
#[folder = "../frontend/dist/"]
struct Assets;

/// CSRF token header 名（静态常量，安全协议的一部分，前后端一致，不可配置——
/// R3 审查问题 1：可配置化导致自定义值下前端硬编码 header 全部 403）。
/// 前端 frontend/src/api/client.js 硬编码 "X-Heimdall-CSRF" 与此对应。
pub(crate) const CSRF_TOKEN_HEADER: &str = config::DEFAULT_CSRF_TOKEN_HEADER;

/// R5 M8：未知 HTTP 方法也返回 JSON（Axum 默认 405 空 body，前端无法识别）。
async fn method_not_allowed_json() -> crate::error::AppError {
    crate::error::AppError::method_not_allowed("请求方法不被支持，请检查接口调用方式")
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    // ===== Lifecycle: init =====
    // Internal subcommands: Heimdall registers itself as GIT_SEQUENCE_EDITOR /
    // GIT_EDITOR for interactive rebase. git invokes the editor as a command
    // line; we point it at our own binary so the rebase message injection has
    // zero external runtime dependency (no python / sh / powershell).
    //
    //   heimdall _heimdall-seq-editor <todo-file> <source-todo-file>
    //     Copy <source-todo-file> onto <todo-file> (the path git passes as $1).
    //
    //   heimdall _heimdall-msg-editor <queue-file> <target-file>
    //     Pop the first NUL-terminated message from <queue-file> and write it
    //     to <target-file> (the COMMIT_EDITMSG path git passes as $1). Empty
    //     queue => leave the file untouched (keep the original subject).
    //
    //   heimdall _heimdall-askpass <prompt>
    //     GIT_ASKPASS callback: parse prompt string, read keychain via keyring
    //     crate, output credential to stdout (exit 0) or exit 1 if not found.
    //
    // 内部子命令是短命子进程，输出 stdout 给 git 消费，不能被日志污染；
    // 在解析内部子命令后才初始化日志（审计 P0-1 / 02-Audit）。
    if let Some(cmd) = parse_internal_subcommand() {
        run_internal_subcommand(cmd);
        return;
    }

    // --show-console: on Windows, allocate a console window for debugging.
    #[cfg(target_os = "windows")]
    if std::env::args().any(|a| a == "--show-console") {
        show_console_window();
    }

    // 审计 P0-1（02-Audit）：初始化日志系统
    // - 桌面模式：日志写入 ~/.heimdall/logs/heimdall.YYYY-MM-DD.log（JSON Lines，按天滚动，保留 7 天）
    // - 控制台模式（--show-console 或 dev）：控制台 + 文件双输出
    // - 失败时降级到 stderr-only（不阻塞启动）
    crate::logging::init();
    tracing::info!("Heimdall 启动中（version=0.3.0）");

    // 3.5.3 Modal Commit：首次启动设置同步（ModalCommitToggler 等价）。
    // 必须在 AppConfig::load() 前完成：读-改-写路径不应用 HEIMDALL_PORT 覆盖，
    // 避免把环境变量端口持久化进用户 config.toml。
    AppConfig::ensure_modal_commit_first_run_sync().await;

    // 加载全局配置（环境变量 > 配置文件 > 默认值）。
    // 配置文件不存在用默认值；解析失败/IO 错误降级默认值并记录错误。
    let (config, config_loaded_from_file) = AppConfig::load();
    if config_loaded_from_file {
        tracing::info!(
            path = %crate::config::AppConfig::config_file_path().display(),
            port = config.port,
            "配置加载完成"
        );
    } else {
        tracing::info!(port = config.port, "使用默认配置启动");
    }

    // P3-1: HEIMDALL_PORT 无效值不再静默当作未设置，而是 tracing::error + exit(1)。
    // AppConfig::load() 只在 HEIMDALL_PORT 有效时覆盖端口；这里严格校验无效值。
    let explicit_port = match std::env::var("HEIMDALL_PORT") {
        Ok(v) => match v.parse::<u16>() {
            Ok(p) => Some(p),
            Err(_) => {
                tracing::error!(
                    port_value = %v,
                    "HEIMDALL_PORT 无效（需为 0-65535 整数），退出"
                );
                std::process::exit(1);
            }
        },
        Err(_) => None,
    };

    // 测试模式标记（skip tray + skip browser auto-open）
    let is_test_mode = std::env::var("HEIMDALL_TEST")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let no_browser = std::env::args().any(|a| a == "--no-browser");

    // 生命周期钩子注册表（启动后事件 + shutdown 钩子）
    let hooks = std::sync::Arc::new(lifecycle::LifecycleHooks::new());
    // 注册最小 shutdown 钩子：验证端到端 shutdown 链路（P2-1）
    hooks.register_shutdown_hook(|| {
        eprintln!("Heimdall: shutdown 钩子执行（应用正在退出）");
    });

    // 构造 AppState（在注册 VFS shutdown 钩子前完成，以便钩子闭包捕获 VFS 句柄）
    let state = AppState::new_with_config(&config);
    // 注册 VFS shutdown 钩子：停止所有监听器并清空缓存（T0: 3.1.3）
    // best-effort：钩子内 panic 被 catch_unwind 隔离（不阻塞后续钩子）
    let vfs_for_shutdown = state.vfs.clone();
    hooks.register_shutdown_hook(move || {
        eprintln!("Heimdall: VFS shutdown 钩子执行（停止监听器并清空缓存）");
        vfs_for_shutdown.shutdown_all();
    });
    // N-7 修复（R3 P3）：取消 60s 定期刷新任务（避免进程退出/测试收尾时后台任务悬挂）
    let state_for_refresh_shutdown = state.clone();
    hooks.register_shutdown_hook(move || {
        eprintln!("Heimdall: 定期刷新任务 shutdown 钩子执行（abort 60s interval task）");
        state_for_refresh_shutdown.cancel_refresh_task();
    });

    // ===== Lifecycle: startup =====
    // P1-4 单例互斥（named mutex）：桌面模式下检测已有实例。若有，第二实例
    // 探测既有实例的端口（2652..2699）并通过浏览器打开其页面后静默退出，
    // 避免出现「多托盘图标 + 端口漂移 + 多浏览器标签页」堆积。测试模式
    // （HEIMDALL_TEST=1）跳过互斥检测，否则单元/集成测试的桌面模式 spawn
    // 会因 mutex 检测失败。对标 VS Code/微信/Telegram/Dropbox 单实例行为。
    #[cfg(target_os = "windows")]
    // R4：允许显式多实例（并行 worktree/桌面测试），避免单例 mutex 互相干扰。
    let allow_multi_instance = std::env::var("HEIMDALL_ALLOW_MULTI_INSTANCE")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    if !is_test_mode && !allow_multi_instance && !check_single_instance() {
        eprintln!("Heimdall: 已有实例运行，打开既有页面后退出");
        // 探测既有实例端口范围（递增探测窗口 2652..=2699）
        for port in 2652..=2699u16 {
            if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                if !no_browser {
                    open_browser(&format!("http://localhost:{port}"));
                }
                std::process::exit(0);
            }
        }
        // 未探测到既有实例端口（mutex 可能残留）——继续启动本实例
        eprintln!("Heimdall: mutex 检测到已有实例但端口探测失败，继续启动");
    }

    // The app binds to localhost only, accepts no external connections.
    // state 已在上方构造（VFS shutdown 钩子需要捕获 VFS 句柄）
    // 生命周期阶段：init → startup（AppState 构造完成进入 startup）
    state.set_phase(lifecycle::AppPhase::Startup);

    // CSRF header 名固定为静态常量（安全协议的一部分，前后端一致，不可配置——
    // R3 审查问题 1：可配置化导致自定义值下前端硬编码 header 全部 403）
    let cors = CorsLayer::new()
        .allow_origin([
            "http://localhost"
                .parse::<HeaderValue>()
                .expect("static localhost origin must be a valid HeaderValue"),
            "http://127.0.0.1"
                .parse::<HeaderValue>()
                .expect("static 127.0.0.1 origin must be a valid HeaderValue"),
        ])
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE])
        .allow_headers([axum::http::HeaderName::from_static(CSRF_TOKEN_HEADER)]);

    let app = Router::new()
        .route("/api/health", get(health_handler))
        .route("/api/about", get(about_handler))
        .nest(&config.api_prefix, api::router())
        .fallback(get(static_handler))
        // R5 M8：未知方法也必须返回 JSON（静态 fallback 只处理 GET）
        .method_not_allowed_fallback(method_not_allowed_json)
        // 审计 P1-3（02-Audit）：TraceLayer HTTP access log（INFO 级，记录 method/uri/status/latency）
        .layer(TraceLayer::new_for_http())
        .layer(cors)
        .layer(DefaultBodyLimit::max(config.max_body_size))
        .layer(RequestBodyLimitLayer::new(config.max_body_size))
        .with_state(state.clone());

    // Port resolution strategy (D2/D3):
    //   1. HEIMDALL_PORT env → explicit port (only controls port, does NOT
    //      affect tray/browser behavior). Conflict → exit(1).
    //   2. No env → config.port（来自 config.toml，默认 2652）。Conflict → fall back to random free port.
    //
    // Test mode (skip tray + skip browser auto-open) is marked by a separate
    // HEIMDALL_TEST=1 env var, NOT by HEIMDALL_PORT — users may set
    // HEIMDALL_PORT to pin a fixed port while still wanting the full desktop
    // experience (tray + browser auto-open). See docs/explanation/design-principles.md
    // D2/D3 for the rationale.
    //
    // 端口解析链（环境变量 > 配置文件 > 默认值）：
    // - AppConfig::load() 已合并 config.toml 的 port 字段与默认值 2652
    // - 这里 explicit_port 处理 HEIMDALL_PORT 环境变量（仅在其有效时覆盖）
    // - None 路径使用 config.port（来自 config.toml 或默认值）
    let (listener, resolved_port, fell_back) = match explicit_port {
        Some(port) => match bind_port(port, false).await {
            Ok(result) => result,
            Err(e) => {
                eprintln!("Heimdall: 绑定 localhost:{port} 失败: {e}");
                std::process::exit(1);
            }
        },
        None => match bind_port(config.port, true).await {
            Ok(result) => result,
            Err(e) => {
                eprintln!("Heimdall: 绑定默认端口 {} 失败: {e}", config.port);
                std::process::exit(1);
            }
        },
    };
    let addr = listener
        .local_addr()
        .expect("bound listener must have a local address");
    // Always use "localhost" (not the 127.0.0.1 that local_addr() returns)
    // when opening the browser: corporate HTTP proxies intercept 127.0.0.1
    // requests but bypass localhost. See experience_proxy_loopback.md.
    let browser_url = format!("http://localhost:{}", addr.port());
    if fell_back {
        eprintln!(
            "Heimdall: 端口 {} 被占用，已回退到端口 {}",
            config.port,
            addr.port()
        );
    }
    eprintln!("Heimdall listening on http://{addr} (browser: {browser_url})");

    // Start the system tray (Windows only, desktop mode only). The tray runs
    // on its own thread and communicates quit requests via a static AtomicBool
    // polled by the shutdown watcher below.
    #[cfg(target_os = "windows")]
    let _tray_handle = if !is_test_mode {
        Some(tray::start_tray(resolved_port))
    } else {
        None
    };

    // Best-effort: open the user's default browser (desktop mode only).
    // --no-browser suppresses the auto-open, used by the autostart Run-key
    // invocation so a boot-time start doesn't shove a browser tab in the
    // user's face (matches Dropbox/OneDrive/Telegram autostart behavior).
    if !is_test_mode && !no_browser {
        open_browser(&browser_url);
    }

    // 执行启动后事件（running 阶段开始前）
    hooks.run_post_startup_hooks();

    // ===== Lifecycle: running =====
    state.set_phase(lifecycle::AppPhase::Running);
    let server = axum::serve(listener, app);

    // ===== Lifecycle: shutdown =====
    // graceful shutdown 由 axum 内部等待当前请求完成，但 git 命令超时上限
    // 为 120s（git.rs COMPLEX_OP_TIMEOUT）。我们用 130s 兜底超时强退，
    // 防止极端情况下（如 git 命令 hang 死）graceful shutdown 永远等不到完成。
    //
    // shutdown 信号源：
    // - Windows 桌面模式：托盘退出信号（tray::is_quit_requested，200ms 轮询）
    // - 测试模式：直接 server.await（修复 MVP 测试模式无 shutdown 接入点——
    //   测试可通过外部进程终止触发退出，不再仅依赖 Ctrl+C）
    //
    // shutdown 钩子在 server 退出后按注册顺序执行。
    let hooks_for_shutdown = hooks.clone();
    let result = run_server_with_shutdown(server, is_test_mode, hooks_for_shutdown).await;

    // ===== Lifecycle: shutdown 完成 =====
    // server 已退出，生命周期进入 shutdown（N4 修复：Shutdown 阶段真实可观察）
    state.set_phase(lifecycle::AppPhase::Shutdown);

    if let Err(e) = result {
        eprintln!("Heimdall: 服务器运行失败: {e}");
        std::process::exit(1);
    }
}

/// /api/health 端点：返回 200 表示应用已启动并处于 running 阶段。
/// 响应 JSON：`{"status":"ok","phase":"running"}`（phase 为当前生命周期阶段）。
async fn health_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let phase = state.phase();
    (
        axum::http::StatusCode::OK,
        [(
            axum::http::header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        )],
        format!(r#"{{"status":"ok","phase":"{}"}}"#, phase.as_str()),
    )
}

/// /api/about 端点：返回应用标识信息（品牌信息单一来源）。
async fn about_handler() -> impl IntoResponse {
    (
        axum::http::StatusCode::OK,
        [(
            axum::http::header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        )],
        serde_json::to_string(&brand::APP_INFO).unwrap_or_else(|_| "{}".to_string()),
    )
}

/// 运行 axum server 并接入 shutdown 信号。
///
/// 平台分派：
/// - Windows 桌面模式（非测试）：轮询 tray::is_quit_requested() 触发 shutdown，130s 兜底超时
/// - 其余情况（测试模式 / 非 Windows）：直接 server.await
///
/// shutdown 钩子在 server 退出后按注册顺序执行。
async fn run_server_with_shutdown(
    server: axum::serve::Serve<Router, Router>,
    is_test_mode: bool,
    hooks: std::sync::Arc<lifecycle::LifecycleHooks>,
) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        if !is_test_mode {
            return run_windows_desktop_server(server, hooks).await;
        }
    }

    // 测试模式或非 Windows：直接 server.await（无托盘轮询）
    // 测试模式可通过外部进程终止触发退出（修复 MVP 测试模式无 shutdown 接入点）。
    // 非 Windows 平台目前无托盘，后续阶段可补充信号处理。
    run_plain_server(server, hooks).await
}

/// Windows 桌面模式：轮询托盘退出信号，130s 兜底超时强退。
#[cfg(target_os = "windows")]
async fn run_windows_desktop_server(
    server: axum::serve::Serve<Router, Router>,
    hooks: std::sync::Arc<lifecycle::LifecycleHooks>,
) -> std::io::Result<()> {
    let shutdown_tx = tokio::sync::oneshot::channel::<()>();
    let shutdown_rx = shutdown_tx.1;
    let _quit_watcher = tokio::spawn(async move {
        loop {
            if tray::is_quit_requested() {
                let _ = shutdown_tx.0.send(());
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
    });
    // R4 P0-1：超时只能约束“收到退出信号后的优雅退出”，绝不能包住整个 server 生命周期。
    // 修复前 `timeout(130s, serve_fut)` 会让桌面进程在启动 130s 后必退（用户看到连接被拒）。
    let grace_secs = std::env::var("HEIMDALL_SHUTDOWN_GRACE_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(130)
        .clamp(1, 3600);
    let hooks_for_timeout = hooks.clone();
    let serve_fut = server.with_graceful_shutdown(async move {
        let _ = shutdown_rx.await;
        // 只有 quit 信号到达后才启动兜底定时器；正常运行时永不触发。
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(grace_secs)).await;
            eprintln!("Heimdall: graceful shutdown 超时（{grace_secs}s），强制退出");
            hooks_for_timeout.run_shutdown_hooks();
            std::process::exit(0);
        });
    });
    let result = serve_fut.await;
    // 正常退出：执行 shutdown 钩子
    hooks.run_shutdown_hooks();
    result
}

/// 测试模式或非 Windows：通过外部 shutdown 信号触发 graceful shutdown。
///
/// 修复 MVP 测试模式无 shutdown 接入点的问题：此前 `server.await` 只能被
/// 致命错误或强制终止打断，无法触发 shutdown 钩子。
///
/// 信号源（按优先级）：
/// 1. `HEIMDALL_SHUTDOWN_FILE` 环境变量指定的文件被创建 → graceful shutdown
///    （测试/CI 环境可靠触发，GUI 子系统下 Ctrl+C 不可用）
/// 2. Ctrl+C（SIGINT）→ graceful shutdown（有控制台的调试/非 Windows 环境）
///
/// 上升沿语义（N3 修复）：启动时先清理既有标记文件，只有**启动后**新创建的
/// 文件才触发 shutdown——避免测试后标记文件残留导致下次启动即退。
async fn run_plain_server(
    server: axum::serve::Serve<Router, Router>,
    hooks: std::sync::Arc<lifecycle::LifecycleHooks>,
) -> std::io::Result<()> {
    let shutdown_file = std::env::var("HEIMDALL_SHUTDOWN_FILE").ok();
    // 上升沿语义：启动时清理既有标记文件（若残留则忽略，等待新创建才触发）
    if let Some(path) = &shutdown_file {
        let path = std::path::PathBuf::from(path);
        match std::fs::metadata(&path) {
            Ok(m) if m.is_dir() => {
                // R3 审查问题 3：标记路径指向目录——记录错误并忽略（不触发也不清理目录）
                eprintln!(
                    "Heimdall: HEIMDALL_SHUTDOWN_FILE {:?} 是目录而非文件，忽略 shutdown 标记",
                    path
                );
            }
            Ok(_) => {
                eprintln!(
                    "Heimdall: 清理既有 shutdown 标记文件 {:?}（上升沿语义，仅新创建触发）",
                    path
                );
                if let Err(e) = std::fs::remove_file(&path) {
                    // R3 审查问题 3：删除失败记录错误（不再静默），残留文件可能导致启动即退
                    eprintln!(
                        "Heimdall: 清理 shutdown 标记文件 {:?} 失败: {e}（残留将导致启动即退，请手动删除）",
                        path
                    );
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // 标记文件不存在——正常（等待新创建触发）
            }
            Err(e) => {
                eprintln!("Heimdall: 检查 shutdown 标记文件 {:?} 失败: {e}", path);
            }
        }
    }
    let serve_fut = server.with_graceful_shutdown(async move {
        // 信号源 1：shutdown 标记文件轮询（100ms 间隔，文件新创建即触发）
        if let Some(path) = shutdown_file {
            let path = std::path::PathBuf::from(path);
            loop {
                // 只认普通文件（目录/其他类型不触发——R3 审查问题 3）
                let is_trigger = std::fs::metadata(&path)
                    .map(|m| m.is_file())
                    .unwrap_or(false);
                if is_trigger {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
        // 信号源 2：Ctrl+C（有控制台环境）
        let _ = tokio::signal::ctrl_c().await;
    });
    let result = serve_fut.await;
    hooks.run_shutdown_hooks();
    result
}

/// Bind a TCP listener on 127.0.0.1 (IPv4 loopback) with the given port.
///
/// Bind 到 127.0.0.1 而非 localhost：避免 hosts 文件篡改导致监听到非本机网卡，
/// 同时避免 localhost 双栈解析（IPv4/IPv6）导致浏览器与监听器地址族不一致。
/// 浏览器打开仍用 localhost（绕过公司代理对 127.0.0.1 的拦截——浏览器从
/// localhost 进入走 hosts 解析，命中 127.0.0.1 localhost 即可访问本服务）。
///
/// `allow_fallback`: when true and the port is in use, probe upward
/// `port+1 .. port+48` (e.g. 2652 → 2653..2699) for a free port. This keeps
/// the fallback port **predictable** so browser bookmarks/shortcuts remain
/// usable in the common single-conflict case, and firewall/proxy bypass
/// rules (which typically cover a small port range) stay effective. Only
/// when the entire 48-port window is occupied do we fall back to a truly
/// OS-assigned random port (extreme edge case). When `allow_fallback` is
/// false, any bind failure (including AddrInUse) is returned as an error.
///
/// See `docs/explanation/design-principles.md`「端口冲突策略」for the rationale of
/// preferring incremental probing over random assignment.
async fn bind_port(
    port: u16,
    allow_fallback: bool,
) -> std::io::Result<(tokio::net::TcpListener, u16, bool)> {
    // 主端口尝试
    match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
        Ok(l) => {
            let actual = l.local_addr()?.port();
            Ok((l, actual, false))
        }
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && allow_fallback => {
            // 递增探测：port+1 .. port+48（如 2652 起 → 2653..2699）
            // 上限 48 个端口避免无限探测；找不到则回退到 OS 随机（极端兜底）
            for offset in 1..=48u16 {
                let candidate = match port.checked_add(offset) {
                    Some(c) => c,
                    None => break, // u16 溢出保护
                };
                if let Ok(l) = tokio::net::TcpListener::bind(("127.0.0.1", candidate)).await {
                    let actual = l.local_addr()?.port();
                    return Ok((l, actual, true));
                }
            }
            // 递增探测全失败——回退到 OS 随机端口（极端兜底，打印警告）
            eprintln!(
                "Heimdall: 端口 {}-{} 均被占用，回退到 OS 随机端口",
                port,
                port.saturating_add(48)
            );
            let l = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
            let actual = l.local_addr()?.port();
            Ok((l, actual, true))
        }
        Err(e) => Err(e),
    }
}

/// Serve embedded frontend assets; the index page gets the CSRF token injected.
async fn static_handler(
    State(state): State<Arc<AppState>>,
    uri: axum::http::Uri,
) -> axum::response::Response {
    let path = uri.path().trim_start_matches('/');
    // R5 修复（跨层盲区）：/api/* 的未知路由绝不能回退到 index.html。
    // 旧行为返回 HTML + 200，axios 把 HTML 字符串当成功响应，导致“接口 404 被当成成功”
    // 这类串联缺陷无法被单点测试发现。API 一律返回 JSON 404。
    if path == "api" || path.starts_with("api/") {
        let body = format!(
            "{{\"error\":{{\"code\":\"NOT_FOUND\",\"message\":\"未知 API 路由: /{path}\"}}}}"
        );
        return (
            StatusCode::NOT_FOUND,
            [(
                axum::http::header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )],
            body,
        )
            .into_response();
    }
    let asset_path = if path.is_empty() { "index.html" } else { path };
    match Assets::get(asset_path) {
        Some(file) => {
            let mime = mime_for(asset_path);
            let bytes = if asset_path == "index.html" {
                let content = std::str::from_utf8(&file.data).unwrap_or("");
                content
                    .replace(
                        "<head>",
                        &format!(
                            "<head>\n<meta name=\"heimdall-csrf\" content=\"{}\">",
                            state.csrf_token
                        ),
                    )
                    .into_bytes()
            } else {
                file.data.to_vec()
            };
            let headers = [(
                axum::http::header::CONTENT_TYPE,
                mime.parse::<HeaderValue>()
                    .unwrap_or(HeaderValue::from_static("application/octet-stream")),
            )];
            (headers, bytes).into_response()
        }
        None => (
            StatusCode::NOT_FOUND,
            [(
                axum::http::header::CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )],
            "Frontend assets not built. Run npm run build in the frontend directory."
                .to_string()
                .into_bytes(),
        )
            .into_response(),
    }
}

fn mime_for(path: &str) -> &'static str {
    if path.ends_with(".js") {
        "application/javascript"
    } else if path.ends_with(".css") {
        "text/css"
    } else if path.ends_with(".html") {
        "text/html"
    } else if path.ends_with(".svg") {
        "image/svg+xml"
    } else if path.ends_with(".png") {
        "image/png"
    } else if path.ends_with(".woff2") {
        "font/woff2"
    } else if path.ends_with(".wasm") {
        "application/wasm"
    } else if path.ends_with(".map") {
        "application/json"
    } else {
        "application/octet-stream"
    }
}

fn open_browser(url: &str) {
    #[cfg(target_os = "windows")]
    {
        // GUI 子系统下 `cmd /C start` 会闪现控制台窗口，加 CREATE_NO_WINDOW 抑制
        // （与 git.rs 的 CREATE_NO_WINDOW 同一教训——OS 不会为 GUI 子系统父进程
        // 隐式加 CREATE_NO_WINDOW，必须显式设置）。
        use std::os::windows::process::CommandExt;
        // 审计 G-05 / R10：复用 process::executor 的单一常量，禁止再定义字面量副本。
        use crate::process::executor::CREATE_NO_WINDOW;
        let mut cmd = std::process::Command::new("cmd"); // CREATE_NO_WINDOW set below
        cmd.args(["/C", "start", "", url]);
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.spawn();
    }
    // macOS / Linux 保持不变（CREATE_NO_WINDOW 是 Windows 概念，非 Windows 平台不需要）
    #[cfg(target_os = "macos")]
    {
        // CREATE_NO_WINDOW N/A on macOS（非 Windows 平台）
        let _ = std::process::Command::new("open") /* CREATE_NO_WINDOW N/A */
            .arg(url)
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        // CREATE_NO_WINDOW N/A on Linux（非 Windows 平台）
        let _ = std::process::Command::new("xdg-open") /* CREATE_NO_WINDOW N/A */
            .arg(url)
            .spawn();
    }
}

/// Open the browser to a URL — public wrapper for use by the tray module.
/// On Windows the GUI subsystem has no console; `cmd /C start` is launched
/// with CREATE_NO_WINDOW to suppress the console-window flash.
pub fn open_browser_externally(url: &str) {
    open_browser(url);
}

/// Allocate and show a console window (Windows, `--show-console` debug mode).
///
/// When the binary is compiled with `windows_subsystem = "windows"` (release),
/// there is no attached console. This function allocates one so log output
/// (`eprintln!`) becomes visible — useful for diagnosing port conflicts etc.
#[cfg(target_os = "windows")]
fn show_console_window() {
    use windows_sys::Win32::System::Console::{AllocConsole, GetConsoleWindow};
    use windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow;
    // SW_SHOW = 5 (i32 in windows-sys 0.61)
    const SW_SHOW: i32 = 5;
    unsafe {
        // AllocConsole returns 0 on failure; if a console is already attached
        // (debug build), this is a no-op.
        if AllocConsole() != 0 {
            let hwnd = GetConsoleWindow();
            if !hwnd.is_null() {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
        }
    }
}

/// P1-4: Single-instance check via a named mutex (Windows).
///
/// Creates a named mutex; if the mutex already exists (another instance is
/// running), returns `false` so the caller can open the existing instance's
/// page and exit silently. The mutex handle is stored in a `static AtomicPtr`
/// (`SINGLE_INSTANCE_MUTEX`) so it stays alive for the process lifetime —
/// the OS reclaims it on process exit. If mutex creation fails for any reason,
/// returns `true` (fail-open: do not block the user from starting the app).
///
/// Skipped in test mode (`HEIMDALL_TEST=1`) — see the caller in `main`.
#[cfg(target_os = "windows")]
fn check_single_instance() -> bool {
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::System::Threading::CreateMutexW;
    const ERROR_ALREADY_EXISTS: u32 = 183;
    let name: Vec<u16> = "Heimdall_SingleInstance_Mutex\0".encode_utf16().collect();
    unsafe {
        let handle = CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr());
        if handle.is_null() {
            // 创建失败——不阻塞用户，允许继续启动
            return true;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // 既有实例持有该 mutex——本实例应退出
            // CloseHandle 关闭本进程取得的 duplicate 句柄（不影响既有实例持有）
            use windows_sys::Win32::Foundation::CloseHandle;
            let _ = CloseHandle(handle);
            return false;
        }
        // 持有 mutex 句柄到进程退出（不主动 close，避免 OS 提前回收）。
        // HANDLE 是 *mut c_void（Copy）——用 `static` 持有而不是 mem::forget
        // （clippy forgetting_copy_types 警告）。存到 static 让句柄活到进程退出。
        SINGLE_INSTANCE_MUTEX.store(handle, std::sync::atomic::Ordering::SeqCst);
        true
    }
}

/// 静态持有单例 mutex 句柄——保证活到进程退出（OS 在进程退出时回收）。
/// 用 `AtomicPtr<c_void>` 而非 `mem::forget`，避免 clippy forgetting_copy_types。
#[cfg(target_os = "windows")]
static SINGLE_INSTANCE_MUTEX: std::sync::atomic::AtomicPtr<std::ffi::c_void> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// Sanitize a filesystem path provided by the client: reject traversal and
/// canonicalize via dunce (UNC-safe on Windows).
pub(crate) fn sanitize_path(input: &str) -> Result<PathBuf, error::AppError> {
    if input.is_empty() {
        return Err(error::AppError::invalid_path("路径为空"));
    }
    let p = Path::new(input);
    if p.components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(error::AppError::invalid_path("路径包含 .. 遍历"));
    }
    Ok(p.to_path_buf())
}

/// Ensure a path stays inside a project root (path traversal protection).
pub(crate) fn ensure_within(root: &Path, candidate: &Path) -> Result<(), error::AppError> {
    let canon_root =
        dunce::canonicalize(root).map_err(|_| error::AppError::invalid_path("项目路径无法解析"))?;
    let canon_candidate =
        dunce::canonicalize(candidate).map_err(|_| error::AppError::not_found("文件不存在"))?;
    if !canon_candidate.starts_with(&canon_root) {
        return Err(error::AppError::invalid_path("路径超出项目目录"));
    }
    Ok(())
}

/// Guard the Host header: only localhost:<port> or 127.0.0.1:<port> allowed.
pub(crate) fn check_host(headers: &axum::http::HeaderMap) -> Result<(), error::AppError> {
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let host_ok = host.starts_with("localhost:") || host.starts_with("127.0.0.1:");
    if host_ok {
        Ok(())
    } else {
        Err(error::AppError::forbidden("非法 Host 头"))
    }
}

// ---- Internal subcommands for interactive rebase editor injection ----

enum InternalSubcommand {
    /// `heimdall _heimdall-seq-editor <source-todo> <git-todo-file>`
    /// Copy the prepared todo source onto the path git passes as $1.
    SeqEditor { source: PathBuf, todo_file: PathBuf },
    /// `heimdall _heimdall-msg-editor <queue-file> <target-file>`
    /// Pop one NUL-terminated message from the queue and write it to $1.
    MsgEditor {
        queue_file: PathBuf,
        target: PathBuf,
    },
    /// `heimdall _heimdall-askpass <prompt>`
    /// GIT_ASKPASS callback: read keychain and output credential to stdout.
    AskPass { prompt: String },
    /// `heimdall _heimdall-ssh-askpass <prompt>`（3.4.13）
    /// SSH_ASKPASS callback: 读取已缓存 SSH key passphrase。
    SshAskPass { prompt: String },
}

fn parse_internal_subcommand() -> Option<InternalSubcommand> {
    let mut args = std::env::args().skip(1);
    let kind = args.next()?;
    match kind.as_str() {
        "_heimdall-seq-editor" => {
            let source = PathBuf::from(args.next()?);
            let todo_file = PathBuf::from(args.next()?);
            Some(InternalSubcommand::SeqEditor { source, todo_file })
        }
        "_heimdall-msg-editor" => {
            let queue_file = PathBuf::from(args.next()?);
            let target = PathBuf::from(args.next()?);
            Some(InternalSubcommand::MsgEditor { queue_file, target })
        }
        "_heimdall-askpass" => {
            // 显式调用：heimdall _heimdall-askpass <prompt>
            let prompt = args.next()?;
            Some(InternalSubcommand::AskPass { prompt })
        }
        "_heimdall-ssh-askpass" => {
            let prompt = args.next()?;
            Some(InternalSubcommand::SshAskPass { prompt })
        }
        // git 直接 exec GIT_ASKPASS <prompt>（不经过 shell），因此 argv[1]
        // 是 prompt 字符串而非子命令名。检测 git ASKPASS prompt 模式：
        //   "Username for 'https://...':"
        //   "Password for 'https://...':"
        prompt if prompt.starts_with("Username for '") || prompt.starts_with("Password for '") => {
            Some(InternalSubcommand::AskPass {
                prompt: prompt.to_string(),
            })
        }
        // 3.4.13：SSH_ASKPASS 直接以 prompt 作为 argv[1]
        //   "Enter passphrase for key '/home/u/.ssh/id_ed25519':"
        prompt if prompt.to_ascii_lowercase().contains("passphrase for key") => {
            Some(InternalSubcommand::SshAskPass {
                prompt: prompt.to_string(),
            })
        }
        _ => None,
    }
}

fn run_internal_subcommand(cmd: InternalSubcommand) {
    use std::io::Write;
    let exit = match cmd {
        InternalSubcommand::SeqEditor { todo_file, source } => match std::fs::read(&source) {
            Ok(bytes) => match std::fs::write(&todo_file, &bytes) {
                Ok(_) => 0,
                Err(e) => {
                    eprintln!("heimdall seq-editor write failed: {e}");
                    1
                }
            },
            Err(e) => {
                eprintln!("heimdall seq-editor read failed: {e}");
                1
            }
        },
        InternalSubcommand::MsgEditor { queue_file, target } => {
            // Read the queue: first NUL-terminated message + remainder.
            let data = match std::fs::read(&queue_file) {
                Ok(d) if !d.is_empty() => d,
                // No queue or empty queue => keep original message (exit 0).
                _ => std::process::exit(0),
            };
            let (msg, rest) = match data.iter().position(|&b| b == 0) {
                Some(i) => (&data[..i], &data[i + 1..]),
                None => (data.as_slice(), &b""[..]),
            };
            // Write the popped message to the target file.
            match std::fs::File::create(&target).and_then(|mut f| f.write_all(msg)) {
                Ok(_) => {
                    // Write the remainder back to the queue.
                    let _ = std::fs::write(&queue_file, rest);
                    0
                }
                Err(e) => {
                    eprintln!("heimdall msg-editor write failed: {e}");
                    1
                }
            }
        }
        InternalSubcommand::SshAskPass { prompt } => {
            crate::credential::askpass::run_ssh_askpass(&prompt);
        }
        InternalSubcommand::AskPass { prompt } => {
            // GIT_ASKPASS callback: read keychain and output credential to stdout.
            // 直接调用 askpass 模块，它会在完成后 exit。
            crate::credential::askpass::run_askpass(&prompt);
        }
    };
    std::process::exit(exit);
}
