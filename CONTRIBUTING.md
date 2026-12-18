# 贡献指南（Heimdall）

欢迎为 Heimdall 贡献代码。本文档面向**人工**协作流程；AI Agent 请另见 [`AGENTS.md`](AGENTS.md)（命令速查与行为约束），两者互相引用、不重复内容。

## 项目简介

Heimdall 是一个后端进程内存占用极低（RSS < 50MB、基线 < 10MB）的 Web 架构可视化 Git 管理工具：Rust（Axum + tokio）+ 浏览器前端（Vue 3 + Element Plus），编译为单个可执行文件，启动后自动打开浏览器并仅绑定本机（localhost）。功能与架构详见 [`README.md`](README.md)。

## 开发环境设置

| 依赖 | 最低版本 | 说明 |
| --- | --- | --- |
| Rust / Cargo | 1.87+ | 后端工具链（rustc + cargo） |
| Node.js | 20+ | 前端构建与 Playwright E2E 测试 |
| Git | 2.56+ | 项目版本管理，同时是后端调用的 Git CLI |
| Playwright 浏览器 | — | E2E 驱动系统 Chrome（`channel: 'chrome'`）；macOS / Linux 首次运行前执行 `cd frontend && npx playwright install chromium` |

版本检查：

```bash
cargo --version
node --version
git --version
```

## 分支与 Worktree 规范

### 分支命名

格式：`<type>/<kebab-case-description>`

- `type` 与 Conventional Commits 一致（见下文「提交规范」）
- 示例：`feat/branch-graph`、`fix/csrf-restart`、`docs/diataxis-restructure`
- **禁止**：日期、时间、序号、随机后缀、中文

### Worktree 隔离

多会话并行开发时，必须使用 worktree 隔离，避免工作区冲突：

```bash
# 创建 worktree（从 origin/main 新建特性分支）
git worktree add .worktrees/branch-graph -b feat/branch-graph origin/main
cd .worktrees/branch-graph

# 用完后清理
git worktree remove .worktrees/branch-graph
```

### Worktree 规则

| 规则 | 说明 |
|------|------|
| 目录位置 | `.worktrees/` 下，不在其他路径创建 |
| 命名 | 去掉 `<type>/` 前缀的分支名（kebab-case） |
| 清理 | 合并后立即 `git worktree remove` + 删除构建缓存 |
| 并行隔离 | 多会话并行必须 worktree 隔离 |

### 清理规则

合并后必须执行以下清理步骤：

```bash
# 1. 移除 worktree
git worktree remove .worktrees/<name>

# 2. 清理 Rust 构建缓存（debug 构建目录可占数 GB）
rm -rf .worktrees/<name>/backend/target/

# 3. 删除本地分支
git branch -d <type>/<name>

# 4. 删除远程分支（如已推送）
git push origin --delete <type>/<name>
```

> **禁止遗留**：不清理的 worktree 会堆积，Rust `target/` 目录尤其消耗存储。

### Worktree DoD 清单

- [ ] PR 已 Squash Merge 到 `main`
- [ ] `git worktree remove .worktrees/<name>` 已执行
- [ ] 构建缓存已清理（`backend/target/` 等）
- [ ] 本地分支已删除
- [ ] 远程分支已删除（如已推送）

### 合并策略

- 所有变更通过 PR 合入 `main`，禁止直接推送
- 使用 **Squash Merge**，保持 `main` 历史线性
- **禁止**在非版本发布时打 `merged/` 标签——Heimdall 只在版本发布时打 tag（见 [docs/how-to/releasing.md](docs/how-to/releasing.md)）
- 合并后分支立即删除，不留僵尸分支

## 构建与测试

### 后端（release 构建）

```bash
cargo build --release --manifest-path backend/Cargo.toml
```

产物：`backend/target/release/heimdall`。

### 前端（构建内嵌资源）

```bash
cd frontend
npm ci        # 干净安装（推荐，见"勿提交清单"）
npm run build
```

产物：`frontend/dist/`，由后端 rust-embed 内嵌；修改前端后需重新执行 `cargo build --release` 才会体现到二进制。

### 一键验证（全部 E2E 套件）

```bash
bash scripts/run-verification.sh
```

脚本会在 `HEIMDALL_PORT=2652` 启动 release 后端并依次运行 `frontend/tests/` 下全部 Playwright 套件。运行前需先完成上述两端构建。

### 单独运行测试套件

```bash
cd frontend
HEIMDALL_PORT=2652 node tests/e2e-smoke.mjs
```

（需先手动启动后端：`HEIMDALL_PORT=2652 ./backend/target/release/heimdall`）

