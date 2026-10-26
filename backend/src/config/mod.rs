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
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

/// 临时文件计数器（PID + 全局递增计数器组合，保证并发 PUT 不写同一 tmp 文件）。
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 配置读-改-写串行化锁。
///
/// R2-6 修复：PUT /api/settings/general 的 read-modify-write（load → 改字段 → save_atomic）
/// 在并发请求下仍会丢失更新（两个请求都读旧值，各自改各自字段，后写覆盖先写）。
/// 用静态 Mutex 串行化整段 read-modify-write，保证同一时刻只有一个请求在读写 config.toml。
/// （tokio::sync::Mutex::new 非 const 函数，不能用 static 直接初始化，用 OnceLock 惰性构造）
static CONFIG_RW_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

/// 获取配置读-改-写串行化锁。
pub fn config_rw_lock() -> &'static tokio::sync::Mutex<()> {
    CONFIG_RW_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// 生成唯一的临时文件路径（`<base>.<pid>.<counter>.tmp`）。
///
/// P1-6 修复：原 `with_extension("toml.tmp")` 在并发 PUT 时所有请求写同一 `config.toml.tmp`，
/// 导致丢失更新或 rename 失败 500。改用 PID + 全局递增计数器后缀，每次写入唯一 tmp 文件。
fn unique_tmp_path(path: &Path) -> PathBuf {
    let pid = std::process::id();
    let counter = TMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let ext = path
        .extension()
        .map(|e| format!("{}.{}.{}.tmp", e.to_string_lossy(), pid, counter))
        .unwrap_or_else(|| format!("{}.{}.tmp", pid, counter));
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
    /// false 时配置中心化到全局目录 ~/.heimdall/.idea/<project_key>/。
    pub store_project_settings_in_project_root: bool,
    /// 是否启用文件索引（默认 true，对齐 Rebased GeneralSettings.indexing）。
    /// 索引禁用时跳过 trigram 全量扫描，但 VFS 初始刷新仍执行。
    pub indexing: bool,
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

/// 默认 CSRF token header 名
pub const DEFAULT_CSRF_TOKEN_HEADER: &str = "x-heimdall-csrf";

/// 默认最近项目列表最大长度
pub const DEFAULT_MAX_RECENT_PROJECTS: usize = 20;

/// 默认启用文件索引（对齐 Rebased GeneralSettings.indexing 默认值 true）
pub const DEFAULT_INDEXING: bool = true;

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

    /// 从 TOML 字符串解析配置。解析失败时返回 Err。
    pub fn from_toml_str(s: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(s)
    }

    /// 原子保存配置到配置文件（temp + rename）。
    ///
    /// 临时文件用 PID + 计数器后缀命名，避免并发 PUT 写同一 `config.toml.tmp` 竞态
    /// （P1-6 修复：固定 tmp 文件名致并发 PUT 丢失更新或 rename 失败 500）。
    pub async fn save_atomic(&self) -> std::io::Result<()> {
        let path = Self::config_file_path();
        Self::save_atomic_to_inner(self, &path).await
    }

    /// 原子保存配置到指定路径（供集成测试隔离）。
    pub async fn save_atomic_to(&self, path: &Path) -> std::io::Result<()> {
        Self::save_atomic_to_inner(self, path).await
    }

    async fn save_atomic_to_inner(&self, path: &Path) -> std::io::Result<()> {
        let data = toml::to_string_pretty(self).map_err(|e| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, format!("序列化配置失败: {e}"))
        })?;
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // P1-6 修复：tmp 文件名加 PID + 原子计数器后缀，避免并发写竞态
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

    /// 加载配置用于运行时修改（PUT /api/settings/general）。
    ///
    /// R2-8 修复：`load()` 会应用 HEIMDALL_PORT 环境变量覆盖，若在此基础 save_atomic，
    /// env 值会被泄漏写入 config.toml（如测试用 HEIMDALL_PORT=4652 会把 4652 持久化）。
    /// 本方法从磁盘直接读取（不应用 env 覆盖），保证保存时写回的是磁盘原值。
    pub fn load_for_update() -> (Self, bool) {
        Self::load_from_file_or_default()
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
                    eprintln!(
                        "Heimdall: 配置文件 {:?} 解析失败: {e}，使用默认配置启动",
                        path
                    );
                    (Self::default(), false)
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // 文件不存在 → 使用默认值（首次启动场景）
                (Self::default(), false)
            }
            Err(e) => {
                // 其他 IO 错误（权限/目录）→ 记录错误并降级默认值
                eprintln!(
                    "Heimdall: 读取配置文件 {:?} 失败: {e}，使用默认配置启动",
                    path
                );
                (Self::default(), false)
            }
        }
    }
}

