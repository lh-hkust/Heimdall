//! 3.4.12 提交签名配置解析与校验
//!
//! 对齐提案 `12-commit-signing-and-hooks.md`：
//! - 读取 `user.signingkey` / `gpg.format` / `gpg.program` / `gpg.ssh.program` / `commit.gpgsign`；
//! - 支持 GPG(openpgp) 与 SSH 签名（git ≥ 2.34），X.509 预留但不实现；
//! - 配置缺失时**不静默**：提交前返回 `400 SIGNING_NOT_CONFIGURED` 并给出配置命令；
//! - 支持按提交覆盖 key（`signing_key`），通过 `git -c user.signingkey=...` 实现，
//!   不修改用户仓库/全局配置；
//! - 配置读取按仓库缓存（TTL 5s），满足「读取 <100ms / 缓存命中 <5ms」。
//!
//! 说明：签名**验证**在 3.4.2 的 `GitCommitSignatureLoader`（`%G?`），本模块不重复。

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::git::GitExecutor;

/// 签名格式（对齐 `gpg.format`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SigningFormat {
    OpenPgp,
    Ssh,
    X509,
}

impl SigningFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            SigningFormat::OpenPgp => "openpgp",
            SigningFormat::Ssh => "ssh",
            SigningFormat::X509 => "x509",
        }
    }
}

/// 仓库签名配置快照。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SigningConfig {
    pub format: SigningFormat,
    /// `user.signingkey`（GPG key id / SSH 公钥路径）。
    pub key: Option<String>,
    /// `gpg.program`（openpgp）或 `gpg.ssh.program`（ssh）。
    pub program: Option<String>,
    /// `commit.gpgsign=true`（新提交默认签名）。
    pub commit_gpgsign: bool,
    /// 是否已具备可提交签名的最小配置（key 非空且格式受支持）。
    pub configured: bool,
    /// `git version` 原始首行（诊断/兼容性展示）。
    pub git_version: Option<String>,
    /// git ≥ 2.34（SSH 签名要求）。
    pub ssh_signing_supported: bool,
}

/// 解析 `git config --get-regexp` 的输出行（`key value`，value 可为空）。
fn parse_config_lines(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in raw.lines() {
        let line = line.trim_end_matches(['\r', '\n']);
        if line.trim().is_empty() {
            continue;
        }
        let mut parts = line.splitn(2, ' ');
        let key = parts.next().unwrap_or("").trim().to_lowercase();
        let value = parts.next().unwrap_or("").trim().to_string();
        if !key.is_empty() {
            map.insert(key, value);
        }
    }
    map
}

/// 解析 `git version x.y.z(.windows.n)` → (major, minor)。
fn parse_git_version(raw: &str) -> Option<(u32, u32)> {
    let token = raw
        .trim()
        .strip_prefix("git version ")?
        .split_whitespace()
        .next()?;
    let mut it = token.split('.');
    let major = it.next()?.parse().ok()?;
    let minor = it.next()?.parse().ok()?;
    Some((major, minor))
}

/// 读取签名配置（一次 `git config --get-regexp` + 一次 `git --version`）。
pub async fn read_signing_config(git: &GitExecutor, repo_root: &Path) -> AppResult<SigningConfig> {
    let out = git
        .run_utf8(
            repo_root,
            &[
                "config",
                "--get-regexp",
                r"^(user\.signingkey|gpg\.format|gpg\.program|gpg\.ssh\.program|commit\.gpgsign)$",
            ],
            false,
        )
        .await?;
    // 未配置任何键时 exit=1，stdout 为空：不是错误。
    let values = if out.success {
        parse_config_lines(&out.stdout)
    } else {
        HashMap::new()
    };
    let version_raw = git
        .run_utf8(repo_root, &["--version"], false)
        .await
        .ok()
        .filter(|o| o.success)
        .map(|o| o.stdout.trim().to_string());
    let git_version_pair = version_raw.as_deref().and_then(parse_git_version);
    let ssh_signing_supported = git_version_pair
        .map(|(maj, min)| (maj, min) >= (2, 34))
        .unwrap_or(false);

    let format = match values
        .get("gpg.format")
        .map(|s| s.as_str())
        .unwrap_or("openpgp")
    {
        "ssh" => SigningFormat::Ssh,
        "x509" => SigningFormat::X509,
        _ => SigningFormat::OpenPgp,
    };
    let key = values
        .get("user.signingkey")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let program = match format {
        SigningFormat::Ssh => values
            .get("gpg.ssh.program")
            .or_else(|| values.get("gpg.program"))
            .cloned()
            .filter(|s| !s.trim().is_empty()),
        _ => values
            .get("gpg.program")
            .cloned()
            .filter(|s| !s.trim().is_empty()),
    };
    let commit_gpgsign = values
        .get("commit.gpgsign")
        .map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "yes" | "on" | "1"))
        .unwrap_or(false);
    let configured = match format {
        SigningFormat::OpenPgp => key.is_some(),
        SigningFormat::Ssh => key.is_some() && ssh_signing_supported,
        SigningFormat::X509 => false,
    };
    Ok(SigningConfig {
        format,
        key,
        program,
        commit_gpgsign,
        configured,
        git_version: version_raw,
        ssh_signing_supported,
    })
}

