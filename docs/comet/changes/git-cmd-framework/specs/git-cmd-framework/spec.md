# Git 命令执行层缺口补齐（Git Command Execution Layer Gap Fill）完整目标规格

## 概述

本 capability 为 Heimdall Git 命令执行层补齐经三路 subagent 深度审视发现的真实缺口。原提案 §3.1-3.4 设想新建 `GitHandler`/`GitLineHandler`/`GitCompoundHandler` 三层 trait + `GitError` 体系 + `CancellationToken` + 审计脱敏层，但审视发现该设计基于错误事实前提（`GitCommandRunnerExt` trait 实际只有 1 个方法 `log_stream`，24 个写操作是 `GitExecutor` 固有方法非 trait），且 6 个对接点中至少 4 个"为抽象而抽象"（135 处调用直接用 `GitExecutor` 固有方法，无真实消费者）。

本 change 收缩为补齐审视发现的**真实缺口**：
1. **流式执行修复（P0）**：`spawn_log_stream` 丢弃 child 句柄 + 无 `kill_on_drop`，绕过 `ProcessExecutor` 导致 `CREATE_NO_WINDOW` 曾遗漏——改为统一 spawn 基座（`process::spawn`）+ 持有 child 句柄（`struct GitStream { child, stdout, stderr }`）+ drop 时 `start_kill` + reaper `timeout(3s, child.wait())`
2. **错误模式扩展**：`AppError` 新增 `signal_terminated`/`disk_full`/`repo_corrupt`/`network_reset`/`permission_denied` 变体，覆盖信号终止/磁盘满/仓库损坏/网络重置/文件系统权限（≠认证失败）等遗漏异常
3. **超时预算**：`GitCommandBudget` 四档（本地 15s/网络 300s/日志流 30s/clone 无超时），复用 `ProcessExecutor` 既有超时机制（不双层包裹，避免竞态）。`LogStream` 档为 2026-11-04 审计整改 G-05 新增。
4. **审计 DEBUG 级脱敏**：`sanitize_args(args, &sensitive_args)` 在 DEBUG 级 args 记录时将敏感索引位置参数替换为 `***`（INFO 级已不记 args）
5. **后端集成测试**：新增 `backend/tests/git_cmd_framework_integration.rs` 替代 E2E（框架层无新 HTTP 端点）

不新建 trait 层、不新建 `GitError`、不引入 `CancellationToken`/`GitCompoundHandler`。

## 架构

### Workspace 布局

```text
<repo-root>/
├── Cargo.toml                    # 既有：[workspace] members 不变
├── backend/                      # 既有：主 bin crate heimdall-backend
│   ├── Cargo.toml                # 既有：依赖不变
│   └── src/
│       ├── process/              # 既有：ProcessExecutor + GitExecutor
│       │   ├── executor.rs       # 修改：ProcessExecutor::execute 新增可选 cancel 钩子（供流式 child 清理）；DEBUG 级 args 脱敏
│       │   ├── spawn.rs          # 新增（审计 G-05）：统一 spawn 基座 base_command/configure_no_window/git_command
│       │   └── git_executor.rs   # 修改：新增 NETWORK_OP_TIMEOUT=300s / LOG_STREAM_TIMEOUT=30s；GitCommandBudget 四档；run_utf8 接受 sensitive_args
│       ├── git.rs                # 修改：错误模式表扩展（disk_full/repo_corrupt/network_reset/permission_denied）
│       ├── error.rs              # 修改：AppError 新增 signal_terminated/disk_full/repo_corrupt/network_reset/permission_denied 变体
│       ├── git_cmd_adapter.rs    # 修改：spawn_log_stream 改委托 ProcessExecutor + 持 child 句柄（GitStream struct）
│       └── ... (其他既有模块不变)
└── crates/
    └── git-cmd/                  # 既有 crate（本 change 不修改 trait，仅 backend 侧实现修复）
        └── src/
            └── lib.rs            # 不变：GitCommandRunnerExt trait + LogCommitEntry 保持向后兼容
```

### 关键设计决策（D1-D10）

