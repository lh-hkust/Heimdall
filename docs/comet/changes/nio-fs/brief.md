# Outcome

为 Heimdall backend 建立虚拟文件系统（VFS）基础设施，作为 T0 阶段 3.1.3 的交付物：在统一的应用上下文与配置加载机制之上提供文件抽象、文件状态缓存与文件变更监听，使后续阶段（3.1.2 项目模型、3.2.x 编辑器/索引、3.3.x Git 变更跟踪）能在统一的文件视图上并行开发。本次仅交付 VFS 骨架与最小可用 REST API，不实现全文索引、文件类型识别、TextMate 高亮等后续阶段功能。

# Scope

## Source coverage

| 来源单元 | 路径 | 读取状态 | 保留语义 | Spec 位置 | 验收 ID | 覆盖状态 | 理由/替代关系 |
|---|---|---|---|---|---|---|---|
| 需求说明——T0: 3.1.3 范围 | 用户指令 + `analysis/implementation-plan.md` §3.1.3 | complete | 可执行 | spec.md `## Requirement: nio-fs` §VFS 抽象/变更监听/状态缓存 | V1, V2, V3, V4, V5, V6, V7 | covered | 用户明确指定本次仅交付 3.1.3 |
| 虚拟文件系统规格 | `analysis/platform-core/README.md` §4（文件系统与索引） + `analysis/runtime-exec/README.md` §4（core-nio-fs/EEL 文件系统） | complete | 可执行 | spec.md `## Requirement: nio-fs` §VFS 抽象 | V1, V2 | covered | Rebased VirtualFile/VirtualFileSystem 抽象因仅支持 Git 裁剪扩展点机制，只保留文件元数据缓存与 refresh |
| 文件变更监听规格 | `analysis/platform-core/README.md` §4（文件变更监听） | complete | 可执行 | spec.md `## Requirement: nio-fs` §文件变更监听 | V3, V4, V5 | covered | Rebased LocalFileSystem 通过 VFS 事件分发；本次直接用 notify crate 监听 + mpsc 通道分发 |
| 文件状态缓存规格 | `analysis/platform-core/README.md` §4 + `analysis/platform-core/low-resource-customization.md` §3（索引禁用与退化行为） | complete | 可执行 | spec.md `## Requirement: nio-fs` §文件状态缓存 | V6, V7 | covered | Rebased 的 VFS 缓存 + 索引禁用选项的退化行为——本次只实现 VFS 缓存，索引禁用属 3.2.3 阶段 |
| 配置中心化项目键（沿用既有实现） | `backend/src/config/mod.rs`（`project_key`） | complete | 复用 | spec.md `## Requirement: nio-fs` §VFS 抽象 | V1 | covered | VFS 沿用 config-bootstrap 已交付的 project_key 算法做缓存键 |
| 当前 MVP fsutil 模块 | `backend/src/fsutil.rs`（browse/drives/canonical/project_id） | complete | 背景 | 不进入本次 Spec | 无 | background | fsutil 现有浏览功能保留；VFS 在其之上叠加缓存层，不破坏既有 `/api/fs/browse` 等端点 |
| 分支与隔离约束 | 用户指令 §2 | complete | 约束 | spec.md `## Requirement: nio-fs` §约束 | V7 | covered | feature/nio-fs 分支，不直接在 main 提交，最终合入 feature/infrastructure |

## 功能范围

