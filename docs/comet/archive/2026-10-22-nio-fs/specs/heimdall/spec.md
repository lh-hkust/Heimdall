## Requirement: nio-fs 虚拟文件系统（T0: 3.1.3）

为 Heimdall backend 建立虚拟文件系统（VFS）基础设施，使后续阶段（3.1.2 项目模型、3.2.x 编辑器/索引、3.3.x Git 变更跟踪）能在统一文件视图上并行开发。本次为 T0 阶段 3.1.3，仅交付 VFS 核心抽象（VirtualFile/VirtualFileSystem）、文件状态缓存（FileStateCache + TTL）、文件变更监听（notify + 250ms 去抖动）、最小可用 REST API 与生命周期集成；不实现全文索引、文件类型识别、TextMate 高亮（属后续阶段）。

### VFS 抽象

引入 `VirtualFile` 抽象（封装路径、相对路径、元数据），`VirtualFileSystem` 为入口**结构**（持有 `cache: Arc<FileStateCache>`、`watchers: Mutex<HashMap<String, WatcherHandle>>`、`cache_ttl: Duration`——`project_root`/`project_key` 为**方法参数**而非结构体字段，支持单实例多项目共享一个 VFS）。VFS 通过 `crate::config::project_key(project_root)` 算法计算缓存键命名空间（沿用 config-bootstrap 已交付实现，不引入新算法）。

- **VirtualFile 字段**：`absolute_path: PathBuf`、`relative_path: PathBuf`（相对 `project_root`）、`metadata: FileMetadata`。
- **FileMetadata 字段**：`mtime: SystemTime`、`size: u64`、`is_dir: bool`、`is_symlink: bool`、`content_hash: Option<String>`（默认 `None`，本次不计算内容 hash）。
- **VirtualFileSystem 接口**：
  - `find_file(&self, project_root: &Path, relative_path: &Path) -> AppResult<Option<VirtualFile>>`：从缓存或磁盘读取单个文件元数据；不存在返回 `Ok(None)`，不报错。
  - `list(&self, project_root: &Path, dir_relative_path: &Path) -> AppResult<Vec<VirtualFile>>`：列出目录直接子项；按目录在前/文件在后、名称不区分大小写排序；不存在或非目录返回 `Err`。
  - `refresh(&self, project_root: &Path, relative_path: &Path) -> AppResult<()>`：强制刷新单个文件的缓存。
  - `refresh_all(&self, project_root: &Path) -> AppResult<()>`：强制刷新整个项目所有缓存项。
  - `start_watcher(self: &Arc<Self>, project_root: &Path) -> AppResult<()>`：启动 notify 递归监听器（按 `project_key(project_root)` 注册）。
  - `stop_watcher(&self, project_root: &Path) -> AppResult<()>`：停止并清理监听器。
- **AppState 集成**：`AppState` 新增 `vfs: Arc<VirtualFileSystem>`，在 startup 阶段构造（不预加载项目）；shutdown 阶段**并行**停止所有监听器并清空缓存。

### 文件变更监听

基于 `notify = "6"` crate 启动项目根递归监听。监听器在独立 `std::thread::spawn` 中运行 notify 事件循环（避免阻塞 tokio current_thread runtime），通过 `tokio::sync::mpsc::unbounded_channel` 投递事件到 tokio runtime；tokio 任务消费事件做 250ms 去抖动后使对应缓存项失效（标记为「待刷新」，下次 `find_file`/`list` 时重新从磁盘读取）。

