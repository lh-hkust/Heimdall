# Git 仓库模型（Git Repository Model）完整目标规格

## 概述

Git 仓库模型是 Heimdall 阶段 2 VCS 平台抽象层的基础设施（T0: 3.3.1），对齐 Rebased 项目 git4idea 插件的仓库抽象规格（`analysis/git4idea/README.md` §2.1 仓库管理、§2.18 Git 仓库状态、§2.9 远程仓库；`analysis/platform-vcs/README.md` VCS 平台抽象层）。它定义仓库实体（GitRepository）、仓库状态机（GitRepositoryState）、远程配置（GitRemote/GitRemotes）、分支引用（GitBranch）、多仓库管理器（GitRepositoryManager）、仓库发现器（GitRepositoryDiscoverer）、Worktree 仅识别与子模块识别，替换 MVP 版直接基于 `project_id` 调用 `GitExecutor` 的扁平模式，为后续 3.3.2 Git 变更跟踪、3.4.1 Git4Idea 命令框架、3.4.2 Git Log 集成等下游提供仓库级抽象基座。

Heimdall 仅支持 Git，故裁剪 IntelliJ 的多 VCS 抽象（AbstractVcs）、VcsRootChecker 多态、VirtualFileManager 平台适配、扩展点/服务容器复杂度，保留 GitRepository 实体 + 状态机 + 多仓库映射 + 文件路径归属判定能力，以 Rust workspace 多 crate 模式组织。

## 架构

### Workspace 布局

```text
<repo-root>/
├── Cargo.toml                    # 新增：workspace 根
│                                 # [workspace] members = ["backend", "crates/*"]
│                                 # [workspace] target-dir = "backend/target"  # 保持 backend/target/release/heimdall 路径不变（D6）
│                                 # [profile.release] 从 backend/Cargo.toml 迁移至此（workspace root 独占 profile）
├── Cargo.lock                    # 新增：workspace 共享 lockfile（从 backend/Cargo.lock 迁移）
├── backend/                      # 既有：主 bin crate heimdall-backend
│   ├── Cargo.toml                # 修改：移除 [profile.release]；新增对 4 个 lib crate 的依赖
│   └── src/
│       ├── main.rs               # 修改：注册 GitRepository Manager 到 AppState
│       ├── state.rs               # 修改：AppState 新增 git_repo_manager 字段
│       ├── api.rs                 # 修改：新增 /api/repositories/* 路由；既有 /repos/:id/* 路由处理函数末尾追加 refresh_state 调用
│       └── ... (其他既有模块不变)
└── crates/                       # 新增：4 个 lib crate
    ├── git-repo/                 # 仓库实体抽象 + 状态机 + Manager
    │   ├── Cargo.toml
    │   └── src/lib.rs
    ├── git-discovery/            # 仓库发现 + .gitmodules 解析 + worktree 识别
    │   ├── Cargo.toml
    │   └── src/lib.rs
    ├── git-remote/               # GitRemote / GitRemotes 远程配置模型（含 URL 脱敏）
    │   ├── Cargo.toml
    │   └── src/lib.rs
    └── git-worktree/              # GitWorktree 识别（仅 list，不含 add/remove）
        ├── Cargo.toml
        └── src/lib.rs
```

### 关键设计决策（来自 D6-D13）

- **target-dir 显式声明（D6）**：根 `Cargo.toml` `[workspace]` 段必须声明 `target-dir = "backend/target"`，否则 workspace 默认 `target-dir` 是 workspace root 的 `target/`，导致 `backend/target/release/heimdall` 路径漂移到 `<repo-root>/target/release/heimdall`，破坏 `run-verification.sh`、`scripts/build-dist.ps1`、`scripts/build-dist.sh` 所有断言。
- **profile.release 归属（D6）**：`[profile.release]`（opt-level="z"/lto="thin"/codegen-units=1/strip=true）从 `backend/Cargo.toml` 整体迁移到根 `Cargo.toml`；workspace root 独占 profile，member crate 的 profile 被忽略；`backend/Cargo.toml` 移除 `[profile.release]` 段。
- **Cargo.lock 单一 lockfile（D6）**：删除 `backend/Cargo.lock`，根 `Cargo.lock` 为唯一 lockfile；`git rm backend/Cargo.lock` + `git add Cargo.lock`；更新 `.gitignore`（若 `backend/Cargo.lock` 在 ignore 列表则移除）。
- **VFS watcher 复用 + 多 watcher key（D7）**：复用既有 `VirtualFileSystem::start_watcher`；新增 `WatcherKind` 枚举（`Indexing` / `GitDir`）+ `start_watcher_with_kind(&project_root, kind)` API；watchers HashMap key 改为 `(project_key, WatcherKind)` 复合 key；`GitRepositoryManager::register_project` 调用 `start_watcher_with_kind(root, WatcherKind::GitDir)`；事件 sink 链中根据 path 是否以 `.git/` 开头分发到 `GitRepositoryManager` 的 `on_git_change` 回调。
- **refresh_state 超时/重试/回退（D8，回应用户问题"状态检测，有没有超时重试机制"）**：`refresh_state` 调用 `GitExecutor` 简单命令（rev-parse/branch/remote）超时 15s（沿用 SIMPLE_OP_TIMEOUT）；失败时**不重试**（避免雪崩），**保留旧 state**（避免抖动），记录 warning 日志；VFS notify 会在下次 `.git/` 变化时再次触发 `refresh_state`；定期主动刷新（每 60s）作为 VFS notify 事件丢失的兜底；定期刷新与 VFS notify 触发的刷新通过 `tokio::sync::Mutex` 串行化避免竞态。
- **既有 GitExecutor 方法迁移（D9）**：4 个新 crate 仅定义数据模型 + From 转换 impl，不复用既有 `GitExecutor::op_in_progress`/`worktrees`/`remotes`/`submodules`/`is_git_repo`（跨 crate 调用 pub(crate) 会编译失败）；将这些函数从 `backend/src/git.rs` 迁移到对应 crate 并提升为 `pub`；`op_in_progress` 扩展增加 BISECT_LOG 检测，返回 `Option<GitRepositoryState>`；状态机优先级：Rebasing > Merging > CherryPicking > Reverting > Bisecting > Normal。
- **remote URL 脱敏（D10）**：`GitRemote::fetch_url` / `push_url` 序列化时移除 URL 中的 `user:password@` 部分（脱敏为 `https://github.com/user/repo.git`）；`crates/git-remote/src/sanitize.rs` 实现 `sanitize_url(url: &str) -> String`；原始 URL 不通过任何 API 暴露。
- **.git/ 目录删除/重命名处理（D11）**：VFS notify 检测 `.git/` 目录删除/重命名事件时，`GitRepositoryManager` 移除该 GitRepository 实体（从 Vec 中移除），后续 `GET /api/repositories/:repo_id` 返回 404；不扩展 `GitRepositoryState` 枚举。
- **proposal 文档入库（D12）**：proposal 文档同时复制到仓库内 `docs/proposals/phase-2-vcs-platform/01-git-repo-model-followup.md`（git 追踪），仓库外路径 `<local-workspace>\...` 仅作本地镜像；CI 仅验证仓库内文档存在。
- **性能阈值调整（D13）**：A4 VFS notify 触发状态刷新响应时间阈值改为 < 500ms（含 VFS debounce 100-250ms + reactor 调度 + refresh_state git 命令 ~15ms + API 响应）；A2 单仓库发现 < 100ms 明确为「不含子进程执行时间，仅 Discoverer 函数自身开销」；A8.1 二进制大小阈值改为 < 8MB（与 `run-verification.sh` BIN_SIZE_LIMIT_BYTES 一致）；性能验收取 5 次采样去掉最高最低后取中位数 < 阈值；CI 性能阈值放宽 2x。（归档说明：R3 P2 后当前生效阈值为 < 12MB，见活跃 spec。）

