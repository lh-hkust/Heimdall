//! GitLab 账户模型与持久化。
//!
//! 关键约束（对齐提案 §3.1 与阶段 0 的凭证存储）：
//! - **令牌只进 OS keychain**：账户清单（`~/.heimdall/gitlab_accounts.json`）只保存
//!   登录名、服务器、头像等非敏感字段；序列化结果中不得出现任何令牌；
//! - 账户 id 稳定且可推导（`<host>#<login>`），便于凭证 key 与项目默认账户引用；
//! - 文件写入使用 `tmp + rename`（tmp 名带 PID，避免多实例互抢，沿用
//!   `state.rs::save_projects` 的跨进程隔离做法）；
//! - 支持项目级默认账户（多项目使用不同 GitLab 身份）。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::error::{GitlabError, GitlabResult};
use crate::server::GitlabServer;

/// 令牌在 keychain 中使用的 service 名。
pub const GITLAB_CREDENTIAL_SERVICE: &str = "heimdall.gitlab";

/// 账户清单当前格式版本。
const ACCOUNTS_VERSION: u32 = 1;

/// 令牌存取抽象。
///
/// 由 backend 用既有 `CredentialStoreManager`（3.1.5 OS keychain）实现；
/// 本 crate 不直接依赖 keyring，便于用内存实现做单元测试。
pub trait TokenVault: Send + Sync {
    /// 读取令牌；未登录返回 `None`。
    fn get_token(&self, key: &str) -> Option<String>;
    /// 写入令牌。
    fn set_token(&self, key: &str, token: &str) -> Result<(), String>;
    /// 删除令牌（幂等）。
    fn delete_token(&self, key: &str) -> Result<(), String>;

    /// 把令牌登记为 git HTTPS 凭证（默认空实现）。
    fn mirror_git_credential(&self, _host: &str, _login: &str, _token: &str) -> Result<(), String> {
        Ok(())
    }

    /// 移除 git HTTPS 凭证镜像（默认空实现）。
    fn remove_git_credential(&self, _host: &str, _login: &str) {}

    /// 记录"该 host 的 git 鉴权应使用的登录名"（多账户选择，默认空实现）。
    fn set_git_preferred_login(&self, _host: &str, _login: &str) -> Result<(), String> {
        Ok(())
    }

    /// 清除该 host 的 git 鉴权登录名偏好（默认空实现）。
    fn clear_git_preferred_login(&self, _host: &str) {}
}

/// 令牌在 keychain 中的 key：`gitlab:<host>:<login>`。
pub fn token_key(server: &GitlabServer, login: &str) -> String {
    format!(
        "gitlab:{}:{}",
        server.host(),
        login.trim().to_ascii_lowercase()
    )
}

/// GitLab 账户（不含令牌）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitlabAccount {
    /// 稳定 id：`<host>#<login>`
    pub id: String,
    /// 登录名（GitLab username）
    pub login: String,
    /// 所在服务器
    pub server: GitlabServer,
    /// 展示名（GitLab name，可能为空）
    #[serde(default)]
    pub name: Option<String>,
    /// 头像 URL
    #[serde(default)]
    pub avatar_url: Option<String>,
    /// 该账户的令牌是否只读
    #[serde(default)]
    pub can_write: bool,
}

impl GitlabAccount {
    /// 由服务器 + 登录名构造账户（id 可推导，重复登录同一账户会覆盖）。
    pub fn new(server: GitlabServer, login: impl Into<String>) -> Self {
        let login = login.into();
        Self {
            id: account_id(&server, &login),
            login,
            server,
            name: None,
            avatar_url: None,
            can_write: true,
        }
    }

    /// 带展示信息的构造。
    pub fn with_profile(
        server: GitlabServer,
        login: impl Into<String>,
        name: Option<String>,
        avatar_url: Option<String>,
    ) -> Self {
        let mut account = Self::new(server, login);
        account.name = name;
        account.avatar_url = avatar_url;
        account
    }

    /// 展示名：优先真实姓名，其次登录名。
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.login)
    }

    /// 该账户令牌在 keychain 中的 key。
    pub fn credential_key(&self) -> String {
        token_key(&self.server, &self.login)
    }
}

