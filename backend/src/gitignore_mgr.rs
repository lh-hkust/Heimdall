//! 3.4.19 .gitignore 配置中心化（Store Dir）
//!
//! 本模块把 3.4.11 交付的 `.gitignore` 能力补齐为「可发现、可解释、可配置」的完整能力：
//!
//! 1. **Store Dir 生成**：配置中心化模式（`store_project_settings_in_project_root=false`）下，
//!    在 `ProjectStoreDescriptor.dot_idea`（`<config_dir>/.idea/<project_key>/`）内维护
//!    `.gitignore`，写入 `.idea/` 忽略规则，避免用户误提交本地配置；生成幂等、可移除、
//!    项目根 `.gitignore` 已忽略 `.idea/` 时跳过（去重）。
//! 2. **全局 ignore**：解析 `core.excludesFile`（未配置时回退 git 平台默认
//!    `$XDG_CONFIG_HOME/git/ignore` / `~/.config/git/ignore`），支持读取/原子写入。
//! 3. **检查解释**：`git check-ignore -v` 只告诉「是否忽略 + 首条命中规则」，
//!    不解释「为什么没忽略」。`IgnoreExplainer` 在候选 ignore 文件上做有界匹配，
//!    给出「被 `!` 否定规则否定」或「未匹配任何忽略规则」的原因。
//!
//! 设计原则（对齐 AGENTS.md：极致性能 / 架构精简）：
//! - 纯文件 + 已解析路径，不额外 spawn git 子进程（全局路径解析由调用方传入 GitExecutor，
//!   一次 `git config --get --path core.excludesfile`）；
//! - `IgnoreExplainer` 按候选文件缓存内容，1000 路径批量检查只读一次文件；
//! - 所有写入走「唯一 tmp + rename」原子替换，保留原行尾风格。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::error::{AppError, AppResult};

/// Store Dir 需要写入的忽略规则。
///
/// 决策（提案 §4 问题 2）：只写 `.idea/`。Heimdall 当前不向项目根写缓存目录
/// （状态目录统一在 `AppConfig::config_dir()` 下），凭空生成 `.heimdall/` 会让用户
/// 误以为项目内存在该目录。若后续引入项目级缓存，在此追加并同步验收。
pub const STORE_DIR_RULES: &[&str] = &[".idea/"];

/// 自动生成段落标记（幂等 / 可移除的锚点）。
pub const STORE_DIR_MARKER: &str = "# Heimdall: store-dir ignore (auto-generated)";

/// 单条规则的追加结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppendOutcome {
    /// 文件此前不存在、本次新建。
    pub created: bool,
    /// 本次实际追加的规则数。
    pub added: usize,
    /// 已存在而跳过的规则数。
    pub skipped: usize,
}

/// 读取文件内容；不存在视为空串（`.gitignore` 语义）。
pub fn read_or_empty(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// 原子写入：唯一 tmp（带 PID + 计数器）→ rename。
///
/// 与既有 3.4.11 写入一致，额外规避并发写同一 `.gitignore` 时 tmp 名互抢。
pub fn write_atomic(path: &Path, content: &str) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| AppError::internal(format!("创建目录失败: {}: {e}", parent.display())))?;
    }
    let tmp = unique_tmp_path(path);
    std::fs::write(&tmp, content)
        .map_err(|e| AppError::internal(format!("写入失败: {}: {e}", tmp.display())))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        AppError::internal(format!("替换失败: {}: {e}", path.display()))
    })?;
    Ok(())
}

fn unique_tmp_path(path: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "gitignore".to_string());
    path.with_file_name(format!(".{name}.tmp.{}.{n}", std::process::id()))
}

/// 探测文件行尾风格（`\r\n` 优先，缺省 `\n`）。
fn eol_of(content: &str) -> &'static str {
    if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

