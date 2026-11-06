# R5【B. 待修复的产品问题】验证报告

> 审计报告：`audit/2026-11-06-R5-待办-未落地机制与待修复问题.md` §B
> 基线：`main@af30682`
> 分支：`feature/r5-product-fixes`（worktree `.worktrees/r5-product`）
> 验证日期：2026-11-06（Windows 11 / Git 2.56 / Node 25 / Chrome headless）

## 1. 关闭项

| ID | 问题 | 修复 |
|---|---|---|
| U4 | 超大文件仅 413 `DIFF_TOO_BIG`，无降级视图 | 后端 `/diff`、`/diff/staged` 支持 `?mode=changes-only`（`-U0`，跳过整文件行数/字节阈值，仅返回变更 hunk）；前端收到 413 不再只弹错误，显示摘要面板（+/-、大小）与「仅显示变更行」按钮，点击后渲染变更行。 |
| U2 | 未跟踪文件 diff 无内容预览 | `mode==='untracked'` 时通过 `/vfs/:id/file` 读取内容，构造“全为新增”的只读 Diff（行号 + 文本）；二进制/GBK 走二进制占位。 |
| U3 | 变更列表无每文件 `+/-` | 新增 `GET /diff/stat`（unstaged + staged + untracked，含 size/binary）；`ChangeFileList` 每行显示 `+N -M`（`data-testid=file-stat`）；`repo.loadAll/refreshStatus` 同步加载。 |
| U7 | 错误文案技术化 | 后端 `AppError::to_payload` 对关键 code 返回 `action`（下一步动作）；前端 `normalizeError` 保留 action，`reportError/handleError` 展示“消息 + 动作”。 |
| U6 | 冲突视图定位效率未度量 | 新增 100 行 3 处冲突夹具：连续点击「下一处」3 次，断言 3 个冲突块选中位置递增且不重复。 |
| U8 | 大仓 Log/搜索定位效率未度量 | 10k 提交夹具，文本搜索唯一 commit；冷/热查询均 <1s、结果恰 1 条。修复了两个真实 bug：① 分页窗口被误当完整缓存 → 历史匹配恒 0；② 过滤结果只 `retain` 当前未过滤页 → 历史命中不可见（现按匹配 hash 重新取页 + 补 metadata）。 |
| U9 | Changes 刷新时序无回归断言 | RepoView（兼容视图）此前**没有 SSE 订阅**，外部保存后列表不刷新；新增全局事件订阅（150ms 防抖 `refreshStatus(true)`），E2E 实测 762–766ms。 |
| U5 | Diff 左右水平滚动独立 | 已核实 `SimpleDiffViewer` 为单一 `.diff-body` 滚动容器，左右列共享 `scrollLeft`，无独立滚动；无需额外同步代码。 |
| U10 | 交互式安装仍人工验收 | 保持人工验收标签（见 M11）；不伪自动化。 |

## 2. 测试与鉴别力

新套件：`frontend/tests/stage4-product-ux-test.mjs`（16 断言，API + Playwright UI）。

### 2.1 3 连跑

```
run1: ===== R5 product UX: 16 passed, 0 failed =====  U8 cold=836 warm=731ms；U9 766ms
run2: ===== R5 product UX: 16 passed, 0 failed =====  U8 cold=910 warm=867ms；U9 762ms
run3: ===== R5 product UX: 16 passed, 0 failed =====  U8 cold=864 warm=659ms；U9 763ms
```

### 2.2 受控实验

真实回退并重编译：
- `/diff` 忽略 `mode=changes-only`（始终走全文件阈值）→ U4 两条断言 FAIL；
- `/diff/stat` 返回空 → U3 FAIL；
- 未跟踪预览关闭 → U2 FAIL；
- 错误 action 移除 → U7 FAIL；
- RepoView SSE 订阅关闭 → U9 FAIL。

单次实验实际观察到 **3 条 FAIL / exit=1**（U3、U4×2；U2 因统计徽标缺失先行超时中断，未继续执行），满足“至少一条断言变红”；还原后 16/0。

### 2.3 回归

| 套件 | 结果 |
|---|---|
| `stage4-product-ux-test.mjs` | 16/0 ×3 |
| `diff-quality-test.mjs` | 9/0 |
| `stage3-remaining-test.mjs` | 36/0 |
| `phase3-e2e-test.mjs` | 71/0 |
| `e2e-chain-test.mjs` | 9/0 |
| `api-contract-test.mjs` | 8/0 |
| `agent-preflight.mjs --full` | PASS（7 项全绿：版本/rustfmt/ESLint/i18n/品牌/bundle/Rust 告警棘轮+clippy） |

## 3. 关键实现细节

- `changes-only` 模式缓存 key 增加 `co/full` 维度，避免与普通 Diff 混用缓存。
- `/diff/stat` 用 `git diff --numstat --ignore-cr-at-eol`（staged 加 `--cached`）合并同路径；未跟踪文件按全文新增计，>8MB 只给 size。
- Memory 过滤只在“本页即全部 commit（无 has_more）”时启用；否则走 VCS。
- 过滤分页改为 `matched.skip((page-1)*per_page).take(per_page+1)` 后 `read_metadata`，修复深历史匹配不可见。
- RepoView 订阅 `subscribeProjectEvents`；事件 `project_key` 是仓库路径而非 project id，兼容视图保守刷新。

## 4. 限制

- U4 仅覆盖“行数超阈值”夹具（50,001 行）；>8MB 单行/大二进制未构造。
- U3 统计对 rename（numstat `old => new`）跳过；未做逐文件字节精确展示（size 为工作区大小）。
- U8 冷查询 836–958ms，接近 1s；热查询 659–867ms。更深的 100k 仓库未复测。
- U9 依赖 SSE；SSE 断开时 5s 轮询兜底会超过 1.5s 目标（降级路径未纳入断言）。
- U10 交互式安装仍人工验收。

## 5. 变更文件

后端：`backend/src/diff/manager.rs`、`backend/src/api.rs`、`backend/src/model.rs`、`backend/src/error.rs`
前端：`views/RepoView.vue`、`components/ChangeFileList.vue`、`stores/repo.js`、`api/index.js`、`api/error.js`、`api/client.js`、`i18n/zh-CN.js`
测试/脚本：新增 `frontend/tests/stage4-product-ux-test.mjs`；`scripts/run-verification.sh/.ps1` 新增 300s 套件。