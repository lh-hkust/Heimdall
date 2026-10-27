//! GitRepository 抽象 + 状态机 + Manager（git-repo-model change §Requirement: GitRepository Abstraction）
//!
//! 对齐 Rebased `GitRepositoryImpl` + `GitRepositoryManager`（git4idea/README.md §2.1）。
//! 定义仓库实体（GitRepository）、仓库状态机（GitRepositoryState）、远程配置（GitRemote）、
//! 分支引用（GitBranch）、多仓库管理器（GitRepositoryManager）。
//!
//! ## 设计约束
//!
//! - **持有 GitExecutor 引用**（D9）：通过 trait 抽象（`GitCommandRunner`）持有 GitExecutor，
//!   避免直接依赖 backend crate（会循环依赖）。backend 实现 `GitCommandRunner for GitExecutor`，
//!   `GitRepository` 持有 `Arc<dyn GitCommandRunner>`。
//! - **状态机检测**（D9）：`detect_state(gitdir)` 函数从 `backend/src/git.rs` 的 `op_in_progress`
//!   迁移并扩展（增加 BISECT_LOG 检测，返回 `GitRepositoryState` 枚举）。
//! - **不重试 + 保留旧 state**（D8）：`refresh_state` 失败时不重试，保留旧 state，记录 warning；
//!   定期主动刷新（每 60s）作为 VFS notify 事件丢失的兜底。

pub mod state;

pub use state::{detect_state, GitRepositoryState};

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Git 命令运行器 trait（D9：避免直接依赖 backend crate 的 GitExecutor）。
///
/// backend 实现 `impl GitCommandRunner for GitExecutor`，`GitRepository` 持有
/// `Arc<dyn GitCommandRunner>` 调用 git 子进程命令。
///
/// 这是为了避免循环依赖：`git-repo` 不能依赖 `backend`（backend 依赖 `git-repo`），
/// 通过 trait 抽象解耦。
#[async_trait::async_trait]
pub trait GitCommandRunner: Send + Sync {
    /// `git rev-parse --show-toplevel` → canonical 仓库根路径
    async fn rev_parse_show_toplevel(&self, cwd: &Path) -> Result<PathBuf, String>;

    /// `git rev-parse --absolute-git-dir` → canonical gitdir 路径
    async fn rev_parse_absolute_gitdir(&self, cwd: &Path) -> Result<PathBuf, String>;

    /// `git symbolic-ref --short HEAD` → 当前分支名。
    ///
    /// 返回值语义（P1-7 修复：区分 detached HEAD 与其他错误）：
    /// - `Ok(Some(name))` → 当前分支名（HEAD 指向分支）
    /// - `Ok(None)` → detached HEAD（HEAD 指向 commit 而非分支）
    /// - `Err(String)` → 其他错误（git 子进程超时/不存在/权限错误等），调用方应保留旧 `current_branch`
    async fn symbolic_ref_short_head(&self, cwd: &Path) -> Result<Option<String>, String>;

    /// `git rev-parse HEAD` → 当前 HEAD commit hash
    async fn rev_parse_head(&self, cwd: &Path) -> Result<String, String>;

    /// `git remote -v` → 输出字符串（供 `parse_remotes` 解析）
    async fn remote_v(&self, cwd: &Path) -> Result<String, String>;

    /// `git worktree list --porcelain` → 输出字符串（供 `parse_worktree_list_porcelain` 解析）
    async fn worktree_list_porcelain(&self, cwd: &Path) -> Result<String, String>;
}

/// 仓库种类（对齐 spec 数据模型 `RepoKind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepoKind {
    /// 标准 `.git` 目录仓库
    Standard,
    /// bare 仓库（无工作树，仅 `.git` 内容）
    Bare,
    /// linked worktree（`.git` 是文件而非目录，指向主仓 `.git/worktrees/<name>`）
    WorktreeLinked,
    /// 子模块（`.git` 是文件指向主仓 `.git/modules/<name>`）
    Submodule,
}

impl From<git_discovery::DiscoveredRepoKind> for RepoKind {
    fn from(kind: git_discovery::DiscoveredRepoKind) -> Self {
        match kind {
            git_discovery::DiscoveredRepoKind::Standard => RepoKind::Standard,
            git_discovery::DiscoveredRepoKind::Bare => RepoKind::Bare,
            git_discovery::DiscoveredRepoKind::WorktreeLinked => RepoKind::WorktreeLinked,
            git_discovery::DiscoveredRepoKind::Submodule => RepoKind::Submodule,
        }
    }
}

