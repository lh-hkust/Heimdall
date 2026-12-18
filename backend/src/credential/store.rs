//! CredentialStore trait + keyring 后端 + 内存缓存降级。

use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 固定 service 名（对齐 Rebased CredentialAttributes.service）。
pub const CREDENTIAL_SERVICE: &str = "heimdall.git";

/// 凭证条目（不含密码明文，用于 list 返回）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CredentialEntry {
    pub service: String,
    pub account: String,
    pub username: Option<String>,
}

/// 凭证存储抽象 trait。
pub trait CredentialStore: Send + Sync {
    /// 从 keychain 读取凭证，返回 (username, password)；未命中返回 None。
    fn get(&self, service: &str, account: &str) -> Option<(String, String)>;

    /// 存储凭证到 keychain。
    fn set(
        &self,
        service: &str,
        account: &str,
        username: &str,
        password: &str,
    ) -> Result<(), String>;

    /// 删除 keychain 中的凭证。
    fn delete(&self, service: &str, account: &str) -> Result<(), String>;

    /// 列出 keychain 中指定 service 下的凭证条目（不含密码明文）。
    fn list(&self, service: &str) -> Vec<CredentialEntry>;
}

/// keyring crate 后端（跨平台：Windows CredMan / macOS Keychain / Linux Secret Service）。
pub struct KeyringBackend;

impl KeyringBackend {
    /// 探测 keyring 是否可用：尝试一个无害的 get 操作。
    /// keyring 在无 keychain 环境（如无 D-Bus 的 Linux 服务器）下会返回 Err。
    pub fn probe() -> bool {
        let test_service = "heimdall.git.probe";
        let test_account = "probe";
        match keyring::Entry::new(test_service, test_account) {
            Ok(entry) => {
                // 尝试 get_password——NoEntry 表示 keychain 可用但无此条目
                match entry.get_password() {
                    Ok(_) => true,
                    Err(keyring::Error::NoEntry) => true,
                    Err(e) => {
                        eprintln!("Heimdall: keyring 探测失败，降级到内存缓存: {e}");
                        false
                    }
                }
            }
            Err(e) => {
                eprintln!("Heimdall: keyring Entry 创建失败，降级到内存缓存: {e}");
                false
            }
        }
    }

    /// 探测 keychain 中指定条目是否存在。
    /// 返回 true 表示条目存在或状态不确定（临时不可用时保守保留）。
    /// 返回 false 仅当确认 NoEntry（条目确实不存在）。
    /// 这用于索引同步：仅 NoEntry 时删除幽灵条目，其他错误保留条目避免误删。
    pub fn entry_exists(&self, service: &str, account: &str) -> bool {
        let entry = match keyring::Entry::new(service, account) {
            Ok(e) => e,
            Err(e) => {
                eprintln!(
                    "Heimdall: keyring Entry 创建失败 (service={service}, account={account}): {e}"
                );
                return true; // 保守保留——不确定时不清除
            }
        };
        match entry.get_password() {
            Ok(_) => true,
            Err(keyring::Error::NoEntry) => false, // 确认不存在
            Err(e) => {
                eprintln!("Heimdall: keyring get 失败 (service={service}, account={account}): {e}——保守保留索引条目");
                true // 临时不可用时保守保留
            }
        }
    }
}

impl CredentialStore for KeyringBackend {
    fn get(&self, service: &str, account: &str) -> Option<(String, String)> {
        let entry = keyring::Entry::new(service, account).ok()?;
        match entry.get_password() {
            Ok(password) => {
                // keyring crate 的 get_password 只返回密码，username 需要单独存储。
                // 我们将 username 和 password 一起存储为 JSON：{"u":"...","p":"..."}
                // 这样 get 时可以同时返回 username 和 password。
                match serde_json::from_str::<CredentialPayload>(&password) {
                    Ok(payload) => Some((payload.u, payload.p)),
                    Err(_) => {
                        // 兼容直接存储密码的旧格式
                        Some((String::new(), password))
                    }
                }
            }
            Err(keyring::Error::NoEntry) => None,
            Err(e) => {
                eprintln!("Heimdall: keyring get 失败 (service={service}, account={account}): {e}");
                None
            }
        }
    }

