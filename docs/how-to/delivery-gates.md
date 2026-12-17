# Heimdall 交付门禁（Agent 必读）

> 本文件是 **Coding Agent 提交前的强制规范**。目标：把"用户实测才发现"的缺陷
> 提前到 **Agent 提交/CI 阶段** 变红。规则来自 R4 发行缺陷复盘（130s 退出、懒挂载
> 回归、CSRF 跨重启、安装器升级失败、110 条构建告警）。

## 0. 一条命令

```bash
node scripts/agent-preflight.mjs          # 快速（<60s，日常提交前）
node scripts/agent-preflight.mjs --full   # 完整（含 cargo build/clippy，约 1-3 分钟）
# 或
bash scripts/preflight.sh [--full]        # Git Bash / Linux / macOS
powershell -ExecutionPolicy Bypass -File scripts/preflight.ps1 [-Full]
```

**退出码 0 才能提交。** 失败项会打印阻断原因与下一步命令；不要"跳过/绕过"。

## 1. 门禁清单（阻断项）

| # | 门禁 | 命令 | 失败含义 | 修复 |
|---|---|---|---|---|
| 1 | 版本一致性 | 内置于 preflight | Cargo/package.json 版本漂移 | 同步两处 version |
| 2 | Rust 格式（变更文件） | `node scripts/check-rust-fmt.mjs` | 本次新增/修改的 .rs 未格式化 | `rustfmt --edition 2021 --config skip_children=true <file>`（不要全仓 cargo fmt，避免 50+ 历史文件噪声） |
| 3 | 前端 Lint | `eslint . --max-warnings 0` | 未使用变量/未定义标识符/组件问题 | `npm run lint:fix` + 手工修剩余 |
| 4 | i18n 守卫 | `node tests/r2-i18n-check.mjs` | 新增硬编码中文/死 key | 文案写入 `src/i18n/zh-CN.js` 并用 `t()` |
| 5 | 品牌/许可 | `node scripts/check-brand-headers.mjs` | 残留他司版权头/内部镜像 | 替换为 Heimdall/MIT 头；例外需登记 `ci/brand-exceptions.json`（理由+到期日） |
| 6 | bundle 预算 | `node scripts/check-bundle-budget.mjs` | chunk 体积超基线 | 拆包/动态 import；确需增长须 `--update` 并在提交说明原因 |
| 7 | Rust 告警棘轮 | `node scripts/check-rust-warnings.mjs`（`--full`） | 构建告警数超过 `ci/quality-baseline.json` | 删除死代码/未用导入；新增告警必须清零 |
| 8 | clippy 棘轮 | `node scripts/check-rust-warnings.mjs --clippy`（`--full`） | clippy 违规位置数超过基线 | 修 lint 或（仅当确有理由且经评审）`--update` 基线 |
| 9 | API 契约 | `node tests/api-contract-test.mjs` | 未知 API 被 HTML 200 掩盖 / CSRF 403 未被识别 | API 返回 JSON 404；CSRF 中间件拒绝即 403 JSON |
| 10 | 串联全链路 | `node tests/e2e-chain-test.mjs` | 点击成功但后端状态未变 / 请求被拦截 | 断言 git log/文件变化 + 4xx/HTML-on-API 哨兵 |
| 11 | 可用性度量 | `node tests/diff-quality-test.mjs` | 1 行改动渲染成 100/100、无行内高亮、冲突整文件三栏 | EOL 归一 + 指标阈值（见 `ux-metrics.md`） |

> 棘轮（ratchet）说明：`ci/quality-baseline.json` 记录**当前允许的最大值**，
> 只允许下降、不允许上升。`--update` 仅用于**减少**方向；若需提高，必须在 PR
> 描述里给出理由与补偿措施（例如同步删掉等量死代码）。

### 1.1 R5 机制门禁（M1–M12，2026-11-06 起）

| 机制 | 命令 | 失败含义 |
|---|---|---|
| M4 错误文案 | `node scripts/check-error-messages.mjs` | 用户可见错误缺动作词/含裸技术串 |
| M9 平台无关 | `node scripts/check-platform-guards.mjs` | 裸 `timeout` / 未守卫 Windows 命令 |
| M12 同类模式 | `node scripts/check-vue-patterns.mjs` | `v-if`+`@open`、未注释 `v-html`、路由清单过期 |
| M8 路由清单 | `node scripts/gen-api-route-manifest.mjs --check` | 新增/删除路由未同步 `ci/api-routes.json` |
| M1 UI Diff | `node frontend/tests/diff-quality-test.mjs` | DOM 行数/折叠/行内高亮/首屏与 API 不一致 |
| M4 E2E | `node frontend/tests/ux-error-copy-test.mjs` | 错误 toast 无动作词或暴露技术码 |
| M6 指标基线 | `node scripts/ux-metrics.mjs --check` | 品质指标越过 `ux-baseline.json` 阈值 |

