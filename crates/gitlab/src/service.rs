//! GitLab 服务层：账户清单 + 令牌库 + 客户端缓存 + 登录流程编排。
//!
//! 该层是 backend 路由（`src/gitlab_api.rs`）唯一依赖的门面：
//! - 令牌只存在 [`TokenVault`]（backend 用 OS keychain 实现），内存中的客户端按账户缓存；
//! - 账户解析顺序：项目级默认 → 全局默认 → 唯一账户；
//! - 登出时同时删除 keychain 令牌与缓存的客户端。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::Mutex;

use crate::account::{AccountStore, GitlabAccount, TokenVault};
use crate::auth::{self, TokenCheck};
use crate::client::GitlabClient;
use crate::error::{GitlabError, GitlabResult};
use crate::models::RateLimit;
use crate::server::GitlabServer;

/// OAuth 登录的回调结果。
#[derive(Debug, Clone)]
pub enum OAuthLoginState {
    /// 授权完成，拿到令牌并已落地账户
    Authorized { account: GitlabAccount },
    /// 用户拒绝
    Denied,
    /// OAuth 错误
    Error { message: String },
}

/// GitLab 集成门面。
pub struct GitlabService {
    store: AccountStore,
    vault: Arc<dyn TokenVault>,
    clients: Mutex<HashMap<String, Arc<GitlabClient>>>,
    oauth_client_id: Option<String>,
    oauth_redirect_uri: Option<String>,
    api_base: Option<String>,
    refresh_tokens: Mutex<HashMap<String, String>>,
}

impl GitlabService {
    pub fn new(
        accounts_path: impl Into<PathBuf>,
        vault: Arc<dyn TokenVault>,
        oauth_client_id: Option<String>,
    ) -> Self {
        Self::with_api_base(accounts_path, vault, oauth_client_id, None, None)
    }

    pub fn with_api_base(
        accounts_path: impl Into<PathBuf>,
        vault: Arc<dyn TokenVault>,
        oauth_client_id: Option<String>,
        oauth_redirect_uri: Option<String>,
        api_base: Option<String>,
    ) -> Self {
        Self {
            store: AccountStore::open(accounts_path),
            vault,
            clients: Mutex::new(HashMap::new()),
            oauth_client_id: oauth_client_id.filter(|id| !id.trim().is_empty()),
            oauth_redirect_uri: oauth_redirect_uri.filter(|uri| !uri.trim().is_empty()),
            api_base: api_base.filter(|base| !base.trim().is_empty()),
            refresh_tokens: Mutex::new(HashMap::new()),
        }
    }

    pub async fn accounts(&self) -> Vec<GitlabAccount> {
        self.store.list().await
    }

    pub async fn default_account(&self) -> Option<GitlabAccount> {
        self.store.default_account().await
    }

    pub async fn resolve_account(
        &self,
        project_path: Option<&str>,
        account_id: Option<&str>,
    ) -> GitlabResult<GitlabAccount> {
        if let Some(id) = account_id {
            return self
                .store
                .get(id)
                .await
                .ok_or_else(|| GitlabError::not_found("GitLab 账户"));
        }
        self.store
            .resolve(project_path)
            .await
            .ok_or_else(|| GitlabError::config("尚未登录 GitLab 账户，请先在设置中添加账户后重试"))
    }

