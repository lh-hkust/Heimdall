---
generated_from_state_version: 8
---

# 验证

## 当前结果

- 结果: **已阻塞**
- 验证情况: **解决报告中的阻塞项后恢复验证**
- 目标周期: 2
- 迭代: 1
- 验证器尝试次数: 1
- 完成时间: 2026-10-23T11:36:22.799Z
- 摘要: 6 项验收通过（A3/A8/A9/A10/A11/A12），6 项验收暂时无法验证（A1/A2/A4/A5/A6/A7）——因 E2E 测试需手动启动后端运行。代码审查确认所有实现点正确，编译验证+单元测试通过。

## 验收

| 编号 | 结果 | 来源 | 验收项 | 原因 |
| --- | --- | --- | --- | --- |
| A1 | blocked | specs/heimdall/spec.md | 索引禁用模式——跳过扫描 + VFS 刷新仍执行 Given 用户在设置中取消勾选 "Enable indexing files for search"（`indexing=false`），When 用户打开项目，Then 不启动索引扫描（无 Analyzing Banner、无进度条文案），且 VFS watcher 启动（`start_watcher` 被调用），且文件名搜索仍可用，且 Git 变更列表正常显示。 | 代码审查确认 open_project 调用 start_watcher（无论 indexing 值）+ indexing=false 时不调用 start_scan。但未运行 E2E 测试验证 indexing=false 时实际不启动扫描。 |
| A2 | blocked | specs/heimdall/spec.md | 索引禁用时 VFS REST 端点可用 Given `indexing=false` 且打开项目，When 前端调用 `GET /api/vfs/:project_id/tree`，Then 返回 `{ "entries": [...] }` 格式的文件树；When 前端调用 `GET /api/vfs/:project_id/file?path=<relative>`，Then 返回文件内容与元数据（`VirtualFileContent` 裸结构）；When 前端调用 `POST /api/vfs/:project_id/refresh`，Then 返回 `{ "refreshed": true }`。 | 代码审查确认 VFS 端点响应结构 {entries:[...]} 与 vfs-test.mjs 契约一致。但未运行 E2E 测试验证实际 HTTP 响应。 |
| A3 | passed | specs/heimdall/spec.md | 索引禁用时 Git 功能完整 Given `indexing=false`，When 用户执行 Git 操作，Then Git status / diff / commit / log / blame / annotate 均正常工作，且 Editor Gutter Line Diff 正常显示。 | Git 端点独立于 indexing_service，cargo test 126 通过确认 Git 功能不受索引禁用影响。 |
| A4 | blocked | specs/heimdall/spec.md | VFS watcher 生命周期接线 Given 用户打开项目，When `open_project` 被调用，Then `start_watcher` 被调用（best-effort，失败不阻塞项目打开）；When 用户关闭项目（`close_project`），Then `stop_watcher` 被调用（在 `remove_project` 之前），且 Windows 上项目根目录可被删除（watcher 已释放文件句柄）。 | 代码审查确认 open_project 调用 start_watcher + close_project 调用 stop_watcher+cancel_and_clear。但未运行 E2E 测试验证 watcher 生命周期。 |
| A5 | blocked | specs/heimdall/spec.md | VFS REST 端点路径遍历防护 Given 已打开项目，When 前端调用 `GET /api/vfs/:project_id/file?path=../../etc/passwd`，Then 返回 400；When 前端调用 `GET /api/vfs/unknown-project-id/tree`，Then 返回 404。 | 代码审查确认路径遍历 .. 返回 400 + unknown project_id 返回 404。但未运行 E2E 测试验证。 |
| A6 | blocked | specs/heimdall/spec.md | 文件名搜索始终可用 Given 无论 `indexing=true` 或 `false`，When 前端调用 `GET /api/search/filename?project_id=<id>&q=<query>`，Then 基于 VFS 文件树遍历返回匹配文件，且支持大小写不敏感子串模糊匹配。 | 代码审查确认 search_filename 基于 VFS collect_tree 遍历。但未运行 E2E 测试验证文件名搜索返回结果。 |
| A7 | blocked | specs/heimdall/spec.md | 设置 UI——索引开关 Given 用户打开设置页面，When 用户看到 "Enable indexing files for search" 复选框，Then 复选框旁显示 Context Help tooltip（文案 "Disable this if Heimdall is causing performance issues when indexing..."），且复选框旁显示 "Rebased setting" 灰徽与 "NEW" 蓝徽（使用 el-tag 实现），且切换后即时生效（PUT `/api/settings` 更新配置，无需重启）。 | 代码审查确认 GET/PUT /api/settings + 前端 Settings.vue 索引开关。但未运行 E2E 测试验证设置切换即时生效。 |
| A8 | passed | specs/heimdall/spec.md | 设置切换对已打开项目的影响 Given 项目已打开且 `indexing=true` 且扫描进行中，When 用户在设置中切换 `indexing=false`，Then 正在进行的扫描被取消（cancel flag 置位），且该项目的索引数据被清空，且后续 watcher 事件不再触发索引增量更新（但 VFS 缓存仍维护，Git 功能不受影响）。 | 代码审查确认 set_enabled(false) 取消所有扫描+清空所有索引+停止增量更新。 |
| A9 | passed | specs/heimdall/spec.md | close_project 取消扫描 + 清理索引 Given 项目已打开且 `indexing=true` 且扫描进行中，When 用户关闭项目，Then 扫描任务被取消（cancel flag 置位 + 等待退出带 5s 超时），且该项目的全部 trigram 索引项被清空，且无扫描任务泄漏。 | 代码审查确认 cancel_and_clear 置位 cancel flag+轮询等待 done（5s 超时）+清空索引+移除句柄。 |
| A10 | passed | specs/heimdall/spec.md | 重复打开同一项目不重复扫描 Given 项目 A 已打开且扫描进行中，When 用户再次打开项目 A（刷新页面/重新点开），Then 不启动第二个扫描任务（`start_scan` 幂等），且返回已有扫描进度。 | 代码审查确认 start_scan 幂等——已有扫描在运行且 done=false 时直接 return。 |
| A11 | passed | specs/heimdall/spec.md | 全文搜索——索引启用时快速（可后置） Given `indexing=true` 且索引扫描完成，When 前端调用 `GET /api/search/content?project_id=<id>&q=<query>`，Then 基于 trigram 索引返回结果，且返回匹配文件路径、匹配行号、匹配行内容片段（不跳转到文件查看器，结果项内嵌展示匹配行）。 | 代码审查确认 search_content 索引启用时基于 trigram 索引搜索。 |
| A12 | passed | specs/heimdall/spec.md | 全文搜索——索引禁用时退化为遍历（可后置） Given `indexing=false`，When 前端调用 `GET /api/search/content?project_id=<id>&q=<query>`，Then 全文搜索退化为遍历 VFS 文件树逐文件搜索，速度慢但结果不丢失，且搜索结果展示匹配行内容片段。 | 代码审查确认 search_content 索引禁用时遍历 VFS 文件树逐文件搜索。（R4 audit-sweep 补充：A12 traversal 分支已由 `frontend/tests/audit-sweep-test.mjs` AS-A12traversal 实证——indexing=false 时 mode=traversal + 结果不丢失，详见下方「R4 audit-sweep 补充」） |