- **去抖动策略**：250ms coalesce 窗口——同路径多次事件合并为一次缓存失效；窗口外（>300ms 间隔）的多次写入触发多次失效。用 `tokio::time::sleep` + `HashMap<PathBuf, Instant>` 跟踪待触发路径。
- **监听器取消**：每个项目的监听器持有 `JoinHandle<()>` + 共享 `AtomicBool` shutdown flag + `PollWatcher`；shutdown 时置位 flag + drop watcher 唤醒监听线程退出 + `JoinHandle::join` 等待退出（超时上限 5s）；监听器 drop 后不再持有项目目录的文件句柄（Windows 上可删除/重命名目录）。**并行 shutdown**：`shutdown_all` 用 `std::thread::scope` 并行 join 所有监听器——N 个监听器总耗时 ≈ max(5s) 而非 5s×N，不冲突 lifecycle HOOK_TIMEOUT_SECS=10s。
- **事件去抖动**：notify 原始事件（Create/Modify/Remove/Rename）转换为内部 `VfsEvent { path: PathBuf, kind: VfsEventKind }`；250ms 窗口内同 path 的多次事件合并为最后一次的 kind；窗口结束后调用 `cache.invalidate(project_key, path)`（路径经 `normalize_rel` 归一化为 `/`——Windows notify 事件 `\` 与前端 `/` 命中同一缓存键）。

### 文件状态缓存

`FileStateCache` 用 `Mutex<HashMap<(String, PathBuf), FileCacheEntry>>` 实现（`Mutex` 而非 `RwLock`——current_thread runtime 下竞争可忽略，写多读少场景 Mutex 更简单；Mutex poison 用 `unwrap_or_else(|p| p.into_inner())` 恢复而非传播 panic）。缓存键为 `(project_key, normalized_relative_path)`（`normalize_rel` 统一分隔符为 `/`），缓存项为 `FileCacheEntry { metadata: FileMetadata, cached_at: Instant, last_access: Instant }`。

- **TTL**：默认 5 秒（VFS 模块常量 `DEFAULT_VFS_CACHE_TTL_SECS = 5`，不放入 AppConfig——保持配置面最小化）；TTL 内缓存命中直接返回，TTL 外重新从磁盘读取并回填。
- **容量上限**：`DEFAULT_VFS_CACHE_MAX_ENTRIES = 50000`——超过时按 `last_access` LRU 淘汰最旧条目，防止大仓库（Linux kernel 级数万文件）无界增长 OOM。
- **disk_reads 计数**：`FileStateCache` 持有 `AtomicU64 disk_reads`，`find_file`/`list`/`collect_tree` 未命中从磁盘读取时递增——供单元测试区分「缓存命中」与「磁盘读取」（V6 断言加强）。
- **失效模式**：
  - TTL 过期：下次访问时重新读取并回填。
  - 监听器事件触发：立即标记失效（移除缓存项），下次访问时重新读取。
  - `refresh(path)`/`refresh_all()`：强制移除对应缓存项，下次访问时重新读取。

### VFS REST API

新增端点（与既有 `/api/fs/*`、`/api/repos/*` 平级）：
- `GET /api/vfs/:project_id/tree?depth=N`：返回项目根下文件树，`depth` 默认 1（只列直接子项）；响应 JSON `{ "project_id": "<id>", "path": "<root>", "entries": [VirtualFile] }`；对未打开的 `project_id` 返回 404；`depth` 上限 5 防止爆炸；对路径遍历攻击（`?path=../../`）返回 400。
- `GET /api/vfs/:project_id/file?path=<relative>`：返回文件元数据 + 内容（小文件 ≤1MB 直接返回内容，大文件返回 413 提示用 `/raw`）；响应 JSON `{ "path": "<relative>", "metadata": FileMetadata, "content": "<base64 or text>" }`；对未打开的 `project_id` 返回 404；对路径遍历攻击返回 400。
- `POST /api/vfs/:project_id/refresh`：强制刷新整个项目缓存；返回 200 + `{ "refreshed": true }`。

所有 VFS 端点：
- GET 读端点（tree/file）复用 `check_host`（防 DNS rebinding）；POST 写端点（refresh）复用 `check_csrf_and_host`（CSRF + Host——与既有 `/api/repos/*` 写端点一致）。
- 复用 `ensure_within(project_root, candidate)` 路径遍历保护（main.rs 既有工具函数）。
- 复用 `project_id` 查找逻辑（从 `AppState::read_projects` 查找 `ProjectInfo`，复用既有 `project_id` 算法）。

### 生命周期集成

- **startup 阶段**：`AppState::new_with_config` 构造 `VirtualFileSystem::new()`（空缓存，无监听器）；通过 `hooks.register_shutdown_hook` 注册 VFS shutdown 钩子（停止所有监听器 + 清空缓存）。
- **项目打开**：在 `/api/projects` POST 打开项目时，调用 `vfs.start_watcher(project_root, project_key)` 启动监听器（best-effort，失败记录 stderr 不阻塞项目打开）。
- **项目关闭**：在 `/api/projects/:id` DELETE 关闭项目时，调用 `vfs.stop_watcher(project_key)` 停止监听器。
- **shutdown 阶段**：shutdown 钩子执行时停止所有监听器并清空缓存。

**保留的不变量**：
- 端口默认 2652、`HEIMDALL_PORT` 环境变量覆盖优先级不变。
- `HEIMDALL_TEST` 与 `--no-browser` 行为不变。
- Windows 单例互斥（2652..=2699 端口探测）行为不变。
- Windows 托盘（独立 OS 线程 + AtomicBool 退出信号）行为不变。
- 最近项目持久化（`~/.heimdall/projects.json`，默认 MAX_RECENT_PROJECTS=20，原子写）行为不变。
- CSRF token（32 字符十六进制）、CSRF header 名 `x-heimdall-csrf` 不变。
- API_PREFIX=/api、MAX_BODY_SIZE 行为不变。
- `internal subcommand`（`_heimdall-seq-editor`、`_heimdall-msg-editor`）行为不变。
- `tokio current_thread` flavor 不变（notify 在独立 `std::thread` 里跑事件循环）。
- `profile.release` 体积优化配置不变；`notify = "6"` 新增依赖后 release 二进制体积增量 ≤ 500KB。
- 既有 `/api/fs/browse`、`/api/fs/drives`、`/api/fs/canonical` 行为不变（VFS 是叠加层）。

### Scenario: VirtualFile 元数据加载——存在文件
Given 应用启动且已打开一个项目（project_root 指向临时目录，含 `README.md`）
When 调用 `VirtualFileSystem::find_file(project_root, Path::new("README.md"))`
Then 返回 `Ok(Some(VirtualFile))` 且 absolute_path 为 `<project_root>/README.md` 且 relative_path 为 `README.md` 且 metadata.is_dir 为 false 且 metadata.size > 0

### Scenario: VirtualFile 元数据加载——不存在文件
Given 应用启动且已打开一个项目
When 调用 `VirtualFileSystem::find_file(project_root, Path::new("nonexistent.txt"))`
Then 返回 `Ok(None)`（不报错）

### Scenario: VirtualFileSystem list——目录子项
Given 应用启动且已打开一个项目（project_root 含子目录 `src/` 和文件 `README.md`）
When 调用 `VirtualFileSystem::list(project_root, Path::new(""))`（项目根）
Then 返回 `Ok(Vec<VirtualFile>)` 且至少 2 项且 `src/`（is_dir=true）排在 `README.md`（is_dir=false）之前

### Scenario: VirtualFileSystem list——非目录返回错误
Given 应用启动且已打开一个项目（`README.md` 是文件）
When 调用 `VirtualFileSystem::list(project_root, Path::new("README.md"))`
Then 返回 `Err(AppError)`（非目录错误）

### Scenario: 文件变更监听——新文件触发缓存失效
Given 应用启动且已打开一个项目且 VFS 已启动监听器
When 在项目根下创建新文件 `vfs-test-create.txt`
Then 250ms～2s 内 VFS 缓存中该路径的元数据被标记失效或重新加载

### Scenario: 文件变更监听——同路径多次事件去抖动
Given 应用启动且已打开一个项目且 VFS 已启动监听器
When 在 250ms 窗口内对同一文件 `debounce-test.txt` 做 5 次连续 `write`
Then VFS 只触发一次缓存失效（去抖动 coalesce）

### Scenario: 文件变更监听——监听器随项目关闭取消
Given 应用启动且已打开一个项目且 VFS 已启动监听器
When 关闭项目（`DELETE /api/projects/:id`）
Then VFS 停止该项目的监听器且不再持有项目目录的文件句柄（Windows 上可删除/重命名项目根目录而无需先杀进程）

### Scenario: 文件状态缓存——TTL 内命中
Given 应用启动且已打开一个项目且 VFS 缓存 TTL 为 5 秒
When 第一次 `find_file` 从磁盘读取并回填缓存，5 秒内第二次 `find_file` 同一路径
Then 第二次直接返回缓存（不查磁盘，可通过 mtime 一致性验证）

### Scenario: 文件状态缓存——TTL 外失效
Given 应用启动且已打开一个项目且 VFS 缓存 TTL 为 5 秒
When 第一次 `find_file` 回填缓存，5 秒后第三次 `find_file` 同一路径
Then 第三次重新从磁盘读取并回填（可通过修改文件 mtime 验证）

### Scenario: VFS REST API——/api/vfs/:project_id/tree 返回项目文件树
Given 应用启动且已打开一个项目
When 调用 `GET /api/vfs/:project_id/tree`
Then 返回 HTTP 200 且 JSON `entries` 为项目根下直接子项列表且每项包含 name/path/is_dir/size/mtime

### Scenario: VFS REST API——未打开的 project_id 返回 404
Given 应用启动
When 调用 `GET /api/vfs/unknown-id/tree`
Then 返回 HTTP 404

### Scenario: VFS REST API——路径遍历攻击返回 400
Given 应用启动且已打开一个项目
When 调用 `GET /api/vfs/:project_id/file?path=../../etc/passwd`
Then 返回 HTTP 400（路径遍历保护）

### Scenario: VFS REST API——强制刷新缓存
Given 应用启动且已打开一个项目且 VFS 缓存已有部分文件元数据
When 调用 `POST /api/vfs/:project_id/refresh`
Then 返回 HTTP 200 且响应 JSON `{ "refreshed": true }` 且后续 `find_file` 从磁盘重新读取

### Scenario: 生命周期集成——shutdown 钩子停止监听器
Given 应用在 Windows 桌面模式运行且已打开一个项目且 VFS 已启动监听器
When 用户点击托盘菜单退出触发 shutdown
Then shutdown 钩子执行 VFS 清理（停止所有监听器 + 清空缓存）且应用在 130s 内退出

### Scenario: VFS REST API——/api/vfs/:project_id/file 返回文件元数据 + 内容
Given 应用启动且已打开一个项目（含 `README.md`）
When 调用 `GET /api/vfs/:project_id/file?path=README.md`
Then 返回 HTTP 200 且 JSON `path` 为 `README.md` 且 `metadata.is_dir` 为 false 且 `metadata.size > 0` 且 `content` 含文件内容且 `encoding` 为 `text`

### Scenario: VFS REST API——/api/vfs/:project_id/file 对目录路径返回 400
Given 应用启动且已打开一个项目（含子目录 `src/`）
When 调用 `GET /api/vfs/:project_id/file?path=src`
Then 返回 HTTP 400（路径是目录，非文件）

### Scenario: VFS REST API——/api/vfs/:project_id/refresh 强制刷新缓存
Given 应用启动且已打开一个项目且 VFS 缓存已有部分文件元数据
When 调用 `POST /api/vfs/:project_id/refresh`（带 CSRF）
Then 返回 HTTP 200 且响应 JSON `{ "refreshed": true }` 且后续 `find_file` 从磁盘重新读取（对已修改文件读到新值）

### Scenario: 文件状态缓存——refresh(path) 强制失效
Given 应用启动且已打开一个项目且 `README.md` 已在缓存
When 调用 `refresh(project_root, Path::new("README.md"))`
Then `README.md` 缓存项被移除，下次访问重新从磁盘读取

### Scenario: 文件状态缓存——refresh_all() 强制失效整个项目
Given 应用启动且已打开一个项目且多个文件已在缓存
When 调用 `refresh_all(project_root)`
Then 该 project_key 的全部缓存项被移除，下次访问重新从磁盘读取

### Scenario: 文件状态缓存——容量上限 LRU 淘汰
Given VFS 缓存容量上限为 50000 且已接近上限
When 写入新缓存项超过上限
Then 按 `last_access` LRU 淘汰最旧条目，缓存项数不超过上限（防大仓库 OOM）

### Scenario: 文件变更监听——监听器 shutdown 并行不超时
Given 应用在 Windows 桌面模式运行且已打开 N 个项目且每个项目都有监听器
When 用户点击托盘菜单退出触发 shutdown
Then shutdown 钩子并行停止 N 个监听器且总耗时 ≈ max(单监听器 5s) 而非 5s×N（不冲突 lifecycle HOOK_TIMEOUT_SECS=10s，钩子不被强制跳过）