### Crate 间依赖

```text
git-worktree ──┐
git-remote ────┼──> git-repo ──> backend (heimdall-backend)
git-discovery ─┘                      │
   │                                  │
   └─> git-repo (循环依赖禁止：git-discovery 不依赖 git-repo，
                                    通过 trait 抽象或返回 plain data)
```

为避免循环依赖：
- `git-discovery` 返回发现的仓库 plain data（`DiscoveredRepo { root, gitdir, kind }`），不直接构造 `GitRepository`
- `git-repo` 在 `GitRepositoryManager::register_project` 中调用 `git-discovery` 拿到 plain data，再构造 `GitRepository`
- `git-remote`/`git-worktree` 是纯数据模型 + 解析函数，被 `git-repo` 调用填充 `GitRepository` 字段

### 数据模型关系

```text
GitRepositoryManager (HashMap<ProjectId, Vec<Arc<GitRepository>>>)
  └── GitRepository (Arc<Mutex<...>> 或 RwLock，多读单写)
        ├── id: String                    # = SHA-256(root_path) 前 32 hex，全局唯一
        ├── root: PathBuf                  # canonical 后的仓库根路径
        ├── gitdir: PathBuf                # .git 目录绝对路径（支持 linked worktree）
        ├── kind: RepoKind                 # Standard | Bare | WorktreeLinked | Submodule
        ├── state: GitRepositoryState     # NORMAL | MERGING | REBASING | REVERTING | CHERRY_PICKING | BISECTING
        ├── current_branch: Option<GitBranch>
        ├── current_head: Option<String>  # HEAD commit hash（detached HEAD 时分支为 None）
        ├── remotes: Vec<GitRemote>
        ├── branches: Vec<GitBranch>       # 本地 + 远程分支
        ├── worktrees: Vec<GitWorktree>    # 本仓的所有 worktree（仅识别）
        ├── submodules: Vec<SubmoduleRef>  # 子模块引用（path + url + branch）
        └── parent_repo_id: Option<String> # 子模块/worktree 时指向父仓 id

GitRepositoryState (enum)
  ├── Normal
  ├── Merging           # .git/MERGE_HEAD 存在
  ├── Rebasing          # .git/rebase-merge 或 .git/rebase-apply 存在
  ├── Reverting         # .git/REVERT_HEAD 存在
  ├── CherryPicking     # .git/CHERRY_PICK_HEAD 存在
  └── Bisecting         # .git/BISECT_LOG 存在

GitRemote
  ├── name: String                # 如 "origin"
  ├── fetch_url: Option<String>
  └── push_url: Option<String>    # None 时回退到 fetch_url

GitBranch
  ├── name: String                # 全名如 "main" 或 "origin/main"
  ├── hash: String                # 指向的 commit hash
  ├── is_local: bool
  └── is_remote: bool             # 远程跟踪分支

GitWorktree (仅识别，不含 add/remove)
  ├── path: PathBuf               # worktree 工作目录
  ├── head: String                # 当前 HEAD commit
  ├── branch: Option<String>      # 分支名（detached 时 None）
  └── bare: bool

SubmoduleRef (仅识别)
  ├── path: String                # 子模块在父仓中的相对路径
  ├── url: String                 # 子模块远程 URL
  └── branch: Option<String>     # 跟踪分支
```

### 依赖关系

- **3.1.2 项目模型**：`GitRepositoryManager` 通过 `ProjectId` 关联到 `ProjectInfo`；`GitRepositoryDiscoverer` 接收 `ProjectInfo.default_module.content_roots` 作为扫描起点
- **3.1.3 虚拟文件系统**：`GitRepositoryManager` 调用 `VirtualFileSystem::start_watcher` 监听 `.git/` 目录元数据变化
- **3.1.4 进程执行框架**：`GitRepositoryDiscoverer` 与 `GitRepository::refresh_state` 调用 `GitExecutor` 执行 `git rev-parse --show-toplevel`、`git branch -a`、`git remote -v`、`git worktree list --porcelain` 等命令
- **3.1.5 凭证存储**：远程配置查询不直接调用凭证存储（仅读取 `.git/config` 中已配置的 URL；fetch/push 操作在既有 `/repos/:id/fetch` 等路由中已集成凭证）

### 生命周期

- **startup**：`AppState::new_with_config` 构造空的 `GitRepositoryManager::new()`
- **项目打开**：`POST /api/projects` 调用 `git_repo_manager.register_project(&project_info)` → `GitRepositoryDiscoverer::discover(content_roots)` → 创建 `GitRepository` 实体 → 注册到 `HashMap` → 调用 VFS `start_watcher` 监听 `.git/`
- **项目关闭**：`DELETE /api/projects/:id` 调用 `git_repo_manager.unregister_project(&project_id)` → 移除映射 → 调用 VFS `stop_watcher`
- **状态刷新**：关键 git 命令（fetch/pull/push/rebase/merge/checkout/commit/stage）执行后调用 `git_repo_manager.refresh_state(&repo_id)`；VFS notify 触发 `.git/` 变化时调用 `refresh_state`
- **shutdown**：`shutdown` 钩子清理所有 `GitRepository` 实体（VFS shutdown 已处理 watcher）

## Requirement: GitRepository Abstraction

