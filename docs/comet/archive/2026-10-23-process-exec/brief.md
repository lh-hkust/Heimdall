# Outcome

为 Heimdall 搭建模块化的进程执行框架（T0: 3.1.4），将现有 MVP 中 `git.rs` 内联的 `tokio::process::Command` 调用重构为独立的、可复用的进程执行层。参考 Rebased 项目的进程执行规格，建立通用进程执行器、Git 命令执行器、进程输出解析器框架和事件检测框架，为后续 Git 客户端核心（阶段 3）提供坚实的基础设施。本次仅交付进程执行框架骨架与重构，不实现 IJent、进程提权、进程中介、终端集成等后续阶段功能。

# Scope

## Source coverage

| 来源单元 | 路径 | 读取状态 | 保留语义 | Spec 位置 | 验收 ID | 覆盖状态 | 理由/替代关系 |
|---|---|---|---|---|---|---|---|
| 需求说明——T0: 3.1.4 范围 | 用户指令 + `analysis/implementation-plan.md` §3.1.4 | complete | 可执行 | spec.md §进程执行框架 | V1-V10 | covered | 用户明确指定本次仅交付 3.1.4 |
| 进程执行框架规格 | `analysis/runtime-exec/README.md` §3.1（Git 命令执行框架） | complete | 可执行 | spec.md §进程执行器 | V1, V2, V8 | covered | Rebased GeneralCommandLine/ProcessHandler 抽象——本次裁剪为 ProcessExecutor 结构体 |
| IJent 进程代理规格 | `analysis/runtime-exec/README.md` §3.5 + `analysis/runtime-exec/ijent-and-extension-points.md` §1-3 | complete | 背景 | 不进入本次 Spec | 无 | background | IJent 是远程/沙箱环境代理，Heimdall 仅本地仓，留待后续阶段 |
| 进程提权规格 | `analysis/runtime-exec/README.md` §3.2 | complete | 背景 | 不进入本次 Spec | 无 | background | 进程提权不适用于单进程 Web 架构 |
| 进程中介规格 | `analysis/runtime-exec/README.md` §3.3 | complete | 背景 | 不进入本次 Spec | 无 | background | gRPC Daemon 模式不适合单进程架构 |
| 外部进程认证助手 | `analysis/runtime-exec/README.md` §3.4 | complete | 背景 | 不进入本次 Spec | 无 | background | GIT_ASKPASS 回调机制留待凭证存储阶段（3.1.5） |
| Git 命令 Handler 体系 | `analysis/git4idea/README.md` §2.34（命令执行框架） | complete | 可执行 | spec.md §Git执行器/输出解析/事件检测 | V3-V7 | covered | GitHandler/GitLineHandler/GitCommandResult 概念——本次简化为 Rust trait + 结构体 |
| 当前 MVP git.rs | `backend/src/git.rs`（GitExecutor + run/run_utf8/run_raw） | complete | 可执行 | spec.md §重构 | V9, V10 | covered | 现有内联实现重构为模块化框架，行为不变 |
| 分支与隔离约束 | 用户指令 §2 | complete | 约束 | spec.md §约束 | V10 | covered | feature/process-exec 分支，worktree 隔离，合入 feature/infrastructure |

## 功能范围

1. **通用进程执行器（ProcessExecutor）**：封装 `tokio::process::Command`，提供超时控制、环境加固、Windows 控制台抑制（CREATE_NO_WINDOW）、stdout/stderr 并发读取（防管道死锁）、进程清理（kill_on_drop + 超时强杀）。
2. **Git 命令执行器（GitExecutor）**：基于 ProcessExecutor 的 Git 专用执行器，管理 -c 参数前缀、并发信号量、环境变量清理、UTF-8/raw 双模式输出。
3. **进程输出模型**：ProcessOutput、GitOutput、GitRawOutput，区分文本与二进制输出。
4. **输出解析器框架（OutputParser trait）**：定义统一的输出解析接口，GitStatusParser 实现解析 porcelain v1 输出。
5. **事件检测框架（EventDetector trait）**：定义统一的事件检测接口，ConflictDetector 实现检测 CONFLICT_SIGNALS。
6. **重构 git.rs**：将执行逻辑迁移到 process/ 模块，git.rs 保留为 Git 操作高层 API，行为不变。
7. **AppState 集成**：新增 git_executor 成员，信号量从 LockRegistry 迁移到 GitExecutor。