/// 账户 id：`<host>#<login>`（login 统一小写）。
pub fn account_id(server: &GitlabServer, login: &str) -> String {
    format!(
        "{}#{}",
        server.host(),
        login.trim().to_ascii_lowercase()
    )
}

/// 账户清单文件格式。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct AccountsFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    accounts: Vec<GitlabAccount>,
    #[serde(default)]
    default_id: Option<String>,
    /// 项目路径 → 账户 id
    #[serde(default)]
    project_defaults: BTreeMap<String, String>,
    /// 项目路径 → 远程名
    #[serde(default)]
    project_remotes: BTreeMap<String, String>,
}

/// 账户清单的异步读写存储。
pub struct AccountStore {
    path: PathBuf,
    inner: Mutex<AccountsFile>,
}

impl AccountStore {
    /// 打开（或创建）账户清单。
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let mut file = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<AccountsFile>(&text) {
                Ok(parsed) if parsed.version <= ACCOUNTS_VERSION => parsed,
                Ok(parsed) => {
                    let backup = Self::backup_corrupt(&path);
                    tracing::warn!(
                        path = %path.display(),
                        version = parsed.version,
                        backup = %backup.display(),
                        "GitLab 账户清单版本过新，已备份并按空清单处理"
                    );
                    AccountsFile::default()
                }
                Err(e) => {
                    let backup = Self::backup_corrupt(&path);
                    tracing::warn!(
                        path = %path.display(),
                        error = %e,
                        backup = %backup.display(),
                        "GitLab 账户清单解析失败，已备份原文件并按空清单处理"
                    );
                    AccountsFile::default()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => AccountsFile::default(),
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "GitLab 账户清单读取失败，已按空清单处理");
                AccountsFile::default()
            }
        };
        file.version = ACCOUNTS_VERSION;
        let valid_ids: Vec<&str> = file.accounts.iter().map(|a| a.id.as_str()).collect();
        if let Some(default_id) = file.default_id.clone() {
            if !valid_ids.contains(&default_id.as_str()) {
                file.default_id = None;
            }
        }
        Self {
            path,
            inner: Mutex::new(file),
        }
    }

    fn backup_corrupt(path: &Path) -> PathBuf {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let backup = path.with_extension(format!("json.corrupt.{secs}"));
        let _ = std::fs::rename(path, &backup);
        backup
    }

    /// 账户清单文件路径。
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 列出全部账户。
    pub async fn list(&self) -> Vec<GitlabAccount> {
        self.inner.lock().await.accounts.clone()
    }

    /// 按 id 查询账户。
    pub async fn get(&self, id: &str) -> Option<GitlabAccount> {
        self.inner
            .lock()
            .await
            .accounts
            .iter()
            .find(|a| a.id == id)
            .cloned()
    }

    /// 按服务器 + 登录名查询。
    pub async fn find(&self, server: &GitlabServer, login: &str) -> Option<GitlabAccount> {
        let id = account_id(server, login);
        self.get(&id).await
    }

    /// 当前全局默认账户。
    pub async fn default_account(&self) -> Option<GitlabAccount> {
        let guard = self.inner.lock().await;
        let id = guard.default_id.clone()?;
        guard.accounts.iter().find(|a| a.id == id).cloned()
    }

    /// 默认账户与项目级覆盖的合成解析。
    pub async fn resolve(&self, project_path: Option<&str>) -> Option<GitlabAccount> {
        let guard = self.inner.lock().await;
        if let Some(path) = project_path {
            if let Some(id) = guard.project_defaults.get(path) {
                if let Some(account) = guard.accounts.iter().find(|a| &a.id == id) {
                    return Some(account.clone());
                }
            }
        }
        if let Some(id) = &guard.default_id {
            if let Some(account) = guard.accounts.iter().find(|a| &a.id == id) {
                return Some(account.clone());
            }
        }
        if guard.accounts.len() == 1 {
            return guard.accounts.first().cloned();
        }
        None
    }

    /// 新增或更新账户。
    pub async fn upsert(&self, account: GitlabAccount) -> GitlabResult<()> {
        let mut guard = self.inner.lock().await;
        let was_empty = guard.accounts.is_empty();
        guard.accounts.retain(|a| a.id != account.id);
        guard.accounts.push(account.clone());
        if guard.default_id.is_none() || was_empty {
            guard.default_id = Some(account.id.clone());
        }
        Self::persist_locked(&guard, &self.path)
    }

    /// 移除账户。
    pub async fn remove(&self, id: &str) -> GitlabResult<bool> {
        let mut guard = self.inner.lock().await;
        let before = guard.accounts.len();
        guard.accounts.retain(|a| a.id != id);
        let removed = guard.accounts.len() != before;
        if !removed {
            return Ok(false);
        }
        if guard.default_id.as_deref() == Some(id) {
            guard.default_id = guard.accounts.first().map(|a| a.id.clone());
        }
        guard.project_defaults.retain(|_path, account| account != id);
        Self::persist_locked(&guard, &self.path)?;
        Ok(true)
    }

    /// 设置全局默认账户。
    pub async fn set_default(&self, id: &str) -> GitlabResult<()> {
        let mut guard = self.inner.lock().await;
        if !guard.accounts.iter().any(|a| a.id == id) {
            return Err(GitlabError::not_found("GitLab 账户"));
        }
        guard.default_id = Some(id.to_string());
        Self::persist_locked(&guard, &self.path)
    }

    /// 设置项目级默认账户；`account_id = None` 时清除覆盖。
    pub async fn set_project_default(
        &self,
        project_path: &str,
        account_id: Option<&str>,
    ) -> GitlabResult<()> {
        let mut guard = self.inner.lock().await;
        match account_id {
            Some(id) => {
                if !guard.accounts.iter().any(|a| a.id == id) {
                    return Err(GitlabError::not_found("GitLab 账户"));
                }
                guard
                    .project_defaults
                    .insert(project_path.to_string(), id.to_string());
            }
            None => {
                guard.project_defaults.remove(project_path);
            }
        }
        Self::persist_locked(&guard, &self.path)
    }

    /// 项目级默认账户 id。
    pub async fn project_default(&self, project_path: &str) -> Option<String> {
        self.inner
            .lock()
            .await
            .project_defaults
            .get(project_path)
            .cloned()
    }

    /// 设置项目级 MR 远程名。
    pub async fn set_project_remote(
        &self,
        project_path: &str,
        remote_name: Option<&str>,
    ) -> GitlabResult<()> {
        let mut guard = self.inner.lock().await;
        match remote_name {
            Some(name) if !name.trim().is_empty() => {
                guard
                    .project_remotes
                    .insert(project_path.to_string(), name.trim().to_string());
            }
            _ => {
                guard.project_remotes.remove(project_path);
            }
        }
        Self::persist_locked(&guard, &self.path)
    }

    /// 项目级 MR 远程名。
    pub async fn project_remote(&self, project_path: &str) -> Option<String> {
        self.inner
            .lock()
            .await
            .project_remotes
            .get(project_path)
            .cloned()
    }

    /// 已登录账户覆盖的服务器集合。
    pub async fn servers(&self) -> Vec<GitlabServer> {
        let guard = self.inner.lock().await;
        let mut seen: Vec<GitlabServer> = Vec::new();
        for account in &guard.accounts {
            if !seen.contains(&account.server) {
                seen.push(account.server.clone());
            }
        }
        seen
    }

    fn persist_locked(file: &AccountsFile, path: &Path) -> GitlabResult<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                GitlabError::config(format!(
                    "无法创建 GitLab 配置目录，请检查目录权限后重试（{e}）"
                ))
            })?;
        }
        let data = serde_json::to_string_pretty(file).map_err(|e| {
            GitlabError::config(format!("无法序列化 GitLab 账户清单，请重试（{e}）"))
        })?;
        let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
        std::fs::write(&tmp, data).map_err(|e| {
            GitlabError::config(format!(
                "无法写入 GitLab 账户清单，请检查磁盘空间/权限后重试（{e}）"
            ))
        })?;
        std::fs::rename(&tmp, path)
            .map_err(|e| GitlabError::config(format!("无法保存 GitLab 账户清单，请重试（{e}）")))?;
        Ok(())
    }
}

