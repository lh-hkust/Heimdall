## Requirement: centralize-config-restore 配置中心化语义恢复（T0: 3.2.4 回归修复）

为 Heimdall 恢复配置中心化机制（对齐 Rebased `NestedProjectStorePathManager`）：项目级配置可选择存储到全局配置目录（`<config_dir>/.idea/<project_key>/`）而非项目根目录的 `.idea/`。该机制由已归档 change `centralize-config` 交付，随后被 `920cade`（合入 file-indexing 归档成果）删除接线。本次只恢复接线与语义，不重新设计路径算法，并一并恢复同一提交删除的项目文件操作端点。

`backend/src/project/store.rs` 的 `ProjectStoreDescriptor` 与其 8 个单测在 `920cade` 中未被删除，本次直接复用。

### 本次恢复的现状基线

恢复前的代码状态（均为本次需修补的实际缺陷）：

- `AppConfig` 无 `store_project_settings_in_project_root` 字段，也无 `config_dir()` 方法。
- `AppConfig::save_atomic` 固定使用 `config.toml.tmp`，无并发写隔离。
- `AppState` 无 `store_project_settings_in_project_root` 内存值。
- `AppState::remove_project` 返回 `AppResult<()>`，`close_project` 返回体无 `orphaned_config_dir`。
- 4 处构造 `ProjectInfo` 的调用点全部硬编码 `dot_idea: None`（`open_project` / `init_repo` / `init_standalone` / `clone_repo`）。
- `GET/PUT /settings/general` 的 DTO 只有 `indexing` + `vcslog_show_in_editor`，无配置中心化字段。
- `DELETE /projects/:id/config` 路由与 handler 不存在。
- `/projects/:id/file`（create/delete）与 `/projects/:id/file/rename` 路由与 handler 不存在，但前端 `App.vue` 仍在调用。
- 前端 `deleteProjectConfig` 使用查询参数名 `config_dir`（后端期望 `path`）。
- 设置 UI 无配置中心化复选框；`views/Settings.vue` 因 `main.js` 未注册 router 而不可达，`SettingsDialog.vue` 才是可达入口。

### 两种存储模式

- **默认模式**（项目根存储）：`store_project_settings_in_project_root == true`（默认值）→ `dot_idea = <project_root>/.idea`
- **配置中心化模式**（全局存储）：`store_project_settings_in_project_root == false` → `dot_idea = <config_dir>/.idea/<project_key>`

`<config_dir>` 由 `AppConfig::config_dir()` 返回（`config_file_path().parent()`，尊重 `HEIMDALL_CONFIG_PATH`）。`<project_key>` 由既有 `config::project_key()` 计算（复用，不重新实现）。

### AppConfig 字段与 config_dir

- 新增字段 `store_project_settings_in_project_root: bool`，默认 `true`，加入 `Default` impl。
- 容器级 `#[serde(deny_unknown_fields, default)]` 保持不变；缺失字段回退默认值。
- 新增方法 `config_dir() -> PathBuf`：返回 `config_file_path().parent()`，无父目录时返回 `PathBuf::from(".")`。
- 并发写保护：`save_atomic` 与 `save_atomic_to` 共用 `unique_tmp_path()`（`<base>.<pid>.<counter>.tmp`），并用 `CONFIG_RW_LOCK`（`OnceLock<tokio::sync::Mutex<()>>`，公开 `config_rw_lock()`）串行化 API 层的 read-modify-write。

### AppState 内存设置

- 新增字段 `store_project_settings_in_project_root: Arc<std::sync::atomic::AtomicBool>`，从 `AppConfig` 初始化。
- 新增 `store_project_settings_in_project_root() -> bool`（SeqCst load）与 `set_store_project_settings_in_project_root(bool)`（SeqCst store）。
- `AppState::remove_project(id) -> AppResult<Option<PathBuf>>`：移除项目并返回清理候选目录；仅配置中心化模式且 `dot_idea` 为 `Some` 时返回该路径，默认模式恒返回 `None`（避免误删项目根 `.idea`）。

