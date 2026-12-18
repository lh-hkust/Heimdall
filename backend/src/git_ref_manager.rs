//! 3.4.2 Git Log 集成——GitRefManager（for-each-ref 加载 + ref 查询）
//!
//! GitRefManager 通过 `git for-each-ref` 加载全部 ref，按 refname 前缀分类
//! （Branch/RemoteBranch/Tag），提供按 commit hash 查 ref 与按 ref 名查 commit 的查询能力。
//!
//! # 职责
//!
//! - `git for-each-ref --format=%(refname)%00%(objectname)%00%(objecttype)%00%(*objectname)`
//!   一次加载全部 ref（审计 L-06：annotated tag 的 `%(*objectname)` 直接给出解引用 hash，
//!   不再对每个 tag 串行 spawn `git rev-parse`）
//! - 按 refname 前缀分类：`refs/heads/`→Branch，`refs/remotes/`→RemoteBranch，`refs/tags/`→Tag
//!   （审计 L-12：分类逻辑抽为 `classify_refname`，生产与测试共用，剥离即测试失败）
//! - refs 结果 1s TTL 缓存（key = repo 路径 + repo_id；失效条件 = TTL 过期或
//!   HEAD/packed-refs mtime 变化）
//! - 按 commit hash 查 ref（`get_containing_branches`）
//! - 按 ref 名查 commit（`resolve_reference`）
//! - HEAD 通过 `git symbolic-ref HEAD` 单独加载
//!
//! # P0 约束
//!
//! - **按 refname 前缀分类**（禁止用 `contains('/')` 判断，参考 experience_parse-branches-contains-slash-misclassifies-local-branches）
//! - **annotated tag 用 `%(*objectname)` dereference**：`commit_hash` 为 dereferenced commit hash
//! - **所有 spawn 路径设 `CREATE_NO_WINDOW`**（Windows）：统一经 `process::spawn`
//! - **`run_utf8` 须读 `out.success`** 而非假设 exit 0
//! - **stderr 与 stdout 分离**：只解析 stdout

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use tokio::sync::Mutex;

use crate::error::AppResult;
use crate::process::GitExecutor;
use crate::vcslog::api::types::{CommitHash, VcsRef, VcsRefType, VcsRoot};

/// for-each-ref 输出格式：refname + objectname + objecttype + `%(*objectname)`（NUL 分隔）。
///
/// 审计 L-06：`%(*objectname)` 对 annotated tag 输出解引用后的对象 hash（commit），
/// 对非 tag 输出空串。用一次 `for-each-ref` 替代 N 次 `git rev-parse`。
/// 用 `%00` 而非 `%x00`——`%x00` 在 git for-each-ref 的 `--format` 中不被解释为 NUL
/// （git for Windows 2.56 实测字面输出 `%x00`），`%00` 是 git for-each-ref 的 NUL 转义。
const FOR_EACH_REF_FORMAT: &str = "%(refname)%00%(objectname)%00%(objecttype)%00%(*objectname)";

/// refs 缓存 TTL（审计 L-06：1s，足够吸收同一请求周期内的重复加载，又不影响 ref 变更可见性）。
const REFS_CACHE_TTL: Duration = Duration::from_secs(1);

/// refs 缓存条目（key = repo 路径 + repo_id）。
#[derive(Clone)]
struct RefsCacheEntry {
    loaded_at: Instant,
    head_mtime: Option<SystemTime>,
    packed_refs_mtime: Option<SystemTime>,
    refs: Vec<VcsRef>,
}

/// GitRefManager：通过 `git for-each-ref` 加载全部 ref，提供 ref 查询能力。
///
/// # 设计
///
/// - `load_all_refs`：调 `git for-each-ref` 加载全部 ref，按 refname 前缀分类（1s TTL 缓存）
/// - `get_containing_branches`：按 commit hash 查 ref
/// - `resolve_reference`：按 ref 名查 commit hash
/// - `load_head`：通过 `git symbolic-ref HEAD` 加载 HEAD
///
/// # Ref 分类规则（禁止用 `contains('/')` 判断）
///
/// - `refs/heads/<name>` → Branch
/// - `refs/remotes/<name>` → RemoteBranch
/// - `refs/tags/<name>` → Tag（annotated tag 用 `%(*objectname)` dereference）
pub struct GitRefManager {
    /// 命令执行器（for-each-ref + symbolic-ref 用 run_utf8 固有方法）
    runner: Arc<GitExecutor>,
    /// refs 缓存（审计 L-06）
    cache: Mutex<HashMap<String, RefsCacheEntry>>,
}