状态与证据见 [`r5-mechanisms.md`](r5-mechanisms.md)；M10（GitHub Actions 实跑）因远端为
CI 暂 blocked，M11（交互式安装器）保留人工验收，均未标记 passed。

## 2. 行为测试门禁（发行形态，CI 阻断）

| 套件 | 覆盖 | 命令 | 能拦住的缺陷 |
|---|---|---|---|
| `tests/desktop-soak-test.mjs` | 桌面模式存活 >200s | `HEIMDALL_SOAK_SECONDS=200 node tests/desktop-soak-test.mjs` | 后端定时器/生命周期误杀（130s 退出） |
| `tests/picker-load-test.mjs` | 打开项目选择器真实加载盘符/目录 | `node tests/picker-load-test.mjs` | 懒挂载 + `@open` 初始化回归 |
| `tests/csrf-restart-test.mjs` | 后端重启后写请求自愈 | `node tests/csrf-restart-test.mjs` | CSRF token 跨进程失效 |
| `tests/installer-matrix-test.mjs` | 覆盖安装（运行中/静默）无残留、无模态 | `HEIMDALL_INSTALLER_E2E=1 node tests/installer-matrix-test.mjs` | 安装器自删/RMDir 失败、静默弹窗卡死 |

**规则**：
- 任何"修复 P2/P3 降噪"类改动（懒加载、去重、性能），必须同时检查它可能破坏的
  行为，并补/改对应断言；
- 断言必须有**鉴别力**：剥离修复后必须变红（在验证报告中记录受控实验）；
- 所有测试必须遵守 `docs/how-to/testing-guidelines.md`（headless、无弹窗、按 PID 清理、
  `HEIMDALL_CONFIG_PATH` 隔离、禁止占用 2652 共享端口之外的生产实例）。

## 3. 发行级 Definition of Done

发布（含发内测包）前必须全部满足：

1. `node scripts/agent-preflight.mjs --full` 全绿；
2. `bash scripts/run-verification.sh` 全绿（含 3 连跑稳定性）；
3. 桌面 soak ≥10 分钟（CI/专用机）；
4. 安装器四象限：干净/覆盖 × 交互/静默，静默**无任何模态窗口**；
5. 升级保数据（`~/.heimdall` 的 projects/settings 不丢）；卸载零残留；
6. 品牌/许可检查通过；CHANGELOG/版本三方一致；
7. 发布 checklist（`ci/release-checklist.json`）逐项有证据。

## 3.1 平台无关性（R5）

- 开发阶段门禁必须可在 **Windows / macOS / Linux** 执行；脚本不得依赖 GNU 专有命令。
- `scripts/run-verification.sh` 使用 `run_with_timeout` 兼容层（timeout → gtimeout → perl alarm）。
- CI（GitHub Actions）三平台矩阵：`windows-latest` / `macos-latest` / `ubuntu-latest`；
  desktop-soak 同样三平台。
- **平台限定**能力需显式守卫并标注：NSIS 安装器矩阵（Windows，`HEIMDALL_INSTALLER_E2E=1`）。

## 4. 分支与 CI 规则

- CI 对 **`feature/**` 的 push 与 PR 均触发**（不再只保护 main）；
- required checks：`quality`（preflight 全项）+ `desktop-soak` + 全量 `run-verification`；
- 安装器矩阵 job 在 windows runner 上以 `HEIMDALL_INSTALLER_E2E=1` 运行；
- 禁止 `--no-verify` 跳过本地钩子；本地钩子只是"提前发现"，CI 才是判定。

## 5. 缺陷模式速查（新增代码时自查）

详见 [`defect-patterns.md`](defect-patterns.md)。摘要：

| 模式 | 识别信号 | 必带测试 |
|---|---|---|
| 生命周期定时器包围过宽 | `timeout(..., serve_fut)` / 对"整个长期任务"加超时 | 长稳测试（> 超时值） |
| 懒加载 + 事件初始化 | `v-if` + `@open=init` / 挂载即 visible | 挂载后副作用断言（请求/行数） |
| 跨进程状态 | 每进程随机 token/端口/实例 | 重启后自愈测试 |
| 安装器原地卸载 | `_?=` + 自删/RMDir | 覆盖安装矩阵（含静默无窗口） |
| 断言无鉴别力 | 只断言元素存在/源码文本 | 剥离修复后必须变红 |

## 6. 变更流程（Agent）

1. 读本文件 + `AGENTS.md` 的"验证原则"；
2. 改代码前先想"哪条门禁会拦我"；
3. 提交前跑 `preflight`（必要时 `--full`）；
4. 行为变更补测试，并在提交信息写明"如何验证"；
5. 发布相关改动同步 `ci/release-checklist.json` 的证据链接。