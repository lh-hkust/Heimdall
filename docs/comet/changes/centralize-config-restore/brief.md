# 目标

恢复 `centralize-config` change（2026-10-23 已归档）被 `920cade`（2026-10-26 `feat(platform-core): 合入 file-indexing 归档成果`）删除的配置中心化语义，并补齐同一提交造成的其它接线丢失，使公共分支 `feature/vcs-platform` 的"设置中心 + 项目配置存储路径 + 项目注销清理 + 项目文件操作"四条数据链恢复贯通、可自动化验证。

# 范围

## Source coverage

来源文档：本地知识库中的 vcs-platform 集成审查报告 R2（§4 M-1、§4 M-2、§9.1）+ 归档产物 `docs/comet/archive/2026-10-23-centralize-config/`（brief.md + specs/heimdall/spec.md）+ 本次实证的 `920cade` 提交差异。

| 来源单元 | 路径 | 读取状态 | 保留语义 | Spec 位置 | 验收 ID | 覆盖状态 | 理由/替代关系 |
|---|---|---|---|---|---|---|---|
| §4 M-1 丢失项 1：`AppConfig.store_project_settings_in_project_root` 字段（默认 true） | 审计 §4 M-1 表行 2 | complete | 可执行（全局设置项 + TOML 持久化 + 默认值） | 完整目标规格 §AppConfig 字段与 config_dir | A1, A2, A3 | covered | 归档 brief D3 原始承诺 |
| §4 M-1 丢失项 1 附：`AppConfig::config_dir()` 方法 | 归档 spec §AppConfig 新增字段与方法 | complete | 可执行（配置目录解析 + 环境变量隔离） | 完整目标规格 §AppConfig 字段与 config_dir | A4, A5 | covered | 审计 §4 表未单列，但缺它 dot_idea 无法计算 |
| §4 M-1 丢失项 2：`AppState.store_project_settings_in_project_root` 内存值（AtomicBool + getter/setter） | 审计 §4 M-1 表行 2 + 归档 brief D10 | complete | 可执行（运行时切换不重启） | 完整目标规格 §AppState 内存设置 | A6 | covered | 归档 brief D10 |
| §4 M-1 丢失项 3：`ProjectInfo.dot_idea` 填充（4 处构造点当前全为 None） | 审计 §4 M-1 表行 3 | complete | 可执行（open/init×2/clone 四处接线 + 创建失败降级） | 完整目标规格 §dot_idea 计算与填充 | A7, A8, A9, A10 | covered | 归档 spec §调用点统一接入 |
| §4 M-1 丢失项 4：`DELETE /projects/:id/config` 路由 + 路径白名单 + 归属校验 + 幂等 | 审计 §4 M-1 表行 5 | complete | 可执行（清理端点全契约） | 完整目标规格 §项目注销清理 API 契约 | A11, A12, A13 | covered | 归档 spec §项目注销清理 API 契约 |
| §4 M-2：`close_project` 返回 `orphaned_config_dir`（仅中心化模式非 null） | 审计 §4 M-2 | complete | 可执行（close 返回值语义 + `remove_project` 返回 Option） | 完整目标规格 §项目注销清理 API 契约 | A14, A15 | covered | 审计 §4 M-2 建议随 M-1 一并处理 |
| §4 M-1 丢失项 5：设置 UI 复选框（`data-test` + Rebased 徽标 + Requires reload） | 审计 §4 M-1 表行 7 | complete | 可执行（可达设置页 + 切换 + Apply 提示） | 完整目标规格 §设置 UI | A16, A17, A18 | covered | 落点按决策 D1 改到 SettingsDialog |
| §9.1 子任务 5：统一 `/settings` 与 `/settings/general` 双端点 | 审计 §9.1 第 5 条 | complete | 可执行（权威端点 + 兼容端点 + 部分更新不丢字段） | 完整目标规格 §设置 API | A19, A20, A21, A22 | covered | 落地方式按决策 D2 |
| §9.1 子任务 6：修复 `settings-general-test.mjs` 断言 | 审计 §9.1 第 6 条 + §4 M-1 表行 8 | complete | 可执行（31 项断言全绿 + 纳入回归入口） | 完整目标规格 §验证资产 | A23, A24 | covered | 原套件 31 处 `check()` 当前必红 |
| §9.1 子任务 7：E2E 覆盖"配置中心化模式项目根不产生 `.idea/`" | 审计 §9.1 第 7 条 | complete | 可执行（文件系统断言） | 完整目标规格 §dot_idea 计算与填充 | A9 | covered | 归档 spec §Scenario「配置中心化模式下项目根不产生 .idea 目录」 |
| `920cade` 实测丢失：`/projects/:id/file` 的 create/delete/rename 三个路由 + handler | `git show 920cade^:backend/src/api.rs`（`ensure_within_project` / `create_file` / `delete_file` / `rename_file`） | complete | 可执行（三个端点 + 路径穿越防护 + 关键目录保护） | 完整目标规格 §项目文件操作 API | A25, A26, A27, A28 | covered | 用户决策 D3 纳入本 change；前端 `App.vue` 已有调用方，当前必 404 |
| 归档 brief D1-D13 决策全集 | `docs/comet/archive/2026-10-23-centralize-config/brief.md` §Decisions | complete | 可执行（恢复时沿用，不重新设计） | 完整目标规格 各节 | A1-A22 | covered | 归档决策仍然有效，本次仅恢复而非重设计 |
| 归档 spec §两种存储模式 / §ProjectStoreDescriptor / §路径转换边界 / §权限与 IO 异常降级 / §切换时机 | 归档 spec 对应小节 | complete | 可执行（路径决策语义） | 完整目标规格 §两种存储模式、§dot_idea 计算与填充 | A1, A7, A8, A9, A10 | covered | `backend/src/project/store.rs` 模块仍存在且单测完好，本次只需重新接线 |
| 归档 spec §.idea 目录内容 / §与 IntelliJ IDEA 兼容性 / §Web 架构说明 / §跨设备同步 | 归档 spec 对应小节 | complete | 背景（格式约定与已知限制） | 完整目标规格 §已知限制与不变量 | — | background | 文件实际读写属后续 change；本次仅路径决策 |
| 归档 brief §Non-goals（全局配置存储本体、项目模型重构、配置读写 API、多实例并发、modules.toml 实际读写） | 归档 brief §Non-goals | complete | 非目标 | 非目标 | — | non-goal | 范围边界不扩大 |
| 归档 spec §Scenario「项目移动/改名后旧全局子目录残留」 | 归档 spec 行 215 | complete | 可执行（无自动迁移，旧目录残留） | 完整目标规格 §已知限制与不变量 | A29 | covered | A6a 原始验收 |
| 归档 spec §Scenario「打开已有 .idea 的项目」 | 归档 spec 行 206 | partial | 部分可执行（dot_idea 重定向 + 不迁移不删除可验；"全局目录下存在 modules.toml" 依赖未交付的文件读写） | 完整目标规格 §dot_idea 计算与填充 | A30 | covered（已收窄） | 归档 spec 该行的 modules.toml 断言被归档 brief §Non-goals 明确排除；A30 只保留可执行的"重定向 + 旧 .idea 不迁移不删除"，modules.toml 部分在 §已知限制与不变量 记录 |

