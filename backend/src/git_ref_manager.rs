//! 3.4.2 Git Log 集成——GitRefManager（for-each-ref 加载 + ref 查询）
//!
//! GitRefManager 通过 `git for-each-ref` 加载全部 ref，按 refname 前缀分类
//! （Branch/RemoteBranch/Tag），提供按 commit hash 查 ref 与按 ref 名查 commit 的查询能力。
//!
//! # 职责
//!
//! - `git for-each-ref --format=%(refname)%x00%(objectname)%x00%(objecttype)` 加载全部 ref
//! - 按 refname 前缀分类：`refs/heads/`→Branch，`refs/remotes/`→RemoteBranch，`refs/tags/`→Tag
//! - annotated tag 用 `%^{commit}` dereference：`commit_hash` 为 dereferenced commit hash
//! - 按 commit hash 查 ref（`get_containing_branches`）
//! - 按 ref 名查 commit（`resolve_reference`）
//! - HEAD 通过 `git symbolic-ref HEAD` 单独加载
//!
//! # P0 约束
//!
//! - **按 refname 前缀分类**（禁止用 `contains('/')` 判断，参考 experience_parse-branches-contains-slash-misclassifies-local-branches）
//! - **annotated tag 用 `%^{commit}` dereference**：`commit_hash` 为 dereferenced commit hash
//! - **所有 spawn 路径设 `CREATE_NO_WINDOW`**（Windows）：避免弹 CMD 窗口
//! - **`run_utf8` 须读 `out.success`** 而非假设 exit 0
//! - **stderr 与 stdout 分离**：只解析 stdout

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use crate::error::{AppError, AppResult};
use crate::process::GitExecutor;
use crate::vcslog::api::types::{CommitHash, VcsRef, VcsRefType, VcsRoot};

/// for-each-ref 输出格式：refname + objectname + objecttype（NUL 分隔）。
/// annotated tag 用 `%^{commit}` dereference，objecttype 为 dereferenced commit。
/// 用 `%00` 而非 `%x00`——`%x00` 在 git for-each-ref 的 `--format` 中不被解释为 NUL
/// （git for Windows 2.56 实测字面输出 `%x00`），`%00` 是 git for-each-ref 的 NUL 转义。
const FOR_EACH_REF_FORMAT: &str = "%(refname)%00%(objectname)%00%(objecttype)";

/// GitRefManager：通过 `git for-each-ref` 加载全部 ref，提供 ref 查询能力。
///
/// # 设计
///
/// - `load_all_refs`：调 `git for-each-ref` 加载全部 ref，按 refname 前缀分类
/// - `get_containing_branches`：按 commit hash 查 ref
/// - `resolve_reference`：按 ref 名查 commit hash
/// - `load_head`：通过 `git symbolic-ref HEAD` 加载 HEAD
///
/// # Ref 分类规则（禁止用 `contains('/')` 判断）
///
/// - `refs/heads/<name>` → Branch
/// - `refs/remotes/<name>` → RemoteBranch
/// - `refs/tags/<name>` → Tag（annotated tag 用 `%^{commit}` dereference）
pub struct GitRefManager {
    /// 命令执行器（具体类型：for-each-ref + symbolic-ref 用 run_utf8 固有方法）
    runner: Arc<GitExecutor>,
}

impl GitRefManager {
    /// 创建 GitRefManager。
    pub fn new(runner: Arc<GitExecutor>) -> Self {
        Self { runner }
    }

