# Outcome

参考 Rebased（DetachHead/rebased）项目的 git4idea 插件命令框架，审视并补齐 Heimdall Git 命令执行层的真实缺口。经三路 subagent 深度审视，发现原设计（新增 GitHandler/GitLineHandler/GitCompoundHandler 三层 trait + GitError 体系 + CancellationToken + 审计脱敏层）基于错误事实前提——已归档 `git4idea-cmd-framework` 的 `GitCommandRunnerExt` trait 实际只有 1 个方法（`log_stream`），24 个写操作是 `GitExecutor` 固有方法（非 trait）；且 `AppError` 已有 30+ git 变体，`ProcessExecutor` 已有超时/审计/Windows 防护，新抽象层 6 个对接点中至少 4 个"为抽象而抽象"。

本 change 收缩为补齐审视发现的**真实缺口**：(1) 修复 `spawn_log_stream` 绕过 `ProcessExecutor` 的既有技术债（丢弃 child 句柄 + 无 `kill_on_drop`，P0 缺陷）；(2) 扩展 `AppError` 错误模式识别表，覆盖信号终止/磁盘满/仓库损坏/网络重置/EPIPE 等遗漏异常，修正权限错误误归认证失败；(3) 修正 `exit_code: Option<i32>` 在错误变体中的表达（信号终止用 `None`）；(4) 引入 `GitCommandBudget` 三档超时分类（本地 15s/网络 300s/clone 无超时），复用 `ProcessExecutor` 既有超时机制（不双层包裹）；(5) 将 `spawn_log_stream` 改为委托 `ProcessExecutor::execute`，根治 `CREATE_NO_WINDOW` 遗漏类问题。不新增 trait 层、不新建 GitError、不引入 CancellationToken（无真实消费者）。

# Scope

## Source coverage

来源文档：`<本地知识库>/heimdall-project/proposals/phase-3-git-core/01-git-command-framework.md`，读取状态 `complete`。

