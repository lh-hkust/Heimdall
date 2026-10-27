# Git 仓库模型 followup——实施决策回顾与后续 change 拆分建议

> 本文档为 `phase-2-vcs-platform/01-git-repository-model.md` proposal 的 followup，记录
> git-repo-model change 实施后的设计决策、与原 proposal 01 的差异、后续 change 拆分建议、
> API 路由策略、P0/P1 审视修复回顾。本文件由 Comet Native git-repo-model change Build
> 阶段生成（D12 入库策略：仓库内 + 仓库外镜像）。

## 实施决策回顾

### D1 代码组织

新建 4 个独立 crate（Cargo workspace），对齐 proposal §4.1 建议与 Rebased 原项目模块边界。
workspace 根 `Cargo.toml` 声明 member；`backend/` 保留主 bin；4 个新 crate 位于 `crates/` 目录：

- `crates/git-repo`：仓库实体抽象 + 状态机 + Manager
- `crates/git-discovery`：仓库发现 + `.gitmodules` 解析 + worktree 识别
- `crates/git-remote`：`GitRemote` / `GitRemotes` 远程配置模型 + URL 脱敏
- `crates/git-worktree`：`GitWorktree` 识别（仅 list，不含 add/remove）

### D2 UI 集成范围

本 change 仅后端模型 + REST API；UI 状态栏留后续 change；额外输出本 proposal 文档到
`docs/proposals/phase-2-vcs-platform/01-git-repo-model-followup.md`（仓库内 git 追踪）+
`<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-2-vcs-platform\01-git-repo-model-followup.md`
（仓库外本地镜像）。

### D3 状态检测策略

VFS notify 监听 `.git` 元数据变化 + 关键 git 命令执行后主动刷新（双保险）。

### D4 范围裁剪

多仓库映射 + 子模块识别 + Worktree 仅识别（不实现 add/remove 操作）。

### D5 capability spec 归属

新增 `git-repo-model` capability spec（位于 `docs/comet/specs/git-repo-model/spec.md`）。

### D6 workspace target-dir 与 profile 归属（审视 A.3 + A.1 修复）

- 根 `Cargo.toml` `[workspace]` 段（无 `target-dir`，因 `[workspace] target-dir` 不是
  Cargo 支持的 manifest key）
- `.cargo/config.toml` `[build] target-dir = "backend/target"` 保持
  `backend/target/release/heimdall` 路径不变
- `[profile.release]` 从 `backend/Cargo.toml` 整体迁移到根 `Cargo.toml`（workspace root
  独占 profile，member crate profile 被忽略）
- 删除 `backend/Cargo.lock`，根 `Cargo.lock` 为唯一 lockfile
- 更新 `run-verification.sh`、`scripts/build-dist.ps1`、`scripts/build-dist.sh`、
  `githooks/pre-commit` 中对 `backend/Cargo.lock` 的引用

### D7 VFS notify 监听 .git/ 元数据策略（审视 C.1 + C.3 修复）

- 复用既有 `VirtualFileSystem::start_watcher`（递归监听项目根已含 `.git/`）
- 新增 `WatcherKind` 枚举（`Indexing` / `GitDir`）+ `start_watcher_with_kind(&project_root, kind)` API
- watchers HashMap key 改为 `(project_key, WatcherKind)` 复合 key，允许同一 project 注册多个不同用途的 watcher，避免互相移除
- 事件 sink 链中根据 path 是否以 `.git/` 开头分发到 `GitRepositoryManager` 的 `on_git_change` 回调

### D8 refresh_state 超时/重试/回退策略（审视 D.1 修复，回应用户问题"状态检测，有没有超时重试机制"）

- `refresh_state` 调用 `GitExecutor` 简单命令（rev-parse/branch/remote）超时 15s（沿用
  `SIMPLE_OP_TIMEOUT`）
- **失败时不重试**（避免雪崩），**保留旧 state**（避免抖动），记录 warning 日志
- VFS notify 会在下次 `.git/` 变化时再次触发 `refresh_state`
- 定期主动刷新（每 60s）作为 VFS notify 事件丢失的兜底
- 定期刷新与 VFS notify 触发的刷新通过 `tokio::sync::Mutex` 串行化避免竞态

