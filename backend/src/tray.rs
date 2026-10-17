//! System tray integration (Windows only).
//!
//! Runs a tray icon with a context menu (Open Page / Quit) on a dedicated
//! OS thread. The tray thread runs a Win32 message pump so the tray icon
//! receives mouse events and menu clicks. Menu events arrive via a
//! crossbeam channel (`MenuEvent::receiver()`); the thread polls both
//! that channel and the main-runtime `mpsc` channel.
//!
//! Design rationale: Heimdall uses a `current_thread` tokio runtime. The
//! tray requires a Win32 message loop on its creation thread. We run that
//! loop on a dedicated OS thread (not the main thread) so the tokio
//! runtime stays free to serve HTTP. The thread count stays minimal
//! (one extra thread) to respect the low-memory constraint.

use std::path::PathBuf;
use std::sync::mpsc;

#[cfg(target_os = "windows")]
use tray_icon::Icon;

/// Actions the main runtime can request of the tray.
#[derive(Debug, Clone)]
#[allow(dead_code)] // constructed by future enhancements (main-runtime → tray)
pub enum TrayAction {
    /// Open the browser to the given URL (sent from main runtime).
    OpenPage(String),
    /// Quit the tray thread (sent from main runtime on shutdown).
    Quit,
}

/// Handle returned to the main runtime for sending actions to the tray.
pub struct TrayHandle {
    #[allow(dead_code)] // kept alive for the process lifetime; never read
    pub sender: mpsc::Sender<TrayAction>,
}

/// Resolve the icon file path on disk (used by tray-icon on Windows which
/// can load .ico directly). Falls back to a 1×1 pixel if not found.
fn icon_path() -> Option<PathBuf> {
    // Try the exe directory first (installed/portable layout).
    if let Ok(exe) = std::env::current_exe() {
        let p = exe.parent()?.join("heimdall.ico");
        if p.exists() {
            return Some(p);
        }
    }
    None
}

/// Start the system tray on a dedicated thread.
///
/// `port` is the actual bound port (for the "Open Page" action and the
/// tray tooltip). Returns a handle whose `sender` delivers actions to the
/// tray thread (currently only used to keep the channel alive).
pub fn start_tray(port: u16) -> TrayHandle {
    let (tx, rx) = mpsc::channel::<TrayAction>();

    std::thread::Builder::new()
        .name("heimdall-tray".to_string())
        .spawn(move || {
            run_tray_event_loop(port, rx);
        })
        .expect("failed to spawn tray thread");

    TrayHandle { sender: tx }
}

