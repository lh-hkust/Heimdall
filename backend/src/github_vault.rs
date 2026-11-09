//! GitHub 集成的 keychain 适配层。
//!
//! 把 3.1.5 的 [`CredentialStoreManager`]（OS keychain）适配成 [`github::TokenVault`]：
//! - GitHub 令牌存在独立 service（`heimdall.github`）下，key 为 `github:<host>:<login>`；
//! - 同一令牌**另外**登记为 git HTTPS 凭证（`https://<login>@<host>`），
//!   使既有 askpass 链路在 push/pull 401/403 时静默取到令牌（提案 §3.1「与 git4idea 协作」）；
//! - 登出时两处一起清理，避免残留在系统凭证库。
//!
//! 安全：本模块只做 key 映射，不打印、不序列化令牌。

use std::sync::Arc;

use github::TokenVault;

use crate::credential::{CredentialStore, CredentialStoreManager, CREDENTIAL_SERVICE};

/// 基于 [`CredentialStoreManager`] 的令牌库实现。
pub struct KeyringVault {
    store: Arc<CredentialStoreManager>,
}

impl KeyringVault {
    /// 包装既有凭证管理器（Arc 共享，不复制 keychain 连接）。
    pub fn new(store: Arc<CredentialStoreManager>) -> Self {
        Self { store }
    }

    /// git HTTPS 凭证的 account key（与 3.1.5 的 `makeKey` 对齐）。
    fn git_account(host: &str, login: &str) -> String {
        CredentialStoreManager::https_account("https", login, host)
    }
}

impl TokenVault for KeyringVault {
    fn get_token(&self, key: &str) -> Option<String> {
        self.store
            .get(github::GITHUB_CREDENTIAL_SERVICE, key)
            .map(|(_user, password)| password)
    }

    fn set_token(&self, key: &str, token: &str) -> Result<(), String> {
        // key 形如 `github:<host>:<login>`；username 存 login 便于凭证页展示。
        let login = key.rsplit(':').next().unwrap_or("github");
        self.store
            .set(github::GITHUB_CREDENTIAL_SERVICE, key, login, token)
    }

    fn delete_token(&self, key: &str) -> Result<(), String> {
        self.store.delete(github::GITHUB_CREDENTIAL_SERVICE, key)
    }

    fn mirror_git_credential(&self, host: &str, login: &str, token: &str) -> Result<(), String> {
        self.store.set(
            CREDENTIAL_SERVICE,
            &Self::git_account(host, login),
            login,
            token,
        )
    }

    fn remove_git_credential(&self, host: &str, login: &str) {
        let _ = self
            .store
            .delete(CREDENTIAL_SERVICE, &Self::git_account(host, login));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_account_matches_stage3_key_format() {
        assert_eq!(
            KeyringVault::git_account("github.com", "alice"),
            "https://alice@github.com"
        );
    }
}
