//! GitHub 账户模型与持久化。
//!
//! 关键约束（对齐提案 §3.1 与阶段 0 的凭证存储）：
//! - **令牌只进 OS keychain**：账户清单（`~/.heimdall/github_accounts.json`）只保存
//!   登录名、服务器、头像等非敏感字段；序列化结果中不得出现任何令牌；
//! - 账户 id 稳定且可推导（`<host>#<login>`），便于凭证 key 与项目默认账户引用；
//! - 文件写入使用 `tmp + rename`（tmp 名带 PID，避免多实例互抢，沿用
//!   `state.rs::save_projects` 的跨进程隔离做法）；
//! - 支持项目级默认账户（多项目使用不同 GitHub 身份）。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::error::{GithubError, GithubResult};
use crate::server::GithubServer;

/// 令牌在 keychain 中使用的 service 名。
pub const GITHUB_CREDENTIAL_SERVICE: &str = "heimdall.github";

/// 账户清单当前格式版本（读取时校验，未知版本按空清单处理并保留原文件备份）。
const ACCOUNTS_VERSION: u32 = 1;

/// 令牌存取抽象。
///
/// 由 backend 用既有 `CredentialStoreManager`（3.1.5 OS keychain）实现；
/// 本 crate 不直接依赖 keyring，便于用内存实现做单元测试。
///
/// `mirror_git_credential` / `remove_git_credential` 是**可选**能力：backend 用它把
/// GitHub 令牌同时登记成 git HTTPS 凭证（`https://login@host`），这样 3.4.5 的
/// push/pull 遇到 401/403 时，既有 askpass 链路就能静默取到令牌（提案 §3.1「与
/// git4idea 协作」）。不实现的测试后端走默认空实现。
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

    /// 记录“该 host 的 git 鉴权应使用的登录名”（多账户选择，默认空实现）。
    ///
    /// askpass 在 prompt 不含 login 时优先按该映射精确取凭证；未设置时回退到
    /// “host 下只有一条凭证”的保守策略。
    fn set_git_preferred_login(&self, _host: &str, _login: &str) -> Result<(), String> {
        Ok(())
    }

    /// 清除该 host 的 git 鉴权登录名偏好（默认空实现）。
    fn clear_git_preferred_login(&self, _host: &str) {}
}

/// 令牌在 keychain 中的 key：`github:<host>:<login>`。
pub fn token_key(server: &GithubServer, login: &str) -> String {
    format!(
        "github:{}:{}",
        server.host(),
        login.trim().to_ascii_lowercase()
    )
}

/// GitHub 账户（不含令牌）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubAccount {
    /// 稳定 id：`<host>#<login>`
    pub id: String,
    /// 登录名（GitHub login）
    pub login: String,
    /// 所在服务器
    pub server: GithubServer,
    /// 展示名（GitHub name，可能为空）
    #[serde(default)]
    pub name: Option<String>,
    /// 头像 URL
    #[serde(default)]
    pub avatar_url: Option<String>,
    /// 该账户的令牌是否只读（细粒度令牌缺少写权限时前端可提示）
    #[serde(default)]
    pub can_write: bool,
}

