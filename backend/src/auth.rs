//! 3.4.13 远端认证挑战（HTTP Basic / SSH passphrase）
//!
//! 契约：
//! - 网络操作（fetch/pull/push）认证失败且未标记 `auth_retry` → `401 AUTHENTICATION_REQUIRED`
//!   + `challenge{kind, host, scheme?, key_path?}`；
//! - 前端写凭证后带 `auth_retry=1` 重试一次；仍失败返回 `AUTHENTICATION_FAILED`（不弹二次错误）；
//! - 凭证永不回显；challenge 只给 host（URL userinfo 已剔除）。

use std::path::{Path, PathBuf};

use crate::error::AppResult;
use crate::git::GitExecutor;

/// 从 remote URL 提取 host（脱敏后，不含 userinfo/端口路径）。
///
/// 支持：
/// - `https://user:token@host:8443/x.git` → `host:8443`
/// - `ssh://git@host:22/x.git` → `host`
/// - `git@host:org/repo.git`（scp-like）→ `host`
pub fn host_from_url(url: &str) -> Option<String> {
    let url = url.trim();
    if let Some((_scheme, rest)) = url.split_once("://") {
        let authority = rest.split('/').next().unwrap_or(rest);
        let host_port = authority.rsplit('@').next().unwrap_or(authority);
        if host_port.is_empty() {
            return None;
        }
        return Some(host_port.to_string());
    }
    // scp-like: user@host:path
    if let Some((user_host, _path)) = url.split_once(':') {
        let host = user_host.rsplit('@').next().unwrap_or(user_host);
        if !host.is_empty() && !host.contains('/') {
            return Some(host.to_string());
        }
    }
    None
}

/// URL 是否 SSH（`ssh://` / scp-like）。
pub fn is_ssh_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("ssh://") || (!lower.contains("://") && lower.contains('@') && lower.contains(':'))
}

/// 归一化 SSH key 路径（用于凭证索引 hash 的一致性）。
///
/// Windows 下 ssh 的 prompt 可能是 `C:\\Users\\...`、`/c/Users/...` 或带引号形式；
/// 统一转 `/`、MSYS 盘符 `/c/` → `c:/`、去尾部斜杠、小写（NTFS 大小写不敏感）。
pub fn normalize_key_path(path: &str) -> String {
    let mut p = path.trim().trim_matches('\'').trim_matches('"').replace('\\', "/");
    if p.len() >= 3 && p.starts_with('/') && p.as_bytes()[2] == b'/' && p.as_bytes()[1].is_ascii_alphabetic() {
        // /c/Users/... → c:/Users/...
        let drive = p.as_bytes()[1] as char;
        p = format!("{}:{}", drive, &p[2..]);
    }
    while p.ends_with('/') {
        p.pop();
    }
    if cfg!(windows) {
        p = p.to_ascii_lowercase();
    }
    p
}

/// 从 ssh prompt 提取 key 路径：`Enter passphrase for key '/home/u/.ssh/id_ed25519':`
pub fn key_path_from_prompt(prompt: &str) -> Option<String> {
    let lower = prompt.to_ascii_lowercase();
    // 仅 SSH key passphrase（"Enter passphrase for key '...':"）；
    // HTTPS 的 "Password for 'https://...':" 不得误判为 key 路径。
    if !lower.contains("passphrase") {
        return None;
    }
    let start = prompt.find('\'')?;
    let rest = &prompt[start + 1..];
    let end = rest.find('\'')?;
    let path = rest[..end].trim();
    if path.is_empty() {
        None
    } else {
        Some(path.to_string())
    }
}

