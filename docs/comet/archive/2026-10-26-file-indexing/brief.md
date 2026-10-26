# 目标

为 Heimdall 实现文件索引机制，支持全文搜索与文件名搜索，并保留 Rebased 独有的"禁用文件索引"选项及其退化行为。索引可被禁用，禁用后 Git 功能完整可用、文件名搜索仍可用、符号搜索失效。

# 范围

## 来源覆盖

### 来源 1：提案 03-file-indexing.md

- 来源定位：`<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-1-platform-core\03-file-indexing.md`
- 读取状态：complete
- 保留语义：可执行需求来源
- Spec 位置：specs/heimdall/spec.md → `## Requirement: file-indexing 文件索引（3.2.3）`
- 验收 ID：FI-01~FI-12
- 覆盖状态：covered
- 理由：定义了文件索引机制、索引禁用选项、退化行为、文件搜索、设置 UI 的完整规格

### 必交付最小闭环（对齐提案 §8.5）

- **索引禁用选项**：AppConfig.indexing 布尔字段（默认 true，对齐 Rebased `GeneralSettings.indexing`）
- **索引禁用时的退化行为**：跳过扫描 + VFS 初始刷新仍执行
- **VFS REST API 端点接线**：`/api/vfs/:project_id/tree`、`/file`、`/refresh`（模块已实现但未接线到路由）
- **VFS watcher 生命周期接线**：open_project 启动 / close_project 停止
- **文件名搜索**：基于 VFS 文件树遍历，始终可用（不依赖索引）
- **Settings REST 端点**：`GET /api/settings` + `PUT /api/settings`（新建 Settings 结构，仅含 indexing 字段，与 AppConfig 启动配置分离）
- **设置 UI 索引开关**：复选框 + Context Help tooltip（使用 el-tag 临时实现徽标，3.2.1 UI 框架交付后迁移）

### 可后置项（提案 §8.5 明确可后置，若时间紧张先不交付）

- **Trigram 索引引擎**：全量扫描 + 增量更新
- **全文搜索**：索引启用时基于 trigram 快速搜索，禁用时退化为遍历搜索
- **Analyzing Banner**：索引启用时扫描期间显示进度提示（topbar 下方 el-alert）—— R2 审查后明确从本 change 验收移除，后置到后续 UI 完善 change
- **索引增量更新**：VFS watcher 事件触发

### 不含

- VFS 初始刷新本身的实现（VFS 模块已存在，本提案仅接线 + 确保禁用索引时仍执行）
- VCS 变更列表文件追踪（由 3.3.2 Git 变更跟踪提案负责）
- VCS Log 索引（由 3.3.4 VcsLog 框架提案负责，有独立索引）
- 符号搜索/Go to Symbol/Find Usages（需要语法树桩索引，超出本提案范围）—— R2 审查后明确符号搜索降级提示也从本 change 验收移除（Heimdall 无 Symbols tab，无降级提示可展示位置）
- 文件查看器/编辑器组件（全文搜索结果降级为"展示匹配行内容片段"，不跳转到文件查看器；文件查看器后置到 3.2.2 编辑器阶段）

- VFS 初始刷新本身的实现（VFS 模块已存在，本提案仅接线 + 确保禁用索引时仍执行）
- VCS 变更列表文件追踪（由 3.3.2 Git 变更跟踪提案负责）
- VCS Log 索引（由 3.3.4 VcsLog 框架提案负责，有独立索引）
- 符号搜索/Go to Symbol/Find Usages（需要语法树桩索引，超出本提案范围）
- 文件查看器/编辑器组件（全文搜索结果降级为"展示匹配行内容片段"，不跳转到文件查看器；文件查看器后置到 3.2.2 编辑器阶段）
- 设置 UI 框架本身（由 3.2.1 UI 框架提案负责，本提案仅实现索引开关项）

# 非目标

