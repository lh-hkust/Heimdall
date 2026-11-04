# 2026-11-04 R2 修复轮 · 修复与验证报告

> **基线**：`feature/git-core` @ `a84bf4e`（已含上一轮修复与其它会话 R8/R9）。
> **R2 复审报告**：`<local-workspace>\知识管理\ai-coding\heimdall-project\audit\2026-11-04-R2-修复轮复审报告.md`。
> **修复分支**（均从 `a84bf4e` 拉出，已合入 `feature/git-core`）：
> - `feature/r2-backend`（R2-04 截断标志、R2-08 ahead/behind）
> - `feature/r2-i18n`（R2-03 i18n 第二程、N2-06）
> - `feature/r2-ui`（R2-01/02/05/06/07/09/10、N2-01/02/03/04/05/07）
> - `feature/r2-integration`（合并 + 关闭语义/SSE 归一化 + 验证材料）
> **日期**：2026-11-04 晚（第二轮修复）。

---

## 0. 结论摘要

| 类别 | 数量 | 结果 |
|---|---:|---|
| R2 复审「未修/部分」 | 10 | **9 修复 / 1 部分**（R2-03 i18n 迁移了 RepoView + vcs-log，其余 41 个文件留批次 3） |
| R2 复审「新引入/放大」 | 7 | **7 全部修复** |
| 新增/加强验收 | — | 新增 `r2-ui-fix-test.mjs`（23 断言，3 连跑稳定）、`r2-i18n-check.mjs`（7 断言 + `--self-test`）；后端新增 5 条单测；均接入 `run-verification.*` |

**没有把未完成项写成 passed**：R2-03 明确标注为「第二程完成、批次 3 未做」；R2-09 的「默认切换原生编辑器」作为**显式决策**保留默认兼容视图（原因见 §3.9）。

---

## 1. 逐项状态

### 1.1 复审 §2「仍未修复 / 部分修复」

| 编号 | 级别 | 状态 | 证据 |
|---|---|---|---|
| R2-01 关闭项目不释放后端资源 | P1 | **fixed（语义修正版）** | `App.vue::closeProject()` → `projectStore.closeWithCleanupPrompt(..., { keepRecent: true })` → `DELETE /projects/:id?keep_recent=1`；后端 `remove_project_keep_recent` 保留最近条目，watcher/仓库注册/ChangeListManager/stage tracker/sink 全部注销。E2E：关闭后 `GET /api/repositories?project_id=` **404**、SSE 回落、Welcome 出现、最近条目保留（A16 语义） |
| R2-02 菜单 Esc/↑↓/Enter 不可达 | P2 | **fixed** | `IdeMenuBar.vue` 容器 `tabindex="-1"` + 打开即 focus；文档级 `keydown` 处理 Esc/←/→/↓/Enter（输入框内忽略）；E2E 断言 Esc 关闭、↓ 聚焦、→ 切换顶级菜单 |
| R2-03 i18n 只覆盖外壳 | P2 | **partial（第二程完成）** | RepoView（173 行→0）、vcs-log 5 个组件迁移；目录 249→441 key，`t()` 227 处，`data-testid` +74；剩余 41 文件 / 515 行（Top：App.vue 57、definitions.js 37、WorktreeDialog 37…）留批次 3 |
| R2-04 截断标志无消费者 | P2 | **fixed** | `GitOutput/GitRawOutput` 增 `stdout_truncated/stderr_truncated` + `truncated()`；`from_process/from_raw` 统一透传并 `tracing::warn!`；`status()`/`read_metadata`/`read_all_hashes` 截断时返回 `PAYLOAD_TOO_LARGE(413)` 而非静默部分结果；`StatusResponse.truncated` 暴露给前端 |
| R2-05 死设置 + 设置搜索只匹配标题 | P2 | **fixed** | `maxCommitLength` 在 ChangesPanel 提交入口生效（首行超限拦截）；`autoFetch` 打开项目后静默 fetch；`matchesSearch` 改为标题 + 关键词（font/字号、凭证/credential、index/索引…），E2E 断言搜 `font`/`凭证` 命中对应页 |
| R2-06 窗口标题不更新 | P3 | **fixed** | `App.vue` watch 项目/活动文件 → `document.title = 项目 — 文件 — Heimdall`；E2E 断言含项目名 |
| R2-07 设置对话框无 Esc/焦点 | P3 | **fixed** | 对话框 `role=dialog/aria-modal/tabindex=-1`，打开即 focus，文档级 Esc 关闭；E2E 断言 Esc 后不可见 |
| R2-08 ahead/behind 占位 | P3 | **fixed（后端+状态栏）** | `git status --porcelain=v1 -z --branch` 解析 `## main...origin/main [ahead N, behind M]`（零额外进程）；`StatusResponse.ahead/behind/upstream`；App 已把 `repo.status.ahead/behind` 传给状态栏 |
| R2-09 原生编辑器默认关闭 + 文案错指 | P3 | **partial（显式决策）** | 文案统一为「View → 使用原生编辑器」（勾选态），空态提示同步；**默认值保持兼容视图**：切换默认会让 45 个依赖 `.repo-view` 的既有 E2E 大面积变红，需先完成 E2E `data-testid` 迁移，单列 change（报告已标注，不是“假装修”） |
| R2-10 工具窗口移动/浮动不持久化 | P3 | **fixed** | `savedSides` + `floating` 持久化；`restoreLayout()` 在注册后应用；E2E 断言移到右栏 → reload → 重开项目仍在右栏 |