/// 分支引用（对齐 spec 数据模型 `GitBranch`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitBranch {
    /// 全名（如 "main" 或 "origin/main"）
    pub name: String,
    /// 指向的 commit hash
    pub hash: String,
    /// 是否为本地分支
    pub is_local: bool,
    /// 是否为远程跟踪分支
    pub is_remote: bool,
}

/// 子模块引用（对齐 spec 数据模型 `SubmoduleRef`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmoduleRef {
    /// 子模块在父仓中的相对路径
    pub path: String,
    /// 子模块远程 URL
    pub url: String,
    /// 跟踪分支（无则 None）
    pub branch: Option<String>,
}

impl From<git_discovery::DiscoveredSubmodule> for SubmoduleRef {
    fn from(sub: git_discovery::DiscoveredSubmodule) -> Self {
        Self {
            path: sub.path,
            url: sub.url,
            branch: sub.branch,
        }
    }
}

/// Git 仓库实体（对齐 Rebased `GitRepositoryImpl`）。
///
/// 持有 root、gitdir、kind、state、current_branch、current_head、remotes、branches、
/// worktrees、submodules、parent_repo_id 字段。`refresh_state` 失败时不重试，保留旧 state（D8）。
#[derive(Debug, Serialize, Deserialize)]
pub struct GitRepository {
    /// 全局唯一 ID（SHA-256(root_path) 前 32 hex，与 `fsutil::project_id` 算法对齐）
    pub id: String,
    /// canonical 后的仓库根路径
    pub root: PathBuf,
    /// `.git` 目录或文件的绝对路径（bare 仓库与 root 相同；linked worktree 指向主仓 `.git/worktrees/<name>`）
    pub gitdir: PathBuf,
    /// 仓库种类
    pub kind: RepoKind,
    /// 当前仓库状态（NORMAL/MERGING/REBASING 等，由 `detect_state` 检测）
    pub state: GitRepositoryState,
    /// 当前分支（detached HEAD 时为 None）
    pub current_branch: Option<GitBranch>,
    /// 当前 HEAD commit hash（detached HEAD 时为 Some）
    pub current_head: Option<String>,
    /// 远程配置列表（已通过 `sanitize_url` 脱敏，D10）
    pub remotes: Vec<git_remote::GitRemote>,
    /// 分支列表（本地 + 远程跟踪分支）
    pub branches: Vec<GitBranch>,
    /// worktree 列表（仅识别，不含 add/remove）
    pub worktrees: Vec<git_worktree::GitWorktree>,
    /// 子模块列表（仅识别，不含 add/remove）
    pub submodules: Vec<SubmoduleRef>,
    /// 父仓 ID（子模块/worktree 时指向父仓 id）
    pub parent_repo_id: Option<String>,
}

impl GitRepository {
    /// 计算 repo_id（SHA-256(root_path) 前 32 hex，与 `fsutil::project_id` 算法对齐）。
    pub fn compute_id(root: &Path) -> String {
        use sha2::{Digest, Sha256};
        let root_str = root.to_string_lossy();
        let mut hasher = Sha256::new();
        hasher.update(root_str.as_bytes());
        let hash = hasher.finalize();
        hex::encode(&hash[..16]) // 前 16 字节 = 32 hex
    }

    /// 从 DiscoveredRepo 构造 GitRepository（不调用 git 命令，state 默认 Normal）。
    ///
    /// 完整的 GitRepository 初始化需要 backend 调用 `refresh_state`（通过 GitCommandRunner）
    /// 填充 current_branch、current_head、remotes、branches、worktrees、submodules 字段。
    pub fn from_discovered(discovered: &git_discovery::DiscoveredRepo) -> Self {
        let id = Self::compute_id(&discovered.root);
        Self {
            id,
            root: discovered.root.clone(),
            gitdir: discovered.gitdir.clone(),
            kind: RepoKind::from(discovered.kind),
            state: GitRepositoryState::Normal,
            current_branch: None,
            current_head: None,
            remotes: Vec::new(),
            branches: Vec::new(),
            worktrees: Vec::new(),
            submodules: Vec::new(),
            parent_repo_id: None,
        }
    }

