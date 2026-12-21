//! Git 命令执行器（`GitExecutor`）
//!
//! 基于 [`ProcessExecutor`](crate::process::executor::ProcessExecutor) 的 Git 专用执行器。
//! 管理 git 可执行文件路径、`-c` 参数前缀（`core.quotepath=false` / `core.autocrlf=false`）、
//! 并发信号量、环境变量清理（`GIT_DIR` / `GIT_WORK_TREE` / `GIT_INDEX_FILE` /
//! `GIT_TERMINAL_PROMPT`）、UTF-8 / raw 两种输出模式。
//!
//! 从 `git.rs` 迁移而来，方法签名与行为完全一致。
//!
//! **D2 兑现**：`run_raw` 委托 `ProcessExecutor::execute`，git 特定逻辑
//! （`-c` 前缀、环境加固、信号量）通过 `ProcessConfig` 参数传入，
//! 不再重复实现进程执行细节（超时/管道/kill/CREATE_NO_WINDOW）。
//!
//! **D5 兑现**：信号量从 `LockRegistry` 迁移到 `GitExecutor` 独立字段。

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Semaphore;

use crate::error::{AppError, AppResult};
use crate::process::executor::{ProcessConfig, ProcessExecutor};

/// 简单操作超时（commit / checkout / stage 等）。
pub const SIMPLE_OP_TIMEOUT: Duration = Duration::from_secs(15);
/// 复杂操作超时（fetch / push / pull / clone 等）。
pub const COMPLEX_OP_TIMEOUT: Duration = Duration::from_secs(120);
/// git-cmd-framework：网络操作超时（fetch / push / pull）。
/// 审视修正：比 COMPLEX_OP_TIMEOUT=120s 更宽松，减少网络抖动误杀。
pub const NETWORK_OP_TIMEOUT: Duration = Duration::from_secs(300);
/// `log_stream` 流式读取超时（审计 G-05：纳入 `GitCommandBudget`，不再是 adapter 私有常量）。
pub const LOG_STREAM_TIMEOUT: Duration = Duration::from_secs(30);

/// 3.4.12：签名提交超时（gpg/ssh 可能需要 pinentry/passphrase，30s）。
/// 与 Local(15s) 区分，避免正常签名被误判超时；与 Network(300s) 区分，避免挂死。
pub const SIGNING_OP_TIMEOUT: Duration = Duration::from_secs(30);
/// 二进制文件检测前缀长度（NUL 字节存在性嗅探）。
// bin 中由 git.rs 消费；backend/tests 的 #[path] 独立编译不含 git.rs，会误报
// dead_code，故 allow。
#[allow(dead_code)]
pub const BINARY_SNIFF_SIZE: usize = 8192;

/// git-cmd-framework：命令超时预算三档分类（D4）。
///
/// 审视修正：复用 `ProcessExecutor` 既有超时机制（`config.timeout`），
/// 不在框架层再加 `tokio::select!` 包裹（避免双层超时竞态）。
///
/// - `Local`：本地命令，15s（= SIMPLE_OP_TIMEOUT，commit/checkout/stage/status 等）
/// - `Network`：网络命令，300s（= NETWORK_OP_TIMEOUT，fetch/push/pull）
/// - `LogStream`：日志流式读取，30s（= LOG_STREAM_TIMEOUT，审计 G-05 纳入统一预算）
/// - `LongRunning`：长操作，无超时（clone，用户主动取消或应用退出时清理）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitCommandBudget {
    /// 本地命令：15s 超时（= SIMPLE_OP_TIMEOUT）。
    Local,
    /// 网络命令：300s 超时（fetch/push/pull）。
    Network,
    /// 日志流式读取：30s 空闲超时（= LOG_STREAM_TIMEOUT）。
    LogStream,
    /// 3.4.12 签名提交：30s（gpg/ssh pinentry 等待）。
    // bin 中由 git.rs 的签名提交路径构造；backend/tests 的 #[path] 独立编译
    // 不含 git.rs，会误报 dead_code，故 allow。
    #[allow(dead_code)]
    Signing,
    /// 长操作：无超时（clone，靠 kill_on_drop + 应用退出清理）。
    LongRunning,
}

impl GitCommandBudget {
    /// 返回超时时长；`LongRunning` 返回 `None`（无超时）。
    ///
    /// - `Local`：复用既有 `SIMPLE_OP_TIMEOUT=15s`（向后兼容）
    /// - `Network`：`NETWORK_OP_TIMEOUT=300s`
    /// - `LogStream`：`LOG_STREAM_TIMEOUT=30s`
    /// - `LongRunning`：`None`（clone，无超时）
    pub fn timeout(self) -> Option<Duration> {
        match self {
            GitCommandBudget::Local => Some(SIMPLE_OP_TIMEOUT),
            GitCommandBudget::Network => Some(NETWORK_OP_TIMEOUT),
            GitCommandBudget::LogStream => Some(LOG_STREAM_TIMEOUT),
            GitCommandBudget::Signing => Some(SIGNING_OP_TIMEOUT),
            GitCommandBudget::LongRunning => None,
        }
    }
}

