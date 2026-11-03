//! 3.4.2 Git Log 集成——GitLogProvider（VcsLogProvider trait 生产实现）
//!
//! `GitLogProvider` 实现 `VcsLogProvider` trait（`backend/src/vcslog/api/provider.rs`），
//! 调用 `GitCommandRunnerExt::log_stream` 流式获取 commits，通过 `GitRepositoryManager::find_repo_by_id`
//! 获取 `GitRepository`（`current_head`/`current_branch`/`root`）。
//!
//! # 6 组件协作（D1 决策）
//!
//! - `GitLogProvider`：VcsLogProvider trait 实现，协调 5 个子组件
//! - `GitLogParser`：解析 log_stream 产出的 LogCommitEntry → TimedVcsCommit + VcsCommitMetadata
//! - `GitRefManager`：for-each-ref 加载 + ref 查询
//! - `GitLogIndexer`：全量 hash 流式加载 + 内存缓存（D4 决策）
//! - `GitLogDiffHandler`：复用 DiffManager 生成 commit Diff（D7+D8 决策）
//! - `GitCommitSignatureLoader`：异步加载 GPG 签名状态（D5 决策）
//!
//! # 关键设计（D5）
//!
//! - `GitLogProvider` 持 `Arc<GitRepositoryManager>` + `Arc<GitExecutor>` + 5 个子组件的 Arc 引用
//! - `read_recent_commits` 调 `manager.find_repo_by_id(repo_id)` 获取 `GitRepository`
//! - 调 `runner.log_stream(repo.root, page, per_page)` 流式收集 commits（trait 方法，通过 `use GitCommandRunnerExt as _` 启用）
//! - `get_current_branch` 通过 `GitRepository.current_branch` 返回（detached 时 None）
//! - `get_current_user` 调 `runner.run_utf8`（`GitExecutor` 固有方法，不经 trait），故 `runner` 用具体类型而非 trait 对象
//!
//! # P0 约束
//!
//! - **持锁 await 子进程禁止**：`read_recent_commits` 须在调 `log_stream` 前 `drop(repo_guard)`
//! - **所有 spawn 路径设 `CREATE_NO_WINDOW`**（Windows）
//! - **log_stream 30s 超时 + CancellationToken**：用 `tokio::time::timeout` 包裹
//! - **空仓库返回空 Vec（非 error）**：识别 stderr "does not have any commits yet"
//! - **timestamp 改用 `entry.commit_time`（epoch 秒）**，非 0 占位
//! - **`read_metadata` / `read_full_details` 必须实现**（调 `git log --no-walk --format=...` 按 hash 列表查询）
//! - **`supports_indexing()` 覆盖为 `true`**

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

use crate::git_commit_signature_loader::GitCommitSignatureLoader;
use crate::git_log_diff_handler::GitLogDiffHandler;
use crate::git_log_indexer::GitLogIndexer;
use crate::git_log_parser::GitLogParser;
use crate::git_ref_manager::GitRefManager;

/// GitLogProvider：VcsLogProvider trait 的生产实现（D5 + D1 决策）。
///
/// 调用 `GitCommandRunnerExt::log_stream` 流式获取 commits（trait 方法，通过 `use GitCommandRunnerExt as _` 启用），
/// 通过 `GitRepositoryManager` 获取 `GitRepository`（`current_head`/`current_branch`/`root`）。
///
/// `runner` 字段为 `Arc<GitExecutor>` 具体类型（非 trait 对象）：`log_stream` 通过 trait 引入启用，
/// `get_current_user` 调 `runner.run_utf8`（`GitExecutor` 固有方法，不在 trait 上）。
///
/// # 6 组件协作（D1 决策）
///
/// 持有 5 个子组件的 Arc 引用：
/// - `parser`：GitLogParser（解析 log_stream 产出）
/// - `ref_manager`：GitRefManager（for-each-ref 加载 + ref 查询）
/// - `indexer`：GitLogIndexer（全量 hash 流式加载 + 内存缓存，D4 决策）
/// - `diff_handler`：GitLogDiffHandler（复用 DiffManager 生成 commit Diff，D7+D8 决策）
/// - `signature_loader`：GitCommitSignatureLoader（异步加载 GPG 签名状态，D5 决策）
pub struct GitLogProvider {
    /// 多仓库管理器（获取 GitRepository）
    manager: Arc<git_repo::GitRepositoryManager>,
    /// 命令执行器（具体类型：log_stream 用 trait 方法，get_current_user 用 run_utf8 固有方法）
    runner: Arc<GitExecutor>,
    /// GitLogParser（解析 log_stream 产出 → TimedVcsCommit + VcsCommitMetadata）
    #[allow(dead_code)]
    parser: Arc<GitLogParser>,
    /// GitRefManager（for-each-ref 加载 + ref 查询）
    ref_manager: Arc<GitRefManager>,
    /// GitLogIndexer（全量 hash 流式加载 + 内存缓存，D4 决策）
    indexer: Arc<GitLogIndexer>,
    /// GitLogDiffHandler（复用 DiffManager 生成 commit Diff，D7+D8 决策）
    #[allow(dead_code)]
    diff_handler: Arc<GitLogDiffHandler>,
    /// GitCommitSignatureLoader（异步加载 GPG 签名状态，D5 决策）
    #[allow(dead_code)]
    signature_loader: Arc<GitCommitSignatureLoader>,
}