| 来源单元（章节） | 读取状态 | 保留语义 | Spec 位置 | 验收 ID | 覆盖状态 | 理由/替代关系 |
|----|----|----|----|----|----|----|
| §1.2 范围——GitLineHandler 的命令执行与逐行输出解析 | complete | 修复 spawn_log_stream child 句柄泄漏 + 委托 ProcessExecutor | spec §Requirement: 流式执行修复 | A1 | covered | 审视发现的真实缺口 |
| §1.2 范围——错误处理与异常体系 | complete | 扩展 AppError 错误模式表（不新建 GitError） | spec §Requirement: 错误模式扩展 | A2 | covered | 审视发现的真实缺口 |
| §1.2 范围——命令超时与取消机制 | complete | GitCommandBudget 三档（不双层包裹，不引入 CancellationToken） | spec §Requirement: 超时三档 | A3 | covered | 审视修正后的可行设计 |
| §1.2 范围——命令审计日志 | complete | 审计脱敏仅在 DEBUG 级 args 记录时生效（INFO 级已不记 args） | spec §Requirement: 审计脱敏 | A4 | covered | 审视发现的边际收益 |
| §3.2 命令执行语义——流式回调 | complete | spawn_log_stream 改委托 ProcessExecutor，持 child 句柄 | spec §Requirement: 流式执行修复 | A1 | covered | 审视发现的真实缺口 |
| §3.3 错误处理与异常体系——exit_code 0/非0/超时/取消四态 | complete | 修正 exit_code: Option<i32> 表达信号终止 | spec §Requirement: 错误模式扩展 | A2 | covered | 审视发现的 P0 类型错 |
| §3.4 命令审计与可观测性——参数脱敏 | complete | DEBUG 级 args 脱敏（INFO 级已不记 args） | spec §Requirement: 审计脱敏 | A4 | covered | 审视修正后的边际收益 |
| §4.4 超时与取消（决策问题） | complete | 三档超时复用 ProcessExecutor budget；不引入 CancellationToken（无真实消费者） | spec §Decisions D4 | — | background | 审视修正 |
| §4.5 审计日志（决策问题） | complete | 复用 tracing；DEBUG 级 args 脱敏 | spec §Decisions D5 | — | background | 审视修正 |
| §5.1 功能验收 | complete | git --version / status --porcelain / nonsense / 超时 / 审计脱敏 | spec §验收矩阵 | A1-A4, A6 | covered | 当前有效可执行单元 |
| §5.3 兼容性验收 | complete | git 2.20+；Windows/Linux/macOS 一致；路径含空格/Unicode/中文 | spec §Requirement: 跨平台兼容 | A5 | covered | 当前有效可执行单元 |
| §5.2 性能与稳定性（单条命令开销 < 5ms / 大仓库 `git log --all` 首行 < 1s / 并发 10 条命令无阻塞） | complete | 并发上限由固定 4 提升到 8（可配置 `with_permits`），消除"第 5 条起排队"与提案冲突；性能数值阈值本 change 不做自动化断言 | spec §性能与稳定性 | — | background | 审计 G-07：显式补 §5.2 映射。10 并发在 8 permit 下不再必然 30s 超时；毫秒级基准属需人工验收的独立性能任务，不在本 change 自动化范围 |
| §7.1 风险清单——僵尸进程 | complete | spawn_log_stream child 句柄泄漏修复 | spec §Requirement: 流式执行修复 | A1 | covered | 审视发现的真实缺口 |
| §7.1 风险清单——凭证泄漏 | complete | DEBUG 级 args 脱敏（INFO 级已不记） | spec §Requirement: 审计脱敏 | A4 | covered | 审视修正 |
| §1.1 目标——统一 Git 命令框架 | complete | 审视后判定：既有 GitExecutor + ProcessExecutor 已是统一框架，本 change 补齐缺口而非重建 | spec §Non-goals | — | superseded | 审视后由"新建框架层"降级为"补齐既有框架缺口"，原 §1.1 单元被替代 |
| §3.1 GitHandler 体系——三类 Handler | complete | 审视后判定：无真实消费者（135 处调用直接用 GitExecutor 固有方法），不新建 trait | spec §Non-goals | — | superseded | 审视后由"新建三层 trait"降级为"不新建"，原 §3.1 单元被替代 |
| §4.1 进程执行器选型 | complete | 审视后判定：复用既有 ProcessExecutor，不重写 | spec §Non-goals | — | superseded | 审视后确认无需选型 |
| §4.2 输出捕获策略 | complete | 审视后判定：既有 read_to_end + spawn_log_stream 已覆盖，本 change 修复流式缺口 | spec §Requirement: 流式执行修复 | A1 | covered | 审视修正 |
| §4.3 错误识别策略 | complete | 审视后判定：扩展 AppError 错误模式表（不新建 GitErrorPattern） | spec §Requirement: 错误模式扩展 | A2 | covered | 审视修正 |
| §4.6 命令去重与批量 | complete | 审视后判定：无真实消费者（stage_files 已用单条批量），不新建 GitCompoundHandler | spec §Non-goals | — | superseded | 审视后由"新建批处理"降级为"不新建" |

## 既有成果复用（审视后修正）

| 既有成果 | 位置 | 本 change 如何复用 |
|----|----|----|
| `ProcessExecutor` + `GitExecutor`（async、超时、Windows 防护、语义化错误） | `backend/src/process/executor.rs`、`backend/src/process/git_executor.rs` | 本 change 不重写，复用其超时/审计/Windows 防护；仅扩展错误模式识别 |
| `AppError` 30+ git 变体 | `backend/src/error.rs:21-113` | 本 change 直接在 AppError 上扩展（不新建 GitError），新增 signal_terminated/disk_full/repo_corrupt/network_reset/permission_denied 变体 |
| `GitCommandRunnerExt` trait（1 方法 log_stream） | `crates/git-cmd/src/lib.rs:65-83` | 本 change 不修改 trait，仅修复 backend 侧 `spawn_log_stream` 实现（`git_cmd_adapter.rs:38-113`） |
| 超时常量 `SIMPLE_OP_TIMEOUT=15s`/`COMPLEX_OP_TIMEOUT=120s` | `backend/src/process/git_executor.rs:26-28` | 本 change 新增 `NETWORK_OP_TIMEOUT=300s` + `LongRunning` 无超时档（clone），抽象为 `GitCommandBudget` |
| tracing 日志设施（JSON Lines，按天滚动） | `backend/src/logging.rs` | 审计日志复用 tracing，DEBUG 级 args 脱敏 |
| Windows `CREATE_NO_WINDOW` 防护 | `backend/src/process/executor.rs:101-105` | 本 change 将 `spawn_log_stream` 改委托 ProcessExecutor，继承 Windows 防护（根治遗漏） |

