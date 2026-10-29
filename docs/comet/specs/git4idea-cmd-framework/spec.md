# Git4Idea 命令框架与 Git Log 集成（Git4Idea Command Framework + Git Log Integration）完整目标规格

## 概述

本 capability 为 Heimdall VCS 平台抽象层建立 Git4Idea 命令框架与 Git Log 集成（T0: 3.4.1 + 3.4.2），对齐 Rebased 项目 git4idea 插件的 `GitCommandExecutor` / `GitLogProvider` 抽象（`analysis/git4idea/README.md` §2.1 仓库管理、§2.5 Git Log；`analysis/platform-vcs/README.md` VCS 平台抽象层）。它定义命令执行 trait（`GitCommandRunnerExt`，扩展 `GitCommandRunner` 增加 `log_stream` 流式读取）、Git Log 生产实现（`GitLogProvider`，实现 `VcsLogProvider` trait）、`/api/repositories/:repo_id/log` + `/api/repositories/:repo_id/head` 路由迁移，复用已归档 `git-repo-model`（3.3.1）的 `GitRepository` 实体与 `GitRepositoryManager`，替换 `vcslog-framework`（3.3.4）的 `MockVcsLogProvider` 为生产 `GitLogProvider`，为后续 3.4.3 提交工作流、3.4.9 文件历史与 Annotate 提供命令执行基座与 Log 数据源。

Heimdall 仅支持 Git，故裁剪 IntelliJ 的多 VCS 抽象（AbstractVcs）、VcsRootChecker 多态、命令编排框架（命令队列/事务/回滚），保留 `GitCommandRunnerExt` trait（依赖反转，仅 `log_stream`）+ `GitLogProvider` 生产实现 + log/head 路由迁移，以 Rust workspace 多 crate 模式组织。**本 change 不实现 `GitCommandExecutor` 包装器**（dead code，写操作后 refresh_state 由既有 `refresh_state_after_command` 等价覆盖，接线会引入持写锁 await 阻塞读端点 P0 回归，详见 R2 审查）。

## 架构

### Workspace 布局

```text
<repo-root>/
├── Cargo.toml                    # 修改：[workspace] members 增加 "crates/git-cmd"
├── backend/                      # 既有：主 bin crate heimdall-backend
│   ├── Cargo.toml                # 修改：新增 git-cmd path 依赖
│   └── src/
│       ├── main.rs               # 修改：AppState 注入 GitLogProvider 替换 MockVcsLogProvider
│       ├── state.rs              # 修改：vcslog_provider 字段注入 GitLogProvider
│       ├── api.rs                # 修改：新增 /api/repositories/:repo_id/log + /head 路由；既有 /repos/:id/log + /head 加 Deprecation header
│       ├── git.rs                # 修改：log 方法内部调用 spawn_log_stream + parse_log_stream 流式收集（D6）
│       ├── git_cmd_adapter.rs    # 新增：impl GitCommandRunnerExt for GitExecutor
│       └── ... (其他既有模块不变)
└── crates/                       # 新增：git-cmd crate
    └── git-cmd/                  # GitCommandRunnerExt trait + LogCommitEntry（GitLogProvider 在 backend）
        ├── Cargo.toml            # 依赖 git-repo + async-trait + tokio（流式）+ futures + serde
        └── src/
            └── lib.rs            # GitCommandRunnerExt trait（仅 log_stream）+ LogCommitEntry struct
```

### Crate 间依赖

```text
git-cmd ──> git-repo（GitRepository + GitCommandRunner trait）
  │
  └─> VcsLogProvider trait（通过 backend 传递 trait 对象，不直接依赖 backend crate）
       │
       └─> backend (heimdall-backend) ──> git-cmd（注入 GitLogProvider + impl GitCommandRunnerExt）
                                         └─> git-repo（既有依赖）
```

为避免循环依赖：
- `git-cmd` 依赖 `git-repo`（`GitRepository` 类型 + `GitCommandRunner` trait）
- `git-cmd` 定义 `GitCommandRunnerExt` trait（仅 `log_stream`），backend `GitExecutor` 实现该 trait（`backend/src/git_cmd_adapter.rs`）
- `GitLogProvider` 定义在 `backend/src/git_log_provider.rs`（实现 `VcsLogProvider` trait），`VcsLogProvider` trait 定义在 backend `vcslog/api/provider.rs`——`GitLogProvider` 在 backend 侧实现，trait 对象 `Arc<dyn VcsLogProvider>` 在 backend 构造注入 AppState。**方案 A**：`GitLogProvider` struct + `impl VcsLogProvider for GitLogProvider` 均在 backend 侧（`backend/src/git_log_provider.rs`），`git-cmd` 仅提供 `GitCommandRunnerExt` trait + `LogCommitEntry` struct，不依赖 backend。

### 关键设计决策（来自 D1-D9）