- 不实现 IntelliJ 的 Smart Index / Stubs / File-based Index 完整体系（Heimdall 是 Git 客户端，不是 IDE）
- 不实现符号搜索、Go to Class、Find Usages（这些需要 PSI/语法树，超出 Git 客户端范围）
- 不实现 `idea.skip.indices.initialization` JVM 旁路（Web 架构无 JVM，统一由 `indexing` 设置控制）
- 不实现按项目粒度的索引开关（对齐 Rebased 全局开关，AppConfig 应用级）
- 不实现索引持久化到磁盘（内存索引即可，重启后重建——对齐 Rebased 低资源目标）
- 不实现文件查看器/编辑器（全文搜索结果展示匹配行内容片段，不跳转，后置到 3.2.2 编辑器阶段）
- 不实现可复用 Badge 组件（使用 el-tag 临时实现，3.2.1 UI 框架交付后迁移）

# 验收示例

1. **FI-01：索引禁用模式——跳过扫描 + VFS 刷新仍执行**——Given 用户在设置中取消勾选 "Enable indexing files for search"（`indexing=false`），When 用户打开项目，Then 不启动索引扫描（无进度条文案），且 VFS watcher 启动（`start_watcher` 被调用），且文件名搜索仍可用，且 Git 变更列表正常显示。

2. **FI-02：索引禁用时 VFS REST 端点可用**——Given `indexing=false` 且打开项目，When 前端调用 `GET /api/vfs/:project_id/tree`，Then 返回 `{ "entries": [...] }` 格式的文件树；When 前端调用 `GET /api/vfs/:project_id/file?path=<relative>`，Then 返回文件内容与元数据；When 前端调用 `POST /api/vfs/:project_id/refresh`，Then 返回 `{ "refreshed": true }`。

3. **FI-03：索引禁用时 Git 功能完整**——Given `indexing=false`，When 用户执行 Git 操作，Then Git status / diff / commit / log / blame / annotate 均正常工作，且 Editor Gutter Line Diff 正常显示。

4. **FI-04：VFS watcher 生命周期接线**——Given 用户打开项目，When `open_project` 被调用，Then `start_watcher` 被调用（best-effort，失败不阻塞项目打开）；When 用户关闭项目（`close_project`），Then `stop_watcher` 被调用（在 `remove_project` 之前），且 Windows 上项目根目录可被删除（watcher 已释放文件句柄）。

5. **FI-05：VFS REST 端点路径遍历防护**——Given 已打开项目，When 前端调用 `GET /api/vfs/:project_id/file?path=../../etc/passwd`，Then 返回 400；When 前端调用 `GET /api/vfs/unknown-project-id/tree`，Then 返回 404。

6. **FI-06：文件名搜索始终可用**——Given 无论 `indexing=true` 或 `false`，When 前端调用 `GET /api/search/filename?project_id=<id>&q=<query>`，Then 基于 VFS 文件树遍历返回匹配文件，且支持大小写不敏感子串模糊匹配。

7. **FI-07：设置 UI——索引开关**——Given 用户打开设置页面，When 用户看到 "Enable indexing files for search" 复选框，Then 复选框旁显示 Context Help tooltip（文案 "Disable this if Heimdall is causing performance issues when indexing..."），且复选框旁显示 "Rebased setting" 灰徽与 "NEW" 蓝徽（使用 el-tag 实现），且切换后即时生效（PUT `/api/settings` 更新配置，无需重启）。

8. **FI-08：设置切换对已打开项目的影响**——Given 项目已打开且 `indexing=true` 且扫描进行中，When 用户在设置中切换 `indexing=false`，Then 正在进行的扫描被取消（cancel flag 置位），且该项目的索引数据被清空，且后续 watcher 事件不再触发索引增量更新（但 VFS 缓存仍维护，Git 功能不受影响）。

9. **FI-09：close_project 取消扫描 + 清理索引**——Given 项目已打开且 `indexing=true` 且扫描进行中，When 用户关闭项目，Then 扫描任务被取消（cancel flag 置位 + 等待退出带 5s 超时），且该项目的全部 trigram 索引项被清空，且无扫描任务泄漏。