1. **VFS 核心抽象**：引入 `VirtualFile` 抽象（封装绝对路径、相对路径、元数据），`VirtualFileSystem` 为入口**结构**（非 trait——因仅支持本地文件系统，不需要多协议路由；Rebased 的 VirtualFileManager 扩展点机制按 implementation-plan §2.3.2 裁剪）。`VirtualFileSystem` 提供 `find_file`/`list`/`refresh`/`refresh_all`/`start_watcher`/`stop_watcher` 接口，`project_root`/`project_key` 作为**方法参数**传入（非结构体持有——支持单实例多项目共享一个 VFS）。使后续阶段（3.1.2 项目模型、3.3.2 Git 变更跟踪）通过统一接口访问文件，而非裸 `std::fs`。
2. **文件状态缓存**：VFS 维护内存 TTL 缓存（`FileStateCache`，`Mutex<HashMap>` + 容量上限 `DEFAULT_VFS_CACHE_MAX_ENTRIES=50000` + LRU 淘汰防 OOM），缓存键为 `(project_key, normalized_relative_path)`（跨平台分隔符归一化为 `/`），缓存项为文件元数据（`FileMetadata`：mtime、size、is_dir、is_symlink、content_hash 可选）。`refresh(path)` 强制刷新单个文件；`refresh_all()` 强制刷新整个项目；TTL 过期自动失效（默认 5s，模块常量不可配置）。缓存未命中时回填，缓存命中且 TTL 内直接返回；磁盘读取计数 `disk_reads` 供测试区分命中/读取。
3. **文件变更监听**：基于 `notify = "6"` crate 启动项目根递归监听（`PollWatcher` + `RecursiveMode::Recursive`，独立 `std::thread` 跑事件循环），文件系统事件通过 `tokio::sync::mpsc::unbounded_channel` 跨线程分发；监听器去抖动（coalesce 250ms 窗口内同路径多次事件为一次）后使对应缓存项失效。应用 shutdown 时置位 `AtomicBool` shutdown flag + drop watcher 取消（并行 shutdown，多监听器不超时）。
4. **VFS REST API**：新增 `/api/vfs/:project_id/tree`（列出项目根下文件树，深度限制默认 1、上限 5，**无分页**——VFS 只提供元数据基础设施）、`/api/vfs/:project_id/file?path=`（读取文件元数据 + 内容，≤1MB 返回文本/hex，路径遍历保护）、`/api/vfs/:project_id/refresh`（强制刷新整个项目缓存，CSRF + Host 校验）。所有 VFS 端点复用既有 `check_host` 校验（GET 读操作）+ CSRF token 校验（POST 写操作）+ `ensure_within` 路径遍历保护。
5. **生命周期集成**：VFS 实例作为 `AppState` 成员，在 startup 阶段构造（不预加载任何项目——按项目打开时才启动监听），在 shutdown 阶段**并行**取消所有监听器并清空缓存。VFS 不引入 `rt-multi-thread`——监听器在独立 `std::thread` 里通过 channel 跨线程到 tokio runtime。

# Non-goals

- 不实现全文索引/文件名索引（属 3.2.3 阶段——Rebased 的索引禁用选项与退化行为）。
- 不实现文件类型识别/TextMate 语法高亮（属 3.2.2 阶段）。
- 不实现编辑器视图集成（属 3.2.2 阶段）。
- 不实现 Git 变更跟踪的 ChangeProvider（属 3.3.2 阶段——VFS 只提供基础设施，Git 变更跟踪在其上构建）。
- 不引入 IntelliJ 扩展点/VirtualFileManager 多文件系统注册机制（因仅支持本地文件系统 + Git 一个 VCS，按 implementation-plan §2.3.2 决策可裁剪）。
- 不实现 EEL（可扩展执行与本地化）文件系统（属 Rebased 后续能力，本次不引入）。
- 不改变 `fsutil.rs`、`api.rs` 现有 `/fs/browse`、`/fs/drives`、`/fs/canonical` 行为（VFS 是叠加层，不破坏 MVP 浏览能力）。
- 不实现跨项目 VFS 共享（每个项目独立 VFS 实例与监听器）。
- 不重构 `git.rs`、`model.rs`、`locks.rs`、`tray.rs`、`brand/`、`config/`、`lifecycle/`（这些模块与 VFS 耦合低）。
- 不引入新的日志框架（保持 `eprintln!` 现状）。

# Acceptance examples

**V1：VFS 核心抽象——VirtualFile 元数据加载**
应用启动后打开一个项目，`VirtualFileSystem::find_file(project_key, relative_path)` 返回的 `VirtualFile` 包含绝对路径、相对路径、元数据（mtime/size/is_dir/is_symlink）；对不存在的路径返回 `None`（不报错）。

**V2：VFS 核心抽象——list 列出目录子项**
应用启动后打开一个项目，`VirtualFileSystem::list(project_key, dir_relative_path)` 返回该目录下所有直接子项的 `VirtualFile` 列表（按目录在前/文件在后、名称不区分大小写排序）；对不存在或非目录路径返回错误。