GitRepository 是 Git 仓库的实体抽象，承载 root、gitdir、state、current_branch、remotes、branches、worktrees、submodules 字段，对齐 Rebased `GitRepositoryImpl` 接口（`git4idea/README.md` §2.1）。GitRepositoryManager 是项目级多仓库管理器，维护 `ProjectId → Vec<Arc<GitRepository>>` 映射，提供 register/unregister/refresh/list/get 接口。

### Scenario: A1 GitRepository 实体创建与字段完整

Given 一个本地 Git 仓库目录 `/home/user/my-repo`（含 `.git` 目录）
When 调用 `POST /api/projects` body `{ "path": "/home/user/my-repo" }` 打开项目
Then 内部触发 `GitRepositoryManager::register_project(project_info)`，创建一个 `GitRepository` 实体，字段满足：
- `id` = SHA-256(canonical_root) 前 32 hex（与 `fsutil::project_id` 算法对齐）
- `root` = canonical 后的绝对路径
- `gitdir` = `git rev-parse --absolute-git-dir` 返回的路径
- `kind` = `RepoKind::Standard`（标准 `.git` 目录）
- `state` = `GitRepositoryState::Normal`（无 MERGE_HEAD 等元数据）
- `current_branch` = `Some(GitBranch { name: "<当前分支>", ... })`（detached HEAD 时为 None）
- `current_head` = `Some("<HEAD commit hash>")`
- `remotes` = `Vec<GitRemote>`（含 origin 等已配置 remote）
- `branches` = `Vec<GitBranch>`（本地 + 远程跟踪分支）
- `worktrees` = `Vec<GitWorktree>`（至少含主 worktree）
- `submodules` = `Vec<SubmoduleRef>`（含 `.gitmodules` 中配置的子模块，无则空）

And 调用 `GET /api/repositories?project_id=<project_id>` 返回 200，body 为 JSON 数组，含上述 GitRepository 的序列化形式。

### Scenario: A1.1 GitRepository 序列化字段

When 调用 `GET /api/repositories?project_id=<project_id>` 返回任一 GitRepository JSON
Then JSON 含字段：`id`、`root`、`gitdir`、`kind`、`state`、`current_branch`、`current_head`、`remotes`、`branches`、`worktrees`、`submodules`、`parent_repo_id`
And `kind` 取值为 `"standard"` | `"bare"` | `"worktree_linked"` | `"submodule"` 之一
And `state` 取值为 `"normal"` | `"merging"` | `"rebasing"` | `"reverting"` | `"cherry_picking"` | `"bisecting"` 之一

### Scenario: A1.2 detached HEAD 时 current_branch 为 None

Given 一个 Git 仓库当前处于 detached HEAD 状态（`git checkout <commit-hash>`）
When 调用 `GET /api/repositories?project_id=<project_id>`
Then 返回的 `GitRepository.current_branch` 为 `null`
And `current_head` 为该 commit hash 字符串

## Requirement: Repository Discovery

GitRepositoryDiscoverer 扫描项目内容根，识别 `.git` 目录、bare 仓库、linked worktree、子模块，对齐 Rebased `GitRepositoryDiscoverer` + `GitRootsDetector`（`git4idea/README.md` §2.1.2）。发现过程：扫描内容根 → 检测 `.git` 目录/文件 → `git rev-parse --show-toplevel` 确认仓库边界 → 识别 `.gitmodules` 子模块 → 识别 `git worktree list` 已有 worktree。

### Scenario: A2 单仓库发现

Given 项目目录 `/home/user/my-repo` 是标准 Git 仓库（含 `.git` 目录）
When `GitRepositoryDiscoverer::discover(&[content_root])` 被调用
Then 返回 `Vec<DiscoveredRepo>`，长度为 1，含 `DiscoveredRepo { root: <canonical my-repo>, gitdir: <my-repo>/.git, kind: Standard }`
And Discoverer 函数自身开销 < 100ms（不含 `git rev-parse --show-toplevel` 等子进程执行时间；D13 阈值调整，原表述"不含网络往返"错误——`git rev-parse` 是本地子进程调用，无网络往返，但子进程 fork+exec 在 Windows 上 50-200ms）
And 含子进程的总耗时 < 300ms

### Scenario: A2.1 bare 仓库识别

Given 项目目录 `/home/user/my-bare-repo.git` 是 bare 仓库（无工作树，仅 `.git` 内容）
When `GitRepositoryDiscoverer::discover(&[content_root])` 被调用
Then 返回的 `DiscoveredRepo.kind` = `Bare`
And `gitdir` = canonical 后的仓库路径本身（bare 仓库的 gitdir 即根目录）

### Scenario: A2.2 linked worktree 识别

Given 主仓库 `/home/user/main-repo` 含一个 linked worktree 位于 `/home/user/main-repo-wt`（通过 `git worktree add` 创建，`.git` 是文件而非目录，内容为 `gitdir: <main-repo>/.git/worktrees/<name>`）
When `GitRepositoryDiscoverer::discover(&[<main-repo-wt>])` 被调用
Then 返回的 `DiscoveredRepo.kind` = `WorktreeLinked`
And `gitdir` 解析为 `<main-repo>/.git/worktrees/<name>`

### Scenario: A2.3 子模块识别

Given 父仓 `/home/user/parent-repo` 含子模块 `submodule-a`（`.gitmodules` 配置 `path = "submodule-a"`，`submodule-a/.git` 是文件指向 `<parent-repo>/.git/modules/submodule-a`）
When `GitRepositoryDiscoverer::discover(&[<parent-repo>])` 被调用
Then 返回 `Vec<DiscoveredRepo>` 含父仓 + 子模块两个条目
And 子模块条目的 `kind` = `Submodule`
And `gitdir` 解析为 `<parent-repo>/.git/modules/submodule-a`

### Scenario: A2.4 多内容根多 Git root 识别（非目标——留给后续扩展）

> **非目标**：backend `open_project` 仅传 1 个 content_root（项目根），多内容根场景留给后续 change 扩展。
> `GitRepositoryDiscoverer::discover(&[content_roots])` 已支持多内容根（单测覆盖），但 `register_project_git_repos` 仅传单根。

## Requirement: Repository State

GitRepositoryState 是状态机枚举，对齐 Rebased `GitRepositoryState`（`git4idea/README.md` §2.18）。状态通过检测 `.git/` 目录下的元数据文件确定：`MERGE_HEAD` → Merging、`rebase-merge` 或 `rebase-apply` 目录 → Rebasing、`REVERT_HEAD` → Reverting、`CHERRY_PICK_HEAD` → CherryPicking、`BISECT_LOG` → Bisecting。无上述元数据 → Normal。

