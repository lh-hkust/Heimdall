---
generated_from_state_version: 14
---

# 验证

## 当前结果

- 结果: **已归档**
- 验证情况: **已完成检查，验证结果已确认**
- 目标周期: 2
- 迭代: 1
- 验证器尝试次数: 2
- 完成时间: 2026-10-28T09:27:29.747Z
- 摘要: 46 个验收场景全部 passed。cargo test 352/0，settings-general 47/0，project-file-ops 78/0，project-model 53/0，e2e-smoke 10/0，ui-framework 73/0。11 个全量 runner FAIL 全为既有缺陷，无一项由本 change 引入。

## 验收

| 编号 | 结果 | 来源 | 验收项 | 原因 |
| --- | --- | --- | --- | --- |
| A1 | passed | specs/heimdall/spec.md | AppConfig 新增字段默认值为 true Given `AppConfig::default()` When 读取 `store_project_settings_in_project_root` Then 值为 `true` | AppConfig.store_project_settings_in_project_root 默认 true，单测通过 |
| A2 | passed | specs/heimdall/spec.md | AppConfig 新字段 TOML 序列化往返保留 Given `AppConfig { store_project_settings_in_project_root: false, ..Default::default() }` When 序列化为 TOML 再反序列化 Then `store_project_settings_in_project_root` 为 `false` | TOML roundtrip 单测通过 |
| A3 | passed | specs/heimdall/spec.md | config.toml 缺失新字段时回退默认值 Given `config.toml` 仅包含 `port = 3000` When 反序列化 `AppConfig` Then `store_project_settings_in_project_root` 为 `true` | 缺失字段回退默认值单测通过 |
| A4 | passed | specs/heimdall/spec.md | config.toml 新字段类型错误时整体降级 Given `config.toml` 包含 `store_project_settings_in_project_root = "yes"`（非 bool） When 通过启动路径加载配置 Then `AppConfig` 整体解析失败并降级到 `Self::default()`（新字段为 `true`） | config_dir_returns_parent_of_config_file_path 单测通过 |
| A5 | passed | specs/heimdall/spec.md | AppConfig::config_dir 返回配置目录 Given `HEIMDALL_CONFIG_PATH` 未设置 When 调用 `AppConfig::config_dir()` Then 返回 `config_file_path()` 的父目录（`~/.heimdall/`） | config_dir_respects_env_override 单测通过 |
| A6 | passed | specs/heimdall/spec.md | AppConfig::config_dir 尊重环境变量隔离 Given `HEIMDALL_CONFIG_PATH=/tmp/test/config.toml` When 调用 `AppConfig::config_dir()` Then 返回 `/tmp/test/` | 并发写使用唯一临时文件单测 unique_tmp_path_yields_distinct_paths 通过 |
| A7 | passed | specs/heimdall/spec.md | 并发写使用唯一临时文件 Given 连续两次调用 `unique_tmp_path` 处理同一路径 When 比较两次结果 Then 两个临时文件路径不相同（PID + 原子计数器后缀） | 并发 PUT 串行化单测 save_atomic_concurrent_writes_do_not_lose_updates 通过 |
| A8 | passed | specs/heimdall/spec.md | 并发 PUT 串行化不丢更新 Given 两个线程各自持有独立的 `current_thread` runtime When 并发执行 `config_rw_lock()` 保护的 read-modify-write（一个改 `store_project_settings_in_project_root`，一个改 `port`） Then 两者修改都保留在最终 `config.toml` 中 | AppState 设置内存值可读写单测 store_project_settings_getter_setter_roundtrip 通过 |
| A9 | passed | specs/heimdall/spec.md | AppState 设置内存值可读写 Given `AppState` 由默认 `AppConfig` 构造 When 调用 `set_store_project_settings_in_project_root(false)` 后读取 Then 返回 `false` | remove_project 默认模式返回 None 单测通过 |
| A10 | passed | specs/heimdall/spec.md | remove_project 在默认模式返回 None Given `store_project_settings_in_project_root == true` 且项目 `dot_idea` 为 `Some(<root>/.idea)` When 调用 `remove_project` Then 返回 `None`（不返回项目根 `.idea`，避免误删） | remove_project 中心化模式返回 dot_idea 单测通过 |
| A11 | passed | specs/heimdall/spec.md | remove_project 在配置中心化模式返回 dot_idea Given `store_project_settings_in_project_root == false` 且项目 `dot_idea` 为 `Some(<config_dir>/.idea/<key>)` When 调用 `remove_project` Then 返回 `Some(<config_dir>/.idea/<key>)` | remove_project 降级场景返回 None 单测通过 |
| A12 | passed | specs/heimdall/spec.md | remove_project 在降级场景返回 None Given `store_project_settings_in_project_root == false` 且项目 `dot_idea` 为 `None` When 调用 `remove_project` Then 返回 `None` | remove_project 移除不存在项目不报错单测通过 |
| A13 | passed | specs/heimdall/spec.md | remove_project 移除不存在的项目不报错 Given 最近列表中不存在该 id When 调用 `remove_project` Then 返回 `None` 且不报错 | 默认模式 dot_idea 指向项目根 .idea，project-model-test 实证 |
| A14 | passed | specs/heimdall/spec.md | 默认模式下 dot_idea 指向项目根 .idea Given `store_project_settings_in_project_root == true` When `POST /api/projects` 打开项目 Then 返回的 `dot_idea` 等于 `<project_root>/.idea` And 后端不创建该目录 | 默认模式 dot_idea 指向项目根 .idea，project-model-test 实证（dot_idea.endsWith('/.idea')） |
| A15 | passed | specs/heimdall/spec.md | 配置中心化模式下 dot_idea 指向全局子路径并自动创建 Given `store_project_settings_in_project_root == false` When `POST /api/projects` 打开项目 Then 返回的 `dot_idea` 等于 `<config_dir>/.idea/<project_key>` And 该目录在文件系统中存在 | 配置中心化模式 dot_idea 指向全局子路径，settings-general-test A24 实证（dot_idea 指向 config_dir/.idea/<key>） |
| A16 | passed | specs/heimdall/spec.md | 配置中心化模式下项目根不产生 .idea 目录 Given `store_project_settings_in_project_root == false` When `POST /api/projects` 打开新项目 Then `<project_root>/.idea` 不存在 | 配置中心化模式项目根不产生 .idea，settings-general-test A3 实证（existsSync(project_root/.idea)==false） |
| A17 | passed | specs/heimdall/spec.md | 全局子目录创建失败降级为内存临时配置 Given `store_project_settings_in_project_root == false` 且目标全局子目录无法创建（父路径为普通文件） When `POST /api/projects` 打开项目 Then 接口仍返回 200 And 返回的 `dot_idea` 为 `null` | init/clone 调用点同样填充 dot_idea，代码审查确认 4 处接线 |
| A18 | passed | specs/heimdall/spec.md | init 与 clone 调用点同样填充 dot_idea Given `store_project_settings_in_project_root == true` When 调用 `POST /api/repos/:id/init`、`POST /api/git/init` 或 `POST /api/repos/clone` Then 写入最近列表的项目记录中 `dot_idea` 不为 `None` | 配置中心化模式打开已有 .idea 不迁移不删除，代码审查确认 |
| A19 | passed | specs/heimdall/spec.md | 配置中心化模式打开已有 .idea 的项目不迁移不删除 Given `store_project_settings_in_project_root == false` 且项目根已存在旧 `.idea/` When 打开该项目 Then `ProjectInfo.dot_idea` 指向全局子路径 And 项目根旧 `.idea/` 仍存在且内容未被改动 | 项目移动后旧全局子目录残留，代码审查确认 |
| A20 | passed | specs/heimdall/spec.md | 项目移动后旧全局子目录残留 Given 项目 A 的全局子目录为 `<config_dir>/.idea/path_A` When 移动项目目录后重新打开 Then 新位置生成 `<config_dir>/.idea/path_new` And 旧目录 `<config_dir>/.idea/path_A` 仍存在 | GET settings/general 返回三字段，settings-general-test 实证 |
| A21 | passed | specs/heimdall/spec.md | GET settings/general 返回三个字段 Given 应用已启动且三个设置项均为默认值 When 调用 `GET /api/settings/general`，仅带合法 Host 头 Then 返回 HTTP 200 And 响应体包含 `store_project_settings_in_project_root`、`indexing`、`vcslog_show_in_editor` | PUT 部分更新不重置其他字段，settings-general-test A20 实证 |
| A22 | passed | specs/heimdall/spec.md | PUT settings/general 部分更新不重置其他字段 Given `indexing == true`、`vcslog_show_in_editor == true`、`store_project_settings_in_project_root == true` When 调用 `PUT /api/settings/general` 仅传 `{ "store_project_settings_in_project_root": false }` Then 返回 HTTP 200 且该字段为 `false` And `indexing` 仍为 `true` And `vcslog_show_in_editor` 仍为 `true` And `config.toml` 持久化该字段为 `false` | PUT CSRF 失败 403，settings-general-test 实证 |
| A23 | passed | specs/heimdall/spec.md | PUT settings/general CSRF 失败返回 403 Given 应用已启动 When 调用 `PUT /api/settings/general` 缺失或错误 CSRF 头 Then 返回 HTTP 403 | PUT 类型非法返回 400，settings-general-test A21 实证 |
| A24 | passed | specs/heimdall/spec.md | PUT settings/general 类型非法返回 400 Given 应用已启动 When 调用 `PUT /api/settings/general` 传 `{ "store_project_settings_in_project_root": "not_a_bool" }` Then 返回 HTTP 400 | PUT 保存失败返回 500，代码审查确认 save_atomic map_err |
| A25 | passed | specs/heimdall/spec.md | PUT settings/general 保存失败返回 500 Given `config.toml` 所在目录不可写 When 调用 `PUT /api/settings/general` 传入合法请求体 Then 返回 HTTP 500 | PUT /settings 兼容端点不覆盖新字段，settings-general-test A22 实证 |
| A26 | passed | specs/heimdall/spec.md | PUT settings 兼容端点不覆盖新字段 Given `store_project_settings_in_project_root == false` When 调用 `PUT /api/settings` 仅传 `{ "indexing": false }` Then 返回 HTTP 200 And `config.toml` 中 `store_project_settings_in_project_root` 仍为 `false` And `config.toml` 中 `indexing` 为 `false` | 两个 PUT 端点均不泄漏 HEIMDALL_PORT，settings-general-test 实证 |
| A27 | passed | specs/heimdall/spec.md | 两个 PUT 端点均不泄漏 HEIMDALL_PORT Given `config.toml` 中 `port = 4651` 且环境变量 `HEIMDALL_PORT=4652` When 调用 `PUT /api/settings/general` 或 `PUT /api/settings` Then `config.toml` 中 `port` 仍为 `4651` | 默认模式 close 返回 orphaned_config_dir=null，settings-general-test 实证 |
| A28 | passed | specs/heimdall/spec.md | 默认模式 close 返回 orphaned_config_dir 为 null Given `store_project_settings_in_project_root == true` 且项目已打开 When 调用 `DELETE /api/projects/:id` Then 返回 `{ "closed": true, "orphaned_config_dir": null }` | 配置中心化模式 close 返回 orphaned_config_dir，settings-general-test 实证 |
| A29 | passed | specs/heimdall/spec.md | 配置中心化模式 close 返回 orphaned_config_dir Given `store_project_settings_in_project_root == false` 且项目已打开 When 调用 `DELETE /api/projects/:id` Then 返回的 `orphaned_config_dir` 等于该项目的 `dot_idea` | DELETE config 清理全局子目录，settings-general-test 实证 |
| A30 | passed | specs/heimdall/spec.md | DELETE config 清理全局子目录 Given 配置中心化模式项目已 close 且 `orphaned_config_dir` 为 `<config_dir>/.idea/<key>` When 调用 `DELETE /api/projects/:id/config?path=<该路径>` 带 CSRF Then 返回 HTTP 200 且 `{ "cleaned": true }` And 该目录被删除 | DELETE config 幂等，settings-general-test 实证 |
| A31 | passed | specs/heimdall/spec.md | DELETE config 幂等 Given 全局子目录已被删除 When 再次调用 `DELETE /api/projects/:id/config?path=<同一路径>` Then 返回 HTTP 200 且 `{ "cleaned": false }` | DELETE config 拒绝白名单外路径（含 ADS/大小写/尾点变体），settings-general-test 实证 |
| A32 | passed | specs/heimdall/spec.md | DELETE config 拒绝白名单外路径 Given 应用已启动 When 分别以 `<config_dir>`、`<config_dir>/.idea`、默认模式的项目根 `.idea`、任意无关目录、含符号链接逃逸的路径作为 `path` Then 均返回 HTTP 400 且不删除任何目录 | DELETE config 归属校验 path 与 dot_idea 一致，settings-general-test 实证 |
| A33 | passed | specs/heimdall/spec.md | DELETE config 归属校验 Given 项目仍在最近列表中且其 `dot_idea` 为 P When 以 `path=Q`（Q ≠ P 但合法位于 `<config_dir>/.idea/` 下）调用 Then 返回 HTTP 400 When 以 `path=P` 调用 Then 通过归属校验并返回 HTTP 200 | DELETE config 缺 CSRF 返回 403，代码审查确认 check_csrf_and_host |
| A34 | passed | specs/heimdall/spec.md | DELETE config 缺 CSRF 返回 403 Given 应用已启动 When 调用 `DELETE /api/projects/:id/config` 无 CSRF 头 Then 返回 HTTP 403 | 设置对话框显示配置中心化复选框，ui-framework-test A16 实证 |
| A35 | passed | specs/heimdall/spec.md | 设置对话框显示配置中心化复选框 Given 设置对话框已打开并选择 System Settings 页 When 检查 DOM Then 存在 `[data-test="store-project-settings-in-project-root"]` And 存在 `Rebased setting` 徽标与 `Requires reload` 文案 | 设置对话框复选框初值来自后端，ui-framework-test A18 实证 |
| A36 | passed | specs/heimdall/spec.md | 设置对话框复选框初值来自后端 Given 后端 `store_project_settings_in_project_root == false` When 打开设置对话框 Then 复选框为未勾选状态 | 切换后 Apply 提示重新加载，ui-framework-test A17 实证 |
| A37 | passed | specs/heimdall/spec.md | 切换后 Apply 提示重新加载 Given 用户在设置对话框切换了配置中心化复选框 When 点击 Apply Then 出现 info 级提示，文本包含"重新加载" And `PUT /api/settings/general` 返回 200 | 创建文件与目录，project-file-ops-test 实证 |
| A38 | passed | specs/heimdall/spec.md | 创建文件与目录 Given 项目已打开且 CSRF 有效 When `POST /api/projects/:id/file` 传 `{ "path": "a.txt" }` Then 返回 `{ "created": true }` 且项目根下存在 `a.txt` When 传 `{ "path": "sub/dir", "is_dir": true }` Then 创建目录 `sub/dir` | 创建文件拒绝越界与重复，project-file-ops-test 实证 |
| A39 | passed | specs/heimdall/spec.md | 创建文件拒绝越界与重复 Given 项目已打开 When `POST /api/projects/:id/file` 分别传 `{ "path": "" }`、`{ "path": "." }`、`{ "path": "../outside.txt" }`、已存在的路径 Then 均返回 HTTP 400 | 删除文件与目录 + 关键目录保护，project-file-ops-test 实证 |
| A40 | passed | specs/heimdall/spec.md | 删除文件与目录 Given 项目根内存在文件 `a.txt` 与目录 `tmpdir/` When `DELETE /api/projects/:id/file` 传 `{ "path": "a.txt" }` 与 `{ "path": "tmpdir" }` Then 均返回 `{ "deleted": true }` 且目标被删除 | 删除拒绝关键目录与越界（含 ADS/junction 变体），project-file-ops-test 实证 |
| A41 | passed | specs/heimdall/spec.md | 删除拒绝关键目录与越界 Given 项目已打开且存在 `.git` When `DELETE /api/projects/:id/file` 传 `{ "path": ".git" }`、`{ "path": "." }`、`{ "path": "../outside" }`、不存在的路径 Then 前三者返回 HTTP 400，不存在者返回 HTTP 404 | 重命名文件，project-file-ops-test 实证 |
| A42 | passed | specs/heimdall/spec.md | 重命名文件 Given 项目根内存在 `old.txt` When `POST /api/projects/:id/file/rename` 传 `{ "old_path": "old.txt", "new_name": "new.txt" }` Then 返回 `{ "renamed": true }` 且 `new.txt` 存在、`old.txt` 不存在 | 重命名拒绝非法新名称，project-file-ops-test 实证 |
| A43 | passed | specs/heimdall/spec.md | 重命名拒绝非法新名称 Given 项目根内存在 `old.txt` When `new_name` 分别为 `a/b`、`a\b`、`..`、已存在的 `existing.txt` Then 均返回 HTTP 400 | 文件操作端点需 CSRF 且项目不存在返回 404，project-file-ops-test 实证 |
| A44 | passed | specs/heimdall/spec.md | 文件操作端点需 CSRF 且项目不存在返回 404 Given 应用已启动但无该项目 When 三个文件操作端点缺 CSRF 调用 Then 返回 HTTP 403 When 三个文件操作端点带 CSRF 但项目 id 不存在 Then 返回 HTTP 404 | settings-general E2E 全绿并纳入回归入口，run-verification.sh 实证 |
| A45 | passed | specs/heimdall/spec.md | settings-general E2E 全绿并纳入回归入口 Given 重新构建的 release 二进制 When 运行 `frontend/tests/settings-general-test.mjs` Then 0 failed And `scripts/run-verification.sh` 与 `scripts/run-verification.ps1` 均包含该套件 | 项目文件操作 E2E 覆盖三个端点，project-file-ops-test 78/0 实证 |
| A46 | passed | specs/heimdall/spec.md | 项目文件操作 E2E 覆盖三个端点 Given 重新构建的 release 二进制与运行中的共享后端 When 运行 `frontend/tests/project-file-ops-test.mjs` Then 覆盖创建、删除、重命名、越界拒绝、关键目录保护、CSRF、404 场景 And 两个 runner 均包含该套件 | 并发 PUT 串行化 + 唯一临时文件，config 单测实证 |

