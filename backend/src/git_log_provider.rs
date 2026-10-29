//! 3.4.2 Git Log 集成——GitLogProvider（VcsLogProvider trait 生产实现）
//!
//! `GitLogProvider` 实现 `VcsLogProvider` trait（`backend/src/vcslog/api/provider.rs`），
//! 调用 `GitCommandRunnerExt::log_stream` 流式获取 commits，通过 `GitRepositoryManager::find_repo_by_id`
//! 获取 `GitRepository`（`current_head`/`current_branch`/`root`）。
//!
//! AppState 注入点从 `MockVcsLogProvider` 替换为 `GitLogProvider`（`backend/src/state.rs:52`），
//! `/api/vcslog/:project_id/commits` 走真实 `git log` 数据（非 Mock 空数据）。
//!
//! # 关键设计（D5）
//!
//! - `GitLogProvider` 持 `Arc<GitRepositoryManager>` + `Arc<GitExecutor>`
//! - `read_recent_commits` 调 `manager.find_repo_by_id(repo_id)` 获取 `GitRepository`
//! - 调 `runner.log_stream(repo.root, page, per_page)` 流式收集 commits（trait 方法，通过 `use GitCommandRunnerExt as _` 启用）
//! - `get_current_branch` 通过 `GitRepository.current_branch` 返回（detached 时 None）
//! - `get_current_user` 调 `runner.run_utf8`（`GitExecutor` 固有方法，不经 trait），故 `runner` 用具体类型而非 trait 对象
//! - 其他方法（`read_all_hashes`/`read_metadata`/`read_full_details` 等）基础实现或默认空
//!
//! # 不实现 GPG 签名状态（D7）
//!
//! `VcsLogProvider` trait 不新增 `get_signature_status` 方法（vcslog-framework D10 预留位），
//! GPG 签名状态获取留给后续 change。

use std::sync::Arc;

use async_trait::async_trait;
use futures::StreamExt;

use crate::error::{AppError, AppResult};
use crate::process::GitExecutor;
use git_cmd::GitCommandRunnerExt as _;
use crate::vcslog::api::provider::{
    DetailedLogData, LogDataRequirements, RefsLoadingPolicy, VcsLogProvider,
};
use crate::vcslog::api::types::{
    CommitHash, GraphOptions, TimedVcsCommit, VcsCommitMetadata, VcsFullCommitDetails, VcsLogFilter,
    VcsRef, VcsRoot, VcsUser,
};

/// GitLogProvider：VcsLogProvider trait 的生产实现（D5）。
///
/// 调用 `GitCommandRunnerExt::log_stream` 流式获取 commits（trait 方法，通过 `use GitCommandRunnerExt as _` 启用），
/// 通过 `GitRepositoryManager` 获取 `GitRepository`（`current_head`/`current_branch`/`root`）。
///
/// `runner` 字段为 `Arc<GitExecutor>` 具体类型（非 trait 对象）：`log_stream` 通过 trait 引入启用，
/// `get_current_user` 调 `runner.run_utf8`（`GitExecutor` 固有方法，不在 trait 上）。
pub struct GitLogProvider {
    /// 多仓库管理器（获取 GitRepository）
    manager: Arc<git_repo::GitRepositoryManager>,
    /// 命令执行器（具体类型：log_stream 用 trait 方法，get_current_user 用 run_utf8 固有方法）
    runner: Arc<GitExecutor>,
}

impl GitLogProvider {
    /// 创建 GitLogProvider。
    pub fn new(manager: Arc<git_repo::GitRepositoryManager>, runner: Arc<GitExecutor>) -> Self {
        Self { manager, runner }
    }
}