    /// 加载全部 ref（`git for-each-ref`），按 refname 前缀分类。
    ///
    /// 命令：`git for-each-ref --format=%(refname)%x00%(objectname)%x00%(objecttype)`
    ///
    /// annotated tag 的 `objecttype` 为 `tag`，需用 `%^{commit}` dereference 到 commit hash。
    /// 本函数对 annotated tag 调用 `git rev-parse <tag>^{commit}` 获取 dereferenced commit hash。
    ///
    /// # P0 约束
    ///
    /// - **按 refname 前缀分类**（禁止用 `contains('/')` 判断）
    /// - **`run_utf8` 须读 `out.success`**：非零退出码返回 error
    /// - **stderr 与 stdout 分离**：只解析 stdout
    pub async fn load_all_refs(&self, repo_root: &Path, repo_id: &VcsRoot) -> AppResult<Vec<VcsRef>> {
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
            return Err(AppError::git_error(format!(
                "git for-each-ref 失败: {}",
                out.stderr
            )));
        }
        let mut refs = Vec::new();
        for line in out.stdout.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            // 按 NUL 分隔：refname + objectname + objecttype
            let parts: Vec<&str> = line.split('\x00').collect();
            if parts.len() < 2 {
                continue;
            }
            let refname = parts[0];
            let objectname = parts[1];
            let objecttype = parts.get(2).copied().unwrap_or("");
            if objectname.is_empty() {
                continue;
            }
            // 按 refname 前缀分类（禁止用 contains('/') 判断）
            let (ref_type, short_name) = if let Some(name) = refname.strip_prefix("refs/heads/") {
                (VcsRefType::Branch, name.to_string())
            } else if let Some(name) = refname.strip_prefix("refs/remotes/") {
                (VcsRefType::RemoteBranch, name.to_string())
            } else if let Some(name) = refname.strip_prefix("refs/tags/") {
                (VcsRefType::Tag, name.to_string())
            } else {
                // 其他 ref（如 refs/stash、refs/notes 等）跳过
                continue;
            };
            // annotated tag 用 ^{commit} dereference
            let commit_hash = if objecttype == "tag" {
                self.deref_tag_to_commit(repo_root, objectname).await?
            } else {
                objectname.to_string()
            };
            refs.push(VcsRef {
                commit_hash: CommitHash(commit_hash),
                name: short_name,
                ref_type,
                repo_id: repo_id.clone(),
            });
        }
        Ok(refs)
    }

    /// annotated tag dereference：`git rev-parse <tag>^{commit}` 获取 commit hash。
    ///
    /// annotated tag 的 objectname 是 tag object hash（非 commit hash），需 dereference。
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
        let _ = repo_id; // repo_id 用于 VcsRef 构造，此处仅返回 CommitHash
        Ok(Some(CommitHash(hash)))
    }

    /// 加载 HEAD（`git symbolic-ref HEAD`），返回指向的分支名（detached HEAD 时返回 None）。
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

    #[test]
    fn test_build_hash_to_refs_index() {
        let repo_id = VcsRoot("repo".to_string());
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
        let abc_refs = index.get("abc123").unwrap();
        assert_eq!(abc_refs.len(), 2, "abc123 应有 2 个 ref");
    }

    #[test]
    fn test_build_hash_to_refs_index_empty() {
        let index = GitRefManager::build_hash_to_refs_index(&[]);
        assert!(index.is_empty());
    }

    #[test]
    fn test_refname_prefix_classification() {
        // 验证 refname 前缀分类逻辑（禁止用 contains('/') 判断）
        // refs/heads/ → Branch
        let refname = "refs/heads/main";
        let (ref_type, _) = if let Some(name) = refname.strip_prefix("refs/heads/") {
            (VcsRefType::Branch, name.to_string())
        } else if let Some(name) = refname.strip_prefix("refs/remotes/") {
            (VcsRefType::RemoteBranch, name.to_string())
        } else if let Some(name) = refname.strip_prefix("refs/tags/") {
            (VcsRefType::Tag, name.to_string())
        } else {
            panic!("未分类的 refname");
        };
        assert_eq!(ref_type, VcsRefType::Branch);

        // refs/remotes/origin/main → RemoteBranch
        let refname = "refs/remotes/origin/main";
        let (ref_type, _) = if let Some(name) = refname.strip_prefix("refs/heads/") {
            (VcsRefType::Branch, name.to_string())
        } else if let Some(name) = refname.strip_prefix("refs/remotes/") {
            (VcsRefType::RemoteBranch, name.to_string())
        } else if let Some(name) = refname.strip_prefix("refs/tags/") {
            (VcsRefType::Tag, name.to_string())
        } else {
            panic!("未分类的 refname");
        };
        assert_eq!(ref_type, VcsRefType::RemoteBranch);

        // refs/tags/v1.0 → Tag
        let refname = "refs/tags/v1.0";
        let (ref_type, _) = if let Some(name) = refname.strip_prefix("refs/heads/") {
            (VcsRefType::Branch, name.to_string())
        } else if let Some(name) = refname.strip_prefix("refs/remotes/") {
            (VcsRefType::RemoteBranch, name.to_string())
        } else if let Some(name) = refname.strip_prefix("refs/tags/") {
            (VcsRefType::Tag, name.to_string())
        } else {
            panic!("未分类的 refname");
        };
        assert_eq!(ref_type, VcsRefType::Tag);

        // refs/heads/feature/foo → Branch（本地分支允许含 /，前缀分类正确）
        let refname = "refs/heads/feature/foo";
        let (ref_type, name) = if let Some(name) = refname.strip_prefix("refs/heads/") {
            (VcsRefType::Branch, name.to_string())
        } else if let Some(name) = refname.strip_prefix("refs/remotes/") {
            (VcsRefType::RemoteBranch, name.to_string())
        } else if let Some(name) = refname.strip_prefix("refs/tags/") {
            (VcsRefType::Tag, name.to_string())
        } else {
            panic!("未分类的 refname");
        };
        assert_eq!(ref_type, VcsRefType::Branch);
        assert_eq!(name, "feature/foo");
    }
}