    fn set(
        &self,
        service: &str,
        account: &str,
        username: &str,
        password: &str,
    ) -> Result<(), String> {
        let entry = keyring::Entry::new(service, account).map_err(|e| e.to_string())?;
        // 将 username + password 一起存储为 JSON
        let payload = CredentialPayload {
            u: username.to_string(),
            p: password.to_string(),
        };
        let json = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
        entry.set_password(&json).map_err(|e| e.to_string())
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(service, account).map_err(|e| e.to_string())?;
        match entry.delete_credential() {
            Ok(()) => Ok(()),
            Err(keyring::Error::NoEntry) => Ok(()), // 已删除视为成功
            Err(e) => Err(e.to_string()),
        }
    }

    fn list(&self, service: &str) -> Vec<CredentialEntry> {
        // keyring crate 不支持枚举已存条目。
        // 凭证列表由主服务维护（AppState 中的内存索引），keyring 仅用于 get/set/delete。
        // 这里返回空列表，实际列表由 CredentialStoreManager 管理。
        let _ = service;
        Vec::new()
    }
}

/// 内存缓存后端（keyring 不可用时的降级方案）。
pub struct MemoryBackend {
    entries: Mutex<HashMap<(String, String), (String, String)>>,
}

impl MemoryBackend {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }
}

impl CredentialStore for MemoryBackend {
    fn get(&self, service: &str, account: &str) -> Option<(String, String)> {
        let entries = self.entries.lock().ok()?;
        entries
            .get(&(service.to_string(), account.to_string()))
            .cloned()
    }

    fn set(
        &self,
        service: &str,
        account: &str,
        username: &str,
        password: &str,
    ) -> Result<(), String> {
        let mut entries = self.entries.lock().map_err(|e| e.to_string())?;
        entries.insert(
            (service.to_string(), account.to_string()),
            (username.to_string(), password.to_string()),
        );
        Ok(())
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), String> {
        let mut entries = self.entries.lock().map_err(|e| e.to_string())?;
        entries.remove(&(service.to_string(), account.to_string()));
        Ok(())
    }

    fn list(&self, service: &str) -> Vec<CredentialEntry> {
        let entries = match self.entries.lock() {
            Ok(e) => e,
            Err(_) => return Vec::new(),
        };
        entries
            .iter()
            .filter(|((svc, _), _)| svc == service)
            .map(|((svc, acc), (username, _))| CredentialEntry {
                service: svc.clone(),
                account: acc.clone(),
                username: Some(username.clone()),
            })
            .collect()
    }
}

/// 凭证存储管理器：封装后端选择 + 凭证索引 + 内存索引。
///
/// 后端选择优先级：keyring crate → 内存缓存降级。
/// 凭证索引方案（D4）：
/// - HTTPS: account = `scheme://login@host`
/// - SSH passphrase: account = `ssh:key:<sha256(key_path)[..16]>`
pub struct CredentialStoreManager {
    backend: Box<dyn CredentialStore>,
    /// 持久化索引：记录已存凭证的 service + account + username（不含密码）。
    /// keyring 后端不支持枚举，用持久化索引文件补充 list 功能。
    /// 索引文件路径：随 `config_dir()` 走（尊重 `HEIMDALL_CONFIG_PATH`，R6 V-4 修复）。
    index: Mutex<Vec<CredentialEntry>>,
    index_path: std::path::PathBuf,
}

impl CredentialStoreManager {
    /// 创建凭证存储管理器，自动选择后端。
    ///
    /// 启动时同步索引与 keychain：清理 keychain 中已不存在但索引中仍有的幽灵条目
    /// （R1 审查问题 2.1.2：索引与 keychain 不一致风险）。
    ///
    /// R6 V-4 修复（R5 审计 §2.1.4）：`index_path` 随 `config_dir()` 走（尊重
    /// `HEIMDALL_CONFIG_PATH`），与 `state.rs` 的 `projects_path` 同模式——
    /// 原实现硬编码 `~/.heimdall/credentials.json`，多实例共享同一文件，
    /// `save_index` 用固定 tmp 名 + rename 存在与 V-1 相同的跨进程竞态风险。
    pub fn new() -> Self {
        let heimdall_dir = crate::config::AppConfig::config_dir();
        let _ = std::fs::create_dir_all(&heimdall_dir);
        let index_path = heimdall_dir.join("credentials.json");

        // 探测 keyring 是否可用：尝试一个无害的 get 操作
        let keyring_available = KeyringBackend::probe();

        if keyring_available {
            let backend = KeyringBackend;
            let mut index = Self::load_index(&index_path);
            // 同步索引：清理 keychain 中已不存在的幽灵条目。
            // 仅当 entry_exists 返回 false（确认 NoEntry）时删除，
            // 临时不可用（macOS Keychain 锁定、Linux D-Bus 未就绪）时保守保留。
            let before = index.len();
            index.retain(|e| backend.entry_exists(&e.service, &e.account));
            if index.len() < before {
                eprintln!(
                    "Heimdall: 凭证索引同步——清理 {} 个幽灵条目（keychain 中已不存在）",
                    before - index.len()
                );
                Self::save_index(&index_path, &index);
            }
            Self {
                backend: Box::new(backend),
                index: Mutex::new(index),
                index_path,
            }
        } else {
            eprintln!("Heimdall: keyring crate 不可用，降级到内存缓存（重启后丢失）");
            let index = Self::load_index(&index_path);
            Self {
                backend: Box::new(MemoryBackend::new()),
                index: Mutex::new(index),
                index_path,
            }
        }
    }

