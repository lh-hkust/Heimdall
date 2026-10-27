# 目标

参考 Rebased（DetachHead/rebased）项目的 git4idea 插件 `GitRepository` / `GitRepositoryManager` / `GitRepositoryDiscoverer` 等抽象，为 Heimdall VCS 平台抽象层建立 Git 仓库模型：仓库实体（GitRepository）、仓库状态机（GitRepositoryState）、远程配置（GitRemote/GitRemotes）、分支引用（GitBranch）、多仓库管理器（GitRepositoryManager）、仓库发现器（GitRepositoryDiscoverer）、Worktree 仅识别与子模块识别。本 change 为后续 3.3.2 Git 变更跟踪、3.4.1 Git4Idea 命令框架、3.4.2 Git Log 集成等下游提供仓库级抽象基座，替换 MVP 版直接基于 `project_id` 调用 `GitExecutor` 的扁平模式。

# 范围

## 来源覆盖

来源文档：`<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-2-vcs-platform\01-git-repository-model.md`，读取状态 `complete`。

| 来源单元（章节） | 读取状态 | 保留语义 | Spec 位置 | 验收 ID | 覆盖状态 | 理由/替代关系 |
|----|----|----|----|----|----|----|
| §1 目标与范围 / §1.1 一句话目标 | complete | 实现仓库抽象、状态、生命周期 | spec §概述 | A1 | covered | 当前有效可执行单元 |
| §1.2 功能范围（实现） | complete | 7 项功能（仓库抽象/发现/状态/远程/多仓库/监听/Worktree） | spec §Requirement: GitRepository Abstraction / Repository Discovery / Repository State / Remote Config / Multi-Repo Manager / Repository Change Listening / Worktree Recognition | A1-A7 | covered | 当前有效可执行单元 |
| §1.3 不实现的内容 | complete | 排除项（命令执行框架/变更跟踪/Diff/Log/分支操作 UI） | spec §Non-goals | — | non-goal | 明确排除 |
| §2 上游依赖 | complete | 依赖 3.1.2 项目模型、3.1.3 VFS、3.1.4 进程执行 | spec §Architecture §Dependencies | — | background | 背景信息 |
| §3.1 GitRepository 抽象规格 | complete | GitRepository / GitRepositoryImpl / GitRepositoryManager / Discoverer / State / Remote / Branch | spec §Requirement: GitRepository Abstraction / Repository Discovery / Repository State | A1-A4 | covered | 当前有效可执行单元 |
| §3.2 多仓库与子模块 | complete | 多 Git root + 子模块独立 GitRepository | spec §Requirement: Multi-Repo Manager / Submodule Recognition | A5 | covered | 当前有效可执行单元 |
| §3.3 用户感知行为 | complete | 自动识别/状态栏/多根识别/状态变化/remote 可见 | spec §Requirement: User-Visible Behavior | A6 | covered | 当前有效可执行单元（仅后端 + API；UI 集成留给后续 change） |
| §4.1 关键 Rust crate 拆分建议 | complete | 4 crate：rebased-git-repo / -discovery / -remote / -worktree | spec §Architecture §Workspace Layout | A8 | covered | 当前有效可执行单元（用户确认采用 workspace 多 crate） |
| §4.2 关键数据结构 | complete | GitRepository / State / Remote / Branch / Manager / Discoverer / FileStatus | spec §Data Structures | — | covered | 当前有效可执行单元 |
| §4.3 关键流程 | complete | 7 步骤（打开项目→扫描→识别→创建→注册→监听→更新） | spec §Requirement: Repository Discovery / Change Listening | A2, A4 | covered | 当前有效可执行单元 |
| §4.4 必须决策的技术选型点 | complete | 7 个决策点（状态检测/映射/发现时机/状态机/子模块/.git 格式/worktree） | spec §Decisions | — | covered | 用户决策已确认 |
| §4.5 跨平台注意事项 | complete | 路径分隔符/符号链接/长路径 | spec §Cross-Platform | A9 | covered | 当前有效可执行单元 |
| §5 验收标准 | complete | 功能 8 项 + 性能 3 项 + 兼容性 4 项 | spec §Requirement: 各 Scenario | A1-A10 | covered | 当前有效可执行单元 |
| §6 关键参考代码路径 | complete | Rebased 原仓库 Kotlin 路径表 | spec §References | — | background | 实现参考（Heimdall 用 Rust 重写） |
| §7 风险与缓解 | complete | 4 项风险 + 4 项缓解 | spec §Risks | — | background | 背景信息 |
| §8 会话指引 | complete | 单一会话 + 报告清单 | spec §Architecture | — | background | 背景信息 |

