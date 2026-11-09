//! GitHub 服务层：账户清单 + 令牌库 + 客户端缓存 + 登录流程编排。
//!
//! 该层是 backend 路由（`src/github_api.rs`）唯一依赖的门面：
//! - 令牌只存在 [`TokenVault`]（backend 用 OS keychain 实现），内存中的客户端按账户缓存，
//!   避免每次请求重建 TLS 连接池；
//! - 账户解析顺序：项目级默认 → 全局默认 → 唯一账户，否则要求用户显式选择；
//! - 登出时同时删除 keychain 令牌与缓存的客户端，避免残留凭证。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::Mutex;

use crate::account::{AccountStore, GithubAccount, TokenVault};
use crate::auth::{self, DeviceCodeInfo, DevicePoll, TokenCheck};
use crate::client::GithubClient;
use crate::error::{GithubError, GithubResult};
use crate::models::RateLimit;
use crate::server::GithubServer;

/// 设备码登录的推进状态（供 HTTP 轮询端点使用）。
#[derive(Debug, Clone)]
pub enum DeviceLoginState {
    /// 等待用户在浏览器完成授权
    Pending {
        /// 建议下一次轮询间隔（秒）
        interval_secs: u64,
    },
    /// GitHub 要求放慢轮询
    SlowDown {
        /// 建议下一次轮询间隔（秒）
        interval_secs: u64,
    },
    /// 授权成功并已落地账户
    Authorized {
        /// 已保存的账户
        account: GithubAccount,
    },
    /// 设备码过期
    Expired,
    /// 用户拒绝
    Denied,
}

/// GitHub 集成门面。
pub struct GithubService {
    store: AccountStore,
    vault: Arc<dyn TokenVault>,
    clients: Mutex<HashMap<String, Arc<GithubClient>>>,
    oauth_client_id: Option<String>,
    /// REST 基址覆盖（测试 / 自建反代；生产为 None）
    api_base: Option<String>,
}

impl GithubService {
    /// 构造服务。
    ///
    /// - `accounts_path`：账户清单路径（通常在 `config_dir()/github_accounts.json`）；
    /// - `vault`：令牌库（OS keychain 适配层的 trait 对象）；
    /// - `oauth_client_id`：OAuth App client_id（未配置时仅令牌登录可用）。
    pub fn new(
        accounts_path: impl Into<PathBuf>,
        vault: Arc<dyn TokenVault>,
        oauth_client_id: Option<String>,
    ) -> Self {
        Self::with_api_base(accounts_path, vault, oauth_client_id, None)
    }

    /// 同 [`GithubService::new`]，额外指定 REST 基址（本地 mock / 反代部署）。
    pub fn with_api_base(
        accounts_path: impl Into<PathBuf>,
        vault: Arc<dyn TokenVault>,
        oauth_client_id: Option<String>,
        api_base: Option<String>,
    ) -> Self {
        Self {
            store: AccountStore::open(accounts_path),
            vault,
            clients: Mutex::new(HashMap::new()),
            oauth_client_id: oauth_client_id.filter(|id| !id.trim().is_empty()),
            api_base: api_base.filter(|base| !base.trim().is_empty()),
        }
    }

    /// 账户清单（供 HTTP `GET /github/accounts`）。
    pub async fn accounts(&self) -> Vec<GithubAccount> {
        self.store.list().await
    }

    /// 全局默认账户。
    pub async fn default_account(&self) -> Option<GithubAccount> {
        self.store.default_account().await
    }

    /// 为项目解析账户（项目覆盖 → 全局默认 → 唯一账户）。
    pub async fn resolve_account(
        &self,
        project_path: Option<&str>,
        account_id: Option<&str>,
    ) -> GithubResult<GithubAccount> {
        if let Some(id) = account_id {
            return self.store.get(id).await.ok_or_else(|| {
                GithubError::config("指定的 GitHub 账户不存在，请刷新账户列表后重试")
            });
        }
        self.store
            .resolve(project_path)
            .await
            .ok_or_else(|| GithubError::config("尚未登录 GitHub 账户，请先在设置中添加账户后重试"))
    }

    /// 是否为该账户持有令牌。
    pub async fn has_token(&self, account: &GithubAccount) -> bool {
        self.vault.get_token(&account.credential_key()).is_some()
    }

    /// 账户令牌（供 git push/pull 遇到 401/403 时静默使用）。
    ///
    /// 返回的字符串只应传给 askpass/凭证注入逻辑，**不得**写入日志或响应体。
    pub async fn token_for(&self, account_id: &str) -> Option<String> {
        let account = self.store.get(account_id).await?;
        self.vault.get_token(&account.credential_key())
    }

