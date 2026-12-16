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
            return self
                .store
                .get(id)
                .await
                .ok_or_else(|| GithubError::not_found("GitHub 账户"));
        }
        self.store
            .resolve(project_path)
            .await
            .ok_or_else(|| GithubError::config("尚未登录 GitHub 账户，请先在设置中添加账户后重试"))
    }

    /// 重建某个 host 的 git HTTPS 凭证镜像。
    ///
    /// 多账户约束（W-15）：askpass 对「prompt 不含 login」的场景只在 host 下只有
    /// 一个凭证时回退，因此这里**只为全局默认账户保留镜像**，其余账户的镜像删除，
    /// 使 git push/pull 的鉴权行为确定（跟随全局默认账户）。
    async fn refresh_git_mirror(&self, server: &GithubServer) {
        let accounts = self.store.list().await;
        for account in accounts.iter().filter(|a| &a.server == server) {
            self.vault
                .remove_git_credential(server.host(), &account.login);
        }
        if let Some(default) = self.store.default_account().await {
            if &default.server == server {
                if let Some(token) = self.vault.get_token(&default.credential_key()) {
                    if let Err(err) =
                        self.vault
                            .mirror_git_credential(server.host(), &default.login, &token)
                    {
                        tracing::warn!(host = %server.host(), error = %err, "登记 git HTTPS 凭证失败");
                    }
                }
            }
        }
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
        // 按“全局默认账户”重建 git HTTPS 凭证镜像（多账户确定性，W-15）。
        self.refresh_git_mirror(&account.server).await;
        // 首次登录成为默认账户时，同步多账户 git 鉴权偏好。
        if let Some(default) = self.store.default_account().await {
            if default.id == account.id {
                let _ = self
                    .vault
                    .set_git_preferred_login(account.server.host(), &account.login);
            }
        }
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
        let removed = self.store.remove(account_id).await?;
        // 账户已从清单移除，refresh 不会再遍历到它，需显式清理其 git 凭证镜像。
        self.vault
            .remove_git_credential(account.server.host(), &account.login);
        // 默认账户可能已变：重建该 host 的 git 凭证镜像。
        self.refresh_git_mirror(&account.server).await;
        // git 鉴权偏好：若有新的默认账户则跟随，否则清除。
        match self.store.default_account().await {
            Some(default) if default.server == account.server => {
                let _ = self
                    .vault
                    .set_git_preferred_login(account.server.host(), &default.login);
            }
            _ => self.vault.clear_git_preferred_login(account.server.host()),
        }
        Ok(removed)
    }

    /// 设置全局默认账户（同时重建该 host 的 git 凭证镜像）。
    pub async fn set_default(&self, account_id: &str) -> GithubResult<()> {
        self.store.set_default(account_id).await?;
        if let Some(account) = self.store.get(account_id).await {
            self.refresh_git_mirror(&account.server).await;
            if let Err(err) = self
                .vault
                .set_git_preferred_login(account.server.host(), &account.login)
            {
                tracing::warn!(host = %account.server.host(), error = %err, "写入 git 鉴权偏好失败");
            }
        }
        Ok(())
    }

    /// 设置 / 清除项目级默认账户。
    pub async fn set_project_default(
        &self,
        project_path: &str,
        account_id: Option<&str>,
    ) -> GithubResult<()> {
        self.store
            .set_project_default(project_path, account_id)
            .await?;
        // 项目账户同时作为该 host 的 git 鉴权偏好（多账户选择，提案 §3.1）。
        if let Some(id) = account_id {
            if let Some(account) = self.store.get(id).await {
                if let Err(err) = self
                    .vault
                    .set_git_preferred_login(account.server.host(), &account.login)
                {
                    tracing::warn!(host = %account.server.host(), error = %err, "写入 git 鉴权偏好失败");
                }
            }
        }
        Ok(())
    }

    /// 项目级默认账户 id。
    pub async fn project_default(&self, project_path: &str) -> Option<String> {
        self.store.project_default(project_path).await
    }

    /// 设置项目级 PR 远程（None 清除覆盖）。
    pub async fn set_project_remote(
        &self,
        project_path: &str,
        remote_name: Option<&str>,
    ) -> GithubResult<()> {
        self.store
            .set_project_remote(project_path, remote_name)
            .await
    }

    /// 项目级 PR 远程名。
    pub async fn project_remote(&self, project_path: &str) -> Option<String> {
        self.store.project_remote(project_path).await
    }

    // ---- remote 级绑定（多账户鉴权） ----

    /// 按项目 + remote 解析应使用的账户（remote 绑定 → 仓库默认 → 全局默认 → 唯一账户）。
    ///
    /// 返回 `(account, resolve_level)`：`resolve_level` 标识命中层级。
    pub async fn resolve_for_remote(
        &self,
        project_path: Option<&str>,
        remote_name: Option<&str>,
    ) -> Option<(GithubAccount, crate::ResolveLevel)> {
        self.store
            .resolve_for_remote(project_path, remote_name)
            .await
    }

    /// 设置 remote 级绑定；`account_id = None` 时清除绑定。
    ///
    /// 绑定后同时更新该 host 的 git 鉴权偏好（askpass 在 prompt 不含 login 时精确取到该账户）。
    pub async fn set_remote_default(
        &self,
        project_path: &str,
        remote_name: &str,
        account_id: Option<&str>,
    ) -> GithubResult<()> {
        self.store
            .set_remote_default(project_path, remote_name, account_id)
            .await?;
        if let Some(id) = account_id {
            if let Some(account) = self.store.get(id).await {
                if let Err(err) = self
                    .vault
                    .set_git_preferred_login(account.server.host(), &account.login)
                {
                    tracing::warn!(host = %account.server.host(), error = %err, "写入 git 鉴权偏好失败");
                }
            }
        }
        Ok(())
    }

    /// 查询 remote 级绑定 id。
    pub async fn remote_default(&self, project_path: &str, remote_name: &str) -> Option<String> {
        self.store.remote_default(project_path, remote_name).await
    }

    /// 列出某仓库下所有 remote 绑定。
    pub async fn remote_defaults_for(&self, project_path: &str) -> Vec<(String, String)> {
        self.store.remote_defaults_for(project_path).await
    }

    // ---- 引导静默 ----

    /// 判断指定 remote 的绑定引导是否被静默。
    pub async fn is_suppressed(&self, project_path: &str, remote_name: &str) -> bool {
        self.store.is_suppressed(project_path, remote_name).await
    }

    /// 静默指定 remote 的绑定引导。
    pub async fn suppress_remote(&self, project_path: &str, remote_name: &str) -> GithubResult<()> {
        self.store.suppress_remote(project_path, remote_name).await
    }

    /// 静默指定仓库所有 remote 的绑定引导。
    pub async fn suppress_repo(&self, project_path: &str) -> GithubResult<()> {
        self.store.suppress_repo(project_path).await
    }

    /// 全局静默绑定引导。
    pub async fn suppress_global(&self) -> GithubResult<()> {
        self.store.suppress_global().await
    }

    /// 重置所有静默配置（恢复全部引导提示）。
    pub async fn reset_suppress(&self) -> GithubResult<()> {
        self.store.reset_suppress().await
    }

    /// 获取静默配置快照。
    pub async fn suppress_config(&self) -> crate::SuppressSnapshot {
        self.store.suppress_config().await
    }

    /// 已登录账户覆盖的服务器集合（远程识别时用于区分 GHE 与其它托管平台）。
    pub async fn servers(&self) -> Vec<GithubServer> {
        self.store.servers().await
    }

    /// 指定账户的限流状态：优先实时查询 `GET /rate_limit`，失败回退响应头快照。
    ///
    /// W-06：旧实现只返回内存快照，首次打开面板会显示 0/0。
    pub async fn rate_limit(&self, account: &GithubAccount) -> RateLimit {
        match self.client(account).await {
            Ok(client) => match client.get_rate_limit().await {
                Ok(rate) => rate,
                Err(err) => {
                    tracing::warn!(
                        account = %account.login,
                        error = %err.message,
                        "查询 GitHub 限流失败，回退响应头快照"
                    );
                    client.rate_limit()
                }
            },
            Err(_) => RateLimit::default(),
        }
    }

    /// 令牌校验结果（供「测试连接」按钮）。
    pub async fn check_account(&self, account_id: &str) -> GithubResult<TokenCheck> {
        let account = self
            .store
            .get(account_id)
            .await
            .ok_or_else(|| GithubError::not_found("GitHub 账户"))?;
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

    /// 记录 git 凭证镜像的测试令牌库（验证 W-15 多账户确定性）。
    #[derive(Default)]
    struct TrackingVault {
        inner: MemoryVault,
        mirrors: std::sync::Mutex<Vec<(String, String)>>,
        preferred: std::sync::Mutex<Vec<(String, String)>>,
    }

    impl TokenVault for TrackingVault {
        fn get_token(&self, key: &str) -> Option<String> {
            self.inner.get_token(key)
        }
        fn set_token(&self, key: &str, token: &str) -> Result<(), String> {
            self.inner.set_token(key, token)
        }
        fn delete_token(&self, key: &str) -> Result<(), String> {
            self.inner.delete_token(key)
        }
        fn mirror_git_credential(
            &self,
            host: &str,
            login: &str,
            _token: &str,
        ) -> Result<(), String> {
            self.mirrors
                .lock()
                .map_err(|e| e.to_string())?
                .push((host.to_string(), login.to_string()));
            Ok(())
        }
        fn remove_git_credential(&self, host: &str, login: &str) {
            if let Ok(mut mirrors) = self.mirrors.lock() {
                mirrors.retain(|(h, l)| !(h == host && l == login));
            }
        }

        fn set_git_preferred_login(&self, host: &str, login: &str) -> Result<(), String> {
            let mut preferred = self.preferred.lock().map_err(|e| e.to_string())?;
            preferred.retain(|(h, _)| h != host);
            preferred.push((host.to_string(), login.to_string()));
            Ok(())
        }

        fn clear_git_preferred_login(&self, host: &str) {
            if let Ok(mut preferred) = self.preferred.lock() {
                preferred.retain(|(h, _)| h != host);
            }
        }
    }

    async fn tracking_service() -> (GithubService, Arc<TrackingVault>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(TrackingVault::default());
        let service =
            GithubService::new(dir.path().join("github_accounts.json"), vault.clone(), None);
        (service, vault, dir)
    }

    fn mirrors(vault: &TrackingVault) -> Vec<(String, String)> {
        vault.mirrors.lock().unwrap().clone()
    }

    fn preferred(vault: &TrackingVault) -> Vec<(String, String)> {
        vault.preferred.lock().unwrap().clone()
    }

    #[tokio::test]
    async fn resolve_requires_login() {
        let (service, _dir) = service().await;
        let err = service.resolve_account(None, None).await.unwrap_err();
        assert!(err.message.contains("请先"));
    }

    #[tokio::test]
    async fn resolve_unknown_explicit_account_is_not_found() {
        let (service, _dir) = service().await;
        let err = service
            .resolve_account(None, Some("github.com#ghost"))
            .await
            .unwrap_err();
        assert_eq!(err.kind, crate::error::GithubErrorKind::NotFound);
        let err = service.check_account("github.com#ghost").await.unwrap_err();
        assert_eq!(err.kind, crate::error::GithubErrorKind::NotFound);
    }

    #[tokio::test]
    async fn git_mirror_only_tracks_default_account() {
        let (service, vault, _dir) = tracking_service().await;
        let alice = GithubAccount::new(GithubServer::github_com(), "alice");
        let bob = GithubAccount::new(GithubServer::github_com(), "bob");
        for account in [&alice, &bob] {
            service
                .vault
                .set_token(&account.credential_key(), "ghp_x")
                .unwrap();
            service.store.upsert(account.clone()).await.unwrap();
        }
        let server = GithubServer::github_com();
        service.refresh_git_mirror(&server).await;
        assert_eq!(
            mirrors(&vault),
            vec![("github.com".to_string(), "alice".to_string())],
            "只有默认账户（首个）应保留 git 凭证镜像"
        );

        service.set_default(&bob.id).await.unwrap();
        assert_eq!(
            mirrors(&vault),
            vec![("github.com".to_string(), "bob".to_string())],
            "切换默认账户后镜像应跟随"
        );
        assert_eq!(
            preferred(&vault),
            vec![("github.com".to_string(), "bob".to_string())],
            "切换默认账户后 git 鉴权偏好应跟随（多账户选择）"
        );

        service.logout(&bob.id).await.unwrap();
        assert_eq!(
            mirrors(&vault),
            vec![("github.com".to_string(), "alice".to_string())],
            "登出默认账户后镜像应回落到新的默认账户"
        );
        assert_eq!(
            preferred(&vault),
            vec![("github.com".to_string(), "alice".to_string())],
            "登出后 git 鉴权偏好应回落到新的默认账户"
        );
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
        assert!(service.vault.get_token(&account.credential_key()).is_some());

        assert!(service.logout(&account.id).await.unwrap());
        assert!(service.vault.get_token(&account.credential_key()).is_none());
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
