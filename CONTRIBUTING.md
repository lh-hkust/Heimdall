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

脚本会在 `HEIMDALL_PORT=2652` 启动 release 后端并依次运行 `frontend/tests/` 下全部 Playwright 套件。运行前需先完成上述两端构建。完整验证结果见 `docs/comet/archive/2026-10-13-rebased-web-git-tool/verification.md`。

### 单独运行某个测试套件

```bash
cd frontend
HEIMDALL_PORT=2652 node tests/e2e-smoke.mjs
```

（需先手动启动后端：`HEIMDALL_PORT=2652 ./backend/target/release/heimdall`）

## 提交规范

> **生效范围**：从当前 HEAD 起强制生效；Phase 1 开发期间的历史提交不追溯重写。

从当前 HEAD 起，所有提交必须遵循 [Conventional Commits](https://www.conventionalcommits.org/zh-hans/v1.0.0/) 风格。

格式：`<type>(<scope>): <subject>`

- `<type>` 为下表之一。
- `<scope>` 可选，建议取模块名优先（参考 `git log --oneline` 中已用 scope，如 `backend` / `frontend` / `tests` / `docs` / `ci` / `release` / `comet` / `audit` / `ui-framework` / `editor-framework` / `file-indexing` / `centralize-config` / `platform-core` / `vcslog-framework` 等）；新增 scope 在使用前请先与维护者确认。
- `<subject>` 建议用中文（与项目语言一致）；如用英文须在项目内保持一致。以动词开头、结尾不加句号。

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
fix(backend): 修复状态缓存导致刷新无效
feat(frontend): 新增行级暂存面板
docs: 补充发布流程说明
test: 新增 pipe 缓冲区死锁回归用例
```

### 激活本地钩子（一次性，新克隆/首次配置必做）

仓库内置 `githooks/pre-commit`（版本一致性 + 失效归档路径黑名单 + 内部路径泄漏黑名单）与 `githooks/commit-msg`（Conventional Commits 校验）。`.git/hooks/` 默认仅有 sample，必须显式激活 `core.hooksPath` 才生效：

```bash
git config core.hooksPath githooks
```

不执行此命令则本地钩子不运行（仅 CI commitlint job 兜底远程校验）。

### 提交前检查项清单

| 检查项 | 类型 | 描述 | 失败后果 |
| --- | --- | --- | --- |
| 版本一致性 | **自动**（pre-commit） | `backend/Cargo.toml` 与 `frontend/package.json` 的 `version` 字段一致 | 提交被拒绝 |
| 失效归档路径 | **自动**（pre-commit） | 不得引用已归档的 `docs/comet/changes/<change>/` 路径 | 提交被拒绝 |
| 内部路径泄漏 | **自动**（pre-commit） | 不得入库 `<local-workspace>` / `D:\OpenSource` / `D:\GitRepo` / `D:\DevOps` 等开发者本地路径 | 提交被拒绝 |
| Commit 格式 | **自动**（commit-msg + CI commitlint） | Conventional Commits（type/scope/subject 格式） | 提交被拒绝 |
| 测试语法 | 手动 | `node --check frontend/tests/<your-test>.mjs` | CI 失败 |
| 受影响套件 | 手动 | 运行相关 E2E 套件（功能联动时跑全量 `bash scripts/run-verification.sh`） | CI 失败 |
| 验证原则 | 手动 | 遵循 [`docs/verification-principles.md`](docs/verification-principles.md) | CI 失败或归档审计失败 |

## PR 流程

1. 从 `main` 切出特性分支：`git checkout -b feat/<topic>`（分支名与提交类型一致，如 `fix/<topic>`、`docs/<topic>`）。
2. 按提交规范小步提交。
3. 本地跑通测试（见下节"测试要求"）。
4. 推送分支并创建 PR 至 `main`。
5. 审查通过后合并；建议 Squash 合并并保留规范化 commit message。
6. 涉及前后端联动改动时，合并前执行 `bash scripts/run-verification.sh` 全量验证。

## 测试要求

提交前必须满足：

1. **测试语法检查**：新增/修改的测试文件先做语法验证：

   ```bash
   node --check frontend/tests/<your-test>.mjs
   ```

2. **相关套件通过**：运行受影响的测试套件（见上文"单独运行"）；涉及功能联动时运行全量 `bash scripts/run-verification.sh`。
3. **遵循验证原则**：自动化验证的应该/禁止项见 [`docs/verification-principles.md`](docs/verification-principles.md)——涉及编译器/打包器必须真实编译并断言产物；安装/卸载验证一律静默模式 + 产物/注册表断言；禁止交互弹窗式自动化验证。

## 文档更新触发清单

> **审计 P0-3（01-Audit）：定义"什么时候需要新增 / 更新 / 归档文档"的触发清单，避免文档与代码不同步。**

| 触发事件 | 必须更新 | 责任人 |
| --- | --- | --- |
| 新增 feature 上线 | `CHANGELOG.md` + `docs/how-to/` 或 `docs/tutorials/`（如适用） | 开发者 |
| 新增 / 修改 API 端点 | `docs/reference/api-endpoints.md` | 后端开发者 |
| 新增 / 修改 CLI 参数 | `docs/reference/cli-arguments.md` | 后端开发者 |
| 新增 / 修改配置项 | `docs/reference/configuration.md` | 后端开发者 |
| 新增 / 修改环境变量 | `docs/reference/environment-variables.md` | 后端开发者 |
| 新增 / 修改键盘快捷键 | `docs/reference/keyboard-shortcuts.md` | 前端开发者 |
| 设计决策变更 | 新增 `docs/explanation/adrs/000X-*.md` + 更新 `docs/explanation/design-principles.md`（如影响原则） | Tech Lead |
| 新增依赖（crate / npm） | 新增 ADR（评估内存/体积影响，对齐「极低内存优先」原则） | 引入者 |
| Comet change 归档 | `CHANGELOG.md`（追加条目）+ `docs/comet/specs/<capability>/spec.md`（如 spec 变更） | Comet 流程 |
| 修复 P0/P1 bug | `docs/how-to/troubleshoot.md`（如适用） | 修复者 |
| 工作流变更（如改 Comet 配置） | `AGENTS.md` + `.comet/config.yaml` 注释 | Tech Lead |
| 新增测试套件 | `scripts/run-verification.sh` + `scripts/run-verification.ps1`（双侧同步）+ `frontend/tests/build-dist-test.mjs`（断言套件集对齐） | 测试开发者 |

## change scope 确定 / 归档标准

| 标准 | 阈值 | 处理 |
| --- | --- | --- |
| change tasks 数 | > 12 | 拆分为 Supervisor + Child（参考用户记忆 `experience_large-change-split-into-supervisor-plus-children.md`） |
| change 影响文件数 | > 8 | 评估拆分 |
| change 跨多个 capability | 是 | 按 capability 拆分 |
| change 验收通过 | 全部 acceptance passed | 可归档 |
| change 归档前 | `CHANGELOG.md` 已追加条目 | 强制检查 |
| change 归档后 | `docs/comet/changes/<name>/` 删除 | 强制清理（避免 stale change 阻塞新 change 创建） |

## 勿提交清单

详见 [`AGENTS.md`](AGENTS.md)「do-not-commit 清单」与「测试产物策略」。提交前用 `git status` 复核；CI 兜底校验版本一致性、commit 格式、失效归档路径、内部路径泄漏（见上文「提交前检查项清单」）。