/// 测试用内存令牌库。
#[derive(Default)]
pub struct MemoryVault {
    tokens: std::sync::Mutex<BTreeMap<String, String>>,
}

impl TokenVault for MemoryVault {
    fn get_token(&self, key: &str) -> Option<String> {
        self.tokens.lock().ok()?.get(key).cloned()
    }

    fn set_token(&self, key: &str, token: &str) -> Result<(), String> {
        self.tokens
            .lock()
            .map_err(|e| e.to_string())?
            .insert(key.to_string(), token.to_string());
        Ok(())
    }

    fn delete_token(&self, key: &str) -> Result<(), String> {
        self.tokens.lock().map_err(|e| e.to_string())?.remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(host: &str, login: &str) -> GitlabAccount {
        GitlabAccount::new(GitlabServer::parse(host).unwrap(), login)
    }

    #[test]
    fn account_id_is_stable_and_case_insensitive() {
        let server = GitlabServer::gitlab_com();
        assert_eq!(account_id(&server, "Alice"), "gitlab.com#alice");
        assert_eq!(token_key(&server, "Alice"), "gitlab:gitlab.com:alice");
    }

    #[tokio::test]
    async fn persists_and_never_stores_token() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gitlab_accounts.json");
        let store = AccountStore::open(&path);
        store.upsert(account("gitlab.com", "alice")).await.unwrap();

        let text = tokio::fs::read_to_string(&path).await.unwrap();
        assert!(text.contains("alice"));
        assert!(!text.contains("token"));
        assert!(!text.contains("secret"));

        let reopened = AccountStore::open(&path);
        assert_eq!(reopened.list().await.len(), 1);
        assert_eq!(reopened.default_account().await.unwrap().login, "alice");
    }

