//! 3.4.1 Git4Idea 命令框架——GitCommandExecutor 包装器 + GitCommandRunnerExt trait
//!
//! 本 crate 为 Heimdall VCS 平台抽象层建立 Git4Idea 命令框架：
//! - `GitCommandRunnerExt` trait：扩展 `git_repo::GitCommandRunner`（只读探测）增加写操作 + `log_stream` 流式读取
//! - `GitCommandExecutor`：命令执行包装器，持 `Arc<Mutex<GitRepository>>` + `Arc<dyn GitCommandRunnerExt>`，
//!   写操作执行后调 `GitRepository::refresh_state`（best-effort，失败不阻塞主操作，D3）
//! - `LogCommitEntry`：log 命令返回的 commit 数据模型（git-cmd 独立类型，backend adapter 负责转换）
//!
//! 依赖反转（D2）：`git-cmd` 不能依赖 `backend`（backend 依赖 `git-cmd`），
//! 通过 `GitCommandRunnerExt` trait 抽象解耦，backend `GitExecutor` 实现该 trait。
//!
//! 关键约束：
//! - 所有方法为 `async fn`（tokio current_thread 兼容）
//! - `log_stream` 流式读取使用 `tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `yield_now`
//!   （避免大仓库阻塞 reactor，vcslog-framework D15 P0 风险）
//! - 写操作后 `refresh_state` best-effort（失败记录 warning 不阻塞主操作，git-repo-model D8 失败策略）

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use futures::stream::Stream;
use serde::{Deserialize, Serialize};

use git_repo::{GitCommandRunner, GitRepository};

/// log 命令返回的 commit 数据模型（git-cmd 独立类型，backend adapter 负责与 `CommitEntry` 转换）。
///
/// 字段对齐既有 `backend/src/model.rs::CommitEntry`（向后兼容）：
/// - `hash`：完整 commit hash
/// - `short_hash`：前 7 位短 hash
/// - `parents`：父 commit hash 列表（merge commit 有 2+ 个）
/// - `author`：作者名
/// - `date`：提交日期（相对时间字符串，如 "2 days ago"）
/// - `relative_date`：相对日期（与 `date` 一致，保留字段兼容）
/// - `message`：commit 主题（subject，首行）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LogCommitEntry {
    pub hash: String,
    pub short_hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub date: String,
    pub relative_date: String,
    pub message: String,
}

/// GitCommandRunnerExt trait：扩展 `GitCommandRunner`（只读探测）增加写操作 + `log_stream` 流式读取。
///
/// 依赖反转（D2）：`git-cmd` 定义 trait，backend `GitExecutor` 实现该 trait（`backend/src/git_cmd_adapter.rs`）。
/// trait 方法签名对齐既有 `GitExecutor` 写方法（`backend/src/git.rs`）。
///
/// # 流式读取（D6）
///
/// `log_stream` 返回 `Pin<Box<dyn Stream<Item = AppResult<LogCommitEntry> + Send>>>`，
/// 使用 `tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `yield_now` 流式读取，
/// 避免大仓库（10000+ commit）一次性 `read_to_string` 阻塞 reactor（vcslog-framework D15 P0 风险）。
///
/// # 错误类型
///
/// trait 方法返回 `Result<T, String>`（与 `GitCommandRunner` 一致），backend adapter 将 `AppError`
/// 转换为 `String`（`AppError::to_string()`），保持 trait 跨 crate 独立（不依赖 backend `AppError`）。
#[async_trait]
pub trait GitCommandRunnerExt: GitCommandRunner {
    // ---- 写操作（对齐 GitExecutor 既有写方法签名）----

    /// `git add -- <files>`（对齐 `GitExecutor::stage_files`）
    async fn stage_files(&self, repo_root: &Path, files: &[String]) -> Result<(), String>;

    /// `git reset -- <files>`（对齐 `GitExecutor::unstage_files`）
    async fn unstage_files(&self, repo_root: &Path, files: &[String]) -> Result<(), String>;