#[async_trait]
impl VcsLogProvider for GitLogProvider {
    async fn read_recent_commits(
        &self,
        repo_id: VcsRoot,
        requirements: LogDataRequirements,
        _refs_policy: RefsLoadingPolicy,
    ) -> AppResult<DetailedLogData> {
        // 通过 repo_id 查找 GitRepository
        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        let current_branch = repo_guard
            .current_branch
            .as_ref()
            .map(|b| b.name.clone());
        // 收集 refs（branches + remotes）
        let refs: Vec<VcsRef> = repo_guard
            .branches
            .iter()
            .map(|b| VcsRef {
                commit_hash: CommitHash(b.hash.clone()),
                name: b.name.clone(),
                ref_type: if b.is_remote {
                    crate::vcslog::api::types::VcsRefType::RemoteBranch
                } else {
                    crate::vcslog::api::types::VcsRefType::Branch
                },
                repo_id: repo_id.clone(),
            })
            .collect();
        drop(repo_guard);

        // 分页参数：requirements.read_recent_commits_count 作为 per_page（默认 100）
        let per_page = if requirements.read_recent_commits_count > 0 {
            requirements.read_recent_commits_count.min(1000) as u32
        } else {
            100
        };
        let page = 1u32;

        // 流式读取 git log，收集为 Vec<TimedVcsCommit>
        let mut commits: Vec<TimedVcsCommit> = Vec::new();
        let mut stream = self.runner.log_stream(&root, page, per_page);
        while let Some(item) = stream.next().await {
            match item {
                Ok(entry) => {
                    let parents: Vec<CommitHash> = entry
                        .parents
                        .iter()
                        .map(|p| CommitHash(p.clone()))
                        .collect();
                    // timestamp：git log --pretty=format:%ar 返回相对时间字符串（如 "2 days ago"），
                    // TimedVcsCommit.timestamp 需要 epoch 秒。本 change 简化：用 0 作为占位
                    // （完整 epoch 解析留给后续 change，或改用 %ct 格式）。
                    // 注意：既有 CommitEntry.date 也是相对时间字符串，前端已适配。
                    commits.push(TimedVcsCommit::new(
                        CommitHash(entry.hash.clone()),
                        parents,
                        0, // timestamp 占位（相对时间字符串无法直接解析为 epoch）
                    ));
                }
                Err(e) => {
                    return Err(AppError::git_error(format!("git log 流式读取失败: {e}")));
                }
            }
        }

        Ok(DetailedLogData {
            commits,
            refs,
            current_branch,
        })
    }

    async fn read_all_hashes(
        &self,
        _repo_id: VcsRoot,
        _consumer: Box<dyn FnMut(CommitHash) + Send + Sync>,
    ) -> AppResult<()> {
        // Index 阶段空实现（3.3.4-b 实现，对齐 vcslog-framework D8）
        Ok(())
    }

    async fn read_metadata(
        &self,
        _repo_id: VcsRoot,
        _hashes: &[CommitHash],
    ) -> AppResult<Vec<VcsCommitMetadata>> {
        // 基础实现：返回空（完整 metadata 读取留给后续 change）
        Ok(Vec::new())
    }

    async fn read_full_details(
        &self,
        _repo_id: VcsRoot,
        _hashes: &[CommitHash],
    ) -> AppResult<Vec<VcsFullCommitDetails>> {
        // 基础实现：返回空（完整 details 读取留给后续 change）
        Ok(Vec::new())
    }

    async fn get_commits_matching_filter(
        &self,
        _repo_id: VcsRoot,
        _filter: VcsLogFilter,
        _graph_options: GraphOptions,
        _max_count: usize,
    ) -> AppResult<Vec<CommitHash>> {
        // VCS 阶段降级：本 change 简化为返回空（完整 filter 下推留给后续 change）
        Ok(Vec::new())
    }

    async fn get_current_user(&self, repo_id: VcsRoot) -> AppResult<Option<VcsUser>> {
        // 通过 GitRepository 获取当前用户（git config user.name + user.email）
        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        drop(repo_guard);

        // 调用 git config user.name + user.email
        let name_out = self
            .runner
            .run_utf8(&root, &["config", "user.name"], false)
            .await?;
        let email_out = self
            .runner
            .run_utf8(&root, &["config", "user.email"], false)
            .await?;
        let name = name_out.stdout.trim().to_string();
        let email = email_out.stdout.trim().to_string();
        if name.is_empty() && email.is_empty() {
            Ok(None)
        } else {
            Ok(Some(VcsUser { name, email }))
        }
    }

