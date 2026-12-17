<!--
感谢你为 Heimdall 贡献代码！请按以下模板填写 PR 描述。
提交规范见 CONTRIBUTING.md（中文优先 + Conventional Commits）。
-->

## 变更说明

<!-- 简要描述本次变更的目的与内容 -->

## 关联 issue / 审计项

<!-- 关联的 issue 编号或审计报告项（如 P0/P1/P2 编号）；无则填 N/A -->

## 变更类型

<!-- 勾选适用项（与 commit type 一致） -->

- [ ] `feat` — 新功能
- [ ] `fix` — 缺陷修复
- [ ] `test` — 测试新增/修改
- [ ] `docs` — 文档变更
- [ ] `refactor` — 重构（不改变行为）
- [ ] `chore` — 杂项（依赖、构建脚本、配置等）
- [ ] `style` — 格式调整
- [ ] `perf` — 性能优化
- [ ] `build` — 构建系统或外部依赖
- [ ] `ci` — CI 配置变更

## 验证

- [ ] 已激活本地钩子（`git config core.hooksPath githooks`）
- [ ] pre-commit 检查通过（版本一致性 / 失效归档路径 / 内部路径泄漏）
- [ ] commit 格式符合 Conventional Commits（`<type>(<scope>): <subject>`）
- [ ] 新增/修改测试已通过 `node --check <file>` 语法验证
- [ ] 受影响的测试套件本地通过（涉及功能联动时跑全量 `bash scripts/run-verification.sh`）
- [ ] 遵循 [`docs/how-to/verification-principles.md`](../docs/how-to/verification-principles.md)（真实编译 + 静默模式 + 产物断言）

## 检查清单

- [ ] 未提交 `node_modules/` / `target/` / `dist/` / `*.log` / `.cac/`
- [ ] 未提交调试残留（`debug*.tmp.mjs`）
- [ ] 未入库内部镜像 URL 或内部本地路径（开发者本地 Windows 绝对路径，如 `D:\` 盘符下的私有目录等，详见 `githooks/pre-commit` 内部路径泄漏黑名单）
- [ ] 未引用已归档的 `docs/comet/changes/<change>/` 路径
- [ ] CHANGELOG.md 已更新（如属用户可见变更）