# Non-goals

- 新建 `GitHandler`/`GitLineHandler`/`GitCompoundHandler` trait 层（审视：135 处调用直接用 GitExecutor 固有方法，无真实消费者，"为抽象而抽象"）
- 新建 `GitError` 错误体系（审视：AppError 已有 30+ git 变体，新建构成双错误体系并存复杂度）
- 引入 `CancellationToken` 协作取消（审视：前端零取消 UI，无真实场景，"为功能而功能"）
- 新建 `GitCompoundHandler` 批处理（审视：stage_files 已用单条 `git add -- A B C` 批量，无真实消费者）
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

# Acceptance examples

- A1：`spawn_log_stream` 改为委托 `ProcessExecutor::execute`（或等价路径），持有 child 句柄（`struct GitStream { child, lines }`），drop 时 `start_kill` + reap；设置 `kill_on_drop(true)` + Windows `CREATE_NO_WINDOW`；既有 `GitCommandRunnerExt::log_stream` 调用方不受破坏
- A2：`AppError` 新增错误变体覆盖审视发现的遗漏异常：`signal_terminated`（exit_code=None）、`disk_full`（stderr 含 `No space left`）、`repo_corrupt`（stderr 含 `bad ref`/`corrupt`/`not a git repository`）、`network_reset`（stderr 含 `Connection reset`/`SSL`/`RPC failed`）、`permission_denied`（文件系统权限，≠ `AuthenticationFailed`）；错误模式匹配表可扩展
- A3：`GitCommandBudget` 三档超时分类——本地命令 15s（`Local`）、网络命令 300s（`Network`，fetch/push/pull）、长操作无超时（`LongRunning`，clone，用户主动取消或应用退出时清理）；复用 `ProcessExecutor` 既有超时机制（不双层包裹）；既有 `SIMPLE_OP_TIMEOUT=15s`/`COMPLEX_OP_TIMEOUT=120s` 保留兼容
- A4：DEBUG 级审计日志 args 脱敏——`sanitize_args(args, &sensitive_args)` 将敏感索引位置参数替换为 `***`；INFO 级已不记 args（无需脱敏）；`GitExecutor::run` 接受可选 `sensitive_args: &[usize]` 参数
- A5：跨平台兼容——Windows 路径含空格/Unicode/中文时命令执行正确；CRLF 不影响 `spawn_log_stream` 逐行解析；Windows `CREATE_NO_WINDOW` 在 `spawn_log_stream` 路径已设置（审视 P0 修复）
- A6：`git --version` 返回 stdout；`git status --porcelain` 经修复后的 `spawn_log_stream` 逐行解析；`git nonsense` 返回 `AppError::git_error`（exit_code != 0）；超时触发 `AppError::git_timeout`（复用既有）；信号终止触发 `AppError::signal_terminated`（新增）；审计日志 DEBUG 级 args 脱敏（提案 §5.1 功能验收，审视后收窄）
- A7：`cargo build --release` 成功；既有 E2E 套件（`run-verification.sh`）全绿；既有 `git4idea-cmd-test.mjs` 不受破坏；新增后端集成测试 `backend/tests/git_cmd_framework_integration.rs` 接入 `run-verification.sh`（cargo test 段，非 E2E 套件）

# Constraints and invariants

