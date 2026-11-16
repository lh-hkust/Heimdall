# AGENTS.md — 面向 AI Agent 的开发指引

本文件为 AI 编程 Agent 提供 Heimdall 项目的快速上下文。面向人的完整流程见 [`CONTRIBUTING.md`](CONTRIBUTING.md)，两者互相引用、不重复内容。

## 项目速览

- **中文优先项目**：文档与提交信息以中文为主；项目当前不做多语言 i18n（README 全中文，不强制提供英文摘要）。
- **技术栈**：Rust 后端（Axum + tokio `current_thread`）+ Vue 3 前端（Vite 构建），前端内嵌为单个可执行文件。
- **工作流**：Comet Native。`.comet/config.yaml` 为刻意入库跟踪的配置，勿删除、勿修改 `schema` 值。
- **当前版本**：`0.3.0`（SemVer；发布流程见 `RELEASING.md`）。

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
bash scripts/run-verification.sh    # 全量验证（Bash 版；审计 P1 #1：与 run-verification.ps1 对称位于 scripts/）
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

## 交付门禁（提交前必读，强制）

> 完整规范见 [`docs/engineering/delivery-gates.md`](docs/engineering/delivery-gates.md)。
> 背景：R4 发行实测暴露 4 个 P0（桌面模式 130s 自退、项目选择器懒挂载回归、CSRF 跨重启、
> 安装器覆盖失败），共同原因是"验证只覆盖测试模式与 happy path"。以下门禁把它们变成 **提交/CI 必红**。

### 提交前（Agent 必做）

```bash
node scripts/agent-preflight.mjs          # 快速门禁（<60s）
node scripts/agent-preflight.mjs --full   # 含 cargo build 告警棘轮 + clippy
# 等价包装：bash scripts/preflight.sh [--full] / scripts/preflight.ps1 [-Full]
```

**退出码非 0 不得提交。** 门禁项：版本一致性、rustfmt（仅变更 .rs）、ESLint(`--max-warnings 0`)、
i18n 静态守卫、品牌/许可头、bundle 预算、Rust 告警棘轮（`ci/quality-baseline.json`）、clippy 棘轮。

- **棘轮政策**：`ci/quality-baseline.json` 中的数字只允许下降。新增告警/违规必须清零；
  确需上调必须在 PR 说明理由与补偿（例如同步删除等量死代码）。
- **依赖**：前端需要 `npm ci`（ESLint 已纳入 devDependencies）；缺依赖时 preflight 会阻断。

### 发行形态行为测试（CI 阻断，本地可复跑）

| 套件 | 命令 | 能拦住的缺陷 |
|---|---|---|
| 桌面长稳 | `HEIMDALL_SOAK_SECONDS=200 node tests/desktop-soak-test.mjs`（frontend 目录） | 生命周期定时器误杀（130s 退出） |
| 选择器加载 | `node tests/picker-load-test.mjs` | 懒挂载 + `@open` 初始化回归 |
| CSRF 自愈 | `node tests/csrf-restart-test.mjs` | token 跨进程失效 |
| 安装器矩阵 | `HEIMDALL_INSTALLER_E2E=1 node tests/installer-matrix-test.mjs` | 覆盖安装残留/静默模态卡死 |
| API 契约 | `node tests/api-contract-test.mjs` | 未知 API 被 HTML 200 掩盖 / 写接口 CSRF 403 未被识别 |
| Diff 可读性 | `node tests/diff-quality-test.mjs` | 1 行改动显示成 100/100、行内高亮缺失、冲突整文件三栏 |
| 串联全链路 | `node tests/e2e-chain-test.mjs` | 界面“成功”但后端未变 / 请求被 CSRF 拦截 |

### 发行级 DoD（发版/内测前）

1. `preflight --full` 全绿；2. `run-verification` 全绿（含 3 连跑）；3. 桌面 soak ≥10 分钟；
4. 安装器四象限（干净/覆盖 × 交互/静默）全绿且静默无窗口；5. 升级保数据、卸载零残留；
6. 品牌/许可通过；7. `ci/release-checklist.json` 逐项有证据。

### 新增/修复的硬性要求

- 修复必须附"剥离修复后断言变红"的受控实验（`docs/verification-principles.md`）；
- 行为变更必须补测试，选择器用 `data-testid`，断言副作用而非"元素存在"；
- CI 对 `feature/**` 的 push 与 PR 均触发，禁止只依赖本地 `run-verification` 自证。

## 端口与二进制约定

- 测试端口固定 **`HEIMDALL_PORT=2652`**（`scripts/run-verification.sh` 与全部 E2E 套件统一使用）。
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