### Scenario: A3 状态机检测 MERGING

Given 一个 Git 仓库正在 merge 中（`git merge` 后未 commit，`.git/MERGE_HEAD` 文件存在）
When 调用 `GET /api/repositories/<repo_id>/state`
Then 返回 200，body `{"state": "merging"}`
And 内部 `GitRepository.state` = `GitRepositoryState::Merging`

### Scenario: A3.1 状态机检测 REBASING（rebase-merge）

Given 一个 Git 仓库正在 interactive rebase 中（`.git/rebase-merge/` 目录存在）
When 调用 `GET /api/repositories/<repo_id>/state`
Then 返回 200，body `{"state": "rebasing"}`

### Scenario: A3.2 状态机检测 REBASING（rebase-apply）

Given 一个 Git 仓库正在 apply rebase 中（`.git/rebase-apply/` 目录存在，如 `git pull --rebase` 冲突）
When 调用 `GET /api/repositories/<repo_id>/state`
Then 返回 200，body `{"state": "rebasing"}`

### Scenario: A3.3 状态机检测 CHERRY_PICKING

Given 一个 Git 仓库正在 cherry-pick 中（`.git/CHERRY_PICK_HEAD` 文件存在）
When 调用 `GET /api/repositories/<repo_id>/state`
Then 返回 200，body `{"state": "cherry_picking"}`

### Scenario: A3.4 状态机检测 REVERTING

Given 一个 Git 仓库正在 revert 中（`.git/REVERT_HEAD` 文件存在）
When 调用 `GET /api/repositories/<repo_id>/state`
Then 返回 200，body `{"state": "reverting"}`

### Scenario: A3.5 状态机检测 BISECTING

Given 一个 Git 仓库正在 bisect 中（`.git/BISECT_LOG` 文件存在）
When 调用 `GET /api/repositories/<repo_id>/state`
Then 返回 200，body `{"state": "bisecting"}`

### Scenario: A3.6 状态机 Normal 默认

Given 一个 Git 仓库无任何进行中操作（`.git/` 下无 MERGE_HEAD / rebase-merge / rebase-apply / REVERT_HEAD / CHERRY_PICK_HEAD / BISECT_LOG）
When 调用 `GET /api/repositories/<repo_id>/state`
Then 返回 200，body `{"state": "normal"}`

### Scenario: A3.7 多状态文件并存时按优先级（D9）

Given 一个 Git 仓库同时存在多个状态文件（罕见但理论可能，如 rebase 过程中触发 merge）：`.git/MERGE_HEAD` 与 `.git/rebase-merge/` 同时存在
When 调用 `GET /api/repositories/<repo_id>/state`
Then 返回 200，body `{"state": "rebasing"}`（按优先级 Rebasing > Merging > CherryPicking > Reverting > Bisecting > Normal，D9 状态机优先级）
And 内部 `detect_state(gitdir)` 按优先级顺序检测状态文件，返回首个匹配的状态

### Scenario: A3.8 refresh_state 失败时保留旧 state（D8，回应用户问题"状态检测，有没有超时重试机制"）

Given 一个已注册的 GitRepository，state 为 Normal
When `refresh_state` 被调用（VFS notify 触发或关键命令后主动刷新或定期刷新），但内部 `git rev-parse` 等命令超时（>15s SIMPLE_OP_TIMEOUT）或执行失败
Then `refresh_state` **不重试**（避免雪崩）
And `GitRepository.state` **保留旧值**（Normal，避免抖动）
And 记录 warning 日志（"refresh_state 失败：<error>，保留旧 state"）
And VFS notify 会在下次 `.git/` 变化时再次触发 `refresh_state`
And 定期主动刷新（每 60s）作为兜底
And 后续 `GET /api/repositories/<repo_id>/state` 返回旧 state（`{"state": "normal"}`）

### Scenario: A3.9 BISECT_LOG 检测 Bisecting 状态（D9 扩展）

Given 一个 Git 仓库正在 bisect 中（`.git/BISECT_LOG` 文件存在）
When 调用 `GET /api/repositories/<repo_id>/state`
Then 返回 200，body `{"state": "bisecting"}`
And 内部 `detect_state` 函数检测 `.git/BISECT_LOG` 存在，返回 `GitRepositoryState::Bisecting`
And 既有 `GitExecutor::op_in_progress` 已扩展增加 BISECT_LOG 检测（从 `backend/src/git.rs` 迁移到 `crates/git-repo` 并扩展）

## Requirement: Repository Change Listening

GitRepositoryManager 通过 VFS notify 监听 `.git/` 目录元数据变化 + 关键 git 命令执行后主动刷新，对齐 proposal §7.2 缓解策略「文件系统监听 + 关键命令后主动刷新双保险」。

### Scenario: A4 VFS notify 触发状态刷新

Given 一个已注册的 GitRepository，状态为 Normal
When 外部进程在 `.git/` 目录创建 `MERGE_HEAD` 文件（如外部终端执行 `git merge <branch>` 触发冲突）
Then VFS notify watcher 检测到 `.git/MERGE_HEAD` 创建事件（复用既有 `VirtualFileSystem::start_watcher`，通过 `WatcherKind::GitDir` 复合 key 与 IndexingService watcher 共存）
And `GitRepositoryManager` 收到 VFS 回调（事件 sink 链中过滤 `.git/` 路径前缀事件），调用 `GitRepository::refresh_state`
And `GitRepository.state` 更新为 `Merging`
And 后续 `GET /api/repositories/<repo_id>/state` 返回 `{"state": "merging"}`
And 状态变化响应时间 < 500ms（从文件创建到 API 反映；含 VFS debounce 100-250ms + reactor 调度 + refresh_state git 命令 ~15ms + API 响应；D13 阈值调整，原 < 200ms 与 VFS debounce 物理冲突）

### Scenario: A4.1 关键命令后主动刷新

Given 一个已注册的 GitRepository，状态为 Normal
When 用户通过既有 `/repos/:id/pull` 路由执行 `git pull` 触发 rebase 冲突
Then `git pull` 执行后，`GitRepositoryManager::refresh_state(&repo_id)` 被调用
And `GitRepository.state` 更新为 `Rebasing`
And 后续 `GET /api/repositories/<repo_id>/state` 返回 `{"state": "rebasing"}`

### Scenario: A4.2 多仓库状态独立刷新

