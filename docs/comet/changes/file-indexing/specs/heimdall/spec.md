## Requirement: file-indexing 文件索引（3.2.3）

为 Heimdall 实现文件索引机制，支持全文搜索与文件名搜索，并保留 Rebased 独有的"禁用文件索引"选项及其退化行为。索引可被禁用，禁用后 Git 功能完整可用、文件名搜索仍可用、符号搜索失效。

### Scenario: 索引禁用模式——跳过扫描 + VFS 刷新仍执行

Given 用户在设置中取消勾选 "Enable indexing files for search"（`indexing=false`），When 用户打开项目，Then 不启动索引扫描（无进度条文案），且 VFS watcher 启动（`start_watcher` 被调用），且文件名搜索仍可用，且 Git 变更列表正常显示。

### Scenario: 索引禁用时 VFS REST 端点可用

Given `indexing=false` 且打开项目，When 前端调用 `GET /api/vfs/:project_id/tree`，Then 返回 `{ "entries": [...] }` 格式的文件树；When 前端调用 `GET /api/vfs/:project_id/file?path=<relative>`，Then 返回文件内容与元数据（`VirtualFileContent` 裸结构）；When 前端调用 `POST /api/vfs/:project_id/refresh`，Then 返回 `{ "refreshed": true }`。

### Scenario: 索引禁用时 Git 功能完整

Given `indexing=false`，When 用户执行 Git 操作，Then Git status / diff / commit / log / blame / annotate 均正常工作，且 Editor Gutter Line Diff 正常显示。

### Scenario: VFS watcher 生命周期接线

Given 用户打开项目，When `open_project` 被调用，Then `start_watcher` 被调用（best-effort，失败不阻塞项目打开）；When 用户关闭项目（`close_project`），Then `stop_watcher` 被调用（在 `remove_project` 之前），且 Windows 上项目根目录可被删除（watcher 已释放文件句柄）。

### Scenario: VFS REST 端点路径遍历防护

Given 已打开项目，When 前端调用 `GET /api/vfs/:project_id/file?path=../../etc/passwd`，Then 返回 400；When 前端调用 `GET /api/vfs/unknown-project-id/tree`，Then 返回 404。

### Scenario: 文件名搜索始终可用

Given 无论 `indexing=true` 或 `false`，When 前端调用 `GET /api/search/filename?project_id=<id>&q=<query>`，Then 基于 VFS 文件树遍历返回匹配文件，且支持大小写不敏感子串模糊匹配。

### Scenario: 设置 UI——索引开关

Given 用户打开设置页面，When 用户看到 "Enable indexing files for search" 复选框，Then 复选框旁显示 Context Help tooltip（文案 "Disable this if Heimdall is causing performance issues when indexing..."），且复选框旁显示 "Rebased setting" 灰徽与 "NEW" 蓝徽（使用 el-tag 实现），且切换后即时生效（PUT `/api/settings` 更新配置，无需重启）。

### Scenario: 设置切换对已打开项目的影响

Given 项目已打开且 `indexing=true` 且扫描进行中，When 用户在设置中切换 `indexing=false`，Then 正在进行的扫描被取消（cancel flag 置位），且该项目的索引数据被清空，且后续 watcher 事件不再触发索引增量更新（但 VFS 缓存仍维护，Git 功能不受影响）。

### Scenario: close_project 取消扫描 + 清理索引

Given 项目已打开且 `indexing=true` 且扫描进行中，When 用户关闭项目，Then 扫描任务被取消（cancel flag 置位 + 等待退出带 5s 超时），且该项目的全部 trigram 索引项被清空，且无扫描任务泄漏。

### Scenario: 重复打开同一项目不重复扫描

Given 项目 A 已打开且扫描进行中，When 用户再次打开项目 A（刷新页面/重新点开），Then 不启动第二个扫描任务（`start_scan` 幂等），且返回已有扫描进度。

### Scenario: 全文搜索——索引启用时快速（可后置）