10. **FI-10：重复打开同一项目不重复扫描**——Given 项目 A 已打开且扫描进行中，When 用户再次打开项目 A（刷新页面/重新点开），Then 不启动第二个扫描任务（`start_scan` 幂等），且返回已有扫描进度。

11. **FI-11：全文搜索——索引启用时快速**（可后置）——Given `indexing=true` 且索引扫描完成，When 前端调用 `GET /api/search/content?project_id=<id>&q=<query>`，Then 基于 trigram 索引返回结果，且返回匹配文件路径、匹配行号、匹配行内容片段（不跳转到文件查看器，结果项内嵌展示匹配行）。

12. **FI-12：全文搜索——索引禁用时退化为遍历**（可后置）——Given `indexing=false`，When 前端调用 `GET /api/search/content?project_id=<id>&q=<query>`，Then 全文搜索退化为遍历 VFS 文件树逐文件搜索，速度慢但结果不丢失，且搜索结果展示匹配行内容片段。

# 约束与不变量

- C1: 严格保留"索引扫描"与"VFS 初始刷新"的解耦——索引禁用时仍执行 VFS 刷新（`start_watcher`），否则文件状态跟踪卡住
- C2: 索引扫描异步执行，显示进度条与可取消按钮
- C3: 索引存储在内存（HashMap），不写磁盘（对齐低资源目标 + 重启重建）
- C4: 索引禁用时，符号搜索失效（Heimdall 无 Symbols tab，无降级提示展示位置——R2 审查后从验收移除）
- C5: 保持 `tokio current_thread` flavor——索引扫描**不能使用同步 `std::fs::read`**，须用 `tokio::fs::read` 或 `spawn_blocking`，每文件读取后 `yield_now`，确保 reactor 不被饿死
- C6: AppConfig 新增 `indexing` 字段需更新 Default impl（显式设 `true`）+ `deny_unknown_fields` 兼容（`#[serde(default)]` 已有）
- C7: VFS REST 端点须路径遍历防护（`..` 返回 400）+ 未打开 project_id 返回 404
- C8: 索引增量更新采用 VFS watcher 事件触发（不引入定时轮询）
- C9: 索引命名空间统一用 `project_key`（与 VFS 缓存键对齐），搜索端点内部做 `project_id → project_key` 映射
- C10: 索引内存硬上限——索引内存超过 200MB 或文件数超过 20,000 时自动停止扫描 + 标记 dirty + 日志警告
- C11: 扫描去重——`start_scan(project_key)` 幂等，已有扫描在运行则返回已有进度
- C12: 事件风暴保护——单次 debounce 窗口内变更文件数 > 100 时放弃增量更新，标记 dirty，触发一次全量重建
- C13: 扫描排除列表单一来源常量（`DEFAULT_EXCLUDED_DIRS`），扫描和搜索共用，覆盖 `.git`、`node_modules`、`target`、`dist`、`build`、`.gradle`、`__pycache__`、`.venv`、`.idea`、`.vscode`
- C14: 大文件（>1MB）跳过索引，全文搜索时对跳过的大文件退化为遍历搜索
- C15: Settings 结构与 AppConfig 分离——`Settings` 仅含运行时可改字段（`indexing: bool`），`AppConfig` 含启动配置（port 等），`PUT /api/settings` 不接受 port 等启动配置
- C16: VFS 端点响应结构以 `vfs-test.mjs` 断言为契约：tree 返回 `{ "entries": [...] }`，file 返回 `VirtualFileContent` 裸结构，refresh 返回 `{ "refreshed": true }`

# 决策