    async fn refresh_git_mirror(&self, server: &GitlabServer) {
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

    pub async fn client(&self, account: &GitlabAccount) -> GitlabResult<Arc<GitlabClient>> {
        let token = self
            .vault
            .get_token(&account.credential_key())
            .ok_or_else(|| GitlabError::auth().with_detail("keychain 中缺少该账户令牌"))?;
        let mut clients = self.clients.lock().await;
        if let Some(client) = clients.get(&account.id) {
            return Ok(client.clone());
        }
        let client = Arc::new(GitlabClient::with_base(
            account.server.clone(),
            token,
            self.api_base.clone(),
        ));
        clients.insert(account.id.clone(), client.clone());
        Ok(client)
    }

    pub async fn client_for(
        &self,
        project_path: Option<&str>,
        account_id: Option<&str>,
    ) -> GitlabResult<(GitlabAccount, Arc<GitlabClient>)> {
        let account = self.resolve_account(project_path, account_id).await?;
        let client = self.client(&account).await?;
        Ok((account, client))
    }

    pub async fn login_with_token(
        &self,
        server_input: &str,
        token: &str,
        expected_login: Option<&str>,
    ) -> GitlabResult<GitlabAccount> {
        let server = GitlabServer::parse(server_input)?;
        let token = token.trim();
        if token.is_empty() {
            return Err(GitlabError::config(
                "GitLab 令牌不能为空，请粘贴个人访问令牌后重试",
            ));
        }
        let probe = GitlabClient::with_base(server.clone(), token, self.api_base.clone());
        let check = auth::verify_token(&probe).await?;
        if let Some(expected) = expected_login {
            let expected = expected.trim();
            if !expected.is_empty() && !check.user.username.eq_ignore_ascii_case(expected) {
                return Err(GitlabError::config(
                    "令牌对应的 GitLab 账户与填写值不一致，请检查令牌或登录名后重试",
                ));
            }
        }

        let key = crate::account::token_key(&server, &check.user.username);
        self.vault.set_token(&key, token).map_err(|e| {
            GitlabError::config(format!(
                "无法把 GitLab 令牌写入系统凭证库，请检查系统凭证设置后重试（{e}）"
            ))
        })?;

        let mut account = GitlabAccount::with_profile(
            server,
            check.user.username.clone(),
            if check.user.name.is_empty() {
                None
            } else {
                Some(check.user.name.clone())
            },
            check.user.avatar_url.clone(),
        );
        account.can_write = check.can_write;
        self.store.upsert(account.clone()).await?;
        self.clients.lock().await.remove(&account.id);
        self.refresh_git_mirror(&account.server).await;
        if let Some(default) = self.store.default_account().await {
            if default.id == account.id {
                let _ = self
                    .vault
                    .set_git_preferred_login(account.server.host(), &account.login);
            }
        }
        Ok(account)
    }

    pub fn oauth_available(&self) -> bool {
        self.oauth_client_id.is_some()
    }

    pub fn oauth_client_id(&self) -> Option<&str> {
        self.oauth_client_id.as_deref()
    }

    pub fn oauth_redirect_uri(&self) -> Option<&str> {
        self.oauth_redirect_uri.as_deref()
    }

    /// 用 OAuth 回调换取令牌并落地账户。
    pub async fn complete_oauth_login(
        &self,
        server_input: &str,
        code: &str,
        code_verifier: &str,
    ) -> GitlabResult<OAuthLoginState> {
        let server = GitlabServer::parse(server_input)?;
        let client_id = self.oauth_client_id.clone().ok_or_else(|| {
            GitlabError::config(
                "未配置 GitLab OAuth App，请改用个人访问令牌登录或联系管理员配置后再试",
            )
        })?;
        let redirect_uri = self.oauth_redirect_uri.clone().ok_or_else(|| {
            GitlabError::config("未配置 GitLab OAuth 回调地址，请检查配置后重试")
        })?;

        let callback = auth::exchange_code(
            &server,
            &client_id,
            &redirect_uri,
            code,
            code_verifier,
        )
        .await?;

        let account = self
            .login_with_token(server.host(), &callback.access_token, None)
            .await?;
        // OAuth 登录时保存 refresh_token，用于后续令牌自动刷新（P0-1 修复）
        if let Some(rt) = &callback.refresh_token {
            self.refresh_tokens
                .lock()
                .await
                .insert(account.id.clone(), rt.clone());
        }
        Ok(OAuthLoginState::Authorized { account })
    }

    /// 尝试用 refresh_token 刷新 access_token（P0-1 修复：OAuth Token 自动刷新）。
    ///
    /// 当 API 返回 401 且该账户有 refresh_token 时，自动调用此方法换取新令牌。
    /// 刷新成功后更新 keychain 中的令牌与客户端缓存，返回 true。
    pub async fn refresh_account_token(&self, account_id: &str) -> GitlabResult<bool> {
        let account = self
            .store
            .get(account_id)
            .await
            .ok_or_else(|| GitlabError::not_found("GitLab 账户"))?;
        let client_id = self.oauth_client_id.clone().ok_or_else(|| {
            GitlabError::config("未配置 GitLab OAuth App，无法刷新令牌，请改用个人访问令牌登录后重试")
        })?;
        let redirect_uri = self.oauth_redirect_uri.clone().ok_or_else(|| {
            GitlabError::config("未配置 GitLab OAuth 回调地址，请检查配置后重试")
        })?;
        let rt = {
            let guard = self.refresh_tokens.lock().await;
            guard.get(account_id).cloned()
        };
        let Some(rt) = rt else {
            return Ok(false);
        };
        let callback = auth::refresh_token(
            &account.server,
            &client_id,
            &rt,
            &redirect_uri,
        )
        .await?;
        // 用新 access_token 重新登录（更新 keychain + 客户端缓存）
        self.login_with_token(account.server.host(), &callback.access_token, Some(&account.login))
            .await?;
        // 保存新的 refresh_token
        if let Some(new_rt) = &callback.refresh_token {
            self.refresh_tokens
                .lock()
                .await
                .insert(account_id.to_string(), new_rt.clone());
        }
        Ok(true)
    }

    pub async fn logout(&self, account_id: &str) -> GitlabResult<bool> {
        let Some(account) = self.store.get(account_id).await else {
            return Ok(false);
        };
        self.clients.lock().await.remove(account_id);
        self.refresh_tokens.lock().await.remove(account_id);
        if let Err(err) = self.vault.delete_token(&account.credential_key()) {
            tracing::warn!(account = %account_id, error = %err, "删除 GitLab 令牌失败");
        }
        let removed = self.store.remove(account_id).await?;
        self.vault
            .remove_git_credential(account.server.host(), &account.login);
        self.refresh_git_mirror(&account.server).await;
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

    pub async fn set_default(&self, account_id: &str) -> GitlabResult<()> {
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

    pub async fn set_project_default(
        &self,
        project_path: &str,
        account_id: Option<&str>,
    ) -> GitlabResult<()> {
        self.store
            .set_project_default(project_path, account_id)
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

    pub async fn project_default(&self, project_path: &str) -> Option<String> {
        self.store.project_default(project_path).await
    }

    pub async fn set_project_remote(
        &self,
        project_path: &str,
        remote_name: Option<&str>,
    ) -> GitlabResult<()> {
        self.store
            .set_project_remote(project_path, remote_name)
            .await
    }

    pub async fn project_remote(&self, project_path: &str) -> Option<String> {
        self.store.project_remote(project_path).await
    }

    pub async fn servers(&self) -> Vec<GitlabServer> {
        self.store.servers().await
    }

    pub async fn rate_limit(&self, account: &GitlabAccount) -> RateLimit {
        match self.client(account).await {
            Ok(client) => client.rate_limit(),
            Err(_) => RateLimit::default(),
        }
    }

    pub async fn check_account(&self, account_id: &str) -> GitlabResult<TokenCheck> {
        let account = self
            .store
            .get(account_id)
            .await
            .ok_or_else(|| GitlabError::not_found("GitLab 账户"))?;
        let client = self.client(&account).await?;
        auth::verify_token(&client).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::MemoryVault;
    use std::sync::Arc;

    async fn service() -> (GitlabService, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(MemoryVault::default());
        let service = GitlabService::new(dir.path().join("gitlab_accounts.json"), vault, None);
        (service, dir)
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
            .resolve_account(None, Some("gitlab.com#ghost"))
            .await
            .unwrap_err();
        assert_eq!(err.kind, crate::error::GitlabErrorKind::NotFound);
    }

    #[tokio::test]
    async fn logout_removes_account_and_token() {
        let (service, _dir) = service().await;
        let server = GitlabServer::gitlab_com();
        let account = GitlabAccount::new(server, "alice");
        service
            .vault
            .set_token(&account.credential_key(), "glpat-x")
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
        let account = GitlabAccount::new(GitlabServer::gitlab_com(), "alice");
        service.store.upsert(account.clone()).await.unwrap();
        let err = service.client(&account).await.unwrap_err();
        assert_eq!(err.kind, crate::error::GitlabErrorKind::Auth);
    }

    #[tokio::test]
    async fn oauth_available_requires_client_id() {
        let (service, _dir) = service().await;
        assert!(!service.oauth_available());
    }

    #[tokio::test]
    async fn project_default_is_exposed() {
        let (service, _dir) = service().await;
        let account = GitlabAccount::new(GitlabServer::gitlab_com(), "alice");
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
