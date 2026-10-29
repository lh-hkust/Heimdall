# 目标

参考 Rebased（DetachHead/rebased）项目的 git4idea 插件 `GitCommandExecutor` / `GitLogProvider` 抽象，为 Heimdall VCS 平台抽象层建立 Git4Idea 命令框架与 Git Log 集成：`GitCommandExecutor` 包装器（持 `Arc<GitRepository>` + `Arc<dyn GitCommandRunnerExt>`，写操作后调 `refresh_state`）、`GitCommandRunnerExt` trait（扩展 `GitCommandRunner` 增加写操作 + `log_stream` 流式读取）、`GitLogProvider`（`VcsLogProvider` trait 生产实现，调用流式 `git log`）、`/api/repositories/:repo_id/log` + `/api/repositories/:repo_id/head` 路由迁移。本 change 为提案 followup §3.4.1 Git4Idea 命令框架 + §3.4.2 Git Log 集成，复用已归档 `git-repo-model`（3.3.1）的 `GitRepository` 实体与 `GitRepositoryManager`，替换 vcslog-framework（3.3.4）的 `MockVcsLogProvider` 为生产 `GitLogProvider`，为后续 3.4.3 提交工作流、3.4.9 文件历史与 Annotate 提供命令执行基座与 Log 数据源。

# 范围

## 来源覆盖

来源文档：`<本地知识库>/proposals/phase-2-vcs-platform/01-git-repo-model-followup.md`，读取状态 `complete`。