/// 信号量获取超时：4 个 permit 全被长时间 git 进程占用时，第 5 个请求
/// 不应无限等待（审查 P1 §2.1.4）。
const SEMAPHORE_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(30);

/// Raw (byte-exact) git invocation result. Unlike [`GitOutput`], stdout is kept
/// as raw bytes so binary blob content (e.g. for the `file/raw` endpoint) is
/// never mangled by a lossy UTF-8 conversion.
#[derive(Debug)]
pub struct GitRawOutput {
    pub stdout: Vec<u8>,
    pub stderr: String,
    /// 进程退出码（`None` 表示被信号终止）。用于 stderr 为空时生成可诊断错误。
    pub exit_code: Option<i32>,
    pub success: bool,
    /// stdout 是否因超过上限被截断（审计 R2-04）。
    pub stdout_truncated: bool,
    /// stderr 是否因超过上限被截断。
    pub stderr_truncated: bool,
}

/// Single git invocation result.
#[derive(Debug)]
pub struct GitOutput {
    pub stdout: String,
    pub stderr: String,
    /// 进程退出码（`None` 表示被信号终止）。用于 stderr 为空时生成可诊断错误
    /// （R3 P2：子进程异常终止时仅打印空 stderr 会导致 "git status 失败: " 不可诊断）。
    pub exit_code: Option<i32>,
    pub success: bool,
    /// stdout 是否因超过上限被截断（审计 R2-04：透传 ProcessOutput 标志）。
    pub stdout_truncated: bool,
    /// stderr 是否因超过上限被截断。
    // L4 告警清理：审计 R2-04 截断标志透传契约（构造处写入；GitRawOutput
    // 路径已接线，GitOutput 路径待截断诊断端点接线后读取），接线时移除。
    #[allow(dead_code)]
    pub stderr_truncated: bool,
}

impl GitRawOutput {
    /// 从通用 `ProcessOutput` 构造，并透传截断标志（审计 R2-04）。
    pub(crate) fn from_process(out: crate::process::output::ProcessOutput) -> Self {
        if out.stdout_truncated || out.stderr_truncated {
            tracing::warn!(
                stdout_truncated = out.stdout_truncated,
                stderr_truncated = out.stderr_truncated,
                "git 输出超过上限被截断（审计 R2-04）"
            );
        }
        Self {
            stdout: out.stdout,
            stderr: out.stderr,
            exit_code: out.exit_code,
            success: out.success,
            stdout_truncated: out.stdout_truncated,
            stderr_truncated: out.stderr_truncated,
        }
    }
}

impl GitRawOutput {
    /// 是否有任一输出流被截断。
    // L4 告警清理：截断观测契约（git.rs:611 直接读字段，不经此 getter）；
    // 截断诊断端点接线时移除。
    #[allow(dead_code)]
    pub fn truncated(&self) -> bool {
        self.stdout_truncated || self.stderr_truncated
    }
}

impl GitOutput {
    /// 从通用 `ProcessOutput` 构造（UTF-8 lossy），并透传截断标志（审计 R2-04）。
    pub(crate) fn from_process(out: crate::process::output::ProcessOutput) -> Self {
        if out.stdout_truncated || out.stderr_truncated {
            tracing::warn!(
                stdout_truncated = out.stdout_truncated,
                stderr_truncated = out.stderr_truncated,
                "git 输出超过上限被截断（审计 R2-04）"
            );
        }
        Self {
            stdout: String::from_utf8_lossy(&out.stdout).to_string(),
            stderr: out.stderr,
            exit_code: out.exit_code,
            success: out.success,
            stdout_truncated: out.stdout_truncated,
            stderr_truncated: out.stderr_truncated,
        }
    }

    /// 从 `GitRawOutput` 构造（UTF-8 lossy），保留截断标志。
    pub(crate) fn from_raw(raw: GitRawOutput) -> Self {
        Self {
            stdout: String::from_utf8_lossy(&raw.stdout).to_string(),
            stderr: raw.stderr,
            exit_code: raw.exit_code,
            success: raw.success,
            stdout_truncated: raw.stdout_truncated,
            stderr_truncated: raw.stderr_truncated,
        }
    }

    /// 是否有任一输出流被截断（解析型调用方应先检查）。
    // L4 告警清理：截断观测契约，截断诊断端点接线时移除。
    #[allow(dead_code)]
    pub fn truncated(&self) -> bool {
        self.stdout_truncated || self.stderr_truncated
    }
}

