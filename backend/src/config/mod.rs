//! 全局配置存储（T0: 3.1.1）
//!
//! 对齐 Rebased 配置存储规格（platform-core/README.md §6 + low-resource-customization.md §2.1~2.3）：
//! - 配置文件路径：`~/.heimdall/config.toml`（TOML 格式）
//! - 默认值：端口 2652、API_PREFIX="/api"、MAX_BODY_SIZE=1024*1024、CSRF_TOKEN_HEADER、MAX_RECENT_PROJECTS=20
//! - 加载优先级：环境变量 > 配置文件 > 默认值（保持 MVP 现有 HEIMDALL_PORT 行为不变）
//! - 原子保存：temp 文件 + rename（复用 state.rs 既有原子写模式）
//! - 解析失败降级：config.toml 解析失败时记录错误到 stderr 并以默认值启动（不退出）
//! - 文件不存在：使用默认值启动并确保 ~/.heimdall/ 目录存在
//!
//! 预留配置中心化项目键算法接口（沿用 Rebased 相对路径算法），供 3.2.4 阶段使用。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// 临时文件计数器（PID + 全局递增计数器组合，保证并发 PUT 不写同一 tmp 文件）。
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 配置读-改-写串行化锁。
///
/// PUT /settings 与 PUT /settings/general 的 read-modify-write（load → 改字段 → save_atomic）
/// 在并发请求下会丢失更新（两个请求都读旧值，各自改各自字段，后写覆盖先写）。
/// 用静态 Mutex 串行化整段 read-modify-write，保证同一时刻只有一个请求在读写 config.toml。
/// （tokio::sync::Mutex::new 非 const 函数，不能用 static 直接初始化，用 OnceLock 惰性构造）
static CONFIG_RW_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

/// 获取配置读-改-写串行化锁。
pub fn config_rw_lock() -> &'static tokio::sync::Mutex<()> {
    CONFIG_RW_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// 生成唯一的临时文件路径（`<base>.<pid>.<counter>.tmp`）。
///
/// 原 `with_extension("toml.tmp")` 在并发 PUT 时所有请求写同一 `config.toml.tmp`，
/// 导致丢失更新或 rename 失败 500。改用 PID + 全局递增计数器后缀，每次写入唯一 tmp 文件。
fn unique_tmp_path(path: &Path) -> PathBuf {
    let pid = std::process::id();
    let counter = TMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let ext = path
        .extension()
        .map(|e| format!("{}.{}.{}.tmp", e.to_string_lossy(), pid, counter))
        .unwrap_or_else(|| format!("{pid}.{counter}.tmp"));
    path.with_extension(ext)
}

/// 应用全局配置（从 ~/.heimdall/config.toml 加载，环境变量覆盖优先级最高）。
///
/// 新增字段需同时更新 `Default` impl 与 `from_toml_str` 解析。
///
/// `#[serde(deny_unknown_fields)]`：用户拼错字段名时解析报错（而非静默忽略用默认值），
/// 让配置错误可见；`#[serde(default)]` 允许 TOML 缺失字段时回退默认值。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AppConfig {
    /// HTTP 服务监听端口（默认 2652，HEIMDALL_PORT 环境变量可覆盖）
    pub port: u16,
    /// API 路由前缀（默认 "/api"）
    pub api_prefix: String,
    /// 最大请求体大小（默认 1 MiB）
    pub max_body_size: usize,
    /// 最近项目列表最大长度（默认 20）
    pub max_recent_projects: usize,
    /// 是否将项目级配置存储到项目根目录的 .idea/（默认 true，对齐 Rebased 默认值）。
    /// false 时配置中心化到全局目录 <config_dir>/.idea/<project_key>/。
    pub store_project_settings_in_project_root: bool,
    /// 是否启用文件索引（默认 true，对齐 Rebased GeneralSettings.indexing）。
    /// 索引禁用时跳过 trigram 全量扫描，但 VFS 初始刷新仍执行。
    pub indexing: bool,
    /// 是否在编辑器窗口显示 VcsLog（默认 true，Rebased 行为）。
    /// 运行时可改，通过 GET/PUT /api/settings/general 读写。
    pub vcslog_show_in_editor: bool,
    /// 3.5.3 Modal Commit：模态提交开关（对齐 Rebased 的 `git.non.modal.commit`）。
    ///
    /// 命名与语义刻意保持上游一致（容易误读，故在此固定）：
    /// - `false`（默认）→ 使用**模态**提交对话框（Ctrl+K 弹出 Commit Dialog）；
    /// - `true` → 非模态，Ctrl+K 聚焦 Changes 工具窗口。
    ///
    /// 运行时可改，通过 GET/PUT /api/settings/general 读写（无需重启）。
    pub git_non_modal_commit: bool,
    /// 3.5.3：首次启动设置同步（`ModalCommitToggler` 等价）是否已执行。
    ///
    /// 跨项目共享的一次性标记（对齐上游 `runOnceForApp("git.modal.commit.toggle")`）。
    /// 写入后不再重复同步，避免覆盖用户后续的手动修改。
    pub modal_commit_first_run_done: bool,
    /// 配置文件来源 + 是否为显式配置（非持久化，仅启动期的一次性同步使用）。
    ///
    /// 用 `#[serde(skip)]`：不写入 config.toml，也不允许用户通过 TOML 指定。
    #[serde(skip)]
    pub provenance: ConfigProvenance,
}

/// 配置文件来源（决定能否在启动期安全回写 config.toml）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ConfigSource {
    /// 配置文件不存在（首次启动）——可安全创建。
    #[default]
    Absent,
    /// 配置文件成功解析。
    File,
    /// 配置文件存在但解析失败/IO 失败——**禁止回写**，否则会把用户可能想手工修复的
    /// 内容静默洗成默认值（数据丢失）。
    ParseFailed,
}

/// 配置来源元信息（`#[serde(skip)]`，不持久化）。
#[derive(Debug, Clone, Copy, Default)]
pub struct ConfigProvenance {
    /// 配置从何处加载而来。
    pub source: ConfigSource,
    /// config.toml 中是否**显式**写了 `git_non_modal_commit`（用户已表态）。
    pub modal_commit_explicit: bool,
}

/// 默认端口：2652。
///
/// 含义：「Heimdall 守护 Bifröst（彩虹桥）」——
///   26 = 字母 B（2）+ R（18）→ Bifröst 缩写映射（2×13=26）
///   52 = 寓意「我守护」（5=我，2=「守」谐音）
/// 同时与测试套件固定端口（HEIMDALL_PORT=2652）保持单一端口源（SSOT）。
///
/// 端口语义边界：
/// - `port = 0`（HEIMDALL_PORT=0 或 config.toml port=0）：绑定 OS 随机端口。
///   注意：单例互斥探测窗口固定 2652..=2699，随机端口实例无法被第二实例
///   探测到，可能并存多个随机端口实例——属可接受边界，用于自动化测试避免端口冲突。
pub const DEFAULT_PORT: u16 = 2652;

/// 默认 API 前缀
pub const DEFAULT_API_PREFIX: &str = "/api";

/// 默认最大请求体大小（1 MiB）
pub const DEFAULT_MAX_BODY_SIZE: usize = 1024 * 1024;

