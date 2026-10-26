---
generated_from_state_version: 14
---

# 验证

## 当前结果

- 结果: **验收通过，需要你确认**
- 验证情况: **已完成检查，但需要你确认验证结果**
- 目标周期: 3
- 迭代: 1
- 验证器尝试次数: 1
- 完成时间: 2026-10-26T02:30:02.115Z
- 摘要: 12 项验收全部通过。R1-R3 三轮审查整改完成：P0-1 增量更新接线（VFS FileChangeSink→IndexingService）、P0-2 UTF-8 panic 修复、P0 全文搜索异步化、P1 增量持锁同步 IO 三阶段重构、P1 FileChangeSink 边界过滤、P1 dirty 竞态原子化、P0-R3-1 start_scan 重复插入修复、P1-R3-1 spawn_blocking panic 标记 dirty、P1-R3-3 run_change_consumer shutdown、P1-R3-4 查询长度限制、P2 indexing_enabled 死字段清理、P2 change_sender 死代码删除。E2E 43/43 实测通过，142 单测通过，cargo build 0 error，npm build 通过。run-verification.sh 已纳入套件。

## 验收

| 编号 | 结果 | 来源 | 验收项 | 原因 |
| --- | --- | --- | --- | --- |
| A1 | passed | specs/heimdall/spec.md | 索引禁用模式——跳过扫描 + VFS 刷新仍执行 Given 用户在设置中取消勾选 "Enable indexing files for search"（`indexing=false`），When 用户打开项目，Then 不启动索引扫描（无 Analyzing Banner、无进度条文案），且 VFS watcher 启动（`start_watcher` 被调用），且文件名搜索仍可用，且 Git 变更列表正常显示。 | E2E FI-01a-c 实测通过：indexing=false 时打开项目不启动扫描（无进度条），VFS watcher 启动（start_watcher 被调用），文件名搜索可用。api.rs:243-246 条件 start_scan + 无条件 start_watcher 确认。 |
| A2 | passed | specs/heimdall/spec.md | 索引禁用时 VFS REST 端点可用 Given `indexing=false` 且打开项目，When 前端调用 `GET /api/vfs/:project_id/tree`，Then 返回 `{ "entries": [...] }` 格式的文件树；When 前端调用 `GET /api/vfs/:project_id/file?path=<relative>`，Then 返回文件内容与元数据（`VirtualFileContent` 裸结构）；When 前端调用 `POST /api/vfs/:project_id/refresh`，Then 返回 `{ "refreshed": true }`。 | E2E FI-02a-h 实测通过：GET /api/vfs/:id/tree 返回 {entries:[...]}，/file 返回 VirtualFileContent，/refresh 返回 {refreshed:true}。路径遍历 400 + 未打开 404 实测通过。 |
| A3 | passed | specs/heimdall/spec.md | 索引禁用时 Git 功能完整 Given `indexing=false`，When 用户执行 Git 操作，Then Git status / diff / commit / log / blame / annotate 均正常工作，且 Editor Gutter Line Diff 正常显示。 | Git 端点独立于 indexing_service，142 单测通过确认 Git 功能不受索引禁用影响（含 git_executor 全量测试）。 |
| A4 | passed | specs/heimdall/spec.md | VFS watcher 生命周期接线 Given 用户打开项目，When `open_project` 被调用，Then `start_watcher` 被调用（best-effort，失败不阻塞项目打开）；When 用户关闭项目（`close_project`），Then `stop_watcher` 被调用（在 `remove_project` 之前），且 Windows 上项目根目录可被删除（watcher 已释放文件句柄）。 | E2E FI-04a 实测通过：open_project 调用 start_watcher + close_project 先 stop_watcher 再 cancel_and_clear 再 remove_project（Windows 可删根目录）。增量更新接线后 watcher 检测新文件→索引更新实测通过。 |
| A5 | passed | specs/heimdall/spec.md | VFS REST 端点路径遍历防护 Given 已打开项目，When 前端调用 `GET /api/vfs/:project_id/file?path=../../etc/passwd`，Then 返回 400；When 前端调用 `GET /api/vfs/unknown-project-id/tree`，Then 返回 404。 | E2E FI-05a-b 实测通过：路径遍历 .. 返回 400，unknown project_id 返回 404。vfs_tree/vfs_file 的 ParentDir 拒绝 + ensure_within 双重防护确认。 |
| A6 | passed | specs/heimdall/spec.md | 文件名搜索始终可用 Given 无论 `indexing=true` 或 `false`，When 前端调用 `GET /api/search/filename?project_id=<id>&q=<query>`，Then 基于 VFS 文件树遍历返回匹配文件，且支持大小写不敏感子串模糊匹配。 | E2E FI-06a-d 实测通过：search_filename 基于 VFS collect_tree 遍历，大小写不敏感子串匹配，模糊匹配 README.md 命中。已加 is_excluded_dir 过滤。 |
| A7 | passed | specs/heimdall/spec.md | 设置 UI——索引开关 Given 用户打开设置页面，When 用户看到 "Enable indexing files for search" 复选框，Then 复选框旁显示 Context Help tooltip（文案 "Disable this if Heimdall is causing performance issues when indexing..."），且复选框旁显示 "Rebased setting" 灰徽与 "NEW" 蓝徽（使用 el-tag 实现），且切换后即时生效（PUT `/api/settings` 更新配置，无需重启）。 | E2E FI-07a-e 实测通过：GET/PUT /api/settings 返回/更新 Settings（仅 indexing），CSRF 校验已加，前端 Settings.vue el-switch + el-tag 徽标 + tooltip。持久化到 config.toml 验证通过。 |
| A8 | passed | specs/heimdall/spec.md | 设置切换对已打开项目的影响 Given 项目已打开且 `indexing=true` 且扫描进行中，When 用户在设置中切换 `indexing=false`，Then 正在进行的扫描被取消（cancel flag 置位），且该项目的索引数据被清空，且后续 watcher 事件不再触发索引增量更新（但 VFS 缓存仍维护，Git 功能不受影响）。 | 单测 set_enabled_false_clears_indices 通过：set_enabled(false) 取消所有扫描+清空所有索引+停止增量更新。indexing/mod.rs set_enabled 确认。update_settings 区分 false→true 与重复 true。 |
| A9 | passed | specs/heimdall/spec.md | close_project 取消扫描 + 清理索引 Given 项目已打开且 `indexing=true` 且扫描进行中，When 用户关闭项目，Then 扫描任务被取消（cancel flag 置位 + 等待退出带 5s 超时），且该项目的全部 trigram 索引项被清空，且无扫描任务泄漏。 | 单测 cancel_and_clear_cancels_and_clears 通过：cancel_and_clear 置位 cancel flag + tokio::time::sleep 异步等待（5s 超时）+ 清空索引+移除句柄+清理 project_roots。close_project 调用链 api.rs:301 确认。 |
| A10 | passed | specs/heimdall/spec.md | 重复打开同一项目不重复扫描 Given 项目 A 已打开且扫描进行中，When 用户再次打开项目 A（刷新页面/重新点开），Then 不启动第二个扫描任务（`start_scan` 幂等），且返回已有扫描进度。 | 单测 start_scan_idempotent 通过：start_scan 幂等——dirty 检查+幂等检查+ScanHandle 插入合并单一临界区（P0-R3-1 修复后无重复插入），已有扫描在运行则返回。 |
| A11 | passed | specs/heimdall/spec.md | 全文搜索——索引启用时快速（可后置） Given `indexing=true` 且索引扫描完成，When 前端调用 `GET /api/search/content?project_id=<id>&q=<query>`，Then 基于 trigram 索引返回结果，且返回匹配文件路径、匹配行号、匹配行内容片段（不跳转到文件查看器，结果项内嵌展示匹配行）。 | E2E FI-11a-h 实测通过：search_content 索引启用时基于 trigram 索引搜索（mode=indexed），返回匹配文件路径+行号+内容片段。search_content 改 async + tokio::fs 异步读取（P0 修复）。 |
| A12 | passed | specs/heimdall/spec.md | 全文搜索——索引禁用时退化为遍历（可后置） Given `indexing=false`，When 前端调用 `GET /api/search/content?project_id=<id>&q=<query>`，Then 全文搜索退化为遍历 VFS 文件树逐文件搜索，速度慢但结果不丢失，且搜索结果展示匹配行内容片段。 | E2E FI-12c-a~g 实测通过：indexing=false 时 search_content 遍历 VFS 文件树逐文件搜索（mode=traversal），返回匹配结果 + UTF-8 中文行不 panic + 恢复启用返回 200。E2E FI-12a-b 中文行不 panic 回归（P0-2）。3 个单测（中文/ASCII/emoji 超长行）验证安全截断。 |