- **D1 代码组织**：新建 `crates/git-cmd/` crate，内含 `GitCommandRunnerExt` trait（仅 `log_stream`）+ `LogCommitEntry`，**不实现 `GitCommandExecutor` 包装器**（写操作后 refresh_state 由既有 `refresh_state_after_command` 覆盖，23 处写路由末尾调用）。理由：与 `git-repo`/`git-discovery`/`git-remote`/`git-worktree` 同级 crate，边界清晰。
- **D2 GitCommandRunnerExt trait——依赖反转**：`GitCommandRunnerExt` trait 仅定义 `log_stream` 方法（依赖反转，`git-cmd` 不依赖 backend）。写操作方法未纳入 trait（生产路径直接调 `GitExecutor` 固有方法，避免双重实现）。backend `GitExecutor` 实现 `log_stream`（`backend/src/git_cmd_adapter.rs`）。理由：`git-cmd` 不能依赖 backend（循环依赖），通过 trait 抽象反转依赖。
- **D3 写操作后 refresh_state——既有 `refresh_state_after_command` 覆盖**：写操作后 refresh_state 由既有 `refresh_state_after_command`（`backend/src/api.rs`，23 处写路由末尾调用）覆盖，best-effort 失败不阻塞主操作（git-repo-model D8 失败策略）。**本 change 不实现 `GitCommandExecutor` 包装器**（dead code，接线会引入持写锁 await 阻塞读端点 P0 回归，详见 R2 审查）。
- **D4 路由迁移范围——仅 log/head**：新增 `/api/repositories/:repo_id/log`（GET，分页）+ `/api/repositories/:repo_id/head`（GET），既有 `/repos/:id/log` + `/repos/:id/head` 保留兼容（响应头加 `Deprecation: true` + `Sunset` header）。其他写操作路由迁移留给后续 change。理由：用户确认范围聚焦。
- **D5 GitLogProvider 生产实现**：新建 `backend/src/git_log_provider.rs`，`GitLogProvider` 实现 `VcsLogProvider` trait。`read_recent_commits` 调用 `GitCommandRunnerExt::log_stream` 获取 commits，通过 `GitRepositoryManager::find_repo_by_id` 获取 `GitRepository`（`current_branch`/`root`）。AppState 注入点从 `MockVcsLogProvider` 替换为 `GitLogProvider`。理由：提案 §3.4.2；替换 Mock 为生产实现。
- **D6 GitExecutor::log 流式改造**：将 `GitExecutor::log`（`backend/src/git.rs:1276`，原一次性 `run_utf8` 读取 stdout）改造为内部调用 `spawn_log_stream` + `parse_log_stream` 流式读取（`tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `yield_now`），收集为 `Vec<CommitEntry>` 返回（向后兼容）。新增 `log_stream` 方法（`GitCommandRunnerExt` trait）返回 `Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String>> + Send>>`（流式不收集）。理由：vcslog-framework D15 已识别大仓库 P0 风险。
- **D7 不实现 GPG 签名状态**：`VcsLogProvider` trait 不新增 `get_signature_status` 方法，`GitLogProvider` 不实现 GPG 签名状态获取。理由：GPG 签名状态留给后续 change。
- **D8 head handler 统一抽象**：新增 `/api/repositories/:repo_id/head` 复用 `GitRepository.current_branch`（`Option<GitBranch>`，detached 时 None）+ `current_head`（`Option<String>`）+ `state`（`GitRepositoryState`），消除 `api.rs:2678-2697` 重复实现。理由：复用 git-repo-model 已交付的 `GitRepository` 字段。
- **D9 N/A——`GitCommandExecutor` 未实现**：`GitCommandExecutor` 未实现，写操作锁由既有写路由 handler 持有，写操作后 refresh_state 由 `refresh_state_after_command` 覆盖。

### 数据模型关系

```text
GitCommandRunnerExt trait (crates/git-cmd/src/lib.rs)
  ├── extends GitCommandRunner (git-repo)              # 继承 7 个只读探测方法
  └── log_stream(root, page, per_page) -> Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String>> + Send>>
        （写操作不经 trait——backend 直接调 GitExecutor 固有方法 + refresh_state_after_command）

LogCommitEntry struct (crates/git-cmd/src/lib.rs)
  └── 字段：hash / short_hash / parents / author / date / relative_date / message
        （对齐既有 CommitEntry，向后兼容）

GitLogProvider (backend/src/git_log_provider.rs)
  ├── impl VcsLogProvider trait (backend/src/vcslog/api/provider.rs)
  ├── manager: Arc<GitRepositoryManager>               # 获取 GitRepository
  ├── runner: Arc<GitExecutor>                          # 具体类型（log_stream 用 trait 方法，get_current_user 用 run_utf8 固有方法）
  └── read_recent_commits(repo_id, requirements, refs_policy)
        ├── manager.find_repo_by_id(repo_id.as_str()) -> (project_id, Arc<Mutex<GitRepository>>)
        ├── repo.lock().await.current_branch / branches / root
        └── runner.log_stream(repo.root, page, per_page) -> Stream<LogCommitEntry>
              （通过 use git_cmd::GitCommandRunnerExt as _ 启用 trait 方法）

refresh_state_after_command (backend/src/api.rs)
  └── 23 处写路由 handler 末尾调用（best-effort，失败不阻塞主操作）