- **tokio current_thread 兼容**：所有方法为 `async fn`，不引入 `rt-multi-thread` 依赖
- **不双层超时包裹**：`GitCommandBudget` 三档通过 `ProcessExecutor` 既有 `config.timeout` 传递，不在框架层再加 `tokio::select!` 包裹（审视：双层包裹有竞态，外层取消时内层 child 清理靠 kill_on_drop 兜底无 reap）
- **不新建跨 crate 错误互转**：`AppError` 扩展在 backend 内，不涉及 git-cmd crate 循环依赖（审视：`From<AppError> for GitError` 不可在 git-cmd 定义）
- **Windows 闪窗防护**：`spawn_log_stream` 改委托 ProcessExecutor 后继承 `CREATE_NO_WINDOW`；新增路径必须设置（同类模式扩散排查）
- **流式读取不阻塞 reactor**：`spawn_log_stream` 修复后仍用 `tokio::process::Command` + `AsyncBufReadExt::lines` + `yield_now`，禁止一次性 `read_to_string`
- **child 句柄不丢弃**：`spawn_log_stream` 修复后必须持有 child 句柄（`struct GitStream { child, lines }`），drop 时 `start_kill` + reap（审视 P0 修复）
- **exit_code: Option<i32>**：错误变体中 exit_code 用 `Option<i32>` 表达信号终止（None）；既有 `GitOutput.exit_code: Option<i32>` 已正确，错误变体需对齐
- **LC_ALL=C 未实现**：提案 §4.3 建议 LC_ALL=C 确保输出跨 locale 一致，但既有 `git_executor.rs` 未设（`GIT_ENV_SETS` 无 LC_ALL）；Heimdall 桌面单用户场景 locale 固定，本 change 不实现 LC_ALL=C（非目标）
- **不重试 refresh_state**：写操作后 `refresh_state` 失败仅记录 warning（git-repo-model D8）

# Decisions

- **D1 不新建 trait 层**：审视发现 135 处调用直接用 `GitExecutor` 固有方法，新增 `GitHandler::run` 与 `GitExecutor::run` 签名重叠且无新能力。理由：避免"为抽象而抽象"，复用既有 `GitExecutor` 60+ 固有方法。
- **D2 不新建 GitError 体系**：审视发现 `AppError` 已有 30+ git 变体（git_error/git_timeout/authentication_failed/conflict/push_rejected/branch_in_use/tag_exists/not_found/index_locked/merge_in_progress）。理由：避免双错误体系并存复杂度（MEMORY 教训 `experience_dual-implementation-priority-mismatch`），直接在 AppError 扩展。
- **D3 不引入 CancellationToken**：审视发现前端零取消 UI（fetch/pull/push 是普通 POST，无 AbortController），无真实消费者。理由：避免"为功能而功能"；若未来交付前端取消 UI 可再引入。
- **D4 三档超时复用 ProcessExecutor budget**：本地 15s、网络 300s、clone 无超时；通过 `GitCommandBudget` 传递给 `ProcessExecutor::execute` 的 `config.timeout`，不在框架层再加 `tokio::select!` 包裹。理由：审视发现双层超时有竞态（外层取消时内层 child 清理靠 kill_on_drop 兜底无 reap），复用既有单层超时机制避免竞态。
- **D5 审计脱敏仅在 DEBUG 级**：`sanitize_args(args, &sensitive_args)` 在 DEBUG 级 args 记录时生效（INFO 级已不记 args）。理由：审视发现 INFO 级已不记 args（仅记 cmd/exit_code/elapsed_ms），脱敏只在 DEBUG 级有意义；凭证经 `GIT_ASKPASS` env 注入非明文，脱敏收益边际但保留作为纵深防御。
- **D6 修复 spawn_log_stream 技术债**：将 `spawn_log_stream` 改为委托 `ProcessExecutor::execute`（或等价路径），持有 child 句柄（`struct GitStream { child, lines }`），drop 时 `start_kill` + reap，设置 `kill_on_drop(true)` + `CREATE_NO_WINDOW`。理由：审视发现 P0 缺陷——既有 `spawn_log_stream` 丢弃 child 句柄、无 kill_on_drop，调用方 drop Stream 时 git 子进程可能孤儿化；且绕过 ProcessExecutor 导致 CREATE_NO_WINDOW 曾遗漏（P0 修复记录）。
- **D7 exit_code: Option<i32> 对齐**：`AppError::signal_terminated` 新增变体表达 exit_code=None（信号终止）；既有 `GitOutput.exit_code: Option<i32>` 已正确，错误变体需对齐。理由：审视发现原设计 `GitCommandException{exit_code: i32}` 无法表达信号终止。
- **D8 错误模式匹配表扩展**：在 `backend/src/git.rs` 的 `AUTH_FAILURE_SIGNALS`（:30）+ `is_auth_failure`（:40）模式上扩展，新增 `disk_full`/`repo_corrupt`/`network_reset`/`permission_denied` 模式识别。理由：审视发现错误模式表不全（缺磁盘满/仓库损坏/网络重置），权限错误误归认证失败。
- **D9 测试改为后端集成测试**：新增 `backend/tests/git_cmd_framework_integration.rs`（真实调 `GitExecutor` 执行 `git --version`/`git nonsense`/超时/信号终止/审计脱敏），接入 `run-verification.sh` cargo test 段；不新增 E2E 套件（审视：框架层无新 HTTP 端点，E2E 无法触及新增代码，API 契约测试冒充行为测试反模式）。
- **D10 不实现 Git 版本检测全局缓存**：Heimdall 已强制 git 2.20+，本 change 不实现运行时版本检测。理由：避免过度设计。

