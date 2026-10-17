# AGENTS.md — 面向 AI Agent 的开发指引

本文件为 AI 编程 Agent 提供 Heimdall 项目的快速上下文。面向人的完整流程见 [`CONTRIBUTING.md`](CONTRIBUTING.md)，两者互相引用、不重复内容。

## 项目速览

- **中文优先项目**：文档与提交信息以中文为主，用户面文档（README）提供英文摘要。
- **技术栈**：Rust 后端（Axum + tokio `current_thread`）+ Vue 3 前端（Vite 构建），前端内嵌为单个可执行文件。
- **工作流**：Comet Native。`.comet/config.yaml` 为刻意入库跟踪的配置，勿删除、勿修改 `schema` 值。
- **当前版本**：`0.2.0`（SemVer；发布流程见 `RELEASING.md`）。

## 构建命令

Windows 环境提供 Bash 与 PowerShell 两套等价脚本（推荐用 PowerShell，无需 Git Bash）：

```powershell
# 发行构建（便携版 zip + NSIS 安装包 + sha256）
powershell -ExecutionPolicy Bypass -File scripts/build-dist.ps1            # 完整构建
powershell -ExecutionPolicy Bypass -File scripts/build-dist.ps1 -SkipFrontend -SkipNsis   # 复用已有二进制，仅打包
```

```bash
# Bash 版（Git Bash / Linux）
bash scripts/build-dist.sh          # 等价于 build-dist.ps1
bash run-verification.sh            # 全量验证（Bash 版）
```

```powershell
# 全量验证（PowerShell 版；需先完成两端构建；脚本开头会自动校验前后端版本一致性）
powershell -ExecutionPolicy Bypass -File scripts/run-verification.ps1
```

```bash
# 单步构建（不打包）
cargo build --release --manifest-path backend/Cargo.toml
cd frontend && npm ci && npm run build
```

## 端口与二进制约定

- 测试端口固定 **`HEIMDALL_PORT=2652`**（`run-verification.sh` 与全部 E2E 套件统一使用）。
- 后端可执行文件：`backend/target/release/heimdall`。
- 测试套件为 `frontend/tests/*.mjs`，单跑方式：

  ```bash
  cd frontend && HEIMDALL_PORT=2652 node tests/<file>.mjs
  ```

  （需先手动启动后端：`HEIMDALL_PORT=2652 ./backend/target/release/heimdall`）

## 提交规范

提交信息遵循 Conventional Commits：`<type>(<scope>): <subject>`，subject 用中文。类型：`feat` / `fix` / `test` / `docs` / `refactor` / `chore` / `style`。

示例：`fix(backend): 修复状态缓存导致刷新无效`

### 激活本地钩子（一次性，新克隆/首次配置必做）

仓库内置 `githooks/pre-commit`（版本一致性 + 失效归档路径黑名单）与 `githooks/commit-msg`（Conventional Commits 校验）。`.git/hooks/` 默认仅有 sample，必须显式激活 `core.hooksPath` 才生效：

```bash
git config core.hooksPath githooks
```

不执行此命令则本地钩子不运行（仅 CI commitlint job 兜底远程校验）。

## do-not-commit 清单

以下内容**不得**入库：

- `frontend/node_modules/`、`backend/target/`、`frontend/dist/`
- `*.log`
- `.cac/`（CodeAgent 本地状态）
- 测试临时文件（`debug*.tmp.mjs` 等调试残留）
- 含**内部镜像 URL** 的配置；npm registry 必须公共（如 `https://registry.npmjs.org/`）

对应规则见 `.gitignore`；Agent 在提交前应 `git status` 复核。

## 测试产物策略

- 测试用例（`frontend/tests/*.mjs`、`backend/tests/*`）**入库**，作为验收与回归证据。
- 测试执行报告/临时输出**不入库**（如生成，追加到 `.gitignore` 或放置于 `/tmp`）。
- 新增测试文件提交前执行 `node --check <file>` 验证语法。

## 验证原则（重要）

- 自动化验证的应该/禁止项见 [`docs/verification-principles.md`](docs/verification-principles.md)，**执行验证前必须先读**。
- 核心：验证必须可自动化、可断言、可重复；**禁止交互弹窗式自动化验证**（如 NSIS 安装器弹窗不自动关闭）、禁止静态断言替代真实编译、禁止测试与构建参数不一致、禁止把 blocked 项主观转为 passed。
- 涉及编译器/打包器（makensis、cargo、npm build）必须真实编译并断言产物；安装/卸载验证一律静默模式（NSIS `/S`）+ 产物/注册表断言。
- GUI 交互项（语言切换、路径选择、进程检测弹窗）明确标注「需人工验收」，不假装通过。

## 验证执行规范（重要）

执行测试套件时**禁止用 bash 循环串行重跑**（`for i in 1 2 3 ...; do node tests/xxx.mjs; done`）——不可观测、无超时控制、无 checkpoint、末轮卡住前序全部重做。必须遵守：

1. **单次有超时**：每个套件用 `timeout 120s`（行级暂存 60s、冲突图 180s、stash-tag 120s）包裹，超时即判失败。
2. **逐次输出结果**：`timeout N bash -c '... | tail -1'` 直接打印末行汇总，不在后台静默重定向。
3. **失败即停**：单次失败立即报告，不继续重跑其余轮次。
4. **run-verification.sh 为唯一全量入口**：回归验证直接 `bash run-verification.sh`，不自造循环。
5. **单实例后端**：测试前 `taskkill //F //IM heimdall.exe` 确保单实例（多实例竞争 2652 端口导致 flaky）。
6. **subagent 30 分钟无输出判卡死**：长时间无输出的 subagent 应终止并接手，不应无限等待。

## 工作流说明

- 项目使用 Comet Native 工作流（`.comet/config.yaml` 在 `.gitignore` 首段通过 unignore 规则刻意跟踪）。
- 变更产物存放于 `docs/comet/changes/`；Phase 1 验证结果见 `docs/comet/archive/2026-10-13-rebased-web-git-tool/verification.md`。
- 工作流事件可能自动沉淀个人记忆到 `.cac/`（不入库，Agent 不要提交该目录）。

## 本地代理注意事项（重要）

- 本机公司代理会拦截浏览器对 `127.0.0.1` 的回环访问。访问本地服务一律用 **`localhost`**（如 `http://localhost:2652`），**不要用 `127.0.0.1`**。
- 启动浏览器/测试时如必要可附加 `--no-proxy-server` 参数避免代理拦截。
