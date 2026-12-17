# ADR-0006：移除 panic="abort" 改用默认 unwind

## 状态

Accepted（2026-10-20 heimdall-phase3 change 时确定）

## 上下文

Rust release profile 默认 `panic = "unwind"`（生成 unwind tables，支持 `catch_unwind`）。可显式设 `panic = "abort"`（不生成 unwind tables，二进制更小，但 `catch_unwind` 静默失效）。

## 决策

移除 `panic = "abort"`，使用默认 `unwind`：

```toml
[profile.release]
opt-level = "z"
lto = "thin"
codegen-units = 1
strip = true
# 使用默认 unwind（移除 panic="abort"）：catch_unwind 在 release 下真实有效，
# 保证 shutdown 钩子/启动后事件的 panic 隔离（对齐 Rebased ShutDownTracker try/catch 惯例）。
```

## 理由

1. **shutdown 钩子 panic 隔离**：`backend/src/lifecycle/mod.rs` 用 `catch_unwind` 包裹每个 shutdown 钩子，单个钩子 panic 不应终止整个 shutdown 流程（否则数据丢失）
2. **启动后事件 panic 隔离**：`IAfterStartupHandler::execute` 同样用 `catch_unwind` 隔离
3. **对齐 Rebased ShutDownTracker**：参考项目的 try/catch panic 隔离惯例
4. **用户记忆警示**：`experience_coding-pattern_catch-unwind-panic-abort-silent-failure.md` 明确记录 `panic="abort"` 使 `catch_unwind` 静默失效，dev 单测通过但 release 失效

## 后果

### 正面

- `catch_unwind` 在 release 下真实有效，shutdown 钩子 panic 隔离可工作
- 启动后事件 panic 不会终止主流程
- dev 与 release 行为一致（dev 默认 unwind，release 也 unwind）

### 负面

- **二进制体积增加**：unwind tables 增加约 1-2MB（实测从 ~4MB 增到 5.47MB）
- **release 单测耗时**：`cargo test --release` 须真实运行 catch_unwind 路径（用户记忆 R3 审查问题 6：防止 panic=abort 回归导致 catch_unwind 失效）

### 风险缓解

- 二进制体积上限从 6MB 调整到 8MB（审计 P0-1 已调整）
- `scripts/run-verification.sh` 与 `scripts/run-verification.ps1` 双侧跑 `cargo test --release` 验证 catch_unwind 在 release 下真实有效
- 文档同步：`README.md` + `docs/explanation/design-principles.md` 已移除 `panic="abort"` 表述（审计 P1 已修复）
- CI 防回归：`cargo test --release` 步骤守护 catch_unwind 路径

## 相关 ADR

- ADR-0001：选择 tokio current_thread（单线程 panic 隔离挑战）