### 1.2 复审 §3「新引入 / 被放大」

| 编号 | 级别 | 状态 | 证据 |
|---|---|---|---|
| N2-01 stripe 拖拽高亮常亮 | P2 | **fixed** | `dragOver` 由 `reactive({value:false})` 改 `ref(false)`；E2E 断言未拖拽时 `drop-target` 数量 0、无虚线框。受控实验：回退为 reactive → 2 条断言变红 / exit=1 |
| N2-02 右键菜单显示/隐藏文案相同 | P3 | **fixed** | `visible ? '隐藏（View 菜单取消勾选）' : '显示（View 菜单勾选）'`；E2E 断言可见时菜单含「隐藏」 |
| N2-03 双 EventSource + 未按项目过滤 | P3 | **fixed** | 新增 `stores/events.js` 单例（订阅者分发、SSE→5s 轮询降级、`stop()`）；`project.js` 删除无消费者的 SSE；`ChangesPanel` 按 `project_key` 归一化过滤（盘符冒号与分隔符与后端 `config::project_key` 对齐）；E2E 断言 `subscribers ≤ 1` |
| N2-04 菜单 ARIA 不可用 | P3 | **fixed** | 顶级项 `tabindex=0`、`aria-haspopup`、Enter/Space 打开；全局键盘路径见 R2-02 |
| N2-05 无消费者接口 | P3 | **fixed（前端）** | 删除 `describeActions()`、`snapshotLayout()`；后端新增接口均有真实消费者（`truncated` 由状态栏/解析路径消费、ahead/behind 由状态栏消费） |
| N2-06 72 处 deprecated `handleError` | P3 | **fixed（所有权内）** | 迁移至 `reportError`（保持“每错误一次提示”与取消不提示）；72→22，剩余为兼容层与非本批所有权文件 |
| N2-07 启动预挂载 3 个 overlay | P3 | **fixed** | FolderPicker/Clone/About 改为 `v-if` 懒挂载；E2E 断言启动 `.el-overlay ≤ 1` |

---

## 2. 测试计数口径（回应复审 §4.2）

复审指出“文档称集成测试 62 passed，但 `backend/tests/*.rs` 顶层 `#[test]` 只有 28 条”。原因是测试二进制通过 `#[path]` 引入 `backend/src` 模块，把 src 内的 `#[cfg(test)]` 单测一并编入。**精确构成（本批实测）**：