Given `indexing=true` 且索引扫描完成，When 前端调用 `GET /api/search/content?project_id=<id>&q=<query>`，Then 基于 trigram 索引返回结果，且返回匹配文件路径、匹配行号、匹配行内容片段（不跳转到文件查看器，结果项内嵌展示匹配行）。

### Scenario: 全文搜索——索引禁用时退化为遍历（可后置）

Given `indexing=false`，When 前端调用 `GET /api/search/content?project_id=<id>&q=<query>`，Then 全文搜索退化为遍历 VFS 文件树逐文件搜索，速度慢但结果不丢失，且搜索结果展示匹配行内容片段。

### 索引禁用选项

对齐 Rebased `GeneralSettings.indexing`，在 `AppConfig` 新增 `indexing: bool` 字段。

- **字段名**：`AppConfig.indexing`
- **默认值**：`true`（沿用 Rebased 默认启用索引，`Default` impl 显式设 `true`，勿依赖 `bool::default()`=false）
- **持久化**：`~/.heimdall/config.toml`（现有配置文件，不新增文件）
- **切换需重启**：否（设置 UI 即时生效）
- **`deny_unknown_fields` 兼容**：`AppConfig` 已有 `#[serde(default)]`，新增字段缺失时回退默认值 `true`。

### 索引禁用时的退化行为

索引禁用时（`indexing == false`）：

- **跳过**索引扫描启动日志。
- **跳过**进度条文案设置。
- **跳过**索引清除检查。
- **跳过**扫描主体（trigram 索引全量扫描）。
- **仍然**调度 VFS 初始刷新（`start_watcher`），否则文件状态跟踪会卡住等待永不发起的扫描。

关键点：索引禁用时，整个扫描主体被跳过，但 VFS 初始刷新仍执行。

### 扫描与 VFS 刷新的解耦

`open_project` 处理器中：

1. **无论 `indexing` 值如何**，都调用 `vfs.start_watcher(&root)`（VFS 初始刷新）。
2. **仅当 `indexing == true`** 时，额外启动异步索引扫描任务（`tokio::spawn`）。
3. `close_project` 处理器中：先 `read_projects` 查 path → `stop_watcher` → `indexing_service.cancel_and_clear` → `remove_project`。

### VFS REST API 端点接线

现有 VFS 模块（`backend/src/vfs/mod.rs`）已实现 `find_file`、`list`、`collect_tree`、`read_file_content`、`refresh`、`refresh_all` 等能力，但未接线到 REST 路由。新增以下端点：

- `GET /api/vfs/:project_id/tree`——返回项目文件树（`collect_tree`，默认深度 1，最大 5，`?depth=` 参数控制）。响应结构 `{ "entries": [{ name, path, is_dir, size, mtime }] }`（以 `vfs-test.mjs` 断言为契约）。
- `GET /api/vfs/:project_id/file?path=<relative>`——返回文件内容与元数据（`read_file_content`）。响应结构为 `VirtualFileContent` 裸结构（`{ path, metadata, content, encoding }`）。
- `POST /api/vfs/:project_id/refresh?path=<relative>`——强制刷新单个文件缓存（`refresh`）。
- `POST /api/vfs/:project_id/refresh`（无 path 参数）——刷新整个项目缓存（`refresh_all`）。响应结构 `{ "refreshed": true }`。

路径遍历防护：`..` 返回 400。未打开的 `project_id` 返回 404。

VFS 端点 handler 通过 `resolve_vfs_root(state, &project_id)` 查 `read_projects` 获取 `project_root`（复用 `resolve_repo_root` 模式，但不强制 `.git` 存在——VFS 支持非 Git 目录）。

### VFS Watcher 生命周期接线

- `open_project`：调用 `vfs.start_watcher(&root)`（best-effort，失败记录 stderr 不阻塞项目打开）。
- `close_project`：先 `read_projects` 查 path → `vfs.stop_watcher(&root)`（best-effort）→ `indexing_service.cancel_and_clear(&project_key)` → `remove_project`。

### IndexingService 与 AppState 集成