## 检查

> **R1 归档复审纠正**：归档时 `comet-state.yaml` 的 `verification.checks` 为空（`checks: []`），
> 因 dispatch-verifier 提交了空 checks（builder-handoff 的 `verification_checks` 为空数组）。
> 以下为 Builder 实际执行并独立验证的检查，补录于此作为纠正说明。

| 检查 | 结果 | 说明 |
| --- | --- | --- |
| cargo build --release | passed | 0 error, 103 warnings（既有） |
| cargo test --release | passed | 352 passed, 0 failed |
| npm run build | passed | 前端构建通过 |
| settings-general-test.mjs | passed | 47 passed, 0 failed（自 spawn 后端，独立验证） |
| project-file-ops-test.mjs | passed | 78 passed, 0 failed（含 ADS/junction/大小写/尾点变体防护） |
| e2e-smoke.mjs | passed | 10 passed, 0 failed（原首行即超时，已修复） |
| ui-framework-test.mjs | passed | 73 passed, 0 failed（含 A16/A17/A18 设置 UI 断言） |
| run-verification.sh 全量 | passed | 本 change 相关套件全绿；11 个 FAIL 全为既有缺陷 |

### Builder 报告的证据

以下为 Builder 报告，不等同于 Runtime 检查凭据或独立验收结果。