### dot_idea 计算与填充

`compute_dot_idea(state, project_root)` 为 async 辅助函数：

- 读取 `state.store_project_settings_in_project_root()` 与 `AppConfig::config_dir()`，调用 `ProjectStoreDescriptor::new`。
- 默认模式：直接返回 `Some(desc.dot_idea)`，**不创建**目录（由 IDEA 或后续配置写入负责）。
- 配置中心化模式：`tokio::fs::create_dir_all(&desc.dot_idea)`；成功返回 `Some`，失败记录 stderr 并返回 `None`（降级为内存临时配置，`open_project` 仍成功）。

4 处 `ProjectInfo` 构造点（`open_project` / `init_repo` / `init_standalone` / `clone_repo`）均调用 `compute_dot_idea` 填充 `dot_idea`。`init_repo` / `init_standalone` / `clone_repo` 须在 canonicalize 之后的路径上计算。

### 设置 API

- `GET /api/settings/general`：仅需 Host 校验（读端点无 CSRF）。返回 `{ store_project_settings_in_project_root, indexing, vcslog_show_in_editor }`。
- `PUT /api/settings/general`：需 `check_csrf_and_host`。请求体三个字段均为 `Option<T>`，语义为**部分更新**（`None` 表示不修改）。处理顺序：
  1. 更新 `AppState` 内存值（仅 `Some` 时）；
  2. 切换 `indexing` 从 false→true 时对已打开项目重新扫描（与 `/settings` 一致）；
  3. 持 `config_rw_lock()`，用 `AppConfig::load_for_update_async()` 读取现有配置（不应用 `HEIMDALL_PORT` 覆盖），按 `Some` 更新字段，`save_atomic()` 保存；
  4. 保存失败返回 HTTP 500（不静默吞错）；
  5. 返回更新后的三元组值。
- `PUT /api/settings`（兼容端点）：保持既有契约（`indexing` + `vcslog_show_in_editor`，`vcslog_show_in_editor` 由 serde default 回退 true）。同样持 `config_rw_lock()` + `load_for_update_async()` + 保存失败返回 500，且**不得**覆盖 `store_project_settings_in_project_root`。

### 项目注销清理 API 契约

- `DELETE /api/projects/:id` 返回 `{ "closed": true, "orphaned_config_dir": <path> | null }`，值来自 `remove_project`。
- `DELETE /api/projects/:id/config?path=<dot_idea>`：需 `check_csrf_and_host`。
  - `path` 查询参数必填，空则 400。
  - **归属校验**：当项目仍在最近列表时，`path` 必须等于该项目 `dot_idea`（`None` 时 400）；项目已不在列表时跳过（支持 close→cleanup 流程）。
  - **词法白名单**：`path` 必须以 `<config_dir>/.idea/` 开头，且不得等于 `<config_dir>/.idea` 或 `<config_dir>`，否则 400。
  - **语义白名单**：canonicalize 后须仍位于 canonicalize 的 `<config_dir>/.idea/` 之下，否则 400（防符号链接逃逸）。
  - 目录不存在（canonicalize 失败或 `NotFound`）时幂等返回 `{ "cleaned": false }` HTTP 200。
  - 删除成功返回 `{ "cleaned": true }`；其他 IO 错误返回 500。

### 设置 UI

配置中心化复选框落在**可达**的设置入口 `frontend/src/settings/SettingsDialog.vue`：