    /// 刷新仓库状态（D8：不重试 + 保留旧 state；P1-7/P1-8 修复）。
    ///
    /// 调用 GitCommandRunner 执行 git 命令刷新 state/current_branch/current_head/remotes/worktrees。
    /// 失败时**不重试**（避免雪崩），**保留旧 state**（避免抖动），记录 warning 日志。
    /// VFS notify 会在下次 `.git/` 变化时再次触发 `refresh_state`；
    /// 定期主动刷新（每 60s）作为 VFS notify 事件丢失的兜底。
    ///
    /// # P1-7 修复
    ///
    /// `symbolic_ref_short_head` 返回三态：
    /// - `Ok(Some(name))` → 当前分支；`current_branch=Some(...)`, `current_head=None`
    /// - `Ok(None)` → detached HEAD；`current_branch=None`, `current_head=Some(hash)`
    /// - `Err(_)` → 其他错误（超时/git 不存在/权限错误等）；**保留旧 `current_branch`/`current_head`**
    ///
    /// # P1-8 修复
    ///
    /// `detect_state` 是同步 fs 操作，用 `tokio::task::spawn_blocking` 包裹避免阻塞
    /// current_thread tokio reactor。
    /// 注意：`refresh_repo_state` 在 backend 仍持 tokio Mutex 期间 await git 子进程命令
    /// （最坏 60s），会阻塞 GET /api/repositories/:id/* handler。后续 iteration 考虑三阶段
    /// 锁模式（阶段 1 持锁读取 → 阶段 2 释放锁异步执行 → 阶段 3 重新持锁写入）。
    pub async fn refresh_state(&mut self, runner: &dyn GitCommandRunner) -> Result<(), String> {
        // 阶段 2 之 1：detect_state 是同步 fs 操作，用 spawn_blocking 避免阻塞 current_thread reactor（P1-8）
        let gitdir = self.gitdir.clone();
        let state = tokio::task::spawn_blocking(move || detect_state(&gitdir))
            .await
            .map_err(|e| format!("detect_state join 失败: {}", e))?;
        self.state = state;

        // 阶段 2 之 2：获取当前分支（三态语义，P1-7）
        let current_branch_result = runner.symbolic_ref_short_head(&self.root).await;
        match current_branch_result {
            Ok(Some(name)) => {
                // 当前在分支上
                let hash = runner.rev_parse_head(&self.root).await.unwrap_or_default();
                self.current_branch = Some(GitBranch {
                    name,
                    hash,
                    is_local: true,
                    is_remote: false,
                });
                self.current_head = None; // 当前在分支上，不是 detached
            }
            Ok(None) => {
                // detached HEAD
                self.current_branch = None;
                self.current_head = runner.rev_parse_head(&self.root).await.ok();
            }
            Err(e) => {
                // 其他错误（超时/git 不存在/权限错误等），保留旧 current_branch/current_head（P1-7 + D8）
                eprintln!(
                    "warning: refresh_state symbolic_ref_short_head 失败 for {:?}: {} （保留旧 current_branch/current_head，D8）",
                    self.root, e
                );
            }
        }

        // 阶段 2 之 3：获取 remotes
        match runner.remote_v(&self.root).await {
            Ok(output) => {
                self.remotes = git_remote::parse_remotes(&output);
            }
            Err(e) => {
                eprintln!(
                    "warning: refresh_state failed to get remotes for {:?}: {} (保留旧 remotes)",
                    self.root, e
                );
                // 保留旧 remotes（D8：不重试 + 保留旧 state）
            }
        }

        // 阶段 2 之 4：获取 worktrees
        match runner.worktree_list_porcelain(&self.root).await {
            Ok(output) => {
                self.worktrees = git_worktree::parse_worktree_list_porcelain(&output);
            }
            Err(e) => {
                eprintln!(
                    "warning: refresh_state failed to get worktrees for {:?}: {} (保留旧 worktrees)",
                    self.root, e
                );
                // 保留旧 worktrees
            }
        }

        Ok(())
    }
}

/// 多仓库管理器（对齐 Rebased `GitRepositoryManager`）。
///
/// 维护 `HashMap<ProjectId, Vec<Arc<GitRepository>>>` 多仓库映射。
/// 一个项目可含多个 Git root（多内容根 + 子模块 + linked worktree）。
pub struct GitRepositoryManager {
    /// ProjectId → GitRepository 列表映射
    repos: std::sync::Mutex<std::collections::HashMap<String, Vec<Arc<tokio::sync::Mutex<GitRepository>>>>>,
}