- **D1 不新建 trait 层**：审视发现 135 处调用直接用 `GitExecutor` 固有方法，新增 `GitHandler::run` 与 `GitExecutor::run` 签名重叠且无新能力。复用既有 `GitExecutor` 60+ 固有方法。
- **D2 不新建 GitError 体系**：`AppError` 已有 30+ git 变体，直接在 AppError 扩展，避免双错误体系并存复杂度。
- **D3 不引入 CancellationToken**：前端零取消 UI，无真实消费者。若未来交付前端取消 UI 可再引入。
- **D4 超时预算复用 ProcessExecutor budget**：本地 15s、网络 300s、日志流 30s、clone 无超时；通过 `GitCommandBudget` 传递给 `ProcessExecutor::execute` 的 `config.timeout`，不在框架层再加 `tokio::select!` 包裹（避免双层超时竞态）。`LogStream` 变体由审计 G-05 新增，替代 adapter 私有 30s 常量。
- **D5 审计脱敏仅在 DEBUG 级**：`sanitize_args` 在 DEBUG 级 args 记录时生效（INFO 级已不记 args）。
- **D6 修复 spawn_log_stream 技术债**：统一经 `process::spawn::git_command`（等价委托路径），持有 child 句柄（`struct GitStream { child, stdout, stderr }`），drop 时 `start_kill()` + 专用 reaper 任务 `timeout(3s, child.wait())`，设置 `kill_on_drop(true)` + `CREATE_NO_WINDOW`。审计 G-06 将"`try_wait()` 即算 reap"修正为真正的 3s 有界 `wait()`。
- **D7 exit_code: Option<i32> 对齐**：`AppError::signal_terminated` 表达 exit_code=None（信号终止）。
- **D8 错误模式匹配表扩展**：在 `git.rs` 的 `AUTH_FAILURE_SIGNALS` + `is_auth_failure` 模式上扩展，新增 disk_full/repo_corrupt/network_reset/permission_denied 模式识别。
- **D9 测试改为后端集成测试**：新增 `backend/tests/git_cmd_framework_integration.rs`，不新增 E2E 套件。
- **D10 不实现 Git 版本检测全局缓存**：Heimdall 已强制 git 2.20+。

### 数据模型关系

```text
GitCommandBudget (backend/src/process/git_executor.rs)
  ├── Local: timeout = Some(15s)
  ├── Network: timeout = Some(300s)   # fetch/push/pull
  └── LongRunning: timeout = None     # clone，用户主动取消或应用退出清理

GitStream (backend/src/git_cmd_adapter.rs)   # P0 修复：持有 child 句柄
  ├── child: tokio::process::Child   # 不丢弃，drop 时 start_kill + reap
  └── lines: Lines<BufReader<ChildStdout>>   # impl Stream<Item = Result<LogCommitEntry, String>>

AppError 新增变体 (backend/src/error.rs)
  ├── SignalTerminated { signal: Option<i32> }   # exit_code=None，信号终止
  ├── DiskFull { stderr: String }
  ├── RepoCorrupt { stderr: String }
  ├── NetworkReset { stderr: String }
  └── PermissionDenied { path: String, stderr: String }   # 文件系统权限 ≠ AuthenticationFailed

错误模式匹配表 (backend/src/git.rs)
  ├── AUTH_FAILURE_SIGNALS (既有) → AuthenticationFailed
  ├── DISK_FULL_SIGNALS (新增) → DiskFull          # "No space left"
  ├── REPO_CORRUPT_SIGNALS (新增) → RepoCorrupt    # "bad ref"/"corrupt"/"not a git repository"
  ├── NETWORK_RESET_SIGNALS (新增) → NetworkReset  # "Connection reset"/"SSL"/"RPC failed"
  └── PERMISSION_DENIED_SIGNALS (新增) → PermissionDenied  # "Permission denied"（文件系统，非认证）
```

### 依赖关系

- **3.3.1 Git 仓库模型**（已归档）：`GitExecutor` 命令执行上下文（`GitRepository.root()`）
- **3.1.4 进程执行框架**（已归档）：`GitExecutor` 委托 `ProcessExecutor::execute`；`spawn_log_stream` 修复后委托 ProcessExecutor（或等价路径）
- **3.4.1 git4idea-cmd-framework**（已归档）：`GitCommandRunnerExt::log_stream` trait 不变，仅修复 backend 侧 `spawn_log_stream` 实现

### 生命周期

- **startup**：`AppState::new_with_config` 构造 `GitExecutor`（既有），`GitCommandBudget` 按命令类型选择（Local/Network/LongRunning）
- **命令执行**：handler 调 `GitExecutor::run(repo_root, args, complex)` → `ProcessExecutor::execute` → 返回 `GitOutput` 或 `AppError`
- **流式执行**：handler 调 `GitCommandRunnerExt::log_stream` → `spawn_log_stream`（修复后持 child 句柄）→ 返回 `Stream<LogCommitEntry>`
- **应用退出**：ProcessExecutor 路径靠 `kill_on_drop(true)`；`spawn_log_stream` 修复后 `GitStream::drop` 调 `start_kill` + reap（不再孤儿化）

## Requirement: 流式执行修复

`spawn_log_stream` 修复 P0 缺陷：丢弃 child 句柄 + 无 `kill_on_drop` + 绕过 ProcessExecutor。

### Scenario: A1 spawn_log_stream 持有 child 句柄并在 drop 时清理

Given 一个已注册的 `GitRepository`（`repo.root()` 为有效仓库根路径）
When 调用 `GitCommandRunnerExt::log_stream`（经 `spawn_log_stream` 实现）
Then `spawn_log_stream` 返回的 `Stream` 实际类型为 `GitStream`（或等价 struct），含字段：
- `child: Option<tokio::process::Child>`（持有；`Option` 便于 Drop 中 move 进 reaper）
- `stdout: Option<ChildStdout>` / `stderr: Option<ChildStderr>`（字节流；stderr piped 供错误分类）

