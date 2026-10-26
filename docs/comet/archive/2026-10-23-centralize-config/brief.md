# Outcome

为 Heimdall 实现配置中心化机制（对齐 Rebased `NestedProjectStorePathManager`），使项目级配置可选择存储到全局配置目录（`~/.heimdall/.idea/<project_key>/`）而非项目根目录的 `.idea/`。启用后项目根目录不产生 `.idea/`，项目配置迁移到全局目录子路径。同时实现 `AppConfig.store_project_settings_in_project_root` 设置项、设置 UI（复选框 + "Rebased setting" 徽标 + "Requires reload" 注释）、`ProjectStoreDescriptor` 路径决策逻辑、设置 API 与项目注销清理 API。

# Scope

## Source coverage

来源文档：`<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-1-platform-core\04-config-centralization.md`

| 来源单元 | 读取状态 | 保留语义 | Spec 位置 | 验收 ID | 覆盖状态 | 理由 |
|---------|---------|---------|----------|--------|---------|------|
| §1.1 目标：NestedProjectStorePathManager 等价实现 | complete | 启用后项目根不产生 .idea，配置迁移到全局目录 | spec §两种存储模式 | A1, A2 | covered | 核心目标 |
| §1.2 范围（必含）：NestedProjectStorePathManager 等价 | complete | 路径决策逻辑 | spec §ProjectStoreDescriptor | A1, A2 | covered | 必含范围 |
| §1.2 范围（必含）：禁用 .idea 目录的用户体验 | complete | 设置 UI + 重新加载提示 | spec §GeneralSettings 设置项 | A5 | covered | 必含范围 |
| §1.2 范围（必含）：项目级配置存储到全局目录 | complete | dotIdea 路径重定向 | spec §ProjectStoreDescriptor | A2 | covered | 必含范围 |
| §1.3 范围（不含）：全局配置存储本身 | complete | 由 3.1.1 负责 | — | — | non-goal | 上游依赖，本提案仅定义路由 |
| §1.3 范围（不含）：项目模型与项目实体 | complete | 由 3.1.2 负责 | — | — | non-goal | 上游依赖 |
| §1.3 范围（不含）：设置 UI 框架 | complete | 由 3.2.1 负责 | — | — | non-goal | 本提案仅提供设置项规格 |
| §1.3 范围（不含）：文件索引禁用选项 | complete | 由 3.2.3 负责 | — | — | non-goal | 仅涉及配置中心化选项 |
| §3.1 .idea 目录的标准内容 | complete | .idea 内容清单 | spec §.idea 目录内容 | A3 | covered | 迁移范围依据 |
| §3.2 两种存储模式 | complete | 默认模式 vs 禁用模式 | spec §两种存储模式 | A1, A2 | covered | 路径决策核心 |
| §3.3 设置项定义 | complete | storeProjectSettingsInProjectRoot 字段 | spec §GeneralSettings 设置项 | A5 | covered | 设置项规格 |
| §3.4.1 NestedProjectStorePathManager 职责 | complete | ProjectStoreDescriptor 计算 | spec §ProjectStoreDescriptor | A1, A2 | covered | 核心实现 |
| §3.4.2 路径计算逻辑 | complete | dotIdea 字段决策 | spec §ProjectStoreDescriptor | A1, A2 | covered | 路径决策算法 |
| §3.4.3 全局目录结构 | complete | configDir/.idea/relativePath/ | spec §ProjectStoreDescriptor | A2 | covered | 目录布局 |
| §3.4.4 项目身份键计算方法 | complete | toRelativeWithNoDriveLetterSyntax | spec §两种存储模式 | A4 | covered | 已有 project_key() 实现 |
| §3.4.5 副作用 | complete | 移动/改名残留、不同步 | spec §配置中心化的实际行为 | A6 | covered | 已知限制 |
| §3.5 项目级配置内容（迁移范围） | complete | 全部保留不裁剪 | spec §.idea 目录内容 | A3 | covered | 迁移范围 |
| §3.6 配置中心化的实际行为 | complete | 行为规格表 | spec §配置中心化的实际行为 | A1, A2, A6 | covered | 行为定义 |
| §3.7 禁用 .idea 目录的用户体验 | complete | 设置流程 + 重新加载 | spec §GeneralSettings 设置项 | A5 | covered | UX 规格 |
| §3.8 打开已有 .idea 的项目 | complete | 不读取旧 .idea | spec §打开已有 .idea 的项目 | A3 | covered | 已有项目处理 |
| §3.9 设置入口与 UI 规格 | complete | Settings > System Settings | spec §GeneralSettings 设置项 | A5 | covered | UI 规格 |
| §3.10 Web 架构下的配置中心化 | complete | 配置中心化为可选形态 | spec §Web 架构说明 | A2 | covered | Web 架构特有 |
| §4.1 项目身份唯一键的选取 | complete | 决策问题 | spec §两种存储模式 | A4 | covered | D5：沿用路径相对形态 |
| §4.2 Web 架构下是否需要 .idea 等价物 | complete | 决策问题 | spec §ProjectStoreDescriptor | — | covered | D8：统一存储在 .idea 等价目录 |
| §4.3 配置目录的残留清理策略 | complete | 决策问题 | spec §配置中心化的实际行为, §项目注销清理 API 契约 | A6 | covered | D7：项目注销时提示清理 |
| §4.4 配置切换是否需要重启 | complete | 决策问题 | spec §GeneralSettings 设置项, §切换时机 | A5 | covered | D6：不强制重启，提示重新加载 |
| §4.5 跨设备同步策略 | complete | 决策问题 | spec §配置中心化的实际行为 | — | covered | 不同步（对齐 Rebased） |
| §4.6 路径转换的跨平台兼容性 | complete | 决策问题 | spec §路径转换边界 | A4 | covered | D5：复用 project_key() |
| §4.7 配置文件格式 | complete | 决策问题 | spec §.idea 目录内容 | A3 | covered | D2：TOML 格式 |
| §4.8 VCS 配置的特殊处理 | complete | 决策问题 | spec §.idea 目录内容 | A3 | covered | D8：统一存储在 .idea 等价目录 |
| §4.9 模块图的存储 | complete | 决策问题 | spec §.idea 目录内容 | A3 | covered | D8：统一存储在 .idea 等价目录 |
| §5.1-5.6 验收标准 | complete | 验收项 | spec scenarios | A1-A6 | covered | 验收来源 |
| §6 关键参考代码路径 | complete | Rebased 实现位置 | — | — | background | 实现参考 |
| §7 风险与缓解 | complete | 风险清单 | spec §权限与 IO 异常降级 | — | background | 风险参考 |
| §8 会话指引 | complete | 开发顺序 | — | — | background | 流程参考 |

