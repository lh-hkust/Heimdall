# process-exec 验收报告（T0: 3.1.4 进程执行）

- **Change**：`process-exec`（T0: 3.1.4 进程执行）
- **归档日期**：2026-10-23
- **代码基线**：`feature/process-exec` HEAD `8d022b2` + `feature/infrastructure` HEAD `d9d4cb8`
- **验收结果**：**全部通过**（单元测试 30/30 + 端到端测试 32/32）

## 验收项对照

| 验收 ID | Scenario | 单测 | E2E | 结果 |
|---|---|---|---|---|
| V1 | ProcessExecutor 执行 git status 命令并返回输出 | ✅ | ✅ | 通过 |
| V2 | 命令执行超时后进程被终止 | ✅ | ✅ | 通过 |
| V3 | GitExecutor 清理继承的 git 环境变量 | ✅ | ✅ | 通过 |
| V4 | run_utf8 自动添加 core.quotepath=false 和 core.autocrlf=false | ✅ | ✅ | 通过 |
| V5 | GitExecutor 通过信号量限制并发 git 进程数 | ✅ | ✅ | 通过 |
| V6 | EventDetector 从 git stderr 检测合并冲突 | ✅ | ✅ | 通过 |
| V7 | OutputParser trait 解析 git status porcelain 输出 | ✅ | ✅ | 通过 |
| V8 | GUI 子系统下 git 子进程不弹出控制台窗口 | ✅ | ✅ | 通过 |
| V9 | 大输出不导致管道死锁 | ✅ | ✅ | 通过 |
| V10 | 重构后所有现有 Git 操作行为保持不变 | ✅ | ✅ | 通过 |

## 测试证据

### 单元测试（30 passed, 0 failed）

```
test process::event::tests::detect_conflict_*           6 passed
test process::output::tests::parse_*                   10 passed
test process::executor::tests::*                        7 passed
test process::git_executor::tests::*                    7 passed
test result: ok. 30 passed; 0 failed
```

### 端到端测试（32 passed, 0 failed）

```
===== process-exec 测试: 32 passed, 0 failed =====
```

覆盖 V1-V10 全部场景（status 执行、CSRF 写操作、branches/log/head/remotes/diff/commit、
并发信号量、大 log 输出、merge 冲突 409、CREATE_NO_WINDOW 编译期验证、环境变量清理）。

### 回归测试

| 套件 | 结果 |
|---|---|
| abort-test（A27 merge abort） | 7 passed, 0 failed |
| clone-test | 2 passed, 0 failed |
| audit-fix-test | 通过 |
| comprehensive-harness | 通过 |

## 审查整改记录

审查报告（`process-exec-change-audit.md`）P0/P1 全部整改完成：

| 审查问题 | 严重度 | 整改 |
|---|---|---|
| D2 核心承诺未兑现（ProcessExecutor dead code） | 致命 | ✅ GitExecutor.run_raw 委托 ProcessExecutor::execute |
| D5 信号量未迁移 | 致命 | ✅ 信号量迁移到 GitExecutor 独立字段 |
| AppState 无 git_executor | 致命 | ✅ AppState 新增 git_executor 成员 |
| process 模块零单测 | 高 | ✅ 新增 30 个单元测试 |
| 无 process-exec-test.mjs | 致命 | ✅ 新增 32 项 E2E 测试 |
| dead code（GitStatusParser/ConflictDetector） | 中 | ✅ ConflictDetector 接线 git.rs 5 处；GitStatusParser conflicted 补 DD/CC |
| 超时后 wait 无二次超时 | 中 | ✅ 加 3s 二次超时 |
| stdin 在 timeout 外 | 中 | ✅ stdin 写入纳入 timeout 包裹 |
| 信号量 acquire 无超时 | 中 | ✅ 加 30s 超时 |
| run_porcelain_status 移除 -M | 中 | ✅ 恢复 -M 标志 |
| 三处代码重复 | 中 | ✅ 消除（统一委托 ProcessExecutor） |

## 已知限制

- 不实现 IJent 集成（远程/沙箱环境进程代理——留待远程仓支持阶段）。
- 不实现进程提权 / 进程中介 / 终端集成 / 凭证存储（各自独立任务）。
- `CONFLICT_SIGNALS` 为子串匹配，存在误报风险（已文档化，与既有行为一致）。