And `GitStream` 设置 `child.kill_on_drop(true)`（drop 时自动 kill）
And Windows 下设置 `CREATE_NO_WINDOW`（统一 `process::spawn::configure_no_window`，`creation_flags(0x08000000)`）
And 当 `GitStream` 被 drop 时：
- `child.start_kill()` 被调用（发 SIGKILL/TerminateProcess）
- 专用 reaper 任务执行 `tokio::time::timeout(3s, child.wait())`（真正 reap；审计 G-06）
And 既有 `GitCommandRunnerExt::log_stream` 调用方（`GitLogProvider`）不受破坏（trait 签名见「2026-11-04 审计整改偏差」）

### Scenario: A1.1 spawn_log_stream 不再绕过 ProcessExecutor 的 Windows 防护

Given Windows 系统
When 检查 `spawn_log_stream` 实现（`backend/src/git_cmd_adapter.rs`）
Then `CREATE_NO_WINDOW` 标志已设置（与 `ProcessExecutor::execute` 一致）
And 不再依赖"手动补丁"，而是复用同一 `creation_flags` 设置路径（审计 G-05：`backend/src/process/spawn.rs` 的 `base_command`/`configure_no_window`）

### Scenario: A1.2 流式读取期间 reactor 不阻塞

Given 一个含 10000+ commit 的 Git 仓库
When 调用 `GitCommandRunnerExt::log_stream`（经修复后的 `spawn_log_stream`）
Then 流式读取使用 `tokio::process::Command` + 字节流 `read()` + 每块 `tokio::task::yield_now()`
And 不使用一次性 `read_to_string`（P0 风险，vcslog-framework D15）
And 10000 commit 读取期间 reactor 不阻塞（并发 `head` 请求响应 < 500ms）

## Requirement: 错误模式扩展

`AppError` 新增 5 个变体，覆盖审视发现的遗漏异常；错误模式匹配表扩展。

### Scenario: A2 AppError 新增 signal_terminated 变体

Given 一个 git 命令执行，子进程被信号终止（exit_code = None）
When `ProcessExecutor::execute` 返回 `ProcessOutput { exit_code: None, ... }`
Then `GitExecutor::run` 返回 `Err(AppError::SignalTerminated { signal: Option<i32> })`
And `signal` 为 `None`（无法确定信号编号）或 `Some(signal)`（若可从 wait 状态提取）
And 既有 `AppError::git_error`（exit_code != 0）不覆盖此场景（exit_code=None 走 `SignalTerminated`）

### Scenario: A2.1 AppError 新增 disk_full 变体

Given 一个 git 命令执行，stderr 含 `No space left on device` 或 `disk full`
When `GitExecutor::run` 解析 stderr
Then 返回 `Err(AppError::DiskFull { stderr: String })`
And `stderr` 含原始 stderr 摘要
And 错误模式匹配表新增 `DISK_FULL_SIGNALS = ["No space left", "disk full"]`

### Scenario: A2.2 AppError 新增 repo_corrupt 变体

Given 一个 git 命令执行，stderr 含 `fatal: bad ref` / `corrupt` / `not a git repository`
When `GitExecutor::run` 解析 stderr
Then 返回 `Err(AppError::RepoCorrupt { stderr: String })`
And 错误模式匹配表新增 `REPO_CORRUPT_SIGNALS = ["bad ref", "corrupt", "not a git repository"]`

### Scenario: A2.3 AppError 新增 network_reset 变体

Given 一个 git fetch/push/pull 命令，stderr 含 `Connection reset by peer` / `SSL error` / `RPC failed`
When `GitExecutor::run` 解析 stderr
Then 返回 `Err(AppError::NetworkReset { stderr: String })`
And 错误模式匹配表新增 `NETWORK_RESET_SIGNALS = ["Connection reset", "SSL", "RPC failed"]`
And 既有 `NetworkError`（若存在）或 `git_error` 不再笼统覆盖这些场景

### Scenario: A2.4 AppError 新增 permission_denied 变体（修正误归）

Given 一个 git 命令执行，stderr 含 `Permission denied`（文件系统权限，如 `.git/index.lock` 无写权限）
When `GitExecutor::run` 解析 stderr
Then 返回 `Err(AppError::PermissionDenied { path: String, stderr: String })`
And **不**返回 `AppError::AuthenticationFailed`（审视修正：文件系统权限 ≠ 认证失败）
And 错误模式匹配表新增 `PERMISSION_DENIED_SIGNALS = ["Permission denied"]`
And 既有 `AUTH_FAILURE_SIGNALS`（`git.rs:30`）保持不变（认证失败仍走 `AuthenticationFailed`）