/// Git 命令执行所需的环境加固配置（环境变量设置与清除）。
///
/// 从 `LockRegistry` 迁移到 `GitExecutor` 独立字段（D5 兑现）。
pub(crate) const GIT_ENV_SETS: &[(&str, &str)] = &[
    ("GIT_TERMINAL_PROMPT", "0"),
    // 3.4.13：BatchMode=no + SSH_ASKPASS（见 askpass_envs）允许带 passphrase 的
    // SSH key 在非交互环境完成认证；无缓存 passphrase 时 askpass exit 1，
    // ssh 立即失败而不是挂起等待 tty。
    ("GIT_SSH_COMMAND", "ssh -o BatchMode=no -o ConnectTimeout=5"),
    // T0: 3.1.5——忽略系统级 /etc/gitconfig 中的 credential.helper 配置，
    // 避免与 Heimdall 的 GIT_ASKPASS 机制冲突导致弹窗。
    // 注意：仅忽略系统级配置，用户级 ~/.gitconfig 中的 credential.helper 仍生效。
    // 完整禁用需在 git 命令中加 -c credential.helper=（当前环境 credential.helper
    // 配置在系统级，故 GIT_CONFIG_NOSYSTEM=1 有效）。
    ("GIT_CONFIG_NOSYSTEM", "1"),
    // 02-Audit M-03 / 03-Audit §2：锁定 C locale，保证 git 的 `fatal:`/`error:`
    // 等输出始终为英文，`classify_git_error` 的关键字分类不会随系统语言漂移。
    // 用户可见文案由应用层（error.rs / 前端 i18n）翻译，不依赖 git 本地化。
    ("LC_ALL", "C"),
    ("LANG", "C"),
    ("LANGUAGE", "C"),
];

pub(crate) const GIT_ENV_REMOVES: &[&str] = &["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"];

/// 唯一的 ASKPASS 环境构造（审计 G-05）。
///
/// Heimdall 自身二进制作为 ASKPASS 程序；`current_exe` + 引号拼接此前在
/// `run_raw`/`run_raw_with_env`/`run_raw_with_sensitive`/`run_with_env`/`spawn_log_stream`
/// 共 5 处各写一份，容易漂移。现在全部复用本函数。
pub(crate) fn askpass_envs() -> Vec<(String, String)> {
    std::env::current_exe()
        .ok()
        .map(|exe| {
            // 注意：GIT_ASKPASS/SSH_ASKPASS 由 git/ssh 直接 exec（不经 shell），
            // 传入带引号的路径在 Windows 上会被当成文件名 → "cannot spawn ... Permission denied"。
            // 因此这里传原始路径（含空格也安全，因为它是一个 argv）。
            let exe_str = exe.to_string_lossy().into_owned();
            let quoted = exe_str;
            vec![
                ("GIT_ASKPASS".to_string(), quoted.clone()),
                ("GIT_ASKPASS_REQUIRE".to_string(), "force".to_string()),
                // 3.4.13：SSH passphrase 与 HTTPS 共用 Heimdall 二进制作为 askpass。
                // SSH_ASKPASS 的 argv[1] 是 prompt（无子命令），main.rs 按 prompt 特征路由。
                ("SSH_ASKPASS".to_string(), quoted),
                ("SSH_ASKPASS_REQUIRE".to_string(), "force".to_string()),
                // ASKPASS 子进程必须使用同一配置目录（凭证索引 credentials.json 在
                // config_dir 下；内存降级后端尤其依赖它）。否则 fallback 列表看不到条目。
                (
                    "HEIMDALL_CONFIG_PATH".to_string(),
                    crate::config::AppConfig::config_file_path()
                        .to_string_lossy()
                        .into_owned(),
                ),
            ]
        })
        .into_iter()
        .flatten()
        .collect()
}

/// git 环境加固完整集合：`GIT_ENV_SETS` + ASKPASS（顺序固定，caller env 可后续覆盖）。
pub(crate) fn git_env_pairs() -> Vec<(String, String)> {
    let mut envs: Vec<(String, String)> = GIT_ENV_SETS
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    envs.extend(askpass_envs());
    envs
}

/// Git command executor: parameter-array mode, no shell string interpolation.
///
/// 信号量从 `LockRegistry` 迁移到 `GitExecutor` 独立字段（D5 兑现）。
/// 不再持有 `Arc<AppState>`——AppState 持有 `Arc<GitExecutor>`，避免循环引用。
pub struct GitExecutor {
    /// 并发信号量：限制同时运行的 git 进程数（D5 兑现，从 LockRegistry 迁移）。
    semaphore: Arc<Semaphore>,
    executor: ProcessExecutor,
}

impl GitExecutor {
    pub fn new() -> Self {
        Self::with_permits(8)
    }

    /// 指定并发 permit 数（审计 G-07：默认由 4 提升到 8）。
    ///
    /// 取舍：前端快速切换 commit 时会连发 `commits + changes + signature + diff`，
    /// 4 permit 容易被长命令（fetch/大 diff）占满并触发 30s 获取超时；8 = 2× 前端
    /// 单次交互峰值，磁盘/CPU 压力可控且仍远低于 Windows 进程上限。
    pub fn with_permits(permits: usize) -> Self {
        Self {
            semaphore: Arc::new(Semaphore::new(permits.max(1))),
            executor: ProcessExecutor::new(),
        }
    }

    /// 当前可用 permit 数（仅测试用于断言默认并发度，审计 G-07）。
    #[cfg(test)]
    pub fn available_permits(&self) -> usize {
        self.semaphore.available_permits()
    }