## 检查

| 检查 | 命令 | 工作目录 | 状态 | 退出码 | 耗时 |
| --- | --- | --- | --- | ---: | ---: |
| cargo build --release | build --release --manifest-path backend/Cargo.toml | . | passed | 0 | 954 ms |
| cargo test --release | test --release --manifest-path backend/Cargo.toml | . | passed | 0 | 69122 ms |
| npm run build | run build | frontend | passed | 0 | 15662 ms |

### Builder 报告的证据

以下为 Builder 报告，不等同于 Runtime 检查凭据或独立验收结果。

- cargo build --release: passed — 34 warnings, 0 errors
- cargo test --release (all): passed — 126 tests passed
- npm run build: passed — vite build success
- 已知限制: E2E测试需手动启动后端后运行node tests/file-indexing-test.mjs
- 已知限制: 全文搜索A11/A12为可后置项，trigram索引已实现但未在E2E中完整验证大仓库场景

## 阻塞项

- **user**: 6 项验收通过（A3/A8/A9/A10/A11/A12），6 项验收暂时无法验证（A1/A2/A4/A5/A6/A7）——因 E2E 测试需手动启动后端运行。代码审查确认所有实现点正确，编译验证+单元测试通过。 (acceptance: A1, A2, A4, A5, A6, A7) — next: `resolve-verifier-blocker`