# Open questions

- [已自检确认] CONFIRM: 目标——审视后收缩为补齐 Heimdall Git 命令执行层的真实缺口：(1) 修复 spawn_log_stream child 句柄泄漏 + 委托 ProcessExecutor（P0）；(2) 扩展 AppError 错误模式表（signal_terminated/disk_full/repo_corrupt/network_reset/permission_denied，不新建 GitError）；(3) GitCommandBudget 三档超时（复用 ProcessExecutor，不双层包裹，不引入 CancellationToken）；(4) DEBUG 级 args 脱敏；(5) 后端集成测试替代 E2E。不新建 trait 层、不新建 GitError、不引入 CancellationToken/GitCompoundHandler。范围——提案 §3.2/3.3/3.4 + §5.1/5.3（审视后收窄）。关键决定——D1-D10。验收——A1-A7。非目标——新建 trait/GitError/CancellationToken/Compound/E2E/重写底层/路由迁移/具体子命令。Auto mode 下 agent 自检确认：审视结论基于三路 subagent 实证，设计可行性硬伤已修复（循环依赖/双层超时/exit_code 类型/child 句柄），范围已收窄至真实缺口。

# Verification expectations

- **单元测试**（`backend/src/`）：`sanitize_args` 脱敏（敏感索引→`***`）；`GitCommandBudget` 三档 timeout 值；`AppError` 新变体构造；错误模式匹配（disk_full/repo_corrupt/network_reset/permission_denied/signal_terminated）
- **后端集成测试**（`backend/tests/git_cmd_framework_integration.rs`）：`GitExecutor::run` 真实执行 `git --version` 返回 stdout；`git nonsense` 返回 `AppError::git_error`；超时触发 `AppError::git_timeout`（真实长命令）；信号终止触发 `AppError::signal_terminated`（如 `git --version` 杀进程模拟）；`spawn_log_stream` 修复后逐行解析 `git status --porcelain`；child 句柄 drop 时清理（受控实验：剥离 child 持有跑同一套件，断言孤儿进程变红）
- **既有 E2E 回归**：`run-verification.sh` 既有套件全绿（特别是 `git4idea-cmd-test.mjs`、`git-repo-model.mjs`、`vcslog-framework-test.mjs`）
- **孤儿测试防护**：`grep git_cmd_framework run-verification.sh` 返回 ≥1 行（cargo test 段）
- **受控实验**：剥离 `spawn_log_stream` child 持有修复（改回丢弃 child）跑同一套件，断言孤儿进程检测变红；剥离错误模式扩展跑同一套件，断言 disk_full/repo_corrupt 识别变红
- **3 连跑稳定**：后端集成测试连续 3 次结果一致
- **跨平台**：Windows 路径含空格/Unicode/中文；CRLF 不影响 `spawn_log_stream` 逐行解析；`CREATE_NO_WINDOW` 在 `spawn_log_stream` 路径已设置
- **向后兼容**：`cargo build --release` 成功；既有 `GitCommandRunnerExt::log_stream` 调用方不受破坏；既有 `GitExecutor::run` 签名兼容（`sensitive_args` 可选参数）