## 检查

| 检查 | 命令 | 工作目录 | 状态 | 退出码 | 耗时 |
| --- | --- | --- | --- | ---: | ---: |
| cargo build --release | build --release --manifest-path backend/Cargo.toml | . | passed | 0 | 79378 ms |
| cargo test --release | test --release --manifest-path backend/Cargo.toml | . | passed | 0 | 46450 ms |
| npm run build | run build | frontend | passed | 0 | 11404 ms |

### Builder 报告的证据

以下为 Builder 报告，不等同于 Runtime 检查凭据或独立验收结果。

- cargo build --release: passed — 24 warnings, 0 errors
- cargo test --release (all): passed — 142 tests passed
- npm run build: passed — vite build success
- E2E file-indexing-test.mjs: passed — 43/43 passed
- 已知限制: Analyzing Banner 与符号搜索降级提示已从验收移除（brief.md 标注，Heimdall 无 Symbols tab/Banner 展示位置）

## 阻塞项

- **user**: The generic Skill bridge cannot prove an independent Verifier execution; user confirmation is required before Archive. — next: `await-user`

## 风险与跳过的工作

- Analyzing Banner 与符号搜索降级提示已从验收移除（Heimdall 无 Symbols tab/Banner 展示位置，brief.md 已标注）
- E2E file-indexing-test.mjs 已纳入 run-verification.sh，CI 盲区已消除