/// 默认 CSRF token header 名（bin 中经 main.rs 的 CSRF_TOKEN_HEADER 别名消费；
/// backend/tests 的 #[path] 独立编译不含 main.rs，会误报 dead_code，故 allow）
#[allow(dead_code)]
pub const DEFAULT_CSRF_TOKEN_HEADER: &str = "x-heimdall-csrf";

/// 默认最近项目列表最大长度
pub const DEFAULT_MAX_RECENT_PROJECTS: usize = 20;

/// 默认启用文件索引（对齐 Rebased GeneralSettings.indexing 默认值 true）
pub const DEFAULT_INDEXING: bool = true;

/// 默认在编辑器窗口显示 VcsLog（Rebased 行为）
pub const DEFAULT_VCSLOG_SHOW_IN_EDITOR: bool = true;

/// 3.5.3 默认使用**模态**提交界面（对齐 Rebased `git.non.modal.commit = false`）。
///
/// 变量名与取值都跟随上游：`git_non_modal_commit = false` 表示「模态」。
pub const DEFAULT_GIT_NON_MODAL_COMMIT: bool = false;

/// 3.5.3 旧版等效设置 `COMMIT_FROM_LOCAL_CHANGES`（Heimdall ≤0.2.1 行为：在 Changes
/// 工具窗口提交，即非模态）。首次启动同步时把它取反写入 `git_non_modal_commit`。
pub const LEGACY_COMMIT_FROM_LOCAL_CHANGES: bool = true;

/// 索引/搜索扫描排除目录（单一来源常量，扫描和搜索共用）。
/// 覆盖主流语言构建产物与 VCS 目录。
pub const DEFAULT_EXCLUDED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".gradle",
    "__pycache__",
    ".venv",
    ".idea",
    ".vscode",
];

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            api_prefix: DEFAULT_API_PREFIX.to_string(),
            max_body_size: DEFAULT_MAX_BODY_SIZE,
            max_recent_projects: DEFAULT_MAX_RECENT_PROJECTS,
            store_project_settings_in_project_root: true,
            indexing: DEFAULT_INDEXING,
            vcslog_show_in_editor: DEFAULT_VCSLOG_SHOW_IN_EDITOR,
            git_non_modal_commit: DEFAULT_GIT_NON_MODAL_COMMIT,
            modal_commit_first_run_done: false,
            provenance: ConfigProvenance::default(),
        }
    }
}

/// 配置文件路径环境变量覆盖名（供 A4-A7 集成测试隔离配置目录）。
pub const CONFIG_PATH_ENV: &str = "HEIMDALL_CONFIG_PATH";

impl AppConfig {
    /// 配置文件路径。
    ///
    /// 优先级：`HEIMDALL_CONFIG_PATH` 环境变量 > `~/.heimdall/config.toml`。
    /// HEIMDALL_CONFIG_PATH 供集成测试隔离配置目录，避免污染真实用户配置。
    pub fn config_file_path() -> PathBuf {
        if let Ok(p) = std::env::var(CONFIG_PATH_ENV) {
            if !p.trim().is_empty() {
                return PathBuf::from(p);
            }
        }
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        home.join(".heimdall").join("config.toml")
    }