    /// 加载持久化索引文件。
    fn load_index(path: &std::path::Path) -> Vec<CredentialEntry> {
        match std::fs::read_to_string(path) {
            Ok(content) => serde_json::from_str(&content).unwrap_or_default(),
            Err(_) => Vec::new(),
        }
    }

    /// 保存持久化索引文件。
    ///
    /// R6 V-4 修复（R5 审计 §2.1.4）：tmp 名带 PID 后缀（`credentials.json.tmp.<pid>`），
    /// 与 `state.rs::save_projects` 同模式——即使两个 heimdall 实例共享同一 config_dir，
    /// 不同 PID 的 tmp 名不互抢，`rename` 各自的 tmp → credentials.json 串行落地。
    fn save_index(path: &std::path::Path, index: &[CredentialEntry]) {
        if let Ok(data) = serde_json::to_string_pretty(index) {
            let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
            if std::fs::write(&tmp, &data).is_ok() {
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }

    /// 测试用构造函数：使用 MemoryBackend + 指定索引路径，避免污染真实 keychain。
    #[cfg(test)]
    fn new_for_test(index_path: std::path::PathBuf) -> Self {
        let index = Self::load_index(&index_path);
        Self {
            backend: Box::new(MemoryBackend::new()),
            index: Mutex::new(index),
            index_path,
        }
    }

    /// 构建 HTTPS 凭证的 account key。
    /// 格式：`scheme://login@host`（对齐 Rebased makeKey）。
    pub fn https_account(scheme: &str, login: &str, host: &str) -> String {
        format!("{scheme}://{login}@{host}")
    }

    /// 构建 SSH passphrase 的 account key。
    /// 格式：`ssh:key:<sha256(key_path)[..16]>`
    pub fn ssh_account(key_path: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(key_path.as_bytes());
        let hash = hasher.finalize();
        let hex: String = hash.iter().map(|b| format!("{:02x}", b)).collect();
        format!("ssh:key:{}", &hex[..16])
    }

    /// 从 URL 构建 HTTPS account key。
    /// URL 如 `https://github.com/alice/repo.git` 或 `https://alice@github.com/alice/repo.git`
    pub fn https_account_from_url(url: &str) -> String {
        // 解析 scheme
        let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
        // 解析 login@host
        let (login, host) = if let Some((user, host_part)) = rest.split_once('@') {
            (
                user.to_string(),
                host_part.split('/').next().unwrap_or(host_part).to_string(),
            )
        } else {
            (
                String::new(),
                rest.split('/').next().unwrap_or(rest).to_string(),
            )
        };
        Self::https_account(scheme, &login, &host)
    }
}

impl CredentialStore for CredentialStoreManager {
    fn get(&self, service: &str, account: &str) -> Option<(String, String)> {
        self.backend.get(service, account)
    }

    fn set(
        &self,
        service: &str,
        account: &str,
        username: &str,
        password: &str,
    ) -> Result<(), String> {
        self.backend.set(service, account, username, password)?;
        // 更新持久化索引
        if let Ok(mut index) = self.index.lock() {
            index.retain(|e| !(e.service == service && e.account == account));
            index.push(CredentialEntry {
                service: service.to_string(),
                account: account.to_string(),
                username: Some(username.to_string()),
            });
            Self::save_index(&self.index_path, &index);
        }
        Ok(())
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), String> {
        self.backend.delete(service, account)?;
        // 更新持久化索引
        if let Ok(mut index) = self.index.lock() {
            index.retain(|e| !(e.service == service && e.account == account));
            Self::save_index(&self.index_path, &index);
        }
        Ok(())
    }

    fn list(&self, service: &str) -> Vec<CredentialEntry> {
        // keyring 后端不支持枚举，用内存索引返回。
        // 内存缓存后端也通过索引返回（统一接口）。
        if let Ok(index) = self.index.lock() {
            index
                .iter()
                .filter(|e| e.service == service)
                .cloned()
                .collect()
        } else {
            Vec::new()
        }
    }
}

/// 内部存储格式：将 username + password 一起存储为 JSON。
#[derive(serde::Serialize, serde::Deserialize)]
struct CredentialPayload {
    u: String,
    p: String,
}

/// ASKPASS prompt 解析结果。
#[derive(Debug, Clone, PartialEq)]
pub enum PromptKind {
    /// 请求用户名
    Username,
    /// 请求密码
    Password,
}

pub mod askpass {
    use super::PromptKind;

    /// 解析 git ASKPASS prompt 字符串。
    ///
    /// prompt 格式：
    /// - `"Username for 'https://github.com':"` — 请求用户名
    /// - `"Password for 'https://alice@github.com':"` — 请求密码
    ///
    /// 返回 (account_key, prompt_kind)，account_key 为 `scheme://login@host`。
    pub fn parse_prompt(prompt: &str) -> Option<(String, PromptKind)> {
        let prompt = prompt.trim();

        // 判断请求类型
        let kind = if prompt.starts_with("Username") {
            PromptKind::Username
        } else if prompt.starts_with("Password") {
            PromptKind::Password
        } else {
            return None;
        };

        // 提取 URL（单引号内的部分）
        let url_start = prompt.find('\'')?;
        let url_end = prompt.rfind('\'')?;
        if url_end <= url_start {
            return None;
        }
        let url = &prompt[url_start + 1..url_end];

        // 解析 URL 构建 account key
        let account = super::CredentialStoreManager::https_account_from_url(url);
        Some((account, kind))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_https_account_format() {
        let account = CredentialStoreManager::https_account("https", "alice", "github.com");
        assert_eq!(account, "https://alice@github.com");
    }

    #[test]
    fn test_https_account_multi_user() {
        let alice = CredentialStoreManager::https_account("https", "alice", "github.com");
        let bob = CredentialStoreManager::https_account("https", "bob", "github.com");
        assert_ne!(alice, bob);
    }

    #[test]
    fn test_ssh_account_format() {
        let account = CredentialStoreManager::ssh_account("/home/user/.ssh/id_ed25519");
        assert!(account.starts_with("ssh:key:"));
        assert_eq!(account.len(), "ssh:key:".len() + 16);
    }

    #[test]
    fn test_ssh_account_consistent() {
        let a1 = CredentialStoreManager::ssh_account("/home/user/.ssh/id_ed25519");
        let a2 = CredentialStoreManager::ssh_account("/home/user/.ssh/id_ed25519");
        assert_eq!(a1, a2);
    }

    #[test]
    fn test_parse_prompt_username() {
        let prompt = "Username for 'https://github.com':";
        let result = askpass::parse_prompt(prompt);
        assert!(result.is_some());
        let (account, kind) = result.unwrap();
        assert_eq!(account, "https://@github.com");
        assert_eq!(kind, PromptKind::Username);
    }

    #[test]
    fn test_parse_prompt_password() {
        let prompt = "Password for 'https://alice@github.com':";
        let result = askpass::parse_prompt(prompt);
        assert!(result.is_some());
        let (account, kind) = result.unwrap();
        assert_eq!(account, "https://alice@github.com");
        assert_eq!(kind, PromptKind::Password);
    }

    #[test]
    fn test_parse_prompt_invalid() {
        assert!(askpass::parse_prompt("invalid prompt").is_none());
        assert!(askpass::parse_prompt("").is_none());
    }

    #[test]
    fn test_https_account_from_url_with_user() {
        let account = CredentialStoreManager::https_account_from_url(
            "https://alice@github.com/alice/repo.git",
        );
        assert_eq!(account, "https://alice@github.com");
    }

    #[test]
    fn test_https_account_from_url_without_user() {
        let account =
            CredentialStoreManager::https_account_from_url("https://github.com/alice/repo.git");
        assert_eq!(account, "https://@github.com");
    }

    #[test]
    fn test_memory_backend_roundtrip() {
        let backend = MemoryBackend::new();
        // set
        backend
            .set(
                "heimdall.git",
                "https://alice@github.com",
                "alice",
                "token123",
            )
            .unwrap();
        // get
        let result = backend.get("heimdall.git", "https://alice@github.com");
        assert_eq!(result, Some(("alice".to_string(), "token123".to_string())));
        // delete
        backend
            .delete("heimdall.git", "https://alice@github.com")
            .unwrap();
        // get after delete
        let result = backend.get("heimdall.git", "https://alice@github.com");
        assert_eq!(result, None);
    }

    #[test]
    fn test_memory_backend_multi_account() {
        let backend = MemoryBackend::new();
        backend
            .set(
                "heimdall.git",
                "https://alice@github.com",
                "alice",
                "token_alice",
            )
            .unwrap();
        backend
            .set("heimdall.git", "https://bob@github.com", "bob", "token_bob")
            .unwrap();
        // 各自命中
        assert_eq!(
            backend.get("heimdall.git", "https://alice@github.com"),
            Some(("alice".to_string(), "token_alice".to_string()))
        );
        assert_eq!(
            backend.get("heimdall.git", "https://bob@github.com"),
            Some(("bob".to_string(), "token_bob".to_string()))
        );
    }

    #[test]
    fn test_memory_backend_multi_platform() {
        let backend = MemoryBackend::new();
        backend
            .set(
                "heimdall.git",
                "https://user@github.com",
                "user",
                "gh_token",
            )
            .unwrap();
        backend
            .set(
                "heimdall.git",
                "https://user@gitee.com",
                "user",
                "gitee_token",
            )
            .unwrap();
        backend
            .set(
                "heimdall.git",
                "https://user@gitlab.company.com",
                "user",
                "gl_token",
            )
            .unwrap();
        // 各自命中
        assert_eq!(
            backend.get("heimdall.git", "https://user@github.com"),
            Some(("user".to_string(), "gh_token".to_string()))
        );
        assert_eq!(
            backend.get("heimdall.git", "https://user@gitee.com"),
            Some(("user".to_string(), "gitee_token".to_string()))
        );
        assert_eq!(
            backend.get("heimdall.git", "https://user@gitlab.company.com"),
            Some(("user".to_string(), "gl_token".to_string()))
        );
    }

    #[test]
    fn test_memory_backend_list() {
        let backend = MemoryBackend::new();
        backend
            .set(
                "heimdall.git",
                "https://alice@github.com",
                "alice",
                "token_alice",
            )
            .unwrap();
        backend
            .set("heimdall.git", "https://bob@github.com", "bob", "token_bob")
            .unwrap();
        let list = backend.list("heimdall.git");
        assert_eq!(list.len(), 2);
        // list 不含密码
        assert!(list.iter().all(|e| e.username.is_some()));
    }

    #[test]
    fn test_credential_store_manager_roundtrip() {
        let tmp = std::env::temp_dir().join(format!(
            "heimdall-cred-test-roundtrip-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&tmp);
        let manager = CredentialStoreManager::new_for_test(tmp.clone());
        // set
        manager
            .set(
                "heimdall.git",
                "https://alice@github.com",
                "alice",
                "token123",
            )
            .unwrap();
        // get
        let result = manager.get("heimdall.git", "https://alice@github.com");
        assert_eq!(result, Some(("alice".to_string(), "token123".to_string())));
        // list
        let list = manager.list("heimdall.git");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].account, "https://alice@github.com");
        // delete
        manager
            .delete("heimdall.git", "https://alice@github.com")
            .unwrap();
        // get after delete
        assert_eq!(
            manager.get("heimdall.git", "https://alice@github.com"),
            None
        );
        // list after delete
        assert_eq!(manager.list("heimdall.git").len(), 0);
        let _ = std::fs::remove_file(&tmp);
    }

    /// R1 审查问题 2.1.1：login 缺失场景回退查找。
    /// 用户存储 `https://alice@github.com`（含 login），但 git clone URL 为
    /// `https://github.com/alice/repo.git`（无 login）时，ASKPASS prompt 为
    /// `"Password for 'https://github.com':"`，解析出 `https://@github.com`
    /// （login 为空），精确匹配失败。回退查找：列出该 host 下所有凭证取第一个。
    #[test]
    fn test_login_missing_fallback_lookup() {
        let tmp = std::env::temp_dir().join(format!(
            "heimdall-cred-test-fallback-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&tmp);
        let manager = CredentialStoreManager::new_for_test(tmp.clone());
        // 存储含 login 的凭证
        manager
            .set(
                "heimdall.git",
                "https://alice@github.com",
                "alice",
                "token_alice",
            )
            .unwrap();
        // 精确匹配命中
        assert_eq!(
            manager.get("heimdall.git", "https://alice@github.com"),
            Some(("alice".to_string(), "token_alice".to_string()))
        );
        // login 为空的精确匹配不命中
        assert_eq!(manager.get("heimdall.git", "https://@github.com"), None);
        // 回退查找：列出该 host 下所有凭证，取第一个匹配
        // 模拟 askpass.rs 中的回退逻辑
        let entries = manager.list("heimdall.git");
        let fallback = entries.iter().find_map(|entry| {
            // entry.account 格式为 scheme://login@host
            if let Some(entry_host) = entry.account.split("://").nth(1) {
                if let Some(login_at_host) = entry_host.split('@').nth(1) {
                    if login_at_host == "github.com" {
                        return manager.get("heimdall.git", &entry.account);
                    }
                }
            }
            None
        });
        assert_eq!(
            fallback,
            Some(("alice".to_string(), "token_alice".to_string()))
        );
        let _ = std::fs::remove_file(&tmp);
    }

    /// R1 审查问题 2.1.1 + R2 N1 修正：多账号 login 缺失场景不回退（避免取错账号）。
    /// 单账号 login 缺失场景回退查找（安全）。
    #[test]
    fn test_login_missing_fallback_multi_account_no_fallback() {
        let tmp = std::env::temp_dir().join(format!(
            "heimdall-cred-test-fallback-multi-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&tmp);
        let manager = CredentialStoreManager::new_for_test(tmp.clone());
        manager
            .set(
                "heimdall.git",
                "https://alice@github.com",
                "alice",
                "token_alice",
            )
            .unwrap();
        manager
            .set("heimdall.git", "https://bob@github.com", "bob", "token_bob")
            .unwrap();
        // 回退查找：列出该 host 下所有凭证，多账号时不回退（N1 修正）
        let entries = manager.list("heimdall.git");
        let matching: Vec<_> = entries
            .iter()
            .filter(|entry| {
                if let Some(entry_host) = entry.account.split("://").nth(1) {
                    if let Some(login_at_host) = entry_host.split('@').nth(1) {
                        return login_at_host == "github.com";
                    }
                }
                false
            })
            .collect();
        // 多账号匹配时不应回退（matching.len() > 1）
        assert_eq!(matching.len(), 2, "应有两个匹配该 host 的凭证");
        // N1 修正：多账号时不回退——模拟 askpass.rs 的逻辑
        let fallback = if matching.len() == 1 {
            manager.get("heimdall.git", &matching[0].account)
        } else {
            None // 多账号时不回退
        };
        assert!(fallback.is_none(), "多账号 login 缺失时不回退（N1 修正）");
        let _ = std::fs::remove_file(&tmp);
    }

    /// R2 N1 修正：单账号 login 缺失场景回退查找（安全）。
    #[test]
    fn test_login_missing_fallback_single_account() {
        let tmp = std::env::temp_dir().join(format!(
            "heimdall-cred-test-fallback-single-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&tmp);
        let manager = CredentialStoreManager::new_for_test(tmp.clone());
        manager
            .set(
                "heimdall.git",
                "https://alice@github.com",
                "alice",
                "token_alice",
            )
            .unwrap();
        // 单账号 login 缺失场景：回退查找应命中
        let entries = manager.list("heimdall.git");
        let matching: Vec<_> = entries
            .iter()
            .filter(|entry| {
                if let Some(entry_host) = entry.account.split("://").nth(1) {
                    if let Some(login_at_host) = entry_host.split('@').nth(1) {
                        return login_at_host == "github.com";
                    }
                }
                false
            })
            .collect();
        assert_eq!(matching.len(), 1, "应有一个匹配该 host 的凭证");
        // 单账号时回退查找应命中
        let fallback = if matching.len() == 1 {
            manager.get("heimdall.git", &matching[0].account)
        } else {
            None
        };
        assert_eq!(
            fallback,
            Some(("alice".to_string(), "token_alice".to_string()))
        );
        let _ = std::fs::remove_file(&tmp);
    }
}