`AppState` 新增 `pub indexing_service: Arc<IndexingService>` 字段，在 `new_with_config` 中构造，与 `vfs`、`git_executor` 同级。

- **IndexingService** 持有 `HashMap<project_key, ScanHandle>`，`ScanHandle` 含 `cancel: Arc<AtomicBool>` + 进度计数器。
- **命名空间**：IndexingService 统一用 `project_key`（与 VFS 缓存键对齐），搜索端点内部通过 `read_projects()` 反查 path 再 `project_key()` 做 `project_id → project_key` 映射。
- **扫描去重**：`start_scan(project_key)` 幂等，已有扫描在运行则返回已有进度，不启动新任务。
- **扫描取消**：`close_project` 调用 `cancel_and_clear(&project_key)`：置位 cancel flag + 等待任务退出（带 5s 超时）+ 删除该项目的全部 trigram 索引项。
- **设置切换**：`set_enabled(false)` 取消所有正在进行的扫描 + 清空所有项目索引 + 停止增量更新（但 VFS watcher 不停，VFS 缓存仍维护）。

### Trigram 索引机制

引入 trigram 索引用于全文搜索，对齐上游 IntelliJ trigram 方案。

- **索引结构**：`HashMap<Trigram, Vec<u32>>`（Trigram 为 3 字节序列，值为文件路径 ID 列表），文件路径用 u32 索引到独立路径表（减少 String 重复存储）。
- **Trigram 提取**：对文件内容按 UTF-8 字节做 3 字节滑动窗口。文件内容不足 3 字节时不索引。
- **索引存储**：内存 `HashMap`，不写磁盘（对齐低资源目标，重启后重建）。
- **索引容量硬上限**：索引内存超过 200MB 或文件数超过 20,000 时自动停止扫描 + 标记 dirty + 日志警告。
- **索引模块**：`backend/src/indexing/mod.rs`，包含 `TrigramIndex`、`IndexingService`。

### 索引扫描

- **触发时机**：`open_project` 且 `indexing == true` 时，`tokio::spawn` 异步全量扫描。
- **扫描过程**：遍历 VFS 文件树（排除 `DEFAULT_EXCLUDED_DIRS`），逐文件读取内容提取 trigram，写入索引。
- **IO 模型**：**必须使用 `tokio::fs::read`（异步 IO）**，禁止使用 `std::fs::read`（同步阻塞会冻结 current_thread reactor）。每文件读取后 `tokio::task::yield_now` 让出控制权。
- **大文件处理**：>1MB 文件跳过索引（记录日志），全文搜索时对跳过的大文件退化为遍历搜索。
- **进度报告**：通过 `AppState` 共享 `AtomicU32` 进度计数器（文件数语义），前端轮询 `GET /api/indexing/progress` 获取进度。响应结构 `{ "scanned": u32, "total": u32, "done": bool, "cancelled": bool }`。扫描期间进度端点响应延迟须 < 100ms（证明 reactor 未被饿死）。
- **可取消**：扫描任务检查 `AtomicBool` 取消标志，`close_project` 或设置切换时置位取消。
- **文件删除处理**：扫描中文件被删除 → 跳过（不报错、不写入索引），与 VFS `list` 的 best-effort 语义对齐。

### 索引增量更新

- **触发机制**：VFS watcher 事件（文件创建/修改/删除）触发索引增量更新。
- **解耦方式**：VFS debounce 任务通过 `tokio::sync::mpsc` 把变更事件投递给 indexing 模块的独立任务，避免 VFS 依赖 indexing 模块（循环依赖）。
- **增量更新**：文件 modify 时，先删除该文件全部旧 trigram 项，再重新提取写入。rename 事件：旧路径 trigram 项全部删除 + 新路径重新索引。
- **事件风暴保护**：单次 debounce 窗口内变更文件数 > 100 时放弃增量更新，标记 dirty，触发一次全量重建（后台异步执行）。
- **失败降级**：增量更新失败时标记索引为脏（`dirty: AtomicBool`），下次 `open_project` 时全量重建。

### 文件搜索

