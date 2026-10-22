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
    fn set(&self, service: &str, account: &str, username: &str, password: &str) -> Result<(), String>;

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

    fn set(&self, service: &str, account: &str, username: &str, password: &str) -> Result<(), String> {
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

    fn set(&self, service: &str, account: &str, username: &str, password: &str) -> Result<(), String> {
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
    /// 索引文件路径：~/.heimdall/credentials.json
    index: Mutex<Vec<CredentialEntry>>,
    index_path: std::path::PathBuf,
    is_memory_fallback: bool,
}

impl CredentialStoreManager {
    /// 创建凭证存储管理器，自动选择后端。
    pub fn new() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
        let heimdall_dir = home.join(".heimdall");
        let _ = std::fs::create_dir_all(&heimdall_dir);
        let index_path = heimdall_dir.join("credentials.json");

        // 探测 keyring 是否可用：尝试一个无害的 get 操作
        let keyring_available = KeyringBackend::probe();

        if keyring_available {
            let backend = KeyringBackend;
            let index = Self::load_index(&index_path);
            Self {
                backend: Box::new(backend),
                index: Mutex::new(index),
                index_path,
                is_memory_fallback: false,
            }
        } else {
            eprintln!("Heimdall: keyring crate 不可用，降级到内存缓存（重启后丢失）");
            let index = Self::load_index(&index_path);
            Self {
                backend: Box::new(MemoryBackend::new()),
                index: Mutex::new(index),
                index_path,
                is_memory_fallback: true,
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
    fn save_index(path: &std::path::Path, index: &[CredentialEntry]) {
        if let Ok(data) = serde_json::to_string_pretty(index) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, &data).is_ok() {
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }

    /// 是否为内存缓存降级模式。
    pub fn is_memory_fallback(&self) -> bool {
        self.is_memory_fallback
    }

    /// 构建 HTTPS 凭证的 account key。
    /// 格式：`scheme://login@host`（对齐 Rebased makeKey）。
    pub fn https_account(scheme: &str, login: &str, host: &str) -> String {
        format!("{scheme}://{login}@{host}")
    }

    /// 从 git ASKPASS prompt 解析 URL 并构建 account key。
    /// prompt 格式如：`"Password for 'https://alice@github.com':"`
    /// 或 `"Username for 'https://github.com':"`
    pub fn account_from_prompt(prompt: &str) -> Option<(String, PromptKind)> {
        askpass::parse_prompt(prompt)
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
            (user.to_string(), host_part.split('/').next().unwrap_or(host_part).to_string())
        } else {
            (String::new(), rest.split('/').next().unwrap_or(rest).to_string())
        };
        Self::https_account(scheme, &login, &host)
    }
}

impl CredentialStore for CredentialStoreManager {
    fn get(&self, service: &str, account: &str) -> Option<(String, String)> {
        self.backend.get(service, account)
    }

    fn set(&self, service: &str, account: &str, username: &str, password: &str) -> Result<(), String> {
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
        let account = CredentialStoreManager::https_account_from_url("https://alice@github.com/alice/repo.git");
        assert_eq!(account, "https://alice@github.com");
    }

    #[test]
    fn test_https_account_from_url_without_user() {
        let account = CredentialStoreManager::https_account_from_url("https://github.com/alice/repo.git");
        assert_eq!(account, "https://@github.com");
    }

    #[test]
    fn test_memory_backend_roundtrip() {
        let backend = MemoryBackend::new();
        // set
        backend
            .set("heimdall.git", "https://alice@github.com", "alice", "token123")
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
            .set("heimdall.git", "https://alice@github.com", "alice", "token_alice")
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
            .set("heimdall.git", "https://user@github.com", "user", "gh_token")
            .unwrap();
        backend
            .set("heimdall.git", "https://user@gitee.com", "user", "gitee_token")
            .unwrap();
        backend
            .set("heimdall.git", "https://user@gitlab.company.com", "user", "gl_token")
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
            .set("heimdall.git", "https://alice@github.com", "alice", "token_alice")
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
        let manager = CredentialStoreManager::new();
        // set
        manager
            .set("heimdall.git", "https://alice@github.com", "alice", "token123")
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
        assert_eq!(manager.get("heimdall.git", "https://alice@github.com"), None);
        // list after delete
        assert_eq!(manager.list("heimdall.git").len(), 0);
    }
}
