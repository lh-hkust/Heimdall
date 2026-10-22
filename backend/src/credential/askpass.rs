//! ASKPASS 子进程逻辑（T0: 3.1.5）
//!
//! Heimdall 自身二进制作为 GIT_ASKPASS 程序。
//! git 遇到 401 时调用 ASKPASS 子进程，传单参数 prompt 字符串。
//! ASKPASS 子进程直接通过 keyring crate 读取 keychain（不经 HTTP 回调）。

use super::store::{CredentialStore, CredentialStoreManager, CREDENTIAL_SERVICE};

/// ASKPASS 子进程入口。
///
/// git 调用格式：`<exe> _heimdall-askpass "<prompt>"`
/// prompt 格式如：`"Username for 'https://github.com':"` 或 `"Password for 'https://alice@github.com':"`
///
/// 行为：
/// - 解析 prompt 提取 URL + login + 请求类型
/// - 直接通过 keyring crate 读取 keychain
/// - 命中则输出密码到 stdout 并 exit 0
/// - 未命中则 exit 1
pub fn run_askpass(prompt: &str) -> ! {
    use std::io::Write;

    // 解析 prompt
    let (account, kind) = match super::store::askpass::parse_prompt(prompt) {
        Some(result) => result,
        None => {
            eprintln!("Heimdall ASKPASS: 无法解析 prompt: {prompt}");
            std::process::exit(1);
        }
    };

    // 直接从 keychain 读取凭证
    let manager = CredentialStoreManager::new();
    let credential = manager.get(CREDENTIAL_SERVICE, &account);

    match credential {
        Some((username, password)) => {
            // 根据请求类型输出
            let output = match kind {
                super::store::PromptKind::Username => username,
                super::store::PromptKind::Password => password,
            };
            // 输出到 stdout（git 读取 stdout 作为响应）
            let stdout = std::io::stdout();
            let mut lock = stdout.lock();
            let _ = lock.write_all(output.as_bytes());
            let _ = lock.flush();
            std::process::exit(0);
        }
        None => {
            // keychain 未命中，exit 1（git 会报认证失败）
            std::process::exit(1);
        }
    }
}
