// Release builds use the Windows GUI subsystem (no console window).
// Debug builds keep the console so `cargo run` output is visible.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderValue, Method};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use rust_embed::RustEmbed;
use tower_http::cors::CorsLayer;
use tower_http::limit::RequestBodyLimitLayer;

mod api;
mod error;
mod fsutil;
mod git;
mod locks;
mod model;
mod state;
#[cfg(target_os = "windows")]
mod tray;
use crate::state::AppState;

/// Heimdall 默认端口：2652。
///
/// 含义：「Heimdall 守护 Bifröst（彩虹桥）」——
///   26 = 字母 B（2）+ R（18）→ Bifröst 缩写映射（2×13=26）
///   52 = 寓意「我守护」（5=我，2=「守」谐音）
/// 同时与测试套件固定端口（`HEIMDALL_PORT=2652`）保持单一端口源（SSOT），
/// 避免默认端口与测试端口分裂为两个值。
const DEFAULT_PORT: u16 = 2652;

/// Embedded frontend static assets (built by the Vue project).
#[derive(RustEmbed)]
#[folder = "../frontend/dist/"]
struct Assets;

pub(crate) const CSRF_TOKEN_HEADER: &str = "x-heimdall-csrf";
const API_PREFIX: &str = "/api";

/// Maximum request body size (1 MiB) for all write endpoints.
const MAX_BODY_SIZE: usize = 1024 * 1024;