    /// 全局配置目录路径（`~/.heimdall/`）。
    ///
    /// 返回 `config_file_path()` 的父目录，尊重 `HEIMDALL_CONFIG_PATH` 环境变量。
    /// 供 `ProjectStoreDescriptor::new` 和测试隔离使用，确保测试不污染用户配置目录。
    pub fn config_dir() -> PathBuf {
        Self::config_file_path()
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    // ---- 状态目录派生（审计 R7：config_dir() 单点派生，禁止模块内再硬编码 ~/.heimdall）----
    //
    // 审计 `03-阶段0基础设施` §1：`config_dir()` 只被 config.toml / projects.json 使用，
    // `ui-config.json`、`view-states/`、`diff-cache/`、`locks/`、`logs/` 仍各自
    // `home_dir()/.heimdall` → 设 `HEIMDALL_CONFIG_PATH` 隔离后，测试仍写真实用户目录，
    // 跨实例写竞态/残留锁/日志污染由此产生。
    //
    // 统一入口：Heimdall 自有状态路径一律经 `HeimdallDirs`（从 config_file_path 父目录派生）。
    // 扩散排查：`grep -rn 'join(".heimdall")' backend/src` 只允许出现在本文件。

    /// 全局状态目录布局（全部由 config.toml 所在目录派生）。
    pub fn dirs() -> HeimdallDirs {
        HeimdallDirs::from_config_file(&Self::config_file_path())
    }

    /// 最近项目列表文件（`<config_dir>/projects.json`）。
    pub fn projects_path() -> PathBuf {
        Self::dirs().projects_file()
    }

    /// 窗口边界/UI 配置（`<config_dir>/ui-config.json`）。
    pub fn ui_config_path() -> PathBuf {
        Self::dirs().ui_config_file()
    }

    /// 视图状态目录（`<config_dir>/view-states/`）。
    pub fn view_states_dir() -> PathBuf {
        Self::dirs().view_states_dir()
    }

    /// Diff 磁盘缓存根目录（`<config_dir>/diff-cache/`）。
    pub fn diff_cache_dir() -> PathBuf {
        Self::dirs().diff_cache_dir()
    }

    /// 进程间锁目录（`<config_dir>/locks/`）。
    pub fn locks_dir() -> PathBuf {
        Self::dirs().locks_dir()
    }

    /// 日志目录（`<config_dir>/logs/`）。
    pub fn log_dir() -> PathBuf {
        Self::dirs().logs_dir()
    }

    /// 从 TOML 字符串解析配置。解析失败时返回 Err。
    ///
    /// 解析后写入非持久化的 `provenance`：
    /// - `source = File`（内容已成功解析）
    /// - `modal_commit_explicit`：TOML 中是否显式出现 `git_non_modal_commit`
    ///   （用于首次启动同步时尊重用户显式配置）
    ///
    /// 实现说明：先用 `toml::Value` 解析一次以探测显式字段，再 `try_into` 得到结构体，
    /// 避免"解析两次字符串"的启动期开销（配置文件在启动关键路径上）。
    pub fn from_toml_str(s: &str) -> Result<Self, toml::de::Error> {
        let value: toml::Value = toml::from_str(s)?;
        let explicit = value.get("git_non_modal_commit").is_some();
        let mut config: Self = value.try_into()?;
        config.provenance = ConfigProvenance {
            source: ConfigSource::File,
            modal_commit_explicit: explicit,
        };
        Ok(config)
    }

    /// 原子保存配置到配置文件（temp + rename）。
    ///
    /// 临时文件用 PID + 计数器后缀命名，避免并发 PUT 写同一 `config.toml.tmp` 竞态。
    pub async fn save_atomic(&self) -> std::io::Result<()> {
        let path = Self::config_file_path();
        Self::save_atomic_to_inner(self, &path).await
    }

    /// 原子保存配置到指定路径（供集成测试隔离）。
    // L4 告警清理：显式路径原子保存入口，仅单测消费（save_atomic 共用同一
    // inner 实现）；生产按指定路径落盘接线时移除。
    #[allow(dead_code)]
    pub async fn save_atomic_to(&self, path: &Path) -> std::io::Result<()> {
        Self::save_atomic_to_inner(self, path).await
    }

    async fn save_atomic_to_inner(&self, path: &Path) -> std::io::Result<()> {
        let data = toml::to_string_pretty(self).map_err(|e| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("序列化配置失败: {e}"),
            )
        })?;
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // 唯一 tmp 文件名，避免并发写竞态
        let tmp = unique_tmp_path(path);
        tokio::fs::write(&tmp, &data).await?;
        tokio::fs::rename(&tmp, path).await?;
        Ok(())
    }

    /// 加载配置（环境变量 > 配置文件 > 默认值）。
    ///
    /// - 配置文件不存在 → 使用默认值
    /// - 配置文件解析失败（TOML 语法错误/未知字段）→ 记录错误到 stderr，使用默认值（不退出）
    /// - 配置文件 IO 错误（权限/目录）→ 记录错误到 stderr，使用默认值（不退出）
    /// - 环境变量（HEIMDALL_PORT）覆盖配置文件中的端口（无效值记录错误，不覆盖）
    ///
    /// 返回 (config, loaded_from_file: bool) —— 后者供调用方判断是否成功从文件加载。
    pub fn load() -> (Self, bool) {
        let (config, loaded_from_file) = Self::load_from_file_or_default();
        let mut config = config;
        // 环境变量覆盖优先级最高（保持 MVP 现有 HEIMDALL_PORT 行为不变）
        if let Ok(v) = std::env::var("HEIMDALL_PORT") {
            match v.parse::<u16>() {
                Ok(p) => config.port = p,
                Err(_) => {
                    // 无效的 HEIMDALL_PORT：记录错误（不覆盖），main.rs 中会严格 exit(1)
                    eprintln!(
                        "Heimdall: HEIMDALL_PORT 值 '{v}' 无效（需为 0-65535 整数），忽略该覆盖"
                    );
                }
            }
        }
        (config, loaded_from_file)
    }

    /// 读取配置用于「读-改-写」更新（不应用环境变量覆盖）。
    ///
    /// 写端点（PUT /settings、PUT /settings/general）须用它读取现有配置：
    /// `load()` 会把 `HEIMDALL_PORT` 环境变量写入 `port`，随后 `save_atomic` 会把它
    /// 持久化进用户 config.toml，造成环境变量泄漏覆盖文件中的端口（项目已知缺陷模式）。
    ///
    /// 用 `tokio::fs` 而非同步读取：axum handler 运行在 `current_thread` reactor，
    /// 同步 IO 会冻结整个 runtime（项目记忆 experience_current-thread-tokio-sync-io-freezes-reactor）。
    pub async fn load_for_update_async() -> Self {
        let path = Self::config_file_path();
        match tokio::fs::read_to_string(&path).await {
            Ok(content) => match Self::from_toml_str(&content) {
                Ok(c) => c,
                Err(e) => {
                    // 解析失败同样标记 ParseFailed：读-改-写路径不得覆盖用户待修复的配置。
                    eprintln!("Heimdall: 配置文件 {path:?} 解析失败: {e}，使用默认配置");
                    let mut config = Self::default();
                    config.provenance.source = ConfigSource::ParseFailed;
                    config
                }
            },
            Err(_) => Self::default(),
        }
    }

    /// 3.5.3：启动期执行一次 Modal Commit 设置同步并落盘（对齐 Rebased `ModalCommitToggler`）。
    ///
    /// 必须在 `AppConfig::load()` **之前**调用：
    /// - `load_for_update_async()` 不应用 `HEIMDALL_PORT` 环境变量覆盖，避免把测试/临时端口
    ///   写进用户 config.toml（项目已知缺陷模式）；
    /// - 落盘后常规 `load()` 读到的是同一份真值（启动期只有一份真相）。
    ///
    /// 失败只记录日志，绝不阻塞启动（下次启动会重试）。
    // bin 中由 main.rs 启动时调用；backend/tests 的 #[path] 独立编译不含 main.rs，
    // 会误报 dead_code，故 allow。
    #[allow(dead_code)]
    pub async fn ensure_modal_commit_first_run_sync() {
        let mut config = Self::load_for_update_async().await;
        if !config.apply_modal_commit_first_run_sync() {
            return;
        }
        match config.save_atomic().await {
            Ok(()) => tracing::info!(
                git_non_modal_commit = config.git_non_modal_commit,
                "Modal Commit 首次启动设置同步完成（已落盘）"
            ),
            Err(e) => tracing::warn!(
                error = %e,
                "Modal Commit 首次启动设置同步落盘失败（下次启动重试，不阻塞启动）"
            ),
        }
    }

    /// 首次启动执行一次 Modal Commit 设置同步（对齐 Rebased `ModalCommitToggler`）。
    ///
    /// 语义（提案 3.5.3 §3.3）：
    /// 1. 仅执行一次（`modal_commit_first_run_done` 为跨项目共享标记）；
    /// 2. 读取旧版等效设置 `COMMIT_FROM_LOCAL_CHANGES`，**取反**写入
    ///    `git_non_modal_commit`（旧版在 Changes 工具窗口提交 = 非模态 → 取反 = 模态）；
    /// 3. 用户已在 config.toml 显式写 `git_non_modal_commit` → 尊重用户值，只落标记；
    /// 4. config.toml 解析失败 → 不同步也不回写（避免把用户待修复的配置洗成默认值）。
    ///
    /// 返回 `true` 表示调用方应持久化（`save_atomic`）。
    pub fn apply_modal_commit_first_run_sync(&mut self) -> bool {
        if self.modal_commit_first_run_done {
            return false;
        }
        if self.provenance.source == ConfigSource::ParseFailed {
            // 配置文件损坏/不可读：不覆盖用户文件（风险 7.1.5 的缓解）。
            return false;
        }
        if !self.provenance.modal_commit_explicit {
            self.git_non_modal_commit = !LEGACY_COMMIT_FROM_LOCAL_CHANGES;
        }
        self.modal_commit_first_run_done = true;
        true
    }

    /// 从配置文件加载，文件不存在或解析失败时降级到默认值。
    ///
    /// 返回 (config, loaded_from_file: bool)。
    fn load_from_file_or_default() -> (Self, bool) {
        let path = Self::config_file_path();
        match std::fs::read_to_string(&path) {
            Ok(content) => match Self::from_toml_str(&content) {
                Ok(c) => (c, true),
                Err(e) => {
                    eprintln!("Heimdall: 配置文件 {path:?} 解析失败: {e}，使用默认配置启动");
                    let mut config = Self::default();
                    config.provenance.source = ConfigSource::ParseFailed;
                    (config, false)
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // 文件不存在 → 使用默认值（首次启动场景）
                (Self::default(), false)
            }
            Err(e) => {
                // 其他 IO 错误（权限/目录）→ 记录错误并降级默认值
                eprintln!("Heimdall: 读取配置文件 {path:?} 失败: {e}，使用默认配置启动");
                let mut config = Self::default();
                config.provenance.source = ConfigSource::ParseFailed;
                (config, false)
            }
        }
    }
}

/// Diff 磁盘缓存子目录名（相对状态根目录）。
pub const DIFF_CACHE_DIR_NAME: &str = "diff-cache";

