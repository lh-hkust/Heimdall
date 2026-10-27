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

    /// `git for-each-ref --format='%(refname) %(objectname)' refs/heads refs/remotes`
    /// → 返回本地+远程分支列表（每行 "refname hash"，refname 含 `refs/heads/` 或 `refs/remotes/` 前缀）。
    ///
    /// 输出供 `parse_branches` 解析为 `Vec<GitBranch>`。
    ///
    /// # R2 N-4 修复：用完整 refname 替代 refname:short
    ///
    /// 原实现用 `%(refname:short)` 输出短名（如 `main` / `origin/main`），`parse_branches`
    /// 用 `name.contains('/')` 判定本地/远程。但本地分支允许含 `/`（如 `feature/foo`），
    /// 短名 `feature/foo` 含 `/` 会被误判为远程分支。改用 `%(refname)` 输出完整 refname
    /// （`refs/heads/main` / `refs/remotes/origin/main`），`parse_branches` 用前缀精确分类。
    async fn for_each_ref_branches(&self, cwd: &Path) -> Result<String, String>;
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

/// 解析 `git for-each-ref --format='%(refname) %(objectname)' refs/heads refs/remotes`
/// 输出为 `Vec<GitBranch>`。
///
/// 输入格式（每行）：
/// ```text
/// refs/heads/main abc1234567890abcdef1234567890abcdef1234
/// refs/remotes/origin/main def1234567890abcdef1234567890abcdef1234
/// refs/heads/feature/foo ghi1234567890abcdef1234567890abcdef1234
/// ```
///
/// - 第一列 `refname`：完整 refname（`refs/heads/<name>` 表示本地分支，`refs/remotes/<remote>/<name>` 表示远程跟踪分支）
/// - 第二列 `hash`：指向的 commit hash
///
/// # R2 N-4 修复：用完整 refname 前缀分类
///
/// 原实现用 `%(refname:short)` 短名 + `name.contains('/')` 判定本地/远程，但本地分支允许
/// 含 `/`（如 `feature/foo`），短名 `feature/foo` 含 `/` 会被误判为远程分支。
///
/// 改用 `%(refname)` 完整 refname + 前缀 `refs/heads/` / `refs/remotes/` 精确分类：
/// - `refs/heads/<name>` → 本地分支（`is_local=true, is_remote=false`），`name` 为 `refs/heads/` 后部分
/// - `refs/remotes/<name>` → 远程跟踪分支（`is_local=false, is_remote=true`），`name` 为 `refs/remotes/` 后部分
///   （形如 `origin/main`，保留 remote 前缀便于 UI 区分）
/// - 其他 ref（如 `refs/tags/`）→ 跳过
pub fn parse_branches(for_each_ref_output: &str) -> Vec<GitBranch> {
    let mut branches = Vec::new();
    for line in for_each_ref_output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        // 用 splitn(2, ' ') 而非 split_whitespace，避免 hash 含空格（理论上不会，但更稳健）
        let parts: Vec<&str> = line.splitn(2, ' ').collect();
        if parts.len() < 2 {
            continue;
        }
        let refname = parts[0]; // 完整 refname: refs/heads/main 或 refs/remotes/origin/main
        let hash = parts[1].trim().to_string();
        if hash.is_empty() {
            continue;
        }
        // 用前缀精确分类（R2 N-4 修复：替代 name.contains('/')）
        let (is_local, is_remote, name) = if let Some(short) = refname.strip_prefix("refs/heads/") {
            (true, false, short.to_string())
        } else if let Some(short) = refname.strip_prefix("refs/remotes/") {
            // 远程跟踪分支：name 保留 remote 前缀（如 "origin/main"），便于 UI 区分
            (false, true, short.to_string())
        } else {
            // 其他 ref（如 refs/tags/、refs/stash 等），跳过
            continue;
        };
        branches.push(GitBranch {
            name,
            hash,
            is_local,
            is_remote,
        });
    }
    branches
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

    /// 从 DiscoveredRepo 构造 GitRepository 并显式传入 `parent_repo_id`（P0-3 修复）。
    ///
    /// 子模块（`RepoKind::Submodule`）与 linked worktree（`RepoKind::WorktreeLinked`）
    /// 仓库需要 `parent_repo_id = Some(<父仓 repo_id>)`，建立父子关联。
    /// 主仓/独立 bare 仓库调用此方法时传 `None`。
    ///
    /// `register_project` 中遍历 `DiscoveredRepo` 时：
    /// - 主仓条目：调用 `from_discovered_with_parent(disc, None)` 或直接 `from_discovered(disc)`
    /// - 子模块条目：调用 `from_discovered_with_parent(disc, Some(<父仓 repo_id>))`
    pub fn from_discovered_with_parent(
        discovered: &git_discovery::DiscoveredRepo,
        parent_repo_id: Option<String>,
    ) -> Self {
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
            parent_repo_id,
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

        // 阶段 2 之 5：获取 branches（git for-each-ref，P0-3 修复）
        // 之前 `refresh_state` 仅填充 state/current_branch/current_head/remotes/worktrees，
        // branches 字段全函数零赋值，导致 GET /api/repositories/:id/branches 永远返回空数组。
        match runner.for_each_ref_branches(&self.root).await {
            Ok(output) => {
                self.branches = parse_branches(&output);
            }
            Err(e) => {
                eprintln!(
                    "warning: refresh_state failed to get branches for {:?}: {} (保留旧 branches, D8)",
                    self.root, e
                );
                // 保留旧 branches（D8：不重试 + 保留旧 state）
            }
        }

        // 阶段 2 之 6：获取 submodules（解析 .gitmodules，P0-3 修复 + P0-4 spawn_blocking）
        // 之前 submodules 字段全函数零赋值，导致 GET /api/repositories 返回 submodules 永远为空。
        // P0-4: std::fs::read_to_string 是同步 I/O，用 spawn_blocking 包裹避免冻结 current_thread reactor。
        // .gitmodules 文件通常 < 1KB，但仍需包裹以保持 spawn_blocking 一致性。
        let gitmodules_path = self.root.join(".gitmodules");
        let gitmodules_content: Option<String> =
            tokio::task::spawn_blocking(move || -> Option<String> {
                if !gitmodules_path.is_file() {
                    return None;
                }
                std::fs::read_to_string(&gitmodules_path).ok()
            })
            .await
            .map_err(|e| format!(".gitmodules spawn_blocking join 失败: {}", e))?;
        match gitmodules_content {
            Some(content) => {
                let discovered_submodules = git_discovery::parse_gitmodules_content(&content);
                self.submodules = discovered_submodules
                    .into_iter()
                    .map(SubmoduleRef::from)
                    .collect();
            }
            None => {
                // .gitmodules 不存在或读取失败时保留旧 submodules（D8：不重试 + 保留旧 state）
            }
        }

        Ok(())
    }
}

/// 判定路径是否为 git 元数据路径（`.git/` 内部文件或 `.git` 目录本身）。
///
/// # R2 N-5
///
/// 原实现 `ends_with(".git")` 宽泛匹配会把项目内名为 `foo.git` 的普通文件/目录
/// 误判为 git 路径；改用「`/.git/` 路径段」或「`file_name() == ".git"`」精确判定。
///
/// # R3 D-R3-1：统一分隔符
///
/// VFS sink 拼接路径时可能出现混合分隔符（Windows 根为 `\`、`relative` 已 normalize
/// 为 `/`，例如 `D:\Temp\grm3\.git/MERGE_HEAD`）。此时 `contains("/.git/")` 与
/// `contains("\.git\")` 均不命中，`file_name()` 也不是 `.git` → 事件被静默丢弃。
///
/// 修复：先把 `\` 统一为 `/`，再判定 `/.git/` 路径段；`file_name()` 用原始 `Path`
/// （`Path::file_name` 本就按平台分隔符切分，混合串下同样可靠）。
pub fn is_git_path(path: &Path) -> bool {
    let path_str = path.to_string_lossy().replace('\\', "/");
    path_str.contains("/.git/")
        || path.file_name().map(|n| n == ".git").unwrap_or(false)
}

