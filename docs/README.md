# Heimdall 文档索引

本目录是 Heimdall 项目的文档根。按用途分类如下：

## 工程规范（必读）

| 文档 | 用途 | 主要读者 |
| --- | --- | --- |
| [`design-principles.md`](design-principles.md) | 设计哲学与关键决策依据（极低内存 / SSOT / 本机优先 / 单文件分发） | 全员 |
| [`verification-principles.md`](verification-principles.md) | 自动化验证应该/禁止项（真实编译 + 静默模式 + 产物断言） | AI Agent / 开发者 |
| [`same-pattern-sweep.md`](same-pattern-sweep.md) | 同类模式扩散排查规范（修复时必须全仓 grep） | AI Agent / 开发者 |
| [`verification-matrix.md`](verification-matrix.md) | 分支覆盖矩阵模板（验收项须标注实际覆盖分支） | AI Agent / 开发者 |

## 项目顶层文档（仓库根目录）

| 文档 | 用途 |
| --- | --- |
| [`../README.md`](../README.md) | 项目概览、核心特性、下载安装、项目结构、里程碑 |
| [`../CHANGELOG.md`](../CHANGELOG.md) | 版本变更日志（Keep a Changelog 格式） |
| [`../CONTRIBUTING.md`](../CONTRIBUTING.md) | 贡献指南（开发环境、提交规范、PR 流程、测试要求） |
| [`../AGENTS.md`](../AGENTS.md) | AI Agent 速查（命令、端口、do-not-commit、验证原则入口） |
| [`../RELEASING.md`](../RELEASING.md) | 发布流程（版本号 / tag / 构建验证 / 推送 / tag 推送验证） |

## Comet 工作流产物

| 目录 | 用途 |
| --- | --- |
| [`comet/changes/`](comet/changes/) | 活跃 change（进行中的工作流产物，归档后迁移到 `archive/`） |
| [`comet/archive/`](comet/archive/) | 已归档 change（按 `<日期>-<change-name>/` 组织，含 brief/spec/verification） |
| [`comet/specs/`](comet/specs/) | Capability spec（能力规格定义，按 capability 名组织） |
| [`comet/artifacts/`](comet/artifacts/) | 构建与验收历史工件归档（builder-handoff / verifier-response 等） |

## 其他文档系统

| 目录 | 用途 |
| --- | --- |
| [`openspec/`](openspec/) | OpenSpec change（与 Comet 并行的工作流，已归档 change 在 `openspec/changes/archive/`） |
| [`superpowers/reports/`](superpowers/reports/) | Superpowers 工作流验证报告（审计归档证据） |

## 文档规范

- **中文优先**：文档主体用中文；代码标识符与外部链接保持英文原文。
- **不重复内容**：AGENTS.md 与 CONTRIBUTING.md 互相引用、不重复；顶层文档与 `docs/` 内文档不重复。
- **测试产物**：测试用例入库，测试执行报告不入库（Comet 归档 verification.md 例外）。
- **失效引用**：禁止引用已归档的 `docs/comet/changes/<change>/` 路径（pre-commit hook 与 CI 双重检查）。
- **内部路径**：禁止入库开发者本地 Windows 绝对路径（如 `D:\` 盘符下的私有目录等，详见 `githooks/pre-commit` 内部路径泄漏黑名单，pre-commit hook 与 CI 双重检查）。
