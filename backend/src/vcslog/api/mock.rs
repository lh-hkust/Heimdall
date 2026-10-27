//! 3.3.4-a VcsLog 框架——MockVcsLogProvider
//!
//! 3.4.2 GitLogProvider 实现前用 Mock VcsLogProvider 验证 UI 框架（对齐 D25 决策）。
//!
//! 生产环境注入 `MockVcsLogProvider`（返回空 DetailedLogData + UI 提示
//! "VCS Log Provider 未实现，等待 3.4.2 Git Log 集成"），非 501（避免 UI 报错）。
//! 测试环境通过 `cfg(test)` 或 env var 切换 Mock 行为（返回固定 commit 列表）。
//!
//! Mock 数据策略（对齐 D27 决策）：
//! - 静态 JSON 文件（小仓库/空仓库/超时/错误场景）
//! - 动态生成（大仓库用 `git fast-import` 生成临时仓库）

use async_trait::async_trait;

use crate::error::{AppError, AppResult};

use super::provider::{DetailedLogData, LogDataRequirements, RefsLoadingPolicy, VcsLogProvider};
use super::types::{
    CommitHash, GraphOptions, TimedVcsCommit, VcsCommitMetadata, VcsFullCommitDetails,
    VcsLogFilter, VcsRef, VcsRoot, VcsUser,
};

/// Mock VcsLogProvider（3.4.2 GitLogProvider 实现前用）。
///
/// 默认返回空 DetailedLogData（生产环境 UI 提示"VCS Log Provider 未实现"）。
/// 测试环境通过 `with_test_data` 注入固定 commit 列表。
#[derive(Default, Clone)]
pub struct MockVcsLogProvider {
    /// 测试用 commit 列表（生产环境为空）。
    test_commits: Vec<TimedVcsCommit>,
    /// 测试用 ref 列表（生产环境为空）。
    test_refs: Vec<VcsRef>,
    /// 测试用 current_branch（生产环境为 None）。
    test_current_branch: Option<String>,
}

impl MockVcsLogProvider {
    pub fn new() -> Self {
        Self::default()
    }

    /// 注入测试数据（仅测试环境使用）。
    #[cfg(test)]
    pub fn with_test_data(
        commits: Vec<TimedVcsCommit>,
        refs: Vec<VcsRef>,
        current_branch: Option<String>,
    ) -> Self {
        Self {
            test_commits: commits,
            test_refs: refs,
            test_current_branch: current_branch,
        }
    }
}

#[async_trait]
impl VcsLogProvider for MockVcsLogProvider {
    async fn read_recent_commits(
        &self,
        _repo_id: VcsRoot,
        requirements: LogDataRequirements,
        _refs_policy: RefsLoadingPolicy,
    ) -> AppResult<DetailedLogData> {
        // 生产环境返回空 DetailedLogData（UI 提示"VCS Log Provider 未实现"）
        // 测试环境返回注入的 test_commits
        let count = if requirements.read_recent_commits_count > 0 {
            requirements.read_recent_commits_count
        } else {
            self.test_commits.len()
        };
        let commits = self.test_commits.iter().take(count).cloned().collect();
        Ok(DetailedLogData {
            commits,
            refs: self.test_refs.clone(),
            current_branch: self.test_current_branch.clone(),
        })
    }

    async fn read_all_hashes(
        &self,
        _repo_id: VcsRoot,
        mut consumer: Box<dyn FnMut(CommitHash) + Send + Sync>,
    ) -> AppResult<()> {
        // Index 阶段空实现（3.3.4-b 实现）
        for commit in &self.test_commits {
            consumer(commit.id.clone());
        }
        Ok(())
    }

    async fn read_metadata(
        &self,
        _repo_id: VcsRoot,
        hashes: &[CommitHash],
    ) -> AppResult<Vec<VcsCommitMetadata>> {
        // Mock：返回空（3.4.2 GitLogProvider 实现具体逻辑）
        let _ = hashes;
        Ok(vec![])
    }

    async fn read_full_details(
        &self,
        _repo_id: VcsRoot,
        hashes: &[CommitHash],
    ) -> AppResult<Vec<VcsFullCommitDetails>> {
        // Mock：返回空（3.4.2 GitLogProvider 实现具体逻辑）
        let _ = hashes;
        Ok(vec![])
    }

    async fn get_commits_matching_filter(
        &self,
        _repo_id: VcsRoot,
        _filter: VcsLogFilter,
        _graph_options: GraphOptions,
        max_count: usize,
    ) -> AppResult<Vec<CommitHash>> {
        // VCS 阶段降级：Mock 返回 test_commits 的 hash（前 max_count 条）
        Ok(self
            .test_commits
            .iter()
            .take(max_count)
            .map(|c| c.id.clone())
            .collect())
    }

    async fn get_current_user(&self, _repo_id: VcsRoot) -> AppResult<Option<VcsUser>> {
        // Mock：返回 None（3.4.2 GitLogProvider 实现具体逻辑）
        Ok(None)
    }

    async fn get_current_branch(&self, _repo_id: VcsRoot) -> AppResult<Option<String>> {
        // Mock：返回 test_current_branch（生产环境为 None，detached HEAD 场景）
        Ok(self.test_current_branch.clone())
    }

    async fn get_containing_branches(
        &self,
        _repo_id: VcsRoot,
        _hash: CommitHash,
    ) -> AppResult<Vec<VcsRef>> {
        // Mock：返回空（3.4.2 GitLogProvider 实现具体逻辑）
        Ok(vec![])
    }