# Non-goals

- **不实现全局配置存储本身**（3.1.1 范围）：本提案仅定义项目级配置如何路由到全局目录，全局配置目录路径获取由新增的 `AppConfig::config_dir()` 方法提供。
- **不实现项目模型重构**（3.1.2 范围）：`ProjectInfo.config_dir` 占位字段已存在，本提案改名为 `dot_idea` 并填充实际值。
- **不实现设置 UI 框架**（3.2.1 范围）：本提案在现有 Settings.vue 中添加配置中心化设置项，不重构 UI 框架。
- **不实现文件索引禁用选项**（3.2.3 范围）：仅涉及配置中心化选项。
- **不实现跨设备同步**：全局配置目录不跨设备同步（对齐 Rebased）。
- **不实现 XML 配置格式**：项目级配置用 TOML（对齐 Heimdall 现有配置格式），不引入 XML 序列化。
- **不实现 .iml 文件分离存储**：模块图（modules.toml）与项目级配置统一存储在 .idea 等价目录下，不分离 .iml 到项目目录。
- **不实现项目级配置的读写 API**（`GET/PUT /api/projects/:id/config`）：本提案仅暴露全局设置开关 API（`GET/PUT /api/settings/general`），项目级配置（modules.toml 等）的读写 API 不在范围内。
- **不实现同项目多窗口并发配置编辑**：Heimdall 单后端，open_project 对同 id 项目 upsert 覆盖，不支持多实例并发。
- **不实现 modules.toml/misc.toml/workspace.toml/vcs.toml 等项目级配置文件的实际读写**：本 change 仅交付 (1) ProjectStoreDescriptor 路径决策逻辑、(2) AppConfig.store_project_settings_in_project_root 字段、(3) 设置 API、(4) 设置项 UI、(5) ProjectInfo.dot_idea 填充、(6) 项目注销清理 API。modules.toml 等文件的实际读写属于后续项目级配置存储迁移的独立 change。spec 中"项目级配置读写到该目录"指路径决策后配置将存储到该目录（实际读写由后续 change 实现）。
- **不调整 projects.json 存储位置与格式**：projects.json 本身已是全局位置（~/.heimdall/projects.json），配置中心化不改变其存储位置与 JSON 格式。
- **不实现项目注销清理前端确认对话框 UI 框架**：本 change 实现后端清理 API（DELETE /projects/:id/config）+ 前端确认对话框（data-test="cleanup-config-dialog"），但不重构 UI 框架。