#[tokio::main(flavor = "current_thread")]
async fn main() {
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
    if let Some(cmd) = parse_internal_subcommand() {
        run_internal_subcommand(cmd);
        return;
    }

    // --show-console: on Windows, allocate a console window for debugging.
    #[cfg(target_os = "windows")]
    if std::env::args().any(|a| a == "--show-console") {
        show_console_window();
    }

    // The app binds to localhost only, accepts no external connections.
    let state = AppState::new();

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
        .nest(API_PREFIX, api::router())
        .fallback(get(static_handler))
        .layer(cors)
        .layer(DefaultBodyLimit::max(MAX_BODY_SIZE))
        .layer(RequestBodyLimitLayer::new(MAX_BODY_SIZE))
        .with_state(state);

    // Port resolution strategy (D2/D3):
    //   1. HEIMDALL_PORT env → explicit port (only controls port, does NOT
    //      affect tray/browser behavior). Conflict → exit(1).
    //   2. No env → default port 2652. Conflict → fall back to random free port.
    //
    // Test mode (skip tray + skip browser auto-open) is marked by a separate
    // HEIMDALL_TEST=1 env var, NOT by HEIMDALL_PORT — users may set
    // HEIMDALL_PORT to pin a fixed port while still wanting the full desktop
    // experience (tray + browser auto-open). See docs/design-principles.md
    // D2/D3 for the rationale.
    //
    // P3-1: 区分「未设置」与「设置但无效」——HEIMDALL_PORT=abc 等无效值
    // 不再静默当作未设置，而是 eprintln + exit(1)，避免掩盖配置错误。
    let explicit_port = match std::env::var("HEIMDALL_PORT") {
        Ok(v) => match v.parse::<u16>() {
            Ok(p) => Some(p),
            Err(_) => {
                eprintln!(
                    "Heimdall: HEIMDALL_PORT 值 '{v}' 无效（需为 0-65535 整数），退出"
                );
                std::process::exit(1);
            }
        },
        Err(_) => None,
    };

    // P1-4 单例互斥（named mutex）：桌面模式下检测已有实例。若有，第二实例
    // 探测既有实例的端口（2652..2699）并通过浏览器打开其页面后静默退出，
    // 避免出现「多托盘图标 + 端口漂移 + 多浏览器标签页」堆积。测试模式
    // （HEIMDALL_TEST=1）跳过互斥检测，否则单元/集成测试的桌面模式 spawn
    // 会因 mutex 检测失败。对标 VS Code/微信/Telegram/Dropbox 单实例行为。
    //
    // 测试模式标记在 main 早期读取一次，便于后续多分支共享。
    let is_test_mode = std::env::var("HEIMDALL_TEST")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let no_browser = std::env::args().any(|a| a == "--no-browser");

    #[cfg(target_os = "windows")]
    if !is_test_mode && !check_single_instance() {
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

    let (listener, resolved_port, fell_back) = match explicit_port {
        Some(port) => match bind_port(port, false).await {
            Ok(result) => result,
            Err(e) => {
                eprintln!("Heimdall: 绑定 localhost:{port} 失败: {e}");
                std::process::exit(1);
            }
        },
        None => match bind_port(DEFAULT_PORT, true).await {
            Ok(result) => result,
            Err(e) => {
                eprintln!("Heimdall: 绑定默认端口 {DEFAULT_PORT} 失败: {e}");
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
            "Heimdall: 默认端口 {DEFAULT_PORT} 被占用，已回退到端口 {}",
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

    let server = axum::serve(listener, app);

    // On Windows desktop mode, wire the tray-quit signal into graceful
    // shutdown. In test/CI mode, serve normally (no tray → no shutdown signal).
    //
    // graceful shutdown 由 axum 内部等待当前请求完成，但 git 命令超时上限
    // 为 120s（git.rs COMPLEX_OP_TIMEOUT）。我们用 130s 兜底超时强退，
    // 防止极端情况下（如 git 命令 hang 死）graceful shutdown 永远等不到完成。
    #[cfg(target_os = "windows")]
    let result = if !is_test_mode {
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
        let serve_fut = server.with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        });
        match tokio::time::timeout(
            std::time::Duration::from_secs(130),
            serve_fut,
        )
        .await
        {
            Ok(r) => r,
            Err(_elapsed) => {
                eprintln!("Heimdall: graceful shutdown 超时（130s），强制退出");
                std::process::exit(0);
            }
        }
    } else {
        server.await
    };
    #[cfg(not(target_os = "windows"))]
    let result = server.await;

    if let Err(e) = result {
        eprintln!("Heimdall: 服务器运行失败: {e}");
        std::process::exit(1);
    }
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
/// See `docs/design-principles.md`「端口冲突策略」for the rationale of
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
) -> impl IntoResponse {
    let path = uri.path().trim_start_matches('/');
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
            (headers, bytes)
        }
        None => (
            [(
                axum::http::header::CONTENT_TYPE,
                HeaderValue::from_static("text/html"),
            )],
            "<html><body><h1>Heimdall</h1><p>Frontend assets not built. \
             Run <code>npm run build</code> in the frontend directory.</p></body></html>"
                .to_string()
                .into_bytes(),
        ),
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
    } else if path.ends_with(".map") {
        "application/json"
    } else {
        "application/octet-stream"
    }
}

fn open_browser(url: &str) {
    #[cfg(target_os = "windows")]
    {
        let mut cmd = std::process::Command::new("cmd");
        cmd.args(["/C", "start", "", url]);
        // GUI 子系统下 `cmd /C start` 会闪现控制台窗口，加 CREATE_NO_WINDOW 抑制
        // （与 git.rs 的 CREATE_NO_WINDOW 同一教训——OS 不会为 GUI 子系统父进程
        // 隐式加 CREATE_NO_WINDOW，必须显式设置）。
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.spawn();
    }
    // macOS / Linux 保持不变
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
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
    let name: Vec<u16> = "Heimdall_SingleInstance_Mutex\0"
        .encode_utf16()
        .collect();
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
    MsgEditor { queue_file: PathBuf, target: PathBuf },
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
        _ => None,
    }
}

fn run_internal_subcommand(cmd: InternalSubcommand) {
    use std::io::Write;
    let exit = match cmd {
        InternalSubcommand::SeqEditor { todo_file, source } => {
            match std::fs::read(&source) {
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
            }
        }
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
    };
    std::process::exit(exit);
}