## 之前的迭代

| 目标周期 | 迭代 | 尝试 | 结果 | 未解决项 | 摘要 | 完成时间 |
| ---: | ---: | ---: | --- | --- | --- | --- |
| 1 | 0 | 0 | recovery | — | Native confirmed acceptance criteria changed | 2026-10-23T10:49:38.369Z |
| 2 | 1 | 1 | blocked | A1, A2, A4, A5, A6, A7 | 6 项验收通过（A3/A8/A9/A10/A11/A12），6 项验收暂时无法验证（A1/A2/A4/A5/A6/A7）——因 E2E 测试需手动启动后端运行。代码审查确认所有实现点正确，编译验证+单元测试通过。 | 2026-10-23T11:36:22.799Z |
| 2 | 1 | 1 | recovery | — | Native Shape artifacts changed | 2026-10-26T02:23:41.983Z |
| 3 | 1 | 1 | pass | — | 12 项验收全部通过。R1-R3 三轮审查整改完成：P0-1 增量更新接线（VFS FileChangeSink→IndexingService）、P0-2 UTF-8 panic 修复、P0 全文搜索异步化、P1 增量持锁同步 IO 三阶段重构、P1 FileChangeSink 边界过滤、P1 dirty 竞态原子化、P0-R3-1 start_scan 重复插入修复、P1-R3-1 spawn_blocking panic 标记 dirty、P1-R3-3 run_change_consumer shutdown、P1-R3-4 查询长度限制、P2 indexing_enabled 死字段清理、P2 change_sender 死代码删除。E2E 43/43 实测通过，142 单测通过，cargo build 0 error，npm build 通过。run-verification.sh 已纳入套件。 | 2026-10-26T02:30:02.115Z |



## 结论

12 项验收全部通过。R1-R3 三轮审查整改完成：P0-1 增量更新接线（VFS FileChangeSink→IndexingService）、P0-2 UTF-8 panic 修复、P0 全文搜索异步化、P1 增量持锁同步 IO 三阶段重构、P1 FileChangeSink 边界过滤、P1 dirty 竞态原子化、P0-R3-1 start_scan 重复插入修复、P1-R3-1 spawn_blocking panic 标记 dirty、P1-R3-3 run_change_consumer shutdown、P1-R3-4 查询长度限制、P2 indexing_enabled 死字段清理、P2 change_sender 死代码删除。E2E 43/43 实测通过，142 单测通过，cargo build 0 error，npm build 通过。run-verification.sh 已纳入套件。