/// 解析仓库使用的 SSH key 路径（用于 challenge 与 passphrase 索引）。
///
/// 顺序：
/// 1. `core.sshCommand` 中的 `-i <path>`；
/// 2. `~/.ssh` 下默认 key（ed25519 / ecdsa / rsa）第一个存在者。
pub async fn resolve_ssh_key_path(git: &GitExecutor, repo_root: &Path) -> Option<PathBuf> {
    if let Ok(out) = git
        .run_utf8(repo_root, &["config", "--get", "core.sshCommand"], false)
        .await
    {
        if out.success {
            let cmd = out.stdout.trim();
            let parts: Vec<&str> = cmd.split_whitespace().collect();
            for (i, part) in parts.iter().enumerate() {
                let value = if *part == "-i" {
                    parts.get(i + 1).map(|s| s.to_string())
                } else {
                    part.strip_prefix("-i").map(|s| s.to_string())
                };
                if let Some(path) = value.filter(|s| !s.trim().is_empty()) {
                    let expanded = expand_tilde(path.trim());
                    return Some(expanded);
                }
            }
        }
    }
    let home = dirs::home_dir()?;
    for name in ["id_ed25519", "id_ecdsa", "id_rsa"] {
        let candidate = home.join(".ssh").join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(raw)
}

/// 获取 remote URL（一次 `git remote get-url`）。
pub async fn remote_url(git: &GitExecutor, repo_root: &Path, remote: &str) -> Option<String> {
    let out = git
        .run_utf8(repo_root, &["remote", "get-url", remote], false)
        .await
        .ok()?;
    if out.success {
        let url = out.stdout.trim();
        if !url.is_empty() {
            return Some(url.to_string());
        }
    }
    None
}

/// 构造认证 challenge（前端弹窗用；不含任何凭证）。
pub async fn build_challenge(
    git: &GitExecutor,
    repo_root: &Path,
    remote: &str,
) -> serde_json::Value {
    let url = remote_url(git, repo_root, remote).await.unwrap_or_default();
    let host = host_from_url(&url).unwrap_or_else(|| remote.to_string());
    if is_ssh_url(&url) {
        let key_path = resolve_ssh_key_path(git, repo_root)
            .await
            .map(|p| normalize_key_path(&p.to_string_lossy()))
            .unwrap_or_default();
        serde_json::json!({
            "kind": "ssh-passphrase",
            "host": host,
            "key_path": key_path,
            "message": "SSH key 需要 passphrase",
        })
    } else {
        let scheme = url.split_once("://").map(|(s, _)| s).unwrap_or("https");
        serde_json::json!({
            "kind": "http-basic",
            "host": host,
            "scheme": scheme,
            "message": "远程仓库需要用户名/密码（或访问令牌）",
        })
    }
}

/// 判断错误是否为认证失败（供 API 决定 challenge / 重试）。
pub fn is_authentication_error(err: &crate::error::AppError) -> bool {
    matches!(err.code(), "AUTHENTICATION_FAILED" | "AUTHENTICATION_REQUIRED")
}

/// 认证失败统一包装。
pub async fn auth_error(
    git: &GitExecutor,
    repo_root: &Path,
    remote: &str,
    retry: bool,
    original: crate::error::AppError,
) -> crate::error::AppError {
    if retry {
        return crate::error::AppError::authentication_failed(
            "认证失败：凭证无效或权限不足（已重试一次）",
        )
        .with_detail(original.message());
    }
    let challenge = build_challenge(git, repo_root, remote).await;
    crate::error::AppError::authentication_required(
        "需要认证：远程仓库拒绝了当前凭证",
        challenge,
    )
    .with_detail(original.message())
}

/// 一次性重试包装：仅在结果为认证失败时转换。
pub async fn map_auth_failure<T>(
    result: AppResult<T>,
    git: &GitExecutor,
    repo_root: &Path,
    remote: &str,
    retry: bool,
) -> AppResult<T> {
    match result {
        Ok(v) => Ok(v),
        Err(err) if is_authentication_error(&err) => {
            Err(auth_error(git, repo_root, remote, retry, err).await)
        }
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hosts_from_urls() {
        assert_eq!(
            host_from_url("https://user:token@example.com:8443/org/repo.git").as_deref(),
            Some("example.com:8443")
        );
        assert_eq!(
            host_from_url("ssh://git@example.com:2222/org/repo.git").as_deref(),
            Some("example.com:2222")
        );
        assert_eq!(
            host_from_url("git@example.com:org/repo.git").as_deref(),
            Some("example.com")
        );
        assert_eq!(host_from_url("file:///d/tmp/repo.git"), None);
    }

    #[test]
    fn detects_ssh_urls() {
        assert!(is_ssh_url("ssh://git@host/x.git"));
        assert!(is_ssh_url("git@host:org/x.git"));
        assert!(!is_ssh_url("https://host/x.git"));
        assert!(!is_ssh_url("file:///tmp/x.git"));
    }

    #[test]
    fn extracts_key_path_from_prompt() {
        let prompt = "Enter passphrase for key '/home/u/.ssh/id_ed25519': ";
        assert_eq!(
            key_path_from_prompt(prompt).as_deref(),
            Some("/home/u/.ssh/id_ed25519")
        );
        assert!(key_path_from_prompt("Password for 'https://x':").is_none());
    }

    #[test]
    fn normalizes_windows_and_msys_paths() {
        let a = normalize_key_path("C:\\Users\\u\\.ssh\\id_ed25519");
        let b = normalize_key_path("/c/Users/u/.ssh/id_ed25519");
        let c = normalize_key_path("'C:/Users/u/.ssh/id_ed25519'");
        assert_eq!(a, b);
        assert_eq!(a, c);
    }
}