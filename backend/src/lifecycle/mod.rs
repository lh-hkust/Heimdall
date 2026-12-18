//! 应用生命周期（T0: 3.1.1）
//!
//! 对齐 Rebased 应用生命周期规格（platform-core/README.md §2）：因仅支持 Git，
//! 可裁剪 bootstrap/starter/ApplicationLoader 中间层，只保留显式阶段抽象。
//!
//! 生命周期阶段：`init → startup → running → shutdown`
//! - init：解析命令行、读取环境变量、加载全局配置、构造 AppConfig
//! - startup：构造 AppState、装配 Router、绑定端口、启动托盘/浏览器
//! - running：axum::serve 监听
//! - shutdown：按注册顺序执行 shutdown 钩子，130s 兜底超时强退

use std::sync::Mutex;

/// 应用生命周期阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppPhase {
    /// 初始化阶段：解析命令行、读取环境变量、加载全局配置
    Init,
    /// 启动阶段：构造 AppState、装配 Router、绑定端口、启动托盘/浏览器
    Startup,
    /// 运行阶段：axum::serve 监听
    Running,
    /// 关闭阶段：按注册顺序执行 shutdown 钩子
    Shutdown,
}

impl AppPhase {
    pub fn as_str(&self) -> &'static str {
        match self {
            AppPhase::Init => "init",
            AppPhase::Startup => "startup",
            AppPhase::Running => "running",
            AppPhase::Shutdown => "shutdown",
        }
    }

    /// 转换为 u8 编码（供 AtomicU8 共享阶段状态）。
    pub fn as_u8(&self) -> u8 {
        match self {
            AppPhase::Init => 0,
            AppPhase::Startup => 1,
            AppPhase::Running => 2,
            AppPhase::Shutdown => 3,
        }
    }

    /// 从 u8 解码回 AppPhase（越界值回退 Init）。
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => AppPhase::Init,
            1 => AppPhase::Startup,
            2 => AppPhase::Running,
            3 => AppPhase::Shutdown,
            _ => AppPhase::Init,
        }
    }
}

impl std::fmt::Display for AppPhase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 启动后事件回调（在 running 阶段开始前执行）。
type PostStartupHook = Box<dyn FnOnce() + Send + 'static>;

/// Shutdown 钩子（按注册顺序执行）。
type ShutdownHook = Box<dyn FnOnce() + Send + 'static>;

/// 钩子执行超时上限（秒）——死循环/长阻塞钩子被强制跳过，
/// 保证 130s 强退路径不被钩子卡死（R3 审查问题 2）。
pub const HOOK_TIMEOUT_SECS: u64 = 10;

/// 单个钩子的执行结果。
enum HookOutcome {
    /// 正常完成
    Completed,
    /// panic 被 catch_unwind 捕获
    Panicked,
    /// 超过 HOOK_TIMEOUT_SECS 被强制跳过
    TimedOut,
}

/// 在独立线程执行钩子并等待结果，带超时上限。
///
/// - 钩子 panic → catch_unwind 捕获（默认 unwind 下有效）
/// - 钩子阻塞超过 HOOK_TIMEOUT_SECS → 记录超时并继续（线程 detached，进程退出时回收）
fn run_hook_with_timeout(hook: Box<dyn FnOnce() + Send + 'static>) -> HookOutcome {
    let (tx, rx) = std::sync::mpsc::channel::<HookOutcome>();
    std::thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            hook();
        }))
        .map(|_| HookOutcome::Completed)
        .unwrap_or(HookOutcome::Panicked);
        let _ = tx.send(outcome);
    });
    match rx.recv_timeout(std::time::Duration::from_secs(HOOK_TIMEOUT_SECS)) {
        Ok(outcome) => outcome,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => HookOutcome::TimedOut,
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            // 线程 panic 且 catch_unwind 也失败（极端情况）——视为完成并记录
            eprintln!("Heimdall: 钩子线程异常断开（结果未知）");
            HookOutcome::Completed
        }
    }
}

/// 生命周期钩子注册表（线程安全，按注册顺序执行）。
///
/// - `post_startup_hooks`：在 running 阶段开始前执行一次，执行后清空
/// - `shutdown_hooks`：在 shutdown 阶段执行一次，按注册顺序，执行后清空
pub struct LifecycleHooks {
    post_startup: Mutex<Vec<PostStartupHook>>,
    shutdown: Mutex<Vec<ShutdownHook>>,
}

impl Default for LifecycleHooks {
    fn default() -> Self {
        Self::new()
    }
}

impl LifecycleHooks {
    pub fn new() -> Self {
        Self {
            post_startup: Mutex::new(Vec::new()),
            shutdown: Mutex::new(Vec::new()),
        }
    }