### Scenario: A2.5 错误模式匹配表可扩展

When 检查 `backend/src/git.rs`
Then 存在 `DISK_FULL_SIGNALS`/`REPO_CORRUPT_SIGNALS`/`NETWORK_RESET_SIGNALS`/`PERMISSION_DENIED_SIGNALS` 常量数组
And 存在 `is_disk_full(stderr)`/`is_repo_corrupt(stderr)`/`is_network_reset(stderr)`/`is_permission_denied(stderr)` 函数
And `GitExecutor::run` 在 exit_code 非 0 时按顺序检查：`is_auth_failure` → `is_disk_full` → `is_repo_corrupt` → `is_network_reset` → `is_permission_denied` → 兜底 `git_error`

## Requirement: 超时预算

`GitCommandBudget` 四档超时分类（审计 G-05 将日志流纳入），复用 `ProcessExecutor` 既有超时机制（不双层包裹）。

### Scenario: A3 GitCommandBudget 超时值

When 检查 `backend/src/process/git_executor.rs`
Then `GitCommandBudget` enum 定义存在，含变体：
- `Local`：`timeout() -> Option<Duration>` 返回 `Duration::from_secs(15)`
- `Network`：`timeout() -> Option<Duration>` 返回 `Duration::from_secs(300)`（fetch/push/pull）
- `LogStream`：`timeout() -> Option<Duration>` 返回 `Duration::from_secs(30)`（日志流式读取）
- `LongRunning`：`timeout() -> Option<Duration>` 返回 `None`（clone，无超时）

And 既有 `SIMPLE_OP_TIMEOUT=15s`/`COMPLEX_OP_TIMEOUT=120s` 保留（向后兼容）
And 新增 `NETWORK_OP_TIMEOUT = Duration::from_secs(300)` / `LOG_STREAM_TIMEOUT = Duration::from_secs(30)` 常量
And `GitExecutor::run(repo_root, args, complex: bool)` 保持向后兼容，新增 `run_with_budget`/`run_utf8_with_budget`

### Scenario: A3.1 超时复用 ProcessExecutor 不双层包裹

Given 一个 `GitCommandBudget::Local`（timeout=15s）的命令
When `GitExecutor::run` 调用 `ProcessExecutor::execute`
Then `ProcessConfig.timeout` = `Some(15s)`（传递给 ProcessExecutor）
And `ProcessExecutor::execute` 内部 `tokio::time::timeout(config.timeout, drain_and_wait)`（既有，`executor.rs:160`）处理超时
And `GitExecutor::run` **不**在外层再加 `tokio::select!` 或 `tokio::time::timeout` 包裹（避免双层竞态）
And 超时后 `ProcessExecutor` 既有 `start_kill` + 3s reap（`executor.rs:174-178`）清理子进程

### Scenario: A3.2 LongRunning 无超时（clone）

Given 一个 `GitCommandBudget::LongRunning` 的 clone 命令
When `GitExecutor::run` 调用 `ProcessExecutor::execute`
Then `ProcessConfig.timeout` = `None`（无超时）
And `ProcessExecutor::execute` 内部 `tokio::time::timeout(None, drain_and_wait)` 等价于无超时等待
And clone 命令持续执行直到完成或应用退出（`kill_on_drop(true)` 兜底）

### Scenario: A3.3 既有 complex: bool 向后兼容

Given 既有调用方 `git.run_utf8(&root, &["status"], false).await`（`complex=false`）
When 检查 `GitExecutor::run_utf8` 签名
Then 既有 `complex: bool` 签名保留（向后兼容）
And 内部 `complex=false` 映射 `GitCommandBudget::Local`，`complex=true` 映射 `GitCommandBudget::Network`（或既有 `COMPLEX_OP_TIMEOUT=120s`，保持既有行为）
And 新增 `run_with_budget(&self, repo_root, args, budget: GitCommandBudget)` 方法供新调用方使用

## Requirement: 审计 DEBUG 级脱敏

`sanitize_args` 在 DEBUG 级 args 记录时将敏感索引位置参数替换为 `***`。

### Scenario: A4 sanitize_args 脱敏敏感参数

Given 一个 git push 命令，args = `["push", "https://user:token@host/repo.git", "main"]`，sensitive_args = `[1]`
When `ProcessExecutor::execute` 记录 DEBUG 级日志（`executor.rs:66-72`）
Then 日志中 args 显示为 `["push", "***", "main"]`（索引 1 替换为 `***`）
And `sanitize_args(args, &sensitive_args)` 函数将敏感索引位置的参数替换为 `***`
And 非敏感参数原样记录

### Scenario: A4.1 无 sensitive_args 时全部原样记录

Given 一个 git status 命令，args = `["status", "--porcelain"]`，sensitive_args = `[]`
When `ProcessExecutor::execute` 记录 DEBUG 级日志
Then 日志中 args 显示为 `["status", "--porcelain"]`（无脱敏）