## 提交规范

格式：`<type>(<scope>): <subject>`

- `<type>` 为下表之一。
- `<scope>` 可选，建议取模块名（如 `backend` / `frontend` / `tests` / `docs` / `ci` / `release`）；新增 scope 在使用前请先与维护者确认。
- `<subject>` 用英文（imperative mood, lowercase, no trailing period），与 Conventional Commits 工具链兼容。

| 类型 | 用途 |
| --- | --- |
| `feat:` | 新功能 |
| `fix:` | 缺陷修复 |
| `test:` | 测试（新增或修改用例） |
| `docs:` | 文档（README、CHANGELOG、贡献指南等） |
| `refactor:` | 重构（不改变行为） |
| `chore:` | 杂项（依赖、构建脚本、配置等） |
| `style:` | 格式调整（不影响逻辑） |
| `perf:` | 性能优化（不改变行为的性能改进） |
| `build:` | 构建系统或外部依赖变更（Cargo.toml/package.json/CI workflow 等） |
| `ci:` | CI 配置变更（`.github/workflows/`、commitlint 配置等） |

示例：

```text
fix(backend): fix stale cache causing refresh failure
feat(frontend): add line-level staging panel
docs: add release process documentation
test: add pipe buffer deadlock regression test
```

### 激活本地钩子（一次性，新克隆/首次配置必做）

仓库内置 `githooks/pre-commit`（版本一致性 + 失效归档路径黑名单 + 内部路径泄漏黑名单）与 `githooks/commit-msg`（Conventional Commits 校验）。必须显式激活 `core.hooksPath` 才生效：

```bash
git config core.hooksPath githooks
```

不执行此命令则本地钩子不运行（仅 CI commitlint job 兜底远程校验）。

### 提交前检查项清单

| 检查项 | 类型 | 失败后果 |
| --- | --- | --- |
| 版本一致性（`backend/Cargo.toml` 与 `frontend/package.json`） | 自动（pre-commit） | 提交被拒绝 |
| 内部路径泄漏（不得入库开发者本地路径） | 自动（pre-commit） | 提交被拒绝 |
| Commit 格式（Conventional Commits） | 自动（commit-msg + CI） | 提交被拒绝 |
| 测试语法（`node --check`） | 手动 | CI 失败 |
| 受影响 E2E 套件通过 | 手动 | CI 失败 |

> 验证原则与执行规范详见 [`AGENTS.md`](AGENTS.md)「验证原则」与「验证执行规范」段落。

## PR 流程

1. 从 `origin/main` 创建特性分支或 worktree（见「分支与 Worktree 规范」）。
2. 小步提交，本地跑通受影响的测试套件。
3. 推送分支并创建 PR 至 `main`。
4. 审查通过后 Squash Merge 合并，合并后按 DoD 清单清理 worktree 与分支。

## 文档架构（Diátaxis）

项目文档按 [Diátaxis](https://diataxis.fr/) 四象限组织：

| 类型 | 用途 | 目录 | 面向谁 |
|------|------|------|--------|
| Tutorials | 手把手教程 | `docs/tutorials/` | 新手 |
| How-to Guides | 操作指南 | `docs/how-to/` | 有基础的开发者 |
| Reference | 技术参考 | `docs/reference/` | 查字段、查命令 |
| Explanation | 原理与决策 | `docs/explanation/` | 想理解"为什么" |

### 文档更新触发清单

| 触发事件 | 必须更新 |
| --- | --- |
| 新增 feature 上线 | `CHANGELOG.md` + `docs/tutorials/` 或 `docs/how-to/`（如适用） |
| 新增 / 修改 API 端点 | `docs/reference/api-endpoints.md` |
| 新增 / 修改配置项或环境变量 | `docs/reference/configuration.md` |
| 设计决策变更 | 新增 `docs/explanation/adrs/000X-*.md` |
| 新增依赖（crate / npm） | 新增 ADR（评估内存/体积影响，对齐「极低内存优先」原则） |
| 修复 P0/P1 bug | `docs/how-to/troubleshoot.md`（如适用） |
| 工作流变更（如改 Comet 配置） | `AGENTS.md` + `.comet/config.yaml` 注释 |
| 新增测试套件 | `scripts/run-verification.sh` + `scripts/run-verification.ps1`（双侧同步） |

## 勿提交清单

详见 [`AGENTS.md`](AGENTS.md)「do-not-commit 清单」与「测试产物策略」。提交前用 `git status` 复核；CI 兜底校验版本一致性、commit 格式、失效归档路径、内部路径泄漏。
