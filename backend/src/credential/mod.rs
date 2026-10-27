//! 凭证存储基础设施（T0: 3.1.5）
//!
//! 对齐 Rebased 凭证存储三层分工规格（runtime-exec/README.md §5）：
//! - OS keychain 集成（通过 keyring crate 跨平台封装）
//! - Git HTTPS 凭证存储（GIT_ASKPASS 回调机制）
//! - SSH key 密码缓存（手动输入 + keychain 查看）
//!
//! 凭证索引方案（D4，对齐 Rebased GitHttpGuiAuthenticator.makeKey）：
//! - service 固定 "heimdall.git"
//! - HTTPS account: `scheme://login@host`（支持同 host 多账号）
//! - SSH passphrase account: `ssh:key:<sha256(key_path)[..16]>`

pub mod store;
pub mod askpass;
pub mod redact;

pub use store::{CredentialStore, CredentialStoreManager, CredentialEntry, CREDENTIAL_SERVICE, PromptKind};
pub use redact::{redact_account, redact_remote_url, redact_prompt};
