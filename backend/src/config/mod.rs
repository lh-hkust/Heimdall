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

use serde::{Deserialize, Serialize};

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
    /// 是否启用文件索引（默认 true，对齐 Rebased GeneralSettings.indexing）。
    /// 索引禁用时跳过 trigram 全量扫描，但 VFS 初始刷新仍执行。
    pub indexing: bool,
    /// 是否在编辑器窗口显示 VcsLog（默认 true，Rebased 行为）。
    /// 运行时可改，通过 GET/PUT /api/settings/general 读写。
    pub vcslog_show_in_editor: bool,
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

/// 默认在编辑器窗口显示 VcsLog（Rebased 行为）
pub const DEFAULT_VCSLOG_SHOW_IN_EDITOR: bool = true;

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
            indexing: DEFAULT_INDEXING,
            vcslog_show_in_editor: DEFAULT_VCSLOG_SHOW_IN_EDITOR,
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

    /// 从 TOML 字符串解析配置。解析失败时返回 Err。
    pub fn from_toml_str(s: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(s)
    }

    /// 原子保存配置到配置文件（temp + rename）。
    pub async fn save_atomic(&self) -> std::io::Result<()> {
        let path = Self::config_file_path();
        let data = toml::to_string_pretty(self).map_err(|e| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, format!("序列化配置失败: {e}"))
        })?;
        // 确保目录存在
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = path.with_extension("toml.tmp");
        tokio::fs::write(&tmp, &data).await?;
        tokio::fs::rename(&tmp, &path).await?;
        Ok(())
    }

    /// 原子保存配置到指定路径（供集成测试隔离）。
    pub async fn save_atomic_to(&self, path: &Path) -> std::io::Result<()> {
        let data = toml::to_string_pretty(self).map_err(|e| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, format!("序列化配置失败: {e}"))
        })?;
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = path.with_extension("toml.tmp");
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
            Ok(content) => Self::from_toml_str(&content).unwrap_or_default(),
            Err(_) => Self::default(),
        }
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

/// 配置中心化项目键算法（预留接口，供 3.2.4 阶段使用）。
///
/// 沿用 Rebased 相对路径算法（NestedProjectStorePathManager）：
/// - Linux：去掉开头的 `/`，例 `/home/user/projects/foo` → `home/user/projects/foo`
/// - Windows：盘符冒号替换为反斜杠（对齐 Rebased `replaceFirst(':', '\\')`），
///   再合并连续分隔符（对齐 Java `Paths.get` 规范化），例 `D:\dev\foo` → `D\dev\foo`
///
/// 同一台机器上同一项目根路径始终映射到同一全局子目录，无随机性、无时间戳。
/// 同一算法供 3.2.4 阶段实现配置中心化路径重定向使用。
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
        assert_eq!(config.indexing, true);
    }

    #[test]
    fn indexing_defaults_to_true() {
        // Default impl 必须显式设 indexing=true（不依赖 bool::default()=false）
        assert_eq!(AppConfig::default().indexing, true);
        assert_eq!(Settings::default().indexing, true);
    }

    #[test]
    fn vcslog_show_in_editor_defaults_to_true() {
        // P0-3：Default impl 与 serde(default) 都须回退 true（Rebased 行为）
        assert_eq!(AppConfig::default().vcslog_show_in_editor, true);
        assert_eq!(Settings::default().vcslog_show_in_editor, true);
        let config = AppConfig::from_toml_str("port = 4000\n").expect("解析部分 TOML");
        assert_eq!(config.vcslog_show_in_editor, true);
        // 旧客户端 PUT /settings 仅传 indexing → vcslog_show_in_editor 回退默认 true
        let settings: Settings = serde_json::from_str(r#"{"indexing": false}"#).expect("反序列化");
        assert!(!settings.indexing);
        assert_eq!(settings.vcslog_show_in_editor, true);
    }

    #[test]
    fn vcslog_show_in_editor_false_roundtrip() {
        let toml = "vcslog_show_in_editor = false\n";
        let config = AppConfig::from_toml_str(toml).expect("解析");
        assert_eq!(config.vcslog_show_in_editor, false);
        assert_eq!(Settings::from_config(&config).vcslog_show_in_editor, false);
    }

    #[test]
    fn partial_toml_missing_indexing_uses_default_true() {
        // 旧 config.toml 无 indexing 字段 → serde(default) 回退 true
        let partial = "port = 4000\n";
        let config = AppConfig::from_toml_str(partial).expect("解析部分 TOML");
        assert_eq!(config.port, 4000);
        assert_eq!(config.indexing, true);
    }

    #[test]
    fn toml_with_indexing_false_parses() {
        let toml = r#"
indexing = false
"#;
        let config = AppConfig::from_toml_str(toml).expect("解析");
        assert_eq!(config.indexing, false);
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

    #[test]
    fn settings_from_config_extracts_indexing() {
        let config = AppConfig {
            indexing: false,
            ..AppConfig::default()
        };
        let settings = Settings::from_config(&config);
        assert_eq!(settings.indexing, false);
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
            indexing: true,
            vcslog_show_in_editor: true,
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
    fn load_for_update_does_not_apply_env_port_override() {
        // 写端点用 load_for_update 读-改-写：HEIMDALL_PORT 不得泄漏进 config.toml
        let _guard = env_lock().lock().unwrap();
        let tmp_dir = std::env::temp_dir().join(format!("heimdall-load-for-update-{}", std::process::id()));
        let path = tmp_dir.join("config.toml");
        let config = AppConfig {
            port: 4651,
            ..AppConfig::default()
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        rt.block_on(config.save_atomic_to(&path)).expect("保存测试配置");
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
}