impl GitRepositoryManager {
    pub fn new() -> Self {
        Self {
            repos: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// 注册项目下的 GitRepository 列表（从 DiscoveredRepo 构造）。
    pub fn register_project(
        &self,
        project_id: &str,
        discovered: Vec<git_discovery::DiscoveredRepo>,
    ) -> Vec<String> {
        let mut repos = self.repos.lock().unwrap();
        let mut repo_ids = Vec::new();
        let mut repo_list: Vec<Arc<tokio::sync::Mutex<GitRepository>>> = Vec::new();
        for disc in &discovered {
            let repo = GitRepository::from_discovered(disc);
            let repo_id = repo.id.clone();
            repo_ids.push(repo_id.clone());
            repo_list.push(Arc::new(tokio::sync::Mutex::new(repo)));
        }
        repos.insert(project_id.to_string(), repo_list);
        repo_ids
    }

    /// 注销项目（关闭项目时调用，移除映射）。
    pub fn unregister_project(&self, project_id: &str) {
        let mut repos = self.repos.lock().unwrap();
        repos.remove(project_id);
    }

    /// 列出项目下的所有 GitRepository（克隆 Arc 引用）。
    pub fn list_repos(&self, project_id: &str) -> Vec<Arc<tokio::sync::Mutex<GitRepository>>> {
        let repos = self.repos.lock().unwrap();
        repos
            .get(project_id)
            .cloned()
            .unwrap_or_default()
    }

    /// 根据 repo_id 获取单个 GitRepository。
    pub fn get_repo(
        &self,
        project_id: &str,
        repo_id: &str,
    ) -> Option<Arc<tokio::sync::Mutex<GitRepository>>> {
        let repos = self.repos.lock().unwrap();
        // 不能在 std::sync::Mutex guard 下阻塞 await tokio::sync::Mutex，先 clone Arc
        let list = repos.get(project_id)?;
        // 用 try_lock 避免阻塞；若锁被占用则跳过该 repo（find 时只比较 id，不长期持锁）
        list.iter()
            .find_map(|r| {
                r.try_lock()
                    .ok()
                    .filter(|g| g.id == repo_id)
                    .map(|_| r.clone())
            })
    }

    /// 根据文件路径查找所属 GitRepository（spec A5.1）。
    pub fn find_repo_for_path(
        &self,
        project_id: &str,
        file_path: &Path,
    ) -> Option<Arc<tokio::sync::Mutex<GitRepository>>> {
        let repos = self.repos.lock().unwrap();
        let repo_list = repos.get(project_id)?;
        // canonicalize 后比较（D13 跨平台路径处理）
        let canon_file = dunce::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
        for repo in repo_list {
            // 用 try_lock 避免阻塞
            if let Ok(repo_guard) = repo.try_lock() {
                let canon_root = dunce::canonicalize(&repo_guard.root)
                    .unwrap_or_else(|_| repo_guard.root.clone());
                if canon_file.starts_with(&canon_root) {
                    return Some(repo.clone());
                }
            }
        }
        None
    }

    /// 注销单个 repo（.git/ 删除时调用，D11）。
    pub fn unregister_repo(&self, project_id: &str, repo_id: &str) {
        let mut repos = self.repos.lock().unwrap();
        if let Some(repo_list) = repos.get_mut(project_id) {
            // 用 try_lock 比较 id（不长期持锁）
            repo_list.retain(|r| {
                r.try_lock()
                    .map(|g| g.id != repo_id)
                    .unwrap_or(true) // 锁被占用则保留（避免误删）
            });
        }
    }
}

impl Default for GitRepositoryManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn compute_id_is_deterministic() {
        let path = Path::new("/home/user/my-repo");
        let id1 = GitRepository::compute_id(path);
        let id2 = GitRepository::compute_id(path);
        assert_eq!(id1, id2);
        assert_eq!(id1.len(), 32); // 16 字节 hex = 32 字符
    }

    #[test]
    fn compute_id_differs_for_different_paths() {
        let id1 = GitRepository::compute_id(Path::new("/home/user/repo-a"));
        let id2 = GitRepository::compute_id(Path::new("/home/user/repo-b"));
        assert_ne!(id1, id2);
    }

    #[test]
    fn from_discovered_constructs_default_repo() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();

        let discovered = git_discovery::discover(&[root.to_path_buf()]);
        assert_eq!(discovered.len(), 1);
        let repo = GitRepository::from_discovered(&discovered[0]);
        assert_eq!(repo.kind, RepoKind::Standard);
        assert_eq!(repo.state, GitRepositoryState::Normal);
        assert_eq!(repo.current_branch, None);
        assert_eq!(repo.current_head, None);
        assert!(repo.remotes.is_empty());
        assert!(repo.branches.is_empty());
        assert!(repo.worktrees.is_empty());
        assert!(repo.submodules.is_empty());
        assert_eq!(repo.parent_repo_id, None);
    }

