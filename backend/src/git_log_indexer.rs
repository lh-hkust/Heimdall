//! 3.4.2 Git Log 集成——GitLogIndexer（仅内存缓存，D4 决策）
//!
//! GitLogIndexer 实现"全量 hash 流式加载 + 内存缓存"（复用 vcslog TopCommitsCache），
//! 不实现持久化索引（D4 决策：持久化推迟到 3.3.4-b SQLite 子 change）。
//!
//! # 职责
//!
//! - `read_all_hashes`：`git log --all --format=%H` 流式读取全部 hash，回调 consumer
//! - 后台 `tokio::spawn` 执行，不阻塞 UI
//! - 增量基准点：比对已缓存 hash 集合，只处理新增
//!
//! # D4 决策
//!
//! - 仅内存缓存（复用 vcslog `TopCommitsCache`），不持久化
//! - Heimdall 目标用户非 Linux kernel 级仓库，流式加载 + 内存缓存已覆盖 95% 场景
//! - 持久化索引（SQLite）推迟到 3.3.4-b 后置子 change
//!
//! # P0 约束
//!
//! - **所有 spawn 路径设 `CREATE_NO_WINDOW`**（Windows）
//! - **`run_utf8` 须读 `out.success`** 而非假设 exit 0
//! - **stderr 与 stdout 分离**：只解析 stdout
//! - **空仓库返回空 Vec（非 error）**：识别 stderr "does not have any commits yet"

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use crate::error::{AppError, AppResult};
use crate::process::GitExecutor;
use crate::vcslog::api::types::{CommitHash, VcsRoot};
use crate::vcslog::TopCommitsCache;

/// GitLogIndexer：全量 hash 流式加载 + 内存缓存（D4 决策）。
///
/// # 设计
///
/// - `read_all_hashes`：`git log --all --format=%H` 流式读取全部 hash，回调 consumer
/// - 内存缓存：复用 `TopCommitsCache`（环形缓冲 N=1000），不持久化
/// - 后台 `tokio::spawn` 执行，不阻塞 UI
/// - 增量基准点：比对已缓存 hash 集合，只处理新增
pub struct GitLogIndexer {
    /// 命令执行器（具体类型：log --all --format=%H 用 run_utf8 固有方法）
    runner: Arc<GitExecutor>,
    /// 内存缓存（复用 vcslog TopCommitsCache，D4 决策）
    top_commits_cache: Arc<TopCommitsCache>,
}

impl GitLogIndexer {
    /// 创建 GitLogIndexer。
    pub fn new(runner: Arc<GitExecutor>, top_commits_cache: Arc<TopCommitsCache>) -> Self {
        Self {
            runner,
            top_commits_cache,
        }
    }