**V3：文件变更监听——监听器随项目打开启动**
应用打开项目后，VFS 启动 notify 递归监听项目根；在项目根下创建一个新文件 `vfs-test-create.txt`，250ms～2s 内 VFS 缓存中该路径的元数据状态变为「已失效」或「重新加载」（事件去抖动后触发 refresh）。

**V4：文件变更监听——监听器随项目关闭/应用 shutdown 取消**
应用关闭项目或 shutdown 时，notify 监听器被显式取消（drop watcher），不再持有项目目录的文件句柄；Windows 上表现为可删除/重命名项目根目录而无需先杀进程。

**V5：文件变更监听——同路径多次事件去抖动**
在 250ms 窗口内对同一文件做 5 次连续 `write`，VFS 只触发一次缓存失效（去抖动 coalesce）；去抖动窗口外（>300ms 间隔）的多次写入触发多次失效。

**V6：文件状态缓存——TTL 内命中、TTL 外失效**
VFS 缓存 TTL 默认 5 秒：第一次 `find_file` 从磁盘读取并回填缓存；5 秒内第二次 `find_file` 直接返回缓存（不查磁盘）；5 秒后第三次 `find_file` 重新从磁盘读取。

**V7：VFS REST API——/api/vfs/:project_id/tree 返回项目文件树**
应用打开项目后，`GET /api/vfs/:project_id/tree` 返回 HTTP 200，JSON 为项目根下直接子项列表（受深度限制默认 1 层），每项包含 name/path/is_dir/size/mtime；对未打开的 project_id 返回 404；对路径遍历攻击（`?path=../../etc/passwd`）返回 400。

**V8：VFS REST API——/api/vfs/:project_id/file 返回文件元数据 + 内容**
应用打开项目后，`GET /api/vfs/:project_id/file?path=<relative>` 返回 HTTP 200，JSON 包含 path/metadata/content/encoding；对目录路径返回 400（非文件）；对路径遍历攻击返回 400。

**V9：VFS REST API——/api/vfs/:project_id/refresh 强制刷新缓存**
应用打开项目且缓存已有部分文件元数据后，`POST /api/vfs/:project_id/refresh`（带 CSRF）返回 HTTP 200 且 JSON `{ "refreshed": true }`；刷新后对已修改文件的访问读到磁盘新值（TTL 不再屏蔽）。

**V10：文件状态缓存——refresh(path)/refresh_all() 强制失效**
应用打开项目后，`refresh(project_root, relative_path)` 移除单文件缓存项（下次访问重新读取）；`refresh_all(project_root)` 移除该 project_key 全部缓存项。

**V11：生命周期集成——shutdown 钩子停止监听器并清空缓存**
应用在 Windows 桌面模式运行且已打开项目、VFS 已启动监听器，用户点击托盘菜单退出触发 shutdown：shutdown 钩子执行 VFS 清理（**并行**停止所有监听器 + 清空缓存）且应用在 130s 内退出；单监听器 shutdown 超时上限 5s，N 个监听器总耗时 ≈ max(5s) 而非 5s×N（不冲突 lifecycle HOOK_TIMEOUT_SECS=10s）。

# Constraints and invariants

