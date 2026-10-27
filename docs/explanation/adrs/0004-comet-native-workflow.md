# ADR-0004：选择 Comet Native 而非 GitHub Projects 作为变更工作流

## 状态

Accepted（2026-10-12 项目初始化时确定）

## 上下文

项目需要变更追踪工作流（change tracking workflow）。主流选项：

1. **GitHub Projects**（GitHub Issues + Projects board）：远程优先，依赖 GitHub
2. **Comet Native**：本地优先，change 目录 + comet-state.yaml 状态机
3. **OpenSpec**：类似 Comet，但被审计发现与 Comet 功能重叠（已归并）
4. **Superpowers**：类似 Comet，已被归并（见 docs/audits/）

## 决策

选择 **Comet Native** 作为唯一变更追踪工作流。

## 理由

1. **本地优先**：change brief/spec/verification 入库作为审计证据，无需远程依赖
2. **状态机严格**：phase（shape/build/verify/archive）+ status（active/await-user/blocked/done）+ state_version 明确，避免状态漂移
3. **AI Agent 友好**：comet CLI 提供 `new`/`status`/`next`/`archive`/`doctor` 命令，AI Agent 可直接驱动
4. **capability spec 累积**：归档后 spec 累积到 `docs/comet/specs/<capability>/spec.md`，形成项目知识库
5. **worktree 隔离**：每个 change 独立 worktree，避免主仓污染

## 后果

### 正面

- change 历史完整入库（`docs/comet/archive/`），可追溯每个决策与验收
- AI Agent 可独立驱动 Shape/Build/Verify/Archive 全流程
- 工作流状态机防止「跳过验收就归档」等违规

### 负面

- **学习曲线**：Comet Native 状态机较复杂（phase + status + state_version + iteration + attempt）
- **stale change 阻塞**：归档后 active state 未清会阻塞新 change 创建（用户记忆 `experience_comet-native-stale-change-dir-blocks-new-change.md`）
- **capability spec 累积丢失**：多次归档后 spec 仅保留最后一次增量，丢失 Phase 1/2/3 累积（用户记忆 `experience_comet-native-capability-spec-cumulative-loss.md`）
- **依赖 Comet CLI**：CLI 安装不完整或状态损坏时无法创建 change

### 风险缓解

- 归档后强制清理 `docs/comet/changes/<name>/` 目录（CONTRIBUTING.md 「change scope 标准」已规定）
- 归档后 `wc -l` 对比最完整 archive 版本 + grep 累积 Requirement 数验证 spec 完整性
- `comet native doctor --repair` 修复 stale state
- 备用方案：Comet CLI 不可用时直接用 git + Conventional Commits 推进（参考本仓库 audit-fix-round2 流程）

## 相关 ADR

- ADR-0001：选择 tokio current_thread（影响 Comet Verify 阶段验证执行）
