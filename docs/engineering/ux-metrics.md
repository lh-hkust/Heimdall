# 可用性质量度量（Usability Metrics）

> 目的：把"能用 → 好用"变成**可断言指标**，而不是等用户抱怨。
> 适用：Diff 视图、Merge 冲突处理、Log/搜索、大文件/大仓交互、错误提示。
> 配套门禁：`frontend/tests/diff-quality-test.mjs`（当前覆盖 Diff + 冲突）。

## 1. 为什么单点测试不够

R4 的教训：后端 `/diff` 单测通过、前端点击也发出请求，但用户仍然"看不到改了什么"。
单点测试验证的是**组件契约**，不是**信息质量**。因此需要三层验证：

| 层 | 验证什么 | 失败样例 |
|---|---|---|
| 契约层 | 接口 JSON / 状态码 / 字段 | 未知 API 返回 HTML 200 |
| 链路层 | 点击 → 请求 → 中间件 → 后端状态变化 | 请求被 CSRF 403，界面没反应 |
| 品质层 | 输出的**信息密度/可读性** | 1 行改动渲染成 100 删除 + 100 新增 |

## 2. 核心指标定义

### 2.1 Diff 视图

| 指标 | 定义 | 目标 | 采集方式 |
|---|---|---|---|
| `changeLineCount` | `-` 行 + `+` 行数量 | 等于语义变更行数（±0） | `/api/repos/:id/diff` 响应 |
| `noiseRatio` | `changeLineCount / semanticChangeLines` | ≤ 1.1；EOL-only = 0 | 构造夹具：改 1 行 / 只改行尾 |
| `contextRows` | 对齐后可视行数 | 单行修改 ≤ 42（-U20 上下文 + 折叠） | `max(left_lines, right_lines)` |
| `inlineHighlightCoverage` | 含 `inner_fragments` 的变更行比例 | 100%（by_word/by_char） | 响应字段 |
| `foldableRuns` | 可折叠的连续未变更块 | ≥ 1（大文件） | 折叠算法/UI `.collapsed-row` |
| `timeToLocate`（人工） | 从打开 diff 到指出改动字符的时间 | < 5s | 人工/眼动（不作为 CI） |

### 2.2 Merge 冲突

| 指标 | 定义 | 目标 |
|---|---|---|
| `conflictBlockRatio` | conflict 块数 / 变更块数 | 仅真实冲突区域 |
| `conflictLines` | 冲突块内行数总和 | 远小于文件行数（≤10/处） |
| `contextBlockCount` | 三方一致的上下文块 | ≥ 2（冲突前后可见） |
| `threeWayAlignment` | base/ours/theirs 是否按公共行对齐 | 必须 true |

### 2.3 通用"好用"指标（可复用）

- 操作完成时间（E2E 内测量 `performance.now()` 差值）；
- 无效点击率（点击后 3s 内无任何状态变化的次数）；
- 错误可理解性（错误文案是否包含"下一步动作"，可静态检查关键端点文案）；
- 状态可见性（长任务是否有进度/禁用态，防重复提交）。

## 3. 如何自动采集（不依赖人眼）

### 3.1 数据层（首选，稳定）

直接断言后端响应字段与语义夹具（本仓库 `diff-quality-test.mjs` 的做法）：
- 构造「100 行改 1 行」「仅改行尾」「CRLF 仓库」「100 行 1 处冲突」四类夹具；
- 断言行数/块数/行内片段。**这比截图稳定，跨平台无字体差异。**

### 3.2 DOM/几何层（次选）

- 渲染行数：`.diff-row`、`.collapsed-row`；
- 高亮覆盖率：`.word-frag.minus/plus` 数量 / 变更行数；
- 布局健康：行高一致性、横向滚动条是否出现（`scrollWidth > clientWidth`）、
  文本截断（`scrollHeight > clientHeight`）；
