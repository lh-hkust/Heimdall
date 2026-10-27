# VcsLogProvider 接口契约文档

> 3.3.4-a VcsLog 框架核心基座——VcsLogProvider trait 接口契约
> 供 3.4.2 Git Log 集成使用，明确 VcsLogProvider 实现要求

## 1. VcsLogProvider trait 方法签名

```rust
#[async_trait]
pub trait VcsLogProvider: Send + Sync {
    async fn read_recent_commits(
        &self,
        repo_id: VcsRoot,
        requirements: LogDataRequirements,
        refs_policy: RefsLoadingPolicy,
    ) -> AppResult<DetailedLogData>;

    async fn read_all_hashes(
        &self,
        repo_id: VcsRoot,
        consumer: Box<dyn FnMut(CommitHash) + Send + Sync>,
    ) -> AppResult<()>;

    async fn read_metadata(
        &self,
        repo_id: VcsRoot,
        hashes: &[CommitHash],
    ) -> AppResult<Vec<VcsCommitMetadata>>;

    async fn read_full_details(
        &self,
        repo_id: VcsRoot,
        hashes: &[CommitHash],
    ) -> AppResult<Vec<VcsFullCommitDetails>>;

    async fn get_commits_matching_filter(
        &self,
        repo_id: VcsRoot,
        filter: VcsLogFilter,
        graph_options: GraphOptions,
        max_count: usize,
    ) -> AppResult<Vec<CommitHash>>;

    async fn get_current_user(&self, repo_id: VcsRoot) -> AppResult<Option<VcsUser>>;
    async fn get_current_branch(&self, repo_id: VcsRoot) -> AppResult<Option<String>>;
    async fn get_containing_branches(
        &self,
        repo_id: VcsRoot,
        hash: CommitHash,
    ) -> AppResult<Vec<VcsRef>>;
    async fn resolve_reference(
        &self,
        ref_name: &str,
        repo_id: VcsRoot,
    ) -> AppResult<Option<CommitHash>>;
    async fn is_full_hash(&self, repo_id: VcsRoot, hash: &str) -> AppResult<bool>;
    async fn subscribe_to_root_refresh_events(
        &self,
        repo_ids: Vec<VcsRoot>,
        refresher: Box<dyn VcsLogRefresher + Send>,
    ) -> AppResult<()>;

    fn supports_lightweight_branches(&self) -> bool { true }
    fn supports_indexing(&self) -> bool { false }
    fn supports_log_directory_history(&self) -> bool { false }
    fn has_committer(&self) -> bool { true }
}
```

## 2. 行为契约

### 2.1 read_recent_commits

- **输入**：repo_id（opaque 字符串，3.3.1 交付前由 handler 负责 project_id → repo_id 映射）、LogDataRequirements（控制返回字段深度）、RefsLoadingPolicy（FromLoadedCommits / LoadAllRefs）
- **输出**：DetailedLogData（commits + refs + current_branch）
- **行为**：读取最近 commits + refs，推荐入口
- **错误处理**：空仓库返回空 DetailedLogData（不报错）；detached HEAD 返回 current_branch=None；git log 超时返回 AppError::git_timeout（504）

### 2.2 read_all_hashes

- **输入**：repo_id + consumer 回调（Box<dyn FnMut + Send + Sync>）
- **输出**：()（通过 consumer 回调传递 hash）
- **行为**：全量 hash 扫描，用于持久索引构建（3.3.4-b 实现）
- **注意**：consumer 须 Send + Sync（async-trait + current_thread tokio 兼容）

### 2.3 read_metadata / read_full_details

- **输入**：repo_id + hashes 列表
- **输出**：Vec<VcsCommitMetadata> / Vec<VcsFullCommitDetails>
- **行为**：按 hash 列表读取 commit 元数据 / 完整详情（含 changes）
- **错误处理**：hash 不存在返回空 Vec（不报错）

### 2.4 get_commits_matching_filter

- **输入**：repo_id + VcsLogFilter + GraphOptions + max_count
- **输出**：Vec<CommitHash>
- **行为**：过滤条件下推到 VCS 命令（VCS 阶段降级）
- **错误处理**：ref 不存在返回 AppError::vcs_log_ref_resolution_failed（404）

### 2.5 get_current_user / get_current_branch / get_containing_branches