### Scenario: A4.2 INFO 级日志不记 args

Given 任意 git 命令执行
When `ProcessExecutor::execute` 记录 INFO 级日志（`executor.rs:191-197`）
Then INFO 级日志仅记 `cmd`/`exit_code`/`elapsed_ms`（不含 args，既有行为不变）
And 无需脱敏（INFO 级已不记 args）

### Scenario: A4.3 GitExecutor::run 接受 sensitive_args

When 检查 `GitExecutor` 签名
Then 新增 `run_utf8_with_sensitive(&self, repo_root, args, budget: GitCommandBudget, sensitive_args: &[usize])` 方法
And 新增 `run_raw_with_sensitive(&self, repo_root, args, stdin_data, budget: Duration, sensitive_args: &[usize])` 方法
And 既有 `run(repo_root, args, complex)` 默认 `sensitive_args = &[]`（向后兼容）
And `sensitive_args` 传递给 `ProcessExecutor::execute` 的 `ProcessConfig.sensitive_args` 字段

## Requirement: 跨平台兼容

跨平台路径与编码处理，对齐提案 §5.3。

### Scenario: A5 Windows 路径含空格/Unicode/中文

Given Windows 系统，一个 Git 仓库位于 `C:\Users\用户\我的 仓库`
When 调用 `GitExecutor::run_utf8(&root, &["status"], false)`
Then 命令执行成功（`root` 含空格与 Unicode）
And `GitOutput.exit_code` 为 0
And Windows `CREATE_NO_WINDOW` 标志已设置（不弹 CMD 窗口）

### Scenario: A5.1 CRLF 不影响 spawn_log_stream 逐行解析

Given Windows 系统，`git status --porcelain` 输出含 CRLF 换行
When 调用 `GitCommandRunnerExt::log_stream`（经修复后的 `spawn_log_stream`）
Then `Stream<LogCommitEntry>` 每行解析不含 `\r`（`AsyncBufReadExt::lines` 已剥离）
And 行数与 LF 输出一致

### Scenario: A5.2 spawn_log_stream 路径 CREATE_NO_WINDOW 已设置

Given Windows 系统
When 检查修复后的 `spawn_log_stream` 实现
Then `CREATE_NO_WINDOW` 标志已设置（与 `ProcessExecutor::execute` 一致）
And 不再依赖手动补丁（审视 P0 修复：既有 `git_cmd_adapter.rs:92-103` 补丁记录）

## Requirement: Cargo Workspace 与向后兼容

### Scenario: A6 cargo build 成功且向后兼容

When 执行 `cargo build --release --manifest-path backend/Cargo.toml`
Then 构建成功，退出码 0
And 既有 `GitCommandRunnerExt` trait（`crates/git-cmd/src/lib.rs`）定义不变
And 既有 `LogCommitEntry` struct 定义不变
And 既有 `GitLogProvider` 调用方不受破坏
And 既有 `GitCommandRunnerExt::log_stream` 实现签名不变（仅 backend 侧 `spawn_log_stream` 内部修复）
And 既有 `GitExecutor::run`/`run_utf8` 签名兼容（新增 `run_with_budget`/`run_utf8_with_budget`/`run_utf8_with_sensitive`/`run_raw_with_sensitive` 方法，既有方法保留）
And 既有 `AppError` 变体保留（新增 5 个变体，不删除既有变体）

### Scenario: A6.1 既有 E2E 套件全绿

When 执行 `bash scripts/run-verification.sh`
Then 既有 E2E 套件全绿（特别是 `git4idea-cmd-test.mjs`、`git-repo-model.mjs`、`vcslog-framework-test.mjs`）
And 新增后端集成测试 `backend/tests/git_cmd_framework_integration.rs` 接入（cargo test 段）
And `grep git_cmd_framework run-verification.sh` 返回 ≥1 行（孤儿测试防护）

## Requirement: 后端集成测试

新增 `backend/tests/git_cmd_framework_integration.rs`，替代 E2E（框架层无新 HTTP 端点）。

### Scenario: A7 后端集成测试覆盖核心场景

When 执行 `cargo test --test git_cmd_framework_integration --manifest-path backend/Cargo.toml`
Then 测试覆盖：
- `GitExecutor::run` 真实执行 `git --version` 返回 stdout
- `git nonsense` 返回 `AppError::git_error`（exit_code != 0）
- 超时触发 `AppError::git_timeout`（真实长命令，如 `sleep 35` 触发 15s 本地超时）
- 信号终止触发 `AppError::SignalTerminated`（模拟杀进程，exit_code=None）
- `spawn_log_stream` 逐行解析 `git status --porcelain`
- `sanitize_args` 脱敏（敏感索引→`***`）
- `GitCommandBudget` 三档 timeout 值