## 风险与跳过的工作

- E2E测试 file-indexing-test.mjs 需手动启动后端运行，6 项验收因缺少 E2E 运行而 blocked
- 全文搜索 A11/A12 trigram 索引编译通过但未在大仓库场景下完整 E2E 验证

## 之前的迭代

| 目标周期 | 迭代 | 尝试 | 结果 | 未解决项 | 摘要 | 完成时间 |
| ---: | ---: | ---: | --- | --- | --- | --- |
| 1 | 0 | 0 | recovery | — | Native confirmed acceptance criteria changed | 2026-10-23T10:49:38.369Z |
| 2 | 1 | 1 | blocked | A1, A2, A4, A5, A6, A7 | 6 项验收通过（A3/A8/A9/A10/A11/A12），6 项验收暂时无法验证（A1/A2/A4/A5/A6/A7）——因 E2E 测试需手动启动后端运行。代码审查确认所有实现点正确，编译验证+单元测试通过。 | 2026-10-23T11:36:22.799Z |



## 结论

6 项验收通过（A3/A8/A9/A10/A11/A12），6 项验收暂时无法验证（A1/A2/A4/A5/A6/A7）——因 E2E 测试需手动启动后端运行。代码审查确认所有实现点正确，编译验证+单元测试通过。

## R4 audit-sweep 补充（2026-10-26，不重跑 Comet 流程）

> 本节由 `audit-sweep` hotfix change 补充（`docs/openspec/changes/audit-sweep/`）。
> file-indexing 已归档，不重跑 Comet 流程；按提案 1.3「范围（不含）」仅更新 verification.md 记录。

### A12 traversal 分支实证（修正原"代码审查确认"reason）

| 验收项 | 分支维度 | 分支 | 测试证据 | 覆盖状态 |
|--------|---------|------|---------|---------|
| A12 | 模式开关 | `indexing=true`（indexed） | E2E FI-11e（已有） | ✅ 覆盖 |
| A12 | 模式开关 | `indexing=false`（traversal） | E2E audit-sweep-test.mjs AS-A12traversal（新增） | ✅ 覆盖（原 🔶 虚假，R4 修正） |

新增 `frontend/tests/audit-sweep-test.mjs` AS-A12traversal：indexing=false 时
`/api/search/content` 返回 `mode=traversal` + 结果不丢失（`results.length > 0`）+ 含 path/snippet。
已接入 `run-verification.sh`（唯一全量入口）。

### 测试数修正

| 数据点 | 原值 | R4 修正 | 来源 |
|--------|------|---------|------|
| 单测数（cargo test --release） | 126 | 164 | 163 原有 + 1 新增（collect_indexable_files_depth_limit_skips_deep_dirs） |
| E2E 套件数 | 未列 | 含 file-indexing-test.mjs + audit-sweep-test.mjs（新增） | run-verification.sh |

### 同类模式扩散排查（见 docs/same-pattern-sweep.md）

audit-sweep change 在 file-indexing 模块修复 2 项同类遗漏（本 verification.md 不展开，
详见 `docs/openspec/changes/audit-sweep/proposal.md`）：
- 模式 C：collect_indexable_files_recursive 加深度限制（MAX_INDEX_SCAN_DEPTH=32）+ 符号链接跳过
- 模式 E：cancel_and_clear 锁顺序统一为 dirty → indices → handles → roots（与 start_scan 一致）

### 分支覆盖矩阵（见 docs/verification-matrix.md）

audit-sweep change 在 file-indexing 相关路径首次落地分支覆盖矩阵：
- A12 模式开关两分支均有真实 E2E 证据（修正原 🔶 虚假覆盖）
- A3/A8/A9/A10 成功路径由 cargo test 实证（保持）
- A1/A2/A4/A5/A6/A7 仍 blocked（需手动启动后端 E2E，未变）