#[cfg(target_os = "windows")]
fn run_tray_event_loop(port: u16, rx: mpsc::Receiver<TrayAction>) {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::TrayIconBuilder;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, PeekMessageW, TranslateMessage, MSG, PM_NOREMOVE,
    };

    // ---- Build the icon ----
    let icon = load_icon();

    // ---- Build the menu ----
    // 设计参考 Tauri/Telegram 惯例：顶部即为可点击的「打开页面」，
    // 端口信息并入可点击项文本（避免 Windows 灰色禁用项让用户误以为
    // 「功能当前不可用」），同时与 tooltip 不重复（tooltip 表达状态）。
    let menu = Menu::new();
    let open_item = MenuItem::new(format!("打开页面 :{port}"), true, None);
    let quit_item = MenuItem::new("退出", true, None);
    let sep = PredefinedMenuItem::separator();
    let _ = menu.append(&open_item);
    let _ = menu.append(&sep);
    let _ = menu.append(&quit_item);

    let tray = match TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(format!("Heimdall — 运行中（端口 {port}）"))
        .with_icon(icon)
        .build()
    {
        Ok(t) => t,
        Err(e) => {
            eprintln!("Heimdall: 托盘初始化失败: {e}");
            // 托盘失败时必须触发主运行时退出，否则进程进入"无托盘 + 无控制台 +
            // 无法退出"死锁（release 是 GUI 子系统，无控制台，用户无法 Ctrl+C；
            // 无托盘图标，无法右键退出）。改为调 signal_quit 触发主退出，
            // 不再 drain_channel 永久阻塞。
            signal_quit();
            return;
        }
    };

    // ---- Win32 message pump + event polling ----
    // On Windows, tray-icon requires a message loop on the creation thread
    // to receive tray notifications and menu events. We run a combined loop:
    //   1. Peek/Get Win32 messages (processes tray & menu internally).
    //   2. Poll MenuEvent channel (menu clicks arrive here).
    //   3. Poll the main-runtime mpsc channel (Quit / OpenPage).
    //   4. Small sleep to avoid busy-loop.
    let menu_channel = MenuEvent::receiver();
    let browser_url = format!("http://localhost:{port}");

    let null_hwnd: windows_sys::Win32::Foundation::HWND = std::ptr::null_mut();
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    let mut running = true;

    while running {
        // Process all pending Win32 messages (non-blocking peek).
        loop {
            let has_msg = unsafe {
                PeekMessageW(
                    &mut msg,
                    null_hwnd,     // hwnd = NULL → all messages
                    0,             // filter min
                    0,             // filter max
                    PM_NOREMOVE,   // don't remove; GetMessageW will
                )
            };
            if has_msg == 0 {
                break;
            }
            // GetMessageW blocks until a message is available — but since
            // we already know one is pending (PeekMessage said so), it
            // returns immediately here.
            let ret = unsafe { GetMessageW(&mut msg, null_hwnd, 0, 0) };
            if ret <= 0 {
                // WM_QUIT or error — stop the tray loop.
                running = false;
                break;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                let _ = DispatchMessageW(&msg);
            }
        }

        if !running {
            break;
        }

        // Poll menu events (crossbeam channel, non-blocking).
        if let Ok(event) = menu_channel.try_recv() {
            if event.id() == open_item.id() {
                crate::open_browser_externally(&browser_url);
            } else if event.id() == quit_item.id() {
                signal_quit();
                running = false;
            }
        }

        // Poll main-runtime channel (non-blocking).
        match rx.try_recv() {
            Ok(TrayAction::Quit) => {
                signal_quit();
                running = false;
            }
            Ok(TrayAction::OpenPage(url)) => {
                crate::open_browser_externally(&url);
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                running = false;
            }
        }

        // Small sleep to avoid busy-looping the CPU.
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    // Hide and drop the tray icon so it disappears from the notification area.
    let _ = tray.set_visible(false);
    drop(tray);
}

#[cfg(target_os = "windows")]
fn load_icon() -> Icon {
    // Prefer loading from disk (sharper, multi-resolution .ico).
    // tray-icon's Icon::from_path can parse .ico files directly.
    if let Some(path) = icon_path() {
        if let Ok(icon) = Icon::from_path(path, None) {
            return icon;
        }
    }
    // Last-resort: a 16×16 黄色 RGBA 像素块（用户可见，避免 1×1 透明像素
    // 导致用户看不见托盘图标、无法右键退出）。ICON_BYTES 是 ICO 格式，
    // Icon::from_rgba 无法解析（它期望原始 RGBA 字节）。
    let mut pixels = Vec::with_capacity(16 * 16 * 4);
    for _ in 0..(16 * 16) {
        pixels.extend_from_slice(&[0xF4, 0xBF, 0x42, 0xFF]); // RGBA 黄色
    }
    Icon::from_rgba(pixels, 16, 16).expect("16x16 fallback icon must be valid")
}

#[cfg(not(target_os = "windows"))]
fn run_tray_event_loop(_port: u16, rx: mpsc::Receiver<TrayAction>) {
    // Non-Windows: no tray; just drain the channel so Quit still works.
    drain_channel(&rx);
}

#[allow(dead_code)] // 仅非 Windows 分支调用（Windows 分支改用 signal_quit 避免死锁）
fn drain_channel(rx: &mpsc::Receiver<TrayAction>) {
    while let Ok(action) = rx.recv() {
        if matches!(action, TrayAction::Quit) {
            let _ = signal_quit();
            break;
        }
    }
}

// ---- Quit signal mechanism ----
// A static AtomicBool serves as a simple shutdown flag. The main runtime
// polls this via a tokio task and initiates graceful shutdown when set.

use std::sync::atomic::{AtomicBool, Ordering};

static QUIT_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Called from the tray thread to request the main runtime to quit.
pub fn signal_quit() -> bool {
    QUIT_REQUESTED.store(true, Ordering::SeqCst);
    true
}

/// Polled by the main runtime to check if quit was requested via tray.
pub fn is_quit_requested() -> bool {
    QUIT_REQUESTED.load(Ordering::SeqCst)
}