## 本次恢复范围（可执行）

1. `backend/src/config/mod.rs`：恢复 `AppConfig.store_project_settings_in_project_root`（默认 true）+ `AppConfig::config_dir()`；恢复并发写防护（`CONFIG_RW_LOCK` + `unique_tmp_path`）。
2. `backend/src/state.rs`：恢复 `AppState.store_project_settings_in_project_root: Arc<AtomicBool>` + getter/setter；`remove_project` 改为返回 `Option<PathBuf>`。
3. `backend/src/api.rs`：
   - 恢复 `GET/PUT /settings/general`（权威端点，覆盖 indexing + vcslog_show_in_editor + store_project_settings_in_project_root，部分更新语义）；`/settings` 保留为兼容端点，二者共用同一持久化路径。
   - 恢复 `DELETE /projects/:id/config` 路由与 handler（白名单 + 归属校验 + canonicalize 二次校验 + 幂等）。
   - 恢复 `close_project` 返回 `orphaned_config_dir`。
   - 恢复 `compute_dot_idea`，并在 4 处 `ProjectInfo` 构造点接线（`open_project` / `init_repo` / `init_standalone` / `clone_repo`）。
   - 恢复 `/projects/:id/file`（POST create / DELETE delete）与 `/projects/:id/file/rename`（POST）三个路由与 handler。
