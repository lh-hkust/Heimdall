# R5 机制落地状态（A. 未落地的机制）

> 基线：`main@af30682`；本文件记录 R5 待办 §A 的落地方式、验证命令与证据。
> 配套：`docs/engineering/delivery-gates.md`（门禁）、`docs/engineering/ux-metrics.md`（指标基线）。

## 1. 状态总览

| ID | 机制 | 状态 | 落点 | 验证 |
|---|---|---|---|---|
| M1 | UI 层 Diff 可读性断言 | ✅ | `frontend/tests/diff-quality-test.mjs`（DOM 断言） | 13/0 × 3 |
| M2 | 新套件 3 连跑稳定性 | ✅ | 本文 §3 | 序列一致 |
| M3 | 品质指标进 release checklist | ✅ | `ci/release-checklist.json`（4 项） | `check-release-readiness.mjs` |
| M4 | 错误文案可理解性静态检查 | ✅ | `scripts/check-error-messages.mjs` + `ci/error-message-contract.json` + `ux-error-copy-test.mjs` | 5/0，受控实验变红 |
| M5 | 视觉巡检流水线（非阻断） | ✅ | `scripts/visual-audit.mjs` | 已运行生成 5 张截图（Diff/Changes/Log/设置/欢迎） |
| M6 | 品质指标看板/趋势 | ✅ | `scripts/ux-metrics.mjs` + `docs/engineering/ux-baseline.json` | `--check` / `--record` |
| M7 | API 哨兵 helper 复用 | ✅ | `frontend/tests/helpers.mjs::installApiSentinels` | `e2e-chain` 改为复用 |
| M8 | 契约测试扩展（CSRF 矩阵/路由清单） | ✅ | `scripts/gen-api-route-manifest.mjs` + `ci/api-routes.json` + `api-contract-test.mjs` | 14/0，受控实验变红 |
| M9 | 平台无关静态守卫 | ✅ | `scripts/check-platform-guards.mjs` + 异常清单 | 受控实验变红 |
| M10 | 新 CI job 实跑校准 | ⛔ blocked | 仓库远端为 CI，无 GitHub Actions runner | 见 §4 |
| M11 | 安装器交互式矩阵脚本化 | ⛔ deferred | 仅静默路径自动化；交互窗口无法稳定无头化 | 见 §4 |
| M12 | 同类模式自动检查 | ✅ | `scripts/check-vue-patterns.mjs` | 受控实验变红 |

## 2. 新增门禁（preflight 快速档）

```bash
node scripts/check-error-messages.mjs      # M4：错误码文案必须含动作词
node scripts/check-platform-guards.mjs     # M9：禁止裸 timeout / 未守卫 Windows 命令
node scripts/check-vue-patterns.mjs        # M12：v-if+@open / v-html / 路由清单
node scripts/gen-api-route-manifest.mjs --check  # M8：新增路由必须登记
```

均已在 `scripts/agent-preflight.mjs` 中接线；失败即阻断提交。

## 3. 3 连跑证据（2026-11-06，Windows）

逐次执行、逐次打印末行；三次结果完全一致：

| 套件 | 第 1 次 | 第 2 次 | 第 3 次 |
|---|---|---|---|
| `api-contract` | 14/0 | 14/0 | 14/0 |
| `diff-quality`（含 M1 DOM） | 13/0 | 13/0 | 13/0 |
| `e2e-chain`（M7 哨兵） | 9/0 | 9/0 | 9/0 |
| `ux-error-copy`（M4 E2E） | 5/0 | 5/0 | 5/0 |

## 4. blocked / deferred 说明（不假装通过）

- **M10**：`git remote -v` 仅 `origin=https://github.com/heimdall-project/heimdall GitHub
  Actions 触发通道。`.github/workflows/ci.yml` 的三平台矩阵已就绪，但"CI 实跑绿"必须在
  可触发 GitHub Actions 的环境补证；在此之前 release checklist 的 `full-verification`
  仍以本地/目标 CI 的日志为证据。
- **M11**：交互式 NSIS（默认安装、升级提示、取消）无稳定无头方案；当前保留
  `installer-matrix-test.mjs` 静默四象限 + 人工验收截图/录屏，未脚本化的交互项不标 passed。

## 5. 受控实验（剥离修复 → 变红）

| 门禁 | 注入缺陷 | 结果 |
|---|---|---|
| M1 | `SimpleDiffViewer` 折叠阈值改为 10000（不折叠） | 2 条断言变红（11/2）：总行数 101 > 42、`.collapsed-row` = 0 |
| M4 | `NETWORK_ERROR` 改回「无法连接到服务器」（无动作词） | `check-error-messages` FAIL（1 项），exit=1 |
| M8 | 从 `ci/api-routes.json` 删除 1 条路由 | `api-contract` FAIL：清单与源码不一致，exit=1 |
| M9 | 在 `.sh` 中追加裸 `timeout 5 true` | `check-platform-guards` FAIL，exit=1 |
| M12 | 给 `FileHistoryDialog` 加无注释 `v-html` | `check-vue-patterns` FAIL（2 项），exit=1 |

实验后均还原并复跑为绿（M1 13/0）。

## 6. 已知取舍

- M1 的 DOM 断言依赖虚拟滚动 `paddingBottom` 反推总行数（`ROW_HEIGHT=22`）；若未来行高变更，
  需同步测试常量（已在测试内注释）。
- M8 的 CSRF 矩阵对"无 token"只要求 **4xx 拒绝**：部分端点在 handler 前被 Axum 提取器
  以 400/422 拒绝（安全上等价于拒绝）；代表性写端点仍单独断言 403。
- M4 静态检查只覆盖 `errors.codes` 稳定码；参数化错误仍回退后端 message（后续 U7 统一
  `action` 字段）。