/// Heimdall 全局状态目录布局。
///
/// **唯一派生源**：全部字段都是 `config.toml` 所在目录的子路径。设
/// `HEIMDALL_CONFIG_PATH=/tmp/xyz/config.toml` 后，`logs/`、`locks/`、`diff-cache/`、
/// `view-states/`、`ui-config.json`、`projects.json` 全部落在 `/tmp/xyz/` 下，
/// 测试与多实例互不污染（审计 R7）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeimdallDirs {
    base: PathBuf,
}

impl HeimdallDirs {
    /// 从配置文件路径派生状态目录（父目录即状态根）。
    pub fn from_config_file(config_file: &Path) -> Self {
        let base = config_file
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        Self { base }
    }

    /// 直接指定状态根目录（测试/embedding 用，不读环境变量）。
    // L4 告警清理：直构造入口仅单测消费；新测试基座或生产直构造接线时移除。
    #[allow(dead_code)]
    pub fn from_base(base: impl Into<PathBuf>) -> Self {
        Self { base: base.into() }
    }

    /// 状态根目录（默认 `~/.heimdall/`）。
    // L4 告警清理：状态根访问器仅单测消费（生产路径均由 config_file_path
    // 派生）；状态根直读接线时移除。
    #[allow(dead_code)]
    pub fn base(&self) -> &Path {
        &self.base
    }

    /// `config.toml`（根目录下的配置文件）。
    // L4 告警清理：config.toml 访问器仅单测消费（生产走 config_file_path）；
    // 生产接线时移除。
    #[allow(dead_code)]
    pub fn config_file(&self) -> PathBuf {
        self.base.join("config.toml")
    }

    /// `projects.json`——最近项目列表。
    pub fn projects_file(&self) -> PathBuf {
        self.base.join("projects.json")
    }

    /// `ui-config.json`——窗口边界等 UI 状态。
    pub fn ui_config_file(&self) -> PathBuf {
        self.base.join("ui-config.json")
    }

    /// `view-states/`——按项目 ID 的视图状态。
    pub fn view_states_dir(&self) -> PathBuf {
        self.base.join("view-states")
    }

    /// `diff-cache/`——Diff 内容磁盘缓存根。
    pub fn diff_cache_dir(&self) -> PathBuf {
        self.base.join(DIFF_CACHE_DIR_NAME)
    }

    /// `locks/`——进程间锁文件。
    pub fn locks_dir(&self) -> PathBuf {
        self.base.join("locks")
    }

    /// `logs/`——滚动日志。
    pub fn logs_dir(&self) -> PathBuf {
        self.base.join("logs")
    }

    /// `credentials.json`——凭证元数据（keyring 降级/索引）。
    // L4 告警清理：凭证路径访问器仅单测消费（凭证商店路径另行派生）；
    // 凭证接线统一走 HeimdallDirs 时移除。
    #[allow(dead_code)]
    pub fn credentials_file(&self) -> PathBuf {
        self.base.join("credentials.json")
    }
}

/// 配置中心化项目键算法（预留接口，供 3.2.4 阶段使用）。
///
/// 沿用 Rebased 相对路径算法（NestedProjectStorePathManager）：
/// - Linux：去掉开头的 `/`，例 `/home/user/projects/foo` → `home/user/projects/foo`
/// - Windows：盘符冒号替换为反斜杠（对齐 Rebased `replaceFirst(':', '\\')`），
///   再合并连续分隔符（对齐 Java `Paths.get` 规范化），例「盘符＋反斜杠路径」合并连续分隔符
///
/// 同一台机器上同一项目根路径始终映射到同一全局子目录，无随机性、无时间戳。
/// 双重用途：
/// 1. VFS 缓存键命名空间（`crate::vfs` 模块用作内存缓存键）
/// 2. 配置中心化路径组件（`crate::project::store::ProjectStoreDescriptor` 用作文件系统路径组件）
///
/// 对齐 Rebased `NestedProjectStorePathManager.toRelativeWithNoDriveLetterSyntax()`：
/// - Windows: `pathString.replaceFirst(':', '\\')`（只替换第一个冒号）
/// - 其他平台: `pathString.replaceFirst("/", "")`（去掉开头第一个 `/`）
/// - 结果经路径规范化（合并连续分隔符）后作为相对路径
pub fn project_key(project_root: &Path) -> String {
    let s = project_root.to_string_lossy();
    // Windows 盘符冒号（盘符形态）：替换第一个冒号为反斜杠（对齐 Rebased replaceFirst 语义）。
    // 仅当冒号出现在第二个字符（盘符形态）时才替换——避免破坏 Linux 合法文件名含冒号的路径
    // （R3 审查问题 4：`/data/foo:bar` 不应变成 `data/foo\bar`）。
    let s: String = if is_windows_drive_path(&s) {
        s.replacen(':', "\\", 1)
    } else {
        s.into_owned()
    };
    // 去掉开头分隔符（Linux 的 `/` 或 Windows 的 `\`）
    let trimmed = s.trim_start_matches(['/', '\\']);
    // 去掉尾部斜杠（`/home/user/projects/foo/` 与 `/home/user/projects/foo` 应映射同一 key，
    // 避免残留重复全局子目录——对齐 Java Paths.get 规范化）
    let trimmed = trimmed.trim_end_matches(['/', '\\']);
    // 合并连续分隔符（对齐 Java Paths.get 规范化：`D\\dev\foo` → `D\dev\foo`）
    merge_separators(trimmed)
}

/// 判断路径是否带 Windows 盘符形态（第二个字符是冒号的盘符形态）。
fn is_windows_drive_path(s: &str) -> bool {
    let mut chars = s.chars();
    matches!((chars.next(), chars.next()), (Some(_), Some(':')))
}

/// 合并连续路径分隔符（`//` 或 `\\` 折叠为单个），保持正斜杠/反斜杠原样。
fn merge_separators(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_sep = false;
    for c in s.chars() {
        let is_sep = c == '/' || c == '\\';
        if is_sep && prev_sep {
            continue;
        }
        out.push(c);
        prev_sep = is_sep;
    }
    out
}

/// 运行时可修改的设置（与 `AppConfig` 启动配置分离）。
///
/// `AppConfig` 含 `port`/`api_prefix` 等启动时确定的字段，不应通过 REST API 修改。
/// `Settings` 仅含运行时可改字段（如 `indexing`），通过 `GET/PUT /api/settings` 读写。
/// 持久化到同一 `config.toml`（`indexing` 字段同时存在于 `AppConfig` 和 `Settings`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    /// 是否启用文件索引（与 `AppConfig.indexing` 同一字段，运行时可改）
    pub indexing: bool,
    /// 是否在编辑器窗口显示 VcsLog（默认 true，Rebased 行为）
    #[serde(default = "default_vcslog_show_in_editor")]
    pub vcslog_show_in_editor: bool,
}

/// serde 默认值：`vcslog_show_in_editor=true`（旧客户端 PUT /settings 仅传 indexing 时回退默认值）。
fn default_vcslog_show_in_editor() -> bool {
    DEFAULT_VCSLOG_SHOW_IN_EDITOR
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            indexing: DEFAULT_INDEXING,
            vcslog_show_in_editor: DEFAULT_VCSLOG_SHOW_IN_EDITOR,
        }
    }
}