```

### 依赖关系

- **3.3.1 Git 仓库模型**（已归档）：`GitLogProvider` 通过 `GitRepositoryManager::find_repo_by_id` 获取 `GitRepository`；`GitCommandRunnerExt` 继承 `GitCommandRunner` trait；`refresh_state_after_command` 复用 `find_repo_for_path` + `refresh_repo_state`
- **3.3.4 VcsLog 框架**（verify-await-user）：`GitLogProvider` 实现 `VcsLogProvider` trait；AppState 注入点从 `MockVcsLogProvider` 替换为 `GitLogProvider`
- **3.1.4 进程执行框架**（已归档）：`GitCommandRunnerExt::log_stream` 调用 `tokio::process::Command` 流式读取；`GitExecutor` 既有写操作方法复用

### 生命周期

- **startup**：`AppState::new_with_config` 构造 `GitLogProvider::new(git_repo_manager, git_executor)`，注入到 `vcslog_provider: Arc<dyn VcsLogProvider>` 字段（替换 `MockVcsLogProvider`）
- **项目打开**：`POST /api/projects` 调用 `git_repo_manager.register_project` → 创建 `GitRepository` 实体（`GitCommandExecutor` 未实现，无 lazy 构造）
- **命令执行**：既有 `/repos/:id/*` 写端点 handler 持锁后直接调用 `GitExecutor::stage`/`commit`/`fetch` 等固有方法 → 写路由 handler 末尾调 `refresh_state_after_command`（best-effort，23 处）
- **Log 查询**：`GET /api/repositories/:repo_id/log` → `repository_log` handler 直接调 `git_executor.log`（内部流式收集）+ `GitRepository.current_head`；`GET /api/vcslog/:project_id/commits` → `GitLogProvider::read_recent_commits` → `log_stream` 流式返回 commits
- **shutdown**：`shutdown` 钩子清理（VFS shutdown 已处理 watcher，`GitLogProvider` 无额外资源）

## Requirement: 既有写操作 refresh_state 覆盖（GitCommandExecutor 未实现）

写操作后 refresh_state 由既有 `refresh_state_after_command`（`backend/src/api.rs`，23 处写路由末尾调用）覆盖，best-effort 失败不阻塞主操作。**`GitCommandExecutor` 包装器未实现**（dead code，接线会引入持写锁 await 阻塞读端点 P0 回归，详见 R2 审查），对齐 Rebased `GitCommandExecutor`（`git4idea/README.md` §2.1）的设计意图由既有机制等价覆盖。

### Scenario: A1 crates/git-cmd/ crate 创建与字段完整

When 检查 `crates/git-cmd/src/lib.rs`
Then `crates/git-cmd/` crate 创建与字段完整：
- `GitCommandRunnerExt` trait（仅 `log_stream` 方法）
- `LogCommitEntry` struct（字段：`hash`/`short_hash`/`parents`/`author`/`date`/`relative_date`/`message`）

And `crates/git-cmd/src/lib.rs` **不**含 `GitCommandExecutor` 包装器（dead code，未实现）。
And `crates/git-cmd/src/` **不**含 `log_provider.rs`（`GitLogProvider` 在 `backend/src/git_log_provider.rs`）。

### Scenario: A2 写操作执行后 refresh_state_after_command 被调用

Given 一个已注册的 `GitRepository`，当前 state 为 `Normal`
When 调用 `POST /api/repos/:id/stage` 执行 stage 操作（既有路由）
Then `stage_files` 命令通过 `GitExecutor` 固有方法执行成功
And 写路由 handler 末尾调 `refresh_state_after_command(&state, &id, &root)`（best-effort）
And 若 `refresh_state` 成功，`GitRepository.state` 更新为最新（如 stage 操作不改变 state，仍为 `Normal`）
And 若 `refresh_state` 失败（如 `git rev-parse` 超时），主操作（stage）仍返回成功（不阻塞），记录 warning 日志
And `GitRepository.state` 保留旧值（`Normal`，避免抖动，git-repo-model D8 失败策略）

### Scenario: A2.1 refresh_state best-effort 不阻塞主操作

Given 一个已注册的 `GitRepository`
When 调用 `POST /api/repos/:id/commit` 执行 commit 操作（既有路由）
And `commit` 命令通过 `GitExecutor` 固有方法执行成功
And `refresh_state_after_command` 被调用但内部 `git rev-parse` 超时（>15s `SIMPLE_OP_TIMEOUT`）
Then `commit` 路由返回 `200`（主操作成功）
And `refresh_state` 失败被捕获，记录 warning 日志
And 不重试 `refresh_state`（避免雪崩，git-repo-model D8）
And VFS notify 会在下次 `.git/` 变化时再次触发 `refresh_state`

## Requirement: GitCommandRunnerExt Trait

`GitCommandRunnerExt` trait 扩展 `GitCommandRunner`（git-repo-model）增加 `log_stream` 流式读取，对齐 Rebased `GitCommandExecutor` 命令接口的只读子集。backend `GitExecutor` 实现该 trait。

### Scenario: A7 GitCommandRunnerExt trait 定义完整

When 检查 `crates/git-cmd/src/lib.rs`
Then `GitCommandRunnerExt` trait 定义存在，含：
- 继承 `GitCommandRunner`（7 个只读探测方法：`rev_parse_show_toplevel`/`rev_parse_absolute_gitdir`/`symbolic_ref_short_head`/`rev_parse_head`/`remote_v`/`worktree_list_porcelain`/`for_each_ref_branches`）
- `log_stream(root: &Path, page: u32, per_page: u32) -> Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String>> + Send + '_>>`

And `GitCommandRunnerExt` trait **仅定义 `log_stream` 方法**（写操作方法已删除——dead code，生产路径直接调 `GitExecutor` 固有方法 + `refresh_state_after_command`）。
And `backend/src/git_cmd_adapter.rs` 存在 `impl GitCommandRunnerExt for GitExecutor`，仅实现 `log_stream` 流式方法。
And `LogCommitEntry` struct 定义存在（字段：`hash`/`short_hash`/`parents`/`author`/`date`/`relative_date`/`message`）。

### Scenario: A7.1 log_stream 流式读取不阻塞 reactor

Given 一个含 10000+ commit 的 Git 仓库
When 调用 `GitExecutor::log_stream(root, 1, 50)`（实现 `GitCommandRunnerExt`）
Then 返回 `Pin<Box<dyn Stream<Item = Result<LogCommitEntry, String>> + Send>>`
And 流式读取使用 `tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `tokio::task::yield_now()`
And 不使用 `std::process::Command` 或一次性 `read_to_string`（P0 风险，vcslog-framework D15）
And 10000 commit 读取期间 reactor 不阻塞（其他 async 任务可调度）
And `LogCommitEntry` 字段：`hash`/`short_hash`/`parents`/`author`/`date`/`relative_date`/`message`（对齐既有 `CommitEntry`，向后兼容）

## Requirement: GitLogProvider

`GitLogProvider` 是 `VcsLogProvider` trait 的生产实现，调用 `log_stream` 获取 commits，通过 `GitRepositoryManager::find_repo_by_id` 获取 `GitRepository`（`current_branch`/`branches`/`root`），对齐 Rebased `GitLogProvider`（`git4idea/README.md` §2.5）。

### Scenario: A4 GitLogProvider 实现 VcsLogProvider trait

When 检查 `backend/src/git_log_provider.rs`
Then `GitLogProvider` struct 定义存在，含字段：
- `manager: Arc<git_repo::GitRepositoryManager>`
- `runner: Arc<GitExecutor>`（具体类型，因 `get_current_user` 调 `run_utf8`；`log_stream` 通过 `use git_cmd::GitCommandRunnerExt as _` 启用 trait 方法）

And `GitLogProvider` 实现 `VcsLogProvider` trait（`backend/src/vcslog/api/provider.rs:35`），含方法：
- `read_recent_commits(repo_id, requirements, refs_policy) -> AppResult<DetailedLogData>`：调用 `manager.find_repo_by_id(repo_id.as_str())` 获取 `GitRepository`，调 `runner.log_stream(repo.root, page, per_page)` 流式收集 commits，返回 `DetailedLogData { commits, refs, current_branch }`（vcslog-framework 定义的结构体）
- `get_current_branch(repo_id) -> AppResult<Option<String>>`：通过 `GitRepository.current_branch` 返回分支名（detached 时 None）
- `get_current_user(repo_id) -> AppResult<Option<VcsUser>>`：通过 `runner.run_utf8` 调 `git config user.name` + `git config user.email` 返回当前用户
- 其他方法（`read_all_hashes`/`read_metadata`/`read_full_details`/`get_commits_matching_filter`/`get_containing_branches`/`resolve_reference`/`is_full_hash`/`subscribe_to_root_refresh_events`）默认实现或基础实现

And `backend/src/state.rs:52` 字段 `vcslog_provider: Arc<dyn VcsLogProvider>` 注入 `GitLogProvider`（替换 `MockVcsLogProvider`）。

### Scenario: A4.1 read_recent_commits 返回真实 git log 数据

Given 一个已注册的 `GitRepository`（含至少 5 个 commit），`GitLogProvider` 已注入 AppState
When 调用 `GET /api/vcslog/:project_id/commits?page=1&per_page=10`
Then handler 通过 `resolve_vcslog_repo_id` 将 `project_id` 解析为 `VcsRoot`
And `vcslog_provider.read_recent_commits(VcsRoot(repo_id), ...)` 被调用
And `GitLogProvider::read_recent_commits` 内部调 `manager.find_repo_by_id(repo_id.as_str())` 获取 `GitRepository`
And 调 `runner.log_stream(repo.root, 1, 10)` 流式收集 10 个 commit
And 返回 `DetailedLogData { commits: Vec<TimedVcsCommit>, refs: Vec<VcsRef>, current_branch: Option<String> }`（vcslog-framework 定义的结构体）
And `commits` 非空（含真实 git log 数据，非 Mock 空数据）
And `has_more` + `current_head` 属于 `/api/repositories/:repo_id/log` 路由响应（A3），非 `DetailedLogData`

### Scenario: A4.2 get_current_branch 复用 GitRepository.current_branch

Given 一个已注册的 `GitRepository`，当前分支为 `main`（`current_branch = Some(GitBranch { name: "main", ... })`）
When 调用 `GitLogProvider::get_current_branch(repo_id)`
Then 返回 `Ok(Some("main"))`

Given 一个已注册的 `GitRepository`，当前为 detached HEAD（`current_branch = None`）
When 调用 `GitLogProvider::get_current_branch(repo_id)`
Then 返回 `Ok(None)`

## Requirement: Route Migration

新增 `/api/repositories/:repo_id/log` + `/api/repositories/:repo_id/head` 路由，既有 `/repos/:id/log` + `/repos/:id/head` 保留兼容（响应头加 `Deprecation: true`），对齐提案 §3.4.1 + §3.4.2 + API 路由策略。

### Scenario: A3 /api/repositories/:repo_id/log 路由可用

Given 一个已注册的 `GitRepository`（`repo_id` = `GitRepository.id`），含至少 5 个 commit
When 调用 `GET /api/repositories/:repo_id/log?page=1&per_page=10`
Then 返回 200，body 为 JSON：
```json
{
  "current_head": "<HEAD commit hash>",
  "commits": [
    { "hash": "...", "short_hash": "...", "parents": ["..."], "author": "...", "date": "2 days ago", "relative_date": "2 days ago", "message": "..." }
  ],
  "has_more": true
}
```
And `current_head` 来自 `GitRepository.current_head`（`Option<String>`，detached HEAD 时为 commit hash；非 detached 时从 `current_branch.hash` 获取）
And `commits` 来自 `GitExecutor::log(repo.root, page, per_page)` 收集（返回 `Vec<CommitEntry>`，字段对齐 `LogCommitEntry`）
And `has_more` 为 `true`（当 commits 数量 == per_page 时）

### Scenario: A3.1 /api/repositories/:repo_id/head 路由可用

Given 一个已注册的 `GitRepository`，当前分支为 `main`，state 为 `Normal`
When 调用 `GET /api/repositories/:repo_id/head`
Then 返回 200，body 为 JSON：
```json
{
  "current_head": "<HEAD commit hash>",
  "current_branch": "main",
  "detached": false,
  "op_in_progress": null
}
```
And `current_head` 来自 `GitRepository.current_head`（`Option<String>`）
And `current_branch` 来自 `GitRepository.current_branch`（`Option<GitBranch>`，序列化为分支名字符串，detached 时为 `null`）
And `detached` 为 `current_branch.is_none()`
And `op_in_progress` 来自 `GitRepository.state`（`GitRepositoryState`，`Normal` 时为 `null`，`Merging`/`Rebasing` 等时为对应字符串）

### Scenario: A3.2 既有 /repos/:id/log 保留兼容

When 调用 `GET /api/repos/:id/log?page=1&per_page=50`（既有路由）
Then 返回 200，body 为既有 `Vec<CommitEntry>` 结构（向后兼容）
And 响应头含 `Deprecation: true`
And 响应头含 `Sunset: <future-date>`（建议 v0.4.0 删除）

### Scenario: A3.3 既有 /repos/:id/head 保留兼容

When 调用 `GET /api/repos/:id/head`（既有路由）
Then 返回 200，body 为既有 head 响应结构（`branch`/`hash`/`detached`/`merge_in_progress`/`rebase_in_progress`/`op_in_progress`，向后兼容）
And 响应头含 `Deprecation: true`

### Scenario: A3.4 repo_id 解析通过 GitRepositoryManager

Given 一个已注册的 `GitRepository`（`repo_id` = `GitRepository.id` = SHA-256(root_path) 前 32 hex）
When 调用 `GET /api/repositories/:repo_id/log`
Then handler 通过 `state.git_repo_manager` 遍历所有 project 的 repos 匹配 `repo.id == repo_id`（`GitRepositoryManager::find_repo_by_id(repo_id)` 方法，3.4.1 新增）
And 获取 `(project_id, Arc<Mutex<GitRepository>>)`
And 不走 `resolve_repo_root`（`projects.json`）路径（与既有 `/repos/:id/*` 路由解析路径不同）

## Requirement: head Handler 统一抽象

新增 `/api/repositories/:repo_id/head` 复用 `GitRepository.current_branch` + `current_head` + `state`，消除 `api.rs:2678-2697` 重复实现，对齐 git-repo-model 已交付的 `GitRepository` 字段。

### Scenario: A8 head handler 统一抽象

Given 一个已注册的 `GitRepository`，当前分支为 `main`，state 为 `Normal`
When 调用 `GET /api/repositories/:repo_id/head`
Then handler 通过 `git_repo_manager` 获取 `GitRepository`
And 复用 `GitRepository.current_branch`（`Option<GitBranch>`，detached 时 None）
And 复用 `GitRepository.current_head`（`Option<String>`）
And 复用 `GitRepository.state`（`GitRepositoryState`，含 `Merging`/`Rebasing` 等）
And 不内联 `symbolic-ref --short HEAD` / `rev-parse --short HEAD` 命令（消除 `api.rs:2672-2687` 重复实现）
And 不内联 detached 判定逻辑（消除 `api.rs:2678-2681` 重复实现，复用 `current_branch.is_none()`）

### Scenario: A8.1 detached HEAD 时 current_branch 为 null

Given 一个已注册的 `GitRepository`，当前为 detached HEAD（`current_branch = None`，`current_head = Some("<commit-hash>")`）
When 调用 `GET /api/repositories/:repo_id/head`
Then 返回 200，body：
```json
{
  "current_head": "<commit-hash>",
  "current_branch": null,
  "detached": true,
  "op_in_progress": null
}
```

## Requirement: Cargo Workspace Layout

`crates/git-cmd/` 接入 workspace，对齐 git-repo-model 的 crate 拆分模式。

### Scenario: A6 crates/git-cmd/ 接入 workspace

When 检查仓库根 `Cargo.toml`
Then `[workspace] members` 含 `"crates/git-cmd"`（在既有 `"crates/git-repo"`/`"crates/git-discovery"`/`"crates/git-remote"`/`"crates/git-worktree"` 之后）
And `crates/git-cmd/Cargo.toml` 存在，`[dependencies]` 含 `git-repo`（path 依赖）+ `async-trait` + `tokio`（流式 Stream + AsyncBufReadExt）+ `futures`（Stream trait）+ `serde`（LogCommitEntry 序列化）
And `backend/Cargo.toml` `[dependencies]` 含 `git-cmd`（path 依赖）+ `async-stream`（流式构造）

### Scenario: A6.1 cargo build 无循环依赖

When 执行 `cargo build --release --manifest-path backend/Cargo.toml`
Then 构建成功，退出码 0
And `cargo tree --workspace --no-dedupe -e features` 输出无循环依赖
And `git-cmd` 依赖 `git-repo`（`GitRepository` + `GitCommandRunner` trait）
And `backend` 依赖 `git-cmd` + `git-repo`（既有依赖）
And `git-cmd` 不依赖 `backend`（避免循环依赖，通过 `GitCommandRunnerExt` trait 反转依赖）

## Requirement: Cross-Platform Path Handling

跨平台路径处理，对齐 git-repo-model A9。Windows 路径含盘符、反斜杠、大小写不敏感；Unix 路径含符号链接。所有路径比较在 `canonicalize` 后进行。

### Scenario: A9 Windows 路径分隔符不影响 log 解析

Given Windows 系统，一个 Git 仓库位于 `C:\Users\User\MyRepo`
When 调用 `GET /api/repositories/:repo_id/log`（`repo_id` 对应 `C:\Users\User\MyRepo`）
Then `GitCommandRunnerExt::log_stream` 调用 `git log` 命令时 `cwd` 为 canonical 后的路径
And `LogCommitEntry` 的字段解析不受 Windows 路径分隔符影响（`log` 命令输出含 `/` 路径分隔符，git 跨平台一致）
And CRLF 不影响 `log` 输出解析（`--pretty=format` 输出 LF 换行，`AsyncBufReadExt::lines` 自动处理）

## Requirement: Performance

性能验收，对齐 vcslog-framework A9 + git-repo-model D13。

### Scenario: A10 单仓库 log 首次加载性能

Given 一个含 1000 commit 的 Git 仓库
When 调用 `GET /api/repositories/:repo_id/log?page=1&per_page=100`
Then 响应时间 < 2 秒（含 `git log` 子进程执行 + 流式读取 100 行 + JSON 序列化）
And 流式读取期间 reactor 不阻塞（其他 async 任务可调度，通过并发请求 `/api/repositories/:repo_id/head` 断言响应时间 < 500ms）

### Scenario: A10.1 流式读取不阻塞 reactor

Given 一个含 10000+ commit 的 Git 仓库
When 并发调用 `GET /api/repositories/:repo_id/log?page=1&per_page=10000`（大 per_page）+ `GET /api/repositories/:repo_id/head`（轻量端点）
Then `log` 请求响应时间 < 10 秒（流式读取 10000 commit）
And `head` 请求响应时间 < 500ms（不被 `log` 请求阻塞，证明流式读取不阻塞 reactor）
And 若用一次性 `read_to_string`，`head` 请求会超时（受控实验：剥离流式改造跑同一套件，`head` 请求超时 → 断言变红）

## References

- Rebased 原仓库 `plugins/git4idea/backend/src/repo/GitRepositoryImpl.kt` — GitRepository 实体实现参考（已由 git-repo-model 复用）
- Rebased 原仓库 `plugins/git4idea/backend/src/GitCommandExecutor.kt` — GitCommandExecutor 包装器参考
- Rebased 原仓库 `plugins/git4idea/backend/src/log/GitLogProvider.kt` — GitLogProvider 生产实现参考
- Heimdall `crates/git-repo/src/lib.rs` — 既有 `GitRepository` + `GitCommandRunner` trait + `GitRepositoryManager`，本 change 复用
- Heimdall `backend/src/git.rs` — 既有 `GitExecutor`（含 `log`/`branches`/`stage`/`commit`/`fetch` 等方法），本 change 实现 `GitCommandRunnerExt` + 流式改造 `log`
- Heimdall `backend/src/vcslog/api/provider.rs` — 既有 `VcsLogProvider` trait + `MockVcsLogProvider`，本 change 实现生产 `GitLogProvider` 替换 Mock
- Heimdall `backend/src/api.rs` — 既有 `/repos/:id/log` + `/head` 路由，本 change 新增 `/api/repositories/:repo_id/log` + `/head` + 既有路由加 Deprecation header

## Risks

- **流式读取大仓库性能**：10000+ commit 流式读取可能内存占用高。缓解：`AsyncBufReadExt::lines` 逐行处理 + `yield_now` 让出 reactor + 分页 `--skip`/`--max-count` 限制单次读取量。
- **refresh_state_after_command best-effort 失败处理**：写操作后 `refresh_state_after_command` 失败时需确保主操作仍返回成功。缓解：`refresh_state_after_command` 内部 `refresh_repo_state` 失败仅记录 warning 日志，不影响主操作返回值（既有机制，23 处写路由末尾调用）。
- **VcsLogProvider trait 跨 crate 依赖**：`VcsLogProvider` trait 定义在 backend `vcslog/api/`，`git-cmd` 不能依赖 backend。缓解：方案 A——`GitLogProvider` struct 在 `backend/src/git_log_provider.rs` 定义，`impl VcsLogProvider for GitLogProvider` 在 backend 侧实现，trait 对象 `Arc<dyn VcsLogProvider>` 在 backend 构造注入 AppState。
- **既有 `/repos/:id/log` + `/head` 路由向后兼容**：新增路由不能破坏既有路由响应结构。缓解：既有路由响应结构不变，仅加 `Deprecation` header；新增路由响应结构可含额外字段（`current_head`/`current_branch`）。
- **Cargo workspace 循环依赖**：`git-cmd` 依赖 `git-repo`，backend 依赖 `git-cmd` + `git-repo`，`git-cmd` 不能依赖 backend。缓解：`GitCommandRunnerExt` trait 在 `git-cmd` 定义（仅 `log_stream`），backend `GitExecutor` 实现该 trait（依赖反转）。

## Non-goals

- Git 仓库模型本身（已在 3.3.1 git-repo-model 实现，本 change 复用）
- Git 变更跟踪与 `git status` porcelain 解析（已由 git-change-track change 实现，本 change 不重复）
- VcsLog 框架核心基座（已在 vcslog-framework change 实现，本 change 复用 `VcsLogProvider` trait + 替换 Mock）
- Diff Viewer 渲染（已在 3.3.3 diff-framework 实现，本 change 不涉及）
- `GitCommandExecutor` 包装器（已删除——dead code，功能被 `refresh_state_after_command` 等价覆盖，接线会引入持写锁 await 阻塞读端点 P0 回归）
- 其他写操作路由迁移（stage/unstage/commit/fetch/pull/push/merge/rebase/checkout/reset/init/stash/discard 路由迁移留给后续 change，本 change 仅迁移 log/head）
- GPG 签名状态获取（vcslog-framework D10 预留 `get_signature_status` 方法位，本 change 不实现 GPG 验证逻辑）
- Git4Idea 完整命令编排框架（命令队列、事务、回滚留给后续 change，本 change 仅实现 `log_stream` trait + `refresh_state_after_command` 既有机制）
- 既有 `/repos/:id/*` MVP 路由的接口签名与响应结构变更（保持向后兼容；本 change 仅在 log/head 路由响应头加 `Deprecation: true`）
- PermanentGraph / VisibleGraph 图表渲染（已在 vcslog-framework change 实现，本 change 仅提供 Log 数据源）
- SQLite 持久化索引 + message trigram（属 vcslog-framework 3.3.4-b 后置子 change）
- 多 root 合并 VcsLogMultiRepoJoiner（属 vcslog-framework 3.3.4-d 后置子 change）

## 分支覆盖矩阵

按 `docs/verification-matrix.md` 模板，每个 Scenario 标注实际覆盖的分支：

| Scenario | 模式开关 | 成功 | 失败 | 边界 | UI | 生命周期 | 并发 |
|---|---|---|---|---|---|---|---|
| A1 | 启用 | ✓ crate 字段完整 | — | — | — | — | — |
| A2 | 启用 | ✓ | refresh_state 失败 | — | — | — | — |
| A2.1 | 启用 | ✓ commit 成功 | refresh_state 超时 | — | — | — | — |
| A3 | 启用 | ✓ | — | — | — | — | — |
| A3.1 | 启用 | ✓ | — | detached HEAD | — | — | — |
| A3.2 | 启用 | ✓ 兼容 | — | — | — | — | — |
| A3.3 | 启用 | ✓ 兼容 | — | — | — | — | — |
| A3.4 | 启用 | ✓ | repo_id 不存在 404 | — | — | — | — |
| A4 | 启用 | ✓ | — | — | — | — | — |
| A4.1 | 启用 | ✓ 非空 | — | 空仓库 | — | — | — |
| A4.2 | 启用 | ✓ main | — | detached HEAD | — | — | — |
| A6/A6.1 | 启用 | ✓ | 编译失败/循环依赖 | — | — | — | — |
| A7/A7.1 | 启用 | ✓ | — | 10000+ commit | — | — | 流式不阻塞 |
| A8/A8.1 | 启用 | ✓ | — | detached HEAD | — | — | — |
| A9 | 启用 | ✓ | — | Windows 路径/CRLF | — | — | — |
| A10/A10.1 | 启用 | ✓ < 2s | — | 10000+ commit | — | — | 流式不阻塞 |

## 单元测试清单

按 `crates/git-cmd/` + `backend/src/git_log_provider.rs` + `backend/src/git_cmd_adapter.rs` 组织，覆盖率目标 ≥ 80%：

### crates/git-cmd
- `LogCommitEntry` 字段完整性（`hash`/`short_hash`/`parents`/`author`/`date`/`relative_date`/`message`）
- `LogCommitEntry` serde 序列化/反序列化（JSON 兼容）

### backend/src/git_log_provider.rs
- `GitLogProvider::new` 构造与字段完整性
- `GitLogProvider::read_recent_commits` 返回真实 `DetailedLogData`（repo_id 不存在时返回 not_found 错误）
- `GitLogProvider::get_current_branch` 通过 `GitRepository.current_branch` 返回（main/detached 两种；repo_id 不存在时返回 not_found 错误）
- `GitLogProvider::get_current_user` 调 `runner.run_utf8` 返回当前用户
- `GitLogProvider::is_full_hash`（SHA-1 40 位 / SHA-256 64 位 / 短 hash 三种）

### backend/src/git_cmd_adapter.rs
- `impl GitCommandRunnerExt for GitExecutor` 仅实现 `log_stream`（写操作不经 trait）
- `log_stream` 流式实现（真实 `tokio::process::Command` + `AsyncBufReadExt::lines` + `yield_now`）
- `parse_log_line` 解析（normal/root commit/empty hash fails/single parent 四种）

### backend/src/api.rs（集成测试）
- `GET /api/repositories/:repo_id/log` 返回 `{ current_head, commits, has_more }`
- `GET /api/repositories/:repo_id/head` 返回 `{ current_head, current_branch, detached, op_in_progress }`
- `GET /api/repos/:id/log` 响应头含 `Deprecation: true`
- `GET /api/repos/:id/head` 响应头含 `Deprecation: true`
- 写操作（stage/commit/fetch）后 `refresh_state_after_command` 被调用（通过 `GET /api/repositories/:repo_id/state` 状态变化断言）

### 跨平台单测
- `#[cfg(windows)] #[test]` Windows 路径分隔符不影响 log 解析（A9）
- `#[cfg(windows)] #[test]` CRLF 不影响 `AsyncBufReadExt::lines` 解析

## 性能验收策略

- **采样方式**：每个性能验收取 5 次采样，去掉最高最低后取中位数 < 阈值
- **CI vs 本地**：CI 性能阈值放宽 2x
- **流式读取不阻塞 reactor**：并发 `log`（大 per_page）+ `head`（轻量）请求，断言 `head` 响应时间 < 500ms（受控实验：剥离流式改造跑同一套件，`head` 请求超时 → 断言变红）

## 向后兼容验证

- `GET /api/repos/:id/log` 响应结构（`Vec<CommitEntry>`）不变
- `GET /api/repos/:id/head` 响应结构（`branch`/`hash`/`detached`/`merge_in_progress`/`rebase_in_progress`/`op_in_progress`）不变
- `cargo build --release --manifest-path backend/Cargo.toml` 仍产出 `backend/target/release/heimdall`
- `run-verification.sh` 既有 E2E 套件全绿（特别是 `git-repo-model.mjs`、`vcslog-framework-test.mjs`、`audit-fix-test.mjs`）

## 孤儿测试防护（P0）

- Build 阶段必须执行 `grep git4idea-cmd run-verification.sh`，返回 ≥ 1 行确认 `frontend/tests/git4idea-cmd-test.mjs` 已接入 run-verification.sh 全量入口
- 返回 0 行视为 P0 阻塞，不得归档
- `frontend/tests/git4idea-cmd-test.mjs` 用 180s timeout（含 log 流式读取 + 写操作后 refresh_state + 跨平台 fixture 创建耗时）
- 在 `run-verification.sh` 既有套件之后追加 `timeout 180s node tests/git4idea-cmd-test.mjs`

## 静态断言盲区防护

- A6/A6.1 验收必须真实执行 `cargo build --release --manifest-path backend/Cargo.toml` + `cargo tree --workspace --no-dedupe -e features` 验证无循环依赖
- 禁止用 `cargo build --dry-run` 或 TOML 字符串 includes 静态断言 Cargo.toml 内容
- A7.1 `log_stream` 流式读取：单测用 `parse_log_line` 解析多行 stdout + 断言 `LogCommitEntry` 字段；E2E 真实 `git log` + 断言 `LogCommitEntry` 解析；两层都过才不算静态断言盲区
- A2 `refresh_state_after_command` 被调用：E2E 真实 stage 文件后 `GET /api/repositories/:repo_id/state` 状态变化断言；受控实验：剥离 `refresh_state_after_command` 调用跑同一套件，断言变红
- A10.1 流式不阻塞 reactor：并发请求 `log`（大 per_page）+ `head`（轻量），断言 `head` 响应时间 < 500ms；受控实验：剥离流式改造（改回一次性 `read_to_string`）跑同一套件，`head` 请求超时 → 断言变红