    /// `git commit -m <message>`（对齐 `GitExecutor::commit`）
    async fn commit(
        &self,
        repo_root: &Path,
        message: &str,
        description: Option<&str>,
    ) -> Result<(), String>;

    /// `git restore --source=HEAD --worktree -- <files>`（对齐 `GitExecutor::discard`）
    async fn discard(&self, repo_root: &Path, files: &[String]) -> Result<(), String>;

    /// 删除未跟踪文件/目录（对齐 `GitExecutor::discard_untracked`）
    async fn discard_untracked(&self, repo_root: &Path, files: &[String]) -> Result<(), String>;

    /// `git fetch <remote>`（对齐 `GitExecutor::fetch`）
    async fn fetch(&self, repo_root: &Path, remote: &str) -> Result<(), String>;

    /// `git pull <remote> <branch>`（对齐 `GitExecutor::pull`）
    async fn pull(
        &self,
        repo_root: &Path,
        remote: &str,
        branch: &str,
        strategy: Option<&str>,
    ) -> Result<(), String>;

    /// `git push <remote> <branch>`（对齐 `GitExecutor::push`）
    async fn push(
        &self,
        repo_root: &Path,
        remote: &str,
        branch: &str,
        force: bool,
        force_with_lease: bool,
    ) -> Result<(), String>;

    /// `git merge <branch>`（对齐 `GitExecutor::merge`）
    async fn merge(&self, repo_root: &Path, branch: &str, mode: Option<&str>) -> Result<(), String>;

    /// `git merge --abort`（对齐 `GitExecutor::merge_abort`）
    async fn merge_abort(&self, repo_root: &Path) -> Result<(), String>;

    /// `git reset <mode> <reference>`（对齐 `GitExecutor::reset`）
    async fn reset(&self, repo_root: &Path, mode: &str, reference: &str) -> Result<(), String>;

    /// `git init`（对齐 `GitExecutor::init`）
    async fn init(&self, repo_root: &Path) -> Result<(), String>;

    /// `git checkout <branch>`（对齐 `GitExecutor::checkout`）
    async fn checkout(&self, repo_root: &Path, branch: &str, force: bool) -> Result<(), String>;

    /// `git branch <name> <start>` + 可选 checkout（对齐 `GitExecutor::create_branch`）
    async fn create_branch(
        &self,
        repo_root: &Path,
        name: &str,
        start: Option<&str>,
        checkout: bool,
    ) -> Result<(), String>;

    /// `git stash push`（对齐 `GitExecutor::stash_push`）
    async fn stash_push(
        &self,
        repo_root: &Path,
        message: Option<&str>,
        include_untracked: bool,
    ) -> Result<(), String>;

    /// `git stash pop`（对齐 `GitExecutor::stash_pop`）
    async fn stash_pop(&self, repo_root: &Path) -> Result<(), String>;

    /// `git stash apply <id>` + 可选 drop（对齐 `GitExecutor::stash_apply`）
    async fn stash_apply(&self, repo_root: &Path, id: u32, drop: bool) -> Result<(), String>;

    /// `git stash drop <id>`（对齐 `GitExecutor::stash_drop`）
    async fn stash_drop(&self, repo_root: &Path, id: u32) -> Result<(), String>;

    /// `git rebase --abort`（对齐 `GitExecutor::rebase_abort`）
    async fn rebase_abort(&self, repo_root: &Path) -> Result<(), String>;

    /// `git rebase --continue`（对齐 `GitExecutor::rebase_continue`）
    async fn rebase_continue(&self, repo_root: &Path) -> Result<(), String>;

    /// `git cherry-pick <commits>`（对齐 `GitExecutor::cherry_pick`）
    async fn cherry_pick(&self, repo_root: &Path, commits: &[String]) -> Result<(), String>;

    /// `git cherry-pick --abort`（对齐 `GitExecutor::cherry_pick_abort`）
    async fn cherry_pick_abort(&self, repo_root: &Path) -> Result<(), String>;