- 保持单 crate 结构（不引入 workspace），通过 `mod vfs` 子模块实现模块化。
- 保持 `tokio` `current_thread` flavor（不引入 `rt-multi-thread`）；notify 在独立 `std::thread::spawn` 里跑事件循环，通过 `tokio::sync::mpsc::UnboundedSender` 跨线程投递到 tokio runtime（避免阻塞 current_thread runtime）。
- 保持 `profile.release` 体积优化配置不变（`opt-level="z"`, `lto="thin"`, `codegen-units=1`, `strip=true`，默认 unwind）。
- VFS 缓存键沿用 `crate::config::project_key(project_root)` 算法（config-bootstrap 已交付），不引入新算法。
- VFS 只处理本地文件系统（`std::fs`/`tokio::fs`），不引入 EEL/远程文件系统抽象。
- VFS 不持有文件内容（只缓存元数据），文件内容按需读取（`/api/vfs/:project_id/file` 端点读取后不缓存内容——内容缓存属 3.2.2 编辑器阶段）。
- notify 依赖版本固定为 `notify = "6"`（稳定版，避免 7.x 的 API 破坏）。
- notify 监听器配置：`RecursiveMode::Recursive` + 默认 PollWatcher 兜底（FsOpsWatcher 在 Windows 网络盘上不可靠）；不启用 `notify` 的 debouncer 全特性（自定义 250ms 去抖动）。
- 路径遍历保护：所有 VFS REST 端点对 `?path=` 参数调用 `ensure_within(project_root, candidate)`（main.rs 既有工具函数），拒绝 `..` 遍历。
- Host 校验：所有 VFS REST 端点（GET tree/file + POST refresh）复用 `check_host`（防 DNS rebinding——与既有 `/api/repos/*` 读端点一致）。
- CSRF 校验：仅写端点 `POST /api/vfs/:project_id/refresh` 复用 `check_csrf_and_host`（GET 读操作不做 CSRF——与既有 `browse_dir` 等读端点一致）。
- `internal subcommand` 行为不变。
- 最近项目持久化、单例互斥、托盘、浏览器自动打开、端口默认值不变。
- VFS 不修改 `projects.json` 格式；VFS 状态（缓存/监听器）不持久化，应用重启后按项目重新打开触发重建。
- 分支约束：仅提交到 `feature/nio-fs`，最终 squash 合入 `feature/infrastructure`，不直接在 main 提交；推送前 fetch 远程并合并 main 到 infrastructure 分支保持 base 最新。

# Decisions

1. **VFS 模块边界**：新增 `backend/src/vfs/mod.rs` 单模块（不进一步拆分），内部以 `struct VirtualFileSystem` 为入口，`struct VirtualFile`/`struct FileMetadata`/`struct FileStateCache`/`struct WatcherHandle` 为内部结构。理由：项目规模尚小，VFS 概念内聚；后续若膨胀再拆 `vfs/{cache,watcher,file}.rs` 子模块。
2. **缓存实现**：`FileStateCache` 用 `std::collections::HashMap<(String, PathBuf), FileCacheEntry>` + `Mutex`，带容量上限 `DEFAULT_VFS_CACHE_MAX_ENTRIES=50000` + **近似 LRU 淘汰**（每条目记录 `last_access`，超上限淘汰最旧——R1 审查 P0 2.1.1：缓存无上限导致大仓库 OOM）。理由：不引入 LRU 库（自实现近 20 行足够）；`Mutex` 而非 `RwLock` 是因为写多读少（每次刷新都写），且 current_thread runtime 下竞争可忽略；Mutex poison 用 `unwrap_or_else(|p| p.into_inner())` 恢复而非传播 panic。
3. **监听器跨线程模型**：notify 在独立 `std::thread::spawn` 中跑事件循环（notify 的 FsOpsWatcher 在某些平台阻塞），通过 `tokio::sync::mpsc::UnboundedSender<Event>` 投递事件到 tokio runtime；tokio 任务消费事件后做 250ms 去抖动 + 缓存失效。理由：保持 `current_thread` flavor；跨线程 channel 的 backpressure 由 unbounded 通道兜底（事件不丢失，极端情况内存增长由 shutdown 取消）。
4. **去抖动策略**：250ms coalesce 窗口（同路径多次事件合并为一次）；用 `tokio::time::sleep` + `HashMap<PathBuf, Instant>` 跟踪待触发路径。理由：250ms 是用户感知「立即」与「不抖动」的平衡点；Rebased 用类似策略（`FileSizeChecker` + 延迟刷新）。
5. **缓存 TTL**：默认 5 秒（`DEFAULT_VFS_CACHE_TTL_SECS: u64 = 5`）。理由：Rebased VFS 缓存是「直到 refresh」语义；本次加入 TTL 是为了在监听器未触发（如某些平台 notify 不可靠）时兜底失效；5 秒是「用户感知新鲜」与「不频繁查磁盘」的平衡。TTL 为 VFS 模块常量（不放入 AppConfig——保持配置面最小化，避免引入用户可调但无实际收益的字段）。
6. **VFS 与项目模型解耦**：VFS 不依赖 `ProjectInfo`（避免与 3.1.2 项目模型阶段耦合），通过 `project_key: &str` + `project_root: &Path` 接入；项目模型阶段可在 VFS 之上构建 `Project` 抽象。理由：implementation-plan §3.1.3 依赖 3.1.1 但不依赖 3.1.2，保持并行性。
7. **VFS REST API 前缀**：`/api/vfs/:project_id/*`，与 `/api/repos/:id/*`、`/api/fs/*` 平级。理由：VFS 是基础设施层（不同于 Git 操作的 repos、文件浏览的 fs），独立前缀便于后续阶段（3.2.x 编辑器、3.3.2 Git 变更跟踪）复用。
8. **notify 依赖固定 v6**：`notify = "6"`（v7 API 破坏，v6 稳定）。理由：避免 v7 的 `EventKind` 枚举重构导致的破坏性升级；v6 在 Heimdall 的 Windows/Linux/macOS 三平台均稳定。
9. **监听器取消机制**：每个项目的监听器持有 `JoinHandle` + 共享 `AtomicBool` shutdown flag + `PollWatcher`；shutdown 时置位 flag + drop watcher 唤醒监听线程退出 + `JoinHandle::join` 等待退出（超时上限 5s）。理由：避免监听线程在 shutdown 后残留持有文件句柄（Windows 上阻止目录删除）。**并行 shutdown**：`shutdown_all` 用 `std::thread::scope` 并行 join 所有监听器（R1 审查 P0 2.1.2：串行 5s×N 与 lifecycle HOOK_TIMEOUT_SECS=10s 冲突，N≥2 时钩子被强制跳过）。