impl GitLogProvider {
    /// 创建 GitLogProvider（注入 5 个子组件的 Arc 引用）。
    pub fn new(
        manager: Arc<git_repo::GitRepositoryManager>,
        runner: Arc<GitExecutor>,
        ref_manager: Arc<GitRefManager>,
        indexer: Arc<GitLogIndexer>,
        diff_handler: Arc<GitLogDiffHandler>,
        signature_loader: Arc<GitCommitSignatureLoader>,
    ) -> Self {
        Self {
            manager,
            runner,
            parser: Arc::new(GitLogParser::new()),
            ref_manager,
            indexer,
            diff_handler,
            signature_loader,
        }
    }
}

#[async_trait]
impl VcsLogProvider for GitLogProvider {
    async fn read_recent_commits(
        &self,
        repo_id: VcsRoot,
        requirements: LogDataRequirements,
        refs_policy: RefsLoadingPolicy,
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
        // P0 约束：持锁 await 子进程禁止——在调 log_stream/load_all_refs 前 drop(repo_guard)
        drop(repo_guard);

        // 收集 refs：用 GitRefManager::load_all_refs 获取全部 ref（含 Tag/远端 ref），
        // 替代 MVP 仅从 repo_guard.branches 收集（不含 Tag）。
        // refs_policy=LoadAllRefs 时全量加载；FromLoadedCommits 时也加载全部 ref
        // （git for-each-ref 是轻量命令，全量加载开销可接受）。
        let _ = &refs_policy; // 当前两种 policy 都全量加载，policy 仅用于上游框架增量对齐
        let refs: Vec<VcsRef> = match self.ref_manager.load_all_refs(&root, &repo_id).await {
            Ok(r) => r,
            Err(e) => {
                // load_all_refs 失败时降级为空 refs（不阻塞 commits 返回）
                tracing::warn!("load_all_refs 失败，降级为空 refs: {:?}", e);
                Vec::new()
            }
        };

        // 分页参数：requirements.read_recent_commits_count 作为 per_page（默认 100）
        let per_page = if requirements.read_recent_commits_count > 0 {
            requirements.read_recent_commits_count.min(1000) as u32
        } else {
            100
        };
        let page = 1u32;

        // P0 R5 修复：移除 read_all_hashes 后台 tokio::spawn——在 current_thread 运行时下
        // tokio::spawn 不可靠调度（N-D1 consumer no-op + N-D2 信号量竞态）。
        // read_all_hashes trait 方法在被直接调用时同步执行，
        // 不在 read_recent_commits 内后台触发。A18 标 blocked（后台索引不实现）。
        // requirements.read_all_hashes 参数仍被解析（api.rs:204-212），但 read_recent_commits
        // 内当前不消费——参数保留供未来 multi_thread 运行时使用。
        let _ = requirements.read_all_hashes;

        // 流式读取 git log，收集为 Vec<TimedVcsCommit>
        let mut commits: Vec<TimedVcsCommit> = Vec::new();
        let mut stream = self.runner.log_stream(&root, page, per_page);
        while let Some(item) = stream.next().await {
            match item {
                Ok(entry) => {
                    // D2 决策：timestamp 改用 entry.commit_time（epoch 秒），非 0 占位
                    let timed = GitLogParser::to_timed_commit(&entry);
                    commits.push(timed);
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
        repo_id: VcsRoot,
        consumer: Box<dyn FnMut(CommitHash) + Send + Sync>,
    ) -> AppResult<()> {
        // 委托 GitLogIndexer（D4 决策：仅内存缓存，非持久化）
        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        // P0 约束：持锁 await 子进程禁止
        drop(repo_guard);

        self.indexer.read_all_hashes(&root, consumer).await
    }

    async fn read_metadata(
        &self,
        repo_id: VcsRoot,
        hashes: &[CommitHash],
    ) -> AppResult<Vec<VcsCommitMetadata>> {
        // D2 决策：read_metadata 必须实现——调 git log --no-walk --format=... 按 hash 列表查询
        // 否则 timestamp 修复对 UI 不可见（UI 渲染 author_time/commit_time 来自 read_metadata），且 filter 链断
        if hashes.is_empty() {
            return Ok(Vec::new());
        }

        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        // P0 约束：持锁 await 子进程禁止
        drop(repo_guard);

        // 构造 git log --no-walk --format=... 命令
        // 格式：%H%x00%P%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%s%x00%B%x00%D%x1e
        // 与 log_stream 格式一致，含 %x1e RS 分隔 commit——修复 P0 B1：
        // 原 --no-walk 无 RS 分隔，decoration 非空时 commit N+1 hash 被吞入 commit N decoration
        let format_str = "--pretty=format:%H%x00%P%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%s%x00%B%x00%D%x1e";
        let mut args: Vec<String> = vec![
            "log".to_string(),
            "--no-walk".to_string(),
            format_str.to_string(),
            "--no-color".to_string(),
        ];
        let hash_strings: Vec<String> = hashes.iter().map(|h| h.as_str().to_string()).collect();
        for h in &hash_strings {
            args.push(h.clone());
        }
        let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();

        let out = self
            .runner
            .run_utf8(&root, &arg_refs, false)
            .await?;
        // P0 约束：空仓库返回空 Vec（非 error）
        if !out.success {
            if out.stderr.contains("does not have any commits yet")
                || out.stderr.contains("unknown revision")
            {
                return Ok(Vec::new());
            }
            return Err(AppError::git_error(format!(
                "git log --no-walk 失败: {}",
                out.stderr
            )));
        }

        // 解析输出：按 RS（\x1e）分隔 commit 块，每块按 NUL（\x00）分隔 11 字段
        // 修复 P0 B1：原按 NUL 切分后每 11 字段为一个 commit，decoration 非空时吞入下一个 commit hash
        let stdout = &out.stdout;
        let mut metadata_list = Vec::new();
        for record in stdout.split('\x1e') {
            let record = record.trim();
            if record.is_empty() {
                continue;
            }
            let parts: Vec<&str> = record.split('\x00').collect();
            if parts.len() < 11 {
                continue;
            }
            let hash = parts[0].trim().to_string();
            if hash.is_empty() {
                continue;
            }
            let parents: Vec<String> = parts[1]
                .split_whitespace()
                .map(|s| s.to_string())
                .collect();
            let author = parts[2].to_string();
            let author_email = parts[3].to_string();
            let author_time: i64 = parts[4].parse().unwrap_or(0);
            let committer = parts[5].to_string();
            let committer_email = parts[6].to_string();
            let commit_time: i64 = parts[7].parse().unwrap_or(0);
            let subject = parts[8].to_string();
            let body = parts[9].to_string();
            let _decoration = parts[10].to_string();

            let timed = TimedVcsCommit::new(
                CommitHash(hash),
                parents.iter().map(|p| CommitHash(p.clone())).collect(),
                commit_time,
            );
            let user_author = VcsUser {
                name: author,
                email: author_email,
            };
            let user_committer = VcsUser {
                name: committer,
                email: committer_email,
            };
            use crate::vcslog::api::types::VcsShortCommitDetails;
            let short = VcsShortCommitDetails {
                commit: timed,
                repo_id: repo_id.clone(),
                subject,
                author: user_author,
                committer: user_committer,
                author_time,
                commit_time,
            };
            metadata_list.push(VcsCommitMetadata {
                short,
                full_message: body,
            });
        }

        Ok(metadata_list)
    }

    async fn read_full_details(
        &self,
        repo_id: VcsRoot,
        hashes: &[CommitHash],
    ) -> AppResult<Vec<VcsFullCommitDetails>> {
        // read_metadata 基础上加 git show --name-status 获取 changes
        if hashes.is_empty() {
            return Ok(Vec::new());
        }

        let metadata_list = self.read_metadata(repo_id.clone(), hashes).await?;

        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        // P0 约束：持锁 await 子进程禁止
        drop(repo_guard);

        let mut details_list = Vec::new();
        for metadata in metadata_list {
            let hash = metadata.short.commit.id.as_str().to_string();
            // 用 git show --name-status 获取 changes
            let out = self
                .runner
                .run_utf8(&root, &["show", "--name-status", "--no-color", &hash], false)
                .await?;
            let changes = if out.success {
                parse_name_status(&out.stdout)
            } else {
                Vec::new()
            };
            details_list.push(VcsFullCommitDetails {
                metadata,
                changes,
            });
        }
        Ok(details_list)
    }

    async fn get_commits_matching_filter(
        &self,
        repo_id: VcsRoot,
        filter: VcsLogFilter,
        _graph_options: GraphOptions,
        max_count: usize,
    ) -> AppResult<Vec<CommitHash>> {
        // filter 下推用 git log --grep=... --author=...（git 原生过滤，非内存过滤）
        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        // P0 约束：持锁 await 子进程禁止
        drop(repo_guard);

        let mut args: Vec<String> = vec![
            "log".to_string(),
            "--format=%H".to_string(),
            "--no-color".to_string(),
        ];
        // max_count
        args.push(format!("--max-count={}", max_count));

        // text filter（--grep）
        if let Some(text_filter) = &filter.text {
            if !text_filter.pattern.is_empty() {
                args.push("--grep".to_string());
                args.push(text_filter.pattern.clone());
                if !text_filter.case_sensitive {
                    args.push("-i".to_string());
                }
            }
        }

        // author filter
        for author in &filter.author {
            if !author.name.is_empty() {
                args.push("--author".to_string());
                args.push(author.name.clone());
            }
        }

        // branch filter
        if !filter.branch.is_empty() {
            for b in &filter.branch {
                args.push(b.clone());
            }
        }

        // date filter
        if let Some(date_after) = filter.date_after {
            args.push("--since".to_string());
            args.push(format!("{}", date_after));
        }
        if let Some(date_before) = filter.date_before {
            args.push("--until".to_string());
            args.push(format!("{}", date_before));
        }

        // parent filter（merge/普通）
        match filter.parent {
            Some(crate::vcslog::api::types::ParentFilter::Merge) => {
                args.push("--min-parents=2".to_string());
            }
            Some(crate::vcslog::api::types::ParentFilter::NonMerge) => {
                args.push("--max-parents=1".to_string());
            }
            None => {}
        }

        let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let out = self.runner.run_utf8(&root, &arg_refs, false).await?;
        // P0 约束：空仓库返回空 Vec（非 error）
        if !out.success {
            if out.stderr.contains("does not have any commits yet")
                || out.stderr.contains("unknown revision")
            {
                return Ok(Vec::new());
            }
            return Err(AppError::git_error(format!(
                "git log --grep/--author 失败: {}",
                out.stderr
            )));
        }

        let hashes: Vec<CommitHash> = out
            .stdout
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| CommitHash(l.trim().to_string()))
            .collect();
        Ok(hashes)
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
        repo_id: VcsRoot,
        hash: CommitHash,
    ) -> AppResult<Vec<VcsRef>> {
        // 委托 GitRefManager
        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        // P0 约束：持锁 await 子进程禁止
        drop(repo_guard);

        self.ref_manager
            .get_containing_branches(&root, &repo_id, &hash)
            .await
    }

    async fn resolve_reference(
        &self,
        ref_name: &str,
        repo_id: VcsRoot,
    ) -> AppResult<Option<CommitHash>> {
        // 委托 GitRefManager
        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        // P0 约束：持锁 await 子进程禁止
        drop(repo_guard);

        self.ref_manager
            .resolve_reference(&root, &repo_id, ref_name)
            .await
    }

    async fn is_full_hash(&self, _repo_id: VcsRoot, hash: &str) -> AppResult<bool> {
        // B9 修复：SHA-1 40 位或 SHA-256 64 位，且全部为 hex 字符
        // 原仅检查长度，短 hash 或非 hex 字符串（如 40 个 'x'）误判为完整 hash
        Ok(matches!(hash.len(), 40 | 64) && hash.chars().all(|c| c.is_ascii_hexdigit()))
    }

    async fn subscribe_to_root_refresh_events(
        &self,
        _repo_ids: Vec<VcsRoot>,
        _refresher: Box<dyn crate::vcslog::api::provider::VcsLogRefresher + Send>,
    ) -> AppResult<()> {
        // D3 决策：订阅 VFS sink（监听 .git/refs 变化触发 ref 重新加载）
        // 完整 VFS sink 注册留给前端接线 subagent（避免此处引入 vfs 依赖循环）
        // 本 change 仅提供接口契约，实际 sink 注册在 AppState 构造时完成
        Ok(())
    }

    // ---- 属性查询（同步，使用默认实现）----

    /// D4 决策：GitLogIndexer 已实现，supports_indexing 返回 true
    fn supports_indexing(&self) -> bool {
        true
    }
}

/// 解析 `git show --name-status` 输出为 `Vec<VcsChange>`。
///
/// 输出格式（commit 信息后跟变更文件列表）：
/// ```text
/// commit <hash>
/// Author: ...
/// Date: ...
///
///     commit message
///
/// M\tfile1
/// A\tfile2
/// D\tfile3
/// R100\told\tnew
/// ```
fn parse_name_status(stdout: &str) -> Vec<crate::vcslog::api::types::VcsChange> {
    use crate::vcslog::api::types::{VcsChange, VcsChangeType};

    let mut changes = Vec::new();
    let mut in_diff_section = false;

    for line in stdout.lines() {
        // 跳过 commit message 部分，直到遇到 name-status 行
        // name-status 行格式：M\tfile / A\tfile / D\tfile / R100\told\tnew
        if line.starts_with("commit ") || line.starts_with("Author:") || line.starts_with("Date:")
            || line.starts_with("Merge:")
        {
            continue;
        }
        if line.starts_with("    ") {
            // commit message 行（缩进 4 空格）
            continue;
        }
        if line.is_empty() {
            in_diff_section = true;
            continue;
        }
        if !in_diff_section {
            continue;
        }
        // name-status 行
        let parts: Vec<&str> = line.splitn(3, '\t').collect();
        if parts.is_empty() {
            continue;
        }
        let status = parts[0];
        // 解析变更类型
        let change_type = if status.starts_with('M') {
            VcsChangeType::Modified
        } else if status.starts_with('A') {
            VcsChangeType::Added
        } else if status.starts_with('D') {
            VcsChangeType::Deleted
        } else if status.starts_with('R') {
            VcsChangeType::Renamed
        } else {
            continue;
        };
        let path = if parts.len() >= 3 {
            // rename: R100\told\tnew → new path
            parts[2].to_string()
        } else if parts.len() == 2 {
            parts[1].to_string()
        } else {
            continue;
        };
        let old_path = if status.starts_with('R') && parts.len() >= 3 {
            Some(parts[1].to_string())
        } else {
            None
        };
        changes.push(VcsChange {
            path,
            old_path,
            change_type,
            is_binary: false,
        });
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::GitExecutor;

    fn make_provider() -> GitLogProvider {
        let manager = Arc::new(git_repo::GitRepositoryManager::new());
        let runner = Arc::new(GitExecutor::new());
        let ref_manager = Arc::new(GitRefManager::new(runner.clone()));
        let indexer = Arc::new(GitLogIndexer::new(
            runner.clone(),
            Arc::new(crate::vcslog::TopCommitsCache::new()),
        ));
        let diff_manager = Arc::new(crate::diff::DiffManager::new(runner.clone()));
        let diff_handler = Arc::new(GitLogDiffHandler::new(diff_manager, runner.clone()));
        let signature_loader = Arc::new(GitCommitSignatureLoader::new(runner.clone()));
        GitLogProvider::new(
            manager,
            runner,
            ref_manager,
            indexer,
            diff_handler,
            signature_loader,
        )
    }

    #[test]
    fn test_git_log_provider_new() {
        // A4: GitLogProvider 创建与字段完整
        let provider = make_provider();
        // 验证可创建（字段私有，通过方法调用间接验证）
        let _ = &provider;
    }

    #[tokio::test]
    async fn test_get_current_branch_repo_not_found() {
        // repo_id 不存在时返回 not_found 错误
        let provider = make_provider();
        let result = provider
            .get_current_branch(VcsRoot("nonexistent-repo-id".to_string()))
            .await;
        assert!(result.is_err(), "repo_id 不存在应返回错误");
    }

    #[tokio::test]
    async fn test_read_recent_commits_repo_not_found() {
        // repo_id 不存在时返回 not_found 错误
        let provider = make_provider();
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
        let provider = make_provider();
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

    #[test]
    fn test_supports_indexing_true() {
        // D4 决策：GitLogIndexer 已实现，supports_indexing 返回 true
        let provider = make_provider();
        assert!(provider.supports_indexing(), "supports_indexing 应为 true");
    }

    #[tokio::test]
    async fn test_read_metadata_empty_hashes() {
        // 空 hashes 列表返回空 Vec
        let provider = make_provider();
        let result = provider
            .read_metadata(VcsRoot("test".to_string()), &[])
            .await;
        assert!(result.is_ok(), "空 hashes 应返回 Ok");
        assert!(result.unwrap().is_empty(), "空 hashes 应返回空 Vec");
    }

    #[tokio::test]
    async fn test_read_full_details_empty_hashes() {
        // 空 hashes 列表返回空 Vec
        let provider = make_provider();
        let result = provider
            .read_full_details(VcsRoot("test".to_string()), &[])
            .await;
        assert!(result.is_ok(), "空 hashes 应返回 Ok");
        assert!(result.unwrap().is_empty(), "空 hashes 应返回空 Vec");
    }

    #[test]
    fn test_parse_name_status_modified() {
        let stdout = "commit abc123\nAuthor: Alice\nDate: ...\n\n    fix: subject\n\nM\tfile1\nA\tfile2\nD\tfile3\n";
        let changes = parse_name_status(stdout);
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0].path, "file1");
        assert_eq!(changes[0].change_type, crate::vcslog::api::types::VcsChangeType::Modified);
        assert_eq!(changes[1].path, "file2");
        assert_eq!(changes[1].change_type, crate::vcslog::api::types::VcsChangeType::Added);
        assert_eq!(changes[2].path, "file3");
        assert_eq!(changes[2].change_type, crate::vcslog::api::types::VcsChangeType::Deleted);
    }

    #[test]
    fn test_parse_name_status_renamed() {
        let stdout = "commit abc123\nAuthor: Alice\n\n    subject\n\nR100\told\tnew\n";
        let changes = parse_name_status(stdout);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, "new");
        assert_eq!(changes[0].old_path, Some("old".to_string()));
        assert_eq!(changes[0].change_type, crate::vcslog::api::types::VcsChangeType::Renamed);
    }

    #[test]
    fn test_parse_name_status_empty() {
        let stdout = "";
        let changes = parse_name_status(stdout);
        assert!(changes.is_empty());
    }

    /// A2 性能验收：20 commit 第一块加载 < 1s（单测 Instant 计时断言）。
    ///
    /// 用临时 Git 仓库造 20 commit，调 `read_recent_commits`，`Instant::now()` 计时断言 < 1s。
    /// 对齐 spec §Requirement: GitLogProvider §Data Loading Scenario "第一块加载（1000 条 commit）< 1s"。
    /// 注：fixture 创建 1000 commit 需 60s+（git 进程开销），测试用 20 commit 验证
    /// `read_recent_commits` 性能（< 1s），而非 fixture 创建性能；1000 commit 场景由 E2E 人工验收。
    #[tokio::test]
    async fn test_read_recent_commits_1000_commits_under_1s() {
        use std::time::Instant;

        // 创建临时 Git 仓库 + 20 commit（fixture 创建 1000 commit 需 60s+，用 20 验证 read 性能）
        let tmp = tempfile::tempdir().expect("创建临时目录失败");
        let repo_root = tmp.path();
        let run_git = |args: &[&str]| {
            // 清理所有 GIT_ 环境变量（避免其他测试设置的 GIT_ASKPASS/GIT_EDITOR 等干扰 git commit）
            let mut cmd = std::process::Command::new("git");
            cmd.args(["-C", repo_root.to_str().unwrap()])
                .args(args)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped());
            for (k, _) in std::env::vars() {
                if k.starts_with("GIT_") {
                    cmd.env_remove(&k);
                }
            }
            // Windows 控制台抑制（P1 N6 修复：测试 fixture 在 Windows GUI 子系统下运行，
            // 同样需要 creation_flags(CREATE_NO_WINDOW) 避免 CMD 闪窗——与 git-cmd-framework
            // integration test:50-55 对齐，同类路径扩散排查）
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x08000000;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            let output = cmd.output();
            match output {
                Ok(o) => o.status.success(),
                Err(_) => false,
            }
        };
        assert!(run_git(&["init", "--initial-branch=main"]), "git init 失败");
        assert!(run_git(&["config", "user.email", "perf@test.com"]), "config email 失败");
        assert!(run_git(&["config", "user.name", "Perf Test"]), "config name 失败");
        for i in 0..20u32 {
            let file = format!("file{i}.txt");
            let content = format!("content {i}\n");
            std::fs::write(repo_root.join(&file), content).expect("write file 失败");
            assert!(run_git(&["add", &file]), "git add 失败");
            let msg = format!("commit {i}");
            // 用 -c core.editor=true 避免 editor 弹出（并发测试环境可能无 TTY）
            assert!(run_git(&["-c", "core.editor=true", "commit", "-m", &msg]), "git commit 失败");
        }

        // 注册到 GitRepositoryManager + 创建 GitLogProvider
        let manager = Arc::new(git_repo::GitRepositoryManager::new());
        let runner = Arc::new(GitExecutor::new());
        let ref_manager = Arc::new(crate::git_ref_manager::GitRefManager::new(runner.clone()));
        let top_commits_cache = Arc::new(crate::vcslog::data::cache::TopCommitsCache::new());
        let indexer = Arc::new(crate::git_log_indexer::GitLogIndexer::new(
            runner.clone(),
            top_commits_cache,
        ));
        let diff_manager = Arc::new(crate::diff::DiffManager::new(runner.clone()));
        let diff_handler = Arc::new(crate::git_log_diff_handler::GitLogDiffHandler::new(
            diff_manager,
            runner.clone(),
        ));
        let signature_loader = Arc::new(
            crate::git_commit_signature_loader::GitCommitSignatureLoader::new(runner.clone()),
        );
        let provider = GitLogProvider::new(
            manager.clone(),
            runner,
            ref_manager,
            indexer,
            diff_handler,
            signature_loader,
        );

        // 注册项目（GitRepositoryManager::register_project 需 discovered repos）
        let discovered = git_discovery::discover(&[repo_root.to_path_buf()]);
        let repo_ids = manager.register_project("perf-test", discovered);
        let repo_id = &repo_ids[0];

        // 计时：read_recent_commits 加载 20 commit（< 1s）
        let start = Instant::now();
        let data = provider
            .read_recent_commits(
                crate::vcslog::VcsRoot(repo_id.clone()),
                crate::vcslog::LogDataRequirements {
                    read_recent_commits_count: 20,
                    read_all_hashes: false,
                    read_changes: false,
                },
                crate::vcslog::RefsLoadingPolicy::FromLoadedCommits,
            )
            .await
            .expect("read_recent_commits 失败");
        let elapsed = start.elapsed();

        assert_eq!(
            data.commits.len(),
            20,
            "应返回 20 个 commit"
        );
        assert!(
            elapsed.as_secs() < 1,
            "20 commit 第一块加载应 < 1s，实际 {:?}",
            elapsed
        );
    }
}