    /// 取得（并缓存）账户对应的客户端。
    pub async fn client(&self, account: &GithubAccount) -> GithubResult<Arc<GithubClient>> {
        let token = self
            .vault
            .get_token(&account.credential_key())
            .ok_or_else(|| GithubError::auth().with_detail("keychain 中缺少该账户令牌"))?;
        let mut clients = self.clients.lock().await;
        if let Some(client) = clients.get(&account.id) {
            return Ok(client.clone());
        }
        let client = Arc::new(GithubClient::with_base(
            account.server.clone(),
            token,
            self.api_base.clone(),
        ));
        clients.insert(account.id.clone(), client.clone());
        Ok(client)
    }

    /// 按项目/账户解析并取得客户端。
    pub async fn client_for(
        &self,
        project_path: Option<&str>,
        account_id: Option<&str>,
    ) -> GithubResult<(GithubAccount, Arc<GithubClient>)> {
        let account = self.resolve_account(project_path, account_id).await?;
        let client = self.client(&account).await?;
        Ok((account, client))
    }

    /// 令牌登录：校验令牌 → 保存到 keychain → 写入账户清单。
    ///
    /// `expected_login` 非空时要求令牌属于该登录名（防止贴错账户令牌）。
    pub async fn login_with_token(
        &self,
        server_input: &str,
        token: &str,
        expected_login: Option<&str>,
    ) -> GithubResult<GithubAccount> {
        let server = GithubServer::parse(server_input)?;
        let token = token.trim();
        if token.is_empty() {
            return Err(GithubError::config(
                "GitHub 令牌不能为空，请粘贴个人访问令牌后重试",
            ));
        }
        let probe = GithubClient::with_base(server.clone(), token, self.api_base.clone());
        let check = auth::verify_token(&probe).await?;
        if let Some(expected) = expected_login {
            let expected = expected.trim();
            if !expected.is_empty() && !check.user.login.eq_ignore_ascii_case(expected) {
                return Err(GithubError::config(
                    "令牌对应的 GitHub 账户与填写值不一致，请检查令牌或登录名后重试",
                ));
            }
        }

        // 先写 keychain（失败则不落账户，避免出现「有账户无令牌」的半成品状态）。
        let key = crate::account::token_key(&server, &check.user.login);
        self.vault.set_token(&key, token).map_err(|e| {
            GithubError::config(format!(
                "无法把 GitHub 令牌写入系统凭证库，请检查系统凭证设置后重试（{e}）"
            ))
        })?;
        // 同步登记 git HTTPS 凭证：push/pull 的 askpass 链路可直接取到令牌。
        if let Err(err) = self
            .vault
            .mirror_git_credential(server.host(), &check.user.login, token)
        {
            tracing::warn!(host = %server.host(), error = %err, "登记 git HTTPS 凭证失败");
        }

        let mut account = GithubAccount::with_profile(
            server,
            check.user.login.clone(),
            check.user.name.clone(),
            check.user.avatar_url.clone(),
        );
        account.can_write = check.can_write;
        self.store.upsert(account.clone()).await?;
        // 令牌变化后丢弃旧客户端缓存，确保新令牌立即生效。
        self.clients.lock().await.remove(&account.id);
        Ok(account)
    }

    /// 设备码登录第一步：返回用户可见的授权信息。
    pub async fn start_device_login(&self, server_input: &str) -> GithubResult<DeviceCodeInfo> {
        let server = GithubServer::parse(server_input)?;
        let client_id = self.oauth_client_id.clone().ok_or_else(|| {
            GithubError::config(
                "未配置 GitHub OAuth App，请改用个人访问令牌登录或联系管理员配置后重试",
            )
        })?;
        auth::start_device_flow(&server, &client_id, "repo read:user").await
    }

    /// 设备码登录第二步：推进一次轮询（授权成功时自动落地账户）。
    pub async fn poll_device_login(
        &self,
        server_input: &str,
        device_code: &str,
        interval_secs: u64,
    ) -> GithubResult<DeviceLoginState> {
        let server = GithubServer::parse(server_input)?;
        let client_id = self.oauth_client_id.clone().ok_or_else(|| {
            GithubError::config(
                "未配置 GitHub OAuth App，请改用个人访问令牌登录或联系管理员配置后重试",
            )
        })?;
        match auth::poll_device_flow(&server, &client_id, device_code, interval_secs).await? {
            DevicePoll::Pending { interval_secs } => {
                Ok(DeviceLoginState::Pending { interval_secs })
            }
            DevicePoll::SlowDown { interval_secs } => {
                Ok(DeviceLoginState::SlowDown { interval_secs })
            }
            DevicePoll::Expired => Ok(DeviceLoginState::Expired),
            DevicePoll::Denied => Ok(DeviceLoginState::Denied),
            DevicePoll::Authorized { token, scopes } => {
                let account = self.login_with_token(server.host(), &token, None).await?;
                let mut account = account;
                account.can_write = scopes.is_empty()
                    || scopes.iter().any(|s| {
                        s.eq_ignore_ascii_case("repo") || s.eq_ignore_ascii_case("public_repo")
                    });
                // 权限范围变化时同步回写账户清单。
                let _ = self.store.upsert(account.clone()).await;
                Ok(DeviceLoginState::Authorized { account })
            }
        }
    }