    /// 注册启动后事件（在 running 阶段开始前执行）。
    #[allow(dead_code)]
    pub fn register_post_startup_hook<F>(&self, hook: F)
    where
        F: FnOnce() + Send + 'static,
    {
        self.post_startup
            .lock()
            .expect("post_startup lock")
            .push(Box::new(hook));
    }

    /// 注册 shutdown 钩子（按注册顺序执行）。
    pub fn register_shutdown_hook<F>(&self, hook: F)
    where
        F: FnOnce() + Send + 'static,
    {
        self.shutdown
            .lock()
            .expect("shutdown lock")
            .push(Box::new(hook));
    }

    /// 执行所有启动后事件（running 阶段开始前调用，执行后清空）。
    ///
    /// 单个钩子 panic 用 catch_unwind 隔离，避免后续钩子全部丢失；
    /// 每个钩子在独立线程执行 + 超时上限（默认 10s），超时记录错误继续下一个，
    /// 避免单个死循环钩子卡死整个启动流程。
    pub fn run_post_startup_hooks(&self) {
        let hooks: Vec<PostStartupHook> = {
            let mut guard = self.post_startup.lock().expect("post_startup lock");
            std::mem::take(&mut *guard)
        };
        for (i, hook) in hooks.into_iter().enumerate() {
            match run_hook_with_timeout(hook) {
                HookOutcome::Completed => {}
                HookOutcome::Panicked => {
                    eprintln!("Heimdall: 启动后事件 #{i} 执行失败（panic 已隔离）");
                }
                HookOutcome::TimedOut => {
                    eprintln!(
                        "Heimdall: 启动后事件 #{i} 执行超时（>{HOOK_TIMEOUT_SECS}s，已强制跳过）"
                    );
                }
            }
        }
    }

    /// 执行所有 shutdown 钩子（按注册顺序，执行后清空）。
    ///
    /// 单个钩子 panic 用 catch_unwind 隔离，保证后续钩子仍按顺序执行
    /// （对齐 Rebased ShutDownTracker 的 try/catch 隔离惯例）；
    /// 每个钩子在独立线程执行 + 超时上限（默认 10s），超时记录错误继续下一个——
    /// 修复 R3 审查问题 2：死循环钩子不再卡死 130s 强退路径。
    pub fn run_shutdown_hooks(&self) {
        let hooks: Vec<ShutdownHook> = {
            let mut guard = self.shutdown.lock().expect("shutdown lock");
            std::mem::take(&mut *guard)
        };
        for (i, hook) in hooks.into_iter().enumerate() {
            match run_hook_with_timeout(hook) {
                HookOutcome::Completed => {}
                HookOutcome::Panicked => {
                    eprintln!("Heimdall: shutdown 钩子 #{i} 执行失败（panic 已隔离）");
                }
                HookOutcome::TimedOut => {
                    eprintln!("Heimdall: shutdown 钩子 #{i} 执行超时（>{HOOK_TIMEOUT_SECS}s，已强制跳过）");
                }
            }
        }
    }

    /// 当前注册的 shutdown 钩子数量（供测试断言）。
    #[allow(dead_code)]
    pub fn shutdown_hook_count(&self) -> usize {
        self.shutdown.lock().expect("shutdown lock").len()
    }