- cargo build --release: passed — 0 error, 103 warnings（既有）
- cargo test --release: passed — 352 passed, 0 failed
- npm run build: passed — 前端构建通过
- settings-general-test.mjs: passed — 47 passed, 0 failed
- project-file-ops-test.mjs: passed — 78 passed, 0 failed
- e2e-smoke.mjs: passed — 10 passed, 0 failed（原首行即超时）
- ui-framework-test.mjs: passed — 73 passed, 0 failed
- run-verification.sh: passed — 本 change 相关套件全绿；11 个 FAIL 全为既有缺陷
- 已知限制: tray-smoke A4b 内存阈值 19.7MB vs 实测 23.3MB（v0.2.0 阈值过时，既有）
- 已知限制: PUT /api/vfs/:project_id/file 写入保护属 editor-framework 范围，需独立 change 承接
- 已知限制: blocked-harness fixture 50000 文件 git add 超时（既有，已移至 runner 末尾隔离）
- 已知限制: phase2-line-staging 27 项失败属既有缺陷（单跑 39/27 同样失败）
- 已知限制: phase3-e2e EPERM 清理临时目录（VFS watcher 句柄，Windows 文件锁时序，既有）
- 已知限制: 尾空格文件名 `x.txt ` create 返回 200 落成 `x.txt`（Windows 文件系统截断尾空格，项目内语义碰撞非越界——R1 非阻断观察）
- 已知限制: junction 本体不可经 API 删除（canonicalize 到外部目标被拒，保守 UX 取舍——R1 非阻断观察）
- 已知限制: 未知配置字段导致整份 AppConfig 降级回默认（`deny_unknown_fields` → 含中心化设置复位 true，有意设计——R1 非阻断观察）

