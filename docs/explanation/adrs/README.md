# ADR 索引

> 架构决策记录（Architecture Decision Records），按 [ADR 格式](https://adr.github.io/) 记录关键决策的上下文、决策、后果。

| ADR | 标题 | 状态 | 日期 |
| --- | --- | --- | --- |
| [0001](0001-current-thread-tokio.md) | 选择 tokio current_thread 而非 multi_thread | Accepted | 2026-10-12 |
| [0002](0002-single-binary-embed.md) | 选择 rust-embed 内嵌前端而非独立静态文件 | Accepted | 2026-10-12 |
| [0003](0003-nsis-installer.md) | 选择 NSIS 而非 MSI 作为 Windows 安装器 | Accepted | 2026-10-16 |
| [0004](0004-comet-native-workflow.md) | 选择 Comet Native 而非 GitHub Projects 作为变更工作流 | Accepted | 2026-10-12 |
| [0005](0005-port-incremental-probe.md) | 端口递增探测而非随机回退 | Accepted | 2026-10-17 |
| [0006](0006-remove-panic-abort.md) | 移除 panic="abort" 改用默认 unwind | Accepted | 2026-10-20 |

## 何时新增 ADR

参考 `CONTRIBUTING.md` 「文档更新触发清单」：

- 设计决策变更（如新增/移除核心依赖、改变并发模型、改变分发策略）
- 新增依赖（crate / npm）需评估内存/体积影响时
- 工作流变更（如改 Comet 配置、改发布流程）

## ADR 格式

每份 ADR 含 4 节：

1. **状态**：Proposed / Accepted / Deprecated / Superseded
2. **上下文**：决策背景与可选方案
3. **决策**：选择什么
4. **后果**：正面/负面影响 + 风险缓解