/// 追加规则（去重、保留行尾风格、幂等）。
///
/// 与 3.4.11 的 root/info-exclude 追加逻辑共用：调用方只需给出目标路径与规则。
#[allow(dead_code)]
pub fn append_rules(path: &Path, rules: &[&str]) -> AppResult<AppendOutcome> {
    let existed = path.exists();
    let existing = read_or_empty(path);
    let eol = eol_of(&existing);
    let mut seen: std::collections::HashSet<String> =
        existing.lines().map(|l| l.trim_end().to_string()).collect();
    let mut out = String::with_capacity(existing.len() + 64);
    out.push_str(&existing);
    if !out.is_empty() && !out.ends_with('\n') && !out.ends_with('\r') {
        out.push_str(eol);
    }
    let mut added = 0usize;
    let mut skipped = 0usize;
    for rule in rules {
        let rule = rule.trim_end();
        if rule.is_empty() {
            continue;
        }
        if !seen.insert(rule.to_string()) {
            skipped += 1;
            continue;
        }
        out.push_str(rule);
        out.push_str(eol);
        added += 1;
    }
    if added > 0 {
        write_atomic(path, &out)?;
    }
    Ok(AppendOutcome {
        created: !existed && added > 0,
        added,
        skipped,
    })
}

/// 生成 / 维护 Store Dir ignore。
///
/// 内容为「标记 + 规则」；已存在则只追加缺失规则（不覆盖用户已有内容）。
pub fn ensure_store_dir_ignore(path: &Path) -> AppResult<AppendOutcome> {
    let existed = path.exists();
    let existing = read_or_empty(path);
    let eol = eol_of(&existing);
    let missing: Vec<&str> = STORE_DIR_RULES
        .iter()
        .copied()
        .filter(|rule| !existing.lines().any(|l| l.trim_end() == *rule))
        .collect();
    let has_marker = existing.lines().any(|l| l.trim_end() == STORE_DIR_MARKER);
    if missing.is_empty() && (has_marker || !existed) {
        // 规则齐全且标记存在（或文件本就是空的首次生成）→ 幂等返回。
        if !existed {
            let mut out = String::new();
            out.push_str(STORE_DIR_MARKER);
            out.push_str(eol);
            for rule in STORE_DIR_RULES {
                out.push_str(rule);
                out.push_str(eol);
            }
            write_atomic(path, &out)?;
            return Ok(AppendOutcome {
                created: true,
                added: STORE_DIR_RULES.len(),
                skipped: 0,
            });
        }
        return Ok(AppendOutcome {
            created: false,
            added: 0,
            skipped: missing.len(),
        });
    }
    let mut out = String::with_capacity(existing.len() + 128);
    out.push_str(&existing);
    if !out.is_empty() && !out.ends_with('\n') && !out.ends_with('\r') {
        out.push_str(eol);
    }
    let mut added = 0usize;
    let mut skipped = 0usize;
    let mut wrote_marker = false;
    for rule in STORE_DIR_RULES {
        if existing.lines().any(|l| l.trim_end() == *rule) {
            skipped += 1;
            continue;
        }
        if !wrote_marker {
            if !has_marker {
                out.push_str(STORE_DIR_MARKER);
                out.push_str(eol);
            }
            wrote_marker = true;
        }
        out.push_str(rule);
        out.push_str(eol);
        added += 1;
    }
    if added > 0 || (!has_marker && !existed) {
        write_atomic(path, &out)?;
    }
    Ok(AppendOutcome {
        created: !existed,
        added,
        skipped,
    })
}