Given 一个项目含 2 个 GitRepository（repo-a、repo-b），repo-a 处于 Merging，repo-b 处于 Normal
When repo-b 的 `.git/MERGE_HEAD` 被创建
Then 仅 repo-b 的 state 更新为 `Merging`
And repo-a 的 state 保持 `Merging` 不变

### Scenario: A4.3 .git/ 目录被整体删除（D11）

Given 一个已注册的 GitRepository
When 外部进程执行 `rm -rf .git/` 删除整个 `.git` 目录
Then VFS notify 检测到 `.git/` 目录删除事件（事件 path == `.git` 且 kind == Remove）
And `GitRepositoryManager::on_git_change` 调用 `unregister_repo(repo_id)`，从 Vec 中移除该 GitRepository 实体
And 后续 `GET /api/repositories/<repo_id>` 返回 404（实体不存在）
And 后续 `GET /api/repositories/<repo_id>/state` 返回 404
And 不扩展 `GitRepositoryState` 枚举（不新增 Missing 变体，避免状态机膨胀）

### Scenario: A4.4 VFS notify watcher 启动失败降级

Given 一个项目打开时，VFS notify watcher 启动失败（如 inotify 资源耗尽 / ReadDirectoryChangesW 失败 / 权限不足）
When `GitRepositoryManager::register_project` 调用 `start_watcher_with_kind(root, WatcherKind::GitDir)` 返回 Err
Then `GitRepositoryManager` 记录 warning 日志（"VFS GitDir watcher 启动失败，降级到仅关键命令后主动刷新"）
And 不阻塞项目打开（项目仍注册到 HashMap，GitRepository 实体仍创建）
And `GitRepository.state` 仅依赖关键命令后主动刷新（D3 第二保险）与定期主动刷新（每 60s）作为兜底
And 后续 `GET /api/repositories/<repo_id>/state` 仍可返回（基于上次刷新的 state 或 Normal 默认值）

### Scenario: A4.5 VFS notify 事件丢失兜底（定期主动刷新）

Given 一个已注册的 GitRepository，VFS notify watcher 正常运行
When 系统级事件丢失（如 inotify 队列溢出）导致 `.git/MERGE_HEAD` 创建事件未触发 VFS 回调
And `GitRepository.state` 仍为 Normal（未刷新）
Then `GitRepositoryManager` 的定期主动刷新任务（每 60s）遍历所有 GitRepository 调用 `refresh_state`
And 60s 内 `GitRepository.state` 更新为 `Merging`（与实际 `.git/MERGE_HEAD` 一致）
And 后续 `GET /api/repositories/<repo_id>/state` 返回 `{"state": "merging"}`
And 定期刷新与 VFS notify 触发的刷新通过 `tokio::sync::Mutex` 串行化避免竞态

## Requirement: Multi-Repo Manager

GitRepositoryManager 维护 `HashMap<ProjectId, Vec<Arc<GitRepository>>>` 多仓库映射，对齐 Rebased `GitRepositoryManager`（`git4idea/README.md` §2.1.1）。一个项目可含多个 Git root（多内容根 + 子模块 + linked worktree），每个 Git root 对应一个独立 GitRepository。

### Scenario: A5 多仓库映射 + 子模块识别

Given 一个项目 `/home/user/parent-repo` 含 1 个子模块 `submodule-a`
When 调用 `POST /api/projects` body `{ "path": "/home/user/parent-repo" }` 打开项目
Then 内部 `GitRepositoryManager::register_project` 注册 2 个 GitRepository：
- 父仓：`root = <parent-repo>`，`kind = Standard`，`parent_repo_id = None`
- 子模块：`root = <parent-repo>/submodule-a`，`kind = Submodule`，`parent_repo_id = Some(<父仓 id>)`
And 调用 `GET /api/repositories?project_id=<project_id>` 返回 200，body 为长度 2 的 JSON 数组

### Scenario: A5.1 文件路径归属查询

Given 一个项目含 2 个 GitRepository，root 分别为 `/home/user/proj/repo-a` 和 `/home/user/proj/repo-b`
When 调用 `GitRepositoryManager::find_repo_for_path(&project_id, &"/home/user/proj/repo-a/src/main.rs")`
Then 返回 `Some(Arc<GitRepository>)`，指向 repo-a 实体

### Scenario: A5.2 项目关闭时清理映射

Given 一个已注册的项目含 2 个 GitRepository
When 调用 `DELETE /api/projects/<project_id>` 关闭项目
Then `GitRepositoryManager::unregister_project(&project_id)` 被调用
And `HashMap` 中该 `project_id` 对应的 entry 被移除
And 后续 `GET /api/repositories?project_id=<project_id>` 返回 404（项目未打开）
And VFS watcher 对该项目的 `.git/` 监听被停止

## Requirement: Remote Config

GitRemote / GitRemotes 远程配置模型，对齐 Rebased `GitRemote` / `GitRemotes`（`git4idea/README.md` §2.9）。从 `.git/config` 解析 `[remote "origin"]` 段的 `url` 与 `pushurl`，构造 `GitRemote` 实体。

### Scenario: A6 远程配置可见

Given 一个 Git 仓库已配置 `origin` remote（`git remote add origin https://github.com/user/repo.git`）
When 调用 `GET /api/repositories/<repo_id>/remotes`
Then 返回 200，body 为 JSON 数组，含至少一个 `GitRemote` 对象：
- `name` = `"origin"`
- `fetch_url` = `"https://github.com/user/repo.git"`
- `push_url` = `"https://github.com/user/repo.git"`（未单独配置 pushurl 时回退到 fetch_url）

### Scenario: A6.1 多 remote 配置

Given 一个 Git 仓库同时配置 `origin` 和 `upstream` 两个 remote
When 调用 `GET /api/repositories/<repo_id>/remotes`
Then 返回的 JSON 数组长度为 2
And 数组中含 `name = "origin"` 和 `name = "upstream"` 两个 GitRemote 对象

### Scenario: A6.2 无 remote 时返回空数组

Given 一个新初始化的 Git 仓库（`git init` 后未配置任何 remote）
When 调用 `GET /api/repositories/<repo_id>/remotes`
Then 返回 200，body 为空 JSON 数组 `[]`

### Scenario: A6.3 remote URL 含敏感信息脱敏（D10）

Given 一个 Git 仓库的 `.git/config` 中 `origin` remote URL 含凭证信息（如 `https://user:ghp_xxx@github.com/user/repo.git`）
When 调用 `GET /api/repositories/<repo_id>/remotes`
Then 返回 200，body 中 `origin` remote 的 `fetch_url` = `"https://github.com/user/repo.git"`（移除 `user:password@` 部分，D10 脱敏）
And `push_url` 同样脱敏
And 原始含凭证 URL 不通过任何 API 暴露
And 内部 `crates/git-remote/src/sanitize.rs` 的 `sanitize_url` 函数识别 `://user:pass@host` 模式并移除 `user:pass@`