# Non-goals

- 不实现 IJent 集成（远程/沙箱环境进程代理——留待远程仓支持阶段）。
- 不实现进程提权（execution-process-elevation——管理员权限代理不适用于单进程 Web 架构）。
- 不实现进程中介（execution-process-mediator——gRPC Daemon 模式不适合单进程架构）。
- 不实现终端集成（终端是独立子系统，不在本 change 范围）。
- 不实现凭证存储（凭证存储是 T0: 3.1.5 的独立任务）。
- 不实现外部进程认证助手（GIT_ASKPASS / SSH_ASKPASS 回调机制留待凭证存储阶段）。
- 不改变现有 API 接口（前端 API 契约不变，重构是后端内部架构调整）。
- 不改变现有 Git 操作行为（所有现有 Git 操作的行为、返回值、错误码、超时、锁机制保持不变）。

# Acceptance examples

### Scenario: ProcessExecutor 执行 git status 命令并返回输出
Given 一个有效的 Git 仓库路径
And 一个 ProcessExecutor 实例
When 调用 executor.run(repo_root, &["git", "status", "--porcelain=v1"], 15s)
Then 返回 ProcessOutput { stdout, stderr, exit_code: 0, success: true }
And stdout 包含 git status 的 porcelain 格式输出

### Scenario: 命令执行超时后进程被终止
Given 一个 ProcessExecutor 实例
When 调用 executor.run(repo_root, &["git", "log", "--all"], 1ms) （极短超时）
Then 返回 Err(AppError::git_timeout)
And git 子进程已被 kill（不残留僵尸进程）

### Scenario: GitExecutor 清理继承的 git 环境变量
Given Heimdall 从 git worktree 内启动（GIT_DIR / GIT_WORK_TREE 被设置）
When 调用 git_executor.run_utf8(repo_root, &["status"], false)
Then 子进程的 GIT_DIR / GIT_WORK_TREE / GIT_INDEX_FILE 环境变量被清除
And GIT_TERMINAL_PROMPT=0 阻止交互式提示
And 子进程在 repo_root 目录下执行

### Scenario: run_utf8 自动添加 core.quotepath=false 和 core.autocrlf=false
Given 一个 GitExecutor 实例
When 调用 git_executor.run_utf8(repo_root, &["status"], false)
Then 实际执行的命令为 git -c core.quotepath=false -c core.autocrlf=false status
And 非 ASCII 文件名不被转义
And LF 行尾不被转换为 CRLF

### Scenario: GitExecutor 通过信号量限制并发 git 进程数
Given 一个 GitExecutor 实例（semaphore permits = 4）
When 同时发起 6 个 git 命令
Then 最多 4 个 git 进程同时运行
And 其余 2 个等待 permit 释放后执行
And 所有命令最终返回结果

### Scenario: EventDetector 从 git stderr 检测合并冲突
Given 一个 ConflictDetector 实例
When git stderr 包含 "CONFLICT (content): Merge conflict in src/main.rs"
Then ConflictDetector::detect_conflict(&stderr) 返回 Some("CONFLICT")
And 调用方可据此返回 409 CONFLICT 错误

### Scenario: OutputParser trait 解析 git status porcelain 输出
Given 一个实现了 OutputParser 的 GitStatusParser
When 解析 " M src/main.rs\n?? new.txt\nA  staged.rs"
Then 返回 3 个 ChangeEntry
And 第一个为 unstaged modified（src/main.rs）
And 第二个为 untracked（new.txt）
And 第三个为 staged added（staged.rs）

### Scenario: GUI 子系统下 git 子进程不弹出控制台窗口
Given Heimdall 以 windows_subsystem="windows" 编译运行
When GitExecutor 在 Windows 上启动 git 子进程
Then 子进程附带 CREATE_NO_WINDOW (0x08000000) 标志
And 无控制台窗口闪现

### Scenario: 大输出不导致管道死锁
Given 一个 GitExecutor 实例
When git log 输出超过 64KB（Windows 管道缓冲区大小）
Then stdout 和 stderr 被并发读取（tokio::join!）
And 命令正常完成，不因管道满而 hang 死