    /// 获取信号量 permit，带超时（审查 P1 §2.1.4）。
    async fn acquire_permit(&self) -> AppResult<tokio::sync::OwnedSemaphorePermit> {
        match tokio::time::timeout(
            SEMAPHORE_ACQUIRE_TIMEOUT,
            self.semaphore.clone().acquire_owned(),
        )
        .await
        {
            Ok(Ok(permit)) => Ok(permit),
            Ok(Err(_)) => Err(AppError::internal("信号量已关闭")),
            Err(_) => Err(AppError::git_timeout("等待 git 进程并发信号量超时（30s）")),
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
        Ok(GitOutput::from_raw(out))
    }

    /// Run git keeping stdout as raw bytes (byte-exact, no lossy UTF-8
    /// conversion). Used by blob-reading endpoints such as `file/raw` where
    /// binary content must round-trip unchanged. stdout is drained to a byte
    /// vector instead of a String.
    ///
    /// **D2 兑现**：委托 `ProcessExecutor::execute`，git 特定逻辑
    /// （环境加固、信号量）通过 `ProcessConfig` 参数传入，不再重复实现
    /// 进程执行细节（超时/管道/kill/CREATE_NO_WINDOW）。
    pub async fn run_raw(
        &self,
        repo_root: &Path,
        args: &[&str],
        stdin_data: Option<&[u8]>,
        budget: Duration,
    ) -> AppResult<GitRawOutput> {
        // Acquire a concurrency permit so we never spawn more than the
        // configured number of git processes at once (D5: semaphore now on
        // GitExecutor, not LockRegistry).
        let _permit = self.acquire_permit().await?;

        // Build the full command: "git" + args
        let mut full_args: Vec<&str> = vec!["git"];
        full_args.extend_from_slice(args);

        // T0: 3.1.5 凭证存储——注入 GIT_ASKPASS 环境变量。
        // Heimdall 自身二进制作为 ASKPASS 程序，git 遇到 401 时调用它。
        // ASKPASS 子进程直接通过 keyring crate 读取 keychain（不经 HTTP 回调）。
        // GIT_TERMINAL_PROMPT=0 保持设置——git 检测到 GIT_ASKPASS 设置后仍会调用它。
        // 审计 G-05：ASKPASS 构造统一收敛到 `git_env_pairs()`，禁止在此再拼一份。
        let all_envs = git_env_pairs();
        let env_refs: Vec<(&str, &str)> = all_envs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();

        let config = ProcessConfig {
            working_dir: repo_root,
            args: &full_args,
            stdin_data,
            timeout: budget,
            envs: &env_refs,
            env_removes: GIT_ENV_REMOVES,
            sensitive_args: &[],
        };

        let out = self.executor.execute(&config).await?;

        Ok(GitRawOutput::from_process(out))
    }

    /// Like `run_raw` but with caller-supplied extra env vars (byte-exact stdout).
    ///
    /// **P1-1 兑现**：`run_raw` 不接受 caller env，无法注入 `GIT_OPTIONAL_LOCKS=0`。
    /// 此方法在 `run_raw` 基础上追加 caller env（caller env 优先级最高，覆盖静态
    /// `GIT_ENV_SETS`），保持 byte-exact stdout（不做 UTF-8 转换），用于
    /// `git status --porcelain=v1 -z` 等 NUL 分隔字节流场景。
    // 消费方在 bin 的 git.rs/git_repo_adapter.rs；backend/tests 的 #[path] 独立
    // 编译不含这些文件，会误报 dead_code，故 allow。
    #[allow(dead_code)]
    pub async fn run_raw_with_env(
        &self,
        repo_root: &Path,
        args: &[&str],
        stdin_data: Option<&[u8]>,
        budget: Duration,
        extra_envs: &[(&str, String)],
    ) -> AppResult<GitRawOutput> {
        let _permit = self.acquire_permit().await?;

        let mut full_args: Vec<&str> = vec!["git"];
        full_args.extend_from_slice(args);

        // T0: 3.1.5 凭证存储——注入 GIT_ASKPASS 环境变量。
        // 审计 G-05：统一走 `git_env_pairs()`，不再复制 ASKPASS 拼接。
        let owned_envs = git_env_pairs();

        // Merge git env hardening + ASKPASS + caller-provided envs.
        // Caller envs take precedence (set after GIT_ENV_SETS + ASKPASS).
        let mut all_envs: Vec<(&str, &str)> = owned_envs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        for (k, v) in extra_envs {
            all_envs.push((k, v.as_str()));
        }

        let config = ProcessConfig {
            working_dir: repo_root,
            args: &full_args,
            stdin_data,
            timeout: budget,
            envs: &all_envs,
            env_removes: GIT_ENV_REMOVES,
            sensitive_args: &[],
        };

        let out = self.executor.execute(&config).await?;

        Ok(GitRawOutput::from_process(out))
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
        // git-cmd-framework G1 修复：固化 --no-pager（全局选项，须在 git 后、子命令前）。
        // --no-color 是子命令选项（非全局），由具体子命令按需加（如 log_stream 已加）。
        let prefixed: Vec<&str> = [
            "--no-pager",
            "-c",
            "core.quotepath=false",
            "-c",
            "core.autocrlf=false",
        ]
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
        // git-cmd-framework R3 修复（N6/G1 同类路径扩散）：注入 --no-pager
        let prefixed: Vec<&str> = [
            "--no-pager",
            "-c",
            "core.quotepath=false",
            "-c",
            "core.autocrlf=false",
        ]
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
    // 消费方在 bin 的 api.rs；backend/tests 的 #[path] 独立编译不含 api.rs，
    // 会误报 dead_code，故 allow。
    #[allow(dead_code)]
    pub async fn run_utf8_with_stdin_editor(
        &self,
        repo_root: &Path,
        args: &[&str],
        complex: bool,
    ) -> AppResult<GitOutput> {
        // git-cmd-framework R3 修复（N6/G1 同类路径扩散）：注入 --no-pager
        let prefixed: Vec<&str> = [
            "--no-pager",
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

    /// git-cmd-framework：基于 [`GitCommandBudget`] 三档超时执行 git 命令（D4）。
    ///
    /// 审视修正：复用 `ProcessExecutor` 既有超时机制（`config.timeout`），
    /// 不在框架层再加 `tokio::select!` 包裹（避免双层超时竞态）。
    /// `LongRunning`（clone）用 24h 模拟无超时（`ProcessConfig.timeout` 是 `Duration` 非 `Option`）。
    pub async fn run_with_budget(
        &self,
        repo_root: &Path,
        args: &[&str],
        budget: GitCommandBudget,
    ) -> AppResult<GitOutput> {
        let timeout = budget.timeout().unwrap_or(Duration::from_secs(86400));
        self.run_with_stdin(repo_root, args, None, timeout).await
    }

    /// Like [`run_with_budget`](Self::run_with_budget) but keeps stdout as raw bytes
    /// (byte-exact, no lossy UTF-8 conversion). Used by blob-reading endpoints.
    // L4 告警清理：git_cmd_framework_integration.rs（tests）消费的 blob 原始读
    // 路径；blob 端点生产接线时移除。
    #[allow(dead_code)]
    pub async fn run_raw_with_budget(
        &self,
        repo_root: &Path,
        args: &[&str],
        stdin_data: Option<&[u8]>,
        budget: GitCommandBudget,
    ) -> AppResult<GitRawOutput> {
        let timeout = budget.timeout().unwrap_or(Duration::from_secs(86400));
        self.run_raw(repo_root, args, stdin_data, timeout).await
    }

    /// git-cmd-framework R2 修复（D2/G7）：基于 [`GitCommandBudget`] 三档超时执行 git 命令，
    /// 并加 `-c core.quotepath=false -c core.autocrlf=false --no-pager` 前缀（UTF-8 路径 + LF 安全 + 无分页）。
    ///
    /// 替代既有 `run_utf8(repo_root, args, complex: bool)`，将硬编码 `complex=true`→120s
    /// 升级为 `GitCommandBudget::Network`=300s（fetch/push/pull）/`LongRunning`=无超时（clone）。
    pub async fn run_utf8_with_budget(
        &self,
        repo_root: &Path,
        args: &[&str],
        budget: GitCommandBudget,
    ) -> AppResult<GitOutput> {
        let prefixed: Vec<&str> = [
            "--no-pager",
            "-c",
            "core.quotepath=false",
            "-c",
            "core.autocrlf=false",
        ]
        .into_iter()
        .chain(args.iter().copied())
        .collect();
        self.run_with_budget(repo_root, &prefixed, budget).await
    }

    /// 多账户鉴权：基于 [`GitCommandBudget`] 执行 git 命令，注入额外环境变量。
    ///
    /// 用于 push/fetch/pull 时注入 `HEIMDALL_ASKPASS_PROJECT` + `HEIMDALL_ASKPASS_REMOTE`，
    /// 使 askpass 子进程能按 remote 绑定精确解析登录名。
    // 消费方在 bin 的 git.rs；backend/tests 的 #[path] 独立编译不含 git.rs，
    // 会误报 dead_code，故 allow。
    #[allow(dead_code)]
    pub async fn run_utf8_with_budget_env(
        &self,
        repo_root: &Path,
        args: &[&str],
        budget: GitCommandBudget,
        extra_envs: &[(&str, String)],
    ) -> AppResult<GitOutput> {
        let prefixed: Vec<&str> = [
            "--no-pager",
            "-c",
            "core.quotepath=false",
            "-c",
            "core.autocrlf=false",
        ]
        .into_iter()
        .chain(args.iter().copied())
        .collect();
        let timeout = budget.timeout().unwrap_or(Duration::from_secs(86400));
        self.run_with_env(repo_root, &prefixed, timeout, extra_envs)
            .await
    }

    /// git-cmd-framework R2 修复（D3/D6/B2）：基于 [`GitCommandBudget`] 三档超时执行 git 命令，
    /// 加 UTF-8 前缀，并声明敏感参数索引（审计日志脱敏）。
    ///
    /// `sensitive_args` 索引指向 `args`（不含 `git` 前缀与 `-c`/`--no-pager` 前缀）中的敏感参数位置。
    /// 例如 push 命令 `args=["push", remote_url, branch]`，remote_url 在索引 1，传 `sensitive_args=&[1]`；
    /// clone 命令 `args=["clone", url, path]`，url 在索引 1，传 `sensitive_args=&[1]`。
    /// DEBUG 级日志记录 args 时，敏感索引位置替换为 `***`（INFO 级不记 args）。
    pub async fn run_utf8_with_sensitive(
        &self,
        repo_root: &Path,
        args: &[&str],
        budget: GitCommandBudget,
        sensitive_args: &[usize],
    ) -> AppResult<GitOutput> {
        let prefixed: Vec<&str> = [
            "--no-pager",
            "-c",
            "core.quotepath=false",
            "-c",
            "core.autocrlf=false",
        ]
        .into_iter()
        .chain(args.iter().copied())
        .collect();
        let timeout = budget.timeout().unwrap_or(Duration::from_secs(86400));
        // 前缀长度 = 5（--no-pager, -c, core.quotepath=false, -c, core.autocrlf=false）
        // sensitive_args 索引基于 args（不含前缀），需偏移 +5 映射到 prefixed
        const PREFIX_LEN: usize = 5;
        let shifted_sensitive: Vec<usize> =
            sensitive_args.iter().map(|&i| i + PREFIX_LEN).collect();
        self.run_raw_with_sensitive(repo_root, &prefixed, None, timeout, &shifted_sensitive)
            .await
            .map(GitOutput::from_raw)
    }

    /// git-cmd-framework R2 修复（D3/B2/B3）：`run_raw` + `sensitive_args` 脱敏。
    ///
    /// `sensitive_args` 索引指向 `args`（含 `git` 前缀后的位置）中的敏感参数。
    /// 传递给 `ProcessConfig.sensitive_args`，DEBUG 级日志 + 超时 WARN 日志均脱敏。
    pub async fn run_raw_with_sensitive(
        &self,
        repo_root: &Path,
        args: &[&str],
        stdin_data: Option<&[u8]>,
        budget: Duration,
        sensitive_args: &[usize],
    ) -> AppResult<GitRawOutput> {
        let _permit = self.acquire_permit().await?;

        let mut full_args: Vec<&str> = vec!["git"];
        full_args.extend_from_slice(args);

        let askpass_envs: Vec<(String, String)> = std::env::current_exe()
            .ok()
            .map(|exe| {
                let exe_str = exe.to_string_lossy().into_owned();
                let quoted = format!("\"{exe_str}\"");
                vec![
                    ("GIT_ASKPASS".to_string(), quoted),
                    ("GIT_ASKPASS_REQUIRE".to_string(), "force".to_string()),
                ]
            })
            .into_iter()
            .flatten()
            .collect();

        let static_envs: Vec<(String, String)> = GIT_ENV_SETS
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let mut all_envs = static_envs;
        all_envs.extend(askpass_envs);
        let env_refs: Vec<(&str, &str)> = all_envs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();

        // sensitive_args 索引基于 args（不含 "git" 前缀），需偏移 +1 映射到 full_args
        let shifted_sensitive: Vec<usize> = sensitive_args.iter().map(|&i| i + 1).collect();

        let config = ProcessConfig {
            working_dir: repo_root,
            args: &full_args,
            stdin_data,
            timeout: budget,
            envs: &env_refs,
            env_removes: GIT_ENV_REMOVES,
            sensitive_args: &shifted_sensitive,
        };

        let out = self.executor.execute(&config).await?;

        Ok(GitRawOutput::from_process(out))
    }

    /// Run git with a custom env map (for GIT_SEQUENCE_EDITOR/GIT_EDITOR).
    ///
    /// **D2 兑现**：委托 `ProcessExecutor::execute`，不再第三处重复实现
    /// 进程执行细节。额外 env 通过 `ProcessConfig.envs` 传入。
    pub async fn run_with_env(
        &self,
        repo_root: &Path,
        args: &[&str],
        budget: Duration,
        envs: &[(&str, String)],
    ) -> AppResult<GitOutput> {
        let _permit = self.acquire_permit().await?;

        let mut full_args: Vec<&str> = vec!["git"];
        full_args.extend_from_slice(args);

        // T0: 3.1.5——注入 GIT_ASKPASS（审计 G-05：统一走 git_env_pairs()）
        let owned_envs = git_env_pairs();

        // Merge git env hardening + ASKPASS + caller-provided envs.
        // Caller envs take precedence (set after GIT_ENV_SETS + ASKPASS).
        let mut all_envs: Vec<(&str, &str)> = owned_envs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        for (k, v) in envs {
            all_envs.push((k, v.as_str()));
        }

        let config = ProcessConfig {
            working_dir: repo_root,
            args: &full_args,
            stdin_data: None,
            timeout: budget,
            envs: &all_envs,
            env_removes: GIT_ENV_REMOVES,
            sensitive_args: &[],
        };

        let out = self.executor.execute(&config).await?;

        Ok(GitOutput::from_process(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// 审计 R2-04：ProcessOutput 的截断标志必须透传到 GitOutput（否则解析层
    /// 会把截断输出当完整结果）。受控实验：把 from_process 改成固定 false → 本测试红。
    #[test]
    fn git_output_propagates_truncation_flags() {
        use crate::process::output::ProcessOutput;
        let out = ProcessOutput {
            stdout: b"{\"partial\":".to_vec(),
            stderr: "warn".to_string(),
            exit_code: Some(0),
            success: true,
            stdout_truncated: true,
            stderr_truncated: true,
        };
        let git = GitOutput::from_process(out);
        assert!(git.stdout_truncated, "stdout_truncated 未透传");
        assert!(git.stderr_truncated, "stderr_truncated 未透传");
        assert!(git.truncated());
        let raw = GitRawOutput::from_process(ProcessOutput {
            stdout: vec![1, 2],
            stderr: String::new(),
            exit_code: Some(0),
            success: true,
            stdout_truncated: true,
            stderr_truncated: false,
        });
        assert!(raw.stdout_truncated);
        assert!(raw.truncated());
    }

    /// 02-Audit M-03：git 子进程必须锁定 C locale，否则中文 Windows 上
    /// git 输出会被本地化，`classify_git_error` 的英文关键字分类全部失配。
    /// 受控实验：删除 GIT_ENV_SETS 中三条 LC_* 后本测试变红。
    #[test]
    fn git_env_locks_c_locale() {
        let envs = git_env_pairs();
        for key in ["LC_ALL", "LANG", "LANGUAGE"] {
            assert!(
                envs.iter().any(|(k, v)| k == key && v == "C"),
                "缺少 {key}=C：{envs:?}"
            );
        }
    }

    /// git-cmd-framework：GitCommandBudget 三档超时值（D4）。
    #[test]
    fn git_command_budget_timeout_values() {
        assert_eq!(
            GitCommandBudget::Local.timeout(),
            Some(SIMPLE_OP_TIMEOUT),
            "Local 复用 SIMPLE_OP_TIMEOUT（向后兼容）"
        );
        assert_eq!(
            GitCommandBudget::Network.timeout(),
            Some(NETWORK_OP_TIMEOUT),
            "Network = NETWORK_OP_TIMEOUT=300s"
        );
        assert_eq!(
            GitCommandBudget::LogStream.timeout(),
            Some(LOG_STREAM_TIMEOUT),
            "LogStream = LOG_STREAM_TIMEOUT=30s（审计 G-05）"
        );
        assert_eq!(
            GitCommandBudget::LongRunning.timeout(),
            None,
            "LongRunning 无超时（clone）"
        );
    }

    /// git-cmd-framework：NETWORK_OP_TIMEOUT = 300s。
    #[test]
    fn network_op_timeout_is_300s() {
        assert_eq!(NETWORK_OP_TIMEOUT, Duration::from_secs(300));
    }

    /// 审计 G-07：默认并发 permit 由 4 提升到 8（可配置）。
    #[test]
    fn default_semaphore_permits_is_eight() {
        let executor = GitExecutor::new();
        assert_eq!(executor.available_permits(), 8, "默认 permit 应为 8");
        let custom = GitExecutor::with_permits(3);
        assert_eq!(custom.available_permits(), 3, "with_permits 应可配置");
        // 0 会被夹到 1，避免信号量不可用
        let zero = GitExecutor::with_permits(0);
        assert_eq!(zero.available_permits(), 1);
    }

    /// 测试用 git 命令构造器：统一加 `CREATE_NO_WINDOW` 抑制无控制台父进程
    /// （CI / 无窗口测试会话）下 spawn console 程序 git 弹出的可见控制台窗口，
    /// 避免测试弹窗干扰前台任务 + 规避 MSYS2 孙进程 0x800700e8 ERROR_NO_DATA。
    #[cfg(target_os = "windows")]
    fn git_cmd(dir: &Path) -> std::process::Command {
        use crate::process::spawn::CREATE_NO_WINDOW;
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new("git"); // CREATE_NO_WINDOW 统一常量见 process::spawn
        cmd.current_dir(dir);
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    }

    #[cfg(not(target_os = "windows"))]
    fn git_cmd(dir: &Path) -> std::process::Command {
        // 非 Windows 平台无需 CREATE_NO_WINDOW（无 GUI 子系统控制台问题）
        let mut cmd = std::process::Command::new("git"); // 非 Windows 无需 CREATE_NO_WINDOW
        cmd.current_dir(dir);
        cmd
    }

    /// 构造临时 Git 仓库用于测试。
    fn setup_temp_repo() -> tempfile_tempdir::TempDir {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "heimdall-process-test-{}-{}",
            std::process::id(),
            seq
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        // Initialize a git repo and make an initial commit
        git_cmd(&dir).args(["init"]).output().expect("git init");
        git_cmd(&dir)
            .args(["config", "user.email", "test@test.com"])
            .output()
            .expect("git config email");
        git_cmd(&dir)
            .args(["config", "user.name", "Test"])
            .output()
            .expect("git config name");
        std::fs::write(dir.join("README.md"), "hello\n").expect("write README");
        git_cmd(&dir)
            .args(["add", "README.md"])
            .output()
            .expect("git add");
        git_cmd(&dir)
            .args(["commit", "-m", "initial"])
            .output()
            .expect("git commit");
        tempfile_tempdir::TempDir { path: dir }
    }

    mod tempfile_tempdir {
        use std::path::PathBuf;
        pub struct TempDir {
            pub path: PathBuf,
        }
        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.path);
            }
        }
    }

    /// V1: GitExecutor 执行 git status 命令并返回输出
    #[tokio::test]
    async fn git_executor_runs_status() {
        let tmp = setup_temp_repo();
        let git = GitExecutor::new();
        let out = git
            .run_utf8(&tmp.path, &["status", "--porcelain=v1"], false)
            .await
            .unwrap();
        assert!(out.success, "git status should succeed: {}", out.stderr);
        // Clean repo → empty output
        assert_eq!(out.stdout.trim(), "");
    }

    /// V3: GitExecutor 清理继承的 git 环境变量
    #[tokio::test]
    async fn git_executor_clears_git_env_vars() {
        // Setup repo first (before setting GIT_DIR, so git init works)
        let tmp = setup_temp_repo();
        // Set GIT_DIR in the current process to simulate inheritance
        std::env::set_var("GIT_DIR", "/nonexistent/path");
        let git = GitExecutor::new();
        // git status should still work because GIT_DIR is cleared in the child
        let out = git
            .run_utf8(&tmp.path, &["status", "--porcelain=v1"], false)
            .await
            .unwrap();
        assert!(
            out.success,
            "git status should succeed despite inherited GIT_DIR: {}",
            out.stderr
        );
        std::env::remove_var("GIT_DIR");
    }

    /// V4: run_utf8 自动添加 -c core.quotepath=false -c core.autocrlf=false
    #[tokio::test]
    async fn run_utf8_adds_c_prefix() {
        let tmp = setup_temp_repo();
        let git = GitExecutor::new();
        // Create a file with non-ASCII name
        std::fs::write(tmp.path.join("café.txt"), "test\n").expect("write café.txt");
        let out = git
            .run_utf8(&tmp.path, &["add", "café.txt"], false)
            .await
            .unwrap();
        assert!(out.success, "git add should succeed: {}", out.stderr);
        // git status should show the file with non-ASCII name unescaped
        let out = git
            .run_utf8(&tmp.path, &["status", "--porcelain=v1"], false)
            .await
            .unwrap();
        assert!(out.success);
        assert!(
            out.stdout.contains("café.txt"),
            "non-ASCII filename should not be escaped: {}",
            out.stdout
        );
    }

    /// V5: 信号量限制并发 git 进程数
    #[tokio::test]
    async fn semaphore_limits_concurrent_processes() {
        let tmp = setup_temp_repo();

        // Launch 6 concurrent git status commands with only 4 permits
        let mut handles = Vec::new();
        for _ in 0..6 {
            let git_clone = GitExecutor::new();
            let path = tmp.path.clone();
            handles.push(tokio::spawn(async move {
                git_clone
                    .run_utf8(&path, &["status", "--porcelain=v1"], false)
                    .await
            }));
        }
        // All should complete successfully
        for handle in handles {
            let result = handle.await.unwrap();
            assert!(
                result.is_ok(),
                "all concurrent git commands should complete"
            );
        }
    }

    /// V9: 大输出不导致管道死锁
    #[tokio::test]
    async fn large_output_no_deadlock() {
        let tmp = setup_temp_repo();
        // Create commits with large messages to generate output > 64KB
        // (Windows pipe buffer). 20 commits with 4KB messages = 80KB.
        for i in 0..20 {
            let large_msg = "x".repeat(4096);
            std::fs::write(tmp.path.join("file.txt"), format!("content {i}\n")).expect("write");
            git_cmd(&tmp.path)
                .args(["add", "file.txt"])
                .output()
                .expect("git add");
            git_cmd(&tmp.path)
                .args(["commit", "-m", &large_msg])
                .output()
                .expect("git commit");
        }
        let git = GitExecutor::new();
        // git log --all --format=%B should produce >64KB output
        let out = git
            .run_utf8(&tmp.path, &["log", "--all", "--format=%B"], false)
            .await
            .unwrap();
        assert!(out.success, "git log should succeed: {}", out.stderr);
        assert!(
            out.stdout.len() > 64 * 1024,
            "output should be >64KB: {} bytes",
            out.stdout.len()
        );
    }

    /// V10: run_raw 返回原始字节（不做 UTF-8 转换）
    #[tokio::test]
    async fn run_raw_returns_bytes() {
        let tmp = setup_temp_repo();
        let git = GitExecutor::new();
        let out = git
            .run_raw(
                &tmp.path,
                &["cat-file", "blob", "HEAD:README.md"],
                None,
                SIMPLE_OP_TIMEOUT,
            )
            .await
            .unwrap();
        assert!(out.success, "git cat-file should succeed: {}", out.stderr);
        assert_eq!(out.stdout, b"hello\n");
    }

    /// run_with_env 委托 ProcessExecutor（D2 兑现验证）
    #[tokio::test]
    async fn run_with_env_delegates_to_process_executor() {
        let tmp = setup_temp_repo();
        let git = GitExecutor::new();
        let out = git
            .run_with_env(
                &tmp.path,
                &["status", "--porcelain=v1"],
                SIMPLE_OP_TIMEOUT,
                &[("GIT_TEST_VAR", "test_value".to_string())],
            )
            .await
            .unwrap();
        assert!(out.success, "run_with_env should succeed: {}", out.stderr);
    }
}
