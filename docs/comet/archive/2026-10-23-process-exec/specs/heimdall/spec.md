## Requirement: process-exec 进程执行框架（T0: 3.1.4）
为 Heimdall backend 建立模块化的进程执行框架，将现有 MVP 中 git.rs 内联的 tokio::process::Command 调用重构为独立的、可复用的进程执行层。参考 Rebased 项目的进程执行规格，建立通用进程执行器、Git 命令执行器、进程输出解析器框架和事件检测框架，为后续 Git 客户端核心（阶段 3）提供坚实的基础设施。本次为 T0 阶段 3.1.4，仅交付进程执行框架骨架与重构，不实现 IJent、进程提权、进程中介、终端集成等后续阶段功能。

### Scenario: ProcessExecutor 执行 git status 命令并返回输出
Given 一个有效的 Git 仓库路径
And 一个 ProcessExecutor 实例
When 调用 executor.run(repo_root, &["git", "status", "--porcelain=v1"], 15s)
Then 返回 ProcessOutput { stdout, stderr, exit_code: 0, success: true }
And stdout 包含 git status 的 porcelain 格式输出

### Scenario: 命令执行超时后进程被终止
Given 一个 ProcessExecutor 实例
When 调用 executor.run(repo_root, &["git", "log", "--all"], 1ms)
Then 返回 Err(AppError::git_timeout)
And git 子进程已被 kill

### Scenario: GitExecutor 清理继承的 git 环境变量
Given Heimdall 从 git worktree 内启动
When 调用 git_executor.run_utf8(repo_root, &["status"], false)
Then 子进程的 GIT_DIR / GIT_WORK_TREE / GIT_INDEX_FILE 环境变量被清除
And GIT_TERMINAL_PROMPT=0 阻止交互式提示

### Scenario: run_utf8 自动添加 core.quotepath=false 和 core.autocrlf=false
Given 一个 GitExecutor 实例
When 调用 git_executor.run_utf8(repo_root, &["status"], false)
Then 实际执行的命令包含 -c core.quotepath=false -c core.autocrlf=false

### Scenario: GitExecutor 通过信号量限制并发 git 进程数
Given 一个 GitExecutor 实例（semaphore permits = 4）
When 同时发起 6 个 git 命令
Then 最多 4 个 git 进程同时运行
And 其余 2 个等待 permit 释放后执行

### Scenario: EventDetector 从 git stderr 检测合并冲突
Given 一个 ConflictDetector 实例
When git stderr 包含 CONFLICT 信号
Then ConflictDetector::detect_conflict 返回匹配的信号

### Scenario: OutputParser trait 解析 git status porcelain 输出
Given 一个实现了 OutputParser 的 GitStatusParser
When 解析 porcelain v1 格式的 status 输出
Then 返回正确数量的 ChangeEntry

### Scenario: GUI 子系统下 git 子进程不弹出控制台窗口
Given Heimdall 以 windows_subsystem=windows 编译运行
When GitExecutor 在 Windows 上启动 git 子进程
Then 子进程附带 CREATE_NO_WINDOW 标志

### Scenario: 大输出不导致管道死锁
Given 一个 GitExecutor 实例
When git log 输出超过 64KB
Then stdout 和 stderr 被并发读取
And 命令正常完成，不因管道满而 hang 死

### Scenario: 重构后所有现有 Git 操作行为保持不变
Given Heimdall 后端以新进程执行框架重构后
When 执行所有 Git 操作
Then 所有操作的行为与重构前完全一致
And 现有 E2E 测试套件全部通过