And 测试用 `tempfile` 创建临时 git 仓库（隔离，不污染主仓库）
And 测试不弹 CMD 窗口（`CREATE_NO_WINDOW`）
And 测试不依赖 HTTP 端点（纯后端集成测试）

## References

- Rebased 原仓库 `plugins/git4idea/backend/src/commands/GitHandler.java` — 命令执行参考（审视后不直接复用，仅参考错误模式识别思路）
- Heimdall `backend/src/process/executor.rs` — 既有 `ProcessExecutor`（本 change 复用，新增 cancel 钩子 + DEBUG 脱敏）
- Heimdall `backend/src/process/git_executor.rs` — 既有 `GitExecutor`（本 change 新增 `GitCommandBudget` + `run_with_budget`/`run_utf8_with_budget`/`run_utf8_with_sensitive`/`run_raw_with_sensitive`）
- Heimdall `backend/src/git_cmd_adapter.rs` — 既有 `spawn_log_stream`（本 change P0 修复：持 child 句柄 + 委托 ProcessExecutor）
- Heimdall `backend/src/error.rs` — 既有 `AppError`（本 change 新增 5 变体，不新建 GitError）
- Heimdall `backend/src/git.rs` — 既有 `AUTH_FAILURE_SIGNALS`/`is_auth_failure`（本 change 扩展错误模式表）
- Heimdall `crates/git-cmd/src/lib.rs` — 既有 `GitCommandRunnerExt` trait（本 change 不修改，仅修复 backend 侧实现）

## Risks

- **spawn_log_stream 委托 ProcessExecutor 可能改变流式语义**：ProcessExecutor 既有 `execute` 是一次性 `read_to_end`，不支持流式。缓解：`spawn_log_stream` 不直接调 `execute`，而是复用 ProcessExecutor 的 `creation_flags` 设置路径 + `kill_on_drop` 配置，或 ProcessExecutor 新增 `execute_stream` 方法返回 `Stream`。
- **GitStream::drop 时 start_kill + wait 可能阻塞**：`child.wait()` 在 drop 时可能阻塞。缓解：drop 时 `start_kill` 后用 `tokio::time::timeout(3s, child.wait())`，超时放弃但 `kill_on_drop(true)` 兜底。
- **错误模式匹配顺序**：多个模式可能同时匹配（如 `Permission denied` 可能含 `fatal:` 前缀）。缓解：按特异性排序——`is_auth_failure` → `is_disk_full` → `is_repo_corrupt` → `is_network_reset` → `is_permission_denied` → 兜底 `git_error`；单测覆盖每个模式独立匹配。
- **LongRunning 无超时（clone）可能无限执行**：clone 大仓可能数小时。缓解：`kill_on_drop(true)` 兜底；应用退出时 `GitStream::drop` 清理；未来前端取消 UI 可再引入 CancellationToken。
- **既有 complex: bool 向后兼容**：升级为 `GitCommandBudget` 可能破坏既有调用方。缓解：保留 `complex: bool` 签名，内部映射 `GitCommandBudget`；新增 `run_with_budget` 方法供新调用方使用。
- **DEBUG 级脱敏遗漏**：新增命令路径未声明 `sensitive_args` 可能泄漏凭证。缓解：默认 `sensitive_args = &[]`；grep 检查脚本验证 URL 类参数已声明。

## Non-goals

- 新建 `GitHandler`/`GitLineHandler`/`GitCompoundHandler` trait 层（审视：135 处调用直接用 GitExecutor 固有方法，无真实消费者）
- 新建 `GitError` 错误体系（审视：AppError 已有 30+ git 变体，新建构成双错误体系并存复杂度）
- 引入 `CancellationToken` 协作取消（**后置**：审视发现前端零取消 UI，无真实场景；提案 §3.3.4 + §5.1 的 CancelledError 需求待前端取消 UI 交付后再引入，本 change 仅预留 `signal_terminated` 覆盖信号终止场景）
- 新建 `GitCompoundHandler` 批处理（审视：stage_files 已用单条批量，无真实消费者）
- 新建 `GitCommandResult`/`GitCompoundResult`/`GitLineOutput` 数据结构（审视：既有 `GitOutput`/`GitRawOutput` 已覆盖）
- 重写或替换 `ProcessExecutor`/`GitExecutor` 底层执行器（已归档 `process-exec` 交付）
- 重写或替换 `GitCommandRunner`/`GitCommandRunnerExt` trait（git-repo-model/git4idea-cmd-framework 交付）
- Git 仓库模型本身（3.3.1 git-repo-model 已交付）
- Git 变更跟踪与 `git status` porcelain 解析（git-change-track change 已交付）
- 具体 Git 子命令的业务语义实现（3.4.2~3.4.11 各自实现）
- IJent 远程执行后端（提案 §4.1 决策不保留）
- GPG 签名状态获取（vcslog-framework D10 预留）
- 命令队列/事务/回滚的完整命令编排框架
- log/head 路由迁移（已归档 `git4idea-cmd-framework` 已交付）
- 前端 Git Console 实时查看 UI（提案 §4.5 后置）
- Git 运行时版本检测（Heimdall 已强制 git 2.20+）
- 前端取消 UI（非本 change 范围，若未来交付取消 UI 可再引入 CancellationToken）