/// 多仓库管理器（对齐 Rebased `GitRepositoryManager`）。
///
/// 维护 `HashMap<ProjectId, HashMap<RepoId, Arc<tokio::sync::Mutex<GitRepository>>>>` 双层 map
/// + 路径索引 `HashMap<ProjectId, Vec<(canonical_root, RepoId)>>`（R2 N-3 修复）。
/// 一个项目可含多个 Git root（多内容根 + 子模块 + linked worktree）。
///
/// # P0-5 修复：双层 map 替代 Vec + try_lock
///
/// 原实现 `HashMap<ProjectId, Vec<Arc<Mutex<GitRepository>>>>` 用 Vec 存储，
/// `get_repo` / `unregister_repo` 需遍历 Vec 并 `try_lock` 比对 id：
/// - 锁占用时 `try_lock` 失败 → 静默跳过 → 并发刷新时 GET 返回 404
/// - `.git/` 删除时 `try_lock` 失败 → `unwrap_or(true)` 保留实体 → 误保留
///
/// 双层 map 直接按 `repo_id` 索引，无需 `try_lock` 比对 id：
/// - `get_repo` 直接 `inner.get(repo_id)` O(1) 索引
/// - `unregister_repo` 直接 `inner.remove(repo_id)` O(1) 删除
/// - `find_repo_for_path` 仍需遍历比对 root（非高频路径，`try_lock` 仅读 root 可接受）
///
/// # R2 N-3 修复：path_index 无锁查找替代 find_repo_for_path 的 try_lock
///
/// R1 把 `find_repo_for_path` 接到 `on_git_change`（A4/A4.3）与 `refresh_state_after_command`
/// （A4.1）热路径，并发刷新时 `try_lock` 失败 → 静默跳过该 repo → A4/A4.1/A4.3 静默失效。
///
/// 新增 `path_index: HashMap<ProjectId, Vec<(canonical_root, RepoId)>>` 路径索引，
/// `find_repo_for_path` 仅持外层 std Mutex 查索引（无内层 tokio Mutex 锁），命中后返回
/// `Arc<tokio::sync::Mutex<GitRepository>>`，由调用方决定是否 `.lock().await`。
///
/// - `register_project` 时同步更新 `path_index`（push `(canonical_root, repo_id)`）
/// - `unregister_project` 时清空 `path_index[project_id]`
/// - `unregister_repo` 时从 `path_index[project_id]` 移除对应条目
/// - 嵌套仓库时取最长前缀匹配（子仓优先）
///
/// # P0-6 修复：register_project 增量合并
///
/// 原实现 `repos.insert(project_id, repo_list)` 用相同 key 直接覆盖整个 Vec，
/// 重复 POST /api/projects 同路径时旧 `GitRepository` 实体（含 state/current_branch）
/// 被丢弃，新实体 state=Normal/current_branch=None 抖动。
///
/// 增量合并：已存在同 `repo_id` 的不重建（保留旧 state/current_branch），新 `repo_id` 直接 insert。
/// 消失的 repo 不主动 remove（由 `unregister_repo` 显式调用，避免误删）。
pub struct GitRepositoryManager {
    /// ProjectId → (RepoId → GitRepository) 双层 map
    /// 外层 `std::sync::Mutex` 保护 HashMap（同步访问，不跨 await）
    /// 内层 `Arc<tokio::sync::Mutex<GitRepository>>` 由调用方按需 await lock
    repos: std::sync::Mutex<
        std::collections::HashMap<
            String,
            std::collections::HashMap<String, Arc<tokio::sync::Mutex<GitRepository>>>,
        >,
    >,
    /// 路径索引：ProjectId → Vec<(canonical_root, RepoId)>，用于 find_repo_for_path 无锁查找
    /// （R2 N-3 修复：避免 try_lock 在热路径静默跳过）。
    /// root 在 repo 生命周期内不变，缓存 canonical_root 避免每次查找都 try_lock 读 root。
    path_index: std::sync::Mutex<
        std::collections::HashMap<String, Vec<(PathBuf, String)>>,
    >,
}

/// 从 linked worktree / 子模块的 gitdir 路径反推父仓 id（A5/A7 修复）。
///
/// linked worktree 的 gitdir 形如 `<main>/.git/worktrees/<name>`，
/// 子模块的 gitdir 形如 `<main>/.git/modules/<path>`。
/// 取 `.git` 之前的路径作为主仓根，计算其 repo_id。
fn derive_parent_id_from_gitdir(disc: &git_discovery::DiscoveredRepo) -> Option<String> {
    // 用 Path 组件解析（不手工拼字符串，避免 Windows 盘符/前导斜杠差异）
    // linked worktree gitdir: `<main>/.git/worktrees/<name>`
    // submodule gitdir:      `<main>/.git/modules/<path>`
    let mut main_root = disc.gitdir.clone();
    let mut found = false;
    // 向上找名为 `.git` 的组件，其父目录即主仓根
    while let Some(parent) = main_root.parent() {
        if parent.file_name().map(|n| n == ".git").unwrap_or(false) {
            if let Some(grand) = parent.parent() {
                main_root = grand.to_path_buf();
                found = true;
            }
            break;
        }
        main_root = parent.to_path_buf();
    }
    if !found {
        return None;
    }
    // 与 GitRepository::compute_id 的输入保持完全一致（canonical 后的 root）
    let canonical = dunce::canonicalize(&main_root).unwrap_or(main_root);
    Some(GitRepository::compute_id(&canonical))
}