详见 [`CONTRIBUTING.md`](CONTRIBUTING.md)「激活本地钩子」段落。仓库内置 `githooks/pre-commit`（版本一致性 + 失效归档路径黑名单 + 内部路径泄漏黑名单）与 `githooks/commit-msg`（Conventional Commits 校验）；不执行 `git config core.hooksPath githooks` 则本地钩子不运行（仅 CI commitlint job 兜底远程校验）。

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
- **例外**：Comet 工作流归档目录 `docs/comet/archive/` 内的 `verification.md` 与 `docs/superpowers/reports/` 内的验证报告属工作流归档证据，可作为审计/合规证据入库。
- 新增测试文件提交前执行 `node --check <file>` 验证语法。

## 测试编写规范（重要）

- **编写 E2E/集成测试前必须先读** [`docs/testing-guidelines.md`](docs/testing-guidelines.md)——涵盖弹窗抑制（`windowsHide`/`CREATE_NO_WINDOW`）、浏览器管理（headless + try/finally + withBrowser）、代理绕过（`localhost` + `--no-proxy-server`）、git credential 弹窗规避（`file://` bare repo）、进程残留清理（按 PID 杀 + open/close 配对）。
- 核心：测试不得干扰前台任务——不得弹 CMD 窗口、不得打开可见浏览器页签、不得触发认证弹窗、不得残留进程。
- 新增 `spawnSync`/`spawn`/`Command::new` 调用时，必须 grep 全仓确认同类调用都设了 `windowsHide: true` / `CREATE_NO_WINDOW`（同类模式扩散排查）。

## 验证原则（重要）

- 自动化验证的应该/禁止项见 [`docs/verification-principles.md`](docs/verification-principles.md)，**执行验证前必须先读**。
- 核心：验证必须可自动化、可断言、可重复；**禁止交互弹窗式自动化验证**（如 NSIS 安装器弹窗不自动关闭）、禁止静态断言替代真实编译、禁止测试与构建参数不一致、禁止把 blocked 项主观转为 passed。
- 涉及编译器/打包器（makensis、cargo、npm build）必须真实编译并断言产物；安装/卸载验证一律静默模式（NSIS `/S`）+ 产物/注册表断言。
- GUI 交互项（语言切换、路径选择、进程检测弹窗）明确标注「需人工验收」，不假装通过。
- **同类模式扩散排查**：修复时必须抽象底层模式并全仓 grep 扩散排查，禁止只修被点名的行；规范见 [`docs/same-pattern-sweep.md`](docs/same-pattern-sweep.md)，**修复前必读**。
- **分支覆盖矩阵**：验收项须标注实际覆盖的分支（启用/禁用、成功/失败/边界），杜绝"名字覆盖、分支未覆盖"的虚假通过；模板见 [`docs/verification-matrix.md`](docs/verification-matrix.md)。
- **E2E 通过判据（三条缺一不可）**：见 [`docs/verification-principles.md`](docs/verification-principles.md)「E2E 通过判据」。
  1. **全绿且非零执行**：`passed > 0 && failed === 0`；`0 passed / 0 failed`（浏览器启动失败/导航崩溃）**判失败**。
  2. **3 连跑稳定**：同一命令连续 3 次结果完全一致；任一次波动即不通过，须定位 flaky 根因（时序竞态/后端中途退出/端口冲突），禁止以加超时或放宽断言掩盖。
  3. **断言有鉴别力**：至少一条断言在**植入缺陷后变红**。须真实回退代码（如剥离核心接线）跑同一套件，观察到 FAIL + 非零退出码后还原，并在验证报告记录「受控实验：<缺陷> → N 条断言变红 / exit=1」。
  - 背景：本项目连续多轮出现「机制层真修 + 断言层鉴别力不足」——VL-17 断言恒真（剥离接线后仍全绿）、acceptance reason 错配（10 项未实现标 passed）、归档早于代码（文档称已删但文件仍在）。三者的共性是**验证过程本身没有失败能力**。
  - 归档前另须核对：E2E 证据注明连跑次数与结果序列、acceptance 计数与 verification.md 表格逐行一致、「已删除」类声明须 `git ls-files` 实证。

## 验证执行规范（重要）

执行测试套件时**禁止用 bash 循环串行重跑**（`for i in 1 2 3 ...; do node tests/xxx.mjs; done`）——不可观测、无超时控制、无 checkpoint、末轮卡住前序全部重做。必须遵守：