    /// 登出：删除 keychain 令牌 + 账户 + 客户端缓存。
    pub async fn logout(&self, account_id: &str) -> GithubResult<bool> {
        let Some(account) = self.store.get(account_id).await else {
            return Ok(false);
        };
        self.clients.lock().await.remove(account_id);
        // keychain 删除失败不阻断账户移除（令牌可能已被系统清理）。
        if let Err(err) = self.vault.delete_token(&account.credential_key()) {
            tracing::warn!(account = %account_id, error = %err, "删除 GitHub 令牌失败");
        }
        self.vault
            .remove_git_credential(account.server.host(), &account.login);
        self.store.remove(account_id).await
    }

    /// 设置全局默认账户。
    pub async fn set_default(&self, account_id: &str) -> GithubResult<()> {
        self.store.set_default(account_id).await
    }

    /// 设置 / 清除项目级默认账户。
    pub async fn set_project_default(
        &self,
        project_path: &str,
        account_id: Option<&str>,
    ) -> GithubResult<()> {
        self.store
            .set_project_default(project_path, account_id)
            .await
    }

    /// 项目级默认账户 id。
    pub async fn project_default(&self, project_path: &str) -> Option<String> {
        self.store.project_default(project_path).await
    }

    /// 已登录账户覆盖的服务器集合（远程识别时用于区分 GHE 与其它托管平台）。
    pub async fn servers(&self) -> Vec<GithubServer> {
        self.store.servers().await
    }

    /// 指定账户的限流快照（客户端未初始化时返回默认值）。
    pub async fn rate_limit(&self, account: &GithubAccount) -> RateLimit {
        match self.client(account).await {
            Ok(client) => client.rate_limit(),
            Err(_) => RateLimit::default(),
        }
    }

    /// 令牌校验结果（供「测试连接」按钮）。
    pub async fn check_account(&self, account_id: &str) -> GithubResult<TokenCheck> {
        let account =
            self.store.get(account_id).await.ok_or_else(|| {
                GithubError::config("指定的 GitHub 账户不存在，请刷新账户列表后重试")
            })?;
        let client = self.client(&account).await?;
        auth::verify_token(&client).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::MemoryVault;
    use std::sync::Arc;

    async fn service() -> (GithubService, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(MemoryVault::default());
        let service = GithubService::new(dir.path().join("github_accounts.json"), vault, None);
        (service, dir)
    }

    #[tokio::test]
    async fn resolve_requires_login() {
        let (service, _dir) = service().await;
        let err = service.resolve_account(None, None).await.unwrap_err();
        assert!(err.message.contains("请先"));
    }

    #[tokio::test]
    async fn logout_removes_account_and_token() {
        let (service, _dir) = service().await;
        let server = GithubServer::github_com();
        let account = GithubAccount::new(server, "alice");
        service
            .vault
            .set_token(&account.credential_key(), "ghp_x")
            .unwrap();
        service.store.upsert(account.clone()).await.unwrap();
        assert!(service.token_for(&account.id).await.is_some());

        assert!(service.logout(&account.id).await.unwrap());
        assert!(service.token_for(&account.id).await.is_none());
        assert!(service.accounts().await.is_empty());
    }

    #[tokio::test]
    async fn client_reports_missing_token() {
        let (service, _dir) = service().await;
        let account = GithubAccount::new(GithubServer::github_com(), "alice");
        service.store.upsert(account.clone()).await.unwrap();
        let err = service.client(&account).await.unwrap_err();
        assert_eq!(err.kind, crate::error::GithubErrorKind::Auth);
    }

    #[tokio::test]
    async fn project_default_is_exposed() {
        let (service, _dir) = service().await;
        let account = GithubAccount::new(GithubServer::github_com(), "alice");
        service.store.upsert(account.clone()).await.unwrap();
        service
            .set_project_default("/work/app", Some(&account.id))
            .await
            .unwrap();
        assert_eq!(
            service.project_default("/work/app").await.as_deref(),
            Some(account.id.as_str())
        );
    }
}
