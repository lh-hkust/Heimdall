# ADR-0001：选择 tokio current_thread 而非 multi_thread

## 状态

Accepted（2026-10-12 项目初始化时确定）

## 上下文

Heimdall 定位为「极低内存 Web 架构可视化 Git 管理工具」，RSS 基线 < 10MB、操作峰值 < 50MB。Tokio 提供 `current_thread`（单线程）与 `multi_thread`（多线程 worker pool）两种 flavor。

## 决策

选择 `current_thread`：

```rust
#[tokio::main(flavor = "current_thread")]
async fn main() { ... }
```

## 理由

1. **极低内存优先**：multi_thread 默认 worker = CPU 核数，每 worker 默认 2MB 栈空间 = 16 核机器 32MB 起步；current_thread 仅主线程 1 个栈，远低于 12MB 预算
2. **无 CPU 密集任务**：主要 IO 是 git 子进程 + 文件读写 + HTTP，并发瓶颈是 git 进程数（受 Semaphore 限制），不是 reactor 线程数
3. **避免锁竞争**：单线程模型下 RwLock 几乎无竞争，简化并发推理
4. **对齐 Rebased ShutDownTracker**：参考项目的单线程 try/catch panic 隔离模型

## 后果

### 正面

- 二进制体积更小（无 worker pool 调度代码）
- 内存基线低（实测 11.7MB WorkingSet）
- 并发推理简单（无 worker 间状态共享）

### 负面

- **同步 IO 冻结 reactor**：`std::fs::read` 等同步 IO 会冻结整个 reactor（用户记忆 `experience_current-thread-tokio-sync-io-freezes-reactor.md`）；必须用 `tokio::fs::read` + 每文件 `yield_now`
- **CPU 密集任务阻塞**：长 CPU 任务（如大文件 trigram 索引）须用 `spawn_blocking`，否则阻塞所有请求
- **panic 隔离挑战**：单线程 panic 会终止整个进程；用 `catch_unwind` + 默认 unwind（已移除 `panic="abort"`）保证 shutdown 钩子 panic 隔离

### 风险缓解

- 所有同步 IO 强制 `tokio::fs` 或 `spawn_blocking`
- 长任务用 `spawn_blocking` + `Semaphore` 限并发
- `catch_unwind` 包裹 shutdown 钩子 + 启动后事件
- 全仓 grep `std::fs::` 在 hot path 零容忍

## 相关 ADR

- ADR-0006：移除 panic="abort" 改用默认 unwind（支持 catch_unwind）