/// 移除自动生成段落（`enabled=false` / 清理）。
///
/// 只删除标记行及其后连续的本模块规则行，用户手写的其它规则保持不变；
/// 文件被清空时删除文件本身。返回删除的行数。
pub fn remove_store_dir_ignore(path: &Path) -> AppResult<usize> {
    if !path.exists() {
        return Ok(0);
    }
    let content = read_or_empty(path);
    if !content.lines().any(|l| l.trim_end() == STORE_DIR_MARKER) {
        return Ok(0);
    }
    let eol = eol_of(&content);
    let mut out = String::with_capacity(content.len());
    let mut removed = 0usize;
    let mut in_block = false;
    for line in content.lines() {
        let trimmed = line.trim_end();
        if trimmed == STORE_DIR_MARKER {
            in_block = true;
            removed += 1;
            continue;
        }
        if in_block {
            if trimmed.is_empty() || STORE_DIR_RULES.contains(&trimmed) {
                removed += 1;
                if !trimmed.is_empty() {
                    // 空行属于段落分隔，可一并移除
                }
                continue;
            }
            in_block = false;
        }
        out.push_str(line);
        out.push_str(eol);
    }
    if out.trim().is_empty() {
        std::fs::remove_file(path)
            .map_err(|e| AppError::internal(format!("删除失败: {}: {e}", path.display())))?;
    } else {
        write_atomic(path, &out)?;
    }
    Ok(removed)
}

/// 项目根 `.gitignore`（及 `.git/info/exclude`）是否已经忽略 `.idea/`。
///
/// 纯文件判断，避免为一次设置操作 spawn `git check-ignore`。
pub fn root_ignores_idea(project_root: &Path) -> bool {
    let mut files = vec![project_root.join(".gitignore")];
    let gitdir =
        crate::git::worktree_gitdir(project_root).unwrap_or_else(|| project_root.join(".git"));
    files.push(gitdir.join("info").join("exclude"));
    for file in files {
        let content = read_or_empty(&file);
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
                continue;
            }
            if pattern_covers_idea(line) {
                return true;
            }
        }
    }
    false
}

fn pattern_covers_idea(pattern: &str) -> bool {
    let p = pattern.trim().trim_start_matches('/').trim_end_matches('/');
    p == ".idea" || p == ".idea/*" || p == "**/.idea" || p == ".idea/**"
}

/// 全局 ignore 文件解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalIgnore {
    /// `core.excludesFile` 指向或 git 默认路径。
    pub path: PathBuf,
    /// `core.excludesfile` | `default`。
    pub source: &'static str,
}

/// git 平台默认全局 ignore 路径：`$XDG_CONFIG_HOME/git/ignore`，
/// 未设 XDG 时回退 `~/.config/git/ignore`（与 git 内置默认一致，Windows 同样适用）。
pub fn default_global_ignore_path() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        let xdg = PathBuf::from(xdg);
        if !xdg.as_os_str().is_empty() {
            return xdg.join("git").join("ignore");
        }
    }
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("git").join("ignore")
}

/// 解析全局 ignore 路径。
///
/// 优先 `git config --get --path core.excludesfile`（在 `cwd` 下执行，因此会合并
/// 全局 + 仓库本地配置）；未配置时回退 `default_global_ignore_path()`。
///
/// `git config` 在键不存在时退出码 1 属正常情况，不视为错误。
pub async fn resolve_global_ignore(
    git: &crate::git::GitExecutor,
    cwd: &Path,
) -> AppResult<GlobalIgnore> {
    if let Ok(out) = git
        .run_utf8(
            cwd,
            &["config", "--get", "--path", "core.excludesfile"],
            false,
        )
        .await
    {
        if out.success {
            let raw = out.stdout.trim();
            if !raw.is_empty() {
                return Ok(GlobalIgnore {
                    path: PathBuf::from(raw),
                    source: "core.excludesfile",
                });
            }
        }
    }
    Ok(GlobalIgnore {
        path: default_global_ignore_path(),
        source: "default",
    })
}

/// 全局 ignore 路径解析缓存（TTL 5s）。
///
/// 动机：Windows 上每次 `git config` 子进程约 170-250ms（本机实测），而
/// `core.excludesFile` 极少变化。缓存后重复读取 <1ms（验收「全局 ignore 读取 <50ms」
/// 指缓存命中后的交互路径；冷启动首读仍受 git 子进程下限约束）。
pub const GLOBAL_IGNORE_TTL: Duration = Duration::from_secs(5);