#### 文件名搜索

- **端点**：`GET /api/search/filename?project_id=<id>&q=<query>`
- **不依赖索引**：基于 VFS 文件树遍历（`collect_tree` 深度 5），模糊匹配文件名。
- **始终可用**：无论 `indexing` 值如何。
- **匹配策略**：大小写不敏感子串匹配，返回匹配文件路径列表。
- **性能**：遍历文件树（已缓存的 VFS 元数据），大仓库可能较慢，前端显示加载状态。

#### 全文搜索（可后置）

- **端点**：`GET /api/search/content?project_id=<id>&q=<query>`
- **索引启用时**：基于 trigram 索引快速定位包含查询 trigram 的文件，再逐文件验证匹配行。返回匹配文件路径、匹配行号、匹配行内容片段。
- **索引禁用时**：退化为遍历 VFS 文件树逐文件读取搜索。速度慢但结果不丢失。
- **搜索结果**：列表形式展示，结果项内嵌展示匹配行内容片段（不跳转到文件查看器，文件查看器后置到 3.2.2 编辑器阶段）。
- **排除规则**：排除 `DEFAULT_EXCLUDED_DIRS` 目录和二进制文件。

### 扫描排除列表

单一来源常量 `DEFAULT_EXCLUDED_DIRS`，扫描和搜索共用，覆盖主流语言构建产物：`.git`、`node_modules`、`target`、`dist`、`build`、`.gradle`、`__pycache__`、`.venv`、`.idea`、`.vscode`。

### Analyzing Banner（已从验收移除——R2 审查后后置到后续 UI 完善 change）

- **索引启用时**：扫描期间在 topbar 下方、diff-area 上方显示 `el-alert`（type=info，不可关闭，带进度百分比 + 取消按钮），扫描完成后自动消失。
- **索引禁用时**：不显示 Analyzing Banner。

### 设置 UI

在 `Settings.vue` 的"基础设置"卡片中新增索引开关：

- **复选框**："Enable indexing files for search"，绑定 `Settings.indexing`。
- **徽标**：复选框旁显示 "Rebased setting" 灰徽与 "NEW" 蓝徽（使用 el-tag 临时实现，3.2.1 UI 框架交付可复用 Badge 组件后迁移）。
- **Context Help**：tooltip 文案 "Disable this if Heimdall is causing performance issues when indexing. Useful if you use a separate IDE and don't need Heimdall's search features."
- **即时生效**：切换后 PUT `/api/settings` 更新配置，无需重启。

### Settings REST 端点

新建 `Settings` 结构（仅含运行时可改字段 `indexing: bool`），与 `AppConfig`（启动配置）分离。

- `GET /api/settings`——返回 `Settings`（仅 `indexing`），不返回 port 等启动配置。
- `PUT /api/settings`——更新 `Settings` 字段并持久化到 `config.toml`。不接受 port 等启动配置。
- **`indexing` 变更对已打开项目的影响**：true→false 取消所有正在进行的扫描 + 清空所有项目索引 + 停止增量更新（但 VFS watcher 不停）；false→true 不追溯（下次 `open_project` 时启用）。

### 降级功能与可用功能对照

| 功能 | 是否依赖索引 | 禁用索引后的表现 |
|------|------------|----------------|
| 全文搜索（Find in Files） | 部分依赖 | 退化为遍历搜索（慢），结果不丢失 |
| 文件名搜索（快速） | 不依赖 | 仍可用（基于 VFS） |
| Git Log 搜索 | 不依赖 | 仍可用（基于 `git log`） |
| Annotate / Blame | 不依赖 | 仍可用（基于 `git blame`） |
| Editor Gutter Line Diff | 不依赖 | 仍可用（基于 VCS diff） |
| 文件状态跟踪 | 不依赖 | 仍可用（基于 VFS + VCS） |
| VCS 变更列表 | 不依赖 | 仍可用（基于 Git） |
| 符号搜索 | 依赖 | 失效（无符号索引；Heimdall 无 Symbols tab，无降级提示展示位置） |