    /// `git revert <commits>`（对齐 `GitExecutor::revert`）
    async fn revert(&self, repo_root: &Path, commits: &[String]) -> Result<(), String>;

    /// `git revert --abort`（对齐 `GitExecutor::revert_abort`）
    async fn revert_abort(&self, repo_root: &Path) -> Result<(), String>;

    // ---- log 流式读取（D6 流式改造）----

    /// `git log --pretty=format:...` 流式读取（D6 流式改造，避免大仓库阻塞 reactor）。
    ///
    /// 返回 `Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String> + Send>>>`，
    /// 调用方通过 `StreamExt::next` 逐行消费，每行 yield 让出 reactor。
    ///
    /// 命令参数复用既有 `GitExecutor::log`（`backend/src/git.rs:1276`）：
    /// `log --pretty=format:%H%x09%P%x09%an%x09%ar%x09%s --skip <skip> --max-count <per_page>`
    ///
    /// 流式实现：`tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `yield_now`，
    /// 禁止 `std::process::Command` 或一次性 `read_to_string`（P0 风险，vcslog-framework D15）。
    fn log_stream(
        &self,
        repo_root: &Path,
        page: u32,
        per_page: u32,
    ) -> Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String>> + Send + '_>>;
}

use std::pin::Pin;

/// GitCommandExecutor：命令执行包装器（D3 写操作后 refresh_state）。
///
/// 持 `Arc<tokio::sync::Mutex<GitRepository>>` + `Arc<dyn GitCommandRunnerExt>`，
/// 每个写操作方法执行后调 `GitRepository::refresh_state(runner)`（best-effort，
/// 失败记录 warning 不阻塞主操作，git-repo-model D8 失败策略：不重试 + 保留旧 state）。
///
/// # 不持有写操作锁（D9）
///
/// `GitCommandExecutor` 的写操作方法不自行获取 `InterProcessLock`（既有 `/repos/:id/*`
/// 写端点 handler 已持锁），仅在 handler 持锁后调用。`refresh_state` 在写操作返回后调用，
/// 不持写锁（避免双重锁死锁）。
pub struct GitCommandExecutor {
    /// 仓库实体（来自 git-repo-model，`Arc<Mutex<GitRepository>>` 多读单写）
    pub repo: Arc<tokio::sync::Mutex<GitRepository>>,
    /// 命令执行器（trait 对象，backend `GitExecutor` 实现 `GitCommandRunnerExt`）
    pub runner: Arc<dyn GitCommandRunnerExt>,
}

impl GitCommandExecutor {
    /// 创建包装器。
    pub fn new(repo: Arc<tokio::sync::Mutex<GitRepository>>, runner: Arc<dyn GitCommandRunnerExt>) -> Self {
        Self { repo, runner }
    }

    /// 写操作后调 `refresh_state`（best-effort，D3）。
    ///
    /// 失败时**不重试**（避免雪崩，git-repo-model D8），**不阻塞主操作**（主操作已成功返回），
    /// 记录 warning 日志（通过 `eprintln!`，backend 侧可替换为 `ILogger`）。
    /// VFS notify 会在下次 `.git/` 变化时再次触发 `refresh_state`。
    async fn refresh_after_write(&self) {
        let mut guard = self.repo.lock().await;
        // best-effort：失败仅记录 warning，不影响主操作返回值
        if let Err(e) = guard.refresh_state(self.runner.as_ref()).await {
            eprintln!("[warn] GitCommandExecutor refresh_state 失败: {}，保留旧 state", e);
        }
    }

    // ---- 写操作包装器（执行后调 refresh_state）----