## 分支覆盖矩阵

| Scenario | 模式开关 | 成功 | 失败 | 边界 | UI | 生命周期 | 并发 |
|---|---|---|---|---|---|---|---|
| A1 | 启用 | ✓ 流式 | — | 10000+ commit | — | child drop 清理 | 流式不阻塞 |
| A1.1 | 启用 | ✓ CREATE_NO_WINDOW | — | — | — | — | — |
| A1.2 | 启用 | ✓ 不阻塞 | — | 10000+ commit | — | — | 流式不阻塞 |
| A2 | 启用 | — | ✓ signal_terminated | exit_code=None | — | — | — |
| A2.1 | 启用 | — | ✓ disk_full | — | — | — | — |
| A2.2 | 启用 | — | ✓ repo_corrupt | — | — | — | — |
| A2.3 | 启用 | — | ✓ network_reset | — | — | — | — |
| A2.4 | 启用 | — | ✓ permission_denied | ≠auth | — | — | — |
| A2.5 | 启用 | ✓ 模式表 | — | — | — | — | — |
| A3 | 启用 | ✓ 三档 | — | — | — | — | — |
| A3.1 | 启用 | ✓ 复用 | — | 不双层 | — | — | — |
| A3.2 | 启用 | ✓ clone 无超时 | — | — | — | — | — |
| A3.3 | 启用 | ✓ 向后兼容 | — | — | — | — | — |
| A4 | 启用 | ✓ 脱敏 | — | URL 含凭证 | — | — | — |
| A4.1 | 启用 | ✓ 无脱敏 | — | — | — | — | — |
| A4.2 | 启用 | ✓ INFO 不记 | — | — | — | — | — |
| A4.3 | 启用 | ✓ sensitive_args | — | — | — | — | — |
| A5 | 启用 | ✓ Windows | — | 空格/Unicode/中文 | — | — | — |
| A5.1 | 启用 | ✓ CRLF | — | — | — | — | — |
| A5.2 | 启用 | ✓ CREATE_NO_WINDOW | — | — | — | — | — |
| A6 | 启用 | ✓ 编译 | — | — | — | — | — |
| A6.1 | 启用 | ✓ E2E 全绿 | — | — | — | — | — |
| A7 | 启用 | ✓ 集成测试 | — | — | — | — | — |

## 单元测试清单

### backend/src/error.rs
- `AppError::SignalTerminated` 构造与字段
- `AppError::DiskFull`/`RepoCorrupt`/`NetworkReset`/`PermissionDenied` 构造与字段
- `AppError` 新变体 Display 实现

### backend/src/git.rs
- `is_disk_full(stderr)` 匹配 `No space left`/`disk full`
- `is_repo_corrupt(stderr)` 匹配 `bad ref`/`corrupt`/`not a git repository`
- `is_network_reset(stderr)` 匹配 `Connection reset`/`SSL`/`RPC failed`
- `is_permission_denied(stderr)` 匹配 `Permission denied`（不匹配 `Authentication failed`）
- 错误模式匹配顺序（is_auth_failure → is_disk_full → ... → git_error）

### backend/src/process/git_executor.rs
- `GitCommandBudget::Local::timeout()` = 15s (= SIMPLE_OP_TIMEOUT)
- `GitCommandBudget::Network::timeout()` = 300s
- `GitCommandBudget::LongRunning::timeout()` = None
- `run_with_budget` 传递 timeout 给 ProcessConfig
- `run_utf8_with_sensitive`/`run_raw_with_sensitive` 传递 sensitive_args 给 ProcessConfig
- 既有 `run(repo_root, args, complex)` 向后兼容（complex→budget 映射）

### backend/src/process/executor.rs
- `sanitize_args(args, &[])` 全部原样
- `sanitize_args(args, &[1])` 索引 1 替换为 `***`
- DEBUG 级日志 args 脱敏（mock tracing subscriber 断言）
- INFO 级日志不含 args（既有行为不变）

### backend/src/git_cmd_adapter.rs
- `GitStream` struct 持有 child 句柄（不丢弃）
- `GitStream::drop` 调 `start_kill` + `wait`（3s timeout）
- `GitStream` 设置 `kill_on_drop(true)` + `CREATE_NO_WINDOW`
- `spawn_log_stream` 返回 `GitStream`（或等价 Stream）

## 后端集成测试清单