- 新增分组与页面（`System Settings`），页面内复选框带 `data-test="store-project-settings-in-project-root"`。
- 复选框旁显示 `Rebased setting` 徽标与 `Requires reload` 文案，并提供 Context help tooltip。
- 打开设置对话框时通过 `GET /api/settings/general` 拉取当前值填充（失败时回退 `true`），不得硬编码。
- 切换复选框后点击 Apply：调用 `PUT /api/settings/general`（仅传该字段），成功则显示 info 级提示"已打开项目需重新加载以应用新配置"；失败回滚 UI 状态并提示错误。
- `views/Settings.vue` 保持现状（不恢复该页的配置中心化卡片）。

### 项目文件操作 API

恢复三个端点（均需 `check_csrf_and_host`；项目不存在返回 404）：

- `POST /api/projects/:id/file`，请求体 `{ path, is_dir? }`：
  - `path` 为空 / `.` / `./` 返回 400。
  - 原始路径含 `..` 组件返回 400。
  - 因目标不存在无法 canonicalize，改用父目录 canonicalize 后校验位于项目根内，否则 400。
  - 目标已存在返回 400。
  - `is_dir=true` 时 `create_dir_all`；否则创建父目录后写入空文件。成功返回 `{ "created": true, "path": <原样 path> }`。
- `DELETE /api/projects/:id/file`，请求体 `{ path }`：
  - 词法 + 语义双重路径校验（`ensure_within_project`）。
  - `file_name` 属于 `.git` / `.idea` / `.hg` / `.svn` 返回 400。
  - 目标等于项目根返回 400。
  - 目标不存在返回 404。
  - 目录用 `remove_dir_all`，文件用 `remove_file`；成功返回 `{ "deleted": true, "path": <原样 path> }`。