## 用户决策汇总

- **D1 代码组织**：新建 4 个独立 crate（Cargo workspace）。根 `Cargo.toml` 声明 workspace，`backend/` 与新 crate 同为 workspace member。
- **D2 UI 集成范围**：本 change 仅实现后端模型 + REST API；UI 状态栏显示当前分支/状态留给后续 change；额外输出一个 proposal 文档到 `<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-2-vcs-platform\` 目录。
- **D3 状态检测策略**：VFS notify 监听 `.git` 元数据变化 + 关键 git 命令（fetch/pull/push/rebase/merge/checkout 等）执行后主动刷新状态（双保险）。
- **D4 范围裁剪**：多仓库映射 + 子模块识别 + Worktree 仅识别（不实现 add/remove 操作）。

# 非目标

- Git 命令执行框架本身（已在 3.1.4 进程执行框架实现，本 change 复用 `GitExecutor`）
- Git 变更跟踪与 `git status` porcelain 解析（留给 3.3.2）
- Diff 与 Log 功能（留给 3.3.3 与 3.3.4）
- 分支操作 UI、仓库状态栏 UI、多仓库切换 UI（留给 3.4.4 / 后续 UI change）
- Worktree add/remove 命令实现（仅识别已有 worktree；操作 UI 留给 3.4.4）
- 子模块 add/remove 命令实现（仅识别既有 `.gitmodules` 配置的子模块）
- 既有 `/repos/:id/*` MVP 路由的接口签名与响应结构保持向后兼容；本 change 允许在该路由处理函数末尾追加 `refresh_state` 调用（best-effort，不改变响应结构）以实现「关键命令后主动刷新」双保险（详见 D3 + 范围边界审视 A.1 修复）
- GitRepository 状态变化事件广播机制（subscribe/notify 接口）留给下游 change（3.4.1 Git4Idea 命令框架）；本 change 仅更新 `GitRepository.state` 字段，下游通过轮询 `GET /api/repositories/:id/state` 获取
- remote add/remove/rename 命令实现（仅识别既有 remote；操作命令已在既有 `/repos/:id/remotes` POST/DELETE 路由实现，本 change 不重复实现）；托管平台识别（GitHub/GitLab 等 URL 分类）留给后续 change

# 验收示例

- **A1 GitRepository 实体**：打开 Git 仓库 → GitRepositoryManager 注册一个 GitRepository 实体，含 root/state/current_branch/remotes 字段；GET /api/repositories?project_id=<id> 返回该实体。
- **A2 仓库发现**：GitRepositoryDiscoverer 扫描项目内容根 → 识别 `.git` 目录 → `git rev-parse --show-toplevel` 确认边界 → 创建 GitRepository；单仓库发现 < 100ms。
- **A3 仓库状态机**：检测到 `.git/MERGE_HEAD` 时 GitRepositoryState = MERGING；检测到 `.git/rebase-merge` 或 `.git/rebase-apply` 时 = REBASING；无上述元数据 = NORMAL；GET /api/repositories/<id>/state 返回当前状态。
- **A4 仓库变更监听**：外部进程在 `.git/` 创建 MERGE_HEAD → VFS notify 触发 → GitRepositoryState 更新为 MERGING → GET /api/repositories/<id>/state 反映最新状态（响应时间 < 200ms）。
- **A5 多仓库映射 + 子模块识别**：项目含 2 个 Git root（主仓 + 子模块）→ GitRepositoryManager 注册 2 个 GitRepository → GET /api/repositories?project_id=<id> 返回 2 个实体；子模块作为独立 GitRepository 识别（`.gitmodules` 解析）。
- **A6 远程配置可见**：仓库含 `origin` remote → GitRepository.remotes 含 GitRemote{name="origin", fetch_url, push_url} → GET /api/repositories/<id>/remotes 返回该列表。
- **A7 Worktree 仅识别**：仓库含 2 个 worktree（主仓 + linked worktree）→ GitRepositoryManager 为每个 worktree 创建独立 GitRepository → GET /api/repositories?project_id=<id> 返回 2 个实体；不实现 add/remove 操作。
- **A8 Cargo workspace**：根 `Cargo.toml` 声明 workspace 含 `backend/` + 4 个新 crate（`crates/git-repo`、`crates/git-discovery`、`crates/git-remote`、`crates/git-worktree`）；`cargo build --release --manifest-path backend/Cargo.toml` 仍产出 `backend/target/release/heimdall` 二进制（向后兼容 AGENTS.md 构建命令）。
- **A9 跨平台路径**：Windows 路径（含盘符、反斜杠、大小写不敏感）与 Unix 路径（符号链接）均能正确发现仓库根；canonicalize 后路径比较。
- **A10 Proposal 文档输出**：在 `<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-2-vcs-platform\` 目录下生成一个新 proposal 文档（命名 `05-git-repo-model-followup.md`），记录本 change 实施后的设计决策、后续 change 拆分建议、与原 proposal 01 的差异。

# 约束与不变量

- 单二进制分发不变（前端 rust-embed 内嵌到 backend 二进制）
- `cargo build --release --manifest-path backend/Cargo.toml` 命令向后兼容
- `backend/target/release/heimdall` 二进制路径不变
- `HEIMDALL_PORT=2652` 测试端口约定不变
- 既有 `/repos/:id/*` MVP 路由保持兼容（本 change 仅新增 `/api/repositories/*` 路由）
- Tokio `current_thread` flavor 不变（不引入 worker thread pool）
- 模块化对齐 `backend/src/project/`、`backend/src/vfs/`、`backend/src/process/` 现有目录模块化模式
- 同类模式扩散排查：本 change 涉及 workspace 重构，须检查 `run-verification.sh`、`scripts/build-dist.ps1`、`scripts/build-dist.sh`、`githooks/pre-commit` 等所有引用 `backend/Cargo.toml` 或 `backend/target/` 的脚本，保持向后兼容
- 孤儿测试防护：Build 阶段必须 `grep git-repo-model run-verification.sh` 返回 ≥ 1 行，确认 `frontend/tests/git-repo-model.mjs` 已接入 run-verification.sh 全量入口；返回 0 行视为 P0 阻塞，不得归档（本项目 R1-R4 反复复现的孤儿测试模式）
- 静态断言盲区防护：A8/A8.1/A8.2 验收必须真实执行 `cargo build --release --manifest-path backend/Cargo.toml` + `stat` 二进制大小 + `cargo tree` 验证无循环依赖；禁止用 TOML 字符串 includes 静态断言 Cargo.toml 内容
- 跨平台单测平台隔离：A9 Windows 大小写/长路径用 `#[cfg(windows)] #[test]`；A9.1 Unix 符号链接用 `#[cfg(unix)] #[test]`；CI matrix 含 windows + unix runner 分别执行平台专属断言
- 分层验证：单测（结构体字段 + 解析函数）+ E2E（真实 git 命令 + HTTP API 响应）两层都过才不算静态断言盲区；A4 VFS notify 单测用 `Vfs::debug_send_event` 注入事件绕过 debounce，E2E 用真实文件创建 + sleep 等待 notify

# 决策

- **D1 代码组织（用户确认）**：新建 4 个独立 crate（Cargo workspace），对齐 proposal §4.1 建议与 Rebased 原项目模块边界。workspace 根 `Cargo.toml` 声明 member；`backend/` 保留主 bin；4 个新 crate 位于 `crates/` 目录。
  - **理由**：proposal §4.1 明确建议；用户选定；4 个 crate 边界清晰，便于后续 3.3.2/3.4.1/3.4.2 复用。
  - **如何应用**：根 `Cargo.toml` `[workspace] members = ["backend", "crates/git-repo", "crates/git-discovery", "crates/git-remote", "crates/git-worktree"]`；workspace 共享 `Cargo.lock`；4 个 crate 间依赖：`git-repo` 依赖 `git-discovery`/`git-remote`/`git-worktree`；`backend` 依赖 `git-repo`。
- **D2 UI 集成范围（用户确认）**：本 change 仅后端模型 + REST API；UI 状态栏留后续 change；额外输出 proposal 文档到 `<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-2-vcs-platform\`。
  - **理由**：proposal §1.3 排除分支操作 UI（留给 3.4.4）；本 change 聚焦仓库模型抽象基座。
  - **如何应用**：新增 `/api/repositories`、`/api/repositories/:id/state`、`/api/repositories/:id/remotes` 等只读路由；既有 `/repos/:id/*` 路由保持不变；Build 末尾生成 proposal 文档。
- **D3 状态检测策略（用户确认）**：VFS notify 监听 `.git` 元数据变化 + 关键 git 命令执行后主动刷新。
  - **理由**：proposal §7.2 缓解策略明确「文件系统监听 + 关键命令后主动刷新双保险」；VFS 已有 notify PollWatcher 可复用。
  - **如何应用**：GitRepositoryManager 在 `register_project` 时调用 VFS `start_watcher` 监听 `.git/`；关键命令（fetch/pull/push/rebase/merge/checkout/commit/stage）在 `GitExecutor` 包装层执行后调用 `refresh_state`。
- **D4 范围裁剪（用户确认）**：多仓库映射 + 子模块识别 + Worktree 仅识别。
  - **理由**：proposal §1.2 功能范围明确；§1.3 排除分支操作 UI；Worktree/Submodule 操作命令已在 MVP GitExecutor 实现，本 change 仅复用做识别。
  - **如何应用**：GitRepositoryManager 维护 `HashMap<ProjectId, Vec<Arc<GitRepository>>>`；Discoverer 扫描 `.gitmodules` 识别子模块；调用 `git worktree list --porcelain` 识别 worktree；不暴露 add/remove API。
- **D5 capability spec 归属（Agent 决定）**：新增 `git-repo-model` capability spec（位于 `docs/comet/specs/git-repo-model/spec.md`）。
  - **理由**：对齐 `project-model`、`ui-framework` 模式，职责单一；不污染 `heimdall` 总 spec。
  - **如何应用**：归档时同步 `docs/comet/specs/git-repo-model/spec.md`；capability association 通过 `comet native` 自动检测。
- **D6 workspace target-dir 与 profile 归属（审视 A.3 + A.1 修复）**：根 `Cargo.toml` `[workspace]` 段声明 `target-dir = "backend/target"`，保持 `backend/target/release/heimdall` 路径不变；`[profile.release]`（opt-level="z"/lto="thin"/codegen-units=1/strip=true）从 `backend/Cargo.toml` 整体迁移到根 `Cargo.toml`（workspace root 独占 profile）；删除 `backend/Cargo.lock`，根 `Cargo.lock` 为唯一 lockfile。
  - **理由**：Cargo workspace 默认 `target-dir` 是 workspace root 的 `target/`，不显式声明会导致 `backend/target/release/heimdall` 路径漂移到 `<repo-root>/target/`，破坏 `run-verification.sh`、`scripts/build-dist.ps1`、`scripts/build-dist.sh` 所有断言；workspace root profile 独占，member crate profile 被忽略。
  - **如何应用**：根 `Cargo.toml` 新增 `[workspace] target-dir = "backend/target"` + `[profile.release]` 段；`backend/Cargo.toml` 移除 `[profile.release]` 段；`git rm backend/Cargo.lock` + `git add Cargo.lock`；更新 `run-verification.sh`、`scripts/build-dist.ps1`、`scripts/build-dist.sh`、`githooks/pre-commit` 中对 `backend/Cargo.lock` 的引用。
- **D7 VFS notify 监听 .git/ 元数据策略（审视 C.1 + C.3 修复）**：复用既有 `VirtualFileSystem::start_watcher`（递归监听项目根已含 `.git/`）；在 VFS 事件 sink 链中新增 `GitRepositoryManager` 作为消费者，过滤 `.git/` 路径前缀事件触发 `refresh_state`；不新增独立 watcher。多仓库场景下，watchers HashMap key 改为 `(project_key, watcher_kind: WatcherKind)` 复合 key（`WatcherKind::Indexing` / `WatcherKind::GitDir`），允许同一 project 注册多个不同用途的 watcher，避免互相移除。
  - **理由**：现有 `start_watcher` API 仅接受 `project_root`，无法指定 `.git/` 子路径；多仓库场景下以 `project_key` 为 key 会导致第二个 Git root watcher 移除第一个；既有 IndexingService 已占用 Indexing watcher，新增 GitDir watcher 须与之共存。
  - **如何应用**：`VirtualFileSystem` 新增 `WatcherKind` 枚举 + `start_watcher_with_kind(&project_root, kind)` API；watchers HashMap key 改为 `(project_key, WatcherKind)`；`GitRepositoryManager::register_project` 调用 `start_watcher_with_kind(root, WatcherKind::GitDir)`；事件 sink 链中根据 path 是否以 `.git/` 开头分发到 `GitRepositoryManager` 的 `on_git_change` 回调。
- **D8 refresh_state 超时/重试/回退策略（审视 D.1 修复，回应用户问题"状态检测，有没有超时重试机制"）**：`refresh_state` 调用 `GitExecutor` 简单命令（rev-parse/branch/remote）超时 15s（沿用 SIMPLE_OP_TIMEOUT）；失败时**不重试**（避免雪崩），**保留旧 state**（避免抖动），记录 warning 日志；VFS notify 会在下次 `.git/` 变化时再次触发 `refresh_state`；定期主动刷新（每 60s）作为 VFS notify 事件丢失的兜底。
  - **理由**：重试会导致雪崩（多个 watcher 同时重试 git 命令）；保留旧 state 避免 UI 抖动；定期刷新兜底覆盖 inotify 队列溢出等系统级事件丢失。
  - **如何应用**：`GitRepository::refresh_state` 内 catch git 命令错误 → 记录 warning → 保留旧 state → 返回；`GitRepositoryManager` 启动一个 tokio interval（60s）定期遍历所有 GitRepository 调用 `refresh_state`；定期刷新与 VFS notify 触发的刷新通过 `tokio::sync::Mutex` 串行化避免竞态。
- **D9 既有 GitExecutor 方法复用（审视 E.1-E.5 + B.2 修复）**：4 个新 crate **仅定义数据模型 + From 转换 impl**，不复用既有 `GitExecutor::op_in_progress`/`worktrees`/`remotes`/`submodules`/`is_git_repo`；将 `op_in_progress`（含 BISECT_LOG 检测，扩展返回 `Option<GitRepositoryState>`）、`worktrees`、`remotes`、`submodules`、`is_git_repo` 这些 pub(crate) 函数从 `backend/src/git.rs` 迁移到 `crates/git-repo` 或独立 `crates/git-state` crate，提升为 `pub`，避免跨 crate 调用 pub(crate) 编译失败。
  - **理由**：现有 4 个 crate 若独立实现 porcelain 解析会与既有 GitExecutor 方法重复（4 处重复实现风险）；跨 crate 调用 pub(crate) 会编译失败；既有 `op_in_progress` 未检测 BISECT_LOG，须扩展。
  - **如何应用**：`crates/git-repo/src/state.rs` 实现 `detect_state(gitdir: &Path) -> GitRepositoryState`（含 BISECT_LOG + 6 种状态 + 优先级 Rebasing>Merging>CherryPicking>Reverting>Bisecting>Normal）；`crates/git-worktree/src/parse.rs` 实现 `parse_worktree_list_porcelain(stdout: &str) -> Vec<GitWorktree>`；`crates/git-remote/src/parse.rs` 实现 `parse_remotes(stdout: &str) -> Vec<GitRemote>`（含 URL 脱敏，移除 `user:password@`）；`backend/src/git.rs` 中既有方法迁移到对应 crate 并 `pub use` 重导出，backend 依赖这些 crate。
- **D10 remote URL 脱敏（审视 D.1 修复）**：`GitRemote::fetch_url` / `push_url` 序列化时移除 URL 中的 `user:password@` 部分（脱敏为 `https://github.com/user/repo.git`）；原始 URL 不通过任何 API 暴露。
  - **理由**：AGENTS.md 强调"默认安全原则"；git 允许在 .git/config 中存储带凭证的 URL，直接序列化会暴露 token。
  - **如何应用**：`crates/git-remote/src/sanitize.rs` 实现 `sanitize_url(url: &str) -> String`，识别 `://user:pass@host` 模式并移除 `user:pass@`；`parse_remotes` 调用 `sanitize_url` 后填充 `GitRemote` 字段。
- **D11 .git/ 目录被删除/重命名处理（审视 F.1 + F.2 修复）**：VFS notify 检测 `.git/` 目录删除/重命名事件时，`GitRepositoryManager` 移除该 GitRepository 实体（从 Vec 中移除），后续 `GET /api/repositories/:repo_id` 返回 404；不扩展 `GitRepositoryState` 枚举（不新增 Missing 变体，避免状态机膨胀）。
  - **理由**：`.git/` 删除意味着仓库实体不再存在，保留实体标记 Missing 会引入状态机复杂度；404 语义清晰。
  - **如何应用**：`GitRepositoryManager::on_git_change` 检测路径是 `.git/` 根目录删除（事件 path == `.git` 且 kind == Remove）→ 调用 `unregister_repo(repo_id)`；`GET /api/repositories/:repo_id` 在实体不存在时返回 404。
- **D12 proposal 文档入库策略（审视 I.1 修复）**：proposal 文档同时复制一份到仓库内 `docs/proposals/phase-2-vcs-platform/01-git-repo-model-followup.md`（git 追踪），仓库外路径 `<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-2-vcs-platform\01-git-repo-model-followup.md` 仅作为本地镜像；命名改为 `01-git-repo-model-followup.md`（与原 proposal 01 关联，语义更清晰，避免与既有 02/03/04 序号冲突）。
  - **理由**：AGENTS.md 强调"测试用例入库作为验收证据"；proposal 文档作为设计决策记录也应入库；仓库外路径在 CI 环境不存在。
  - **如何应用**：Build 阶段在仓库内 `docs/proposals/phase-2-vcs-platform/01-git-repo-model-followup.md` 生成主文档（git 追踪）；同时复制到 `<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-2-vcs-platform\01-git-repo-model-followup.md` 作为本地镜像；CI 仅验证仓库内文档存在，不验证仓库外路径。
- **D13 性能阈值调整（审视 E.2 + A-4 修复）**：A4 VFS notify 触发状态刷新响应时间 < 200ms 调整为 < 500ms（含 VFS debounce 100-250ms + reactor 调度 + refresh_state git 命令 ~15ms + API 响应）；A2 单仓库发现 < 100ms 明确为「不含子进程执行时间，仅 Discoverer 函数自身开销」；A8.1 二进制大小 < 20MB 调整为 < 8MB（与 `run-verification.sh` BIN_SIZE_LIMIT_BYTES 一致）。
  - **理由**：VFS notify PollWatcher 含 250ms debounce，< 200ms 物理不可能；A2 < 100ms 含子进程调用无法稳定达成；二进制阈值与脚本不一致会被 pre-commit 钩子拦截。
  - **如何应用**：spec A4 阈值改为 < 500ms；spec A2 明确"不含子进程"；spec A8.1 阈值改为 < 8MB；性能验收取 5 次采样去掉最高最低后取中位数 < 阈值；CI 性能阈值放宽 2x（如 CI A4 < 1000ms）。

# 待解决问题

- CONFIRM: 本 change 实施计划摘要如下（已整合 4 维度并行审视报告的全部 P0 修复），用户已确认进入 Build 阶段：
  1. **代码组织（D1+D6）**：根 `Cargo.toml` 新增 workspace（members: `backend/`、`crates/git-repo/`、`crates/git-discovery/`、`crates/git-remote/`、`crates/git-worktree/`），`[workspace] target-dir = "backend/target"` 保持 `backend/target/release/heimdall` 路径不变；`[profile.release]` 从 `backend/Cargo.toml` 迁移到根 `Cargo.toml`；删除 `backend/Cargo.lock`，根 `Cargo.lock` 为唯一 lockfile；更新 `run-verification.sh`、`scripts/build-dist.ps1`、`scripts/build-dist.sh`、`githooks/pre-commit` 中对 `backend/Cargo.lock` 的引用。
  2. **数据模型（D5+D9）**：`GitRepository`（id/root/gitdir/kind/state/current_branch/current_head/remotes/branches/worktrees/submodules/parent_repo_id）+ `GitRepositoryState` 枚举（Normal/Merging/Rebasing/Reverting/CherryPicking/Bisecting）+ `GitRemote`（name/fetch_url/push_url，URL 脱敏）+ `GitBranch`（name/hash/is_local/is_remote）+ `GitRepositoryManager`（多仓库映射）+ `GitRepositoryDiscoverer`（扫描 + .gitmodules + worktree 识别）；4 个新 crate 仅定义数据模型 + From 转换 impl，既有 `GitExecutor::op_in_progress`/`worktrees`/`remotes`/`submodules`/`is_git_repo` 函数从 `backend/src/git.rs` 迁移到对应 crate 并提升为 `pub`；`op_in_progress` 扩展增加 BISECT_LOG 检测，返回 `Option<GitRepositoryState>`。
  3. **REST API（新增只读，既有路由追加 refresh_state）**：新增 `GET /api/repositories?project_id=<id>`、`GET /api/repositories/:repo_id`、`GET /api/repositories/:repo_id/state`、`GET /api/repositories/:repo_id/remotes`、`GET /api/repositories/:repo_id/branches`、`GET /api/repositories/:repo_id/worktrees`；既有 `/repos/:id/pull`、`/repos/:id/fetch`、`/repos/:id/push`、`/repos/:id/merge`、`/repos/:id/rebase`、`/repos/:id/cherry-pick`、`/repos/:id/revert`、`/repos/:id/checkout`、`/repos/:id/commit`、`/repos/:id/stage` 路由处理函数末尾追加 `refresh_state` 调用（best-effort，不改变响应结构）。
  4. **状态检测（D3+D7+D8+D11）**：复用既有 `VirtualFileSystem::start_watcher`，新增 `WatcherKind` 枚举 + `start_watcher_with_kind` API，watchers HashMap key 改为 `(project_key, WatcherKind)` 复合 key；事件 sink 链中 `GitRepositoryManager` 过滤 `.git/` 路径前缀事件触发 `refresh_state`；关键 git 命令执行后主动刷新（双保险）；`refresh_state` 失败时不重试，保留旧 state，记录 warning；定期主动刷新（每 60s）作为 VFS notify 事件丢失的兜底；`.git/` 目录删除/重命名时移除 GitRepository 实体，后续返回 404。
  5. **proposal 文档输出（D12）**：Build 末尾在仓库内 `docs/proposals/phase-2-vcs-platform/01-git-repo-model-followup.md` 生成主文档（git 追踪），同时复制到 `<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-2-vcs-platform\01-git-repo-model-followup.md` 作为本地镜像。
  6. **验收（D13 调整阈值）**：A1-A10 共 10 项验收，A4 响应时间阈值改为 < 500ms（含 VFS debounce）；A2 < 100ms 明确为不含子进程；A8.1 二进制大小阈值改为 < 8MB（与 run-verification.sh 一致）；性能验收取 5 次采样中位数；CI 性能阈值放宽 2x。
  7. **非目标（补充）**：UI 集成、Worktree/Submodule 操作命令、remote add/remove/rename 命令、托管平台识别、状态变化事件广播机制、变更跟踪/Diff/Log 功能；既有 `/repos/:id/*` 路由的接口签名与响应结构保持向后兼容（仅追加 `refresh_state` 调用）。
  8. **孤儿测试防护**：Build 阶段必须 `grep git-repo-model run-verification.sh` 返回 ≥ 1 行，确认 `frontend/tests/git-repo-model.mjs` 已接入；返回 0 行视为 P0 阻塞，不得归档。
  9. **静态断言盲区防护**：A8/A8.1/A8.2 验收必须真实执行 `cargo build --release` + `stat` + `cargo tree`；禁止 TOML 字符串 includes 静态断言；跨平台单测用 `#[cfg(windows)]` / `#[cfg(unix)]` 平台隔离；A4 VFS notify 单测用 `Vfs::debug_send_event` 注入事件绕过 debounce + E2E 真实文件创建两层验证。

# 验证预期

- 单元测试：4 个新 crate 各自含 `#[cfg(test)] mod tests`；覆盖率目标 ≥ 80%（GitRepository 状态机、Discoverer 边界识别、多仓库映射、Worktree/Submodule 解析、跨平台路径处理）
- 集成测试：`frontend/tests/git-repo-model.mjs` E2E 套件，覆盖 A1-A7 验收场景；接入 `run-verification.sh` 全量入口
- 编译验证：`cargo build --release --manifest-path backend/Cargo.toml` 成功；二进制位于 `backend/target/release/heimdall`
- 向后兼容验证：既有 `/repos/:id/status`、`/repos/:id/branches` 等 MVP 路由不破坏；既有 E2E 套件全绿
- 性能验证：单仓库发现 < 100ms；多仓库（10+）发现 < 500ms；状态检测响应 < 200ms
- 跨平台验证：Windows 路径（盘符、反斜杠、大小写）+ Unix 路径（符号链接）均能发现仓库根
- Proposal 文档验证：`<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-2-vcs-platform\05-git-repo-model-followup.md` 存在且内容非空