pub struct GlobalIgnoreCache {
    ttl: Duration,
    entries: Mutex<HashMap<String, (GlobalIgnore, Instant)>>,
}

impl Default for GlobalIgnoreCache {
    fn default() -> Self {
        Self::new()
    }
}

impl GlobalIgnoreCache {
    pub fn new() -> Self {
        Self::with_ttl(GLOBAL_IGNORE_TTL)
    }

    pub fn with_ttl(ttl: Duration) -> Self {
        Self {
            ttl,
            entries: Mutex::new(HashMap::new()),
        }
    }

    pub fn get(&self, key: &str) -> Option<GlobalIgnore> {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let (value, at) = entries.get(key)?;
        if at.elapsed() > self.ttl {
            return None;
        }
        Some(value.clone())
    }

    pub fn put(&self, key: String, value: GlobalIgnore) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.insert(key, (value, Instant::now()));
    }

    /// 不触发子进程的窥视：供 check-ignore 解释器在不付出 `git config` 成本时复用已知路径。
    pub fn peek(&self, key: &str) -> Option<PathBuf> {
        self.get(key).map(|g| g.path)
    }

    // L4 告警清理：失效方法（仅单测消费；GlobalIgnoreCache 生产读路径经 TTL
    // 过期），缓存失效端点接线时移除。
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

/// 缓存版解析（命中 <1ms；未命中回退一次 `git config` 并写入缓存）。
pub async fn resolve_global_ignore_cached(
    cache: &GlobalIgnoreCache,
    git: &crate::git::GitExecutor,
    cwd: &Path,
) -> AppResult<GlobalIgnore> {
    let key = cwd.to_string_lossy().to_string();
    if let Some(hit) = cache.get(&key) {
        return Ok(hit);
    }
    let resolved = resolve_global_ignore(git, cwd).await?;
    cache.put(key, resolved.clone());
    Ok(resolved)
}

/// 检查/解释器：按候选 ignore 文件缓存内容，批量路径只读一次文件。
pub struct IgnoreExplainer<'a> {
    root: &'a Path,
    global: Option<PathBuf>,
    cache: HashMap<PathBuf, String>,
}

impl<'a> IgnoreExplainer<'a> {
    pub fn new(root: &'a Path, global: Option<PathBuf>) -> Self {
        Self {
            root,
            global,
            cache: HashMap::new(),
        }
    }

    fn read_cached(&mut self, path: &Path) -> String {
        if let Some(v) = self.cache.get(path) {
            return v.clone();
        }
        let v = read_or_empty(path);
        self.cache.insert(path.to_path_buf(), v.clone());
        v
    }