### backend/tests/git_cmd_framework_integration.rs
- `GitExecutor::run` 执行 `git --version` 返回 stdout
- `git nonsense` 返回 `AppError::git_error`（exit_code != 0）
- 超时触发 `AppError::git_timeout`（真实长命令，如 `sleep 35` 触发 15s 本地超时）
- 信号终止触发 `AppError::SignalTerminated`（模拟杀进程，exit_code=None）
- `spawn_log_stream` 逐行解析 `git status --porcelain`
- `sanitize_args` 脱敏（敏感索引→`***`）
- `GitCommandBudget` 三档 timeout 值

## 性能与稳定性

- **3 连跑稳定**：后端集成测试连续 3 次结果一致
- **流式不阻塞 reactor**：10000+ commit 读取期间并发 `head` 请求响应 < 500ms
- **child drop 清理 < 3s**：`GitStream::drop` 的 `start_kill + wait` 在 3s 内完成（超时放弃但 kill_on_drop 兜底）

## 向后兼容验证

- `cargo build --release --manifest-path backend/Cargo.toml` 仍产出 `backend/target/release/heimdall`
- 既有 `GitCommandRunnerExt` trait 能力不变（`log_stream` 签名按审计 L-01/L-07 调整，见「2026-11-04 审计整改偏差」）
- 既有 `LogCommitEntry` struct 向后兼容（新增 `author_time`/`signature` 字段，`legacy()` 构造器保留）
- 既有 `GitLogProvider` 调用方不受破坏（provider 同步适配 skip/max_count）
- `GitCommandRunnerExt::log_stream` 实现签名调整已在偏差章节说明，调用方 `GitLogProvider` 同步更新
- 既有 `GitExecutor::run`/`run_utf8` 签名兼容（新增 `run_with_budget`/`run_utf8_with_budget`/`run_utf8_with_sensitive`/`run_raw_with_sensitive` 方法，既有方法保留）
- 既有 `AppError` 变体保留（新增 5 个变体，不删除既有变体）
- `run-verification.sh` 既有 E2E 套件全绿

## 孤儿测试防护（P0）

- Build 阶段必须执行 `grep git_cmd_framework run-verification.sh`，返回 ≥ 1 行（cargo test 段）
- 返回 0 行视为 P0 阻塞，不得归档
- `backend/tests/git_cmd_framework_integration.rs` 接入 `run-verification.sh` cargo test 段（非 E2E 套件）

## 静态断言盲区防护

- A6 验收必须真实执行 `cargo build --release` + `cargo test`
- A1 `spawn_log_stream` child 持有：单测 mock `Child` + 断言 `start_kill` 调用；集成测试真实 `git log` + 断言 child 被 reap（受控实验：剥离 child 持有跑同一套件，断言孤儿进程检测变红）
- A2 错误模式：单测 mock stderr + 断言匹配；集成测试真实触发（如 `git -C /nonexistent` 触发 `not a git repository`）
- A3 超时四档：单测断言 `GitCommandBudget::timeout()` 值；集成测试真实长命令触发 `git_timeout`
- A4 脱敏：单测 `sanitize_args` + 断言 `***`；集成测试 mock tracing subscriber 断言 DEBUG 日志含 `***`

## 2026-11-04 审计整改偏差（3.4.1 × 3.4.2 交叉修复）

审计报告 `2026-11-04-06-阶段3-Git核心-3.4.1与3.4.2.md` 的 P1（G-02/L-01/L-07）要求 3.4.1 的 `log_stream`
契约必须调整。本 change 原「不修改 trait」的声明在此范围内**显式让步**，偏差如下（已同步实现与测试）：

1. **trait 签名**：`GitCommandRunnerExt::log_stream(repo_root, page, per_page)` →
   `log_stream(repo_root, skip: u32, max_count: u32)`。原因：审计 L-01 要求 provider 真正透传分页，
   adapter 若继续用 page/per_page 推导 `--skip` 会把"每页条数"与"探测多取 1 条"耦合错位。
2. **错误类型**：`Result<_, String>` → `Result<_, git_cmd::LogStreamError>`（含 `Timeout/Io/Parse/ChildFailed`
   分类）。原因：审计 L-07 要求超时映射 504 `GIT_TIMEOUT`、其余 500，且原始 stderr 只进日志 detail。
   `String` 转换由 `impl From<LogStreamError> for String` 保留兼容。
3. **格式串**：`%B` 后的 `%x1e` 记录分隔改为 `git log -z` 的 NUL 记录分隔，字段数 11 → 12（新增 `%G?`）。
   原因：审计 G-02（RS 是 commit body 合法字节）+ L-10（行内签名）。
4. **core 层复用**：`relative_time` / `signature_status` / `LOG_FIELD_COUNT` / `MAX_BODY_BYTES` 上移到
   `crates/git-cmd`，`backend` 与 `api.rs` 委托唯一实现（审计 G-01/L-10/L-04）。
5. **性能与稳定性**：`child drop 清理 < 3s` 由"kill + try_wait"改为"kill + reaper `timeout(3s, wait)`"，
   验收文案同步（审计 G-06）。