# Acceptance examples

**A1**：默认模式下（`store_project_settings_in_project_root=true`），打开项目后 `ProjectStoreDescriptor.dot_idea` 计算为 `<project_root>/.idea/`，`ProjectStoreDescriptor::new` 不执行任何 I/O 操作（纯计算路径），项目级配置读写到该目录。

**A2**：配置中心化模式下（`store_project_settings_in_project_root=false`），打开项目后 `ProjectStoreDescriptor.dot_idea` 计算为 `<config_dir>/.idea/<project_key>/`，项目根下不产生 `.idea/` 目录（集成测试断言 `fs::exists(project_root/.idea) == false`），项目级配置读写到全局目录子路径。

**A3**：启用配置中心化后打开已有 `.idea/` 的项目，`ProjectInfo.dot_idea` 等于 `Some(config_dir/.idea/project_key/)`（正向断言），全局目录下存在 modules.toml（项目以全局配置启动），项目根下的旧 `.idea/` 内容不影响项目配置，旧 `.idea/` 不自动迁移或删除。

**A4**：路径转换函数（`project_key`）对 Linux 路径 `/home/user/projects/foo` 返回 `home/user/projects/foo`，对 Windows 路径 `D:\dev\foo` 返回 `D\dev\foo`（由现有单测覆盖），同一项目根路径多次打开始终映射到同一全局子目录（新增 `project_key_deterministic` 单测）。

**A5**：设置面板中 "Store project settings in the project root directory" 复选框（`data-test="store-project-settings-in-project-root"`）可切换，旁显示 "Rebased setting" 灰徽与 "Requires reload" 注释，切换后点击 Apply 显示 `ElMessage` toast（`.el-message--info`）提示"已打开项目需重新加载以应用新配置"。

**A6a**：项目移动/改名后旧全局子目录残留（集成测试用 `fs::rename` 模拟移动，断言旧目录 `fs::exists == true`），同一项目根路径始终映射到同一全局子目录（无随机性、无时间戳）。

**A6b**：项目从最近列表注销时，`DELETE /projects/:id` 返回 `{ "closed": true, "orphaned_config_dir": "<path>" | null }`（仅配置中心化模式下返回非 null），前端弹出自定义对话框（`data-test="cleanup-config-dialog"`）提示"是否清理全局配置目录 <path>？"，用户确认后调用 `DELETE /projects/:id/config` 删除该全局子目录。

# Constraints and invariants