    /// 解释「为什么没有被忽略」，返回用户可读原因。
    ///
    /// 判定顺序：
    /// 1. 命中 `!` 否定规则 → 指出来源文件、行号、规则（最容易被误认为「规则写错」）；
    /// 2. 父目录被忽略但路径被否定 → 提示父目录；
    /// 3. 否则 → 未匹配任何忽略规则。
    pub fn explain(&mut self, rel_path: &str, ignored_parents: &[String]) -> String {
        let path = Path::new(rel_path);
        let mut candidates: Vec<(PathBuf, PathBuf)> = Vec::new();
        // 逐级向上：最深目录的 .gitignore 优先级最高（git 语义）。
        if let Some(parent) = path.parent() {
            let mut dir = parent.to_path_buf();
            loop {
                let candidate = self.root.join(&dir).join(".gitignore");
                if candidate.exists() {
                    candidates.push((candidate, dir.clone()));
                }
                if dir.as_os_str().is_empty() {
                    break;
                }
                dir = dir.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                if dir.as_os_str().is_empty() {
                    let root_candidate = self.root.join(".gitignore");
                    if root_candidate.exists() {
                        candidates.push((root_candidate, PathBuf::new()));
                    }
                    break;
                }
            }
        } else {
            let root_candidate = self.root.join(".gitignore");
            if root_candidate.exists() {
                candidates.push((root_candidate, PathBuf::new()));
            }
        }
        let gitdir =
            crate::git::worktree_gitdir(self.root).unwrap_or_else(|| self.root.join(".git"));
        let info_exclude = gitdir.join("info").join("exclude");
        if info_exclude.exists() {
            candidates.push((info_exclude, PathBuf::new()));
        }
        if let Some(g) = self.global.clone() {
            if g.exists() {
                candidates.push((g, PathBuf::new()));
            }
        }
        let mut negated: Option<(PathBuf, usize, String)> = None;
        for (file, base) in candidates {
            let content = self.read_cached(&file);
            let relative = path
                .strip_prefix(&base)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| rel_path.replace('\\', "/"));
            for (idx, line) in content.lines().enumerate() {
                let raw = line.trim_end();
                if raw.trim().is_empty() || raw.trim_start().starts_with('#') {
                    continue;
                }
                let Some(pattern) = raw.strip_prefix('!') else {
                    continue;
                };
                if loose_match(pattern.trim(), &relative) {
                    negated = Some((file.clone(), idx + 1, raw.to_string()));
                }
            }
        }
        if let Some((file, line, pattern)) = negated {
            let shown = display_path(&file, self.root);
            return format!(
                "被否定规则覆盖（{shown}:{line} {pattern}）；如需忽略请删除或调整该 ! 规则"
            );
        }
        if let Some(parent) = ignored_parents.first() {
            return format!(
                "父目录 {parent}/ 被忽略但该路径被 ! 规则否定；检查父目录规则与否定规则的先后顺序"
            );
        }
        "未匹配任何忽略规则（检查拼写/大小写、是否被 ! 否定、或规则写在更深的 .gitignore）"
            .to_string()
    }
}

/// 展示路径：项目根内用相对路径，根外（全局 ignore）用绝对路径。
fn display_path(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"))
}