/// 签名配置缓存（按仓库根路径，TTL 5s）。
pub struct SigningConfigCache {
    ttl: Duration,
    /// key = repo_root；value = (config_version, cfg, at)
    entries: Mutex<HashMap<String, (u64, SigningConfig, Instant)>>,
}

pub const SIGNING_CONFIG_TTL: Duration = Duration::from_secs(5);

impl Default for SigningConfigCache {
    fn default() -> Self {
        Self::new()
    }
}

impl SigningConfigCache {
    pub fn new() -> Self {
        Self::with_ttl(SIGNING_CONFIG_TTL)
    }

    pub fn with_ttl(ttl: Duration) -> Self {
        Self {
            ttl,
            entries: Mutex::new(HashMap::new()),
        }
    }

    pub fn get(&self, key: &str, version: u64) -> Option<SigningConfig> {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let (cached_version, cfg, at) = entries.get(key)?;
        if *cached_version != version || at.elapsed() > self.ttl {
            return None;
        }
        Some(cfg.clone())
    }

    pub fn put(&self, key: String, version: u64, cfg: SigningConfig) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.insert(key, (version, cfg, Instant::now()));
    }

    // L4 告警清理：失效方法（仅单测消费；SigningConfigCache 生产读路径经
    // read_cached + TTL 过期），缓存失效端点接线时移除。
    #[allow(dead_code)]
    pub fn invalidate(&self, key: &str) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.remove(key);
    }

    // L4 告警清理：同上。
    #[allow(dead_code)]
    pub fn invalidate_all(&self) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.clear();
    }
}

/// 缓存版读取（命中 <5ms；未命中两次 git 子进程）。
pub async fn read_cached(
    cache: &SigningConfigCache,
    git: &GitExecutor,
    repo_root: &Path,
) -> AppResult<SigningConfig> {
    let key = repo_root.to_string_lossy().to_string();
    let version = config_version(repo_root);
    if let Some(hit) = cache.get(&key, version) {
        return Ok(hit);
    }
    let cfg = read_signing_config(git, repo_root).await?;
    // 读取期间配置若变化，以新版本写入（避免把旧结果缓存到新版本键）。
    let version_after = config_version(repo_root);
    cache.put(key, version_after, cfg.clone());
    Ok(cfg)
}

/// 签名配置版本：git 仓库配置 + 用户级 gitconfig 的 mtime/size。
///
/// 用户在外部终端执行 `git config user.signingkey ...` 后，下一次读取立即 miss，
/// 不必等 TTL（TTL 仍然兜底非常规布局）。
fn config_version(repo_root: &Path) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    fn mix(hash: &mut u64, bytes: &[u8]) {
        for b in bytes {
            *hash ^= *b as u64;
            *hash = hash.wrapping_mul(PRIME);
        }
    }
    fn mix_meta(hash: &mut u64, path: &Path) {
        mix(hash, path.to_string_lossy().as_bytes());
        if let Ok(meta) = std::fs::metadata(path) {
            if let Ok(modified) = meta.modified() {
                if let Ok(d) = modified.duration_since(std::time::UNIX_EPOCH) {
                    mix(hash, &d.as_nanos().to_le_bytes());
                }
            }
            mix(hash, &meta.len().to_le_bytes());
        } else {
            mix(hash, b"missing");
        }
    }
    let gitdir = crate::git::worktree_gitdir(repo_root).unwrap_or_else(|| repo_root.join(".git"));
    let mut hash = OFFSET;
    mix_meta(&mut hash, &gitdir.join("config"));
    if let Some(home) = dirs::home_dir() {
        mix_meta(&mut hash, &home.join(".gitconfig"));
        mix_meta(&mut hash, &home.join(".config").join("git").join("config"));
    }
    hash
}

/// 提交前校验并返回实际使用的签名 key。
///
/// - `override_key` 为本次提交显式覆盖（`-c user.signingkey=...`），不修改配置；
/// - openpgp：要求 `user.signingkey`（提案 §3.1.1，缺失时给配置指引）；
/// - ssh：要求 key + git ≥ 2.34；
/// - x509：未实现 → `SIGNING_NOT_SUPPORTED`。
pub fn resolve_commit_key(cfg: &SigningConfig, override_key: Option<&str>) -> AppResult<String> {
    let key = override_key
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| cfg.key.clone())
        .ok_or_else(|| {
            AppError::signing_not_configured(
                "已开启签名，但未配置 user.signingkey。请执行：git config user.signingkey <GPG key id 或 SSH 公钥路径>；\
SSH 签名还需 git config gpg.format ssh（git ≥ 2.34）",
            )
        })?;
    match cfg.format {
        SigningFormat::X509 => Err(AppError::signing_not_supported(
            "暂不支持 X.509 签名（仅 openpgp / ssh）；请设置 gpg.format=openpgp 或 ssh",
        )),
        SigningFormat::Ssh if !cfg.ssh_signing_supported => Err(AppError::signing_not_supported(
            "当前 git 版本不支持 SSH 签名（需 ≥ 2.34），请升级 git 或改用 GPG 签名",
        )),
        _ => Ok(key),
    }
}