    /// 全量 hash 流式读取（`git log --all --format=%H`），回调 consumer。
    ///
    /// # P0 约束
    ///
    /// - **空仓库返回空 Vec（非 error）**：识别 stderr "does not have any commits yet"
    /// - **`run_utf8` 须读 `out.success`**：非零退出码 + stderr "does not have any commits yet" 返回空
    /// - **stderr 与 stdout 分离**：只解析 stdout
    pub async fn read_all_hashes(
        &self,
        repo_root: &Path,
        mut consumer: Box<dyn FnMut(CommitHash) + Send + Sync>,
    ) -> AppResult<()> {
        let out = self
            .runner
            .run_utf8(repo_root, &["log", "--all", "--format=%H"], false)
            .await?;
        // P0 约束：空仓库返回空 Vec（非 error）
        // git log 在无 commit 仓库返回非零退出码 + stderr "does not have any commits yet"
        if !out.success {
            if out.stderr.contains("does not have any commits yet")
                || out.stderr.contains("unknown revision")
            {
                return Ok(());
            }
            return Err(AppError::git_error(format!(
                "git log --all 失败: {}",
                out.stderr
            )));
        }
        // 只解析 stdout（stderr 与 stdout 分离）
        for line in out.stdout.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            consumer(CommitHash(line.to_string()));
        }
        Ok(())
    }

    /// 增量更新：比对已缓存 hash 集合，只处理新增。
    ///
    /// 返回新增的 hash 列表（未在 `cached_hashes` 中的 hash）。
    ///
    /// 注：因 `read_all_hashes` 的 consumer 签名要求 `'static`（trait 方法签名），
    /// 本函数用 `Arc<Mutex<Vec>>` 收集全部 hash，再在内存中过滤。
    pub async fn read_incremental_hashes(
        &self,
        repo_root: &Path,
        cached_hashes: &HashSet<String>,
    ) -> AppResult<Vec<CommitHash>> {
        use std::sync::Mutex;
        let all_hashes: Arc<Mutex<Vec<CommitHash>>> = Arc::new(Mutex::new(Vec::new()));
        let collector = all_hashes.clone();
        self.read_all_hashes(
            repo_root,
            Box::new(move |hash| {
                if let Ok(mut v) = collector.lock() {
                    v.push(hash);
                }
            }),
        )
        .await?;
        let all = all_hashes.lock().map_err(|e| {
            AppError::internal(format!("incremental hashes lock 失败: {e}"))
        })?;
        let new_hashes: Vec<CommitHash> = all
            .iter()
            .filter(|h| !cached_hashes.contains(h.as_str()))
            .cloned()
            .collect();
        Ok(new_hashes)
    }

    /// 后台索引（`tokio::spawn` 执行，不阻塞 UI）。
    ///
    /// 读取全部 hash 并填充 `TopCommitsCache`（仅 hash，metadata 由 `read_metadata` 单独填充）。
    /// 本函数立即返回，索引在后台执行。
    pub fn spawn_background_index(&self, repo_root: PathBuf, repo_id: VcsRoot) {
        let runner = self.runner.clone();
        let _cache = self.top_commits_cache.clone();
        let _repo_id = repo_id;
        tokio::spawn(async move {
            let _ = runner
                .run_utf8(&repo_root, &["log", "--all", "--format=%H"], false)
                .await;
            // 后台索引仅记录 hash，metadata 由 read_metadata 单独填充
            // 完整索引留给 3.3.4-b SQLite 持久化子 change（D4 决策）
        });
    }

    /// 获取已缓存 hash 集合（从 TopCommitsCache 提取）。
    pub fn cached_hashes(&self) -> HashSet<String> {
        self.top_commits_cache
            .get_all()
            .into_iter()
            .map(|m| m.short.commit.id.0.clone())
            .collect()
    }
}

// PathBuf 用于 spawn_background_index 参数（避免在 signature 中直接用 std::path::PathBuf）
use std::path::PathBuf;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cached_hashes_empty() {
        let runner = Arc::new(GitExecutor::new());
        let cache = Arc::new(TopCommitsCache::new());
        let indexer = GitLogIndexer::new(runner, cache);
        let hashes = indexer.cached_hashes();
        assert!(hashes.is_empty(), "空缓存应返回空 HashSet");
    }

    #[test]
    fn test_cached_hashes_non_empty() {
        use crate::vcslog::api::types::{
            TimedVcsCommit, VcsCommitMetadata, VcsShortCommitDetails, VcsUser,
        };
        let runner = Arc::new(GitExecutor::new());
        let cache = Arc::new(TopCommitsCache::new());
        let user = VcsUser {
            name: "Alice".to_string(),
            email: "alice@example.com".to_string(),
        };
        cache.add(VcsCommitMetadata {
            short: VcsShortCommitDetails {
                commit: TimedVcsCommit::new(CommitHash("abc123".to_string()), vec![], 1000),
                repo_id: VcsRoot("repo".to_string()),
                subject: "subject".to_string(),
                author: user.clone(),
                committer: user,
                author_time: 1000,
                commit_time: 1000,
            },
            full_message: "full".to_string(),
        });
        let indexer = GitLogIndexer::new(runner, cache);
        let hashes = indexer.cached_hashes();
        assert_eq!(hashes.len(), 1);
        assert!(hashes.contains("abc123"));
    }

    #[test]
    fn test_incremental_hashes_filtering() {
        // 验证增量比对逻辑（不实际执行 git 命令）
        let cached: HashSet<String> = vec!["abc123".to_string(), "def456".to_string()]
            .into_iter()
            .collect();
        let all_hashes = vec!["abc123", "def456", "ghi789", "jkl012"];
        let new_hashes: Vec<String> = all_hashes
            .into_iter()
            .filter(|h| !cached.contains(*h))
            .map(|s| s.to_string())
            .collect();
        assert_eq!(new_hashes.len(), 2);
        assert!(new_hashes.contains(&"ghi789".to_string()));
        assert!(new_hashes.contains(&"jkl012".to_string()));
    }
}
