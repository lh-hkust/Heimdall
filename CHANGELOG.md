# 变更日志

本项目的所有显著变更记录于此。格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.0.0/)，版本语义参考 [Semantic Versioning](https://semver.org/lang/zh-CN/)。发布流程见 `RELEASING.md`。

## [0.1.0] - 2026-10-14

### 项目初始化（2026-10-12）

- 项目立项（Comet Native 工作流，change：`rebased-web-git-tool`）。
- 产出项目简介（`docs/comet/changes/rebased-web-git-tool/brief.md`）与规格（`specs/heimdall/spec.md`）：27 项功能清单（Phase 1：12 项 / Phase 2：8 项 / Phase 3：8 项，含重编号项）、48 项验收场景、内存/性能约束、安全约束。

### Phase 1 实现（2026-10-13）

- 后端：Rust + Axum + tokio（current_thread）实现全部 REST API（项目打开/初始化、仓库状态、提交、回滚、分支、Diff、远程 fetch/pull/push、reset、提交历史、merge/abort、clone、凭证检测、stash）。
- 前端：Vue 3 + Element Plus + Pinia 实现主界面（变更列表、Diff 并排视图、分支选择器、提交编辑器、远程操作、Reset、历史、Merge、Clone 对话框等），大 Diff 虚拟滚动。
- E2E：Playwright 套件覆盖 48 项验收（smoke / extended / clone / abort / blocked-harness / comprehensive / memory 等），见 `frontend/tests/`。
- 产物：release 二进制 2.7MB，Windows WorkingSet 基线 11.7MB（≤12MB 预算）。

### Phase 1 审计修复（2026-10-13）

- 第一轮：修复 13 项 P0 与 15 项 P1 缺陷（`2fd45e1`）。
- 第二轮：修复 3 项严重 + 4 项中等缺陷，含计时问题（`9e71edf`）。
- 第三轮：修复 Windows 大 Diff（>64KB pipe 缓冲区）导致的 GIT_TIMEOUT 死锁，回归测试见 `frontend/tests/pipe-buffer-deadlock-test.mjs`；按 spec 语义修正 A40（回滚已暂存文件）与 A41（回滚未跟踪文件）（`856bc4a`）。
- 第四轮 + 代码整洁度：清理死代码/重复，补 CI 与文档（`b7fa363`）；修复浏览器打开使用 127.0.0.1 被代理拦截及测试模式浏览器循环（`d663f5c`）。
- 第五轮：修复状态缓存与 Diff 交互缺陷（`8697e52`）。
- 验收凭据重写：48/48 验收项逐条映射到真实测试断言（见 `verification.md` 审计更新段）。

### 过程规范与文档（2026-10-14）

- 新增 `CONTRIBUTING.md`（人工贡献指南：环境、构建测试、提交规范、PR 流程、勿提交清单）。
- 新增 `AGENTS.md`（AI Agent 指引：项目速览、命令速查、提交规范、代理注意事项），与 `CONTRIBUTING.md` 互相引用。
- 新增 `RELEASING.md`（发布流程与版本单一源说明）。
- 版本一致性校验：`run-verification.sh` 开头对比 `backend/Cargo.toml` 与 `frontend/package.json` 的 `version`，不一致即失败（见 `RELEASING.md`）。

> 完整验收证据见 `docs/comet/changes/rebased-web-git-tool/verification.md`（48/48 验收项通过）。