4. `frontend/src/api/index.js`：`deleteProjectConfig` 的查询参数名 `config_dir` → `path`（后端契约）。
5. `frontend/src/settings/`：在可达的设置对话框新增"System Settings"页承载配置中心化复选框（`data-test="store-project-settings-in-project-root"` + Rebased 徽标 + Requires reload + Context help），Apply 时提示重新加载。
6. `frontend/tests/settings-general-test.mjs`：修复断言至全绿，并纳入 `run-verification.sh`（ps1 已纳入）。
7. 新增 E2E 覆盖三个文件操作端点（`frontend/tests/project-file-ops-test.mjs`），纳入两个 runner。
8. **测试基础设施**（用户指定并入本 change，见 `# 决策` D9）：
   - 6 个套件（config-bootstrap / credential-store / port-fallback / settings-general / tray-smoke / vfs）不再全量 `taskkill /F /IM heimdall.exe`，改为只终止自己 spawn 的 child（`helpers.killHeimdallPid`）；spawnSync 场景按端口兜底（`helpers.killHeimdallByPort`）。runner 侧同步为按端口清理。
   - 全量 runner 首次可贯穿执行：`e2e-smoke` 的 `text=打开项目` 断言（UI 实为 `Open Project`）改为 `.welcome-btn` class 选择器；同类模式在 6 文件 9 处一并修复。
   - `helpers.openRepo` 与 5 个套件不再从 URL 取项目 id（store 驱动视图下 URL 恒不变）→ `helpers.projectIdByPath`。
   - `settings-general-test` 端口从固定 4652-4655 改为动态空闲端口。
   - runner 增加后端端口硬性校验（回退到非 2652 即报错退出），避免全部套件以 ECONNREFUSED 假失败。

# 非目标

- **不重新设计配置中心化**：`backend/src/project/store.rs` 的 `ProjectStoreDescriptor` 模块与其 8 个单测**已存在且完好**，本次只做接线恢复，不改路径算法。
- **不实现 `.idea` 等价目录内的实际配置文件读写**（`modules.toml` / `misc.toml` / `workspace.toml` / `vcs.toml` / `.heimdall-name`）：属归档 brief 明确划出的后续 change。
- **不实现全局配置存储本体**（3.1.1 范围已完成）、不重构项目模型（3.1.2 已完成）。
- **不复活 hash 路由**（`main.js` 未 `app.use(router)`）：审计 D-3 由 vcslog-framework 承接；本次配置中心化复选框改落在 `SettingsDialog` 这一可达入口，因此不依赖 router 恢复。
- **不改 `views/Settings.vue`**：该页因 router 未注册当前不可达，保持现状。
- **不跨设备同步**全局配置目录（对齐 Rebased）。
- **不引入 XML 序列化**；项目级配置统一 TOML。
- **不实现同项目多窗口并发配置编辑**（单后端，`open_project` upsert 覆盖）。
- **不重构前端清理对话框结构**：`ProjectList.vue` 的清理对话框沿用现有实现，只保证与 `project.js` 契约一致。
- **不改 `DiffManager` / VcsLog / diff 预览对接**（C-1、C-2、D-3 属其它承接方）。
- **不改 `PUT /api/vfs/:project_id/file` 的写入边界（已知安全缺口，必须由独立 change 承接）**：该端点属 editor-framework 交付范围。本 change 只关闭 `/projects/:id/file` 三个端点的关键目录保护，**并未**消除该端点带来的安全风险。复核实证（真实二进制）：直接 `PUT /api/vfs/:id/file?path=.git/config` 写入 `core.fsmonitor` / `core.hooksPath` 后，一次 `GET /api/repos/:id/status`（只读端点）即可触发命令执行。该缺口由 commit 281f8a6 引入，与本 change 恢复的端点无共同根因，**必须由独立 change（editor-framework 范围）修复，不得视为已解决**。

# 验收示例

**A1**：`AppConfig::default().store_project_settings_in_project_root == true`。

**A2**：`AppConfig { store_project_settings_in_project_root: false, ..default }` 序列化为 TOML 再反序列化，字段仍为 `false`。

**A3**：`config.toml` 缺失 `store_project_settings_in_project_root` 时反序列化回退 `true`；字段值类型错误（`"yes"`）时整个 `AppConfig` 解析失败并降级到默认值（`true`）。