| 来源单元（章节） | 读取状态 | 保留语义 | Spec 位置 | 验收 ID | 覆盖状态 | 理由/替代关系 |
|----|----|----|----|----|----|----|
| §3.3.2 Git 变更跟踪 | complete | 已由 git-change-track change 实现（86/86 通过待归档），本 change 不重复 | spec §Non-goals | — | non-goal | 已由独立 change 交付 |
| §3.4.1 Git4Idea 命令框架——复用 GitRepositoryManager 作为命令执行上下文 | complete | GitCommandExecutor 持 Arc<GitRepository>，命令执行后调 refresh_state | spec §Requirement: GitCommandExecutor | A1, A2 | covered | 当前有效可执行单元 |
| §3.4.1 Git4Idea 命令框架——新增 GitCommandExecutor | complete | 新建 crates/git-cmd/ crate，包装器模式 | spec §Requirement: GitCommandExecutor / §Workspace Layout | A1 | covered | 当前有效可执行单元 |
| §3.4.1 Git4Idea 命令框架——命令执行后调用 GitRepository::refresh_state | complete | 写操作包装器，执行后 best-effort refresh_state（D3 第二保险） | spec §Requirement: GitCommandExecutor | A2 | covered | 当前有效可执行单元 |
| §3.4.1 Git4Idea 命令框架——路由逐步迁移既有 /repos/:id/* 到 /api/repositories/:repo_id/* | complete | 本 change 仅迁移 log/head（用户确认），其他写操作路由留给后续 change | spec §Requirement: Route Migration | A3 | covered | 当前有效可执行单元（范围裁剪：仅 log/head） |
| §3.4.2 Git Log 集成——复用 GitRepository 实体作为 log 查询的仓库上下文 | complete | GitLogProvider 通过 GitRepositoryManager::get_repo 获取 GitRepository | spec §Requirement: GitLogProvider | A4 | covered | 当前有效可执行单元 |
| §3.4.2 Git Log 集成——新增 GET /api/repositories/:repo_id/log | complete | 新增路由，基于 GitRepository.current_head 提供 HEAD 锚点 | spec §Requirement: Route Migration | A3 | covered | 当前有效可执行单元 |
| §3.4.2 Git Log 集成——基于 GitRepository.current_head 提供 HEAD 锚点 | complete | log 路由返回 current_head + commits，head 路由返回 current_head + current_branch | spec §Requirement: Route Migration | A3 | covered | 当前有效可执行单元 |
| §API 路由策略——既有 /repos/:id/* 与新增 /api/repositories/* 的兼容策略 | complete | 既有 /repos/:id/log + /head 保留兼容，标记 deprecated，响应头加 Deprecation: true | spec §Requirement: Route Migration / §Non-goals | A3 | covered | 当前有效可执行单元 |
| §API 路由策略——repo_id 与 project_id 命名空间 | complete | repo_id = SHA-256(repo_root_path) 前 32 hex，与 project_id 独立 | spec §Architecture §repo_id 命名空间 | — | background | 背景信息 |

## 功能范围

- **GitCommandExecutor 包装器**（对应提案 §3.4.1）：新建 `crates/git-cmd/` crate，内含 `GitCommandExecutor` struct，持有 `Arc<tokio::sync::Mutex<GitRepository>>` + `Arc<dyn GitCommandRunnerExt>` 引用。包装写操作（stage/unstage/commit/fetch/pull/push/merge/rebase/checkout/reset/init/stash/discard），写操作执行后调 `GitRepository::refresh_state`（best-effort，失败不阻塞主操作，记录 warning）。
- **GitCommandRunnerExt trait**（对应提案 §3.4.1）：在 `crates/git-cmd/` 定义 trait，扩展 `GitCommandRunner`（只读探测）增加写操作 + `log_stream` 流式读取方法。backend `GitExecutor` 实现该 trait（`backend/src/git_cmd_adapter.rs`）。trait 方法签名对齐既有 `GitExecutor` 写方法（stage_files/unstage_files/commit/fetch/pull/push/merge/reset/init/checkout/discard/stash 等）。
- **GitExecutor::log 流式改造**（对应提案 §3.4.2 + vcslog-framework D15）：将 `GitExecutor::log`（`backend/src/git.rs:1276`，一次性读取 stdout）改造为流式读取（`tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `yield_now`），避免大仓库阻塞 reactor。复用既有命令参数（`--no-pager log --pretty=format:%H|%an|%ae|%at|%cn|%ce|%ct|%s --date=raw`），保留 `CommitEntry` 结构向后兼容。
- **GitLogProvider 生产实现**（对应提案 §3.4.2）：新建 `crates/git-cmd/src/log_provider.rs`，实现 `VcsLogProvider` trait（`backend/src/vcslog/api/provider.rs:35`）的生产版本 `GitLogProvider`。调用 `GitCommandRunnerExt::log_stream` 获取 commits，通过 `GitRepositoryManager::get_repo` 获取 `GitRepository`（current_head/current_branch）。AppState 注入点从 `MockVcsLogProvider` 替换为 `GitLogProvider`（`backend/src/state.rs:52`）。
- **路由迁移**（对应提案 §3.4.1 + §3.4.2）：新增 `/api/repositories/:repo_id/log`（GET，分页，返回 `{ current_head, commits: Vec<CommitEntry>, has_more }`）+ `/api/repositories/:repo_id/head`（GET，返回 `{ current_head, current_branch, detached, op_in_progress }`）。既有 `/repos/:id/log` + `/repos/:id/head` 保留兼容，响应头加 `Deprecation: true` + `Sunset` header。
- **head handler 统一抽象**（消除重复实现）：既有 `/repos/:id/head`（`api.rs:2660-2697`）内联了 `symbolic-ref`/`rev-parse` 命令重复实现 detached 判定，未复用 `GitCommandRunner::symbolic_ref_short_head` 三态语义。本 change 统一为复用 `GitRepository.current_branch`（`Option<GitBranch>`，detached 时为 None）+ `GitRepository.current_head`（`Option<String>`），消除重复。
- **Cargo workspace 接入**：`crates/git-cmd/` 接入 workspace（根 `Cargo.toml` `[workspace] members` 增加 `"crates/git-cmd"`），`backend/Cargo.toml` 新增 `git-cmd` path 依赖。

## 后置子 change（本 change 不实现）

- **其他写操作路由迁移**：stage/unstage/commit/fetch/pull/push/merge/rebase/checkout/reset/init/stash/discard 等写操作路由从 `/repos/:id/*` 迁移到 `/api/repositories/:repo_id/*`，留给后续 change（本 change 仅迁移 log/head）。
- **GPG 签名状态**：`VcsLogProvider` trait 不新增 `get_signature_status` 方法，GPG 签名状态获取留给后续 change（vcslog-framework D10 预留位）。
- **Git4Idea 完整命令框架**：Rebased `GitCommandExecutor` 的完整命令编排（命令队列、事务、回滚）留给后续 change，本 change 仅实现包装器 + refresh_state 触发。

# 非目标

- Git 仓库模型本身（已在 3.3.1 git-repo-model 实现，本 change 复用 `GitRepository` / `GitRepositoryManager` / `GitCommandRunner` trait）
- Git 变更跟踪与 `git status` porcelain 解析（已由 git-change-track change 实现 86/86 通过待归档，本 change 不重复）
- VcsLog 框架核心基座（已在 vcslog-framework change 实现 verify-await-user，本 change 复用 `VcsLogProvider` trait + `MockVcsLogProvider`，替换为生产 `GitLogProvider`）
- Diff Viewer 渲染（已在 3.3.3 diff-framework 实现，本 change 不涉及）
- 其他写操作路由迁移（stage/unstage/commit/fetch/pull/push/merge/rebase/checkout/reset/init/stash/discard 路由迁移留给后续 change，本 change 仅迁移 log/head）
- GPG 签名状态获取（vcslog-framework D10 预留 `get_signature_status` 方法位，本 change 不实现 GPG 验证逻辑）
- Git4Idea 完整命令编排框架（命令队列、事务、回滚留给后续 change，本 change 仅实现包装器 + refresh_state 触发）
- 既有 `/repos/:id/*` MVP 路由的接口签名与响应结构变更（保持向后兼容；本 change 仅在 log/head 路由响应头加 `Deprecation: true`）
- PermanentGraph / VisibleGraph 图表渲染（已在 vcslog-framework change 实现，本 change 仅提供 Log 数据源）
- SQLite 持久化索引 + message trigram（属 vcslog-framework 3.3.4-b 后置子 change）
- 多 root 合并 VcsLogMultiRepoJoiner（属 vcslog-framework 3.3.4-d 后置子 change）

# 验收示例

- A1 `GitCommandExecutor` 包装器创建与字段完整：持 `Arc<Mutex<GitRepository>>` + `Arc<dyn GitCommandRunnerExt>`，包装写操作后调 `refresh_state`
- A2 写操作执行后 `refresh_state` 被调用（best-effort，失败不阻塞主操作，记录 warning）
- A3 `/api/repositories/:repo_id/log` + `/api/repositories/:repo_id/head` 路由可用，返回基于 `GitRepository.current_head` / `current_branch` 的响应；既有 `/repos/:id/log` + `/head` 保留兼容，响应头含 `Deprecation: true`
- A4 `GitLogProvider` 实现 `VcsLogProvider` trait，`read_recent_commits` 返回真实 `git log` 数据（非 Mock 空数据）；AppState 注入点从 Mock 替换为 GitLogProvider
- A5 `GitExecutor::log` 流式改造（`AsyncBufReadExt::lines` + 每行 `yield_now`），大仓库（10000+ commit）不阻塞 reactor，`CommitEntry` 结构向后兼容
- A6 `crates/git-cmd/` 接入 workspace，`cargo build --release` 成功，无循环依赖
- A7 `GitCommandRunnerExt` trait 定义完整（写操作 + `log_stream`），backend `GitExecutor` 实现该 trait
- A8 `head` handler 统一抽象：复用 `GitRepository.current_branch`（`Option<GitBranch>`，detached 时 None）+ `current_head`，消除 `api.rs:2678-2697` 重复实现
- A9 跨平台（Windows 路径分隔符 + CRLF 不影响 log 解析）
- A10 性能（单仓库 log 首次加载 < 2s/1000 commit；流式读取不阻塞 reactor；refresh_state best-effort 不阻塞主操作）

# 约束与不变量

沿用 Phase 1/2/3 已确认并归档的约束与不变量（见 `docs/comet/specs/heimdall/spec.md` 与各归档 spec），本次增量：

1. **路由语法**：新增端点使用 axum 0.7 语法（`:repo_id`），不用 0.8 的 `{repo_id}`；既有 `/repos/:id/log` + `/head` 路由的响应结构保持向后兼容（`CommitEntry` 字段不删除，`head` 响应字段不删除）。
2. **Git 命令参数数组模式**：禁止 shell 拼接，沿用 `GitExecutor::run_raw` / `run_utf8` 的 `&[&str]` 数组模式；`log_stream` 命令固定为 `["--no-pager", "log", "--pretty=format:%H|%an|%ae|%at|%cn|%ce|%ct|%s", "--date=raw"]` + 分页参数（`--skip` + `--max-count`）。
3. **写操作锁**：新增端点无写操作（仅 GET log/head）；既有 `/repos/:id/stage`/`unstage`/`commit`/`fetch`/`pull`/`push`/`merge`/`rebase`/`checkout`/`reset`/`init`/`stash`/`discard` 写端点保持既有锁机制（`InterProcessLock` RAII + `probe_index_lock` + CSRF/Host 校验），`GitCommandExecutor` 包装器在既有锁机制内调用写操作 + `refresh_state`。
4. **超时**：`log_stream` 沿用 `SIMPLE_OP_TIMEOUT`（15s）；`refresh_state` 沿用 `SIMPLE_OP_TIMEOUT`（15s，git-repo-model D8）；流式读取单行超时 15s（避免单行阻塞）。
5. **流式读取不阻塞 reactor**：`tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `tokio::task::yield_now()`，禁止 `std::process::Command` 或一次性 `read_to_string`（大仓库 P0 风险，vcslog-framework D15 已识别）。
6. **refresh_state best-effort**：写操作执行后调 `refresh_state`，失败时**不重试**（避免雪崩，git-repo-model D8），**不阻塞主操作**（主操作已成功返回），记录 warning 日志；VFS notify 会在下次 `.git/` 变化时再次触发 `refresh_state`。
7. **不破坏既有 log/head 契约**：`/repos/:id/log` 的 `CommitEntry` 结构（`hash`/`author`/`author_email`/`author_time`/`committer`/`committer_email`/`committer_time`/`subject`/`body`/`parents`）与 `/repos/:id/head` 的响应结构（`branch`/`hash`/`detached`/`merge_in_progress`/`rebase_in_progress`/`op_in_progress`）保持不变；新增 `/api/repositories/:repo_id/log` + `/head` 响应结构可含额外字段（`current_head`/`current_branch`）。
8. **不引入新依赖**：本 change 不新增 Cargo 依赖；`tokio::process` 已在 `git_executor.rs` 使用；`async-trait` 已在 `git-repo` + `vcslog` 使用。
9. **测试隔离**：新增 E2E 测试套件 `frontend/tests/git4idea-cmd-test.mjs`，纳入 `scripts/run-verification.sh`；测试后端必须设 `HEIMDALL_CONFIG_PATH` 指向临时目录、`HEIMDALL_PORT=2652`、单实例后端（`taskkill //F //IM heimdall.exe` 前置）。
10. **repo_id 解析**：`/api/repositories/:repo_id/*` 路由通过 `GitRepositoryManager::get_repo_by_id(repo_id)`（或遍历 `list_repos` 匹配 `repo.id == repo_id`）获取 `GitRepository`，不走 `resolve_repo_root`（`projects.json`）路径。

# 决策

- **D1 代码组织**：新建 `crates/git-cmd/` crate，内含 `lib.rs`（`GitCommandExecutor` + `GitCommandRunnerExt` trait）+ `log_provider.rs`（`GitLogProvider`）。理由：与 `git-repo`/`git-discovery`/`git-remote`/`git-worktree` 同级 crate，边界清晰；`git-cmd` 依赖 `git-repo`（`GitRepository`）+ `vcslog`（`VcsLogProvider` trait，通过 backend 传递 trait 对象，不直接依赖 backend crate）；backend 依赖 `git-cmd`（注入 `GitLogProvider` + 实现 `GitCommandRunnerExt`）。
- **D2 GitCommandRunnerExt trait——依赖反转**：在 `crates/git-cmd/` 定义 `GitCommandRunnerExt` trait（`async` 方法，`#[async_trait]`），含写操作（`stage_files`/`unstage_files`/`commit`/`fetch`/`pull`/`push`/`merge`/`merge_abort`/`reset`/`init`/`checkout`/`create_branch`/`branch_delete`/`discard`/`discard_untracked`/`stash_push`/`stash_pop`/`stash_apply`/`stash_drop`/`rebase_abort`/`rebase_continue`/`cherry_pick`/`cherry_pick_abort`/`revert`/`revert_abort`）+ `log_stream`（流式读取，返回 `Pin<Box<dyn Stream<Item = AppResult<CommitEntry>> + Send>>`）。backend `GitExecutor` 实现该 trait（`backend/src/git_cmd_adapter.rs`）。理由：`git-cmd` 不能依赖 backend（循环依赖），通过 trait 抽象反转依赖；trait 方法签名对齐既有 `GitExecutor` 写方法。
- **D3 GitCommandExecutor 包装器——写操作后 refresh_state**：`GitCommandExecutor` 持 `Arc<tokio::sync::Mutex<GitRepository>>` + `Arc<dyn GitCommandRunnerExt>`，每个写操作方法（`stage`/`unstage`/`commit`/`fetch`/`pull`/`push`/`merge`/`rebase`/`checkout`/`reset`/`init`/`stash`/`discard`）执行后调 `GitRepository::refresh_state(runner)`（best-effort，失败记录 warning 不阻塞主操作）。理由：提案 §3.4.1 D3 第二保险；复用 git-repo-model D8 失败策略（不重试 + 保留旧 state）。
- **D4 路由迁移范围——仅 log/head**：新增 `/api/repositories/:repo_id/log`（GET，分页）+ `/api/repositories/:repo_id/head`（GET），既有 `/repos/:id/log` + `/repos/:id/head` 保留兼容（响应头加 `Deprecation: true` + `Sunset` header）。其他写操作路由迁移留给后续 change。理由：用户确认范围聚焦；log/head 是 Git Log 集成核心，写操作路由迁移独立价值高。
- **D5 GitLogProvider 生产实现**：新建 `crates/git-cmd/src/log_provider.rs`，`GitLogProvider` 实现 `VcsLogProvider` trait（`backend/src/vcslog/api/provider.rs:35`）。`read_recent_commits` 调用 `GitCommandRunnerExt::log_stream` 获取 commits，通过 `GitRepositoryManager::get_repo` 获取 `GitRepository`（`current_head`/`current_branch`/`root`）。AppState 注入点从 `MockVcsLogProvider` 替换为 `GitLogProvider`（`backend/src/state.rs:52` 字段 `vcslog_provider: Arc<dyn VcsLogProvider>`）。理由：提案 §3.4.2；替换 Mock 为生产实现，`/api/vcslog/:project_id/commits` 走真实 git log。
- **D6 GitExecutor::log 流式改造**：将 `GitExecutor::log`（`backend/src/git.rs:1276`，一次性 `run_utf8` 读取 stdout）改造为流式读取（`tokio::process::Command` + `AsyncBufReadExt::lines` + 每行 `yield_now`），复用既有命令参数（`--no-pager log --pretty=format:%H|%an|%ae|%at|%cn|%ce|%ct|%s --date=raw`）。新增 `log_stream` 方法返回 `Pin<Box<dyn Stream<Item = AppResult<CommitEntry>> + Send>>`，既有 `log` 方法改为内部收集 `log_stream` 为 `Vec<CommitEntry>`（向后兼容）。理由：vcslog-framework D15 已识别大仓库 P0 风险；复用 file-indexing 已验证的流式模式（`indexing/mod.rs:418`）。
- **D7 不实现 GPG 签名状态**：`VcsLogProvider` trait 不新增 `get_signature_status` 方法，`GitLogProvider` 不实现 GPG 签名状态获取。GPG 签名状态留给后续 change（vcslog-framework D10 预留位）。理由：GPG 签名状态需 `git log %G?` 命令解析，属"git log 命令构造与解析"的扩展，本 change 聚焦核心 Log 集成。
- **D8 head handler 统一抽象**：既有 `/repos/:id/head`（`api.rs:2660-2697`）内联 `symbolic-ref`/`rev-parse` 重复实现 detached 判定，未复用 `GitCommandRunner::symbolic_ref_short_head` 三态语义。本 change 新增 `/api/repositories/:repo_id/head` 复用 `GitRepository.current_branch`（`Option<GitBranch>`，detached 时 None）+ `current_head`（`Option<String>`）+ `state`（`GitRepositoryState`，含 Merging/Rebasing 等），消除重复。既有 `/repos/:id/head` 保留兼容（响应结构不变）。理由：消除重复实现，复用 git-repo-model 已交付的 `GitRepository` 字段。
- **D9 GitCommandExecutor 不持有写操作锁**：`GitCommandExecutor` 的写操作方法不自行获取 `InterProcessLock`（既有 `/repos/:id/*` 写端点 handler 已持锁），仅在 handler 持锁后调用 `GitCommandExecutor::stage`/`commit`/`fetch` 等。`refresh_state` 在写操作返回后调用，不持写锁（避免死锁）。理由：避免双重锁死锁；既有锁机制保持不变。

# 待解决问题

- CONFIRM: 用户已确认（2026-10-29）目标、范围、关键决定 D1-D9、验收标准 A1-A10、非目标。推进到 Build。
  - **目标**：参考 Rebased git4idea 抽象，为 Heimdall 建立 Git4Idea 命令框架（GitCommandExecutor 包装器 + GitCommandRunnerExt trait + 写操作后 refresh_state）与 Git Log 集成（GitLogProvider 生产实现 + log 流式改造 + /api/repositories/:repo_id/log + /head 路由），复用已归档 git-repo-model 的 GitRepository 实体，替换 vcslog-framework 的 MockVcsLogProvider。
  - **范围**：6 项功能（GitCommandExecutor 包装器 / GitCommandRunnerExt trait / GitExecutor::log 流式改造 / GitLogProvider 生产实现 / 路由迁移 log+head / head handler 统一抽象）+ crates/git-cmd/ 接入 workspace + 跨平台处理。
  - **关键决定**：D1 新建 crates/git-cmd/ crate；D2 GitCommandRunnerExt trait 依赖反转；D3 写操作后 refresh_state（best-effort）；D4 仅迁移 log/head 路由；D5 GitLogProvider 生产实现替换 Mock；D6 log 流式改造；D7 不实现 GPG；D8 head handler 统一抽象；D9 GitCommandExecutor 不持写锁。
  - **验收标准**：A1-A10（10 项，含功能 8 项 + 架构 1 项 + 跨平台 1 项 + 性能 1 项）。
  - **非目标**：Git 仓库模型本身、Git 变更跟踪、VcsLog 框架核心基座、Diff Viewer、其他写操作路由迁移、GPG 签名状态、Git4Idea 完整命令编排、既有路由响应结构破坏性变更、PermanentGraph/VisibleGraph、SQLite 索引、多 root 合并。

# 验证预期

- 后端构建（`cargo build --release`）成功，新增 `crates/git-cmd/` crate 编译通过，无循环依赖（`cargo tree --workspace --no-dedupe -e features`）。
- 单元测试（`crates/git-cmd/src/lib.rs` / `log_provider.rs` 内联 `#[cfg(test)]`）：
  - `GitCommandExecutor` 包装器：写操作后 `refresh_state` 被调用（Mock `GitCommandRunnerExt` + 断言 `refresh_state` 调用次数）
  - `GitCommandRunnerExt` trait：`log_stream` 流式读取（Mock 返回多行 stdout + 断言逐行 yield）
  - `GitLogProvider`：`read_recent_commits` 返回真实 `DetailedLogData`（Mock `GitCommandRunnerExt` + Mock `GitRepositoryManager`）
  - `GitLogProvider`：`get_current_branch` / `get_current_user` 通过 `GitRepository` 字段返回
  - refresh_state best-effort：写操作成功 + refresh_state 失败时主操作仍返回成功（不阻塞）
- 集成测试（`backend/src/api.rs` 内联或 `crates/git-cmd/tests/`）：
  - `GET /api/repositories/:repo_id/log` 返回 `{ current_head, commits: Vec<CommitEntry>, has_more }`
  - `GET /api/repositories/:repo_id/head` 返回 `{ current_head, current_branch, detached, op_in_progress }`
  - 既有 `GET /repos/:id/log` + `/repos/:id/head` 响应头含 `Deprecation: true`
  - 写操作（stage/commit/fetch）后 `refresh_state` 被调用（通过 `/api/repositories/:repo_id/state` 状态变化断言）
- E2E 测试（`frontend/tests/git4idea-cmd-test.mjs`）：
  - A1 GitCommandExecutor 包装器创建（通过写操作后 state 变化间接断言）
  - A2 写操作后 refresh_state 被调用（stage 文件后 GET /state 反映变化）
  - A3 /api/repositories/:repo_id/log + /head 路由可用
  - A4 GitLogProvider 返回真实 git log 数据（非 Mock 空数据）
  - A5 大仓库（10000+ commit）流式读取不阻塞（通过超时断言）
  - A6 crates/git-cmd/ 接入 workspace（cargo build 成功）
  - A7 GitCommandRunnerExt trait 实现完整
  - A8 head handler 统一抽象（detached HEAD 时 current_branch 为 null）
  - A9 跨平台（Windows 路径分隔符 + CRLF）
  - A10 性能（单仓库 log < 2s/1000 commit）
- 验证命令：`bash scripts/run-verification.sh`（含 `git4idea-cmd-test.mjs`），3 连跑稳定 + 断言鉴别力受控实验