/// 将提交签名失败的 stderr 分类为可行动错误（保留原文 detail）。
pub fn classify_signing_error(stderr: &str) -> AppError {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("no secret key")
        || lower.contains("secret key not available")
        || lower.contains("no such identity")
        || lower.contains("could not find a usable secret key")
    {
        return AppError::signing_failed(format!(
            "签名失败：找不到可用的私钥（user.signingkey 指向的 key 不存在或未导入）。原始输出：{}",
            stderr.trim()
        ));
    }
    if lower.contains("bad passphrase")
        || lower.contains("incorrect passphrase")
        || lower.contains("passphrase")
        || lower.contains("pinentry")
    {
        return AppError::signing_failed(format!(
            "签名失败：passphrase/pinentry 不可用或口令错误。请在终端确认 gpg 可交互签名，或使用无口令 key。原始输出：{}",
            stderr.trim()
        ));
    }
    if lower.contains("gpg failed to sign")
        || lower.contains("gpg: signing failed")
        || lower.contains("failed to write commit object")
        || lower.contains("ssh signing")
    {
        return AppError::signing_failed(format!(
            "签名失败（gpg/ssh）。原始输出：{}",
            stderr.trim()
        ));
    }
    AppError::signing_failed(format!("签名提交失败：{}", stderr.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_git_version_variants() {
        assert_eq!(
            parse_git_version("git version 2.56.0.windows.2"),
            Some((2, 56))
        );
        assert_eq!(parse_git_version("git version 2.20.1"), Some((2, 20)));
        assert_eq!(parse_git_version("nonsense"), None);
    }

    #[test]
    fn parses_config_get_regexp_output() {
        let raw = "user.signingkey ABC123\ngpg.format ssh\ncommit.gpgsign true\n";
        let m = parse_config_lines(raw);
        assert_eq!(m.get("user.signingkey").map(String::as_str), Some("ABC123"));
        assert_eq!(m.get("gpg.format").map(String::as_str), Some("ssh"));
        assert_eq!(m.get("commit.gpgsign").map(String::as_str), Some("true"));
    }

    fn cfg(format: SigningFormat, key: Option<&str>, ssh_ok: bool) -> SigningConfig {
        SigningConfig {
            format,
            key: key.map(str::to_string),
            program: None,
            commit_gpgsign: false,
            configured: key.is_some(),
            git_version: Some("git version 2.56.0".into()),
            ssh_signing_supported: ssh_ok,
        }
    }

    #[test]
    fn missing_key_is_actionable_error() {
        let err = resolve_commit_key(&cfg(SigningFormat::OpenPgp, None, true), None).unwrap_err();
        assert_eq!(err.code(), "SIGNING_NOT_CONFIGURED");
        assert!(err.message().contains("user.signingkey"));
    }

    #[test]
    fn override_key_wins_without_mutating_config() {
        let c = cfg(SigningFormat::OpenPgp, Some("DEFAULT"), true);
        assert_eq!(
            resolve_commit_key(&c, Some("OVERRIDE")).unwrap(),
            "OVERRIDE"
        );
        assert_eq!(c.key.as_deref(), Some("DEFAULT"));
    }

    #[test]
    fn ssh_requires_git_2_34() {
        let err =
            resolve_commit_key(&cfg(SigningFormat::Ssh, Some("id.pub"), false), None).unwrap_err();
        assert_eq!(err.code(), "SIGNING_NOT_SUPPORTED");
    }

    #[test]
    fn x509_not_supported() {
        let err = resolve_commit_key(&cfg(SigningFormat::X509, Some("k"), true), None).unwrap_err();
        assert_eq!(err.code(), "SIGNING_NOT_SUPPORTED");
    }

    #[test]
    fn signing_errors_are_classified() {
        assert_eq!(
            classify_signing_error("error: gpg failed to sign the data").code(),
            "SIGNING_FAILED"
        );
        assert_eq!(
            classify_signing_error("gpg: no secret key").code(),
            "SIGNING_FAILED"
        );
        assert!(classify_signing_error("gpg: no secret key")
            .message()
            .contains("私钥"));
    }

    #[test]
    fn cache_hits_and_ttl_expiry() {
        let cache = SigningConfigCache::with_ttl(Duration::from_millis(1));
        let c = cfg(SigningFormat::OpenPgp, Some("K"), true);
        cache.put("/repo".into(), 1, c.clone());
        assert_eq!(cache.get("/repo", 1), Some(c));
        assert!(cache.get("/repo", 2).is_none(), "版本变化必须失效");
        std::thread::sleep(Duration::from_millis(5));
        assert!(cache.get("/repo", 1).is_none());
    }
}
