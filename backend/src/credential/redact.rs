//! 日志脱敏工具（审计 P1-5 / 02-Audit）
//!
//! 防止凭证/CSRF token/远程 URL 含密码泄漏到日志。
//!
//! 所有日志中 account/remote_url/prompt 字段过此 wrapper。

/// 脱敏 git remote URL：mask password 部分。
///
/// `https://alice:secret@github.com/repo.git` → `https://***@github.com/repo.git`
///
/// 无 login@password 结构的 URL 原样返回。
// L4 告警清理：审计 P1-5 日志脱敏工具，脱敏接线未完成（日志调用点尚未接入），
// 仅单测消费；日志脱敏接线完成或审计结论撤销时移除此 allow。
#[allow(dead_code)]
pub fn redact_remote_url(url: &str) -> String {
    if let Some((scheme_rest, after_at)) = url.rsplit_once('@') {
        if let Some((scheme, _)) = scheme_rest.split_once("://") {
            let host_path = after_at.split('/').next().unwrap_or(after_at);
            let rest = &after_at[host_path.len()..];
            return format!("{scheme}://***@{host_path}{rest}");
        }
    }
    url.to_string()
}

/// 脱敏 account key：保留 host，mask login。
///
/// `https://alice@github.com` → `https://***@github.com`
///
/// 无 login@host 结构的 account 原样返回。
// L4 告警清理：审计 P1-5 日志脱敏工具，脱敏接线未完成，仅单测消费；
// 日志脱敏接线完成或审计结论撤销时移除此 allow。
#[allow(dead_code)]
pub fn redact_account(account: &str) -> String {
    if let Some((scheme, rest)) = account.split_once("://") {
        if let Some((_login, host)) = rest.split_once('@') {
            return format!("{scheme}://***@{host}");
        }
    }
    account.to_string()
}

/// 脱敏 ASKPASS prompt：保留 host，mask login。
///
/// `"Password for 'https://alice@github.com':"` → `"Password for 'https://***@github.com':"`
///
/// 按 `'` 分隔 prompt 字符串，对每段以 http 开头的部分调用 redact_account。
// L4 告警清理：审计 P1-5 日志脱敏工具，脱敏接线未完成，仅单测消费；
// 日志脱敏接线完成或审计结论撤销时移除此 allow。
#[allow(dead_code)]
pub fn redact_prompt(prompt: &str) -> String {
    prompt
        .split('\'')
        .map(|part| {
            if part.starts_with("http") {
                redact_account(part)
            } else {
                part.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("'")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_account_masks_login() {
        assert_eq!(
            redact_account("https://alice@github.com"),
            "https://***@github.com"
        );
        // 无 login 不变
        assert_eq!(redact_account("https://github.com"), "https://github.com");
        // 非 URL 不变
        assert_eq!(redact_account("ssh:key:abc123"), "ssh:key:abc123");
    }

    #[test]
    fn redact_remote_url_masks_password() {
        assert_eq!(
            redact_remote_url("https://alice:secret@github.com/repo.git"),
            "https://***@github.com/repo.git"
        );
        // 无凭证不变
        assert_eq!(
            redact_remote_url("https://github.com/repo.git"),
            "https://github.com/repo.git"
        );
    }

    #[test]
    fn redact_prompt_masks_login() {
        assert_eq!(
            redact_prompt("Password for 'https://alice@github.com':"),
            "Password for 'https://***@github.com':"
        );
    }

    #[test]
    fn redact_account_preserves_non_url() {
        assert_eq!(redact_account("plain-account"), "plain-account");
    }
}