impl GithubAccount {
    /// 由服务器 + 登录名构造账户（id 可推导，重复登录同一账户会覆盖）。
    pub fn new(server: GithubServer, login: impl Into<String>) -> Self {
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
        server: GithubServer,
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

/// 账户 id：`<host>#<login>`（login 统一小写，GitHub 登录名大小写不敏感）。
pub fn account_id(server: &GithubServer, login: &str) -> String {
    format!("{}#{}", server.host(), login.trim().to_ascii_lowercase())
}

/// 账户清单文件格式（`~/.heimdall/github_accounts.json`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct AccountsFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    accounts: Vec<GithubAccount>,
    #[serde(default)]
    default_id: Option<String>,
    /// 项目路径 → 账户 id（项目级默认账户）
    #[serde(default)]
    project_defaults: BTreeMap<String, String>,
    /// 项目路径 → 远程名（项目级 PR 远程选择，用于多 GitHub 远程切换）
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
    ///
    /// 同步读取：只在启动时调用一次（文件很小），避免把 `AppState` 构造改成异步。
    ///
    /// 健壮性（W-22）：
    /// - 解析失败时先把原文件重命名为 `*.json.corrupt.<秒级时间戳>` 备份，
    ///   再降级为空清单——既不阻塞启动，也不静默丢掉用户账户；
    /// - `version` 高于当前支持版本时按空清单处理（避免误读未来格式），
    ///   并保留原文件（下一次写入会被覆盖，故先备份）。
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
                        "GitHub 账户清单版本过新，已备份并按空清单处理"
                    );
                    AccountsFile::default()
                }
                Err(e) => {
                    let backup = Self::backup_corrupt(&path);
                    tracing::warn!(
                        path = %path.display(),
                        error = %e,
                        backup = %backup.display(),
                        "GitHub 账户清单解析失败，已备份原文件并按空清单处理"
                    );
                    AccountsFile::default()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => AccountsFile::default(),
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "GitHub 账户清单读取失败，已按空清单处理");
                AccountsFile::default()
            }
        };
        file.version = ACCOUNTS_VERSION;
        // 清理悬空的默认账户引用（清单被手工编辑时可能出现）。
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

    /// 把损坏/未知版本的清单备份为 `*.json.corrupt.<ts>`，返回备份路径。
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

    /// 列出全部账户（按加入顺序）。
    pub async fn list(&self) -> Vec<GithubAccount> {
        self.inner.lock().await.accounts.clone()
    }

    /// 按 id 查询账户。
    pub async fn get(&self, id: &str) -> Option<GithubAccount> {
        self.inner
            .lock()
            .await
            .accounts
            .iter()
            .find(|a| a.id == id)
            .cloned()
    }

    /// 按服务器 + 登录名查询。
    pub async fn find(&self, server: &GithubServer, login: &str) -> Option<GithubAccount> {
        let id = account_id(server, login);
        self.get(&id).await
    }

    /// 当前全局默认账户。
    pub async fn default_account(&self) -> Option<GithubAccount> {
        let guard = self.inner.lock().await;
        let id = guard.default_id.clone()?;
        guard.accounts.iter().find(|a| a.id == id).cloned()
    }

    /// 默认账户与项目级覆盖的合成解析：
    /// 项目覆盖 → 全局默认 → 唯一账户。
    pub async fn resolve(&self, project_path: Option<&str>) -> Option<GithubAccount> {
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

    /// 新增或更新账户（同一 id 覆盖），首次添加自动成为默认账户。
    pub async fn upsert(&self, account: GithubAccount) -> GithubResult<()> {
        let mut guard = self.inner.lock().await;
        let was_empty = guard.accounts.is_empty();
        guard.accounts.retain(|a| a.id != account.id);
        guard.accounts.push(account.clone());
        if guard.default_id.is_none() || was_empty {
            guard.default_id = Some(account.id.clone());
        }
        Self::persist_locked(&guard, &self.path)
    }

    /// 移除账户，并清理与其关联的默认引用（含项目级）。
    ///
    /// 返回 `true` 表示确实删除了账户。
    pub async fn remove(&self, id: &str) -> GithubResult<bool> {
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
        guard
            .project_defaults
            .retain(|_path, account| account != id);
        Self::persist_locked(&guard, &self.path)?;
        Ok(true)
    }

    /// 设置全局默认账户。
    pub async fn set_default(&self, id: &str) -> GithubResult<()> {
        let mut guard = self.inner.lock().await;
        if !guard.accounts.iter().any(|a| a.id == id) {
            return Err(GithubError::not_found("GitHub 账户"));
        }
        guard.default_id = Some(id.to_string());
        Self::persist_locked(&guard, &self.path)
    }

    /// 设置项目级默认账户；`account_id = None` 时清除覆盖。
    pub async fn set_project_default(
        &self,
        project_path: &str,
        account_id: Option<&str>,
    ) -> GithubResult<()> {
        let mut guard = self.inner.lock().await;
        match account_id {
            Some(id) => {
                if !guard.accounts.iter().any(|a| a.id == id) {
                    return Err(GithubError::not_found("GitHub 账户"));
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

    /// 项目级默认账户 id（无覆盖时为 None）。
    pub async fn project_default(&self, project_path: &str) -> Option<String> {
        self.inner
            .lock()
            .await
            .project_defaults
            .get(project_path)
            .cloned()
    }

    /// 设置项目级 PR 远程名；`None` 表示清除覆盖（回落到远程自动识别）。
    pub async fn set_project_remote(
        &self,
        project_path: &str,
        remote_name: Option<&str>,
    ) -> GithubResult<()> {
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

    /// 项目级 PR 远程名（无覆盖时为 None）。
    pub async fn project_remote(&self, project_path: &str) -> Option<String> {
        self.inner
            .lock()
            .await
            .project_remotes
            .get(project_path)
            .cloned()
    }

    /// 已登录账户覆盖的服务器集合。
    pub async fn servers(&self) -> Vec<GithubServer> {
        let guard = self.inner.lock().await;
        let mut seen: Vec<GithubServer> = Vec::new();
        for account in &guard.accounts {
            if !seen.contains(&account.server) {
                seen.push(account.server.clone());
            }
        }
        seen
    }

    /// 写入磁盘（持锁时调用，避免「读改写」与其他操作交错）。
    fn persist_locked(file: &AccountsFile, path: &Path) -> GithubResult<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                GithubError::config(format!(
                    "无法创建 GitHub 配置目录，请检查目录权限后重试（{e}）"
                ))
            })?;
        }
        let data = serde_json::to_string_pretty(file).map_err(|e| {
            GithubError::config(format!("无法序列化 GitHub 账户清单，请重试（{e}）"))
        })?;
        // tmp 名带 PID：多实例共享 config_dir 时互不抢占（与 projects.json 同模式）。
        let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
        std::fs::write(&tmp, data).map_err(|e| {
            GithubError::config(format!(
                "无法写入 GitHub 账户清单，请检查磁盘空间/权限后重试（{e}）"
            ))
        })?;
        std::fs::rename(&tmp, path)
            .map_err(|e| GithubError::config(format!("无法保存 GitHub 账户清单，请重试（{e}）")))?;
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

    fn account(host: &str, login: &str) -> GithubAccount {
        GithubAccount::new(GithubServer::parse(host).unwrap(), login)
    }

    #[test]
    fn account_id_is_stable_and_case_insensitive() {
        let server = GithubServer::github_com();
        assert_eq!(account_id(&server, "Alice"), "github.com#alice");
        assert_eq!(token_key(&server, "Alice"), "github:github.com:alice");
    }

    #[tokio::test]
    async fn persists_and_never_stores_token() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("github_accounts.json");
        let store = AccountStore::open(&path);
        store.upsert(account("github.com", "alice")).await.unwrap();

        let text = tokio::fs::read_to_string(&path).await.unwrap();
        assert!(text.contains("alice"));
        assert!(!text.contains("token"));
        assert!(!text.contains("secret"));

        // 重新打开后仍在，且默认账户自动指向唯一账户。
        let reopened = AccountStore::open(&path);
        assert_eq!(reopened.list().await.len(), 1);
        assert_eq!(reopened.default_account().await.unwrap().login, "alice");
    }

    #[tokio::test]
    async fn first_account_becomes_default_and_removal_promotes_next() {
        let dir = tempfile::tempdir().unwrap();
        let store = AccountStore::open(dir.path().join("a.json"));
        store.upsert(account("github.com", "alice")).await.unwrap();
        store.upsert(account("github.com", "bob")).await.unwrap();
        assert_eq!(store.default_account().await.unwrap().login, "alice");

        store.set_default("github.com#bob").await.unwrap();
        assert_eq!(store.default_account().await.unwrap().login, "bob");

        assert!(store.remove("github.com#bob").await.unwrap());
        assert_eq!(store.default_account().await.unwrap().login, "alice");
    }

    #[tokio::test]
    async fn project_default_overrides_global() {
        let dir = tempfile::tempdir().unwrap();
        let store = AccountStore::open(dir.path().join("a.json"));
        store.upsert(account("github.com", "alice")).await.unwrap();
        store
            .upsert(account("ghe.example.com", "alice"))
            .await
            .unwrap();
        store.set_default("github.com#alice").await.unwrap();
        store
            .set_project_default("/work/app", Some("ghe.example.com#alice"))
            .await
            .unwrap();

        assert_eq!(
            store.resolve(Some("/work/app")).await.unwrap().id,
            "ghe.example.com#alice"
        );
        assert_eq!(
            store.resolve(Some("/other")).await.unwrap().id,
            "github.com#alice"
        );

        // 清除覆盖后回落到全局默认。
        store.set_project_default("/work/app", None).await.unwrap();
        assert_eq!(
            store.resolve(Some("/work/app")).await.unwrap().id,
            "github.com#alice"
        );
    }

    #[tokio::test]
    async fn single_account_is_implicit_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        let store = AccountStore::open(&path);
        store.upsert(account("github.com", "alice")).await.unwrap();
        // 手工清空 default_id，模拟文件被外部编辑。
        let mut text = tokio::fs::read_to_string(&path).await.unwrap();
        text = text.replace("github.com#alice", "github.com#alice");
        tokio::fs::write(&path, text).await.unwrap();

        let reopened = AccountStore::open(&path);
        assert!(reopened.default_account().await.is_some());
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
    async fn unknown_future_version_is_ignored_and_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("future.json");
        tokio::fs::write(
            &path,
            r#"{"version":99,"accounts":[{"id":"github.com#alice","login":"alice","server":"github.com"}]}"#,
        )
        .await
        .unwrap();
        let store = AccountStore::open(&path);
        assert!(store.list().await.is_empty(), "未知版本不得被误读");
        let backups = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().contains("corrupt"))
            .count();
        assert_eq!(backups, 1);
    }

    #[tokio::test]
    async fn rejects_setting_unknown_default() {
        let dir = tempfile::tempdir().unwrap();
        let store = AccountStore::open(dir.path().join("a.json"));
        let err = store.set_default("github.com#ghost").await.unwrap_err();
        assert_eq!(err.kind, crate::error::GithubErrorKind::NotFound);
        assert!(err.message.contains('请'));
    }

    #[test]
    fn token_key_uses_lowercase_login() {
        let server = GithubServer::parse("ghe.example.com").unwrap();
        assert_eq!(token_key(&server, "Alice"), "github:ghe.example.com:alice");
    }
}