- `POST /api/projects/:id/file/rename`，请求体 `{ old_path, new_name }`：
  - `old_path` 经 `ensure_within_project` 校验。
  - `new_name` 含 `/`、`\` 或等于 `..` 返回 400。
  - 目标已存在返回 400。
  - 成功返回 `{ "renamed": true, "old_path": <原样>, "new_name": <原样> }`。

### 已知限制与不变量

- `.idea` 等价目录内配置文件（`modules.toml` / `misc.toml` / `workspace.toml` / `vcs.toml` / `.heimdall-name`）的**实际读写**不在本次范围；本次仅恢复路径决策与目录创建。
- 配置中心化模式下打开已有旧 `.idea/` 的项目：`dot_idea` 重定向到全局路径，旧 `.idea/` 不读取、不迁移、不删除。
- 项目改名/移动后旧全局子目录残留，无自动清理；新位置生成新子目录。
- 跨设备不同步；应用范围是全局设置，不能按项目配置。
- `PUT /settings/general` 后已打开项目的 `dot_idea` 不立即变化，下次 `open_project` 生效。
- `project_key()` 算法与其全部单测保持不变。
- `ProjectStoreDescriptor::new` 纯计算，不执行 I/O。
- 不破坏 `/settings` 既有契约，`file-indexing-test.mjs` 与 `audit-sweep-test.mjs` 无需改动即可继续通过。

### Scenario: AppConfig 新增字段默认值为 true

Given `AppConfig::default()`
When 读取 `store_project_settings_in_project_root`
Then 值为 `true`

### Scenario: AppConfig 新字段 TOML 序列化往返保留

Given `AppConfig { store_project_settings_in_project_root: false, ..Default::default() }`
When 序列化为 TOML 再反序列化
Then `store_project_settings_in_project_root` 为 `false`

### Scenario: config.toml 缺失新字段时回退默认值

Given `config.toml` 仅包含 `port = 3000`
When 反序列化 `AppConfig`
Then `store_project_settings_in_project_root` 为 `true`

### Scenario: config.toml 新字段类型错误时整体降级

Given `config.toml` 包含 `store_project_settings_in_project_root = "yes"`（非 bool）
When 通过启动路径加载配置
Then `AppConfig` 整体解析失败并降级到 `Self::default()`（新字段为 `true`）

### Scenario: AppConfig::config_dir 返回配置目录

Given `HEIMDALL_CONFIG_PATH` 未设置
When 调用 `AppConfig::config_dir()`
Then 返回 `config_file_path()` 的父目录（`~/.heimdall/`）

### Scenario: AppConfig::config_dir 尊重环境变量隔离

Given `HEIMDALL_CONFIG_PATH=/tmp/test/config.toml`
When 调用 `AppConfig::config_dir()`
Then 返回 `/tmp/test/`

### Scenario: 并发写使用唯一临时文件

Given 连续两次调用 `unique_tmp_path` 处理同一路径
When 比较两次结果
Then 两个临时文件路径不相同（PID + 原子计数器后缀）

### Scenario: 并发 PUT 串行化不丢更新

Given 两个线程各自持有独立的 `current_thread` runtime
When 并发执行 `config_rw_lock()` 保护的 read-modify-write（一个改 `store_project_settings_in_project_root`，一个改 `port`）
Then 两者修改都保留在最终 `config.toml` 中

### Scenario: AppState 设置内存值可读写

Given `AppState` 由默认 `AppConfig` 构造
When 调用 `set_store_project_settings_in_project_root(false)` 后读取
Then 返回 `false`

### Scenario: remove_project 在默认模式返回 None

Given `store_project_settings_in_project_root == true` 且项目 `dot_idea` 为 `Some(<root>/.idea)`
When 调用 `remove_project`
Then 返回 `None`（不返回项目根 `.idea`，避免误删）

### Scenario: remove_project 在配置中心化模式返回 dot_idea

Given `store_project_settings_in_project_root == false` 且项目 `dot_idea` 为 `Some(<config_dir>/.idea/<key>)`
When 调用 `remove_project`
Then 返回 `Some(<config_dir>/.idea/<key>)`

### Scenario: remove_project 在降级场景返回 None

Given `store_project_settings_in_project_root == false` 且项目 `dot_idea` 为 `None`
When 调用 `remove_project`
Then 返回 `None`

### Scenario: remove_project 移除不存在的项目不报错

Given 最近列表中不存在该 id
When 调用 `remove_project`
Then 返回 `None` 且不报错

### Scenario: 默认模式下 dot_idea 指向项目根 .idea

Given `store_project_settings_in_project_root == true`
When `POST /api/projects` 打开项目
Then 返回的 `dot_idea` 等于 `<project_root>/.idea`
And 后端不创建该目录

### Scenario: 配置中心化模式下 dot_idea 指向全局子路径并自动创建

Given `store_project_settings_in_project_root == false`
When `POST /api/projects` 打开项目
Then 返回的 `dot_idea` 等于 `<config_dir>/.idea/<project_key>`
And 该目录在文件系统中存在

### Scenario: 配置中心化模式下项目根不产生 .idea 目录

Given `store_project_settings_in_project_root == false`
When `POST /api/projects` 打开新项目
Then `<project_root>/.idea` 不存在

### Scenario: 全局子目录创建失败降级为内存临时配置

Given `store_project_settings_in_project_root == false` 且目标全局子目录无法创建（父路径为普通文件）
When `POST /api/projects` 打开项目
Then 接口仍返回 200
And 返回的 `dot_idea` 为 `null`

### Scenario: init 与 clone 调用点同样填充 dot_idea

Given `store_project_settings_in_project_root == true`
When 调用 `POST /api/repos/:id/init`、`POST /api/git/init` 或 `POST /api/repos/clone`
Then 写入最近列表的项目记录中 `dot_idea` 不为 `None`

### Scenario: 配置中心化模式打开已有 .idea 的项目不迁移不删除

Given `store_project_settings_in_project_root == false` 且项目根已存在旧 `.idea/`
When 打开该项目
Then `ProjectInfo.dot_idea` 指向全局子路径
And 项目根旧 `.idea/` 仍存在且内容未被改动

### Scenario: 项目移动后旧全局子目录残留

Given 项目 A 的全局子目录为 `<config_dir>/.idea/path_A`
When 移动项目目录后重新打开
Then 新位置生成 `<config_dir>/.idea/path_new`
And 旧目录 `<config_dir>/.idea/path_A` 仍存在

### Scenario: GET settings/general 返回三个字段

Given 应用已启动且三个设置项均为默认值
When 调用 `GET /api/settings/general`，仅带合法 Host 头
Then 返回 HTTP 200
And 响应体包含 `store_project_settings_in_project_root`、`indexing`、`vcslog_show_in_editor`

### Scenario: PUT settings/general 部分更新不重置其他字段

Given `indexing == true`、`vcslog_show_in_editor == true`、`store_project_settings_in_project_root == true`
When 调用 `PUT /api/settings/general` 仅传 `{ "store_project_settings_in_project_root": false }`
Then 返回 HTTP 200 且该字段为 `false`
And `indexing` 仍为 `true`
And `vcslog_show_in_editor` 仍为 `true`
And `config.toml` 持久化该字段为 `false`

### Scenario: PUT settings/general CSRF 失败返回 403

Given 应用已启动
When 调用 `PUT /api/settings/general` 缺失或错误 CSRF 头
Then 返回 HTTP 403

### Scenario: PUT settings/general 类型非法返回 400

Given 应用已启动
When 调用 `PUT /api/settings/general` 传 `{ "store_project_settings_in_project_root": "not_a_bool" }`
Then 返回 HTTP 400

### Scenario: PUT settings/general 保存失败返回 500

Given `config.toml` 所在目录不可写
When 调用 `PUT /api/settings/general` 传入合法请求体
Then 返回 HTTP 500

### Scenario: PUT settings 兼容端点不覆盖新字段

Given `store_project_settings_in_project_root == false`
When 调用 `PUT /api/settings` 仅传 `{ "indexing": false }`
Then 返回 HTTP 200
And `config.toml` 中 `store_project_settings_in_project_root` 仍为 `false`
And `config.toml` 中 `indexing` 为 `false`

### Scenario: 两个 PUT 端点均不泄漏 HEIMDALL_PORT

Given `config.toml` 中 `port = 4651` 且环境变量 `HEIMDALL_PORT=4652`
When 调用 `PUT /api/settings/general` 或 `PUT /api/settings`
Then `config.toml` 中 `port` 仍为 `4651`

### Scenario: 默认模式 close 返回 orphaned_config_dir 为 null

Given `store_project_settings_in_project_root == true` 且项目已打开
When 调用 `DELETE /api/projects/:id`
Then 返回 `{ "closed": true, "orphaned_config_dir": null }`

### Scenario: 配置中心化模式 close 返回 orphaned_config_dir

Given `store_project_settings_in_project_root == false` 且项目已打开
When 调用 `DELETE /api/projects/:id`
Then 返回的 `orphaned_config_dir` 等于该项目的 `dot_idea`

### Scenario: DELETE config 清理全局子目录

Given 配置中心化模式项目已 close 且 `orphaned_config_dir` 为 `<config_dir>/.idea/<key>`
When 调用 `DELETE /api/projects/:id/config?path=<该路径>` 带 CSRF
Then 返回 HTTP 200 且 `{ "cleaned": true }`
And 该目录被删除

### Scenario: DELETE config 幂等

Given 全局子目录已被删除
When 再次调用 `DELETE /api/projects/:id/config?path=<同一路径>`
Then 返回 HTTP 200 且 `{ "cleaned": false }`

### Scenario: DELETE config 拒绝白名单外路径

Given 应用已启动
When 分别以 `<config_dir>`、`<config_dir>/.idea`、默认模式的项目根 `.idea`、任意无关目录、含符号链接逃逸的路径作为 `path`
Then 均返回 HTTP 400 且不删除任何目录

### Scenario: DELETE config 归属校验

Given 项目仍在最近列表中且其 `dot_idea` 为 P
When 以 `path=Q`（Q ≠ P 但合法位于 `<config_dir>/.idea/` 下）调用
Then 返回 HTTP 400
When 以 `path=P` 调用
Then 通过归属校验并返回 HTTP 200

### Scenario: DELETE config 缺 CSRF 返回 403

Given 应用已启动
When 调用 `DELETE /api/projects/:id/config` 无 CSRF 头
Then 返回 HTTP 403

### Scenario: 设置对话框显示配置中心化复选框

Given 设置对话框已打开并选择 System Settings 页
When 检查 DOM
Then 存在 `[data-test="store-project-settings-in-project-root"]`
And 存在 `Rebased setting` 徽标与 `Requires reload` 文案

### Scenario: 设置对话框复选框初值来自后端

Given 后端 `store_project_settings_in_project_root == false`
When 打开设置对话框
Then 复选框为未勾选状态

### Scenario: 切换后 Apply 提示重新加载

Given 用户在设置对话框切换了配置中心化复选框
When 点击 Apply
Then 出现 info 级提示，文本包含"重新加载"
And `PUT /api/settings/general` 返回 200

### Scenario: 创建文件与目录

Given 项目已打开且 CSRF 有效
When `POST /api/projects/:id/file` 传 `{ "path": "a.txt" }`
Then 返回 `{ "created": true }` 且项目根下存在 `a.txt`
When 传 `{ "path": "sub/dir", "is_dir": true }`
Then 创建目录 `sub/dir`

### Scenario: 创建文件拒绝越界与重复

Given 项目已打开
When `POST /api/projects/:id/file` 分别传 `{ "path": "" }`、`{ "path": "." }`、`{ "path": "../outside.txt" }`、已存在的路径
Then 均返回 HTTP 400

### Scenario: 删除文件与目录

Given 项目根内存在文件 `a.txt` 与目录 `tmpdir/`
When `DELETE /api/projects/:id/file` 传 `{ "path": "a.txt" }` 与 `{ "path": "tmpdir" }`
Then 均返回 `{ "deleted": true }` 且目标被删除

### Scenario: 删除拒绝关键目录与越界

Given 项目已打开且存在 `.git`
When `DELETE /api/projects/:id/file` 传 `{ "path": ".git" }`、`{ "path": "." }`、`{ "path": "../outside" }`、不存在的路径
Then 前三者返回 HTTP 400，不存在者返回 HTTP 404

### Scenario: 重命名文件

Given 项目根内存在 `old.txt`
When `POST /api/projects/:id/file/rename` 传 `{ "old_path": "old.txt", "new_name": "new.txt" }`
Then 返回 `{ "renamed": true }` 且 `new.txt` 存在、`old.txt` 不存在

### Scenario: 重命名拒绝非法新名称

Given 项目根内存在 `old.txt`
When `new_name` 分别为 `a/b`、`a\b`、`..`、已存在的 `existing.txt`
Then 均返回 HTTP 400

### Scenario: 文件操作端点需 CSRF 且项目不存在返回 404

Given 应用已启动但无该项目
When 三个文件操作端点缺 CSRF 调用
Then 返回 HTTP 403
When 三个文件操作端点带 CSRF 但项目 id 不存在
Then 返回 HTTP 404

### Scenario: settings-general E2E 全绿并纳入回归入口

Given 重新构建的 release 二进制
When 运行 `frontend/tests/settings-general-test.mjs`
Then 0 failed
And `scripts/run-verification.sh` 与 `scripts/run-verification.ps1` 均包含该套件

### Scenario: 项目文件操作 E2E 覆盖三个端点

Given 重新构建的 release 二进制与运行中的共享后端
When 运行 `frontend/tests/project-file-ops-test.mjs`
Then 覆盖创建、删除、重命名、越界拒绝、关键目录保护、CSRF、404 场景
And 两个 runner 均包含该套件