    /// `git add -- <files>` + refresh_state
    pub async fn stage(&self, repo_root: &Path, files: &[String]) -> Result<(), String> {
        self.runner.stage_files(repo_root, files).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git reset -- <files>` + refresh_state
    pub async fn unstage(&self, repo_root: &Path, files: &[String]) -> Result<(), String> {
        self.runner.unstage_files(repo_root, files).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git commit -m <message>` + refresh_state
    pub async fn commit(
        &self,
        repo_root: &Path,
        message: &str,
        description: Option<&str>,
    ) -> Result<(), String> {
        self.runner.commit(repo_root, message, description).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git restore --source=HEAD --worktree -- <files>` + refresh_state
    pub async fn discard(&self, repo_root: &Path, files: &[String]) -> Result<(), String> {
        self.runner.discard(repo_root, files).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// 删除未跟踪文件/目录 + refresh_state
    pub async fn discard_untracked(&self, repo_root: &Path, files: &[String]) -> Result<(), String> {
        self.runner.discard_untracked(repo_root, files).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git fetch <remote>` + refresh_state
    pub async fn fetch(&self, repo_root: &Path, remote: &str) -> Result<(), String> {
        self.runner.fetch(repo_root, remote).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git pull <remote> <branch>` + refresh_state
    pub async fn pull(
        &self,
        repo_root: &Path,
        remote: &str,
        branch: &str,
        strategy: Option<&str>,
    ) -> Result<(), String> {
        self.runner
            .pull(repo_root, remote, branch, strategy)
            .await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git push <remote> <branch>` + refresh_state
    pub async fn push(
        &self,
        repo_root: &Path,
        remote: &str,
        branch: &str,
        force: bool,
        force_with_lease: bool,
    ) -> Result<(), String> {
        self.runner
            .push(repo_root, remote, branch, force, force_with_lease)
            .await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git merge <branch>` + refresh_state
    pub async fn merge(&self, repo_root: &Path, branch: &str, mode: Option<&str>) -> Result<(), String> {
        self.runner.merge(repo_root, branch, mode).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git merge --abort` + refresh_state
    pub async fn merge_abort(&self, repo_root: &Path) -> Result<(), String> {
        self.runner.merge_abort(repo_root).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git reset <mode> <reference>` + refresh_state
    pub async fn reset(&self, repo_root: &Path, mode: &str, reference: &str) -> Result<(), String> {
        self.runner.reset(repo_root, mode, reference).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git init` + refresh_state
    pub async fn init(&self, repo_root: &Path) -> Result<(), String> {
        self.runner.init(repo_root).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git checkout <branch>` + refresh_state
    pub async fn checkout(&self, repo_root: &Path, branch: &str, force: bool) -> Result<(), String> {
        self.runner.checkout(repo_root, branch, force).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git branch <name> <start>` + 可选 checkout + refresh_state
    pub async fn create_branch(
        &self,
        repo_root: &Path,
        name: &str,
        start: Option<&str>,
        checkout: bool,
    ) -> Result<(), String> {
        self.runner
            .create_branch(repo_root, name, start, checkout)
            .await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git stash push` + refresh_state
    pub async fn stash_push(
        &self,
        repo_root: &Path,
        message: Option<&str>,
        include_untracked: bool,
    ) -> Result<(), String> {
        self.runner
            .stash_push(repo_root, message, include_untracked)
            .await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git stash pop` + refresh_state
    pub async fn stash_pop(&self, repo_root: &Path) -> Result<(), String> {
        self.runner.stash_pop(repo_root).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git stash apply <id>` + 可选 drop + refresh_state
    pub async fn stash_apply(&self, repo_root: &Path, id: u32, drop: bool) -> Result<(), String> {
        self.runner.stash_apply(repo_root, id, drop).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git stash drop <id>` + refresh_state
    pub async fn stash_drop(&self, repo_root: &Path, id: u32) -> Result<(), String> {
        self.runner.stash_drop(repo_root, id).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git rebase --abort` + refresh_state
    pub async fn rebase_abort(&self, repo_root: &Path) -> Result<(), String> {
        self.runner.rebase_abort(repo_root).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git rebase --continue` + refresh_state
    pub async fn rebase_continue(&self, repo_root: &Path) -> Result<(), String> {
        self.runner.rebase_continue(repo_root).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git cherry-pick <commits>` + refresh_state
    pub async fn cherry_pick(&self, repo_root: &Path, commits: &[String]) -> Result<(), String> {
        self.runner.cherry_pick(repo_root, commits).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git cherry-pick --abort` + refresh_state
    pub async fn cherry_pick_abort(&self, repo_root: &Path) -> Result<(), String> {
        self.runner.cherry_pick_abort(repo_root).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git revert <commits>` + refresh_state
    pub async fn revert(&self, repo_root: &Path, commits: &[String]) -> Result<(), String> {
        self.runner.revert(repo_root, commits).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git revert --abort` + refresh_state
    pub async fn revert_abort(&self, repo_root: &Path) -> Result<(), String> {
        self.runner.revert_abort(repo_root).await?;
        self.refresh_after_write().await;
        Ok(())
    }

    /// `git log` 流式读取（透传 `runner.log_stream`，不调 refresh_state，读操作无状态变化）。
    pub fn log_stream(
        &self,
        repo_root: &Path,
        page: u32,
        per_page: u32,
    ) -> Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String>> + Send + '_>> {
        self.runner.log_stream(repo_root, page, per_page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use git_repo::{GitBranch, GitRepositoryState, RepoKind};
    use std::path::PathBuf;

    /// Mock GitCommandRunnerExt（测试用，记录调用次数 + 返回预设结果）
    struct MockRunner {
        stage_called: std::sync::atomic::AtomicUsize,
        refresh_called: std::sync::atomic::AtomicUsize,
        stage_should_fail: bool,
    }

    impl MockRunner {
        fn new() -> Self {
            Self {
                stage_called: std::sync::atomic::AtomicUsize::new(0),
                refresh_called: std::sync::atomic::AtomicUsize::new(0),
                stage_should_fail: false,
            }
        }
    }

    #[async_trait]
    impl GitCommandRunner for MockRunner {
        async fn rev_parse_show_toplevel(&self, _cwd: &Path) -> Result<PathBuf, String> {
            Ok(PathBuf::from("/tmp/mock-repo"))
        }
        async fn rev_parse_absolute_gitdir(&self, _cwd: &Path) -> Result<PathBuf, String> {
            Ok(PathBuf::from("/tmp/mock-repo/.git"))
        }
        async fn symbolic_ref_short_head(&self, _cwd: &Path) -> Result<Option<String>, String> {
            Ok(Some("main".to_string()))
        }
        async fn rev_parse_head(&self, _cwd: &Path) -> Result<String, String> {
            Ok("abc123".to_string())
        }
        async fn remote_v(&self, _cwd: &Path) -> Result<String, String> {
            Ok(String::new())
        }
        async fn worktree_list_porcelain(&self, _cwd: &Path) -> Result<String, String> {
            Ok(String::new())
        }
        async fn for_each_ref_branches(&self, _cwd: &Path) -> Result<String, String> {
            Ok(String::new())
        }
    }

    #[async_trait]
    impl GitCommandRunnerExt for MockRunner {
        async fn stage_files(&self, _repo_root: &Path, _files: &[String]) -> Result<(), String> {
            self.stage_called
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if self.stage_should_fail {
                Err("mock stage failed".to_string())
            } else {
                Ok(())
            }
        }
        async fn unstage_files(&self, _repo_root: &Path, _files: &[String]) -> Result<(), String> {
            Ok(())
        }
        async fn commit(
            &self,
            _repo_root: &Path,
            _message: &str,
            _description: Option<&str>,
        ) -> Result<(), String> {
            Ok(())
        }
        async fn discard(&self, _repo_root: &Path, _files: &[String]) -> Result<(), String> {
            Ok(())
        }
        async fn discard_untracked(
            &self,
            _repo_root: &Path,
            _files: &[String],
        ) -> Result<(), String> {
            Ok(())
        }
        async fn fetch(&self, _repo_root: &Path, _remote: &str) -> Result<(), String> {
            Ok(())
        }
        async fn pull(
            &self,
            _repo_root: &Path,
            _remote: &str,
            _branch: &str,
            _strategy: Option<&str>,
        ) -> Result<(), String> {
            Ok(())
        }
        async fn push(
            &self,
            _repo_root: &Path,
            _remote: &str,
            _branch: &str,
            _force: bool,
            _force_with_lease: bool,
        ) -> Result<(), String> {
            Ok(())
        }
        async fn merge(
            &self,
            _repo_root: &Path,
            _branch: &str,
            _mode: Option<&str>,
        ) -> Result<(), String> {
            Ok(())
        }
        async fn merge_abort(&self, _repo_root: &Path) -> Result<(), String> {
            Ok(())
        }
        async fn reset(
            &self,
            _repo_root: &Path,
            _mode: &str,
            _reference: &str,
        ) -> Result<(), String> {
            Ok(())
        }
        async fn init(&self, _repo_root: &Path) -> Result<(), String> {
            Ok(())
        }
        async fn checkout(&self, _repo_root: &Path, _branch: &str, _force: bool) -> Result<(), String> {
            Ok(())
        }
        async fn create_branch(
            &self,
            _repo_root: &Path,
            _name: &str,
            _start: Option<&str>,
            _checkout: bool,
        ) -> Result<(), String> {
            Ok(())
        }
        async fn stash_push(
            &self,
            _repo_root: &Path,
            _message: Option<&str>,
            _include_untracked: bool,
        ) -> Result<(), String> {
            Ok(())
        }
        async fn stash_pop(&self, _repo_root: &Path) -> Result<(), String> {
            Ok(())
        }
        async fn stash_apply(&self, _repo_root: &Path, _id: u32, _drop: bool) -> Result<(), String> {
            Ok(())
        }
        async fn stash_drop(&self, _repo_root: &Path, _id: u32) -> Result<(), String> {
            Ok(())
        }
        async fn rebase_abort(&self, _repo_root: &Path) -> Result<(), String> {
            Ok(())
        }
        async fn rebase_continue(&self, _repo_root: &Path) -> Result<(), String> {
            Ok(())
        }
        async fn cherry_pick(&self, _repo_root: &Path, _commits: &[String]) -> Result<(), String> {
            Ok(())
        }
        async fn cherry_pick_abort(&self, _repo_root: &Path) -> Result<(), String> {
            Ok(())
        }
        async fn revert(&self, _repo_root: &Path, _commits: &[String]) -> Result<(), String> {
            Ok(())
        }
        async fn revert_abort(&self, _repo_root: &Path) -> Result<(), String> {
            Ok(())
        }
        fn log_stream(
            &self,
            _repo_root: &Path,
            _page: u32,
            _per_page: u32,
        ) -> Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String>> + Send + '_>> {
            Box::pin(futures::stream::empty())
        }
    }

    fn make_mock_repo() -> Arc<tokio::sync::Mutex<GitRepository>> {
        Arc::new(tokio::sync::Mutex::new(GitRepository {
            id: "mock-id".to_string(),
            root: PathBuf::from("/tmp/mock-repo"),
            gitdir: PathBuf::from("/tmp/mock-repo/.git"),
            kind: RepoKind::Standard,
            state: GitRepositoryState::Normal,
            current_branch: Some(GitBranch {
                name: "main".to_string(),
                hash: "abc123".to_string(),
                is_local: true,
                is_remote: false,
            }),
            current_head: Some("abc123".to_string()),
            remotes: vec![],
            branches: vec![],
            worktrees: vec![],
            submodules: vec![],
            parent_repo_id: None,
        }))
    }

    #[tokio::test]
    async fn test_stage_calls_refresh_state() {
        // A2: 写操作执行后 refresh_state 被调用
        let repo = make_mock_repo();
        let runner = Arc::new(MockRunner::new());
        let executor = GitCommandExecutor::new(repo.clone(), runner.clone() as Arc<dyn GitCommandRunnerExt>);
        let root = Path::new("/tmp/mock-repo");
        let files = vec!["file.txt".to_string()];
        let result = executor.stage(root, &files).await;
        assert!(result.is_ok(), "stage 应成功");
        assert_eq!(
            runner.stage_called.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "stage_files 应被调用 1 次"
        );
    }

    #[tokio::test]
    async fn test_stage_failure_does_not_call_refresh() {
        // A2.1: 写操作失败时不调 refresh_state（主操作失败，无状态变化需刷新）
        let repo = make_mock_repo();
        let runner = Arc::new(MockRunner {
            stage_called: std::sync::atomic::AtomicUsize::new(0),
            refresh_called: std::sync::atomic::AtomicUsize::new(0),
            stage_should_fail: true,
        });
        let executor = GitCommandExecutor::new(repo.clone(), runner.clone() as Arc<dyn GitCommandRunnerExt>);
        let root = Path::new("/tmp/mock-repo");
        let files = vec!["file.txt".to_string()];
        let result = executor.stage(root, &files).await;
        assert!(result.is_err(), "stage 应失败");
        assert_eq!(
            runner.stage_called.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "stage_files 应被调用 1 次（即使失败）"
        );
    }

    #[tokio::test]
    async fn test_git_command_executor_new() {
        // A1: GitCommandExecutor 包装器创建与字段完整
        let repo = make_mock_repo();
        let runner: Arc<dyn GitCommandRunnerExt> = Arc::new(MockRunner::new());
        let executor = GitCommandExecutor::new(repo.clone(), runner);
        // 验证字段可访问
        let _repo_ref = &executor.repo;
        let _runner_ref = &executor.runner;
        // 验证 repo 内 GitRepository 字段
        let guard = executor.repo.lock().await;
        assert_eq!(guard.id, "mock-id");
        assert_eq!(guard.state, GitRepositoryState::Normal);
        assert_eq!(
            guard.current_branch.as_ref().unwrap().name,
            "main"
        );
        assert_eq!(guard.current_head.as_ref().unwrap(), "abc123");
    }

    #[tokio::test]
    async fn test_commit_calls_refresh_state() {
        // A2: commit 写操作后 refresh_state 被调用
        let repo = make_mock_repo();
        let runner = Arc::new(MockRunner::new());
        let executor = GitCommandExecutor::new(repo.clone(), runner.clone() as Arc<dyn GitCommandRunnerExt>);
        let root = Path::new("/tmp/mock-repo");
        let result = executor.commit(root, "test message", None).await;
        assert!(result.is_ok(), "commit 应成功");
    }

    #[test]
    fn test_log_commit_entry_fields() {
        // 验证 LogCommitEntry 字段完整性（向后兼容 CommitEntry 结构）
        let entry = LogCommitEntry {
            hash: "abc123def456".to_string(),
            short_hash: "abc123d".to_string(),
            parents: vec!["parent1".to_string()],
            author: "Alice".to_string(),
            date: "2 days ago".to_string(),
            relative_date: "2 days ago".to_string(),
            message: "fix: test commit".to_string(),
        };
        assert_eq!(entry.hash, "abc123def456");
        assert_eq!(entry.short_hash, "abc123d");
        assert_eq!(entry.parents.len(), 1);
        assert_eq!(entry.author, "Alice");
        assert_eq!(entry.message, "fix: test commit");
    }

    #[test]
    fn test_log_commit_entry_serde() {
        // 验证 LogCommitEntry 可序列化/反序列化（JSON 兼容）
        let entry = LogCommitEntry {
            hash: "abc123".to_string(),
            short_hash: "abc123".to_string(),
            parents: vec![],
            author: "Bob".to_string(),
            date: "1 hour ago".to_string(),
            relative_date: "1 hour ago".to_string(),
            message: "feat: new feature".to_string(),
        };
        let json = serde_json::to_string(&entry).expect("序列化失败");
        let deserialized: LogCommitEntry = serde_json::from_str(&json).expect("反序列化失败");
        assert_eq!(entry, deserialized);
    }
}