**A4**：未设 `HEIMDALL_CONFIG_PATH` 时 `AppConfig::config_dir()` 返回 `~/.heimdall/`（即 `config_file_path().parent()`）。

**A5**：设 `HEIMDALL_CONFIG_PATH=/tmp/test/config.toml` 时 `AppConfig::config_dir()` 返回 `/tmp/test/`。

**A6**：`PUT /settings/general` 将 `store_project_settings_in_project_root` 置 false 后，`AppState` 内存值同步为 false，且后续 `POST /projects` 走中心化路径（不重启应用）。

**A7**：默认模式（`true`）下 `POST /api/projects` 返回的 `ProjectInfo.dot_idea` 等于 `<project_root>/.idea`，且项目根 `.idea` 不被后端创建（由 IDEA 或后续写入负责）。

**A8**：配置中心化模式（`false`）下 `POST /api/projects` 返回的 `dot_idea` 等于 `<config_dir>/.idea/<project_key>`，且该目录被自动创建（`existsSync == true`）。

**A9**：配置中心化模式下 `POST /api/projects` 后 `<project_root>/.idea` **不存在**（`existsSync == false`）。

**A10**：配置中心化模式下全局子目录创建失败（父路径为文件而非目录）时，`POST /api/projects` 仍返回 200，`dot_idea` 为 `null`（降级为内存临时配置）。

**A11**：`DELETE /projects/:id/config?path=<config_dir>/.idea/<key>` 返回 `{ "cleaned": true }` 并删除该目录；对同一路径再次调用返回 `{ "cleaned": false }` 且 HTTP 200（幂等）。

**A12**：`DELETE /projects/:id/config` 拒绝白名单外路径返回 400：`config_dir` 本身、`config_dir/.idea` 根、默认模式的项目根 `.idea`、任意无关目录、含符号链接逃逸的路径。

**A13**：项目仍在最近列表时，`DELETE /projects/:id/config` 的 `path` 若与该项目 `dot_idea` 不一致返回 400；一致则通过（返回 200）。

**A14**：默认模式下 `DELETE /projects/:id` 返回 `{ "closed": true, "orphaned_config_dir": null }`。

**A15**：配置中心化模式下 `DELETE /projects/:id` 返回的 `orphaned_config_dir` 等于该项目 `dot_idea`；`dot_idea` 为 null（降级）时返回 null。

**A16**：设置对话框存在可达的配置中心化复选框（`data-test="store-project-settings-in-project-root"`），旁有 "Rebased setting" 徽标与 "Requires reload" 文案。

**A17**：勾选/取消该复选框后点击 Apply，出现提示"已打开项目需重新加载以应用新配置"的 info 级 toast。

**A18**：设置对话框打开时复选框初始状态反映后端当前值（`GET /settings/general`），而非硬编码 true。

**A19**：`GET /api/settings/general` 仅需 Host 校验，返回 `{ store_project_settings_in_project_root, indexing, vcslog_show_in_editor }` 三个字段的当前值。

**A20**：`PUT /api/settings/general` 传 `{ "store_project_settings_in_project_root": false }`（仅一个字段）时返回 200，`indexing` 与 `vcslog_show_in_editor` **保持原值不变**（部分更新语义），且 `config.toml` 原子写入该字段。

**A21**：`PUT /api/settings/general` 缺 CSRF 头返回 403；请求体字段类型非法（如 `"not_a_bool"`）返回 400。

**A22**：`PUT /api/settings`（兼容端点）传 `{ "indexing": false }` 返回 200 并持久化 `indexing = false`，`store_project_settings_in_project_root` 与 `vcslog_show_in_editor` 保持原值；两个 PUT 端点的 `config.toml` `port` 均不被 `HEIMDALL_PORT` 环境变量泄漏覆盖。

**A23**：`frontend/tests/settings-general-test.mjs` 全部断言通过（0 failed），且该套件被 `scripts/run-verification.sh` 纳入。

**A24**：`settings-general-test.mjs` 覆盖默认模式与配置中心化模式两条完整清理链（open → close → DELETE config → 幂等 → 白名单 → 归属校验）。

**A25**：`POST /api/projects/:id/file` 传 `{ path, is_dir }` 在项目根内创建文件/目录，返回 `{ "created": true }`；路径含 `..`、解析后逃逸项目根、目标已存在、路径为空/`.` 时分别返回 400。