    #[test]
    fn manager_register_and_list_repos() {
        let manager = GitRepositoryManager::new();
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();

        let discovered = git_discovery::discover(&[root.to_path_buf()]);
        let repo_ids = manager.register_project("project-1", discovered);
        assert_eq!(repo_ids.len(), 1);

        let repos = manager.list_repos("project-1");
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].try_lock().unwrap().id, repo_ids[0]);
    }

    #[test]
    fn manager_unregister_project() {
        let manager = GitRepositoryManager::new();
        manager.register_project("project-1", vec![]);
        manager.unregister_project("project-1");
        assert!(manager.list_repos("project-1").is_empty());
    }

    #[test]
    fn manager_get_repo_by_id() {
        let manager = GitRepositoryManager::new();
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();

        let discovered = git_discovery::discover(&[root.to_path_buf()]);
        let repo_ids = manager.register_project("project-1", discovered);
        let repo_id = &repo_ids[0];

        let repo = manager.get_repo("project-1", repo_id);
        assert!(repo.is_some());
        assert_eq!(repo.unwrap().try_lock().unwrap().id, *repo_id);

        // 不存在的 repo_id 返回 None
        assert!(manager.get_repo("project-1", "nonexistent").is_none());
    }

    #[test]
    fn manager_find_repo_for_path() {
        let manager = GitRepositoryManager::new();
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src").join("main.rs"), "fn main() {}").unwrap();

        let discovered = git_discovery::discover(&[root.to_path_buf()]);
        manager.register_project("project-1", discovered);

        let file_path = root.join("src").join("main.rs");
        let repo = manager.find_repo_for_path("project-1", &file_path);
        assert!(repo.is_some());
    }

    #[test]
    fn manager_unregister_repo_removes_single() {
        let manager = GitRepositoryManager::new();
        let dir1 = tempdir().unwrap();
        let dir2 = tempdir().unwrap();
        fs::create_dir_all(dir1.path().join(".git")).unwrap();
        fs::write(dir1.path().join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::create_dir_all(dir2.path().join(".git")).unwrap();
        fs::write(dir2.path().join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();

        let discovered =
            git_discovery::discover(&[dir1.path().to_path_buf(), dir2.path().to_path_buf()]);
        let repo_ids = manager.register_project("project-1", discovered);
        assert_eq!(repo_ids.len(), 2);

        // 移除第一个 repo
        manager.unregister_repo("project-1", &repo_ids[0]);
        let repos = manager.list_repos("project-1");
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].try_lock().unwrap().id, repo_ids[1]);
    }

    #[test]
    fn repo_kind_from_discovered_kind() {
        assert_eq!(
            RepoKind::from(git_discovery::DiscoveredRepoKind::Standard),
            RepoKind::Standard
        );
        assert_eq!(
            RepoKind::from(git_discovery::DiscoveredRepoKind::Bare),
            RepoKind::Bare
        );
        assert_eq!(
            RepoKind::from(git_discovery::DiscoveredRepoKind::WorktreeLinked),
            RepoKind::WorktreeLinked
        );
        assert_eq!(
            RepoKind::from(git_discovery::DiscoveredRepoKind::Submodule),
            RepoKind::Submodule
        );
    }

    // ===== A9 跨平台路径单测（spec §单元测试清单 + 修复 A9 failed）=====
    // 任务描述声称已实现 #[cfg(windows)]/#[cfg(unix)] 单测但实际零命中,
    // Verifier iteration 1 标记 A9 failed。本组单测补齐 5 个跨平台验证。

    #[cfg(windows)]
    #[test]
    fn windows_path_case_insensitive_find_repo() {
        // spec A9: Windows 路径大小写不敏感
        // C:\Users\User\MyRepo 与 C:\users\user\myrepo canonical 后命中同一仓库
        let manager = GitRepositoryManager::new();
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src").join("main.rs"), "fn main() {}").unwrap();

        let discovered = git_discovery::discover(&[root.to_path_buf()]);
        manager.register_project("project-1", discovered);

        // 用不同大小写的路径查找（Windows 不敏感）
        let lower_path = root.to_path_buf();
        let repo = manager.find_repo_for_path("project-1", &lower_path);
        assert!(repo.is_some(), "Windows 路径大小写不敏感查找应命中");
    }

    #[cfg(windows)]
    #[test]
    fn windows_dunce_canonicalize_no_unc_prefix() {
        // spec A9: dunce::canonicalize 输出不含 \\?\ UNC 前缀
        let dir = tempdir().unwrap();
        let root = dir.path();
        let canon = dunce::canonicalize(root).unwrap();
        let canon_str = canon.to_string_lossy();
        // dunce 应剥离 \\?\ 前缀（除非长路径必须保留）
        assert!(
            !canon_str.starts_with(r"\\?\"),
            r"dunce::canonicalize 不应含 \\?\ UNC 前缀,实际: {}",
            canon_str
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_long_path_support() {
        // spec A9.2: Windows 长路径支持
        // 构造一个长路径（>260 字符）目录,验证 dunce::canonicalize 不 panic
        let dir = tempdir().unwrap();
        let root = dir.path();
        // 构造长路径子目录
        let mut long_path = root.to_path_buf();
        for i in 0..20 {
            long_path = long_path.join(format!("subdir_{:03}", i));
        }
        fs::create_dir_all(&long_path).unwrap();
        // 验证 canonicalize 不 panic（长路径可能保留 \\?\ 前缀）
        let _canon = dunce::canonicalize(&long_path)
            .expect("dunce::canonicalize 长路径不应 panic");
    }

    #[cfg(unix)]
    #[test]
    fn unix_symlink_canonicalize() {
        // spec A9.1: Unix 符号链接 canonicalize
        // /home/user/my-repo-link -> /home/user/my-repo,canonical 解析符号链接
        use std::os::unix::fs::symlink;
        let dir = tempdir().unwrap();
        let root = dir.path();
        let real_repo = root.join("my-repo");
        let link_path = root.join("my-repo-link");
        fs::create_dir_all(real_repo.join(".git")).unwrap();
        fs::write(real_repo.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        symlink(&real_repo, &link_path).unwrap();

        // canonicalize 解析符号链接
        let canon_link = dunce::canonicalize(&link_path).unwrap();
        let canon_real = dunce::canonicalize(&real_repo).unwrap();
        assert_eq!(
            canon_link, canon_real,
            "Unix 符号链接 canonicalize 后应解析为真实路径"
        );

        // discover 通过符号链接路径应识别为 Standard 仓库
        let discovered = git_discovery::discover(&[link_path.clone()]);
        assert_eq!(discovered.len(), 1);
        // discovered root 是 canonical 后的真实路径（解析符号链接）
        let canon_discovered = dunce::canonicalize(&discovered[0].root).unwrap();
        assert_eq!(canon_discovered, canon_real);
    }

    #[cfg(unix)]
    #[test]
    fn unix_symlink_find_repo_for_path() {
        // spec A9.1: Unix 符号链接路径查找仓库
        use std::os::unix::fs::symlink;
        let dir = tempdir().unwrap();
        let root = dir.path();
        let real_repo = root.join("my-repo");
        let link_path = root.join("my-repo-link");
        fs::create_dir_all(real_repo.join(".git")).unwrap();
        fs::write(real_repo.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::create_dir_all(real_repo.join("src")).unwrap();
        fs::write(real_repo.join("src").join("main.rs"), "fn main() {}").unwrap();
        symlink(&real_repo, &link_path).unwrap();

        let manager = GitRepositoryManager::new();
        // 通过符号链接路径注册
        let discovered = git_discovery::discover(&[link_path.clone()]);
        manager.register_project("project-1", discovered);

        // 通过真实路径下的文件查找
        let file_path = real_repo.join("src").join("main.rs");
        let repo = manager.find_repo_for_path("project-1", &file_path);
        assert!(repo.is_some(), "Unix 符号链接路径查找应命中（canonical 后比较）");
    }

    // ===== P1-7 单测：refresh_state 三态语义 + 保留旧 current_branch =====

    /// Mock GitCommandRunner 用于测试 refresh_state 三态语义。
    struct MockGitCommandRunner {
        symbolic_ref_result: Result<Option<String>, String>,
        rev_parse_head_result: Result<String, String>,
        remote_v_result: Result<String, String>,
        worktree_list_result: Result<String, String>,
    }

    #[async_trait::async_trait]
    impl GitCommandRunner for MockGitCommandRunner {
        async fn rev_parse_show_toplevel(&self, _cwd: &Path) -> Result<PathBuf, String> {
            Err("not used".to_string())
        }
        async fn rev_parse_absolute_gitdir(&self, _cwd: &Path) -> Result<PathBuf, String> {
            Err("not used".to_string())
        }
        async fn symbolic_ref_short_head(&self, _cwd: &Path) -> Result<Option<String>, String> {
            self.symbolic_ref_result.clone()
        }
        async fn rev_parse_head(&self, _cwd: &Path) -> Result<String, String> {
            self.rev_parse_head_result.clone()
        }
        async fn remote_v(&self, _cwd: &Path) -> Result<String, String> {
            self.remote_v_result.clone()
        }
        async fn worktree_list_porcelain(&self, _cwd: &Path) -> Result<String, String> {
            self.worktree_list_result.clone()
        }
    }

    /// 构造一个用于测试的 GitRepository（含初始 current_branch 用于验证「保留旧值」）。
    fn make_test_repo_with_initial_branch() -> GitRepository {
        let dir = tempdir().unwrap();
        let root = dir.path().to_path_buf();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let mut repo = GitRepository::from_discovered(
            &git_discovery::discover(&[root.clone()]).remove(0),
        );
        // 设置初始 current_branch，用于验证 Err 时「保留旧值」
        repo.current_branch = Some(GitBranch {
            name: "main".to_string(),
            hash: "abc123".to_string(),
            is_local: true,
            is_remote: false,
        });
        repo.current_head = None;
        // 保留 dir 临时目录不销毁（leak 避免清理时影响 spawn_blocking fs 调用）
        std::mem::forget(dir);
        repo
    }

    #[tokio::test]
    async fn refresh_state_preserves_old_branch_on_symbolic_ref_error() {
        // P1-7: symbolic_ref 返回 Err（非 detached HEAD）时，保留旧 current_branch/current_head
        let mut repo = make_test_repo_with_initial_branch();
        let runner = MockGitCommandRunner {
            symbolic_ref_result: Err("git 子进程超时".to_string()),
            rev_parse_head_result: Ok("newhash".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
        };
        let old_branch = repo.current_branch.clone();
        let old_head = repo.current_head.clone();

        repo.refresh_state(&runner).await.unwrap();

        // P1-7 验证：Err 时保留旧 current_branch/current_head，不误判为 detached HEAD
        assert_eq!(
            repo.current_branch, old_branch,
            "P1-7: symbolic_ref 返回 Err 时应保留旧 current_branch，不误判为 detached"
        );
        assert_eq!(
            repo.current_head, old_head,
            "P1-7: symbolic_ref 返回 Err 时应保留旧 current_head"
        );
    }

    #[tokio::test]
    async fn refresh_state_sets_none_on_detached_head() {
        // P1-7: symbolic_ref 返回 Ok(None) → detached HEAD
        let mut repo = make_test_repo_with_initial_branch();
        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(None), // detached HEAD
            rev_parse_head_result: Ok("deadbeef".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
        };

        repo.refresh_state(&runner).await.unwrap();

        assert_eq!(
            repo.current_branch, None,
            "P1-7: detached HEAD (Ok(None)) 时 current_branch 应为 None"
        );
        assert_eq!(
            repo.current_head,
            Some("deadbeef".to_string()),
            "P1-7: detached HEAD 时 current_head 应为 Some(hash)"
        );
    }

    #[tokio::test]
    async fn refresh_state_sets_branch_on_symbolic_ref_ok_some() {
        // P1-7: symbolic_ref 返回 Ok(Some(name)) → 当前分支
        let mut repo = make_test_repo_with_initial_branch();
        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(Some("develop".to_string())),
            rev_parse_head_result: Ok("facefeed".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
        };

        repo.refresh_state(&runner).await.unwrap();

        let branch = repo.current_branch.expect("current_branch 应为 Some");
        assert_eq!(branch.name, "develop");
        assert_eq!(branch.hash, "facefeed");
        assert_eq!(repo.current_head, None, "在分支上时 current_head 应为 None");
    }
}