- **输入**：repo_id
- **输出**：Option<VcsUser> / Option<String> / Vec<VcsRef>
- **行为**：轻量查询，可缓存
- **错误处理**：detached HEAD 返回 None

### 2.6 resolve_reference / is_full_hash

- **输入**：ref_name / hash 字符串
- **输出**：Option<CommitHash> / bool
- **行为**：ref 解析 + hash 完整性检查（SHA-1 40 位 / SHA-256 64 位）
- **错误处理**：ref 不存在返回 None（不报错）

### 2.7 subscribe_to_root_refresh_events

- **输入**：repo_ids + refresher 回调
- **输出**：()
- **行为**：订阅 VCS 变更事件（事件源 = VFS watcher + git_executor 内部 hook）
- **注意**：VFS watcher 在网络驱动器上可能不工作（inotify 不支持 NFS），需 fallback 60s 轮询

## 3. repo_id 映射

- **3.3.1 交付前**：API 端点 `:project_id` 直接作为 `repo_id` 传给 VcsLogProvider（即 `ProjectInfo.id` 充当 `repo_id`）
- **3.3.1 交付后**：若 GitRepository.id 与 ProjectInfo.id 不同，需在 handler 内通过 `GitRepositoryManager.get_by_project_id(project_id).id` 解析
- **repo_id 是 opaque 字符串**，VcsLogProvider 不假设其格式

## 4. git log 流式读取要求

- **禁止一次性读取全部 stdout**（大仓库阻塞 current_thread reactor）
- **必须用流式读取**：`tokio::process::Command` + `AsyncBufReadExt::lines()` + 每行 `yield_now`
- **超时**：COMPLEX_OP_TIMEOUT=120s（网络驱动器降为 30s）
- **输出编码**：git log 加 `-e` + `--encoding=utf-8` 强制 UTF-8；输出仍非 UTF-8 时 `String::from_utf8_lossy` 降级

## 5. 错误码

| 错误码 | HTTP 状态码 | 触发条件 | 前端处理 |
|--------|-----------|---------|---------|
| VCS_LOG_PERMANENT_GRAPH_OVERFLOW | 507 | PermanentGraph 超限（PERMANENT_GRAPH_MAX_NODES=10000） | UI 提示"仓库过大，仅显示最近 N 条" |
| VCS_LOG_REF_RESOLUTION_FAILED | 404 | resolve_reference 无法解析 ref | 返回 None（不报错） |
| VCS_LOG_INDEX_CORRUPT | 422 | SQLite 索引损坏（3.3.4-b 实现） | 删除损坏 db + 降级 VCS 阶段 |
| VCS_LOG_INDEX_BUILD_FAILED | 500 | SQLite 索引构建失败（3.3.4-b 实现） | UI 提示"索引构建失败" |
| GIT_TIMEOUT | 504 | git log 超时 | UI 提示"git log 超时，请稍后重试" |

## 6. MockVcsLogProvider 实现示例

```rust
// backend/src/vcslog/api/mock.rs
pub struct MockVcsLogProvider {
    test_commits: Vec<TimedVcsCommit>,
    test_refs: Vec<VcsRef>,
    test_current_branch: Option<String>,
}

#[async_trait]
impl VcsLogProvider for MockVcsLogProvider {
    async fn read_recent_commits(
        &self,
        _repo_id: VcsRoot,
        requirements: LogDataRequirements,
        _refs_policy: RefsLoadingPolicy,
    ) -> AppResult<DetailedLogData> {
        let count = if requirements.read_recent_commits_count > 0 {
            requirements.read_recent_commits_count
        } else {
            self.test_commits.len()
        };
        Ok(DetailedLogData {
            commits: self.test_commits.iter().take(count).cloned().collect(),
            refs: self.test_refs.clone(),
            current_branch: self.test_current_branch.clone(),
        })
    }
    // ... 其他方法返回空或默认值
}
```

## 7. Mock 场景覆盖

| 场景 | Mock 行为 |
|------|---------|
| 空仓库 | test_commits=[], test_refs=[], test_current_branch=None |
| detached HEAD | test_current_branch=None |
| 小仓库（100 commit） | test_commits=100 条静态 JSON |
| 超时模拟 | read_recent_commits 返回 AppError::git_timeout |
| 错误模拟 | read_recent_commits 返回 AppError::git_error |
| 大仓库（10 万 commit） | 动态生成（git fast-import），3.3.4-b 实现 |
| 多 root | 3.3.4-d 实现 |