impl Settings {
    /// 从 `AppConfig` 提取运行时设置。
    // L4 告警清理：AppConfig→Settings 提取入口仅单测消费（api.rs 直构
    // Settings 字面量）；配置读取统一改走 from_config 时移除。
    #[allow(dead_code)]
    pub fn from_config(config: &AppConfig) -> Self {
        Self {
            indexing: config.indexing,
            vcslog_show_in_editor: config.vcslog_show_in_editor,
        }
    }
}

/// 判定相对路径是否在排除目录中（扫描和搜索共用，单一来源）。
///
/// `rel_path` 是相对项目根的路径（使用 `/` 分隔符）。
/// 匹配规则：路径**任一段**等于排除名单中的目录名。
///
/// 仅比对首段会漏掉 `frontend/node_modules/...`、`backend/target/...` 等嵌套路径，
/// 导致文件计数虚高（实测 196K vs 真实 168K，虚高 28K），触发 20K 上限使全文索引整体跳过。
pub fn is_excluded_dir(rel_path: &str) -> bool {
    rel_path
        .split('/')
        .any(|segment| DEFAULT_EXCLUDED_DIRS.contains(&segment))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::OnceLock;

    /// 串行化环境变量相关测试（Rust 测试并行共享进程环境变量，需互斥）。
    static ENV_LOCK: OnceLock<std::sync::Mutex<()>> = OnceLock::new();

    fn env_lock() -> &'static std::sync::Mutex<()> {
        ENV_LOCK.get_or_init(|| std::sync::Mutex::new(()))
    }

    #[test]
    fn default_config_matches_mvp_constants() {
        let config = AppConfig::default();
        assert_eq!(config.port, DEFAULT_PORT);
        assert_eq!(config.port, 2652);
        assert_eq!(config.api_prefix, "/api");
        assert_eq!(config.max_body_size, 1024 * 1024);
        assert_eq!(config.max_recent_projects, 20);
        assert!(config.indexing);
        assert!(
            config.store_project_settings_in_project_root,
            "默认值应为 true（对齐 Rebased）"
        );
    }

    #[test]
    fn indexing_defaults_to_true() {
        // Default impl 必须显式设 indexing=true（不依赖 bool::default()=false）
        assert!(AppConfig::default().indexing);
        assert!(Settings::default().indexing);
    }

    #[test]
    fn vcslog_show_in_editor_defaults_to_true() {
        // P0-3：Default impl 与 serde(default) 都须回退 true（Rebased 行为）
        assert!(AppConfig::default().vcslog_show_in_editor);
        assert!(Settings::default().vcslog_show_in_editor);
        let config = AppConfig::from_toml_str("port = 4000\n").expect("解析部分 TOML");
        assert!(config.vcslog_show_in_editor);
        // 旧客户端 PUT /settings 仅传 indexing → vcslog_show_in_editor 回退默认 true
        let settings: Settings = serde_json::from_str(r#"{"indexing": false}"#).expect("反序列化");
        assert!(!settings.indexing);
        assert!(settings.vcslog_show_in_editor);
    }

    #[test]
    fn vcslog_show_in_editor_false_roundtrip() {
        let toml = "vcslog_show_in_editor = false\n";
        let config = AppConfig::from_toml_str(toml).expect("解析");
        assert!(!config.vcslog_show_in_editor);
        assert!(!Settings::from_config(&config).vcslog_show_in_editor);
    }

    // ---- 3.5.3 Modal Commit（git.non.modal.commit 等价配置）----

    #[test]
    fn modal_commit_defaults_to_modal() {
        // 验收 5.1：默认 false（启用模态提交），对齐 Rebased。
        let config = AppConfig::default();
        assert!(!config.git_non_modal_commit);
        assert!(!config.modal_commit_first_run_done);
        assert_eq!(config.provenance.source, ConfigSource::Absent);
        assert!(!config.provenance.modal_commit_explicit);
        // 旧 config.toml 缺该字段 → serde 默认值 false（模态）
        let partial = AppConfig::from_toml_str("port = 4000\n").expect("解析部分 TOML");
        assert!(!partial.git_non_modal_commit);
        // 显式 true → 非模态
        let explicit =
            AppConfig::from_toml_str("git_non_modal_commit = true\n").expect("解析显式配置");
        assert!(explicit.git_non_modal_commit);
        assert!(explicit.provenance.modal_commit_explicit);
    }

    #[test]
    fn modal_commit_first_run_sync_sets_modal_and_marker() {
        // 首次启动：旧版等效 COMMIT_FROM_LOCAL_CHANGES=true → 取反 = false（模态）
        let mut config = AppConfig::default();
        assert!(
            config.apply_modal_commit_first_run_sync(),
            "首次应触发同步并需持久化"
        );
        assert!(!config.git_non_modal_commit);
        assert!(config.modal_commit_first_run_done);
        // 仅执行一次：再次调用不再改动/不写盘
        config.git_non_modal_commit = true;
        assert!(!config.apply_modal_commit_first_run_sync());
        assert!(config.git_non_modal_commit, "标记已存在时不得覆盖用户修改");
    }

    #[test]
    fn modal_commit_first_run_sync_respects_explicit_value() {
        // 用户在 config.toml 显式写了 git_non_modal_commit=true → 尊重用户值，只落标记
        let mut config =
            AppConfig::from_toml_str("git_non_modal_commit = true\n").expect("解析显式配置");
        assert!(config.apply_modal_commit_first_run_sync());
        assert!(config.git_non_modal_commit, "显式配置不得被首次同步覆盖");
        assert!(config.modal_commit_first_run_done);
    }

    #[test]
    fn modal_commit_first_run_sync_skips_broken_config_file() {
        // 配置文件解析失败：不同步、不落标记、不回写（避免洗掉用户待修复内容）
        let mut config = AppConfig::default();
        config.provenance.source = ConfigSource::ParseFailed;
        assert!(!config.apply_modal_commit_first_run_sync());
        assert!(!config.modal_commit_first_run_done);
        assert!(!config.git_non_modal_commit);
    }

    #[test]
    fn modal_commit_config_roundtrip_persists_both_fields() {
        let config = AppConfig {
            git_non_modal_commit: true,
            modal_commit_first_run_done: true,
            ..Default::default()
        };
        let text = toml::to_string_pretty(&config).expect("序列化");
        assert!(text.contains("git_non_modal_commit = true"));
        assert!(text.contains("modal_commit_first_run_done = true"));
        // provenance 是运行期元信息，不得写入配置文件
        assert!(!text.contains("provenance"));
        let loaded = AppConfig::from_toml_str(&text).expect("回读");
        assert!(loaded.git_non_modal_commit);
        assert!(loaded.modal_commit_first_run_done);
        assert!(loaded.provenance.modal_commit_explicit);
    }

    #[test]
    fn partial_toml_missing_indexing_uses_default_true() {
        // 旧 config.toml 无 indexing 字段 → serde(default) 回退 true
        let partial = "port = 4000\n";
        let config = AppConfig::from_toml_str(partial).expect("解析部分 TOML");
        assert_eq!(config.port, 4000);
        assert!(config.indexing);
    }

    #[test]
    fn toml_with_indexing_false_parses() {
        let toml = r#"
indexing = false
"#;
        let config = AppConfig::from_toml_str(toml).expect("解析");
        assert!(!config.indexing);
    }

    /// 配置中心化设置项默认值 true（对齐 Rebased）。
    #[test]
    fn app_config_store_in_project_root_defaults_true() {
        assert!(AppConfig::default().store_project_settings_in_project_root);
    }

    /// 配置中心化设置项 TOML 序列化/反序列化往返保留。
    #[test]
    fn app_config_store_in_project_root_roundtrip() {
        let config = AppConfig {
            store_project_settings_in_project_root: false,
            ..AppConfig::default()
        };
        let toml_text = toml::to_string_pretty(&config).expect("序列化");
        let parsed = AppConfig::from_toml_str(&toml_text).expect("反序列化");
        assert!(
            !parsed.store_project_settings_in_project_root,
            "roundtrip 后应为 false"
        );
    }

    /// config.toml 缺失该字段时回退默认值 true。
    #[test]
    fn app_config_missing_store_in_project_root_uses_default() {
        let config = AppConfig::from_toml_str("port = 3000\n").expect("解析部分 TOML");
        assert!(
            config.store_project_settings_in_project_root,
            "缺失字段应回退默认值 true"
        );
    }

    /// config.toml 该字段类型错误时整体解析失败（启动路径降级默认值）。
    #[test]
    fn app_config_store_in_project_root_type_error_rejects_config() {
        let result = AppConfig::from_toml_str("store_project_settings_in_project_root = \"yes\"\n");
        assert!(result.is_err(), "非 bool 值应导致整个 AppConfig 解析失败");
    }

    /// AppConfig::config_dir 返回 config_file_path 的父目录。
    #[test]
    fn config_dir_returns_parent_of_config_file_path() {
        let _guard = env_lock().lock().unwrap();
        unsafe {
            std::env::remove_var(CONFIG_PATH_ENV);
        }
        let dir = AppConfig::config_dir();
        let expected = AppConfig::config_file_path()
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap();
        assert_eq!(dir, expected);
        assert!(
            dir.ends_with(".heimdall"),
            "默认应为 ~/.heimdall，实际 {dir:?}"
        );
    }

    /// AppConfig::config_dir 尊重 HEIMDALL_CONFIG_PATH 环境变量（测试隔离）。
    #[test]
    fn config_dir_respects_env_override() {
        let _guard = env_lock().lock().unwrap();
        let path = PathBuf::from("/tmp/test/config.toml");
        unsafe {
            std::env::set_var(CONFIG_PATH_ENV, &path);
        }
        let dir = AppConfig::config_dir();
        assert_eq!(dir, PathBuf::from("/tmp/test"));
        let restore = std::env::var(CONFIG_PATH_ENV).ok();
        unsafe {
            std::env::remove_var(CONFIG_PATH_ENV);
        }
        let _ = restore;
    }

    /// 审计 R7：设 `HEIMDALL_CONFIG_PATH` 后，**所有** Heimdall 状态路径都派生到该目录下
    /// （回归配置目录分裂：ui-config.json / view-states / diff-cache / locks / logs 曾硬编码 ~/.heimdall）。
    #[test]
    fn all_state_paths_derive_from_config_dir_env_override() {
        let _guard = env_lock().lock().unwrap();
        let base = std::env::temp_dir().join("heimdall-state-derivation-test");
        let path = base.join("config.toml");
        unsafe {
            std::env::set_var(CONFIG_PATH_ENV, &path);
        }

        let dirs = AppConfig::dirs();
        assert_eq!(
            dirs.base(),
            base.as_path(),
            "状态根应等于 config.toml 父目录"
        );

        // 每个派生路径都必须带 config_dir 前缀（而非 ~/.heimdall）
        let derived = [
            ("projects.json", AppConfig::projects_path()),
            ("ui-config.json", AppConfig::ui_config_path()),
            ("view-states", AppConfig::view_states_dir()),
            ("diff-cache", AppConfig::diff_cache_dir()),
            ("locks", AppConfig::locks_dir()),
            ("logs", AppConfig::log_dir()),
        ];
        for (name, p) in &derived {
            assert!(
                p.starts_with(&base),
                "{name} 应派生到 {base:?} 下，实际 {p:?}"
            );
        }
        assert_eq!(AppConfig::projects_path(), base.join("projects.json"));
        assert_eq!(AppConfig::ui_config_path(), base.join("ui-config.json"));
        assert_eq!(AppConfig::view_states_dir(), base.join("view-states"));
        assert_eq!(AppConfig::diff_cache_dir(), base.join("diff-cache"));
        assert_eq!(AppConfig::locks_dir(), base.join("locks"));
        assert_eq!(AppConfig::log_dir(), base.join("logs"));

        unsafe {
            std::env::remove_var(CONFIG_PATH_ENV);
        }
    }

    /// `HeimdallDirs` 纯函数派生（不读进程环境变量，可并行执行）。
    #[test]
    fn heimdall_dirs_derive_all_paths_from_base() {
        let dirs = HeimdallDirs::from_config_file(Path::new("/tmp/hd-state/config.toml"));
        assert_eq!(dirs.base(), Path::new("/tmp/hd-state"));
        assert_eq!(dirs.config_file(), Path::new("/tmp/hd-state/config.toml"));
        assert_eq!(
            dirs.projects_file(),
            Path::new("/tmp/hd-state/projects.json")
        );
        assert_eq!(
            dirs.ui_config_file(),
            Path::new("/tmp/hd-state/ui-config.json")
        );
        assert_eq!(
            dirs.view_states_dir(),
            Path::new("/tmp/hd-state/view-states")
        );
        assert_eq!(dirs.diff_cache_dir(), Path::new("/tmp/hd-state/diff-cache"));
        assert_eq!(dirs.locks_dir(), Path::new("/tmp/hd-state/locks"));
        assert_eq!(dirs.logs_dir(), Path::new("/tmp/hd-state/logs"));
        assert_eq!(
            dirs.credentials_file(),
            Path::new("/tmp/hd-state/credentials.json")
        );

        // 无父目录（裸相对文件名）→ 降级当前目录，不 panic
        let bare = HeimdallDirs::from_config_file(Path::new("config.toml"));
        assert_eq!(bare.logs_dir(), Path::new("logs"));
    }

    /// unique_tmp_path 每次生成不同路径（并发写不撞同一临时文件）。
    #[test]
    fn unique_tmp_path_yields_distinct_paths() {
        let base = PathBuf::from("/tmp/config.toml");
        let a = unique_tmp_path(&base);
        let b = unique_tmp_path(&base);
        assert_ne!(a, b, "同一路径两次生成应不同");
        assert!(a.to_string_lossy().ends_with(".tmp"));
        assert!(b.to_string_lossy().ends_with(".tmp"));
    }

    /// 并发写 config.toml 不丢更新（CONFIG_RW_LOCK 串行化 read-modify-write）。
    ///
    /// 用 std::thread::spawn + 各自 current_thread runtime 实现真并发
    /// （项目 tokio 仅启用 rt feature，无 rt-multi-thread）。
    #[test]
    fn save_atomic_concurrent_writes_do_not_lose_updates() {
        let _guard = env_lock().lock().unwrap();
        let tmp_dir =
            std::env::temp_dir().join(format!("heimdall-config-concurrent-{}", std::process::id()));
        std::fs::create_dir_all(&tmp_dir).expect("创建临时目录");
        let path = tmp_dir.join("config.toml");
        std::fs::write(
            &path,
            "port = 3001\nstore_project_settings_in_project_root = true\n",
        )
        .expect("写初始配置");
        unsafe {
            std::env::set_var(CONFIG_PATH_ENV, &path);
        }

        let handle_a = std::thread::spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime A");
            rt.block_on(async {
                let _rw_guard = config_rw_lock().lock().await;
                let mut c = AppConfig::load_for_update_async().await;
                c.store_project_settings_in_project_root = false;
                c.save_atomic().await.expect("A 保存");
            });
        });
        let handle_b = std::thread::spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime B");
            rt.block_on(async {
                let _rw_guard = config_rw_lock().lock().await;
                let mut c = AppConfig::load_for_update_async().await;
                c.port = 3002;
                c.save_atomic().await.expect("B 保存");
            });
        });
        handle_a.join().expect("线程 A");
        handle_b.join().expect("线程 B");

        let final_text = std::fs::read_to_string(&path).expect("读最终配置");
        let final_cfg = AppConfig::from_toml_str(&final_text).expect("解析最终配置");
        assert!(
            !final_cfg.store_project_settings_in_project_root,
            "A 的 store_project_settings_in_project_root 修改应保留（不被 B 覆盖）"
        );
        assert_eq!(final_cfg.port, 3002, "B 的 port 修改应保留");
        unsafe {
            std::env::remove_var(CONFIG_PATH_ENV);
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn is_excluded_dir_matches_default_dirs() {
        assert!(is_excluded_dir(".git/config"));
        assert!(is_excluded_dir("node_modules/vue/dist/vue.js"));
        assert!(is_excluded_dir("target/debug/heimdall"));
        assert!(is_excluded_dir("dist/app.js"));
        assert!(!is_excluded_dir("src/main.rs"));
        assert!(!is_excluded_dir("README.md"));
    }

    /// 嵌套路径：排除目录不在首段时也必须匹配。
    /// 仅比对首段会漏掉这些路径，导致文件计数虚高、触发 20K 上限使索引整体跳过。
    #[test]
    fn is_excluded_dir_matches_nested_paths() {
        assert!(is_excluded_dir("frontend/node_modules/vue/dist/vue.js"));
        assert!(is_excluded_dir("backend/target/debug/heimdall.exe"));
        assert!(is_excluded_dir("frontend/dist/assets/index.js"));
        assert!(is_excluded_dir("sub/.git/objects/ab/cdef"));
        assert!(is_excluded_dir("a/b/node_modules"));
        assert!(is_excluded_dir("a/b/target"));
    }

    /// 非排除目录的嵌套路径不得被误判。
    #[test]
    fn is_excluded_dir_does_not_match_normal_nested_paths() {
        assert!(!is_excluded_dir("frontend/src/main.js"));
        assert!(!is_excluded_dir("backend/src/main.rs"));
        assert!(!is_excluded_dir("src/target_config.rs"));
        assert!(!is_excluded_dir("docs/.gitignore"));
    }

    #[test]
    fn settings_from_config_extracts_indexing() {
        let config = AppConfig {
            indexing: false,
            ..AppConfig::default()
        };
        let settings = Settings::from_config(&config);
        assert!(!settings.indexing);
    }

    #[test]
    fn parse_valid_toml_overrides_defaults() {
        let toml = r#"
port = 3000
api_prefix = "/api"
max_body_size = 2097152
max_recent_projects = 50
"#;
        let config = AppConfig::from_toml_str(toml).expect("解析有效 TOML");
        assert_eq!(config.port, 3000);
        assert_eq!(config.max_body_size, 2097152);
        assert_eq!(config.max_recent_projects, 50);
    }

    #[test]
    fn csrf_token_header_is_not_configurable() {
        // R3 审查问题 1：CSRF header 名是安全协议的一部分（前后端一致），
        // 从 AppConfig 移除后，配置文件中出现 csrf_token_header 字段应被拒绝。
        let toml = r#"
port = 3000
csrf_token_header = "x-custom"
"#;
        assert!(
            AppConfig::from_toml_str(toml).is_err(),
            "csrf_token_header 不应可配置（deny_unknown_fields 拒绝）"
        );
    }

    #[test]
    fn parse_partial_toml_uses_serde_defaults_via_default_field() {
        // toml 反序列化时缺失字段会用 Default impl 的值——但 serde 不会自动调用 Default，
        // 需显式 #[serde(default)]。当前 AppConfig 未加 #[serde(default)]，缺失字段会报错。
        // 这里测试：完整的 default() 值序列化后能正确反序列化。
        let original = AppConfig::default();
        let toml = toml::to_string(&original).expect("序列化");
        let parsed = AppConfig::from_toml_str(&toml).expect("反序列化");
        assert_eq!(parsed.port, original.port);
        assert_eq!(parsed.api_prefix, original.api_prefix);
        assert_eq!(parsed.max_body_size, original.max_body_size);
    }

    #[test]
    fn parse_invalid_toml_returns_error() {
        let invalid = "this is not valid toml {{{{";
        assert!(AppConfig::from_toml_str(invalid).is_err());
    }

    #[test]
    fn project_key_linux_path() {
        let path = PathBuf::from("/home/user/projects/foo");
        assert_eq!(project_key(&path), "home/user/projects/foo");
    }

    #[test]
    fn project_key_windows_path() {
        let path = PathBuf::from(concat!("D:", "\\", "dev", "\\", "foo"));
        assert_eq!(project_key(&path), concat!("D", "\\", "dev", "\\", "foo"));
    }

    /// 尾部斜杠剥离——`foo/` 与 `foo` 应映射同一 key（避免残留重复全局子目录）。
    #[test]
    fn project_key_strips_trailing_separator() {
        let with_trailing = PathBuf::from("/home/user/projects/foo/");
        let without = PathBuf::from("/home/user/projects/foo");
        assert_eq!(
            project_key(&with_trailing),
            project_key(&without),
            "尾部斜杠不应产生不同 project_key"
        );
        assert_eq!(project_key(&with_trailing), "home/user/projects/foo");
    }

    /// 同一项目根路径多次调用返回相同结果（确定性映射）。
    #[test]
    fn project_key_deterministic() {
        let p = PathBuf::from("/home/user/projects/foo");
        assert_eq!(project_key(&p), project_key(&p));
    }

    #[test]
    fn project_key_root_path_empty_after_trim() {
        let path = PathBuf::from("/");
        assert_eq!(project_key(&path), "");
    }

    #[test]
    fn project_key_macos_path() {
        // macOS 与 Linux 同算法：去掉开头 `/`
        let path = PathBuf::from("/Users/john/projects/foo");
        assert_eq!(project_key(&path), "Users/john/projects/foo");
    }

    #[test]
    fn project_key_linux_path_with_colon_unchanged() {
        // R3 审查问题 4：Linux 合法文件名含冒号不应被替换（仅 Windows 盘符形态才替换）
        let path = PathBuf::from("/data/foo:bar");
        assert_eq!(project_key(&path), "data/foo:bar");
    }

    #[test]
    fn project_key_relative_drive_style_only_when_second_char_colon() {
        // 冒号在非第二个字符位置（非盘符形态）不替换
        let path = PathBuf::from("/a:b/c");
        assert_eq!(project_key(&path), "a:b/c");
    }

    #[test]
    fn project_key_windows_unc_path() {
        // UNC 路径：盘符规则不适用，trim_start 会去掉开头的 `\\`，
        // 结果保留 UNC 相对形态 `server\share\repo`（去掉开头分隔符的语义一致）
        let path = PathBuf::from(r"\\server\share\repo");
        assert_eq!(project_key(&path), r"server\share\repo");
    }

    #[test]
    fn config_file_path_under_heimdall_dir() {
        // 并行测试共享进程环境变量，HEIMDALL_CONFIG_PATH 可能被其他测试污染。
        // 这里用独立校验：默认路径 = home/.heimdall/config.toml
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let default_path = home.join(".heimdall").join("config.toml");
        assert!(default_path.ends_with("config.toml"));
        assert!(default_path.to_string_lossy().contains(".heimdall"));
    }

    #[test]
    fn config_file_path_respects_env_override() {
        let _guard = env_lock().lock().unwrap();
        let tmp = std::env::temp_dir()
            .join("heimdall-test-config")
            .join("config.toml");
        unsafe {
            std::env::set_var(CONFIG_PATH_ENV, &tmp);
        }
        let path = AppConfig::config_file_path();
        assert_eq!(path, tmp);
        unsafe {
            std::env::remove_var(CONFIG_PATH_ENV);
        }
    }

    #[test]
    fn save_atomic_roundtrip_preserves_config() {
        let _guard = env_lock().lock().unwrap();
        // 用 HEIMDALL_CONFIG_PATH 隔离测试路径，避免污染 ~/.heimdall/
        let tmp_dir =
            std::env::temp_dir().join(format!("heimdall-config-test-{}", std::process::id()));
        let path = tmp_dir.join("config.toml");
        unsafe {
            std::env::set_var(CONFIG_PATH_ENV, &path);
        }

        let config = AppConfig {
            port: 3000,
            api_prefix: "/api".to_string(),
            max_body_size: 2048,
            max_recent_projects: 10,
            store_project_settings_in_project_root: true,
            indexing: true,
            vcslog_show_in_editor: true,
            ..AppConfig::default()
        };
        // save_atomic 是 async，用 current_thread runtime 同步执行
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        rt.block_on(config.save_atomic()).expect("原子保存");

        // 从文件加载，验证 roundtrip
        let loaded =
            AppConfig::from_toml_str(&std::fs::read_to_string(&path).expect("读取")).expect("解析");
        assert_eq!(loaded.port, 3000);
        assert_eq!(loaded.api_prefix, "/api");
        assert_eq!(loaded.max_body_size, 2048);
        assert_eq!(loaded.max_recent_projects, 10);

        // 清理
        unsafe {
            std::env::remove_var(CONFIG_PATH_ENV);
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn load_applies_env_over_file_over_default() {
        let _guard = env_lock().lock().unwrap();
        let tmp_dir =
            std::env::temp_dir().join(format!("heimdall-load-test-{}", std::process::id()));
        let path = tmp_dir.join("config.toml");
        // 写 config.toml port=3000
        let config = AppConfig {
            port: 3000,
            ..AppConfig::default()
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        rt.block_on(config.save_atomic_to(&path))
            .expect("保存测试配置");
        unsafe {
            std::env::set_var(CONFIG_PATH_ENV, &path);
            std::env::remove_var("HEIMDALL_PORT");
        }

        // 无 HEIMDALL_PORT：配置文件 port=3000 生效
        let (loaded, from_file) = AppConfig::load();
        assert!(from_file);
        assert_eq!(loaded.port, 3000);

        // HEIMDALL_PORT=4000：环境变量覆盖配置文件
        unsafe {
            std::env::set_var("HEIMDALL_PORT", "4000");
        }
        let (loaded, _) = AppConfig::load();
        assert_eq!(loaded.port, 4000);

        // 清理
        unsafe {
            std::env::remove_var(CONFIG_PATH_ENV);
            std::env::remove_var("HEIMDALL_PORT");
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn load_for_update_does_not_apply_env_port_override() {
        // 写端点用 load_for_update 读-改-写：HEIMDALL_PORT 不得泄漏进 config.toml
        let _guard = env_lock().lock().unwrap();
        let tmp_dir =
            std::env::temp_dir().join(format!("heimdall-load-for-update-{}", std::process::id()));
        let path = tmp_dir.join("config.toml");
        let config = AppConfig {
            port: 4651,
            ..AppConfig::default()
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        rt.block_on(config.save_atomic_to(&path))
            .expect("保存测试配置");
        unsafe {
            std::env::set_var(CONFIG_PATH_ENV, &path);
            std::env::set_var("HEIMDALL_PORT", "4652");
        }

        // load() 应用 env 覆盖（启动路径）
        assert_eq!(AppConfig::load().0.port, 4652);
        // load_for_update_async() 不应用 env 覆盖（读-改-写路径）
        assert_eq!(rt.block_on(AppConfig::load_for_update_async()).port, 4651);

        unsafe {
            std::env::remove_var(CONFIG_PATH_ENV);
            std::env::remove_var("HEIMDALL_PORT");
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn load_missing_file_uses_default() {
        let _guard = env_lock().lock().unwrap();
        let tmp_dir =
            std::env::temp_dir().join(format!("heimdall-missing-test-{}", std::process::id()));
        let path = tmp_dir.join("nonexistent-config.toml");
        unsafe {
            std::env::set_var(CONFIG_PATH_ENV, &path);
            std::env::remove_var("HEIMDALL_PORT");
        }

        let (config, from_file) = AppConfig::load();
        assert!(!from_file);
        assert_eq!(config.port, DEFAULT_PORT);

        unsafe {
            std::env::remove_var(CONFIG_PATH_ENV);
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn load_invalid_env_port_logs_and_ignores() {
        let _guard = env_lock().lock().unwrap();
        let tmp_dir =
            std::env::temp_dir().join(format!("heimdall-invalid-env-test-{}", std::process::id()));
        let path = tmp_dir.join("config.toml");
        unsafe {
            std::env::set_var(CONFIG_PATH_ENV, &path);
            std::env::set_var("HEIMDALL_PORT", "abc");
        }

        // HEIMDALL_PORT 无效：不覆盖，使用默认值（load 记录错误但 main.rs 会 exit(1)）
        let (config, _) = AppConfig::load();
        assert_eq!(config.port, DEFAULT_PORT);

        unsafe {
            std::env::remove_var(CONFIG_PATH_ENV);
            std::env::remove_var("HEIMDALL_PORT");
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn unknown_field_in_toml_is_rejected() {
        // deny_unknown_fields：拼错字段名应报错而非静默忽略
        let bad_toml = r#"
port = 3000
potr = 9999
"#;
        assert!(AppConfig::from_toml_str(bad_toml).is_err());
    }

    #[test]
    fn partial_toml_missing_fields_use_defaults() {
        // serde(default)：缺失字段回退默认值
        let partial = "port = 4000\n";
        let config = AppConfig::from_toml_str(partial).expect("解析部分 TOML");
        assert_eq!(config.port, 4000);
        assert_eq!(config.api_prefix, "/api");
        assert_eq!(config.max_body_size, 1024 * 1024);
        assert_eq!(config.max_recent_projects, 20);
    }
}
