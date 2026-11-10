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
///
/// **login 缺失场景回退查找**（R1 审查问题 2.1.1，R2 修正 N1）：
/// 当 prompt 中 URL 不含 login（如 `https://github.com`），解析出
/// `https://@github.com`（login 为空），与用户存储的 `https://alice@github.com`
/// 不匹配。此时回退查找：列出该 host 下所有已存凭证。
/// - 如果仅有一个匹配的 host 条目，使用它（单账号场景安全）
/// - 如果有多个匹配的 host 条目，不回退（exit 1）——避免取错账号（N1 修正）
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

    // 精确匹配
    let credential = manager.get(CREDENTIAL_SERVICE, &account);

    // login 缺失场景回退查找：account 为 `scheme://@host` 时，
    // 尝试列出该 service 下所有凭证，找到 host 匹配的。
    // 仅当该 host 下只有一个已存凭证时回退（避免多账号取错——N1 修正）。
    let credential = credential.or_else(|| {
        // 仅当 login 为空时回退（account 格式为 scheme://@host）
        if account.contains("://@") {
            // 提取 host：scheme://@host → host
            let host = account
                .split("://@")
                .nth(1)
                .unwrap_or("");
            if host.is_empty() {
                return None;
            }
            // 多账户选择：GitHub 集成写入的 host→login 偏好优先（项目/默认账户选择），
            // 用它精确取 `https://login@host`，避免多账号下取错或直接失败。
            let scheme = account.split("://").next().unwrap_or("https");
            if let Some(login) = preferred_git_login(host) {
                if let Some(found) = manager.get(
                    CREDENTIAL_SERVICE,
                    &CredentialStoreManager::https_account(scheme, &login, host),
                ) {
                    return Some(found);
                }
            }
            // 列出所有凭证，找 host 匹配的
            let entries = manager.list(CREDENTIAL_SERVICE);
            let matching: Vec<_> = entries
                .iter()
                .filter(|entry| {
                    // entry.account 格式为 scheme://login@host
                    if let Some(entry_host) = entry.account.split("://").nth(1) {
                        if let Some(login_at_host) = entry_host.split('@').nth(1) {
                            return login_at_host == host;
                        }
                    }
                    false
                })
                .collect();
            // 仅当该 host 下只有一个已存凭证时回退——多账号时不回退避免取错（N1 修正）
            if matching.len() == 1 {
                return manager.get(CREDENTIAL_SERVICE, &matching[0].account);
            }
            // 多账号或零匹配时不回退
            if matching.len() > 1 {
                eprintln!(
                    "Heimdall ASKPASS: host={host} 下有 {} 个已存凭证，无法确定使用哪个——请使用含 login 的 URL",
                    matching.len()
                );
            }
        }
        None
    });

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

/// 读取 GitHub 集成写入的 host→login 偏好（不存在/损坏时返回 None）。
fn preferred_git_login(host: &str) -> Option<String> {
    let path = crate::config::AppConfig::config_dir().join("github_git_preferred.json");
    let text = std::fs::read_to_string(path).ok()?;
    let map: std::collections::HashMap<String, String> = serde_json::from_str(&text).ok()?;
    map.get(host)
        .cloned()
        .filter(|login| !login.trim().is_empty())
}

/// 3.4.13 SSH_ASKPASS 子进程入口。
///
/// ssh 调用格式：`<exe> "Enter passphrase for key '/path/to/key':"`
/// —— argv[1] 是 prompt 文本（无子命令前缀），由 main.rs 按 prompt 特征路由到本函数。
///
/// 行为：解析 prompt 中的 key 路径 → 归一化 → `ssh:key:<sha256[..16]>` 索引
/// → keyring 读取 passphrase → stdout 输出；未命中 exit 1（ssh 立即失败，不挂死）。
pub fn run_ssh_askpass(prompt: &str) -> ! {
    use std::io::Write;

    let Some(key_path) = crate::auth::key_path_from_prompt(prompt) else {
        eprintln!("Heimdall SSH ASKPASS: 无法从 prompt 解析 key 路径: {prompt}");
        std::process::exit(1);
    };
    let normalized = crate::auth::normalize_key_path(&key_path);
    let account = CredentialStoreManager::ssh_account(&normalized);
    let manager = CredentialStoreManager::new();
    match manager.get(CREDENTIAL_SERVICE, &account) {
        Some((_user, passphrase)) if !passphrase.is_empty() => {
            let stdout = std::io::stdout();
            let mut lock = stdout.lock();
            let _ = lock.write_all(passphrase.as_bytes());
            let _ = lock.flush();
            std::process::exit(0);
        }
        _ => {
            // 未缓存 passphrase：exit 1（不阻塞网络操作）。
            std::process::exit(1);
        }
    }
}