### D9 既有 GitExecutor 方法迁移（审视 E.1-E.5 + B.2 修复）

- 4 个新 crate 仅定义数据模型 + From 转换 impl，不复用既有
  `GitExecutor::op_in_progress`/`worktrees`/`remotes`/`submodules`/`is_git_repo`
- 将这些函数从 `backend/src/git.rs` 迁移到对应 crate 并提升为 `pub`
- `op_in_progress` 扩展增加 BISECT_LOG 检测，返回 `Option<GitRepositoryState>`
- 状态机优先级：`Rebasing > Merging > CherryPicking > Reverting > Bisecting > Normal`

### D10 remote URL 脱敏（审视 D.1 修复）

- `GitRemote::fetch_url` / `push_url` 序列化时移除 URL 中的 `user:password@` 部分
- `crates/git-remote/src/lib.rs` 实现 `sanitize_url(url: &str) -> String`
- 原始 URL 不通过任何 API 暴露

### D11 .git/ 目录被删除/重命名处理（审视 F.1 + F.2 修复）

- VFS notify 检测 `.git/` 目录删除/重命名事件时，`GitRepositoryManager` 移除该 GitRepository
  实体（从 Vec 中移除）
- 后续 `GET /api/repositories/:repo_id` 返回 404
- 不扩展 `GitRepositoryState` 枚举（不新增 Missing 变体）

### D12 proposal 文档入库策略（审视 I.1 修复）

- proposal 文档同时复制到仓库内 `docs/proposals/phase-2-vcs-platform/01-git-repo-model-followup.md`（git 追踪）
- 仓库外路径 `<local-workspace>\...` 仅作本地镜像
- CI 仅验证仓库内文档存在

### D13 性能阈值调整（审视 E.2 + A-4 修复）

- A4 VFS notify 触发状态刷新响应时间阈值改为 < 500ms（含 VFS debounce 100-250ms + reactor
  调度 + refresh_state git 命令 ~15ms + API 响应）
- A2 单仓库发现 < 100ms 明确为「不含子进程执行时间，仅 Discoverer 函数自身开销」
- A8.1 二进制大小阈值改为 < 12MB（与 `run-verification.sh` / `scripts/run-verification.ps1`
  `BIN_SIZE_LIMIT_BYTES` 一致；R3 P2 统一：用户明确「二进制上限可放宽 12MB 甚至 40MB 内均可，
  内存消耗极低才是核心目标」，实测约 6.99MB，8MB 阈值余量仅 12.6% 偏紧）
- 性能验收取 5 次采样去掉最高最低后取中位数 < 阈值
- CI 性能阈值放宽 2x

## 与原 proposal 01 的差异

| 维度 | 原 proposal 01 | 实施后（本 change） |
|---|---|---|
| crate 拆分 | §4.1 建议 4 crate | 实际采用 workspace 多 crate，4 crate 位于 `crates/` 目录 |
| UI 集成范围 | §3.3 提到状态栏显示分支 | 仅后端模型 + API，UI 留给后续 change |
| 状态检测策略 | §4.4 列为技术选型点 | VFS notify + 关键命令后主动刷新双保险（D3） |
| 范围裁剪 | §1.2 列出多仓库/子模块/worktree | 多仓库映射 + 子模块识别 + worktree 仅识别（D4） |
| target-dir | proposal 未提及 | 显式声明 `target-dir = "backend/target"` 保持路径不变（D6） |
| profile 归属 | proposal 未提及 | `[profile.release]` 迁移到 workspace root（D6） |
| Cargo.lock | proposal 未提及 | 单一 lockfile（D6） |
| VFS watcher | proposal 未提及 | WatcherKind 复合 key 多 watcher 共存（D7） |
| refresh_state 重试 | proposal 未提及 | 不重试 + 保留旧 state + 定期刷新兜底（D8） |
| 既有 GitExecutor 方法 | proposal 未提及 | 迁移到 crate 并提升 pub（D9） |
| remote URL 脱敏 | proposal 未提及 | 移除 user:password@（D10） |
| .git/ 删除处理 | proposal 未提及 | 移除实体返回 404（D11） |
| proposal 文档入库 | proposal 未提及 | 仓库内 + 仓库外镜像（D12） |
| 性能阈值 | §5.2 < 200ms | A4 < 500ms（含 debounce）；A2 < 100ms 不含子进程；A8.1 < 12MB（D13 + R3 P2） |