### Scenario: A6.4 fetch_url 为 None 时序列化为 null（非目标——git 不支持理论边界）

> **非目标**：git CLI 不允许无 url 的 remote（`git remote add origin ""` 被拒绝），
> `git remote -v` 对 `url=""` 的 remote 不输出 `(fetch)`/`(push)` 标记，`parse_remotes` 无法识别。
> A6.4 为 git 不支持的理论边界，跳过 E2E 验证。`GitRemote::new` 对 `None` URL 的处理由单测覆盖。

## Requirement: Worktree Recognition

GitWorktree 仅识别既有 worktree（通过 `git worktree list --porcelain` 解析），不实现 add/remove 操作，对齐 proposal §1.3 排除分支操作 UI（操作 UI 留给 3.4.4）。每个 linked worktree 在 GitRepositoryManager 中作为独立 GitRepository 实体识别（kind = WorktreeLinked）。

### Scenario: A7 Worktree 仅识别

Given 主仓库 `/home/user/main-repo` 含 1 个 linked worktree `/home/user/main-repo-wt`
When 调用 `POST /api/projects` body `{ "path": "/home/user/main-repo" }` 打开项目
Then `GitRepositoryManager::register_project` 注册的 GitRepository 中，主仓的 `worktrees` 字段含 2 个 GitWorktree（主 worktree + linked worktree）
And 调用 `GET /api/repositories?project_id=<project_id>` 返回主仓实体，其 `worktrees` 数组长度为 2
And 调用 `GET /api/repositories/<repo_id>/worktrees` 返回该 worktree 列表

### Scenario: A7.1 不实现 worktree add/remove

When 检查 `api.rs` 路由表
Then 不存在 `POST /api/repositories/:id/worktrees` 路由（add 操作）
And 不存在 `DELETE /api/repositories/:id/worktrees/:name` 路由（remove 操作）
And 仅存在 `GET /api/repositories/:id/worktrees` 路由（list 识别）

## Requirement: Cargo Workspace Layout

根 `Cargo.toml` 声明 workspace，对齐 proposal §4.1 crate 拆分建议。workspace members 含 `backend/` + 4 个新 crate；workspace 共享 `Cargo.lock`；4 个新 crate 间依赖关系明确无循环。

### Scenario: A8 Cargo workspace 配置

When 检查仓库根 `Cargo.toml`
Then 文件含 `[workspace]` 段，`members` 字段含 `"backend"`、`"crates/git-repo"`、`"crates/git-discovery"`、`"crates/git-remote"`、`"crates/git-worktree"` 五项
And `[workspace.package]` 段定义共享的 `version`、`edition`、`license`、`repository`
And `[workspace.dependencies]` 段可选定义共享依赖（如 `serde`、`tokio`）

### Scenario: A8.1 cargo build --manifest-path 向后兼容

When 执行 `cargo build --release --manifest-path backend/Cargo.toml`
Then 构建成功，退出码 0
And 二进制产出位于 `backend/target/release/heimdall.exe`（Windows）或 `backend/target/release/heimdall`（Unix）（依赖根 `Cargo.toml` `[workspace] target-dir = "backend/target"` 显式声明，D6）
And 二进制大小 < 8MB（与 `run-verification.sh` BIN_SIZE_LIMIT_BYTES 一致，D13 阈值调整；真实 `stat` 二进制大小，禁止用 `cargo build --dry-run` 静态断言）（归档说明：本行 8MB 为归档时的历史验收值，保留以反映当时证据；R3 P2 后当前生效阈值已统一为 < 12MB，见活跃 spec `docs/comet/specs/git-repo-model/spec.md` A8.1 与 `run-verification.sh` / `scripts/run-verification.ps1` / `frontend/tests/git-repo-model.mjs`）
And 既有 `run-verification.sh`、`scripts/build-dist.ps1`、`scripts/build-dist.sh`、`githooks/pre-commit` 中所有 `backend/Cargo.toml` 与 `backend/target/` 路径引用保持有效
And 既有 `backend/Cargo.lock` 已删除，根 `Cargo.lock` 为唯一 lockfile

### Scenario: A8.2 crate 间依赖无循环

When 检查 4 个新 crate 的 `Cargo.toml` `[dependencies]` 段
Then `crates/git-repo/Cargo.toml` 依赖 `git-discovery`、`git-remote`、`git-worktree`（path 依赖）
And `crates/git-discovery/Cargo.toml` 不依赖 `git-repo`（仅依赖 `git-remote`/`git-worktree` 的纯数据模型，或通过 plain data 解耦）
And `crates/git-remote/Cargo.toml` 不依赖其他 3 个 crate（纯数据模型 + 解析）
And `crates/git-worktree/Cargo.toml` 不依赖其他 3 个 crate（纯数据模型 + 解析）

## Requirement: Cross-Platform Path Handling

跨平台路径处理，对齐 proposal §4.5。Windows 路径含盘符、反斜杠、大小写不敏感；Unix 路径含符号链接。所有路径比较在 `canonicalize` 后进行；Windows 用 `dunce::canonicalize` 处理 UNC 路径。

### Scenario: A9 Windows 路径大小写不敏感

Given Windows 系统，一个 Git 仓库位于 `C:\Users\User\MyRepo`
When `GitRepositoryDiscoverer::discover(&["C:\\users\\user\\myrepo"])` 被调用（路径大小写不同）
Then `DiscoveredRepo.root` = `C:\Users\User\MyRepo`（canonical 后的大小写）
And 后续 `find_repo_for_path("C:/users/user/myrepo/src/main.rs")` 能命中该仓库

### Scenario: A9.1 Unix 符号链接处理

Given Unix 系统，`/home/user/my-repo-link` 是 `/home/user/my-repo` 的符号链接
When `GitRepositoryDiscoverer::discover(&["/home/user/my-repo-link"])` 被调用
Then `DiscoveredRepo.root` = `/home/user/my-repo`（canonical 解析符号链接）
And `gitdir` = `/home/user/my-repo/.git`

### Scenario: A9.2 Windows 长路径支持

