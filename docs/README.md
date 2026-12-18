# Heimdall 文档索引

本目录遵循 [Diátaxis](https://diataxis.fr/) 文档架构，按用途分为四个象限。

## Diátaxis 四象限

| 类型 | 目录 | 用途 | 面向谁 |
|------|------|------|--------|
| 📚 Tutorials | `tutorials/` | 手把手教程，学习导向 | 新手 |
| 🔧 How-to Guides | `how-to/` | 操作指南，问题导向 | 有基础的开发者 |
| 📖 Reference | `reference/` | 技术参考，信息导向 | 查字段、查命令 |
| 💡 Explanation | `explanation/` | 原理与决策，理解导向 | 想理解"为什么" |

判断一篇文档该放哪：
- 教人**第一次做成** → Tutorials
- 解决**一个具体任务** → How-to
- 提供**精确字段/参数** → Reference
- 解释**背景与取舍** → Explanation

## How-to Guides（操作指南）

| 文档 | 用途 |
|------|------|
| [delivery-gates.md](how-to/delivery-gates.md) | 交付门禁规范（提交前必读） |
| [verification-principles.md](how-to/verification-principles.md) | 自动化验证应该/禁止项 |
| [same-pattern-sweep.md](how-to/same-pattern-sweep.md) | 同类模式扩散排查规范 |
| [testing-guidelines.md](how-to/testing-guidelines.md) | 测试编写规范 |
| [releasing.md](how-to/releasing.md) | 发布流程（版本号、tag、构建验证、推送） |

## Reference（技术参考）

| 文档 | 用途 |
|------|------|
| [api-endpoints.md](reference/api-endpoints.md) | API 端点参考 |
| [configuration.md](reference/configuration.md) | 配置项参考 |
| [verification-matrix.md](reference/verification-matrix.md) | 分支覆盖矩阵模板 |
| [defect-patterns.md](reference/defect-patterns.md) | 缺陷模式库 |
| [git-hooks.md](reference/git-hooks.md) | Git Hooks 文档 |
| [acceptance-matrix-template.md](reference/acceptance-matrix-template.md) | 验收矩阵模板 |
| [postmortem-template.md](reference/postmortem-template.md) | 缺陷逃逸复盘模板 |
| [ux-metrics.md](reference/ux-metrics.md) | 可用性质量度量 |

## Explanation（原理与决策）

| 文档 | 用途 |
|------|------|
| [design-principles.md](explanation/design-principles.md) | 设计哲学与关键决策依据 |
| [adrs/](explanation/adrs/) | 架构决策记录（ADR） |
| [proposals/](explanation/proposals/) | 历史提案与决策回顾 |
| [learning/](explanation/learning/) | 项目经验与踩坑记录 |

## Comet 工作流产物

| 目录 | 用途 |
|------|------|
| [comet/archive/](comet/archive/) | 已归档 change（按日期组织，含 brief/spec/verification） |
| [comet/changes/](comet/changes/) | 活跃 change（进行中的工作流产物） |
| [comet/specs/](comet/specs/) | Capability spec（能力规格定义） |
| [comet/artifacts/](comet/artifacts/) | 构建与验收历史工件 |

## 项目顶层文档

| 文档 | 用途 |
|------|------|
| [../README.md](../README.md) | 项目概览、核心特性、下载安装 |
| [../CHANGELOG.md](../CHANGELOG.md) | 版本变更日志 |
| [../CONTRIBUTING.md](../CONTRIBUTING.md) | 贡献指南（分支管理、Worktree、PR 流程） |
| [../AGENTS.md](../AGENTS.md) | AI Agent 速查（命令、门禁、验证规范） |

## 文档规范

- **中文优先**：文档主体用中文；代码标识符与外部链接保持英文原文。
- **不重复内容**：AGENTS.md 与 CONTRIBUTING.md 互相引用、不重复；顶层文档与 `docs/` 内文档不重复。
- **测试产物**：测试用例入库，测试执行报告不入库（Comet 归档 verification.md 例外）。
- **失效引用**：禁止引用已归档的 `docs/comet/changes/<change>/` 路径（pre-commit hook 与 CI 双重检查）。
- **内部路径**：禁止入库开发者本地 Windows 绝对路径。