    /// 当前注册的启动后事件数量（供测试断言）。
    #[allow(dead_code)]
    pub fn post_startup_hook_count(&self) -> usize {
        self.post_startup.lock().expect("post_startup lock").len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn app_phase_as_str_matches_lifecycle_stages() {
        assert_eq!(AppPhase::Init.as_str(), "init");
        assert_eq!(AppPhase::Startup.as_str(), "startup");
        assert_eq!(AppPhase::Running.as_str(), "running");
        assert_eq!(AppPhase::Shutdown.as_str(), "shutdown");
    }

    #[test]
    fn app_phase_display_matches_as_str() {
        assert_eq!(AppPhase::Init.to_string(), "init");
        assert_eq!(AppPhase::Running.to_string(), "running");
    }

    #[test]
    fn shutdown_hooks_run_in_registration_order() {
        let hooks = LifecycleHooks::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let order = Arc::new(Mutex::new(Vec::new()));

        let c1 = counter.clone();
        let o1 = order.clone();
        hooks.register_shutdown_hook(move || {
            o1.lock().unwrap().push(c1.fetch_add(1, Ordering::SeqCst));
        });
        let c2 = counter.clone();
        let o2 = order.clone();
        hooks.register_shutdown_hook(move || {
            o2.lock().unwrap().push(c2.fetch_add(1, Ordering::SeqCst));
        });
        let c3 = counter.clone();
        let o3 = order.clone();
        hooks.register_shutdown_hook(move || {
            o3.lock().unwrap().push(c3.fetch_add(1, Ordering::SeqCst));
        });

        assert_eq!(hooks.shutdown_hook_count(), 3);
        hooks.run_shutdown_hooks();
        // 按注册顺序执行：0, 1, 2
        let recorded = order.lock().unwrap();
        assert_eq!(*recorded, vec![0, 1, 2]);
        // 执行后清空
        assert_eq!(hooks.shutdown_hook_count(), 0);
    }

    #[test]
    fn post_startup_hooks_run_once_and_clear() {
        let hooks = LifecycleHooks::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let c1 = counter.clone();
        hooks.register_post_startup_hook(move || {
            c1.fetch_add(1, Ordering::SeqCst);
        });
        let c2 = counter.clone();
        hooks.register_post_startup_hook(move || {
            c2.fetch_add(1, Ordering::SeqCst);
        });

        assert_eq!(hooks.post_startup_hook_count(), 2);
        hooks.run_post_startup_hooks();
        assert_eq!(counter.load(Ordering::SeqCst), 2);
        // 执行后清空
        assert_eq!(hooks.post_startup_hook_count(), 0);
        // 再次执行不应重复
        hooks.run_post_startup_hooks();
        assert_eq!(counter.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn shutdown_hook_panic_is_isolated_and_remaining_hooks_run() {
        let hooks = LifecycleHooks::new();
        let counter = Arc::new(AtomicUsize::new(0));

        // 第一个钩子 panic
        hooks.register_shutdown_hook(move || {
            panic!("hook 1 panics");
        });
        // 第二、三个钩子正常执行
        let c2 = counter.clone();
        hooks.register_shutdown_hook(move || {
            c2.fetch_add(1, Ordering::SeqCst);
        });
        let c3 = counter.clone();
        hooks.register_shutdown_hook(move || {
            c3.fetch_add(1, Ordering::SeqCst);
        });

        assert_eq!(hooks.shutdown_hook_count(), 3);
        // 不应向外传播 panic（catch_unwind 隔离）
        hooks.run_shutdown_hooks();
        // 后续钩子仍执行
        assert_eq!(counter.load(Ordering::SeqCst), 2);
        // 执行后清空
        assert_eq!(hooks.shutdown_hook_count(), 0);
    }

    #[test]
    fn shutdown_hook_timeout_does_not_block_remaining_hooks() {
        // R3 审查问题 2：死循环钩子不得卡死 130s 强退路径。
        // 第一个钩子死循环（sleep 远大于 HOOK_TIMEOUT_SECS），
        // 第二个钩子正常执行——验证超时强制跳过后继续。
        let hooks = LifecycleHooks::new();
        let counter = Arc::new(AtomicUsize::new(0));

        // 第一个钩子：阻塞远超超时上限
        hooks.register_shutdown_hook(move || {
            std::thread::sleep(std::time::Duration::from_secs(HOOK_TIMEOUT_SECS + 5));
        });
        // 第二个钩子：正常执行
        let c2 = counter.clone();
        hooks.register_shutdown_hook(move || {
            c2.fetch_add(1, Ordering::SeqCst);
        });

        assert_eq!(hooks.shutdown_hook_count(), 2);
        let start = std::time::Instant::now();
        hooks.run_shutdown_hooks();
        let elapsed = start.elapsed();
        // 总耗时不应超过超时上限 + 余量（避免测试本身过慢）
        assert!(
            elapsed.as_secs() < HOOK_TIMEOUT_SECS + 5,
            "钩子超时应被强制跳过，实际耗时 {elapsed:?}"
        );
        // 后续钩子仍执行
        assert_eq!(counter.load(Ordering::SeqCst), 1);
        assert_eq!(hooks.shutdown_hook_count(), 0);
    }

    #[test]
    fn post_startup_hook_panic_is_isolated_and_remaining_hooks_run() {
        let hooks = LifecycleHooks::new();
        let counter = Arc::new(AtomicUsize::new(0));

        hooks.register_post_startup_hook(move || {
            panic!("post-startup hook panics");
        });
        let c2 = counter.clone();
        hooks.register_post_startup_hook(move || {
            c2.fetch_add(1, Ordering::SeqCst);
        });

        hooks.run_post_startup_hooks();
        assert_eq!(counter.load(Ordering::SeqCst), 1);
        assert_eq!(hooks.post_startup_hook_count(), 0);
    }

    #[test]
    fn app_phase_u8_roundtrip() {
        assert_eq!(AppPhase::Init.as_u8(), 0);
        assert_eq!(AppPhase::Startup.as_u8(), 1);
        assert_eq!(AppPhase::Running.as_u8(), 2);
        assert_eq!(AppPhase::Shutdown.as_u8(), 3);
        assert_eq!(AppPhase::from_u8(0), AppPhase::Init);
        assert_eq!(AppPhase::from_u8(1), AppPhase::Startup);
        assert_eq!(AppPhase::from_u8(2), AppPhase::Running);
        assert_eq!(AppPhase::from_u8(3), AppPhase::Shutdown);
        // 越界值回退 Init
        assert_eq!(AppPhase::from_u8(255), AppPhase::Init);
    }
}