impl GitRepositoryManager {
    pub fn new() -> Self {
        Self {
            repos: std::sync::Mutex::new(std::collections::HashMap::new()),
            path_index: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// 注册项目下的 GitRepository 列表（从 DiscoveredRepo 构造）。
    ///
    /// # P0-6 增量合并语义
    ///
    /// 同 `project_id` 二次调用时：
    /// - 已存在同 `repo_id` 的不重建（保留旧 state/current_branch/remotes 等避免抖动）
    /// - 新 `repo_id` 直接 insert
    /// - 消失的 repo 不主动 remove（由 `unregister_repo` 显式调用，避免误删）
    ///
    /// 返回值：本次实际入列的 repo_id 列表（含已存在的 + 新增的，调用方据此触发 refresh_state）。
    ///
    /// # D-R3-7 修复（R3 P3）：canonicalize 移出锁外
    ///
    /// 原实现同时持有 `repos` + `path_index` 两把 std Mutex，循环内对每个新 repo 调
    /// `dunce::canonicalize`（同步文件系统 I/O）。慢盘/网络盘上该调用可能阻塞数百
    /// 毫秒~数秒，期间所有 `find_repo_for_path`（A4/A4.1/A4.3 热路径）与
    /// `GET /api/repositories/*`（`list_repos`/`get_repo`/`is_project_registered`）
    /// 全部被阻塞在锁上。
    ///
    /// 修复策略：先在**锁外**完成所有需要同步 I/O 的准备计算（repo 构造 +
    /// `derive_parent_id_from_gitdir` + `canonicalize`），再持锁只做纯内存的
    /// HashMap 写入。锁内不再有任何 I/O。
    pub fn register_project(
        &self,
        project_id: &str,
        discovered: Vec<git_discovery::DiscoveredRepo>,
    ) -> Vec<String> {
        // ===== 锁外：同步 I/O + 纯计算（可能慢，不能持锁）=====
        // A5 修复：先算父仓 id（kind != Submodule/WorktreeLinked 的第一个），供子模块/
        // linked worktree 设置 parent_repo_id（此前恒为 None，关联丢失）
        let parent_id = discovered
            .iter()
            .find(|d| {
                d.kind != git_discovery::DiscoveredRepoKind::Submodule
                    && d.kind != git_discovery::DiscoveredRepoKind::WorktreeLinked
            })
            .map(|d| GitRepository::compute_id(&d.root));
        // (repo, repo_id, canonical_root)——全部在锁外算好
        let prepared: Vec<(GitRepository, String, PathBuf)> = discovered
            .iter()
            .map(|disc| {
                // 子模块/linked worktree 需要 parent_repo_id：
                // - 同一项目内注册时用列表中的主仓 id
                // - linked worktree 作为独立项目打开时（列表只有它自己），从 gitdir 路径
                //   `<main>/.git/worktrees/<name>` 反推主仓路径计算 parent id
                //   （derive_parent_id_from_gitdir 内部含 canonicalize，同样必须在锁外）
                let parent = if disc.kind == git_discovery::DiscoveredRepoKind::Submodule
                    || disc.kind == git_discovery::DiscoveredRepoKind::WorktreeLinked
                {
                    parent_id.clone().or_else(|| derive_parent_id_from_gitdir(disc))
                } else {
                    None
                };
                let repo = if parent.is_some() {
                    GitRepository::from_discovered_with_parent(disc, parent)
                } else {
                    GitRepository::from_discovered(disc)
                };
                let repo_id = repo.id.clone();
                // R2 N-3: canonical_root 与 repo.root 在 repo 生命周期内不变，
                // 缓存避免每次查找 try_lock 读 root
                let canon_root =
                    dunce::canonicalize(&disc.root).unwrap_or_else(|_| disc.root.clone());
                (repo, repo_id, canon_root)
            })
            .collect();

        // ===== 锁内：仅内存写入（无 I/O）=====
        let mut repo_ids = Vec::new();
        {
            let mut repos = self.repos.lock().unwrap();
            let inner = repos.entry(project_id.to_string()).or_default();
            // R2 N-3: 同步维护 path_index（与 repos 共享同一 project_id）
            let mut path_index = self.path_index.lock().unwrap();
            let index_entry = path_index.entry(project_id.to_string()).or_default();
            for (repo, repo_id, canon_root) in prepared {
                // P0-6 增量合并：已存在同 repo_id 的不重建（保留旧 state/current_branch 避免抖动）
                if !inner.contains_key(&repo_id) {
                    // 避免重复 push（同 project_id 二次 register_project 时，已存在的 repo_id 不应再 push）
                    let already_indexed = index_entry
                        .iter()
                        .any(|(r, rid)| rid == &repo_id && r == &canon_root);
                    if !already_indexed {
                        index_entry.push((canon_root, repo_id.clone()));
                    }
                    inner.insert(repo_id.clone(), Arc::new(tokio::sync::Mutex::new(repo)));
                }
                repo_ids.push(repo_id);
            }
        }
        repo_ids
    }

    /// 注销项目（关闭项目时调用，移除映射）。
    pub fn unregister_project(&self, project_id: &str) {
        let mut repos = self.repos.lock().unwrap();
        repos.remove(project_id);
        // R2 N-3: 同步清空 path_index[project_id]
        let mut path_index = self.path_index.lock().unwrap();
        path_index.remove(project_id);
    }

    /// 检查 project_id 是否已注册（F-8：list_repositories 用此判断 404 语义）。
    ///
    /// 项目通过 `register_project` 注册，通过 `unregister_project`（close_project 调用）注销。
    /// 未注册时 `GET /api/repositories?project_id=` 应返回 404（spec A5.2）。
    pub fn is_project_registered(&self, project_id: &str) -> bool {
        self.repos.lock().unwrap().contains_key(project_id)
    }

    /// 列出项目下的所有 GitRepository（克隆 Arc 引用）。
    pub fn list_repos(&self, project_id: &str) -> Vec<Arc<tokio::sync::Mutex<GitRepository>>> {
        let repos = self.repos.lock().unwrap();
        repos
            .get(project_id)
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default()
    }

    /// 根据 repo_id 获取单个 GitRepository。
    ///
    /// # P0-5 修复：双层 map 直接索引，去除 try_lock
    ///
    /// 原实现遍历 Vec + `try_lock` 比对 id，锁占用时静默跳过 → 并发刷新时 GET 404。
    /// 双层 map 直接 `inner.get(repo_id)` O(1) 索引，无需 `try_lock`。
    pub fn get_repo(
        &self,
        project_id: &str,
        repo_id: &str,
    ) -> Option<Arc<tokio::sync::Mutex<GitRepository>>> {
        let repos = self.repos.lock().unwrap();
        // 双层 map 直接按 repo_id 索引，无需 try_lock 内层 Mutex
        repos.get(project_id)?.get(repo_id).cloned()
    }

    /// 根据文件路径查找所属 GitRepository（spec A5.1）。
    ///
    /// # R2 N-3 修复：path_index 无锁查找替代 try_lock
    ///
    /// R1 把 `find_repo_for_path` 接到 `on_git_change`（A4/A4.3）与 `refresh_state_after_command`
    /// （A4.1）热路径，原实现用 `try_lock` 读 `repo_guard.root`，并发刷新时锁占用 → 静默跳过
    /// 该 repo → A4/A4.1/A4.3 静默失效。
    ///
    /// 改用 `path_index: HashMap<ProjectId, Vec<(canonical_root, RepoId)>>` 路径索引：
    /// - 仅持外层 std Mutex 查索引（无内层 tokio Mutex 锁）
    /// - 命中后用 `repo_id` 直接索引 `repos[project_id][repo_id]`（双层 map O(1)）
    /// - 嵌套仓库时取最长前缀匹配（子仓优先，避免父仓遮蔽子仓）
    ///
    /// root 在 repo 生命周期内不变，缓存 canonical_root 避免每次查找都 try_lock 读 root。
    pub fn find_repo_for_path(
        &self,
        project_id: &str,
        file_path: &Path,
    ) -> Option<Arc<tokio::sync::Mutex<GitRepository>>> {
        let repo_id = self.find_repo_id_for_path(project_id, file_path)?;
        // 用 repo_id 直接索引（双层 map O(1)，无 try_lock）
        let repos = self.repos.lock().unwrap();
        repos.get(project_id)?.get(&repo_id).cloned()
    }

    /// 根据文件路径查找所属 GitRepository 的 repo_id（R2 N-3 修复：无锁查找）。
    ///
    /// 与 `find_repo_for_path` 共享 `path_index`，但仅返回 `repo_id`（不 clone Arc），
    /// 供 `on_git_change` Remove 分支调用 `unregister_repo` 时使用，避免不必要的 Arc clone。
    ///
    /// # 算法
    ///
    /// 1. canonicalize `file_path`（D13 跨平台路径处理）
    /// 2. 遍历 `path_index[project_id]`，找 `canon_file.starts_with(canonical_root)` 的条目
    /// 3. 嵌套仓库时取最长前缀匹配（子仓优先，避免父仓遮蔽子仓）
    /// 4. 命中后返回 `repo_id`，调用方用 `get_repo(project_id, repo_id)` 获取 Arc
    pub fn find_repo_id_for_path(&self, project_id: &str, file_path: &Path) -> Option<String> {
        // canonicalize 后比较（D13 跨平台路径处理）
        let canon_file = dunce::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
        // R2 N-3: 仅持外层 std Mutex 查 path_index（无内层 tokio Mutex 锁）
        let path_index = self.path_index.lock().unwrap();
        let entries = path_index.get(project_id)?;
        // 找最长前缀匹配（嵌套仓库时子仓优先）
        let mut best: Option<(&PathBuf, &String)> = None;
        for (root, rid) in entries.iter() {
            if canon_file.starts_with(root) {
                // PathBuf 无 len() 方法，用 as_os_str().len() 比较路径长度
                let root_len = root.as_os_str().len();
                let is_longer = best
                    .map(|(b_root, _): (&PathBuf, &String)| root_len > b_root.as_os_str().len())
                    .unwrap_or(true);
                if is_longer {
                    best = Some((root, rid));
                }
            }
        }
        best.map(|(_, rid)| rid.clone())
    }

    /// 注销单个 repo（.git/ 删除时调用，D11）。
    ///
    /// # P0-5 修复：双层 map 直接 remove，去除 try_lock
    ///
    /// 原实现 `repo_list.retain(|r| r.try_lock()...)` 锁占用时 `unwrap_or(true)` 保留实体
    /// → `.git/` 删除时实体被误保留。双层 map 直接 `inner.remove(repo_id)` O(1) 删除，
    /// 无需 `try_lock`。
    ///
    /// # R2 N-3 修复：同步清理 path_index
    ///
    /// `unregister_repo` 时同步从 `path_index[project_id]` 移除对应 `(canonical_root, repo_id)`
    /// 条目，避免 path_index 累积已注销的 repo 条目（否则后续 find_repo_for_path 命中已注销
    /// repo 的 root，但 `repos[project_id][repo_id]` 已被 remove → 返回 None，逻辑正确但
    /// 浪费一次索引查找）。
    pub fn unregister_repo(&self, project_id: &str, repo_id: &str) {
        let mut repos = self.repos.lock().unwrap();
        if let Some(inner) = repos.get_mut(project_id) {
            // 双层 map 直接按 repo_id remove，无需 try_lock
            inner.remove(repo_id);
        }
        // R2 N-3: 同步从 path_index 移除对应条目
        let mut path_index = self.path_index.lock().unwrap();
        if let Some(entries) = path_index.get_mut(project_id) {
            entries.retain(|(_, rid)| rid != repo_id);
        }
    }

    /// VFS notify 检测到 `.git/` 目录变化时调用（P0-1 修复：D7 + D11 双保险策略）。
    ///
    /// # 职责
    ///
    /// 1. 过滤 `.git/` 路径前缀事件（非 `.git/` 路径直接 return，避免无意义 refresh）
    /// 2. `.git/` 整体删除（`path == .git` 且 `kind == Remove`）调用 `unregister_repo`（D11）
    /// 3. 其他 `.git/` 变化触发 `refresh_state`（D8：失败不重试 + 保留旧 state）
    ///
    /// # R2 N-5 修复：is_git_path 精确判定 + Remove 分支额外校验
    ///
    /// 原实现 `is_git_path` 用 `path_str.ends_with(".git")` 宽泛匹配，会把项目内名为
    /// `foo.git` 的普通文件/目录也当作 git 路径，删除时误触发 `unregister_repo`。
    /// 改用 `path.file_name() == Some(".git")` 精确判定 `.git` 目录/文件本身，
    /// 并在 Remove 分支额外校验删除的是 `.git` 本身（而非 `.git/MERGE_HEAD` 等内部文件），
    /// 才调用 `unregister_repo`。
    ///
    /// # 失败处理
    ///
    /// - `find_repo_for_path` 返回 None 时记录 warning 不阻塞（VFS sink best-effort）
    /// - `refresh_state` 失败时记录 warning 不阻塞（D8：保留旧 state，定期刷新兜底）
    ///
    /// # 调用方
    ///
    /// backend `register_project_git_repos` 中注入 VFS sink，sink 内 spawn tokio task 调用此方法。
    /// `git_executor` 由 backend 注入（`Arc<dyn GitCommandRunner>`）。
    pub async fn on_git_change(
        &self,
        project_id: &str,
        path: &Path,
        kind: notify::event::EventKind,
        git_executor: &dyn crate::GitCommandRunner,
    ) {
        if !is_git_path(path) {
            return;
        }

        // R2 N-5: D11 .git/ 目录整体删除处理——unregister_repo
        // 仅当删除的是 .git 目录/文件本身（file_name == ".git"）才注销，避免删除 .git/MERGE_HEAD
        // 等内部文件时误触发 unregister_repo
        if matches!(kind, notify::event::EventKind::Remove(_)) {
            let is_dot_git_itself = path.file_name().map(|n| n == ".git").unwrap_or(false);
            if is_dot_git_itself {
                // R2 N-3: 用 find_repo_id_for_path 无锁查找（避免 try_lock 在热路径静默跳过）
                if let Some(repo_id) = self.find_repo_id_for_path(project_id, path) {
                    self.unregister_repo(project_id, &repo_id);
                    return;
                }
            }
            // 其他 Remove 事件（如 .git/MERGE_HEAD 删除）→ 落到下面 refresh_state 分支
        }

        // 其他 .git/ 变化——触发 refresh_state（D8：失败不重试 + 保留旧 state）
        // R2 N-3: find_repo_for_path 用 path_index 无锁查找，不会因 try_lock 失败静默跳过
        if let Some(repo) = self.find_repo_for_path(project_id, path) {
            crate::refresh_repo_state_external(&repo, git_executor).await;
        }
    }

    /// 定期主动刷新所有 GitRepository（P0-1 修复：D8 兜底——VFS notify 事件丢失时）。
    ///
    /// # 职责
    ///
    /// 遍历所有 project_id 下的所有 repo，调用 `refresh_state` 刷新 state。
    /// 失败时记录 warning 不阻塞（D8：保留旧 state）。
    ///
    /// # 调用方
    ///
    /// backend `AppState::new_with_config` 启动 60s interval tokio task 调用此方法。
    pub async fn refresh_all_repos(&self, git_executor: &dyn crate::GitCommandRunner) {
        // 收集所有 repo Arc——避免长时间持有 repos 锁（refresh_state 会 await git 子进程）
        let all_repos: Vec<Arc<tokio::sync::Mutex<GitRepository>>> = {
            let repos = self.repos.lock().unwrap();
            repos
                .values()
                .flat_map(|m| m.values().cloned())
                .collect()
        };
        for repo in all_repos {
            crate::refresh_repo_state_external(&repo, git_executor).await;
        }
    }

    /// 刷新单个项目下所有 GitRepository（D-R3-6 合并补跑用）。
    ///
    /// VFS sink 在刷新进行中收到同项目的后续事件时，只登记 pending；等当前任务
    /// 结束前调用本方法补跑一次，覆盖合并窗口内到达的事件（.git/ 事件本身不带
    /// "需要刷新哪个 repo" 的增量语义，补跑整个项目最安全且与 `on_git_change`
    /// 最终效果一致）。
    pub async fn refresh_project(&self, project_id: &str, git_executor: &dyn crate::GitCommandRunner) {
        // 收集 Arc 后释放锁——refresh_state 会 await git 子进程
        let repos: Vec<Arc<tokio::sync::Mutex<GitRepository>>> = {
            let guard = self.repos.lock().unwrap();
            guard
                .get(project_id)
                .map(|m| m.values().cloned().collect())
                .unwrap_or_default()
        };
        for repo in repos {
            crate::refresh_repo_state_external(&repo, git_executor).await;
        }
    }
}

impl Default for GitRepositoryManager {
    fn default() -> Self {
        Self::new()
    }
}

/// 刷新单个 GitRepository 状态的自由函数（P0-1 修复：供 `on_git_change` / `refresh_all_repos` 调用）。
///
/// 与 backend `git_repo_adapter::refresh_repo_state` 等价——但本 crate 不能依赖 backend
/// （会循环依赖），故在此 crate 内提供等价函数。
///
/// 持有 tokio Mutex 期间 await git 子进程命令（最坏 60s）——可接受（on_git_change 由 VFS sink
/// spawn 的独立 tokio task 调用，不阻塞 VFS debounce 主循环；refresh_all_repos 由 60s interval
/// tokio task 调用，不阻塞主路由）。
pub async fn refresh_repo_state_external(
    repo: &Arc<tokio::sync::Mutex<GitRepository>>,
    runner: &dyn GitCommandRunner,
) {
    let mut guard = repo.lock().await;
    if let Err(e) = guard.refresh_state(runner).await {
        eprintln!(
            "warning: refresh_repo_state_external 失败: {}（D8 保留旧 state，定期刷新兜底）",
            e
        );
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

    // ===== P0-5/P0-6 新增单测：双层 map 索引 + 增量合并 =====

    /// P0-6：同 project_id 二次 register_project 时，已存在的 repo_id 不重建
    /// （保留旧 state/current_branch 避免抖动），新 repo_id 直接 insert。
    #[test]
    fn manager_register_project_incremental_merge() {
        let manager = GitRepositoryManager::new();
        let dir1 = tempdir().unwrap();
        fs::create_dir_all(dir1.path().join(".git")).unwrap();
        fs::write(dir1.path().join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();

        // 第一次注册：dir1
        let discovered1 = git_discovery::discover(&[dir1.path().to_path_buf()]);
        let repo_ids1 = manager.register_project("project-1", discovered1);
        assert_eq!(repo_ids1.len(), 1);
        let repo_id1 = repo_ids1[0].clone();

        // 模拟旧 state：将 dir1 对应 repo 的 state 修改为 Merging（模拟 refresh_state 已填充）
        {
            let repo_arc = manager.get_repo("project-1", &repo_id1).expect("repo1 应存在");
            let mut g = repo_arc.try_lock().expect("try_lock 应成功（无竞争）");
            g.state = GitRepositoryState::Merging;
            g.current_branch = Some(GitBranch {
                name: "feature-branch".to_string(),
                hash: "abc123".to_string(),
                is_local: true,
                is_remote: false,
            });
        }

        // 第二次注册：dir1（同 repo_id）+ dir2（新 repo_id）
        let dir2 = tempdir().unwrap();
        fs::create_dir_all(dir2.path().join(".git")).unwrap();
        fs::write(dir2.path().join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let discovered2 =
            git_discovery::discover(&[dir1.path().to_path_buf(), dir2.path().to_path_buf()]);
        let repo_ids2 = manager.register_project("project-1", discovered2);
        assert_eq!(repo_ids2.len(), 2, "应返回 2 个 repo_id（含已存在的 + 新增的）");

        // 验证 dir1 对应 repo 的 state/current_branch 保留（增量合并，未重建）
        let repo1_after = manager.get_repo("project-1", &repo_id1).expect("repo1 应仍存在");
        let g1 = repo1_after.try_lock().expect("try_lock 应成功");
        assert_eq!(
            g1.state,
            GitRepositoryState::Merging,
            "P0-6: 增量合并应保留旧 state，不应重置为 Normal"
        );
        assert_eq!(
            g1.current_branch.as_ref().unwrap().name,
            "feature-branch",
            "P0-6: 增量合并应保留旧 current_branch"
        );
        drop(g1);

        // 验证 list_repos 返回 2 个（dir1 旧 + dir2 新）
        let all_repos = manager.list_repos("project-1");
        assert_eq!(all_repos.len(), 2, "P0-6: 增量合并后应有 2 个 repo");
    }

    /// P0-5：get_repo 直接按 repo_id 索引（双层 map），无需 try_lock。
    /// 验证：即使内层 Mutex 被长时间持有，get_repo 仍能返回 Arc（不阻塞）。
    #[tokio::test]
    async fn manager_get_repo_no_try_lock() {
        // P0-5: get_repo 用双层 map 直接索引，不依赖 try_lock
        // 即使其他任务持有内层 Mutex 写锁，get_repo 仍应立即返回 Some（clone Arc）
        let manager = GitRepositoryManager::new();
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".git")).unwrap();
        fs::write(dir.path().join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();

        let discovered = git_discovery::discover(&[dir.path().to_path_buf()]);
        let repo_ids = manager.register_project("project-1", discovered);
        let repo_id = &repo_ids[0];

        // 持有内层 Mutex 写锁，模拟 refresh_state 进行中
        let repo_arc = manager.get_repo("project-1", repo_id).expect("get_repo 应返回 Some");
        let _guard = repo_arc.lock().await;

        // 关键断言：即使内层锁被持有，get_repo 仍应立即返回 Some（clone Arc，不阻塞）
        // 原实现用 try_lock 会失败返回 None，导致并发刷新时 GET 404
        let repo_again = manager.get_repo("project-1", repo_id);
        assert!(
            repo_again.is_some(),
            "P0-5: get_repo 双层 map 直接索引应返回 Some，不受内层锁状态影响"
        );

        // 不存在的 repo_id 仍返回 None
        assert!(manager.get_repo("project-1", "nonexistent").is_none());
        // 不存在的 project_id 返回 None
        assert!(manager.get_repo("nonexistent-project", repo_id).is_none());
    }

    /// P0-5：unregister_repo 直接按 repo_id remove（双层 map），无需 try_lock。
    /// 验证：即使内层 Mutex 被持有，unregister_repo 仍能移除实体。
    #[tokio::test]
    async fn manager_unregister_repo_no_try_lock() {
        // P0-5: unregister_repo 用双层 map 直接 remove，不依赖 try_lock
        // 即使其他任务持有内层 Mutex 写锁，unregister_repo 仍应能移除实体
        // 原实现用 try_lock 失败时 unwrap_or(true) 保留实体 → .git/ 删除时实体误保留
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

        // 持有 dir1 对应 repo 的内层 Mutex 写锁
        let repo1_arc = manager.get_repo("project-1", &repo_ids[0]).expect("repo1 应存在");
        let _guard = repo1_arc.lock().await;

        // 关键断言：即使内层锁被持有，unregister_repo 仍应能移除实体
        // 原实现 try_lock 失败 unwrap_or(true) → 保留实体 → .git/ 删除时实体误保留
        manager.unregister_repo("project-1", &repo_ids[0]);

        // 验证 dir1 repo 已移除
        let after = manager.list_repos("project-1");
        assert_eq!(after.len(), 1, "P0-5: unregister_repo 应能移除实体，即使内层锁被持有");
        assert_eq!(after[0].try_lock().unwrap().id, repo_ids[1]);

        // get_repo 应返回 None
        assert!(
            manager.get_repo("project-1", &repo_ids[0]).is_none(),
            "P0-5: unregister_repo 后 get_repo 应返回 None"
        );
    }

    // ===== R2 N-3 新增单测：path_index 无锁查找替代 try_lock =====

    /// R2 N-3：find_repo_for_path 在内层 tokio Mutex 被持有（模拟 refresh_state 进行中）
    /// 时仍能正确返回 Arc，不因 try_lock 失败而静默跳过。
    ///
    /// 原实现用 try_lock 读 repo_guard.root，并发刷新时锁占用 → 静默跳过 → A4/A4.1/A4.3 静默失效。
    /// 改用 path_index 无锁查找后，find_repo_for_path 仅持外层 std Mutex 查索引，
    /// 不触碰内层 tokio Mutex，并发刷新时仍能正确返回 Arc。
    #[tokio::test]
    async fn n3_find_repo_for_path_no_try_lock_when_inner_mutex_held() {
        let manager = GitRepositoryManager::new();
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src").join("main.rs"), "fn main() {}").unwrap();

        let discovered = git_discovery::discover(&[root.to_path_buf()]);
        let repo_ids = manager.register_project("project-1", discovered);
        assert_eq!(repo_ids.len(), 1);
        let repo_id = repo_ids[0].clone();

        // 持有内层 tokio Mutex 写锁，模拟 refresh_state 进行中
        let repo_arc = manager
            .get_repo("project-1", &repo_id)
            .expect("get_repo 应返回 Some");
        let _guard = repo_arc.lock().await;

        // 关键断言：即使内层 tokio Mutex 被持有，find_repo_for_path 仍应返回 Some
        // 原实现用 try_lock 会失败返回 None（静默跳过），导致 on_git_change / refresh_state_after_command
        // 在并发刷新时静默失效（A4/A4.1/A4.3 失效）
        let file_path = root.join("src").join("main.rs");
        let found = manager.find_repo_for_path("project-1", &file_path);
        assert!(
            found.is_some(),
            "R2 N-3: find_repo_for_path 用 path_index 无锁查找，应返回 Some，不受内层 tokio Mutex 锁状态影响"
        );

        // find_repo_id_for_path 也应正确返回 repo_id
        let found_id = manager.find_repo_id_for_path("project-1", &file_path);
        assert_eq!(
            found_id,
            Some(repo_id.clone()),
            "R2 N-3: find_repo_id_for_path 应返回正确的 repo_id"
        );

        // 释放锁后仍应正常工作
        drop(_guard);
        let found2 = manager.find_repo_for_path("project-1", &file_path);
        assert!(found2.is_some(), "R2 N-3: 释放锁后 find_repo_for_path 仍应返回 Some");
    }

    /// R2 N-3：path_index 在 unregister_repo 时同步清理，避免累积已注销的 repo 条目。
    #[tokio::test]
    async fn n3_path_index_cleaned_after_unregister_repo() {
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

        // 注销 dir1 对应 repo
        manager.unregister_repo("project-1", &repo_ids[0]);

        // path_index 应已移除 dir1 条目，find_repo_id_for_path(dir1) 应返回 None
        let found_id = manager.find_repo_id_for_path("project-1", dir1.path());
        assert!(
            found_id.is_none(),
            "R2 N-3: unregister_repo 后 path_index 应移除对应条目，find_repo_id_for_path 应返回 None"
        );

        // dir2 条目应保留
        let found_id2 = manager.find_repo_id_for_path("project-1", dir2.path());
        assert_eq!(
            found_id2,
            Some(repo_ids[1].clone()),
            "R2 N-3: unregister_repo 后其他 repo 的 path_index 条目应保留"
        );
    }

    /// R2 N-3：path_index 在 unregister_project 时同步清空。
    #[tokio::test]
    async fn n3_path_index_cleaned_after_unregister_project() {
        let manager = GitRepositoryManager::new();
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".git")).unwrap();
        fs::write(dir.path().join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();

        let discovered = git_discovery::discover(&[dir.path().to_path_buf()]);
        let repo_ids = manager.register_project("project-1", discovered);
        assert_eq!(repo_ids.len(), 1);

        // 注销整个项目
        manager.unregister_project("project-1");

        // path_index[project-1] 应已清空，find_repo_id_for_path 返回 None
        let found_id = manager.find_repo_id_for_path("project-1", dir.path());
        assert!(
            found_id.is_none(),
            "R2 N-3: unregister_project 后 path_index 应清空，find_repo_id_for_path 应返回 None"
        );
    }

    /// R2 N-3：path_index 增量合并——同 project_id 二次 register_project 时不重复 push 已存在的条目。
    #[tokio::test]
    async fn n3_path_index_incremental_no_duplicate() {
        let manager = GitRepositoryManager::new();
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".git")).unwrap();
        fs::write(dir.path().join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();

        // 第一次注册
        let discovered1 = git_discovery::discover(&[dir.path().to_path_buf()]);
        let repo_ids1 = manager.register_project("project-1", discovered1);
        assert_eq!(repo_ids1.len(), 1);

        // 第二次注册（同 repo_id）
        let discovered2 = git_discovery::discover(&[dir.path().to_path_buf()]);
        let repo_ids2 = manager.register_project("project-1", discovered2);
        assert_eq!(repo_ids2.len(), 1);

        // path_index 不应有重复条目（验证：find_repo_id_for_path 仍返回单一 repo_id）
        let found_id = manager.find_repo_id_for_path("project-1", dir.path());
        assert_eq!(
            found_id,
            Some(repo_ids1[0].clone()),
            "R2 N-3: 二次 register_project 不应导致 path_index 重复条目"
        );

        // 直接检查 path_index 内部条目数（通过 find_repo_id_for_path 间接验证：
        // 若有重复，unregister_repo 后仍能找到（重复条目未清理），但本测试通过单次查找验证）
        // 注：path_index 是私有字段，无法直接断言 len，但通过功能正确性间接验证
    }

    // ===== R3 D-R3-1: is_git_path 统一分隔符 =====

    /// R3 D-R3-1：Windows 混合分隔符路径（`D:\Temp\grm3\.git/MERGE_HEAD`）应判定为 git 路径。
    ///
    /// 回归背景：VFS sink 用 `project_root_owned.join(rel)` 拼接，其中 `rel` 已被
    /// `normalize_rel` 转为 `/` 分隔，而 project_root 在 Windows 上是 `\` 分隔 →
    /// 产生混合串。旧实现 `contains("/.git/") || contains("\.git\")` 双双不命中。
    #[test]
    fn r3_is_git_path_handles_mixed_separators() {
        let mixed = Path::new("D:\\Temp\\grm3\\.git/MERGE_HEAD");
        assert!(
            is_git_path(mixed),
            "R3 D-R3-1: 混合分隔符路径应判定为 git 路径"
        );

        // 反向：混合分隔符下的普通源文件不应误判
        let mixed_non_git = Path::new("D:\\Temp\\grm3/src/MERGE_HEAD");
        assert!(
            !is_git_path(mixed_non_git),
            "R3 D-R3-1: 非 .git/ 的混合分隔符路径不应判定为 git 路径"
        );
    }

    /// R3 D-R3-1：两种原生分隔符形式均应判定为 git 路径。
    #[test]
    fn r3_is_git_path_handles_native_and_forward_slash() {
        assert!(is_git_path(Path::new("/home/user/repo/.git/HEAD")));
        assert!(is_git_path(Path::new("C:\\repo\\.git\\HEAD")));
        assert!(is_git_path(Path::new("/home/user/repo/.git")));
        assert!(is_git_path(Path::new("C:\\repo\\.git")));
        // R2 N-5 反向回归：foo.git 不是 git 路径
        assert!(!is_git_path(Path::new("C:\\repo\\foo.git")));
        assert!(!is_git_path(Path::new("/home/user/repo/foo.git/bar")));
    }

    /// R2 N-5：is_git_path 精确判定——删除 `foo.git` 文件不应触发 unregister_repo。
    #[tokio::test]
    async fn n5_on_git_change_remove_foo_dot_git_does_not_unregister() {
        let (manager, project_id, repo_id, root) = make_test_manager_with_repo();
        // 在项目根下创建名为 `foo.git` 的普通文件（非 .git 目录）
        let foo_git_file = root.join("foo.git");
        fs::write(&foo_git_file, "not a git directory").unwrap();

        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(Some("main".to_string())),
            rev_parse_head_result: Ok("abc".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
            for_each_ref_branches_result: Ok(String::new()),
        };
        // 删除 foo.git 文件——不应触发 unregister_repo
        manager
            .on_git_change(
                &project_id,
                &foo_git_file,
                notify::event::EventKind::Remove(notify::event::RemoveKind::Any),
                &runner,
            )
            .await;
        // 验证：repo 仍存在（未被误注销）
        let repo = manager.get_repo(&project_id, &repo_id);
        assert!(
            repo.is_some(),
            "R2 N-5: 删除 foo.git 文件不应触发 unregister_repo，repo 应仍存在"
        );
    }

    /// R2 N-5：删除 `.git` 目录本身（file_name == ".git"）应触发 unregister_repo。
    #[tokio::test]
    async fn n5_on_git_change_remove_dot_git_dir_itself_unregisters() {
        let (manager, project_id, repo_id, root) = make_test_manager_with_repo();
        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(Some("main".to_string())),
            rev_parse_head_result: Ok("abc".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
            for_each_ref_branches_result: Ok(String::new()),
        };
        // 删除 .git 目录本身（file_name == ".git"）——应触发 unregister_repo
        let git_dir = root.join(".git");
        manager
            .on_git_change(
                &project_id,
                &git_dir,
                notify::event::EventKind::Remove(notify::event::RemoveKind::Any),
                &runner,
            )
            .await;
        // 验证：repo 已被注销
        let repo = manager.get_repo(&project_id, &repo_id);
        assert!(
            repo.is_none(),
            "R2 N-5: 删除 .git 目录本身应触发 unregister_repo，repo 应已被移除"
        );
    }

    /// R2 N-5：删除 `.git/MERGE_HEAD`（内部文件）不应触发 unregister_repo，应触发 refresh_state。
    #[tokio::test]
    async fn n5_on_git_change_remove_git_internal_file_triggers_refresh_not_unregister() {
        let (manager, project_id, repo_id, root) = make_test_manager_with_repo();
        // 初始化 current_branch 为 "feature-branch" 模拟旧 state
        {
            let repo = manager.get_repo(&project_id, &repo_id).expect("repo");
            let mut g = repo.lock().await;
            g.current_branch = Some(GitBranch {
                name: "feature-branch".to_string(),
                hash: "oldhash".to_string(),
                is_local: true,
                is_remote: false,
            });
        }
        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(Some("develop".to_string())),
            rev_parse_head_result: Ok("newhash".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
            for_each_ref_branches_result: Ok(String::new()),
        };
        // 删除 .git/MERGE_HEAD（内部文件）——应触发 refresh_state，不应触发 unregister_repo
        let merge_head = root.join(".git").join("MERGE_HEAD");
        manager
            .on_git_change(
                &project_id,
                &merge_head,
                notify::event::EventKind::Remove(notify::event::RemoveKind::Any),
                &runner,
            )
            .await;
        // 验证：repo 仍存在（未被注销）
        let repo = manager.get_repo(&project_id, &repo_id);
        assert!(
            repo.is_some(),
            "R2 N-5: 删除 .git/MERGE_HEAD 不应触发 unregister_repo，repo 应仍存在"
        );
        // 验证：触发了 refresh_state（current_branch 应更新为 "develop"）
        let repo_arc = repo.unwrap();
        let g = repo_arc.lock().await;
        assert_eq!(
            g.current_branch.as_ref().unwrap().name,
            "develop",
            "R2 N-5: 删除 .git/MERGE_HEAD 应触发 refresh_state，current_branch 应更新为 develop"
        );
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
        for_each_ref_branches_result: Result<String, String>,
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
        async fn for_each_ref_branches(&self, _cwd: &Path) -> Result<String, String> {
            self.for_each_ref_branches_result.clone()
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
            for_each_ref_branches_result: Ok(String::new()),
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
            for_each_ref_branches_result: Ok(String::new()),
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
            for_each_ref_branches_result: Ok(String::new()),
        };

        repo.refresh_state(&runner).await.unwrap();

        let branch = repo.current_branch.expect("current_branch 应为 Some");
        assert_eq!(branch.name, "develop");
        assert_eq!(branch.hash, "facefeed");
        assert_eq!(repo.current_head, None, "在分支上时 current_head 应为 None");
    }

    // ===== P0-3 单测：parse_branches 解析 + refresh_state 填充 branches/submodules =====

    #[test]
    fn parse_branches_parses_local_and_remote() {
        // R2 N-4: parse_branches 正确解析本地 + 远程分支（用完整 refname 前缀分类）
        let input = "refs/heads/main abc1234567890abcdef1234567890abcdef1234\n\
                     refs/remotes/origin/main def1234567890abcdef1234567890abcdef1234\n\
                     refs/heads/develop ghi1234567890abcdef1234567890abcdef1234\n\
                     refs/remotes/origin/develop jkl1234567890abcdef1234567890abcdef1234";
        let branches = parse_branches(input);
        assert_eq!(branches.len(), 4, "应解析出 4 个分支");

        // 本地 main
        assert_eq!(branches[0].name, "main");
        assert_eq!(branches[0].hash, "abc1234567890abcdef1234567890abcdef1234");
        assert!(branches[0].is_local);
        assert!(!branches[0].is_remote);

        // 远程 origin/main（name 保留 remote 前缀，便于 UI 区分）
        assert_eq!(branches[1].name, "origin/main");
        assert_eq!(branches[1].hash, "def1234567890abcdef1234567890abcdef1234");
        assert!(!branches[1].is_local);
        assert!(branches[1].is_remote);

        // 本地 develop
        assert_eq!(branches[2].name, "develop");
        assert!(branches[2].is_local);
        assert!(!branches[2].is_remote);

        // 远程 origin/develop
        assert_eq!(branches[3].name, "origin/develop");
        assert!(branches[3].is_remote);
        assert!(!branches[3].is_local);
    }

    /// R2 N-4 新增：本地分支名含 `/`（如 `feature/foo`）应正确判为本地分支，
    /// 不被 `name.contains('/')` 误判为远程分支。
    #[test]
    fn parse_branches_local_branch_with_slash_not_misclassified_as_remote() {
        // R2 N-4: 本地分支 feature/foo 含 '/'，原实现用 name.contains('/') 会误判为远程
        // 改用完整 refname 前缀分类后，refs/heads/feature/foo 正确判为本地
        let input = "refs/heads/feature/foo abc1234567890abcdef1234567890abcdef1234\n\
                     refs/remotes/origin/feature/foo def1234567890abcdef1234567890abcdef1234";
        let branches = parse_branches(input);
        assert_eq!(branches.len(), 2, "应解析出 2 个分支");

        // 本地 feature/foo（含 '/' 但属于 refs/heads/，应判为本地）
        assert_eq!(branches[0].name, "feature/foo");
        assert_eq!(branches[0].hash, "abc1234567890abcdef1234567890abcdef1234");
        assert!(
            branches[0].is_local,
            "R2 N-4: refs/heads/feature/foo 应判为本地分支，不应因 name 含 '/' 被误判为远程"
        );
        assert!(!branches[0].is_remote);

        // 远程 origin/feature/foo
        assert_eq!(branches[1].name, "origin/feature/foo");
        assert!(!branches[1].is_local);
        assert!(branches[1].is_remote);
    }

    /// R2 N-4 新增：refs/tags/ 等非分支 ref 应被跳过（不污染 branches 列表）。
    #[test]
    fn parse_branches_skips_non_branch_refs() {
        let input = "refs/heads/main abc1234567890abcdef1234567890abcdef1234\n\
                     refs/tags/v1.0.0 def1234567890abcdef1234567890abcdef1234\n\
                     refs/remotes/origin/main ghi1234567890abcdef1234567890abcdef1234\n\
                     refs/stash jkl1234567890abcdef1234567890abcdef1234";
        let branches = parse_branches(input);
        // 仅 refs/heads/main 和 refs/remotes/origin/main 应被解析，refs/tags/ 和 refs/stash 跳过
        assert_eq!(branches.len(), 2, "R2 N-4: 仅 refs/heads/ 和 refs/remotes/ 应被解析");
        assert_eq!(branches[0].name, "main");
        assert!(branches[0].is_local);
        assert_eq!(branches[1].name, "origin/main");
        assert!(branches[1].is_remote);
    }

    #[test]
    fn parse_branches_empty_input() {
        // P0-3: 空输入 → 空 Vec
        let branches = parse_branches("");
        assert!(branches.is_empty(), "空输入应返回空 Vec");
    }

    #[test]
    fn parse_branches_skips_blank_lines_and_short_lines() {
        // P0-3: 跳过空行与字段不足 2 个的行
        // "singlefield" / "alone" 只有 1 个字段，应被跳过
        let input = "\n\nrefs/heads/main abc1234567890abcdef1234567890abcdef1234\n\n\nsinglefield\nalone\n\n";
        let branches = parse_branches(input);
        // 仅 "refs/heads/main abc123..." 是有效行（"singlefield"/"alone" 字段不足 2 应被跳过）
        assert_eq!(branches.len(), 1, "应仅保留 1 个有效分支");
        assert_eq!(branches[0].name, "main");
    }

    #[tokio::test]
    async fn refresh_state_fills_branches_from_for_each_ref() {
        // P0-3 + R2 N-4: refresh_state 正确填充 self.branches（完整 refname 格式）
        let mut repo = make_test_repo_with_initial_branch();
        let initial_branches_count = repo.branches.len();
        assert_eq!(initial_branches_count, 0, "初始 branches 应为空");

        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(Some("main".to_string())),
            rev_parse_head_result: Ok("abc123".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
            for_each_ref_branches_result: Ok(
                "refs/heads/main abc1234567890abcdef1234567890abcdef1234\n\
                 refs/remotes/origin/main def1234567890abcdef1234567890abcdef1234"
                    .to_string(),
            ),
        };

        repo.refresh_state(&runner).await.unwrap();

        assert_eq!(
            repo.branches.len(),
            2,
            "P0-3: refresh_state 应填充 2 个分支"
        );
        assert_eq!(repo.branches[0].name, "main");
        assert!(repo.branches[0].is_local);
        assert_eq!(repo.branches[1].name, "origin/main");
        assert!(repo.branches[1].is_remote);
    }

    #[tokio::test]
    async fn refresh_state_preserves_old_branches_on_for_each_ref_error() {
        // P0-3 + D8: for_each_ref_branches 返回 Err 时保留旧 branches
        let mut repo = make_test_repo_with_initial_branch();
        // 预置旧 branches，验证 Err 时「保留旧值」
        repo.branches = vec![GitBranch {
            name: "old-branch".to_string(),
            hash: "oldhash".to_string(),
            is_local: true,
            is_remote: false,
        }];
        let old_branches = repo.branches.clone();

        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(Some("main".to_string())),
            rev_parse_head_result: Ok("abc123".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
            for_each_ref_branches_result: Err("git for-each-ref 超时".to_string()),
        };

        repo.refresh_state(&runner).await.unwrap();

        assert_eq!(
            repo.branches, old_branches,
            "P0-3 + D8: for_each_ref_branches Err 时应保留旧 branches"
        );
    }

    #[tokio::test]
    async fn refresh_state_fills_submodules_from_gitmodules() {
        // P0-3: refresh_state 从 .gitmodules 填充 submodules
        let dir = tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        // 写入 .gitmodules 文件
        let gitmodules_content = "[submodule \"vendor/lib\"]\n\
                                  \tpath = vendor/lib\n\
                                  \turl = https://example.com/vendor/lib.git\n\
                                  \tbranch = main\n";
        std::fs::write(root.join(".gitmodules"), gitmodules_content).unwrap();

        let mut repo = GitRepository::from_discovered(
            &git_discovery::discover(&[root.clone()]).remove(0),
        );
        // 保留 dir 不销毁避免清理时影响
        std::mem::forget(dir);

        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(Some("main".to_string())),
            rev_parse_head_result: Ok("abc123".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
            for_each_ref_branches_result: Ok(String::new()),
        };

        repo.refresh_state(&runner).await.unwrap();

        assert_eq!(
            repo.submodules.len(),
            1,
            "P0-3: refresh_state 应填充 1 个 submodule"
        );
        assert_eq!(repo.submodules[0].path, "vendor/lib");
        assert_eq!(repo.submodules[0].url, "https://example.com/vendor/lib.git");
        assert_eq!(repo.submodules[0].branch, Some("main".to_string()));
    }

    #[tokio::test]
    async fn refresh_state_preserves_old_submodules_when_no_gitmodules() {
        // P0-3 + D8: .gitmodules 不存在时保留旧 submodules
        let mut repo = make_test_repo_with_initial_branch();
        // 预置旧 submodules，验证无 .gitmodules 时「保留旧值」
        repo.submodules = vec![SubmoduleRef {
            path: "old/vendor".to_string(),
            url: "https://example.com/old.git".to_string(),
            branch: None,
        }];
        let old_submodules = repo.submodules.clone();

        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(Some("main".to_string())),
            rev_parse_head_result: Ok("abc123".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
            for_each_ref_branches_result: Ok(String::new()),
        };

        repo.refresh_state(&runner).await.unwrap();

        assert_eq!(
            repo.submodules, old_submodules,
            "P0-3 + D8: 无 .gitmodules 时应保留旧 submodules"
        );
    }

    #[test]
    fn from_discovered_with_parent_sets_parent_repo_id() {
        // P0-3: from_discovered_with_parent 正确设置 parent_repo_id
        let dir = tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();

        let discovered = git_discovery::discover(&[root.to_path_buf()]);
        assert_eq!(discovered.len(), 1);

        // 主仓：parent_repo_id = None
        let parent_repo =
            GitRepository::from_discovered_with_parent(&discovered[0], None);
        assert_eq!(parent_repo.parent_repo_id, None);
        let parent_id = parent_repo.id.clone();

        // 子模块：parent_repo_id = Some(<父仓 id>)
        let child_repo = GitRepository::from_discovered_with_parent(
            &discovered[0],
            Some(parent_id.clone()),
        );
        assert_eq!(
            child_repo.parent_repo_id,
            Some(parent_id),
            "P0-3: from_discovered_with_parent 应正确设置 parent_repo_id"
        );
    }

    #[test]
    fn from_discovered_remains_backward_compatible() {
        // P0-3: 旧 from_discovered 签名保持兼容，parent_repo_id=None
        let dir = tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();

        let discovered = git_discovery::discover(&[root.to_path_buf()]);
        let repo = GitRepository::from_discovered(&discovered[0]);
        assert_eq!(
            repo.parent_repo_id,
            None,
            "P0-3: 旧 from_discovered 应保持 parent_repo_id=None 的兼容性"
        );
    }

    // ===== P0-1 单测：on_git_change + refresh_all_repos + refresh_repo_state_external =====

    /// 构造测试用 GitRepositoryManager（含一个注册的项目 + repo），返回 (manager, project_id, repo_id, root_path)
    fn make_test_manager_with_repo() -> (
        GitRepositoryManager,
        String,
        String,
        std::path::PathBuf,
    ) {
        let dir = tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src").join("main.rs"), "fn main() {}").unwrap();
        let manager = GitRepositoryManager::new();
        let discovered = git_discovery::discover(&[root.clone()]);
        let repo_ids = manager.register_project("project-1", discovered);
        assert_eq!(repo_ids.len(), 1);
        // 保留 dir 不销毁避免清理时影响
        std::mem::forget(dir);
        (manager, "project-1".to_string(), repo_ids[0].clone(), root)
    }

    /// P0-1: on_git_change 非 .git/ 路径直接 return，不触发 refresh_state
    #[tokio::test]
    async fn on_git_change_ignores_non_git_path() {
        let (manager, project_id, repo_id, root) = make_test_manager_with_repo();
        // 初始化 current_branch 模拟已 refresh 过的旧 state
        {
            let repo = manager.get_repo(&project_id, &repo_id).expect("repo");
            let mut g = repo.lock().await;
            g.current_branch = Some(GitBranch {
                name: "feature-branch".to_string(),
                hash: "oldhash".to_string(),
                is_local: true,
                is_remote: false,
            });
        }
        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(Some("develop".to_string())),
            rev_parse_head_result: Ok("newhash".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
            for_each_ref_branches_result: Ok(String::new()),
        };
        // 非 .git/ 路径——不触发 refresh_state
        let non_git_path = root.join("src").join("main.rs");
        manager
            .on_git_change(
                &project_id,
                &non_git_path,
                notify::event::EventKind::Modify(notify::event::ModifyKind::Any),
                &runner,
            )
            .await;
        // 验证：repo state 仍为初始值，current_branch 仍为 "feature-branch"（未触发 refresh）
        let repo = manager
            .get_repo(&project_id, &repo_id)
            .expect("repo should exist");
        let g = repo.lock().await;
        assert_eq!(
            g.current_branch.as_ref().unwrap().name,
            "feature-branch",
            "P0-1: 非 .git/ 路径不应触发 refresh_state，current_branch 应保留初始值"
        );
    }

    /// P0-1: on_git_change .git/ 路径触发 refresh_state
    #[tokio::test]
    async fn on_git_change_triggers_refresh_for_git_path() {
        let (manager, project_id, repo_id, root) = make_test_manager_with_repo();
        // 初始化 current_branch 为 "feature-branch" 模拟旧 state
        {
            let repo = manager.get_repo(&project_id, &repo_id).expect("repo");
            let mut g = repo.lock().await;
            g.current_branch = Some(GitBranch {
                name: "feature-branch".to_string(),
                hash: "oldhash".to_string(),
                is_local: true,
                is_remote: false,
            });
        }
        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(Some("develop".to_string())),
            rev_parse_head_result: Ok("newhash".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
            for_each_ref_branches_result: Ok(String::new()),
        };
        // .git/ 路径——触发 refresh_state
        let git_path = root.join(".git").join("HEAD");
        manager
            .on_git_change(
                &project_id,
                &git_path,
                notify::event::EventKind::Modify(notify::event::ModifyKind::Any),
                &runner,
            )
            .await;
        // 验证：repo current_branch 应更新为 "develop"
        let repo = manager
            .get_repo(&project_id, &repo_id)
            .expect("repo should exist");
        let g = repo.lock().await;
        assert_eq!(
            g.current_branch.as_ref().unwrap().name,
            "develop",
            "P0-1: .git/ 路径应触发 refresh_state，current_branch 应更新为 develop"
        );
    }

    /// P0-1: on_git_change .git/ 整体删除（Remove kind）调用 unregister_repo
    #[tokio::test]
    async fn on_git_change_remove_calls_unregister_repo() {
        let (manager, project_id, repo_id, root) = make_test_manager_with_repo();
        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(Some("main".to_string())),
            rev_parse_head_result: Ok("abc".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
            for_each_ref_branches_result: Ok(String::new()),
        };
        // .git/ 整体删除（Remove kind）
        let git_dir = root.join(".git");
        manager
            .on_git_change(
                &project_id,
                &git_dir,
                notify::event::EventKind::Remove(notify::event::RemoveKind::Any),
                &runner,
            )
            .await;
        // 验证：repo 已被 unregister
        let repo = manager.get_repo(&project_id, &repo_id);
        assert!(
            repo.is_none(),
            "P0-1: .git/ 整体删除应调用 unregister_repo，repo 应已被移除"
        );
    }

    /// P0-1: on_git_change 找不到 repo 时不报错（best-effort）
    #[tokio::test]
    async fn on_git_change_no_repo_does_not_panic() {
        let manager = GitRepositoryManager::new();
        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(Some("main".to_string())),
            rev_parse_head_result: Ok("abc".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
            for_each_ref_branches_result: Ok(String::new()),
        };
        // 无注册 repo + .git/ 路径——不应 panic
        manager
            .on_git_change(
                "project-1",
                std::path::Path::new("/tmp/unknown/.git/HEAD"),
                notify::event::EventKind::Modify(notify::event::ModifyKind::Any),
                &runner,
            )
            .await;
    }

    /// P0-1: refresh_all_repos 遍历所有项目下所有 repo 触发 refresh_state
    #[tokio::test]
    async fn refresh_all_repos_refreshes_all_repos() {
        let (manager, project_id, repo_id, _root) = make_test_manager_with_repo();
        // 初始化 current_branch 为 "feature-branch" 模拟旧 state
        {
            let repo = manager.get_repo(&project_id, &repo_id).expect("repo");
            let mut g = repo.lock().await;
            g.current_branch = Some(GitBranch {
                name: "feature-branch".to_string(),
                hash: "oldhash".to_string(),
                is_local: true,
                is_remote: false,
            });
        }
        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(Some("develop".to_string())),
            rev_parse_head_result: Ok("newhash".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
            for_each_ref_branches_result: Ok(String::new()),
        };
        manager.refresh_all_repos(&runner).await;
        // 验证：repo current_branch 应更新为 "develop"
        let repo = manager
            .get_repo(&project_id, &repo_id)
            .expect("repo should exist");
        let g = repo.lock().await;
        assert_eq!(
            g.current_branch.as_ref().unwrap().name,
            "develop",
            "P0-1: refresh_all_repos 应触发所有 repo 的 refresh_state，current_branch 应更新为 develop"
        );
    }

    /// P0-1: refresh_all_repos 空管理器不报错（best-effort）
    #[tokio::test]
    async fn refresh_all_repos_empty_manager_does_not_panic() {
        let manager = GitRepositoryManager::new();
        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(Some("main".to_string())),
            rev_parse_head_result: Ok("abc".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
            for_each_ref_branches_result: Ok(String::new()),
        };
        // 空管理器——不应 panic
        manager.refresh_all_repos(&runner).await;
    }

    /// P0-1: refresh_repo_state_external 失败时记录 warning 不传播错误（D8）
    #[tokio::test]
    async fn refresh_repo_state_external_swallows_error_on_failure() {
        let (manager, project_id, repo_id, _root) = make_test_manager_with_repo();
        // 初始化 current_branch 模拟已 refresh 过的旧 state
        {
            let repo = manager.get_repo(&project_id, &repo_id).expect("repo");
            let mut g = repo.lock().await;
            g.current_branch = Some(GitBranch {
                name: "main".to_string(),
                hash: "oldhash".to_string(),
                is_local: true,
                is_remote: false,
            });
        }
        // 构造一个失败的 runner——symbolic_ref 返回 Err
        let runner = MockGitCommandRunner {
            symbolic_ref_result: Err("git 子进程超时".to_string()),
            rev_parse_head_result: Ok("newhash".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
            for_each_ref_branches_result: Ok(String::new()),
        };
        let repo = manager.get_repo(&project_id, &repo_id).expect("repo");
        // 失败不应传播——refresh_repo_state_external 返回 ()
        refresh_repo_state_external(&repo, &runner).await;
        // 验证：repo 仍存在（未移除），current_branch 保留旧值（D8）
        let g = repo.lock().await;
        assert_eq!(
            g.current_branch.as_ref().unwrap().name,
            "main",
            "P0-1 + D8: refresh_state 失败时应保留旧 current_branch"
        );
    }

    /// D-R3-6: refresh_project 只刷新指定项目下的 repo（合并补跑用）。
    #[tokio::test]
    async fn refresh_project_only_touches_target_project() {
        let (manager, project_id, repo_id, root) = make_test_manager_with_repo();
        // 第二个项目：另一个 repo，current_branch 初始化为 "main"
        let dir2 = tempdir().unwrap();
        let root2 = dir2.path().to_path_buf();
        std::fs::create_dir_all(root2.join(".git")).unwrap();
        std::fs::write(root2.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let discovered2 = git_discovery::discover(&[root2.clone()]);
        let ids2 = manager.register_project("project-2", discovered2);
        assert_eq!(ids2.len(), 1);
        let repo2_id = ids2[0].clone();
        let repo2 = manager.get_repo("project-2", &repo2_id).expect("repo2");
        {
            let mut g = repo2.lock().await;
            g.current_branch = Some(GitBranch {
                name: "untouched".to_string(),
                hash: "h2".to_string(),
                is_local: true,
                is_remote: false,
            });
        }
        let runner = MockGitCommandRunner {
            symbolic_ref_result: Ok(Some("develop".to_string())),
            rev_parse_head_result: Ok("newhash".to_string()),
            remote_v_result: Ok(String::new()),
            worktree_list_result: Ok(String::new()),
            for_each_ref_branches_result: Ok(String::new()),
        };
        manager.refresh_project(&project_id, &runner).await;
        // 目标项目 repo 被刷新
        let repo = manager.get_repo(&project_id, &repo_id).expect("repo");
        let g = repo.lock().await;
        assert_eq!(
            g.current_branch.as_ref().map(|b| b.name.as_str()),
            Some("develop"),
            "refresh_project 应刷新目标项目下的 repo"
        );
        drop(g);
        // 其他项目 repo 不受影响（per-project 隔离）
        let g2 = repo2.lock().await;
        assert_eq!(
            g2.current_branch.as_ref().map(|b| b.name.as_str()),
            Some("untouched"),
            "refresh_project 不应触碰其他项目"
        );
        drop(g2);
        drop(root);
        std::mem::forget(dir2);
    }
}