- D1: 索引存储选型——内存 HashMap（trigram → 文件路径集合），不引入 SQLite/sled/LMDB。理由：Heimdall 是 Git 客户端非 IDE，内存索引对齐 Rebased 低资源目标，重启重建可接受，避免引入嵌入式数据库依赖。内存估算：10 万文件约 500MB-1GB，故设硬上限 200MB / 20,000 文件（C10）。
- D2: 索引启用/禁用粒度——全局开关（AppConfig.indexing 应用级），对齐 Rebased `GeneralSettings.indexing`。不改为按项目开关。
- D3: 扫描与 VFS 刷新解耦——`open_project` 时：无论 indexing 值如何，都调用 `start_watcher`（VFS 刷新）；indexing=true 时额外启动异步索引扫描。
- D4: 全文搜索退化策略——索引禁用时遍历 VFS 文件树逐文件读取搜索，异步流式返回，支持取消。排除 `.git`、`node_modules` 等（C13）。
- D5: Trigram 索引——沿用上游 IntelliJ trigram 方案，Rust 内存实现。trigram 为 3 字符滑动窗口，中文等非 ASCII 按 UTF-8 字节处理 trigram。文件路径用 u32 索引到独立路径表（减少 String 重复存储）。
- D6: `idea.skip.indices.initialization` 旁路——去掉，统一由 `indexing` 设置控制（Web 架构无 JVM）。
- D7: 索引扫描 IO 模型——使用 `tokio::fs::read`（异步 IO），每文件读取后 `yield_now`，确保 current_thread reactor 不被饿死。禁止使用 `std::fs::read`。进度端点 `/api/indexing/progress` 响应延迟须 < 100ms（证明 reactor 未被饿死）。
- D8: 索引命名空间——IndexingService 统一用 `project_key`（与 VFS 缓存键对齐），搜索端点内部通过 `read_projects()` 反查 path 再 `project_key()` 做 `project_id → project_key` 映射。
- D9: Settings 与 AppConfig 分离——新建 `Settings` 结构（仅 `indexing: bool`），`GET /api/settings` 返回 `Settings`，`PUT /api/settings` 只更新 `Settings` 字段并持久化到 `config.toml`。`indexing` 变更对已打开项目的影响：true→false 取消扫描+清空索引+停止增量更新；false→true 不追溯（下次 open_project 时启用）。不返回/不接受 port 等启动配置。
- D10: 扫描取消与清理——`close_project` 调用 `indexing_service.cancel_and_clear(&project_key)`：置位 cancel flag + 等待任务退出（带 5s 超时）+ 删除该项目的全部 trigram 索引项。
- D11: watcher 事件到索引增量更新解耦——VFS debounce 任务通过 `tokio::sync::mpsc` 把变更事件投递给 indexing 模块的独立任务，避免 VFS 依赖 indexing 模块（循环依赖）。
- D12: 进度报告——轮询 `/api/indexing/progress`（架构一致性，current_thread 不引入 SSE 复杂度），响应结构 `{ "scanned": u32, "total": u32, "done": bool, "cancelled": bool }`。
- D13: 全文搜索结果展示——降级为"展示匹配行内容片段"（结果项内嵌展示匹配行，不跳转到文件查看器），文件查看器后置到 3.2.2 编辑器阶段。
- D14: 徽标组件——使用 el-tag 临时实现 "Rebased setting" 灰徽与 "NEW" 蓝徽，3.2.1 UI 框架交付可复用 Badge 组件后迁移。
- D15: Analyzing Banner 位置——topbar 下方、diff-area 上方，使用 `el-alert`（type=info，不可关闭，带进度百分比 + 取消按钮），扫描完成后自动消失。

# 待解决问题

（无 blocking 项——所有决策已由提案文档 + Rebased 参考代码 + 现有代码分析 + 三维度并行审查确定）

# 验证预期

- 单元测试：trigram 索引构建/查询、文件名搜索模糊匹配、索引禁用退化路径、增量更新、扫描取消、重复扫描幂等、内存上限触发
- E2E 测试：VFS REST 端点（tree/file/refresh + 路径遍历 400 + 未打开 404）、VFS watcher 生命周期（V3/V4/V5/V6）、文件名搜索、设置 UI 索引开关切换、设置切换对已打开项目的影响、close_project 取消扫描
- 编译验证：`cargo build --release --manifest-path backend/Cargo.toml`
- 前端构建：`cd frontend && npm ci && npm run build`
- reactor 不饿死验证：扫描期间 `/api/indexing/progress` 响应延迟 < 100ms