**A26**：`DELETE /api/projects/:id/file` 传 `{ path }` 删除项目根内的文件或目录；对 `.git` / `.idea` / `.hg` / `.svn` 返回 400；项目根本身返回 400；不存在返回 404。

**A27**：`POST /api/projects/:id/file/rename` 传 `{ old_path, new_name }` 重命名；`new_name` 含 `/`、`\` 或等于 `..` 返回 400；目标已存在返回 400。

**A28**：三个文件操作端点均需 CSRF + Host 校验（缺 CSRF 返回 403），且项目不存在返回 404。

**A29**：项目移动/改名后旧全局子目录仍存在（无自动迁移、无自动删除），新位置生成新全局子目录。

**A30**：配置中心化模式下打开已有 `.idea/` 的项目，`dot_idea` 指向全局子路径（正向断言），项目根旧 `.idea/` 不被删除也不被迁移。

# 约束与不变量

- 路径转换严格复用已有 `config::project_key()`（含 Windows 盘符、UNC、尾斜杠、连续分隔符处理），**不重新实现**，其 8+ 个单测保持通过。
- `AppConfig` 保持 `#[serde(deny_unknown_fields, default)]`；新增字段必须同时加入 `Default` impl。
- `AppConfig::config_dir()` 返回 `config_file_path().parent()`，必须尊重 `HEIMDALL_CONFIG_PATH`。
- `ProjectInfo.dot_idea` 保持 `#[serde(default, alias = "config_dir")]` 以兼容旧 `projects.json`。
- `ProjectStoreDescriptor::new` 纯计算，不做 I/O；目录创建延迟到 `compute_dot_idea`（仅中心化模式）用 `tokio::fs::create_dir_all`。
- 写端点（`PUT /settings`、`PUT /settings/general`、`DELETE /projects/:id/config`、三个文件操作端点）必须 `check_csrf_and_host`。
- 配置持久化统一用 `load_for_update_async()`（不应用 `HEIMDALL_PORT` 环境变量覆盖）+ `save_atomic()`；保存失败必须返回 500，不静默吞错。
- `/settings` 与 `/settings/general` 的 read-modify-write 必须串行化（同一进程内静态异步 Mutex），避免并发 PUT 丢更新。
- 项目注销清理只允许删除 `<config_dir>/.idea/` **之下**的子目录；不得删除 `config_dir` 本身或 `.idea` 根；canonicalize 后须二次校验（防符号链接逃逸）。
- 文件操作端点保持归档前实现的安全边界：`..` 词法拦截 + canonicalize 语义拦截 + 拒绝项目根本身 + 保护 `.git`/`.idea`/`.hg`/`.svn` 不被删除。
- Rust 依赖保持 `tokio` `current_thread` flavor，不引入 `rt-multi-thread`。
- 前端 `client.js` 拦截器已返回 `response.data`，调用方不得再取 `res.data`。
- 不破坏现有 `/settings` 契约（`indexing` + `vcslog_show_in_editor`），`file-indexing-test.mjs`、`audit-sweep-test.mjs` 零改动。

# 决策