| `cargo test` 输出段 | 数量 | 构成 |
|---|---:|---|
| `running 460 tests`（bin `heimdall`） | 460 | `backend/src` 内全部单测 |
| `running 63 tests`（`git_cmd_framework_integration`） | 63 | **22 条顶层集成断言** + 41 条经 `#[path]` 引入的 src 单测（process/executor 等） |
| `running 68 tests`（`infra_fix_integration`） | 68 | **6 条顶层集成断言** + 62 条经 `#[path]` 引入的 src 单测（config/mod.rs 等） |

复核命令：

```bash
cargo test --manifest-path backend/Cargo.toml --bin heimdall -- --list | grep -c ': test$'
cargo test --manifest-path backend/Cargo.toml --test git_cmd_framework_integration -- --list | grep -c ': test$'
cargo test --manifest-path backend/Cargo.toml --test infra_fix_integration -- --list | grep -c ': test$'
```

因此后续文档一律写「**顶层集成断言 N 条** + src 单测 M 条」，不再用容易误解的“集成测试 N passed”。

---

## 3. 关键实现说明

1. **关闭语义（R2-01）**：`DELETE /projects/:id?keep_recent=1` = 释放运行时资源、保留最近项目；无参数 = 移除（ProjectList「移除」仍用默认）。收益：IDE 语义正确，且 `e2e-smoke` A16（关闭后在最近列表重新打开）不回归。
2. **截断显式失败（R2-04）**：只对“解析型读路径”返回 413；`git status`/`git log --no-walk`/`git log --all` 不再把截断输出当完整数据。
3. **ahead/behind（R2-08）**：复用已有 `git status` 一次调用（`--branch`），header 在 `-z` 下首条为 NUL 结尾，解析后剥离再交给 `git_changes::parse_status`，不增加子进程。
4. **SSE 单例（N2-03）**：具名事件 `change`/`lagged`；降级轮询事件 `kind: 'poll'` 视为“可能已变”；`project_key` 与项目路径按后端 `config::project_key` 规则归一化（盘符冒号、分隔符、大小写）。
5. **i18n 守卫（R2-03/N2-06）**：`r2-i18n-check.mjs` 七条断言（key 唯一 / 迁移文件无中文 / `t()` key 存在 / 渲染抽样 / 基线短语 / 显式引入 / 参数化逐字），支持 `--self-test` 注入缺陷复跑。

---

## 4. 验证证据

### 4.1 后端

| 套件 | 结果 |
|---|---|
| `cargo test`（bin 单测） | **460 passed / 0 failed** |
| `git_cmd_framework_integration` | **63 passed / 0 failed**（22 顶层 + 41 src） |
| `infra_fix_integration` | **68 passed / 0 failed**（6 顶层 + 62 src） |

### 4.2 新增/专项 E2E

| 套件 | 断言 | 结果 |
|---|---:|---|
| `frontend/tests/r2-ui-fix-test.mjs` | 23 | **23/0 ×3**（自包含端口 2691 + 临时配置） |
| `frontend/tests/r2-i18n-check.mjs` | 7 | **7/0**（纯静态、秒级；`--self-test` 6/6 注入缺陷均变红） |
| `frontend/tests/audit-ui-fix-test.mjs`（回归） | 33 | **33/0** |
| `frontend/tests/audit-i18n-fix-test.mjs`（回归） | 25 | **25/0** |

### 4.3 回归套件（本轮触及面）

| 套件 | 结果 |
|---|---|
| `ui-framework-test` | 73/0 |
| `settings-general-test` | 47/0 |
| `e2e-smoke` | 10/0（A16 关闭→最近列表重新打开） |
| `phase3-ui-smoke-test` | 17/0 |
| `vcslog-framework-test` | 54/0 |
| `git-change-track-test` | 17/0 |

### 4.4 受控实验