## 后续 change 拆分建议

### 3.3.2 Git 变更跟踪

- 复用本 change 的 `GitRepository` 实体作为变更跟踪的仓库上下文
- 在 `GitRepository` 基础上新增 `GitChangeTracker`，调用 `git status --porcelain=v1` 解析
- 复用本 change 的 `GitRepositoryManager::find_repo_for_path` 定位文件所属仓库
- 路由：新增 `GET /api/repositories/:repo_id/changes`（基于 `GitRepository` 而非 `project_id`）

### 3.4.1 Git4Idea 命令框架

- 复用本 change 的 `GitRepositoryManager` 作为命令执行上下文
- 在 `GitRepository` 基础上新增 `GitCommandExecutor`，持有 `Arc<GitRepository>` 引用
- 命令执行后调用 `GitRepository::refresh_state`（本 change D3 双保险的第二保险）
- 路由：逐步迁移既有 `/repos/:id/*` 到 `/api/repositories/:repo_id/*`

### 3.4.2 Git Log 集成

- 复用本 change 的 `GitRepository` 实体作为 log 查询的仓库上下文
- 路由：新增 `GET /api/repositories/:repo_id/log`
- 基于 `GitRepository.current_head` 提供 HEAD 锚点

## API 路由策略

### 既有 `/repos/:id/*` 与新增 `/api/repositories/*` 的兼容策略

- 本 change 新增 `/api/repositories`、`/api/repositories/:repo_id`、`/api/repositories/:repo_id/state`、
  `/api/repositories/:repo_id/remotes`、`/api/repositories/:repo_id/branches`、
  `/api/repositories/:repo_id/worktrees` 只读路由
- 既有 `/repos/:id/*` 路由的接口签名与响应结构保持向后兼容
- 本 change 允许在既有路由处理函数末尾追加 `refresh_state` 调用（best-effort，不改变响应结构）
- 后续 change 逐步迁移前端到 `/api/repositories/*`

### repo_id 与 project_id 命名空间

- `project_id` = SHA-256(project_path) 前 32 hex，用于 `/repos/:id/*` 路由
- `repo_id` = SHA-256(repo_root_path) 前 32 hex，用于 `/api/repositories/:repo_id/*` 路由
- 若项目根 = 仓库根，`project_id == repo_id`，但用户感知行为上仍是两个独立 ID
- 路由前缀 `/repos` 与 `/api/repositories` 足够区分，不冲突

## P0/P1 审视修复回顾

### 4 维度并行审视发现的 8 项 P0 阻塞问题（全部已修复）

1. **workspace target-dir 未声明** → D6 显式声明 `.cargo/config.toml [build] target-dir`
2. **VFS start_watcher 不支持 .git 子路径** → D7 WatcherKind 复合 key
3. **多仓库 VFS watchers key 冲突** → D7 `(project_key, WatcherKind)` 复合 key
4. **A4 < 200ms 与 VFS notify debounce 物理冲突** → D13 阈值改 < 500ms
5. **spec 未要求 Build 后 grep run-verification.sh 确认 git-repo-model.mjs 接入** → 孤儿测试防护
6. **remote URL 含 token** → D10 sanitize_url 脱敏
7. **.git/ 目录被整体删除** → D11 移除实体返回 404
8. **Non-goals 与 A4.1 矛盾** → 允许追加 refresh_state 调用

### 用户问题"状态检测，有没有超时重试机制"

- D8 + A3.8 已写入 spec：refresh_state 失败时**不重试**（避免雪崩），**保留旧 state**（避免抖动），
  记录 warning 日志；VFS notify 会在下次 `.git/` 变化时再次触发；定期主动刷新（每 60s）作为兜底
- 定期刷新与 VFS notify 触发的刷新通过 `tokio::sync::Mutex` 串行化避免竞态