- **D1（设置 UI 落点）**：配置中心化复选框落在 `frontend/src/settings/SettingsDialog.vue`（新增 System Settings 页），而非恢复 `views/Settings.vue` 卡片。理由：用户确认；`main.js` 未 `app.use(router)` 使 `views/Settings.vue` 当前不可达，恢复到那里等于恢复死代码。`views/Settings.vue` 保持现状不动。
- **D2（端点统一方式）**：`/settings/general` 为权威端点（承载三个字段），`/settings` 保留为兼容端点（承载 `indexing` + `vcslog_show_in_editor`）。`GeneralSettings` 三个字段均为 `Option<T>`，PUT 采用部分更新（`None` 表示"不修改"），从根上消除"只改一项却把其他项重置为默认值"的丢更新缺陷。理由：用户确认；现有 `file-indexing-test.mjs` / `audit-sweep-test.mjs` 只调 `/settings`，零改动即可继续通过。
- **D3（文件操作端点）**：同一提交 `920cade` 删除的 `/projects/:id/file` 三个端点一并恢复。理由：用户确认；`frontend/src/App.vue` 仍在调用（`createFile`/`deleteFile`/`renameFile`），当前必然 404，是同一根因的直接受害者。
- **D4（恢复方式——移植而非重写）**：全部恢复项以 `920cade^` 的原始实现为基准移植，不重新设计。理由：原始实现已通过归档 change 的 R1-R4 四轮审计；重写会重新引入已修复缺陷。
- **D5（并发保护）**：恢复 `CONFIG_RW_LOCK`（`OnceLock<tokio::sync::Mutex<()>>`）+ `unique_tmp_path`（PID + 原子计数器）串行化并隔离并发写。理由：`920cade` 同时删除了这两处并发防护，当前两个 PUT 端点并发会丢更新或 rename 失败 500。
- **D6（前端清理调用参数）**：`frontend/src/api/index.js` 的 `deleteProjectConfig` 查询参数名由 `config_dir` 改为 `path`，与恢复后的后端契约一致。理由：后端 `DeleteConfigQuery` 只接受 `path`，`config_dir` 会被忽略导致 400。
- **D7（清理归属校验与 close 顺序）**：保留归档 R2-7/R3 的 `_id` 归属校验（项目仍在列表时 `path` 必须等于其 `dot_idea`），并保留"close 后凭 path 清理"契约（项目已不在列表时跳过归属校验）。理由：两轮审计确认此组合既不误删他项目配置，也支持 close→cleanup 的正常流程。
- **D8（E2E 新增资产）**：为三个文件操作端点新增 `frontend/tests/project-file-ops-test.mjs` 并接入两个 runner。理由：现有测试对这三个端点零覆盖（全仓 `grep` 无 `/projects/:id/file` 调用），仅恢复路由而无回归保护会重演同类丢失。
- **D9（测试基础设施并入本 change）**：用户明确要求把 4 项测试基础设施优化（进程隔离 / 文案断言 / runner 可达性 / 动态端口）并入本 change 交付。理由：用户决策；且这些缺陷直接阻塞本 change 的验证——全量 runner 在首个套件即中止，导致必须逐套件手跑。实施中按 AGENTS「同类模式扩散排查」把「URL 取项目 id」也一并纳入（同属审计 D-3 的测试侧后果）。

# 待解决问题

无阻塞项。三项用户决策（D1/D2/D3）已确认；其余为实现选择。

# 验证预期

- `cargo build --release`（后端）与 `npm run build`（前端）通过。
- `cargo test --release` 全部通过，含恢复的单元测试：
  - `AppConfig` 字段默认值 / TOML roundtrip / 缺失字段回退 / 类型错误降级。
  - `AppConfig::config_dir()` 默认路径 + `HEIMDALL_CONFIG_PATH` 隔离。
  - 并发 PUT 串行化（真并发，`std::thread::spawn` + 各自 current_thread runtime）+ `unique_tmp_path` 唯一性。
  - `AppState` 设置 getter/setter；`remove_project` 三种返回场景（默认模式 None / 中心化 Some / dot_idea None）。
  - `ProjectStoreDescriptor` 既有 8 个单测保持通过。
- `node --check` 校验全部改动的 `.mjs`。
- `frontend/tests/settings-general-test.mjs` 全部断言通过（该套件自 spawn 后端，临时 `HEIMDALL_CONFIG_PATH` + 专用端口）。
- `frontend/tests/project-file-ops-test.mjs` 全部断言通过。
- `frontend/tests/project-model-test.mjs` 的 `dot_idea` 断言通过（当前因 `dot_idea: None` 必红）。
- `scripts/run-verification.sh` 从首个套件起可贯穿执行（不再在 `e2e-smoke` 处中止）；本 change 相关套件（settings-general / project-file-ops / project-model / file-indexing / audit-sweep / vcslog-framework / ui-framework）全绿。
- 二进制与前端版本一致性校验通过（`githooks/pre-commit`）。

## 已知限制（不在本 change 范围）

- `tray-smoke-test.mjs` 的 `A4b 托盘额外开销 < 8MB` 在当前二进制上实测约 23.3MB。阈值为 v0.2.0 设定，后续多个 change（diff / vcslog / git-repo）的内存增长已超出。**不放宽阈值**——放宽会掩盖真实内存增长，应作为独立的内存预算议题处理。
- `PUT /api/vfs/:project_id/file` 的关键目录写入保护属 editor-framework 范围（实测可写 `.git/config` 触发命令执行），需独立 change 承接，见 §非目标。