impl GitRefManager {
    /// 创建 GitRefManager。
    pub fn new(runner: Arc<GitExecutor>) -> Self {
        Self {
            runner,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// 按 refname 前缀分类（审计 L-12：生产与测试共用的唯一实现）。
    ///
    /// - `refs/heads/<name>` → `(Branch, name)`
    /// - `refs/remotes/<name>` → `(RemoteBranch, name)`
    /// - `refs/tags/<name>` → `(Tag, name)`
    /// - 其它（`refs/stash`、`refs/notes` 等）→ `None`
    pub fn classify_refname(refname: &str) -> Option<(VcsRefType, String)> {
        if let Some(name) = refname.strip_prefix("refs/heads/") {
            Some((VcsRefType::Branch, name.to_string()))
        } else if let Some(name) = refname.strip_prefix("refs/remotes/") {
            Some((VcsRefType::RemoteBranch, name.to_string()))
        } else if let Some(name) = refname.strip_prefix("refs/tags/") {
            Some((VcsRefType::Tag, name.to_string()))
        } else {
            None
        }
    }

    /// 解析一行 `for-each-ref` 输出（审计 L-06，纯函数便于单测）。
    ///
    /// 返回 `(VcsRef, needs_deref)`：
    /// - `needs_deref = Some(tag_object_hash)` 仅当 objecttype == "tag" 且 `%(*objectname)` 为空
    ///   （极老 git / 特殊 tag；正常情况 `%(*objectname)` 已给出 commit hash）
    fn parse_for_each_ref_line(line: &str, repo_id: &VcsRoot) -> Option<(VcsRef, Option<String>)> {
        let line = line.trim_matches(['\r', '\n']);
        if line.is_empty() {
            return None;
        }
        let parts: Vec<&str> = line.split('\x00').collect();
        if parts.len() < 3 {
            return None;
        }
        let refname = parts[0];
        let objectname = parts[1];
        let objecttype = parts[2];
        let deref = parts.get(3).copied().unwrap_or("").trim();
        if objectname.is_empty() {
            return None;
        }
        // 按 refname 前缀分类（禁止用 contains('/') 判断）
        let (ref_type, short_name) = Self::classify_refname(refname)?;
        // annotated tag：优先 %(*objectname)，缺失才回退 rev-parse（避免 N+1）
        let (commit_hash, needs_deref) = if objecttype == "tag" {
            if deref.is_empty() {
                (objectname.to_string(), Some(objectname.to_string()))
            } else {
                (deref.to_string(), None)
            }
        } else {
            (objectname.to_string(), None)
        };
        Some((
            VcsRef {
                commit_hash: CommitHash(commit_hash),
                name: short_name,
                ref_type,
                repo_id: repo_id.clone(),
            },
            needs_deref,
        ))
    }

    /// 读取 HEAD 与 packed-refs 的 mtime（缓存失效依据，审计 L-06）。
    async fn refs_signature(repo_root: &Path) -> (Option<SystemTime>, Option<SystemTime>) {
        let head = tokio::fs::metadata(repo_root.join(".git").join("HEAD"))
            .await
            .ok()
            .and_then(|m| m.modified().ok());
        let packed = tokio::fs::metadata(repo_root.join(".git").join("packed-refs"))
            .await
            .ok()
            .and_then(|m| m.modified().ok());
        (head, packed)
    }

    /// 加载全部 ref（`git for-each-ref`），按 refname 前缀分类；1s TTL + mtime 缓存。
    ///
    /// annotated tag 的 commit hash 来自 `%(*objectname)`（审计 L-06：零额外子进程）。
    ///
    /// # P0 约束
    ///
    /// - **按 refname 前缀分类**（`classify_refname`）
    /// - **`run_utf8` 须读 `out.success`**：非零退出码返回 error
    /// - **stderr 与 stdout 分离**：只解析 stdout
    pub async fn load_all_refs(
        &self,
        repo_root: &Path,
        repo_id: &VcsRoot,
    ) -> AppResult<Vec<VcsRef>> {
        let cache_key = format!("{}::{}", repo_root.display(), repo_id.as_str());
        let (head_mtime, packed_mtime) = Self::refs_signature(repo_root).await;
        // 缓存命中：TTL 未过期且 HEAD/packed-refs 未变化
        {
            let cache = self.cache.lock().await;
            if let Some(entry) = cache.get(&cache_key) {
                if entry.loaded_at.elapsed() < REFS_CACHE_TTL
                    && entry.head_mtime == head_mtime
                    && entry.packed_refs_mtime == packed_mtime
                {
                    return Ok(entry.refs.clone());
                }
            }
        }

        let out = self
            .runner
            .run_utf8(
                repo_root,
                &["for-each-ref", &format!("--format={}", FOR_EACH_REF_FORMAT)],
                false,
            )
            .await?;
        // P0 约束：读 out.success 而非假设 exit 0
        if !out.success {
            return Err(crate::git::classify_git_error(&out));
        }

        let mut refs: Vec<VcsRef> = Vec::new();
        let mut needs_deref: Vec<(usize, String)> = Vec::new();
        for line in out.stdout.lines() {
            if let Some((r, deref)) = Self::parse_for_each_ref_line(line, repo_id) {
                if let Some(tag_obj) = deref {
                    needs_deref.push((refs.len(), tag_obj));
                }
                refs.push(r);
            }
        }
        // 兜底：仅对 `%(*objectname)` 缺失的 annotated tag 逐个 rev-parse（正常路径不会触发）
        for (idx, tag_object) in needs_deref {
            let commit_hash = self.deref_tag_to_commit(repo_root, &tag_object).await?;
            refs[idx].commit_hash = CommitHash(commit_hash);
        }

        // 写缓存
        {
            let mut cache = self.cache.lock().await;
            cache.insert(
                cache_key,
                RefsCacheEntry {
                    loaded_at: Instant::now(),
                    head_mtime,
                    packed_refs_mtime: packed_mtime,
                    refs: refs.clone(),
                },
            );
        }
        Ok(refs)
    }

    /// annotated tag dereference 兜底：`git rev-parse <tag>^{commit}`。
    ///
    /// 审计 L-06：正常路径由 `%(*objectname)` 提供，本函数只在极端场景（老 git / 空 `*objectname`）
    /// 触发，不再对每个 tag 串行调用。
    async fn deref_tag_to_commit(&self, repo_root: &Path, tag_object: &str) -> AppResult<String> {
        let rev = format!("{}^{{commit}}", tag_object);
        let out = self
            .runner
            .run_utf8(repo_root, &["rev-parse", &rev], false)
            .await?;
        if !out.success {
            // dereference 失败时 fallback 用 tag object hash（避免阻塞 ref 加载）
            return Ok(tag_object.to_string());
        }
        let hash = out.stdout.trim().to_string();
        if hash.is_empty() {
            return Ok(tag_object.to_string());
        }
        Ok(hash)
    }

    /// 按 commit hash 查 ref（返回指向该 commit 的所有 ref）。
    pub async fn get_containing_branches(
        &self,
        repo_root: &Path,
        repo_id: &VcsRoot,
        hash: &CommitHash,
    ) -> AppResult<Vec<VcsRef>> {
        let all_refs = self.load_all_refs(repo_root, repo_id).await?;
        Ok(all_refs
            .into_iter()
            .filter(|r| r.commit_hash == *hash)
            .collect())
    }

    /// 按 ref 名查 commit hash（ref 不存在时返回 None）。
    ///
    /// 接受短名（如 `main`）或完整 refname（如 `refs/heads/main`）。
    pub async fn resolve_reference(
        &self,
        repo_root: &Path,
        repo_id: &VcsRoot,
        ref_name: &str,
    ) -> AppResult<Option<CommitHash>> {
        // 先尝试 `git rev-parse <ref>^{commit}`（支持短名 + 完整 refname + annotated tag dereference）
        let rev = format!("{}^{{commit}}", ref_name);
        let out = self
            .runner
            .run_utf8(repo_root, &["rev-parse", &rev], false)
            .await?;
        if !out.success {
            // rev-parse 失败可能是 ref 不存在，返回 None（非 error）
            return Ok(None);
        }
        let hash = out.stdout.trim().to_string();
        if hash.is_empty() || hash.starts_with("fatal:") {
            return Ok(None);
        }
        // 验证 hash 是有效 commit hash（40 位 SHA-1 或 64 位 SHA-256）
        if !matches!(hash.len(), 40 | 64) {
            return Ok(None);
        }
        let _ = repo_id;
        Ok(Some(CommitHash(hash)))
    }

    /// 加载 HEAD（`git symbolic-ref HEAD`），返回指向的分支名（detached HEAD 时返回 None）。
    #[allow(dead_code)]
    pub async fn load_head(&self, repo_root: &Path) -> AppResult<Option<String>> {
        let out = self
            .runner
            .run_utf8(repo_root, &["symbolic-ref", "HEAD"], false)
            .await?;
        if !out.success {
            // detached HEAD 或 HEAD 不存在：symbolic-ref 返回非零退出码
            return Ok(None);
        }
        let refname = out.stdout.trim().to_string();
        if refname.is_empty() {
            return Ok(None);
        }
        // 返回短名（refs/heads/main → main）
        let short = refname
            .strip_prefix("refs/heads/")
            .unwrap_or(&refname)
            .to_string();
        Ok(Some(short))
    }

    /// 构建 commit hash → ref 索引（用于快速查询 containing branches）。
    #[allow(dead_code)]
    pub fn build_hash_to_refs_index(refs: &[VcsRef]) -> HashMap<String, Vec<VcsRef>> {
        let mut index: HashMap<String, Vec<VcsRef>> = HashMap::new();
        for r in refs {
            index
                .entry(r.commit_hash.as_str().to_string())
                .or_default()
                .push(r.clone());
        }
        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> VcsRoot {
        VcsRoot("repo".to_string())
    }

    #[test]
    fn test_build_hash_to_refs_index() {
        let repo_id = repo();
        let refs = vec![
            VcsRef {
                commit_hash: CommitHash("abc123".to_string()),
                name: "main".to_string(),
                ref_type: VcsRefType::Branch,
                repo_id: repo_id.clone(),
            },
            VcsRef {
                commit_hash: CommitHash("abc123".to_string()),
                name: "v1.0".to_string(),
                ref_type: VcsRefType::Tag,
                repo_id: repo_id.clone(),
            },
            VcsRef {
                commit_hash: CommitHash("def456".to_string()),
                name: "dev".to_string(),
                ref_type: VcsRefType::Branch,
                repo_id: repo_id.clone(),
            },
        ];
        let index = GitRefManager::build_hash_to_refs_index(&refs);
        assert_eq!(index.len(), 2, "应有 2 个 commit hash 条目");
        assert_eq!(index.get("abc123").unwrap().len(), 2);
    }

    #[test]
    fn test_build_hash_to_refs_index_empty() {
        let index = GitRefManager::build_hash_to_refs_index(&[]);
        assert!(index.is_empty());
    }

    /// 审计 L-12：分类逻辑来自生产 `classify_refname`（剥离生产实现即编译失败/测试变红）。
    #[test]
    fn test_refname_prefix_classification_uses_production_fn() {
        assert_eq!(
            GitRefManager::classify_refname("refs/heads/main"),
            Some((VcsRefType::Branch, "main".to_string()))
        );
        assert_eq!(
            GitRefManager::classify_refname("refs/remotes/origin/main"),
            Some((VcsRefType::RemoteBranch, "origin/main".to_string()))
        );
        assert_eq!(
            GitRefManager::classify_refname("refs/tags/v1.0"),
            Some((VcsRefType::Tag, "v1.0".to_string()))
        );
        // 本地分支允许含 `/`，前缀分类仍正确
        assert_eq!(
            GitRefManager::classify_refname("refs/heads/feature/foo"),
            Some((VcsRefType::Branch, "feature/foo".to_string()))
        );
        // 其他 ref 跳过
        assert_eq!(GitRefManager::classify_refname("refs/stash"), None);
        assert_eq!(GitRefManager::classify_refname("HEAD"), None);
    }

    /// 审计 L-06：annotated tag 直接使用 `%(*objectname)`，零额外 rev-parse。
    #[test]
    fn test_parse_for_each_ref_line_uses_deref_objectname() {
        let annotated = "refs/tags/v1.0\x00tagobjecthash\x00tag\x00commitFromDeref";
        let (r, needs_deref) =
            GitRefManager::parse_for_each_ref_line(annotated, &repo()).expect("应解析成功");
        assert_eq!(r.ref_type, VcsRefType::Tag);
        assert_eq!(r.name, "v1.0");
        assert_eq!(
            r.commit_hash.as_str(),
            "commitFromDeref",
            "annotated tag 必须用 %(*objectname) 解引用 hash"
        );
        assert!(needs_deref.is_none(), "正常情况不应需要额外 rev-parse");

        // 非 tag：commit hash = objectname
        let branch = "refs/heads/main\x00abc123\x00commit\x00";
        let (r, needs_deref) =
            GitRefManager::parse_for_each_ref_line(branch, &repo()).expect("应解析成功");
        assert_eq!(r.ref_type, VcsRefType::Branch);
        assert_eq!(r.commit_hash.as_str(), "abc123");
        assert!(needs_deref.is_none());
    }

    /// 审计 L-06：`%(*objectname)` 缺失的 annotated tag 才进入 rev-parse 兜底。
    #[test]
    fn test_parse_for_each_ref_line_tag_without_deref_needs_fallback() {
        let annotated = "refs/tags/v1.0\x00tagobjecthash\x00tag\x00";
        let (_r, needs_deref) =
            GitRefManager::parse_for_each_ref_line(annotated, &repo()).expect("应解析成功");
        assert_eq!(needs_deref.as_deref(), Some("tagobjecthash"));
    }

    /// 其它 ref（refs/stash）不进入结果。
    #[test]
    fn test_parse_for_each_ref_line_skips_other_refs() {
        let stash = "refs/stash\x00abc\x00commit\x00";
        assert!(GitRefManager::parse_for_each_ref_line(stash, &repo()).is_none());
    }
}