# Open questions

无未解决问题。Shape 由用户指令明确（T0: 3.1.3 VFS），范围与验收由 implementation-plan §3.1.3 与 platform-core/runtime-exec 报告对齐。

# Verification expectations

- 单元测试覆盖（23 项）：`VirtualFile` 元数据加载（存在/不存在/符号链接）、`VirtualFileSystem::list`（目录/非目录/不存在/排序）、`FileStateCache` TTL 内命中、TTL 外失效、disk_reads 计数区分命中/读取、LRU 超上限淘汰、缓存键跨平台归一化、TTL=0 不残留、`refresh(path)` 强制刷新、`refresh_all()` 强制刷新、project_key 命名空间隔离、collect_tree 深度、collect_tree 符号链接环跳过、read_file_content（文本/目录/不存在）。
- 集成测试：`cargo build --release` 成功；`cargo test` 全部通过（53 项）。
- 端到端验证（`vfs-test.mjs`，独立 spawn 后端）：
  - `GET /api/vfs/:project_id/tree` 返回 200 + 项目根子项列表（目录在前排序）
  - `GET /api/vfs/:project_id/file?path=<relative>` 返回 200 + 文件元数据 + 内容
  - `GET /api/vfs/:project_id/file?path=../../etc/passwd` 返回 400（路径遍历）
  - `GET /api/vfs/<unknown>/tree` 返回 404
  - `POST /api/vfs/:project_id/refresh` 返回 200 + `{ "refreshed": true }` + 刷新后读磁盘新值
  - 在项目根创建新文件后，250ms～8s 内 `GET /api/vfs/:project_id/tree` 反映新文件（V3）
  - 同路径 250ms 窗口内 5 次连续写后，最终读到新内容（V5 去抖动 coalesce）
  - TTL 5s 内二次访问命中缓存（size 保持旧值），refresh 后读到新值（V6）
  - 关闭项目后可删除项目根目录（V4 监听器句柄已释放）
- `notify` 依赖新增后 `cargo build --release` 二进制体积 4.35MB（≤6MB 上限，增量 ~350KB ≤ 500KB 要求）。
- `scripts/run-verification.ps1` 作为唯一全量验证入口，`vfs-test.mjs` 套件已并入调用链（config-bootstrap-test.mjs 之后，-NoProxy）。
- Windows 平台验证监听器在 shutdown 后释放文件句柄（可删除项目根目录而无需先杀进程——V4 已覆盖）。