    async fn get_current_branch(&self, repo_id: VcsRoot) -> AppResult<Option<String>> {
        // 通过 GitRepository.current_branch 返回（detached 时 None）
        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        Ok(repo_guard
            .current_branch
            .as_ref()
            .map(|b| b.name.clone()))
    }

    async fn get_containing_branches(
        &self,
        _repo_id: VcsRoot,
        _hash: CommitHash,
    ) -> AppResult<Vec<VcsRef>> {
        // 基础实现：返回空（完整 containing branches 查询留给后续 change）
        Ok(Vec::new())
    }

    async fn resolve_reference(
        &self,
        _ref_name: &str,
        _repo_id: VcsRoot,
    ) -> AppResult<Option<CommitHash>> {
        // 基础实现：返回 None（完整 ref 解析留给后续 change）
        Ok(None)
    }

    async fn is_full_hash(&self, _repo_id: VcsRoot, hash: &str) -> AppResult<bool> {
        // SHA-1 40 位或 SHA-256 64 位
        Ok(matches!(hash.len(), 40 | 64))
    }

    async fn subscribe_to_root_refresh_events(
        &self,
        _repo_ids: Vec<VcsRoot>,
        _refresher: Box<dyn crate::vcslog::api::provider::VcsLogRefresher + Send>,
    ) -> AppResult<()> {
        // 基础实现：空操作（完整 subscribe 留给后续 change）
        Ok(())
    }

    // ---- 属性查询（同步，使用默认实现）----
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::GitExecutor;

    #[test]
    fn test_git_log_provider_new() {
        // A4: GitLogProvider 创建与字段完整
        let manager = Arc::new(git_repo::GitRepositoryManager::new());
        let runner = Arc::new(GitExecutor::new());
        let provider = GitLogProvider::new(manager, runner);
        // 验证可创建（字段私有，通过方法调用间接验证）
        let _ = &provider;
    }

    #[tokio::test]
    async fn test_get_current_branch_repo_not_found() {
        // repo_id 不存在时返回 not_found 错误
        let manager = Arc::new(git_repo::GitRepositoryManager::new());
        let runner = Arc::new(GitExecutor::new());
        let provider = GitLogProvider::new(manager, runner);
        let result = provider
            .get_current_branch(VcsRoot("nonexistent-repo-id".to_string()))
            .await;
        assert!(result.is_err(), "repo_id 不存在应返回错误");
    }

    #[tokio::test]
    async fn test_read_recent_commits_repo_not_found() {
        // repo_id 不存在时返回 not_found 错误
        let manager = Arc::new(git_repo::GitRepositoryManager::new());
        let runner = Arc::new(GitExecutor::new());
        let provider = GitLogProvider::new(manager, runner);
        let result = provider
            .read_recent_commits(
                VcsRoot("nonexistent-repo-id".to_string()),
                LogDataRequirements::default(),
                RefsLoadingPolicy::FromLoadedCommits,
            )
            .await;
        assert!(result.is_err(), "repo_id 不存在应返回错误");
    }

    #[test]
    fn test_is_full_hash() {
        // SHA-1 40 位
        let manager = Arc::new(git_repo::GitRepositoryManager::new());
        let runner = Arc::new(GitExecutor::new());
        let provider = GitLogProvider::new(manager, runner);
        // 40 位 SHA-1
        let sha1 = "0123456789abcdef0123456789abcdef01234567";
        // 64 位 SHA-256
        let sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        // 短 hash
        let short = "abc123";
        // 注意：is_full_hash 是 async 方法，这里用 block_on 测试
        let rt = tokio::runtime::Runtime::new().unwrap();
        let is_sha1 = rt.block_on(provider.is_full_hash(VcsRoot("test".to_string()), sha1)).unwrap();
        let is_sha256 = rt.block_on(provider.is_full_hash(VcsRoot("test".to_string()), sha256)).unwrap();
        let is_short = rt.block_on(provider.is_full_hash(VcsRoot("test".to_string()), short)).unwrap();
        assert!(is_sha1, "40 位 SHA-1 应为完整 hash");
        assert!(is_sha256, "64 位 SHA-256 应为完整 hash");
        assert!(!is_short, "短 hash 不应为完整 hash");
    }
}