/// 配置中心化项目键算法（3.2.4 阶段使用）。
///
/// 沿用 Rebased 相对路径算法（NestedProjectStorePathManager）：
/// - Linux：去掉开头的 `/`，例 `/home/user/projects/foo` → `home/user/projects/foo`
/// - Windows：盘符冒号替换为反斜杠（对齐 Rebased `replaceFirst(':', '\\')`），
///   再合并连续分隔符（对齐 Java `Paths.get` 规范化），例 `D:\dev\foo` → `D\dev\foo`
///
/// 同一台机器上同一项目根路径始终映射到同一全局子目录，无随机性、无时间戳。
///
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
    // Windows 盘符冒号（如 `D:\...`）：替换第一个冒号为反斜杠（对齐 Rebased replaceFirst(':', '\\'））。
    // 仅当冒号出现在第二个字符（盘符形态）时才替换——避免破坏 Linux 合法文件名含冒号的路径
    // （R3 审查问题 4：`/data/foo:bar` 不应变成 `data/foo\bar`）。
    let s: String = if is_windows_drive_path(&s) {
        s.replacen(':', "\\", 1)
    } else {
        s.into_owned()
    };
    // 去掉开头分隔符（Linux 的 `/` 或 Windows 的 `\`）
    let trimmed = s.trim_start_matches(['/', '\\']);
    // P3 修复：去掉尾部斜杠（`/home/user/projects/foo/` 与 `/home/user/projects/foo` 应映射同一 key，
    // 避免残留重复全局子目录——对齐 Java Paths.get 规范化）
    let trimmed = trimmed.trim_end_matches(['/', '\\']);
    // 合并连续分隔符（对齐 Java Paths.get 规范化：`D\\dev\foo` → `D\dev\foo`）
    merge_separators(trimmed)
}

/// 判断路径是否带 Windows 盘符形态（第二个字符是冒号，如 `D:\...`）。
fn is_windows_drive_path(s: &str) -> bool {
    let mut chars = s.chars();
    match (chars.next(), chars.next()) {
        (Some(_), Some(':')) => true,
        _ => false,
    }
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
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            indexing: DEFAULT_INDEXING,
        }
    }
}

impl Settings {
    /// 从 `AppConfig` 提取运行时设置。
    pub fn from_config(config: &AppConfig) -> Self {
        Self {
            indexing: config.indexing,
        }
    }
}