1. **单次有超时**：每个套件用 `timeout 120s`（行级暂存 60s、冲突图 180s、stash-tag 120s）包裹，超时即判失败。
2. **逐次输出结果**：`timeout N bash -c '... | tail -1'` 直接打印末行汇总，不在后台静默重定向。
3. **失败即停**：单次失败立即报告，不继续重跑其余轮次。
4. **run-verification.sh 为唯一全量入口**：回归验证直接 `bash scripts/run-verification.sh`，不自造循环。
5. **单实例后端**：测试前 `taskkill //F //IM heimdall.exe` 确保单实例（多实例竞争 2652 端口导致 flaky）。
6. **subagent 30 分钟无输出判卡死**：长时间无输出的 subagent 应终止并接手，不应无限等待。
7. **稳定性验证是有上限的串行重跑**：常规回归单跑即可；**E2E 通过判据**要求 3 连跑（见[验证原则](#验证原则重要)），这是该判据的唯一例外。执行时逐次打印末行汇总（`timeout N node tests/x.mjs | tail -1`），不稳定即停并定位根因，不靠多跑碰运气。
8. **构建顺序**：前端 `npm run build` 必须在 `cargo build --release` **之前**（后端通过 rust-embed 内嵌 `frontend/dist`）。顺序颠倒会导致二进制内嵌**旧前端产物**，测试跑的是过期 asset，表现为「改了前端但 E2E 无变化」。
9. **测试构建必须用 `VITE_E2E=1`**：`frontend/src/main.js:16` 仅在 `DEV || VITE_E2E==='1'` 下暴露 `window.__pinia`，VL-17 等 store 鉴别力断言依赖 `__pinia`。测试构建命令：`cd frontend && VITE_E2E=1 npm run build && cd .. && touch backend/src/main.rs && cargo build --release`。**发行构建（`scripts/build-dist.*`）不设 VITE_E2E**——生产 dist 不应暴露内部引用。`run-verification.sh/ps1` 已加 dist `__pinia` 预检，缺则直接 exit 1。
10. **测试隔离 `HEIMDALL_CONFIG_PATH`**：测试后端必须设 `HEIMDALL_CONFIG_PATH` 指向临时目录（与 `~/.heimdall/` 隔离），避免多实例共享 `projects.json` 引发跨进程写竞态（V-1 修复后 `projects_path` 已随 `config_dir()` 走，但环境变量隔离仍是最佳实践）。

## 工作流说明

- 项目使用 Comet Native 工作流（`.comet/config.yaml` 在 `.gitignore` 首段通过 unignore 规则刻意跟踪）。
- 变更产物存放于 `docs/comet/changes/`；Phase 1 验证结果见 `docs/comet/archive/2026-10-13-rebased-web-git-tool/verification.md`。
- 工作流事件可能自动沉淀个人记忆到 `.cac/`（不入库，Agent 不要提交该目录）。

## 本地代理注意事项（重要）

- 本机公司代理会拦截浏览器对 `127.0.0.1` 的回环访问。访问本地服务一律用 **`localhost`**（如 `http://localhost:2652`），**不要用 `127.0.0.1`**。
- 启动浏览器/测试时如必要可附加 `--no-proxy-server` 参数避免代理拦截。

<comet-ambient-resume>
<!-- Managed by Comet. Edits inside this block may be replaced by comet init/update. -->
<!-- Contract: comet.resume_probe.v2 -->

## Comet Ambient Resume

In this repository, before starting work that may need code changes or investigation, pass the current user request to the read-only probe when a Comet workflow may already be active: `comet resume-probe . --stdin --json`.

- If the user explicitly invokes any Comet Skill through the host (for example, `@comet`, `/comet`, `@comet-native`, or `/comet-hotfix`), that explicit invocation takes precedence over this resume protocol; do not run the resume probe, and enter the invoked Skill directly.
- If the user explicitly invokes a non-Comet skill or slash command through the host, the task intent is already explicit in that invocation: do not run the resume probe, and execute the invoked skill directly.
- If you are already inside a Comet flow (including while waiting for the user to answer a question you asked in that flow), do not run the resume probe; treat replies such as option picks as continuation of the current change and proceed directly with the chosen option.
- Trust only the returned `workflow`, `skill`, and `entrySource`; project configuration or the no-config compatibility fallback alone selects them. Do not scan or switch to the other workflow.
- If the probe returns `auto_resume`, briefly state the selected active change and enter the permanent entry in `nextCommand`. Do not treat a state command as the resume entry or advance it blindly.
- If the probe returns `ask_user`, ask one short question and wait.
- If the current request did not explicitly invoke a Comet Skill and the probe returns `out_of_scope` or `none`, do not enter the Comet workflow.
- An `out_of_scope` or `none` result only means do not enter the Comet workflow for this new request; it never pauses or exits a Comet flow that is already in progress.
- If configuration or state is invalid and `nextCommand` is absent, stop and report the reason; do not guess another workflow.
- Never attach unrelated work merely because an active change exists. The Native entry inspects uncommitted work; the probe does not attribute it automatically.
</comet-ambient-resume>