/// 宽松 glob 匹配（仅用于「解释原因」，不是 gitignore 语义的完整实现）。
///
/// 支持：`**/` 前缀、`*`、`?`、目录后缀 `/`、锚定前缀 `/`；其余按字面匹配。
pub fn loose_match(pattern: &str, rel_path: &str) -> bool {
    let mut pat = pattern.trim();
    if pat.is_empty() {
        return false;
    }
    pat = pat.trim_start_matches('/');
    if let Some(rest) = pat.strip_suffix('/') {
        pat = rest;
    }
    if pat.is_empty() {
        return false;
    }
    let rel = rel_path.trim_start_matches('/');
    if let Some(idx) = pat.find("**/") {
        let tail = &pat[idx + 3..];
        return loose_match(tail, rel.rsplit('/').next().unwrap_or(rel)) || loose_match(tail, rel);
    }
    if pat.contains('*') || pat.contains('?') {
        return wildcard_match(pat, rel);
    }
    // 字面：整路径相等、路径后缀、或任一目录层级相等（如 `build` 匹配 `a/build/x`）
    rel == pat || rel.ends_with(&format!("/{pat}")) || rel.split('/').any(|seg| seg == pat)
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    // 简化实现：按 `*` 切片，要求依次出现（首段锚定开头，末段锚定结尾）。
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return text == pattern;
    }
    let mut cursor = 0usize;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        let part = part.trim_matches('/');
        if part.is_empty() {
            continue;
        }
        let Some(pos) = text[cursor..].find(part) else {
            return false;
        };
        if i == 0 && !pattern.starts_with('*') && pos != 0 {
            return false;
        }
        cursor += pos + part.len();
    }
    if !pattern.ends_with('*') {
        let tail = parts.last().copied().unwrap_or("");
        return text.ends_with(tail.trim_matches('/')) || tail.is_empty();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "heimdall-gi-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn append_rules_is_idempotent_and_preserves_crlf() {
        let dir = tempdir("append");
        let file = dir.join(".gitignore");
        std::fs::write(&file, "*.log\r\n").unwrap();
        let first = append_rules(&file, &["dist/"]).unwrap();
        assert_eq!(first.added, 1);
        let second = append_rules(&file, &["dist/"]).unwrap();
        assert_eq!(second.added, 0);
        assert_eq!(second.skipped, 1);
        let content = std::fs::read_to_string(&file).unwrap();
        assert!(content.contains("dist/\r\n"), "应保留 CRLF: {content:?}");
        assert_eq!(content.matches("dist/").count(), 1);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn store_dir_ignore_created_then_idempotent() {
        let dir = tempdir("store");
        let file = dir.join(".gitignore");
        let first = ensure_store_dir_ignore(&file).unwrap();
        assert!(first.created);
        assert_eq!(first.added, STORE_DIR_RULES.len());
        let content = std::fs::read_to_string(&file).unwrap();
        assert!(content.contains(STORE_DIR_MARKER));
        assert!(content.contains(".idea/"));
        let second = ensure_store_dir_ignore(&file).unwrap();
        assert!(!second.created);
        assert_eq!(second.added, 0, "幂等：第二次不得重复追加");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap().lines().count(),
            content.lines().count()
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn store_dir_ignore_keeps_user_content() {
        let dir = tempdir("store-user");
        let file = dir.join(".gitignore");
        std::fs::write(&file, "# user\ncustom.tmp\n").unwrap();
        let out = ensure_store_dir_ignore(&file).unwrap();
        assert_eq!(out.added, 1);
        let content = std::fs::read_to_string(&file).unwrap();
        assert!(content.contains("custom.tmp"));
        assert!(content.contains(".idea/"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn remove_store_dir_ignore_removes_only_generated_block() {
        let dir = tempdir("remove");
        let file = dir.join(".gitignore");
        std::fs::write(&file, "# user\ncustom.tmp\n").unwrap();
        ensure_store_dir_ignore(&file).unwrap();
        let removed = remove_store_dir_ignore(&file).unwrap();
        assert!(removed >= 2);
        let content = std::fs::read_to_string(&file).unwrap();
        assert!(content.contains("custom.tmp"));
        assert!(!content.contains(STORE_DIR_MARKER));
        assert!(!content.contains(".idea/"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn root_ignores_idea_detects_common_patterns() {
        let dir = tempdir("root-idea");
        std::fs::write(dir.join(".gitignore"), "node_modules/\n/.idea/\n").unwrap();
        assert!(root_ignores_idea(&dir));
        std::fs::write(dir.join(".gitignore"), "*.log\n").unwrap();
        assert!(!root_ignores_idea(&dir));
        std::fs::write(dir.join(".gitignore"), "!.idea/\n").unwrap();
        assert!(!root_ignores_idea(&dir), "否定规则不得视为已忽略");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn loose_match_handles_globs_and_suffixes() {
        assert!(loose_match(".idea/", ".idea"));
        assert!(loose_match("*.log", "a/b/x.log"));
        assert!(loose_match("build", "build"));
        assert!(loose_match("target/", "target/debug/x"));
        assert!(!loose_match("*.log", "a/b/x.txt"));
        assert!(!loose_match("dist", "a/dist2/x"));
    }

    #[test]
    fn explainer_reports_negation_source_and_line() {
        let dir = tempdir("explain");
        std::fs::write(dir.join(".gitignore"), "*.log\n!keep.log\n").unwrap();
        let mut ex = IgnoreExplainer::new(&dir, None);
        let reason = ex.explain("keep.log", &[]);
        assert!(reason.contains("否定"), "{reason}");
        assert!(reason.contains(":2"), "{reason}");
        assert!(reason.contains("keep.log"), "{reason}");
        let reason2 = ex.explain("other.txt", &[]);
        assert!(reason2.contains("未匹配"), "{reason2}");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn default_global_ignore_path_is_under_git() {
        let p = default_global_ignore_path();
        assert!(
            p.ends_with("git/ignore") || p.ends_with("git\\ignore"),
            "{p:?}"
        );
    }
}