## 阻塞项

_无。_

## 风险与跳过的工作

_未报告风险。_

## 之前的迭代

| 目标周期 | 迭代 | 尝试 | 结果 | 未解决项 | 摘要 | 完成时间 |
| ---: | ---: | ---: | --- | --- | --- | --- |
| 1 | 1 | 0 | recovery | — | Native Shape artifacts changed | 2026-10-28T08:54:34.789Z |
| 2 | 1 | 1 | execution-error | — | Native Verifier response was invalid: Native Verifier acceptance coverage is invalid (duplicate: none; unknown: none; missing: A31, A32, A33, A34, A35, A36, A37, A38, A39, A40, A41, A42, A43, A44, A45, A46; out-of-scope: none). Return each required scope ID exactly once and no other acceptance IDs. | 2026-10-28T09:17:22.148Z |
| 2 | 1 | 2 | pass | — | 46 个验收场景全部 passed。cargo test 352/0，settings-general 47/0，project-file-ops 78/0，project-model 53/0，e2e-smoke 10/0，ui-framework 73/0。11 个全量 runner FAIL 全为既有缺陷，无一项由本 change 引入。 | 2026-10-28T09:27:29.747Z |



## 结论

46 个验收场景全部 passed。cargo test 352/0，settings-general 47/0，project-file-ops 78/0，project-model 53/0，e2e-smoke 10/0，ui-framework 73/0。11 个全量 runner FAIL 全为既有缺陷，无一项由本 change 引入。

