# 变更日志

本项目的所有显著变更记录于此。格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.0.0/)，版本语义参考 [Semantic Versioning](https://semver.org/lang/zh-CN/)。

## [2026-10-13] — 代码整洁度修复

- 清理代码结构与格式问题，无功能行为变更。

## [2026-10-13] — Phase 1 四轮审计修复

- **第一轮审计（P0+P1 缺陷修复）**：修复 13 项 P0 与 15 项 P1 缺陷（`2fd45e1`）。
- **第二轮审计（R-01~R-07 修复）**：修复 3 项严重 + 4 项中等缺陷，含计时问题（`9e71edf`）。
- **第三轮审计（pipe 缓冲区死锁 + A40/A41 spec 语义）**：
  - 修复 Windows 下大 Diff 输出（>64KB pipe 缓冲区）导致的 GIT_TIMEOUT 死锁，回归测试见 `frontend/tests/pipe-buffer-deadlock-test.mjs`（7/7 断言，diff 184ms）。
  - 按 spec 语义修正 A40（回滚已暂存文件 → 禁用 + 提示"请先取消暂存"）与 A41（回滚未跟踪文件 → 强确认"将删除文件，不可恢复"）的前后端行为，验证见 `frontend/tests/a40a41-final.mjs` 与 `frontend/tests/audit3-discard-test.mjs`。
- 修复 `create_branch` 相关缺陷（`856bc4a`）。

## [2026-10-13] — Phase 1 实现

- **后端**：Rust + Axum + tokio（current_thread）实现全部 REST API（项目打开/初始化、仓库状态、提交、回滚、分支、Diff、远程 fetch/pull/push、reset、提交历史、merge/abort、clone、凭证检测、stash）。release 二进制 2.7MB，Windows WorkingSet 基线 11.7MB（≤12MB 预算）。
- **前端**：Vue 3 + Element Plus + Pinia 实现主界面（变更列表、Diff 并排视图、分支选择器、提交编辑器、远程操作、Reset、历史、Merge、Clone 对话框等），大 Diff 虚拟滚动。
- **E2E 测试**：Playwright 套件覆盖 48 项验收（smoke 8/8、extended 12/12、clone 2/2、abort 7/7、blocked-harness 16/16、comprehensive、memory 等），见 `frontend/tests/`。
- 验收结果：48/48 通过（见 `docs/comet/changes/rebased-web-git-tool/verification.md`）。

## [2026-10-12] — 项目初始化

- 项目立项（Comet Native 工作流，change：`rebased-web-git-tool`）。
- 产出项目简介（`docs/comet/changes/rebased-web-git-tool/brief.md`）与规格（`specs/heimdall/spec.md`）：27 项功能清单（Phase 1：12 项 / Phase 2：8 项 / Phase 3：8 项，含重编号项）、48 项验收场景、内存/性能约束、安全约束。