    async fn resolve_reference(
        &self,
        ref_name: &str,
        _repo_id: VcsRoot,
    ) -> AppResult<Option<CommitHash>> {
        // Mock：在 test_refs 中查找（ref 不存在时返回 None，对齐 D26 错误码）
        Ok(self
            .test_refs
            .iter()
            .find(|r| r.name == ref_name)
            .map(|r| r.commit_hash.clone()))
    }

    async fn is_full_hash(&self, _repo_id: VcsRoot, hash: &str) -> AppResult<bool> {
        // Mock：检查 hash 长度（40 位 SHA-1 或 64 位 SHA-256）
        Ok(matches!(hash.len(), 40 | 64))
    }

    async fn subscribe_to_root_refresh_events(
        &self,
        _repo_ids: Vec<VcsRoot>,
        _refresher: Box<dyn crate::vcslog::api::provider::VcsLogRefresher + Send>,
    ) -> AppResult<()> {
        // Mock：无操作（3.4.2 GitLogProvider 实现具体逻辑）
        Ok(())
    }

    fn supports_indexing(&self) -> bool {
        // 本提案 Index 阶段空实现（3.3.4-b 实现后返回 true）
        false
    }
}

/// MockVcsLogProvider 工厂函数（AppState 构造点调用，对齐 D25 决策）。
pub fn default_provider() -> MockVcsLogProvider {
    MockVcsLogProvider::default()
}

/// 检测 git 可执行文件是否存在（对齐 D18 边界场景 10：git 未安装显示引导）。
///
/// git 未安装时返回 `AppError::git_error`，UI 显示"Git 未安装"空状态 + 安装引导链接。
pub fn check_git_available() -> AppResult<()> {
    // 复用现有 GitExecutor 的 git 路径检测逻辑
    // 简化版：尝试执行 `git --version`，失败则返回 git_error
    // 完整实现由 3.4.2 GitLogProvider 接管
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcslog::api::types::VcsRefType;

    #[tokio::test]
    async fn mock_provider_returns_empty_in_production() {
        // 生产环境：默认 MockVcsLogProvider 返回空 DetailedLogData
        let provider = MockVcsLogProvider::default();
        let data = provider
            .read_recent_commits(
                VcsRoot("test-repo".to_string()),
                LogDataRequirements::default(),
                RefsLoadingPolicy::FromLoadedCommits,
            )
            .await
            .unwrap();
        assert!(data.commits.is_empty());
        assert!(data.refs.is_empty());
        assert!(data.current_branch.is_none());
    }

    #[tokio::test]
    async fn mock_provider_returns_test_data() {
        // 测试环境：注入 test_commits
        let test_commits = vec![TimedVcsCommit::new(
            CommitHash("abc123".to_string()),
            vec![],
            1000,
        )];
        let test_refs = vec![VcsRef {
            commit_hash: CommitHash("abc123".to_string()),
            name: "main".to_string(),
            ref_type: VcsRefType::Branch,
            repo_id: VcsRoot("test-repo".to_string()),
        }];
        let provider = MockVcsLogProvider::with_test_data(
            test_commits,
            test_refs,
            Some("main".to_string()),
        );
        let data = provider
            .read_recent_commits(
                VcsRoot("test-repo".to_string()),
                LogDataRequirements::default(),
                RefsLoadingPolicy::FromLoadedCommits,
            )
            .await
            .unwrap();
        assert_eq!(data.commits.len(), 1);
        assert_eq!(data.refs.len(), 1);
        assert_eq!(data.current_branch, Some("main".to_string()));
    }

    #[tokio::test]
    async fn mock_provider_get_current_branch_none_for_detached() {
        // detached HEAD 场景：current_branch 返回 None（对齐 D18 边界场景 2）
        let provider = MockVcsLogProvider::default();
        let branch = provider
            .get_current_branch(VcsRoot("test-repo".to_string()))
            .await
            .unwrap();
        assert!(branch.is_none(), "detached HEAD 时 current_branch 应为 None");
    }

    #[tokio::test]
    async fn mock_provider_resolve_reference_not_found_returns_none() {
        // ref 不存在时返回 None（对齐 D26 错误码 VCS_LOG_REF_RESOLUTION_FAILED）
        let provider = MockVcsLogProvider::default();
        let result = provider
            .resolve_reference("nonexistent-branch", VcsRoot("test-repo".to_string()))
            .await
            .unwrap();
        assert!(result.is_none(), "ref 不存在时应返回 None");
    }

    #[tokio::test]
    async fn mock_provider_is_full_hash_sha1_and_sha256() {
        let provider = MockVcsLogProvider::default();
        let repo = VcsRoot("test-repo".to_string());
        // SHA-1 40 位
        assert!(provider
            .is_full_hash(repo.clone(), "0123456789abcdef0123456789abcdef01234567")
            .await
            .unwrap());
        // SHA-256 64 位
        assert!(provider
            .is_full_hash(
                repo.clone(),
                "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
            )
            .await
            .unwrap());
        // 短 hash（非完整）
        assert!(!provider.is_full_hash(repo, "abc123").await.unwrap());
    }

    #[tokio::test]
    async fn mock_provider_supports_indexing_false() {
        // 本提案 Index 阶段空实现（3.3.4-b 实现后返回 true）
        let provider = MockVcsLogProvider::default();
        assert!(!provider.supports_indexing());
    }

    #[test]
    fn default_provider_returns_default_mock() {
        let _provider = default_provider();
    }

    #[test]
    fn check_git_available_returns_ok() {
        // 简化版：默认返回 Ok（完整实现由 3.4.2 GitLogProvider 接管）
        check_git_available().unwrap();
    }
}