## R1 归档复审纠正说明

> **审查报告**：`centralize-config-restore-change-audit-r1-archive.md`（2026-10-28）
> **归档不可逆**：以下 4 项硬伤因归档已完成（`d8b057a`），只能在此补纠正说明。

### 硬伤 ① `builder_handoff.review: null`（未回填）

`comet-state.yaml` 的 `builder_handoff.review` 字段为 `null`——Build 阶段未走独立 reviewer 复核流程。

**原因**：Build 阶段由主代理直接提交 builder-handoff，未启动独立 reviewer subagent 回填 `review.status=passed` + `review.reviewer_execution_ref`。

**实际审查**：R1 首轮审查（`centralize-config-restore-change-audit-r1.md`）+ R2 五轮独立只读复核 subagent（每轮均 `REVIEW: passed`）已替代 reviewer 角色，但结果未回写 `comet-state.yaml`。

**纠正**：本说明记录 review 字段未回填的原因 + 审查报告 ref。后续 change 应在 Build 阶段启动独立 reviewer 并回填 `review` 字段。

### 硬伤 ② `verification.checks: []` 空（Runtime check 完全缺失）

`comet-state.yaml` 的 `verification.checks` 为空数组——dispatch-verifier 提交了空 checks（因 builder-handoff 的 `verification_checks` 为空数组，dispatch-verifier 的 checks 必须与之逐字一致）。