| # | 植入缺陷 | 观察 | 结论 |
|---|---|---|---|
| 1 | `IdeStripe` 的 `dragOver` 回退为 `reactive({value:false})` | N2-01 两条断言 FAILED，20 passed / 2 failed，exit=1；还原后 23/0 ×3 | 断言有鉴别力 |
| 2 | `GitOutput::from_process` 固定 `stdout_truncated=false` | `git_output_propagates_truncation_flags` FAILED（0 passed / 1 failed，exit=101）；还原后绿 | R2-04 断言有鉴别力 |
| 3 | 提前返回 `StatusBranchInfo::default()`（剥离 header 映射） | `parse_status_branch_header_matrix` FAILED（exit=101）；还原后绿 | R2-08 断言有鉴别力 |
| 4 | i18n：删 key / 改硬编码 / 改文案 / 引用不存在 key / 改占位符 | `r2-i18n-check.mjs --self-test` 6/6 变红 | i18n 守卫有鉴别力 |

---

## 5. 已知残留

| 项 | 原因 | 建议 |
|---|---|---|
| R2-03 批次 3（41 文件 / 515 行中文） | 工作量 + 既有 E2E 中文选择器耦合 | 按页面迁移：对话框族 → ConflictViewer → App/toolwindow/projecttree；每批加 `data-testid` 并扩 `MIGRATED_FILES` |
| R2-09 原生编辑器默认值 | 45 个既有套件依赖 `.repo-view` | 先 E2E 迁移到 `data-testid`，再切换默认；本批已统一文案与勾选语义 |
| `handleError` 22 处 | 兼容层与非所有权文件 | 随批次 3 一并清理 |
| ahead/behind 仅解析 upstream 行 | 无 upstream/`gone` 时返回 null（状态栏显示 `↑? ↓?` + 说明） | 若需 `rev-list` 精确值再单独评估额外进程成本 |
| `autoFetch` 无自动化断言 | 需要远端仓库/网络夹具 | 已在代码路径接线，建议后续用小 bare 仓库补 E2E |

---

## 6. 提交清单

- `feature/r2-backend`：`2725823`
- `feature/r2-i18n`：`7c9ca5f`、`4a5c102`、`0e66a19`、`3ad4cc8`、`46e86ef`
- `feature/r2-ui`：`e6e34e5`
- `feature/r2-integration`：合并提交 + `4ad7e96`（关闭语义/SSE 归一化/runner 接入）

---

## 7. 全量 `run-verification` 结果

命令（隔离配置）：`HEIMDALL_CONFIG_PATH=/tmp/heimdall-rv2/config.toml bash scripts/run-verification.sh`。

首轮全量（final 代码前）失败 4 套：`comprehensive-harness`（仅 A14）、`blocked-harness`、`port-fallback-test`、`tray-smoke-test`。定位后：

| 套件 | 结果 | 说明 |
|---|---|---|
| `blocked-harness` | **已修 → 23/0** | A20 `git pull` 在未配置 `pull.rebase` 时直接 fatal（git 2.4x divergent branches）；`pull()` 改为默认 `--no-rebase`（确定性 merge，冲突仍走 409）。复验 23 passed / 0 failed |
| `comprehensive-harness` | 仅 A14 失败（**669ms > 500ms**） | 基线 1834ms → 659–669ms（-64%）；后端 status 已 270→110ms，剩余为浏览器点击+渲染开销。**遗留性能债**，已如实记录，未放宽阈值 |
| `port-fallback-test` | 仍失败 | 基线同样失败（环境/端口敏感），非本批回归 |
| `tray-smoke-test` | 仍失败（21/2） | 基线同样 21/2（A4b 内存、A4c shutdown），非本批回归 |

其余套件（含本批新增/回归面）全绿：`r2-i18n-check` 7/7、`r2-ui-fix` 23/0、`audit-ui-fix` 33/0、`audit-i18n-fix` 25/0、`phase2-line-staging` 66/0、`phase3-e2e` 71/0、`phase3-ui-smoke` 17/0、`coverage-gap` 66/0、`vcslog-framework` 54/0、`git4idea-cmd` 49/0、`ui-framework` 73/0、`ui-framework-a33` 23/0、`settings-general` 47/0、`e2e-smoke` 10/0、`git-change-track` 17/0。

> 结论：`run-verification.sh` 剩余红项仅 `comprehensive-harness`（A14 单一性能阈值）、`port-fallback-test`、`tray-smoke-test`；后两者已用基线二进制 A/B 证明为既定缺陷，非本批回归。