### Scenario: 重构后所有现有 Git 操作行为保持不变
Given Heimdall 后端以新进程执行框架重构后
When 执行 status / branches / commit / diff / push / pull / merge / rebase / stash / cherry-pick / revert / worktree / tag / blame / log 操作
Then 所有操作的行为（返回值、错误码、超时、锁机制）与重构前完全一致
And 现有 E2E 测试套件全部通过

# Constraints and invariants

1. **单线程 Tokio**：`#[tokio::main(flavor = "current_thread")]`，所有进程操作必须异步非阻塞。
2. **参数数组模式**：禁止 shell 字符串拼接，所有命令通过 `Command::new().args()` 参数数组传递。
3. **管道死锁防护**：stdout / stderr 必须并发读取（`tokio::join!`），不可串行等待。
4. **进程清理**：`kill_on_drop(true)` + 超时后 `start_kill()` + `wait()` 确保不残留僵尸进程。
5. **环境加固**：清除 `GIT_DIR` / `GIT_WORK_TREE` / `GIT_INDEX_FILE`，设置 `GIT_TERMINAL_PROMPT=0`。
6. **Windows 控制台抑制**：GUI 子系统下子进程必须设置 `CREATE_NO_WINDOW`。
7. **并发控制**：信号量限制并发 git 进程数（默认 4），获取顺序固定为先 permit 后 repo 锁。
8. **超时分级**：简单操作 15s，复杂操作 120s，与现有 `SIMPLE_OP_TIMEOUT` / `COMPLEX_OP_TIMEOUT` 一致。
9. **内存约束**：进程执行框架本身不引入额外内存开销，保持 <50MB RSS 目标。
10. **API 兼容**：前端 API 契约不变，重构是后端内部变更。

# Decisions

### D1: 不引入 IJent，本地直接使用 tokio::process::Command
**理由**：Heimdall 当前仅支持本地 git 仓，无需远程/沙箱进程代理。IJent 的 gRPC over Stdio 协议复杂度不适合当前阶段。`tokio::process::Command` 是本地进程执行的最佳选择。后续支持远程仓时可引入 IJent。

### D2: 进程执行器与 Git 执行器分层
**理由**：`ProcessExecutor` 是通用进程执行抽象（不限于 git），`GitExecutor` 在其上添加 git 特定逻辑（`-c` 前缀、环境加固、UTF-8 处理）。分层使得后续可复用 `ProcessExecutor` 执行其他外部命令（如 SSH、GPG）。

### D3: 输出解析器使用 trait 而非扩展点
**理由**：Rebased 使用 IntelliJ 扩展点机制（`ExtensionPointName<T>`），但 Heimdall 仅支持 Git 一个 VCS，不需要多实现可插拔。Rust trait + 直接调用更简单高效。

### D4: 保留 git.rs 作为 Git 操作高层 API
**理由**：`git.rs` 中的 `status()` / `branches()` / `commit()` 等方法是 API handler 的直接调用入口，保持这些方法签名不变可最小化重构影响面。底层执行逻辑迁移到 `process/git_executor.rs`，`git.rs` 通过持有 `GitExecutor` 引用调用。

### D5: 信号量从 LockRegistry 迁移到 GitExecutor
**理由**：信号量限制的是 git 进程并发数，逻辑上属于 `GitExecutor` 而非 `LockRegistry`。`LockRegistry` 保留 repo 级别的读写锁和状态缓存，`GitExecutor` 持有信号量。

# Open questions

无。所有用户可见决定已由需求来源和现有代码明确。

# Verification expectations

1. **编译通过**：`cargo build --release --manifest-path backend/Cargo.toml` 无错误无警告。
2. **现有 E2E 测试全部通过**：`run-verification.sh` 或等效测试套件全部通过。
3. **进程执行框架单元测试**：新增 `backend/src/process/` 模块的单元测试覆盖核心路径（执行、超时、环境加固、冲突检测、输出解析）。
4. **行为不变性验证**：重构前后，所有 Git 操作的返回值、错误码、超时行为完全一致。
5. **内存不增加**：重构不引入额外内存开销，RSS 目标不变。