    #[tokio::test]
    async fn first_account_becomes_default_and_removal_promotes_next() {
        let dir = tempfile::tempdir().unwrap();
        let store = AccountStore::open(dir.path().join("a.json"));
        store.upsert(account("gitlab.com", "alice")).await.unwrap();
        store.upsert(account("gitlab.com", "bob")).await.unwrap();
        assert_eq!(store.default_account().await.unwrap().login, "alice");

        store.set_default("gitlab.com#bob").await.unwrap();
        assert_eq!(store.default_account().await.unwrap().login, "bob");

        assert!(store.remove("gitlab.com#bob").await.unwrap());
        assert_eq!(store.default_account().await.unwrap().login, "alice");
    }

    #[tokio::test]
    async fn project_default_overrides_global() {
        let dir = tempfile::tempdir().unwrap();
        let store = AccountStore::open(dir.path().join("a.json"));
        store.upsert(account("gitlab.com", "alice")).await.unwrap();
        store
            .upsert(account("gitlab.example.com", "alice"))
            .await
            .unwrap();
        store.set_default("gitlab.com#alice").await.unwrap();
        store
            .set_project_default("/work/app", Some("gitlab.example.com#alice"))
            .await
            .unwrap();

        assert_eq!(
            store.resolve(Some("/work/app")).await.unwrap().id,
            "gitlab.example.com#alice"
        );
        assert_eq!(
            store.resolve(Some("/other")).await.unwrap().id,
            "gitlab.com#alice"
        );

        store.set_project_default("/work/app", None).await.unwrap();
        assert_eq!(
            store.resolve(Some("/work/app")).await.unwrap().id,
            "gitlab.com#alice"
        );
    }

    #[tokio::test]
    async fn corrupt_file_degrades_to_empty_and_keeps_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.json");
        tokio::fs::write(&path, "{not json").await.unwrap();
        let store = AccountStore::open(&path);
        assert!(store.list().await.is_empty());
        let backups: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| name.contains("corrupt"))
            .collect();
        assert_eq!(backups.len(), 1, "损坏文件应保留一份备份: {backups:?}");
    }

    #[tokio::test]
    async fn rejects_setting_unknown_default() {
        let dir = tempfile::tempdir().unwrap();
        let store = AccountStore::open(dir.path().join("a.json"));
        let err = store.set_default("gitlab.com#ghost").await.unwrap_err();
        assert_eq!(err.kind, crate::error::GitlabErrorKind::NotFound);
        assert!(err.message.contains('请'));
    }
}