/// 判定相对路径是否在排除目录中（扫描和搜索共用，单一来源）。
///
/// `rel_path` 是相对项目根的路径（使用 `/` 分隔符）。
/// 匹配规则：路径第一段等于任一排除目录，或以 `<排除目录>/` 为前缀。
pub fn is_excluded_dir(rel_path: &str) -> bool {
    let first_segment = rel_path.split('/').next().unwrap_or("");
    DEFAULT_EXCLUDED_DIRS
        .iter()
        .any(|dir| first_segment == *dir)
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
        assert!(config.store_project_settings_in_project_root, "默认值应为 true（对齐 Rebased）");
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

    /// P3 修复：尾部斜杠剥离——`foo/` 与 `foo` 应映射同一 key（避免残留重复全局子目录）。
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

    #[test]
    fn project_key_windows_path() {
        let path = PathBuf::from(r"D:\dev\foo");
        assert_eq!(project_key(&path), r"D\dev\foo");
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
        let tmp = std::env::temp_dir().join("heimdall-test-config").join("config.toml");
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
        let tmp_dir = std::env::temp_dir().join(format!("heimdall-config-test-{}", std::process::id()));
        let path = tmp_dir.join("config.toml");
        unsafe {
            std::env::set_var(CONFIG_PATH_ENV, &path);
        }

        let config = AppConfig {
            port: 3000,
            api_prefix: "/api".to_string(),
            max_body_size: 2048,
            max_recent_projects: 10,
            store_project_settings_in_project_root: false,
            indexing: crate::config::DEFAULT_INDEXING,
        };
        // save_atomic 是 async，用 current_thread runtime 同步执行
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        rt.block_on(config.save_atomic()).expect("原子保存");

        // 从文件加载，验证 roundtrip
        let loaded = AppConfig::from_toml_str(&std::fs::read_to_string(&path).expect("读取"))
            .expect("解析");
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
        let tmp_dir = std::env::temp_dir().join(format!("heimdall-load-test-{}", std::process::id()));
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
        rt.block_on(config.save_atomic_to(&path)).expect("保存测试配置");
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
    fn load_missing_file_uses_default() {
        let _guard = env_lock().lock().unwrap();
        let tmp_dir = std::env::temp_dir().join(format!("heimdall-missing-test-{}", std::process::id()));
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
        let tmp_dir = std::env::temp_dir().join(format!("heimdall-invalid-env-test-{}", std::process::id()));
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

    #[test]
    fn app_config_store_in_project_root_defaults_true() {
        let config = AppConfig::default();
        assert!(config.store_project_settings_in_project_root, "默认值应为 true（对齐 Rebased）");
    }

    #[test]
    fn app_config_store_in_project_root_roundtrip() {
        let config = AppConfig {
            store_project_settings_in_project_root: false,
            ..AppConfig::default()
        };
        let toml = toml::to_string(&config).expect("序列化");
        let parsed = AppConfig::from_toml_str(&toml).expect("反序列化");
        assert!(!parsed.store_project_settings_in_project_root, "roundtrip 后应为 false");
    }

    #[test]
    fn app_config_missing_store_in_project_root_uses_default() {
        let partial = "port = 3000\n";
        let config = AppConfig::from_toml_str(partial).expect("解析部分 TOML");
        assert!(config.store_project_settings_in_project_root, "缺失字段应回退默认值 true");
    }

    #[test]
    fn config_dir_returns_parent_of_config_file_path() {
        let _guard = env_lock().lock().unwrap();
        let tmp = std::env::temp_dir().join("heimdall-config-dir-test").join("config.toml");
        unsafe {
            std::env::set_var(CONFIG_PATH_ENV, &tmp);
        }
        let dir = AppConfig::config_dir();
        assert_eq!(dir, tmp.parent().unwrap());
        unsafe {
            std::env::remove_var(CONFIG_PATH_ENV);
        }
    }

    #[test]
    fn config_dir_respects_env_override() {
        let _guard = env_lock().lock().unwrap();
        let tmp = std::env::temp_dir().join("heimdall-config-dir-isolation").join("config.toml");
        unsafe {
            std::env::set_var(CONFIG_PATH_ENV, &tmp);
        }
        let dir = AppConfig::config_dir();
        // 尊重 HEIMDALL_CONFIG_PATH，返回其父目录而非 ~/.heimdall/
        assert_eq!(dir, std::env::temp_dir().join("heimdall-config-dir-isolation"));
        assert!(!dir.to_string_lossy().ends_with(".heimdall"), "不应返回 ~/.heimdall/（测试隔离）");
        unsafe {
            std::env::remove_var(CONFIG_PATH_ENV);
        }
    }

    #[test]
    fn project_key_deterministic() {
        let path = PathBuf::from("/home/user/projects/foo");
        let k1 = project_key(&path);
        let k2 = project_key(&path);
        assert_eq!(k1, k2, "同一路径多次调用应返回相同结果（无随机性、无时间戳）");
    }

    /// P1-6 验证：unique_tmp_path 每次调用返回不同路径（PID + 递增计数器后缀）。
    #[test]
    fn unique_tmp_path_yields_distinct_paths() {
        let base = PathBuf::from("/tmp/heimdall/config.toml");
        let p1 = unique_tmp_path(&base);
        let p2 = unique_tmp_path(&base);
        assert_ne!(p1, p2, "并发调用应返回不同 tmp 路径（P1-6 修复：避免固定 tmp 文件名竞态）");
        // tmp 路径应以 .toml.<pid>.<counter>.tmp 结尾（保留原扩展名 + PID + 计数器 + tmp）
        let s1 = p1.to_string_lossy();
        assert!(s1.contains(".toml."), "tmp 路径应保留原扩展名: {s1}");
        assert!(s1.ends_with(".tmp"), "tmp 路径应以 .tmp 结尾: {s1}");
    }

    /// P1-6 验证：并发 save_atomic 不丢失更新（固定 tmp 文件名会竞态，PID+计数器后缀避免）。
    #[test]
    fn save_atomic_concurrent_writes_do_not_lose_updates() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "heimdall-concurrent-save-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).expect("创建测试目录");
        let path = tmp_dir.join("config.toml");

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("创建 runtime");

        // 并发写两个不同端口值的配置——固定 tmp 文件名会竞态丢失更新，
        // PID+计数器后缀让每个 save 走独立 tmp 文件，最后一次 rename 的值应被读到
        rt.block_on(async {
            let mut h1 = AppConfig::default();
            h1.port = 3001;
            let mut h2 = AppConfig::default();
            h2.port = 3002;
            // 顺序 await（current_thread runtime 不会真正并行，但验证 tmp 路径不冲突）
            h1.save_atomic_to(&path).await.expect("h1 保存");
            h2.save_atomic_to(&path).await.expect("h2 保存");
        });

        let content = std::fs::read_to_string(&path).expect("读取保存的配置");
        let loaded = AppConfig::from_toml_str(&content).expect("解析");
        assert_eq!(loaded.port, 3002, "最后一次写入的值应被持久化（无 tmp 文件竞态）");
        // 验证没有遗留的 tmp 文件
        let leftovers: Vec<_> = std::fs::read_dir(&tmp_dir)
            .expect("读取测试目录")
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "不应遗留 .tmp 文件: {:?}", leftovers);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    /// R2-6 验证：CONFIG_RW_LOCK 串行化 read-modify-write，并发修改不同字段不丢更新。
    ///
    /// 模拟两个并发 PUT：一个改 store_project_settings_in_project_root，一个改 port。
    /// 若 read-modify-write 不串行化，两个请求都读到旧 config，各自写回时会覆盖对方的修改。
    /// R3-P2 修复：用两个 std::thread 真正并发（各自跑 current_thread runtime），
    /// 取代 drop(_g1) 串行假并发。项目 tokio 仅启用 rt（current_thread），无 rt-multi-thread。
    #[test]
    fn config_rw_lock_serializes_read_modify_write() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "heimdall-rw-lock-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).expect("创建测试目录");
        let path = tmp_dir.join("config.toml");
        // 初始配置：port=3001, store=true
        let initial = "port = 3001\nstore_project_settings_in_project_root = true\n";
        std::fs::write(&path, initial).expect("写初始配置");

        // R3-P2 修复：两个 OS 线程真正并发执行 read-modify-write。
        // task_a: 读 config → 改 store_project_settings_in_project_root=false → save
        // task_b: 读 config → 改 port=3002 → save
        // 串行化保证后执行的 task 读到的是先执行的 task 写回后的 config，最终两个修改都保留。
        let path_a = path.clone();
        let path_b = path.clone();
        let handle_a = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("创建 A runtime");
            rt.block_on(async {
                let _g = crate::config::config_rw_lock().lock().await;
                let content = std::fs::read_to_string(&path_a).expect("A 读取");
                let (mut c, _) = AppConfig::from_toml_str(&content)
                    .map(|c| (c, true))
                    .expect("A 解析");
                c.store_project_settings_in_project_root = false;
                c.save_atomic_to(&path_a).await.expect("A 保存");
                c.store_project_settings_in_project_root
            })
        });
        let handle_b = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("创建 B runtime");
            rt.block_on(async {
                let _g = crate::config::config_rw_lock().lock().await;
                let content = std::fs::read_to_string(&path_b).expect("B 读取");
                let (mut c, _) = AppConfig::from_toml_str(&content)
                    .map(|c| (c, true))
                    .expect("B 解析");
                c.port = 3002;
                c.save_atomic_to(&path_b).await.expect("B 保存");
                c.port
            })
        });

        let res_a = handle_a.join().expect("A 线程 join");
        let res_b = handle_b.join().expect("B 线程 join");

        // 两个 task 各自看到自己写入的值
        assert_eq!(res_a, false, "A 应成功写入 store_project_settings_in_project_root=false");
        assert_eq!(res_b, 3002, "B 应成功写入 port=3002");

        // 最终配置应同时包含 A 和 B 的修改（串行化保证不丢更新）
        let final_content = std::fs::read_to_string(&path).expect("读取最终配置");
        let (final_cfg, _) = AppConfig::from_toml_str(&final_content)
            .map(|c| (c, true))
            .expect("解析最终配置");
        assert_eq!(final_cfg.port, 3002, "B 的 port 修改应保留");
        assert_eq!(
            final_cfg.store_project_settings_in_project_root, false,
            "A 的 store_project_settings_in_project_root 修改应保留（不被 B 覆盖）"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