- 路径转换算法严格对齐 Rebased `toRelativeWithNoDriveLetterSyntax()`：Windows 盘符形态（第二个字符为冒号）替换第一个冒号为反斜杠，非盘符路径不替换；再去掉开头分隔符，合并连续分隔符。
- `project_key()` 函数已存在于 `backend/src/config/mod.rs`，本次复用不重新实现（仅补充文档注释说明双重用途：VFS 缓存键 + 配置中心化路径组件）。
- 配置文件格式统一用 TOML（对齐 Heimdall 现有 `config.toml`），不引入 XML。
- `AppConfig` 新增 `store_project_settings_in_project_root` 字段（默认 `true`，对齐 Rebased 默认值）。
- 全局配置目录路径获取由新增的 `AppConfig::config_dir()` 方法提供（返回 `config_file_path().parent()`，尊重 `HEIMDALL_CONFIG_PATH` 环境变量，确保测试隔离不污染用户配置目录）。
- `ProjectStoreDescriptor::new(project_root, store_in_project_root, config_dir)` 签名包含 `config_dir` 参数（Heimdall 无全局单例，需显式传入）。
- `ProjectStoreDescriptor::new` 纯计算路径，不执行 I/O；目录创建延迟到首次写入配置文件时。
- `AppState` 新增 `store_project_settings_in_project_root: bool` 字段，`PUT /api/settings/general` 同时更新内存值 + 持久化 config.toml。
- `PUT /api/settings/general` 需 `check_csrf_and_host`（对齐现有 PUT 端点）。
- `ProjectInfo.config_dir` 字段改名为 `dot_idea`（对齐 Rebased `DotIdeaProjectStoreDescriptor.dotIdea` 语义），用 `#[serde(alias = "config_dir")]` 保持序列化兼容。
- 4 处构造 `ProjectInfo` 的调用点（open_project / init_standalone / clone_repo ×2）均需接入 `ProjectStoreDescriptor::new`。
- 默认模式下 Heimdall 项目显示名文件使用 `.heimdall-name`（而非 IDEA 的 `.name`），避免覆盖 IDEA 的项目显示名。
- Rust 依赖保持 `tokio current_thread` flavor，不引入 `rt-multi-thread`。
- 不破坏现有 `project_key()` 的 8 个单测（Linux/Windows/macOS/UNC/冒号边界）。

# Decisions