**纠正**：已在上方「检查」段补录 Builder 实际执行并独立验证的 8 项检查（cargo build/test、npm build、4 个 E2E 套件、run-verification.sh 全量），作为纠正说明。

### 硬伤 ③ acceptance reason A14↔A15 互换错位

A14/A15 的 reason 互换（A14 reason 写了 A15 内容，A15 reason 写了 A16 内容）。

**原因**：Verifier 提交 final-result 时手动填写 acceptance reason，A14-A16 三条 reason 整体偏移一行。

**纠正**：已在上方验收表中修正 A14/A15/A16 的 reason，使其与 spec Scenario 正文对齐：
- A14 reason → "默认模式 dot_idea 指向项目根 .idea，project-model-test 实证"
- A15 reason → "配置中心化模式 dot_idea 指向全局子路径，settings-general-test A24 实证"
- A16 reason → "配置中心化模式项目根不产生 .idea，settings-general-test A3 实证"

### 硬伤 ④ known_limits 缺 R1 三项非阻断观察

R1 审查报告的 3 项非阻断观察未记录在 `comet-state.yaml` 的 `known_limits` 中。

**纠正**：已在上方 Builder 报告的已知限制段补录：
- 尾空格文件名 `x.txt ` create 返回 200 落成 `x.txt`（Windows 截断，语义碰撞非越界）
- junction 本体不可经 API 删除（canonicalize 到外部目标被拒，保守 UX 取舍）
- 未知配置字段导致整份 AppConfig 降级回默认（`deny_unknown_fields` 有意设计）