- 视觉层级：列宽比例、变更块是否在首屏（`getBoundingClientRect().top < viewport`）。

### 3.3 视觉层（人工/探索，先不进 CI）

- Playwright 截图 + 像素 diff：跨平台字体渲染差异大，易 flaky，**不建议作为阻断门禁**；
- 浏览器 + 视觉理解模型（如 modlens）：适合"探索阶段找问题"和**用户报告复现**，
  把模型输出转成新的**可断言指标**再进 CI（例如"改动高亮是否可见"→ 统计 `.word-frag` 数量）。
- 原则：**视觉工具只用于发现问题（triage），不用于判定回归**；判定必须落到数据/DOM 断言。

## 4. 当前基线（2026-11-06 实测）

| 项目 | 结果 | 说明 |
|---|---|---|
| 100 行改 1 行（LF） | 2 变更行 / 41 可视行 / 行内片段 ✓ | `diff-quality-test.mjs` A |
| 仅行尾 CRLF→LF | 0 变更行 | B（修复后；修复前为 100/100） |
| CRLF 文件改 1 行 | 2 变更行 | C |
| 100 行 1 处冲突 | 1 个 conflict 块，冲突行 ≤10 | D |
| 未知 `/api` 路由 | 404 + JSON（修复后） | `api-contract-test.mjs` |
| UI 提交链路 | POST /commit 携带 CSRF，git log 变化 | `e2e-chain-test.mjs` |

## 5. 如何扩展（新视图接入清单）

1. 定义 2–3 个**信息质量**指标（不是性能指标）；
2. 写一个"语义夹具"（最小可复现输入）+ 期望值；
3. 优先断言 API 响应；必要时加 DOM 断言；截图仅作证据附件；
4. 纳入 `run-verification`，并在 `docs/engineering/defect-patterns.md` 登记模式；
5. 若指标初始不达标：修复产品 → 门禁转绿；不允许"先 XFAIL 再忘记"。

## 6. 视觉工具适用性结论

| 场景 | 推荐 | 理由 |
|---|---|---|
| 回归门禁 | 数据/DOM 断言 | 稳定、跨平台、可定位 |
| 探索找问题 | 截图 + 视觉模型 | 快速发现"看起来不对" |
| 用户 Bug 复现 | 截图 + 视觉模型 + DOM | 模型给线索，DOM 给证据 |
| 像素级回归 | 不推荐（当前阶段） | 字体/DPI/主题差异导致 flaky，维护成本高 |

## 7. 基线化与趋势（R5 M6）

- 基线文件：`docs/engineering/ux-baseline.json`（入库，阈值只允许改善）。
- 测试产物：`frontend/tests/diff-quality-test.mjs` 写 `frontend/test-results/ux-metrics.json`；
  `scripts/ux-metrics.mjs --record` 追加 `frontend/test-results/ux-trend.jsonl`（不入库）。
- 校验：`node scripts/ux-metrics.mjs --check`（发版 checklist `ux-metrics-baseline`）；
  人工调整基线：`node scripts/ux-metrics.mjs --update <metrics.json>` 并评审 diff。

### 7.1 当前阈值（2026-11-06）

| 指标 | 阈值 | 含义 |
|---|---|---|
| `diff.plainChangedLines` | ≤ 2 | 100 行改 1 行只出 1 del + 1 add |
| `diff.plainContextRows` | ≤ 42 | 单行修改上下文行数上限 |
| `diff.uiTotalRows` | ≤ 42 | UI 渲染总行数（虚拟滚动反推） |
| `diff.collapsedRows` | ≥ 1 | 长段未变更必须折叠 |
| `diff.wordFragments` | ≥ 2 | 行内高亮片段存在 |

### 7.2 3 连跑（M2）

`api-contract` 14/0、`diff-quality` 13/0、`e2e-chain` 9/0、`ux-error-copy` 5/0，
连续 3 次结果一致（详见 `r5-mechanisms.md` §3）。