- **D1（路径转换复用）**：复用已有 `config::project_key()` 函数，不重新实现路径转换算法。理由：该函数已经过 R3 审查 + 8 个单测覆盖，严格对齐 Rebased。
- **D2（配置格式 TOML）**：项目级配置用 TOML 格式（非 Rebased 的 XML），对齐 Heimdall 现有 `config.toml`。理由：一致性 + 不引入 XML 序列化依赖。
- **D3（设置项位置）**：`store_project_settings_in_project_root` 作为 `AppConfig` 的新字段，持久化到 `~/.heimdall/config.toml`。理由：对齐 Heimdall 配置加载优先级（环境变量 > 配置文件 > 默认值）。
- **D4（ProjectStoreDescriptor 模块）**：新增 `backend/src/project/store.rs` 模块，实现 `ProjectStoreDescriptor` 与 `dot_idea` 路径决策逻辑。签名 `new(project_root, store_in_project_root, config_dir)` 含 `config_dir` 参数（Heimdall 无全局单例）。理由：对齐 Rebased `NestedProjectStorePathManager` 职责分离。
- **D5（项目身份键——沿用路径相对形态）**：用户确认沿用 Rebased 路径相对形态算法（已有 `project_key()` 实现），不改用项目 ID。理由：对齐 Rebased + 已有 8 个单测覆盖 + 同一机器同一项目根路径确定性映射。
- **D6（配置切换——不强制重启）**：用户确认 Web 架构下不强制重启，切换后提示"已打开项目需重新加载以应用新配置"。设置 UI 显示 "Requires reload" 注释（与实际行为一致，非 "Requires restart"——Web 架构无需重启，避免 UX 误导）。理由：Web 架构无 JVM 约束，用户体验更优。
- **D7（残留清理——项目注销时提示清理）**：用户确认实现项目注销时提示清理对应全局子目录。`DELETE /projects/:id` 返回 `orphaned_config_dir`，前端弹出自定义对话框，用户确认后调用 `DELETE /projects/:id/config`。理由：减少废弃目录积累，用户主动确认避免误删。
- **D8（VCS 配置与模块图——统一存储）**：用户确认 VCS 配置（vcs.toml 等价）与模块图（modules.toml 等价）统一存储在全局 .idea 等价目录下，不分离到项目目录。理由：对齐 Rebased .idea 目录结构，实现简单，行为一致。
- **D9（config_dir 获取——新增 config_dir() 方法）**：审视发现 `config_file_path()` 返回文件路径而非目录，需新增 `AppConfig::config_dir()` 方法（返回 `config_file_path().parent()`，尊重 `HEIMDALL_CONFIG_PATH`）。理由：确保测试隔离不污染用户配置目录。
- **D10（AppState 存储设置值）**：`AppState` 新增 `store_project_settings_in_project_root` 字段，`PUT` 端点同时更新内存值 + 持久化。理由：运行时切换后新打开项目能感知新值。
- **D11（字段改名 config_dir → dot_idea）**：`ProjectInfo.config_dir` 改名为 `dot_idea`，用 `#[serde(alias = "config_dir")]` 保持兼容。理由：消除字段名歧义（config_dir 可理解为全局配置目录或项目配置目录），对齐 Rebased `dotIdea` 语义。
- **D12（IDEA 兼容性——.heimdall-name）**：默认模式下项目显示名文件使用 `.heimdall-name` 而非 `.name`，避免覆盖 IDEA 的项目显示名。理由：默认模式下与 IDEA 共用 .idea 目录，文件级隔离避免冲突。
- **D13（ProjectStoreDescriptor::new 纯计算）**：`new` 纯计算路径不执行 I/O，目录创建延迟到首次写入。理由：避免在 async 上下文中执行同步阻塞 I/O。

# Open questions

所有用户决策点已确认（D5-D8），审视发现的 P0/P1 问题已全部修订到 spec（D9-D13），无阻塞项。

# Verification expectations

- `project_key()` 路径转换单测（已有 8 个 + 新增 `project_key_deterministic`）全部通过。
- `ProjectStoreDescriptor::dot_idea` 路径决策单测：默认模式 → 项目根 .idea，中心化模式 → 全局目录子路径；`new` 不执行 I/O。
- `AppConfig` 新增 `store_project_settings_in_project_root` 字段的 TOML 序列化/反序列化单测（`app_config_store_in_project_root_defaults_true` / `_roundtrip` / `_missing_uses_default`）。
- `AppConfig::config_dir()` 单测（默认路径 + `HEIMDALL_CONFIG_PATH` 隔离）。
- `ProjectInfo.dot_idea` 字段填充单测（含 `#[serde(alias = "config_dir")]` 兼容性）。
- 设置 API（`GET/PUT /api/settings/general`）E2E 测试（`frontend/tests/settings-general-test.mjs`）：含 CSRF 失败 403、无效请求体 400、正常 200 路径。
- 前端设置 UI 渲染 E2E 测试：复选框（`data-test`）+ 灰徽 + "Requires reload" 注释 + Apply 提示 `ElMessage` toast（`.el-message--info`）。
- 配置中心化模式下打开项目后文件系统状态集成测试（`frontend/tests/centralize-config-test.mjs`）：断言 `fs::exists(project_root/.idea) == false` + `fs::exists(config_dir/.idea/project_key/) == true`。
- 项目注销清理 E2E 测试：`DELETE /projects/:id` 返回 `orphaned_config_dir`，前端弹窗 `data-test="cleanup-config-dialog"`，确认后 `DELETE /projects/:id/config` 删除目录。
- `cargo build --release` 编译通过。
- `cargo test --release` 全部通过（含 panic=unwind 下 catch_unwind 有效）。