Given Windows 系统，一个 Git 仓库位于长路径 `C:\Very\Long\Path\...\MyRepo`（超过 260 字符）
When `GitRepositoryDiscoverer::discover` 被调用
Then 能正确发现仓库（使用 `\\?\` 前缀或 `dunce` 处理 UNC 路径）

## Requirement: Proposal Followup Document

在 proposal 所在目录生成新 proposal 文档，记录本 change 实施后的设计决策、与原 proposal 01 的差异、后续 change 拆分建议，对齐用户决策 D2。

### Scenario: A10 Proposal 文档输出（D12 入库策略）

When Build 阶段完成
Then 仓库内文件 `docs/proposals/phase-2-vcs-platform/01-git-repo-model-followup.md` 存在（git 追踪，CI 验证）
And 仓库外镜像文件 `<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-2-vcs-platform\01-git-repo-model-followup.md` 存在（本地镜像，CI 不验证）
And 文件内容非空（> 1KB）
And 内容含以下章节：
- 「实施决策回顾」：记录 D1-D13 十三项决策
- 「与原 proposal 01 的差异」：记录 crate 拆分方式、UI 集成范围、状态检测策略、URL 脱敏、性能阈值调整等与原 proposal 的差异
- 「后续 change 拆分建议」：建议 3.3.2 变更跟踪、3.4.1 Git4Idea 命令框架、3.4.2 Git Log 集成等下游 change 如何复用本 change 的 GitRepository 抽象
- 「API 路由策略」：记录既有 `/repos/:id/*` 与新增 `/api/repositories/*` 的兼容策略，建议后续 change 逐步迁移
- 「P0/P1 审视修复回顾」：记录 4 维度并行审视发现的 8 项 P0 阻塞问题与全部 P1 问题的修复方式

## References

- Rebased 原仓库 `plugins/git4idea/backend/src/repo/GitRepositoryImpl.kt` — GitRepository 实体实现参考
- Rebased 原仓库 `plugins/git4idea/backend/src/repo/GitRepositoryManager.java` — 多仓库管理器参考
- Rebased 原仓库 `plugins/git4idea/backend/src/repo/GitRepositoryDiscoverer.java` — 仓库发现器参考
- Rebased 原仓库 `plugins/git4idea/backend/src/status/GitRepositoryStateProvider.kt` — 状态机检测参考
- Rebased 原仓库 `plugins/git4idea/backend/src/remote/` — GitRemote / GitRemotes 参考
- Rebased 原仓库 `plugins/git4idea/backend/src/roots/GitRootsDetector.kt`、`GitVcsRootChecker.java` — 根检测参考
- Rebased 原仓库 `plugins/git4idea/backend/src/workingTrees/` — GitWorktree 参考
- Rebased 原仓库 `plugins/git4idea/shared/src/com/intellij/vcs/git/repo/` — GitHash / GitRepositoryModel / GitRepositoryState 共享模型参考
- Heimdall `backend/src/process/git_executor.rs` — 既有 GitExecutor，本 change 复用
- Heimdall `backend/src/vfs/mod.rs` — 既有 VFS notify watcher，本 change 复用监听 `.git/`
- Heimdall `backend/src/project/` — 既有项目模型，本 change 通过 ProjectId 关联

## Risks

- **仓库状态检测的实时性**：`.git` 元数据变化若不及时反映，会导致提交流误判 rebase 状态。缓解：VFS notify + 关键命令后主动刷新双保险（D3）。
- **多仓库边界识别错误**：子模块与父仓的边界混淆会导致文件归属错误。缓解：子模块边界用 `git rev-parse --show-toplevel` 明确，不依赖路径启发式（A2.3）。
- **跨平台路径处理**：Windows 路径分隔符与大小写问题可能导致仓库发现失败。缓解：使用 Rust 的 `std::path::Path` 处理跨平台路径，canonicalize 后比较（A9）。
- **bare 仓库与 worktree 兼容**：非标准 `.git` 目录格式需特殊处理。缓解：bare 仓库与 worktree 格式单独测试，参考 Rebased 原仓库的 `GitRepositoryDiscoverer` 实现（A2.1, A2.2）。
- **Cargo workspace 重构破坏向后兼容**：workspace 重构可能破坏 `cargo build --manifest-path backend/Cargo.toml` 等命令。缓解：保持 `backend/Cargo.toml` 为 workspace member，二进制路径不变（A8.1）。

## Non-goals

- Git 命令执行框架本身（已在 3.1.4 进程执行框架实现，本 change 复用 `GitExecutor`）
- Git 变更跟踪与 `git status` porcelain 解析（留给 3.3.2）
- Diff 与 Log 功能（留给 3.3.3 与 3.3.4）
- 分支操作 UI、仓库状态栏 UI、多仓库切换 UI（留给 3.4.4 / 后续 UI change）
- Worktree add/remove 命令实现（仅识别已有 worktree；操作 UI 留给 3.4.4）
- 子模块 add/remove 命令实现（仅识别既有 `.gitmodules` 配置的子模块）
- remote add/remove/rename 命令实现（仅识别既有 remote；操作命令已在既有 `/repos/:id/remotes` POST/DELETE 路由实现，本 change 不重复实现）
- 托管平台识别（GitHub/GitLab/Gitee 等 URL 分类，留给后续 change）
- GitRepository 状态变化事件广播机制（subscribe/notify 接口，留给下游 change 3.4.1 Git4Idea 命令框架）
- 既有 `/repos/:id/*` MVP 路由的接口签名与响应结构变更（保持向后兼容；本 change 允许在该路由处理函数末尾追加 `refresh_state` 调用，best-effort，不改变响应结构）

## 分支覆盖矩阵

按 `docs/verification-matrix.md` 模板，每个 Scenario 标注实际覆盖的分支：

| Scenario | 模式开关 | 成功 | 失败 | 边界 | UI | 生命周期 | 并发 |
|---|---|---|---|---|---|---|---|
| A1 | 启用 | ✓ | — | — | — | startup | — |
| A1.1 | 启用 | ✓ | — | — | — | — | — |
| A1.2 | 启用 | ✓ | — | detached HEAD | — | — | — |
| A2 | 启用 | ✓ | — | — | — | — | — |
| A2.1 | 启用 | — | — | bare | — | — | — |
| A2.2 | 启用 | — | — | worktree-linked | — | — | — |
| A2.3 | 启用 | — | — | submodule | — | — | — |
| A2.4 | 启用 | — | — | 多内容根 | — | — | — |
| A3-A3.9 | 启用/禁用 | ✓ | refresh_state 失败 | 多状态并存 | — | — | — |
| A4 | 启用 | ✓ notify 触发 | watcher 启动失败 | — | — | — | VFS+定期刷新竞态 |
| A4.1 | 启用 | ✓ 关键命令后 | — | — | — | — | — |
| A4.2 | 启用 | ✓ | — | — | — | — | 多仓库独立 |
| A4.3 | 启用 | — | .git 删除 | — | — | — | — |
| A4.4 | 禁用 watcher | ✓ 降级 | watcher 失败 | — | — | — | — |
| A4.5 | 启用 | ✓ 定期刷新 | — | 事件丢失 | — | — | — |
| A5/A5.1/A5.2 | 启用 | ✓ | — | 多仓库/子模块 | — | 项目打开/关闭 | — |
| A6/A6.1-A6.4 | 启用 | ✓ | — | URL 脱敏/None/特殊字符 | — | — | — |
| A7/A7.1 | 启用 | ✓ | — | worktree 已删除 | — | — | — |
| A8/A8.1/A8.2 | 启用 | ✓ | 编译失败 | — | — | — | — |
| A9/A9.1/A9.2 | 启用 | ✓ | — | Windows 大小写/Unix 符号链接/长路径 | — | — | — |
| A10 | — | ✓ | — | — | — | Build 末尾 | — |

## 单元测试清单

按 4 个 crate 组织，覆盖率目标 ≥ 80%（用 `cargo llvm-cov --workspace` 测量）：

### crates/git-repo
- `GitRepository::new` 构造与字段完整性
- `GitRepository` 序列化/反序列化（serde JSON）
- `GitRepositoryState` 状态机 6 种转换（Normal/Merging/Rebasing/Reverting/CherryPicking/Bisecting）
- `detect_state(gitdir)` 检测 6 种状态文件 + 多状态并存优先级
- `GitRepositoryManager::register_project` / `unregister_project` / `refresh_state` / `list` / `get` / `find_repo_for_path`
- `refresh_state` 失败时保留旧 state（A3.8）
- `unregister_project` 取消正在执行的 `refresh_state`（CancellationToken）

### crates/git-discovery
- `discover(content_roots)` 4 种 kind（Standard/Bare/WorktreeLinked/Submodule）
- 多内容根多 Git root 识别（A2.4）
- `.gitmodules` 解析（fixture 字符串硬编码）
- `git worktree list --porcelain` 解析（fixture 字符串硬编码）
- 嵌套子模块递归深度限制（max 10）
- 空 .git 目录（git init 未 commit）识别
- .git 文件指向不存在路径跳过

### crates/git-remote
- `parse_remotes(stdout)` 解析多 remote
- `sanitize_url` URL 脱敏（移除 `user:password@`）
- fetch_url 为 None 时序列化为 null
- push_url 缺失时回退到 fetch_url（若 fetch_url 有值）
- `From<RemoteInfo> for GitRemote` 转换 impl

### crates/git-worktree
- `parse_worktree_list_porcelain(stdout)` 解析（含 bare/detached 边界）
- worktree 路径已删除时跳过
- `From<WorktreeEntry> for GitWorktree` 转换 impl

### 跨平台单测
- `#[cfg(windows)] #[test]` Windows 路径大小写不敏感（A9）
- `#[cfg(windows)] #[test]` Windows 长路径 `\\?\` 前缀处理（A9.2）
- `#[cfg(windows)] #[test]` `dunce::canonicalize` 不含 `\\?\` 前缀
- `#[cfg(unix)] #[test]` Unix 符号链接 canonicalize（A9.1）
- CI matrix 含 windows + unix runner 分别执行平台专属断言

## 性能验收策略

- **采样方式**：每个性能验收取 5 次采样，去掉最高最低后取中位数 < 阈值
- **CI vs 本地**：CI 性能阈值放宽 2x（如 CI A4 < 1000ms，本地 < 500ms；CI A2 < 600ms，本地 < 300ms）
- **debug_send_event 模式**：A4 单测用 `Vfs::debug_send_event(Path::new(".git/MERGE_HEAD"))` 注入事件绕过 debounce，断言 `refresh_state` 被调用 + state 更新；E2E 用真实文件创建 + sleep 等待 notify

## 向后兼容验证

- `grep -rn "app_state\." frontend/tests/` 列出依赖 AppState 字段的测试，确认新增 `git_repo_manager` 字段不影响（AppState 不 impl Serialize，仅内存状态）
- `cargo test --release` 既有单测全绿
- `run-verification.sh` 既有 35 个 E2E 套件全绿（特别是 `settings-general-test.mjs`、`project-model-test.mjs`、`vfs-test.mjs`）
- 既有 `/repos/:id/status`、`/repos/:id/branches`、`/repos/:id/fetch` 等路由的响应 JSON 字段不变（字段名/类型/顺序）
- `cargo build --release --manifest-path backend/Cargo.toml` 仍产出 `backend/target/release/heimdall`（依赖 `target-dir = "backend/target"` 显式声明）

## 孤儿测试防护（P0）

- Build 阶段必须执行 `grep git-repo-model run-verification.sh`，返回 ≥ 1 行确认 `frontend/tests/git-repo-model.mjs` 已接入 run-verification.sh 全量入口
- 返回 0 行视为 P0 阻塞，不得归档
- `frontend/tests/git-repo-model.mjs` 用 180s timeout（含状态机 7 个 scenario + 多仓库发现 + worktree 识别 + 跨平台 fixture 创建耗时）
- 在 `run-verification.sh` 第 97 行 `coverage-gap-test.mjs` 之后追加 `timeout 180s node tests/git-repo-model.mjs`

## 静态断言盲区防护

- A8/A8.1/A8.2 验收必须真实执行 `cargo build --release --manifest-path backend/Cargo.toml` + `stat` 二进制大小 + `cargo tree --workspace --no-dedupe -e features` 验证无循环依赖
- 禁止用 `cargo build --dry-run` 或 TOML 字符串 includes 静态断言 Cargo.toml 内容
- A2.3 子模块识别：单测用 `tempdir` 创建 `parent/.git/modules/submodule-a/` + `parent/submodule-a/.git` 文件（内容 `gitdir: ../../.git/modules/submodule-a`），用 `fs::read_to_string` 解析后断言路径；E2E 用真实 `git submodule add` 创建 fixture
- A4 VFS notify：单测用 `Vfs::debug_send_event` 注入事件 + 断言 `refresh_state` 被调用；E2E 真实 `fs::write(.git/MERGE_HEAD, ...)` + sleep 等待 notify；两层都过才不算静态断言盲区
- A6 GitRemote 解析：单测解析 `[remote "origin"]\n url = ...\n pushurl = ...` 字符串 + 断言 GitRemote 结构体；E2E 真实 `git remote add origin <url>` + GET /remotes 断言 JSON 字段
