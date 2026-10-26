## Requirement: centralize-config 配置中心化（T0: 3.2.4）

为 Heimdall 实现配置中心化机制，对齐 Rebased `NestedProjectStorePathManager` 等价实现，使项目级配置可选择存储到全局配置目录（`~/.heimdall/.idea/<project_key>/`）而非项目根目录的 `.idea/`。配置中心化须对齐 Rebased 当前用户感知行为：启用后项目根目录不产生 `.idea/`，项目配置迁移到全局目录子路径。

### 前置状态

以下代码锚点在 Build 前的状态（Build 阶段将新增/修改）：
- `backend/src/project/store.rs`：**不存在**，Build 阶段新建
- `AppConfig.store_project_settings_in_project_root` 字段：**不存在**，Build 阶段新增
- `GET/PUT /api/settings/general` 路由：**不存在**，Build 阶段新增
- `ProjectInfo.config_dir` 字段：**已存在但始终为 None**，Build 阶段填充为实际 dot_idea 路径
- `Settings.vue` 配置中心化卡片：**不存在**，Build 阶段新增
- `project_key()` 函数 + 8 个单测：**已存在**（3.1.1 阶段实现），Build 阶段复用不修改

### 两种存储模式

- **默认模式**（项目根存储）：`AppConfig.store_project_settings_in_project_root == true`（默认值）→ `dot_idea = <project_root>/.idea/`
- **配置中心化模式**（全局存储）：`AppConfig.store_project_settings_in_project_root == false` → `dot_idea = <config_dir>/.idea/<project_key>/`

其中 `<config_dir>` 是 Heimdall 全局配置目录（`~/.heimdall/`），由新增的 `AppConfig::config_dir()` 方法获取（返回 `config_file_path().parent()`，尊重 `HEIMDALL_CONFIG_PATH` 环境变量，确保测试隔离不污染用户配置目录）。`<project_key>` 由路径转换函数 `project_key(project_root)` 计算得出（沿用 Rebased `toRelativeWithNoDriveLetterSyntax()` 算法，已在 3.1.1 阶段实现，Build 阶段复用不修改）。

### ProjectStoreDescriptor

新增 `backend/src/project/store.rs` 模块，实现 `ProjectStoreDescriptor` 结构体，核心字段 `dot_idea: PathBuf`。签名：

```rust
pub struct ProjectStoreDescriptor {
    pub dot_idea: PathBuf,
}

impl ProjectStoreDescriptor {
    /// 计算项目配置存储路径（纯计算，无 I/O 副作用）。
    /// project_root 须为 canonicalize 后的绝对路径（由 open_project 保证）。
    /// config_dir 从 AppConfig::config_dir() 获取。
    /// store_in_project_root 从 AppState 读取（运行时可切换）。
    pub fn new(project_root: &Path, store_in_project_root: bool, config_dir: &Path) -> Self
}
```

路径决策逻辑严格对齐 Rebased `DotIdeaProjectStoreDescriptor.dotIdea`：
- 若 `store_in_project_root == true`：`dot_idea = project_root.join(".idea")`
- 若 `store_in_project_root == false`：`dot_idea = config_dir.join(".idea").join(project_key(project_root))`

`new` 纯计算路径，不创建目录。目录创建延迟到首次写入配置文件时（用 `tokio::fs::create_dir_all` async 版本），与现有 `AppConfig::save_atomic` 模式一致。

### AppConfig 新增字段与方法

`AppConfig` 新增字段：
- `store_project_settings_in_project_root: bool`（默认 `true`，对齐 Rebased 默认值）
- 加入 `Default` impl（`store_project_settings_in_project_root: true`）
- `#[serde(deny_unknown_fields, default)]` 容器级 default 会用 `Default` impl 填充缺失字段（现有 `partial_toml_missing_fields_use_defaults` 单测已验证此行为）

`AppConfig` 新增方法：
- `config_dir() -> PathBuf`：返回 `config_file_path().parent()`（尊重 `HEIMDALL_CONFIG_PATH` 环境变量），供 `ProjectStoreDescriptor::new` 和测试隔离使用

### AppState 新增字段

`AppState` 新增 `store_project_settings_in_project_root: bool` 字段（从 `AppConfig` 初始化），`PUT /api/settings/general` 同时更新内存值 + 持久化 config.toml。`open_project` 等 handler 从 `AppState` 读取当前值传给 `ProjectStoreDescriptor::new`。

### GeneralSettings 设置项

- 设置 ID/字段名：`store_project_settings_in_project_root`
- 持久化文件：`~/.heimdall/config.toml`（作为 `AppConfig` 的新字段，TOML 格式）
- 默认值：`true`（沿用 Rebased 默认，即默认仍写 `.idea` 到项目根）
- 设置分类：System Settings
- 切换需重启：Web 架构下不强制重启，切换后提示"已打开项目需重新加载以应用新配置"；设置 UI 显示 "Requires reload" 注释（与实际行为一致，非 "Requires restart"——Web 架构无需重启）
- 设置 UI：复选框（`data-test="store-project-settings-in-project-root"`）+ "Rebased setting" 灰徽 + "Requires reload" 注释 + Context Help tooltip

### .idea 目录内容（配置中心化迁移范围，全部保留不裁剪）

以下文件格式定义供后续项目级配置存储迁移 change 使用。本 change 仅交付路径决策（ProjectStoreDescriptor 计算 dot_idea 路径），不实现这些文件的实际读写：

- `modules.xml` 等价（模块图入口）→ `<dot_idea>/modules.toml`
- `misc.xml` 等价（项目级 SDK/编译设置）→ `<dot_idea>/misc.toml`
- `workspace.xml` 等价（打开的文件/窗口布局）→ `<dot_idea>/workspace.toml`
- `vcs.xml` 等价（VCS 映射）→ `<dot_idea>/vcs.toml`
- `.name` 等价（项目显示名）→ `<dot_idea>/.heimdall-name`（使用 `.heimdall-name` 而非 `.name`，避免与 IDEA 的 `.name` 冲突）
- `dictionaries/`、`runConfigurations/`、`shelf/` 等子目录 → `<dot_idea>/<subdir>/`

Heimdall 用 TOML 格式替代 Rebased 的 XML 序列化（对齐 Heimdall 现有 `config.toml` 配置格式），不引入 XML 序列化依赖。本 change 不实现这些文件的实际读写，仅定义格式与路径决策。spec 中"项目级配置读写到该目录"指路径决策后配置将存储到该目录（实际读写由后续 change 实现）。

### 与 IntelliJ IDEA .idea 目录的兼容性

- **配置中心化模式（false）**：dot_idea 重定向到全局目录，不碰项目根的 `.idea/`——与 IDEA 的 `.idea/` 不冲突。
- **默认模式（true，默认值）**：dot_idea = `project_root/.idea/`——与 IDEA 的 `.idea/` 同一目录。Heimdall 写 `.toml` 文件（modules.toml 等），IDEA 写 `.xml` 文件（modules.xml 等），文件名不冲突；但 `.name` 文件同名同路径，Heimdall 写入会覆盖 IDEA 的项目显示名。
- **兼容策略**：默认模式下 Heimdall 项目显示名文件使用 `.heimdall-name`（而非 IDEA 的 `.name`），避免覆盖 IDEA 的项目显示名。Heimdall 不读取/不覆盖 IDEA 的 XML 文件。本 change 不实现这些文件的实际读写，兼容策略供后续配置存储迁移 change 遵循。

### 配置中心化的实际行为

- 启用后项目根目录不产生 `.idea/`（项目根保持干净，Git working tree 不被污染）
- 项目仍可被识别（模块图从全局目录子路径读取，项目身份由项目根路径决定）
- 项目级配置存储路径为 `<config_dir>/.idea/<project_key>/`
- 跨设备不同步（全局配置目录本身不跨设备同步；项目相对路径因机器而异）
- 项目删除后全局残留无自动清理（残留目录需用户手工删除）；项目从最近列表注销时提示用户清理对应全局子目录
- 项目改名/移动后旧全局子目录残留，新位置生成新子目录，配置不自动迁移
- 启用模式不主动删除或迁移已有 `.idea/`，仅在下次 open_project 时切换写入位置
- 应用范围：全局设置，对所有项目生效，不能按项目单独配置

### 打开已有 .idea 的项目

- 启用配置中心化后打开已有 `.idea/` 的项目，`dot_idea` 计算为全局路径
- 项目根下的旧 `.idea/` 不被读取（因 `dot_idea` 已重定向）
- 不自动迁移或删除旧 `.idea/`（残留项目根，需用户手工清理）
- 项目以全新配置启动，后续配置写入全局目录子路径
- 打开项目时若 dot_idea 目录不存在，自动创建并以全新配置启动

### Web 架构说明

Heimdall 是 Rust 后端 + Vue 前端，后端运行在服务端/本地。"项目根"是后端文件系统上的路径（用户通过 `POST /api/projects` 传入 path，经 `dunce::canonicalize` 解析）。Web 架构下"项目根不在浏览器本地"指前端浏览器无法直接访问后端文件系统，而非项目根不在后端本地。默认模式仍会在后端项目根创建 `.idea/`；配置中心化模式将配置集中到后端 `~/.heimdall/.idea/`。默认值沿用 Rebased 的 `true`，不因 Web 架构改变。

### 切换时机

- `PUT /api/settings/general` 后，已打开项目的 dot_idea 路径**不立即变化**，仅在下次 `open_project` 时生效
- 已打开项目的 `ProjectInfo.config_dir` 不回填更新（保持打开时的值），前端提示"需重新加载"即关闭后重新打开
- 切换时未保存的配置更改按旧 dot_idea 路径保存（保持一致性），新配置从下次打开生效

### 路径转换边界

- `project_key` 接收的路径已由 `open_project` 的 `dunce::canonicalize` 保证为绝对物理路径
- 符号链接：canonicalize 后同一物理路径映射同一全局子目录
- 网络路径（UNC）：已有单测覆盖（`project_key_windows_unc_path` → `server\share\repo`）
- 超长路径/特殊字符：project_key 保留原字符，路径中的空格/中文会进入全局子目录名；若全局子目录创建失败（权限/超长路径/非法字符），记录 stderr 降级为 config_dir=None（内存临时配置不持久化），open_project 仍成功

### 权限与 IO 异常降级

- 全局子目录创建失败（权限不足/磁盘满）：记录 stderr，dot_idea 降级为内存临时配置（不持久化），open_project 仍成功但 config_dir 为 None
- 项目根 .idea 创建失败（默认模式，项目根只读）：同上降级
- config.toml 保存失败（PUT /api/settings/general 时磁盘满/权限不足）：返回 HTTP 500 + 错误信息，设置不更新
- config.toml 中 `store_project_settings_in_project_root` 字段值类型错误（如 `"yes"`）：整个 AppConfig 解析失败，触发 `load_from_file_or_default` 降级到 `Self::default()`（即 `true`）
- .idea 等价目录下的配置文件损坏（TOML 语法错误）：记录 stderr 并以空配置启动（不阻塞项目打开）

### 并发访问

- 多项目并发：各自全局子目录独立，无冲突
- 同项目多窗口：Heimdall 单后端，open_project 对同 id 项目 upsert 覆盖（不允许多实例），配置写入无并发冲突（单实例串行）

### API

- `GET /api/settings/general`：仅需 Host check（对齐现有 GET 端点惯例）。返回 JSON `{ "store_project_settings_in_project_root": <bool> }`
- `PUT /api/settings/general`：需 `check_csrf_and_host`（对齐现有 PUT 端点）。接收 JSON `{ "store_project_settings_in_project_root": <bool> }`，读取当前完整 AppConfig → 修改字段 → `save_atomic` 原子保存到 `config.toml` → 同时更新 AppState 内存值 → 返回更新后的设置。PUT 端点为单用户本地工具，可接受无并发保护（文档标注）

### 项目注销清理 API 契约

- `DELETE /projects/:id`（现有 close_project）：返回 `{ "closed": true, "orphaned_config_dir": "<path>" | null }`（仅配置中心化模式下返回非 null）
- 前端收到非 null 时弹出自定义对话框（`data-test="cleanup-config-dialog"`）"是否清理全局配置目录 <path>？"
- 用户确认后调用 `DELETE /projects/:id/config`（新增端点，需 CSRF）：删除该全局子目录，返回 `{ "cleaned": true }`
- 用户取消则保留，返回 `{ "cleaned": false }`
- 清理失败（权限/IO 错误）：返回 HTTP 500 + 警告信息，不阻塞注销

### ProjectInfo 字段名

`ProjectInfo.config_dir` 字段名有歧义（可理解为全局配置目录或项目配置目录），趁当前始终为 None（无数据迁移），改名为 `dot_idea`（对齐 Rebased `DotIdeaProjectStoreDescriptor.dotIdea` 语义）。`ProjectInfo` 有 `#[serde(deny_unknown_fields)]`，但当前所有写入点都是 None，不会有实际数据。旧 `projects.json` 中如有 `config_dir: null` 字段，反序列化会因 `deny_unknown_fields` 失败——但当前所有写入点都是 None 且会被新格式覆盖，无实际影响。为保持序列化兼容，用 `#[serde(alias = "config_dir")]`。

### 调用点统一接入

以下 4 处构造 `ProjectInfo` 的调用点均需接入 `ProjectStoreDescriptor::new` 计算 `dot_idea` 并填充 `ProjectInfo.dot_idea`：
1. `open_project`（api.rs ~207 行）
2. `init_standalone`（api.rs ~1599 行）
3. `clone_repo`（api.rs ~1763 行）
4. `clone_repo` 内另一处（api.rs ~1557 行）

### 保留的现有行为（不变量）

- `project_key()` 路径转换算法与 8 个单测保持不变（仅补充文档注释说明双重用途：VFS 缓存键 + 配置中心化路径组件）
- `AppConfig` 现有字段（port、api_prefix、max_body_size、max_recent_projects）行为不变
- 配置加载优先级（环境变量 > 配置文件 > 默认值）不变
- `~/.heimdall/config.toml` 原子保存（temp + rename）不变
- `deny_unknown_fields` + `serde(default)` 反序列化策略不变
- Rust 依赖保持 `tokio current_thread` flavor

### Scenario: 默认模式下 dot_idea 计算为项目根 .idea 目录
Given AppConfig.store_project_settings_in_project_root 为 true（默认值）
When 调用 ProjectStoreDescriptor::new(project_root, store_in_project_root=true, config_dir)
Then dot_idea 字段等于 project_root.join(".idea")
And ProjectStoreDescriptor::new 不执行任何 I/O 操作（纯计算路径）
And 项目级配置将读写到该目录（实际读写由后续 change 实现，本 change 仅交付路径决策）

### Scenario: 配置中心化模式下 dot_idea 计算为全局目录子路径
Given AppConfig.store_project_settings_in_project_root 为 false
When 调用 ProjectStoreDescriptor::new(project_root, store_in_project_root=false, config_dir)
Then dot_idea 字段等于 config_dir.join(".idea").join(project_key(project_root))
And 项目根下不产生 .idea 目录
And 项目级配置将读写到该全局目录子路径（实际读写由后续 change 实现，本 change 仅交付路径决策）

### Scenario: 配置中心化模式下项目根不产生 .idea 目录
Given AppConfig.store_project_settings_in_project_root 为 false
When 通过 POST /api/projects 打开一个新项目
Then 项目根目录下不创建 .idea 目录（断言 fs::exists(project_root/.idea) == false）
And 项目配置存储到 config_dir/.idea/project_key/ 目录（断言 fs::exists(config_dir/.idea/project_key/) == true）

### Scenario: 路径转换——Linux 路径（由现有 project_key_linux_path 单测覆盖）
Given project_key 函数
When 对路径 /home/user/projects/foo（Linux）调用
Then 返回 "home/user/projects/foo"（去掉开头 /）

### Scenario: 路径转换——Windows 路径（由现有 project_key_windows_path 单测覆盖）
Given project_key 函数
When 对路径 D:\dev\foo（Windows）调用
Then 返回 "D\dev\foo"（对齐 Rebased replaceFirst(':', '\\') 替换第一个冒号，合并连续分隔符，再去掉开头分隔符）

### Scenario: 路径转换——同一项目根路径多次打开映射到同一全局子目录
Given project_key 函数
When 对同一项目根路径多次调用
Then 每次返回相同结果（无随机性、无时间戳）（新增 project_key_deterministic 单测：assert_eq!(project_key(&p), project_key(&p))）

### Scenario: 启用配置中心化后打开已有 .idea 的项目
Given AppConfig.store_project_settings_in_project_root 为 false
And 项目根下已有旧 .idea/ 目录
When 打开该项目
Then ProjectInfo.dot_idea 等于 Some(config_dir/.idea/project_key/)（正向断言：配置从全局目录读取）
And 全局目录下存在 modules.toml（项目以全局配置启动）
And 项目根下的旧 .idea/ 内容不影响项目配置（可通过写入不同内容到两处配置，断言项目读取的是全局配置验证）
And 旧 .idea/ 不自动迁移或删除（残留需用户手工清理）

### Scenario: 项目移动/改名后旧全局子目录残留
Given 项目 A 的全局子目录为 config_dir/.idea/path_A/
When 测试用 fs::rename(path_A, path_new) 模拟项目移动后重新打开
Then 新位置生成新全局子目录 config_dir/.idea/path_new/
And 旧全局子目录 config_dir/.idea/path_A/ 残留（断言 fs::exists == true，无自动清理）

### Scenario: 项目从最近列表注销时提示清理全局子目录
Given 项目 A 在最近项目列表中且全局子目录为 config_dir/.idea/path_A/
When 用户从最近列表移除项目 A（DELETE /projects/:id）
Then 返回 JSON { "closed": true, "orphaned_config_dir": "config_dir/.idea/path_A/" }（仅配置中心化模式下返回非 null）
And 前端弹出自定义对话框（data-test="cleanup-config-dialog"）提示"是否清理全局配置目录 config_dir/.idea/path_A/？"
And 用户确认后调用 DELETE /projects/:id/config 删除该全局子目录，返回 { "cleaned": true }
And 用户取消则保留，返回 { "cleaned": false }

### Scenario: 设置面板复选框可切换
Given 设置面板已渲染（复选框带 data-test="store-project-settings-in-project-root" 属性）
When 用户切换 "Store project settings in the project root directory" 复选框
Then 复选框状态切换成功
And 复选框旁显示 "Rebased setting" 灰徽
And 复选框旁显示 "Requires reload" 注释

### Scenario: 切换后点击 Apply 提示重新加载
Given 用户在设置面板切换了 store_project_settings_in_project_root 复选框
When 用户点击 Apply
Then 显示 ElMessage toast（选择器 .el-message--info），文本包含"重新加载"
And 设置 UI 显示 "Requires reload" 注释（与实际行为一致，非 "Requires restart"）

### Scenario: GET /api/settings/general 返回当前设置
Given 应用已启动且 store_project_settings_in_project_root 为 true（默认）
When 调用 GET /api/settings/general（仅需 Host check）
Then 返回 HTTP 200 且 JSON { "store_project_settings_in_project_root": true }

### Scenario: PUT /api/settings/general 更新设置并原子保存
Given 应用已启动
When 调用 PUT /api/settings/general（需 check_csrf_and_host）传入 { "store_project_settings_in_project_root": false }
Then 返回 HTTP 200 且 JSON { "store_project_settings_in_project_root": false }
And config.toml 被原子更新（temp + rename）且包含 store_project_settings_in_project_root = false
And AppState 内存中的 store_project_settings_in_project_root 同步更新为 false

### Scenario: PUT /api/settings/general CSRF 失败返回 403
Given 应用已启动
When 调用 PUT /api/settings/general 传入缺失或错误 X-Heimdall-CSRF header
Then 返回 HTTP 403

### Scenario: PUT /api/settings/general 无效请求体返回 400
Given 应用已启动
When 调用 PUT /api/settings/general 传入 { "store_project_settings_in_project_root": "not_a_bool" }
Then 返回 HTTP 400

### Scenario: AppConfig 新增 store_project_settings_in_project_root 字段默认为 true
Given AppConfig::default()
When 读取 store_project_settings_in_project_root 字段
Then 值为 true（对齐 Rebased 默认值）（单测 app_config_store_in_project_root_defaults_true）

### Scenario: AppConfig TOML 序列化/反序列化保留新字段
Given AppConfig { store_project_settings_in_project_root: false, ..Default::default() }
When 序列化为 TOML 再反序列化
Then store_project_settings_in_project_root 字段为 false（单测 app_config_store_in_project_root_roundtrip）

### Scenario: config.toml 缺失 store_project_settings_in_project_root 字段时使用默认值 true
Given config.toml 仅包含 port = 3000
When 反序列化 AppConfig
Then store_project_settings_in_project_root 使用默认值 true（单测 app_config_missing_store_in_project_root_uses_default）

### Scenario: config.toml 字段值类型错误降级到默认值
Given config.toml 包含 store_project_settings_in_project_root = "yes"（非 bool）
When AppConfig::load() 加载配置
Then 整个 AppConfig 解析失败，触发 load_from_file_or_default 降级到 Self::default()（即 store_project_settings_in_project_root = true）

### Scenario: AppConfig::config_dir() 返回配置目录路径
Given HEIMDALL_CONFIG_PATH 未设置
When 调用 AppConfig::config_dir()
Then 返回 ~/.heimdall/（config_file_path().parent()）

### Scenario: AppConfig::config_dir() 尊重 HEIMDALL_CONFIG_PATH 环境变量
Given HEIMDALL_CONFIG_PATH 设置为 /tmp/test/config.toml
When 调用 AppConfig::config_dir()
Then 返回 /tmp/test/（而非 ~/.heimdall/，确保测试隔离不污染用户配置）

### Scenario: ProjectInfo.dot_idea 填充为实际 dot_idea 路径
Given 打开项目时计算 ProjectStoreDescriptor
When 构造 ProjectInfo
Then dot_idea 字段填充为 Some(dot_idea)（之前 config_dir 为 None，现改名为 dot_idea）
And 字段使用 #[serde(alias = "config_dir")] 保持序列化兼容（单测验证）

### Scenario: 全局子目录创建失败时降级为内存临时配置
Given 配置中心化模式且 config_dir/.idea/project_key/ 创建失败（权限不足）
When 打开项目
Then 记录 stderr 错误
And ProjectInfo.dot_idea 为 None（内存临时配置不持久化）
And open_project 仍成功返回

### Scenario: 打开项目时 dot_idea 目录不存在则自动创建
Given 配置中心化模式且 config_dir/.idea/project_key/ 不存在
When 打开项目
Then 自动创建该目录并以全新配置启动

## Requirement: editor-framework 编辑器框架（3.2.2）

为 Heimdall 建立编辑器框架，使文件可被打开、渲染、编辑并保存到工作区，支持文本渲染、行号、折叠、高亮、文件类型识别、TextMate 语法高亮（含 Vue Bundle）。编辑器框架对齐 Rebased 编辑器用户感知行为，为后续 Diff UI、Annotate、Git Gutter 等上层模块提供编辑器集成基础。本次为阶段 1 平台核心的 3.2.2 编辑器，依赖 3.1.1 应用配置（已交付）、3.1.3 虚拟文件系统（已交付）；不实现 Diff 编辑器、VCS Annotate/Git Gutter、设置 UI 编辑器配置项、文件索引与全文搜索（属后续阶段）。

### 编辑器引擎与技术栈

编辑器文本区使用 **CodeMirror 6**（npm 包 `@codemirror/view`、`@codemirror/state`、`@codemirror/commands`、`@codemirror/language`、`@codemirror/autocomplete`、`@codemirror/search`）。CodeMirror 6 是轻量级（~150KB gzip）专为 Web 设计的编辑器库，原生支持行号、折叠、多光标、语法高亮、查找替换，Vue 3 友好。编辑器实例封装为 Vue 3 组件 `EditorPane.vue`，由 Pinia store `editor.js` 管理状态。

TextMate 语法高亮使用前端 **vscode-textmate**（npm 包 `vscode-textmate`）+ **oniguruma-as**（WASM，npm 包 `oniguruma-as` 或 `vscode-oniguruma`）实现。TextMate Bundles 作为前端静态资源打包（从 Rebased `plugins/textmate/lib/bundles/` 移植 6 种核心语言 + Vue Bundle）。

### 文件打开流程

用户从变更列表（ChangeFileList）、项目树双击文件，或从其他入口触发文件打开时，前端 `editor` store 调用 VFS API `GET /api/vfs/:project_id/file?path=<relative>` 获取文件内容（`VirtualFileContent { path, metadata, content, encoding }`）。编辑器 Tab 容器 `EditorTabBar.vue` 管理已打开文件列表，`EditorPane.vue` 渲染当前激活文件的编辑器。

- **FileEditorManager**：前端 `editor` store 充当 FileEditorManager 角色，维护 `openTabs: Array<{ path, content, dirty, fileType }>` 和 `activeTab: string | null`。
- **打开文件**：`openFile(path)` → 检查是否已打开（命中则激活）→ 未打开则调用 VFS API 获取内容 → 添加到 openTabs → 设为 activeTab → `mainView` 切换到 `'editor'`。
- **关闭文件**：`closeTab(path)` → 如有未保存变更弹出确认 → 从 openTabs 移除 → 激活相邻 Tab 或回退到 diff 视图。
- **关闭其他**：`closeOthers(path)` → 关闭除当前 Tab 外所有 Tab（有未保存变更的弹出确认）。
- **窗口标题**：打开文件后，`document.title` 更新为 `<文件名> — Heimdall`。
- **失败状态**：VFS API 返回 404 或加载失败时，编辑器区域显示失败面板（文件路径 + 错误信息 + 重试按钮）。
- **空状态**：无文件打开时（openTabs 为空），编辑器区域显示空状态组件（提示文案 + 拖拽文件到编辑器提示）。

### 编辑器视图

- **单一编辑器**：`EditorPane.vue` 渲染单个 CodeMirror 6 编辑器实例，含文本区、Gutter（行号）、折叠标记。
- **分屏**：支持水平/垂直拆分。分屏时 `EditorTabBar` 下挂多个 `EditorPane`，共享同一 Tab 列表（`store.openTabs`），每个 pane 独立激活 Tab（`activeTab` / `activeTab2`），允许在两个 pane 中查看不同文件。用 CSS Flexbox 实现分屏布局（`flex-direction: row/column`）。分屏动作通过工具栏按钮触发。
- **标签页**：`EditorTabBar.vue` 渲染 Tab 列表，每个 Tab 显示文件名 + 文件类型图标 + 修改标记（dirty dot）+ 关闭按钮。Tab 切换点击切换，Tab 关闭点击关闭按钮或中键关闭。
- **编辑器骨架**：加载文件内容时（异步请求中），先显示编辑器骨架（占位 DOM——灰色行条 + 闪烁动画），内容加载完成后渲染真实编辑器。

### 编辑器内容渲染

- **行号**：CodeMirror 6 `@codemirror/gutter` `lineNumbers()` 扩展提供绝对行号。支持绝对行号与相对行号切换（通过编辑器设置切换 `lineNumberFormatter`）。
- **折叠**：CodeMirror 6 `@codemirror/language` `foldGutter()` + `indentationFold` 提供基于缩进的代码折叠。点击折叠图标（▶/▼）折叠/展开代码块。
- **高亮**：CodeMirror 6 `Decoration` API 支持文本范围高亮。搜索高亮通过 `@codemirror/search` 的 `highlightSelectionMatches` 实现。
- **Soft Wrap**：CodeMirror 6 `EditorView.lineWrapping` 扩展启用软换行。
- **字体**：编辑器使用等宽字体（`Cascadia Mono`, `Consolas`, `monospace` fallback），支持字体大小配置（通过 `EditorState.theme()` 动态调整 `fontSize`）。
- **颜色**：编辑器颜色方案通过 CodeMirror 6 `HighlightStyle` + `syntaxHighlighting` 实现，对齐 TextMate scope → CSS 颜色映射。
- **Bidi**：CodeMirror 6 原生支持双向文本（Bidi）渲染，依赖浏览器原生 Bidi 算法。

### 编辑器交互

- **光标**：CodeMirror 6 原生支持多光标（`EditorState.selection`），Ctrl+Click 添加光标。先实现单光标验收，多光标作为原生能力启用。
- **选择**：CodeMirror 6 原生支持文本选择（鼠标拖拽、Shift+Click、键盘 Shift+方向键）。
- **滚动**：CodeMirror 6 原生支持滚动（滚动条、鼠标滚轮、触控板）。
- **复制粘贴**：CodeMirror 6 原生支持 Ctrl+C/Ctrl+V（浏览器剪贴板 API）。
- **查找替换**：CodeMirror 6 `@codemirror/search` `openSearchPanel` 提供 Ctrl+F/Ctrl+R 查找替换面板。
- **保存**：Ctrl+S 触发 `saveFile(path)` → 调用 `PUT /api/vfs/:project_id/file?path=<relative>` 写入文件内容 → 成功后清除 dirty 标记。
- **Inlay**：CodeMirror 6 `Decoration.widget` 支持内联元素渲染（预留接口，本次不实现 Inlay 内容）。
- **Gutter**：CodeMirror 6 `@codemirror/gutter` 支持自定义 Gutter（预留接口，本次不实现 Git Gutter）。

### 文件类型识别

前端维护扩展名 → FileType 映射表（静态声明，`frontend/src/editor/fileTypes.js`）：

| 扩展名 | FileType | TextMate scopeName | 语言 |
|--------|----------|-------------------|------|
| .rs | rust | source.rust | Rust |
| .ts | typescript | source.ts | TypeScript |
| .vue | vue | source.vue | Vue |
| .json | json | source.json | JSON |
| .yaml/.yml | yaml | source.yaml | YAML |
| .md | markdown | text.html.markdown | Markdown |
| 其他 | plaintext | — | 纯文本（无高亮） |

- **二进制文件**：VFS API 返回 `encoding: "hex"` 时，编辑器显示占位提示（「二进制文件，无法渲染」+ 文件大小信息），不渲染内容。
- **大文件**：VFS API 返回 413（文件超过 `MAX_FILE_CONTENT_SIZE` 1 MiB）时，编辑器显示占位提示（「文件过大（<size>），请使用外部编辑器打开」），不加载内容。
- **文件编码**：VFS `read_file_content` 尝试 UTF-8 解码，成功返回 `encoding: "text"`；失败返回 `encoding: "hex"`（二进制）。编辑器仅处理 `encoding: "text"` 的文件。UTF-8 BOM 由 VFS 显式剥离（`String::from_utf8` 后 `strip_prefix('\u{FEFF}')`——`String::from_utf8` 本身不剥离 BOM，需显式处理）。

### TextMate 语法高亮

前端使用 `vscode-textmate` + `oniguruma-as`（WASM）实现 TextMate 语法高亮。

- **Bundles 加载**：从 Rebased `plugins/textmate/lib/bundles/` 移植以下 Bundle 目录到前端 `frontend/src/editor/bundles/`：
  - `rust/`（含 `package.json`、`language-configuration.json`、`syntaxes/rust.tmLanguage.json`）
  - `typescript-basics/`（含 TypeScript 语法）
  - `vue/`（含 `package.json` + `syntaxes/` 下 7 个语法文件：`vue.tmLanguage.json`、`vue-directives.json`、`vue-interpolations.json`、`vue-sfc-script-leading-operator-fix.json`、`vue-sfc-style-variable-injection.json`、`markdown-vue.json`、`mdx-vue.json`）
  - `json/`
  - `yaml/`
  - `markdown-basics/`
- **Bundle 解析**：`vscode-textmate` `Registry` 加载 `package.json` 中声明的 `grammars`，解析 `.tmLanguage.json`（JSON 格式 plist），注册 scopeName → grammar 映射。
- **Tokenizer**：`vscode-textmate` `IGrammar.tokenizeLine2(line, state)` 逐行 tokenize，产出 token + scope。CodeMirror 6 `StreamLanguage` 或自定义 `ViewPlugin` 消费 token 流生成 `Decoration.mark` 高亮。
- **Scope → 颜色映射**：维护 scope → CSS class 映射表（`frontend/src/editor/theme.js`），将 TextMate scope（如 `keyword.control.rust`）映射到 CodeMirror 6 `HighlightStyle` 的 tag 或自定义 CSS class。
- **正则引擎**：`oniguruma-as` WASM 提供 Oniguruma 正则引擎（vscode-textmate 依赖）。WASM 文件（~200KB）作为静态资源打包，首次使用时异步初始化。
- **缓存**：vscode-textmate `Registry` 内部缓存已解析的 grammar 和编译的正则，无需额外缓存层。
- **Vue Bundle 特殊处理**：Vue Bundle 包含 7 个语法文件，`vue.tmLanguage.json` 是主语法，其余 6 个（directives、interpolations、sfc-script-leading-operator-fix、sfc-style-variable-injection、markdown-vue、mdx-vue）通过 `embeddedLanguages` 或 `injectTo` 组合。vscode-textmate 的 `Registry` 原生支持 `embeddedLanguages` 和 `injectTo`。

### 语法高亮渲染流程

1. 用户打开文件，`editor` store 根据 `fileTypes.js` 映射表确定 FileType 和 scopeName。
2. 若 FileType 有对应 TextMate scopeName，`vscode-textmate` `Registry.loadGrammar(scopeName)` 加载 grammar。
3. CodeMirror 6 自定义 `ViewPlugin` 监听文档变更，逐行调用 `grammar.tokenizeLine2(line, state)` 获取 token。
4. Token 的 scope 通过 scope → CSS class 映射转换为 `Decoration.mark` 高亮。
5. 非 TextMate 支持的文件类型（plaintext）无高亮，以纯文本显示。
6. 字体由 CodeMirror 6 `EditorView.theme` 配置。

### 文件保存 API

新增后端端点 `PUT /api/vfs/:project_id/file?path=<relative>`：

- **请求体**：`{ "content": "<UTF-8 文本内容>" }`
- **行为**：将 content 以 UTF-8 写入 `project_root/relative_path` 对应的工作区文件。
- **安全校验**：`sanitize_path`（拒绝 `..` 段）+ `ensure_within`（确保路径在 repo root 内）。
- **CSRF 保护**：写端点须校验 `X-Heimdall-CSRF` header（复用现有 `validate_csrf` 中间件）。
- **Host 校验**：防 DNS rebinding（复用现有 Host 校验逻辑）。
- **错误处理**：路径不存在返回 404；路径是目录返回 400；写入失败返回 500。
- **VFS 缓存失效**：写入成功后调用 `vfs.refresh(project_root, relative_path)` 刷新缓存，使文件变更监听器与缓存保持一致。
- **文件大小限制**：请求体大小受 `AppConfig.max_body_size`（默认 1 MiB）限制。

### 编辑器 Tab 容器接口

编辑器 Tab 容器接口（供 3.2.1 UI 框架并行任务约定）：

- `EditorTabBar.vue`：Tab 容器组件，props: `tabs: Array<Tab>`, `activeTab: String`；emits: `open(path)`, `close(path)`, `close-others(path)`, `activate(path)`。
- `EditorPane.vue`：编辑器面板组件，props: `tab: Tab`；emits: `save(path, content)`, `dirty-change(path, dirty)`。
- `Tab` 类型：`{ path: String, content: String, dirty: Boolean, fileType: String, loading: Boolean, error: String | null }`。
- `editor` store（Pinia）：state `openTabs`, `activeTab`；actions `openFile(path)`, `closeTab(path)`, `closeOthers(path)`, `saveFile(path)`, `activateTab(path)`。

### 编辑器集成到 RepoView

在 `RepoView.vue` 的 `el-main` 主区域新增 `mainView: 'editor'` 视图模式：

- 用户从变更列表点击文件名时，调用 `editor.openFile(path)` 并设置 `mainView = 'editor'`。
- `mainView === 'editor'` 时渲染 `EditorTabBar` + `EditorPane`（或空状态/失败面板/骨架）。
- 编辑器视图与 diff/conflict/graph/blame 视图互斥（通过 `mainView` 切换）。
- 关闭最后一个 Tab 时，`mainView` 回退到 `'diff'`。
- 不破坏现有 diff/conflict/graph/blame 视图切换逻辑。

### Scenario: 从变更列表打开文件并编辑保存

WHEN 用户在变更列表中点击一个 `.rs` 文件
THEN 编辑器 Tab 区域打开该文件，显示在新的 Tab 中
AND 标签栏显示文件名 `xxx.rs` 和 Rust 文件类型图标
AND 窗口标题更新为 `xxx.rs — Heimdall`
AND 编辑器渲染文件内容，Rust 语法高亮正确（keyword、string、comment、type 等不同颜色）
AND 行号显示在左侧 Gutter
WHEN 用户编辑文件内容（输入文本）
THEN Tab 标题旁显示修改标记（dirty dot）
WHEN 用户按 Ctrl+S
THEN 文件内容保存到工作区
AND 修改标记消失
AND VFS 缓存刷新

### Scenario: 打开不存在的文件

WHEN 用户尝试打开一个不存在的文件路径
THEN 编辑器区域显示失败面板
AND 失败面板显示文件路径和「文件不存在」错误信息
AND 提供重试按钮

### Scenario: 无文件打开时显示空状态

WHEN 编辑器 Tab 列表为空（无文件打开）
THEN 编辑器区域显示空状态组件
AND 空状态显示提示文案「未打开文件」和操作提示

### Scenario: 大文件占位

WHEN 用户尝试打开一个超过 1 MiB 的文件
THEN VFS API 返回 413 错误
AND 编辑器显示占位提示「文件过大（<size>），请使用外部编辑器打开」
AND 不加载文件内容

### Scenario: 二进制文件占位

WHEN 用户尝试打开一个二进制文件（如 .png）
THEN VFS API 返回 `encoding: "hex"`
AND 编辑器显示占位提示「二进制文件，无法渲染」
AND 显示文件大小信息

### Scenario: Vue 单文件组件语法高亮

WHEN 用户打开一个 `.vue` 文件
THEN Vue Bundle 的 7 个语法文件全部加载
AND template 块高亮为 HTML 语法
AND script 块高亮为 TypeScript/JavaScript 语法
AND style 块高亮为 CSS/SCSS 语法
AND Vue 指令（v-if、v-for 等）高亮正确
AND Vue 插值（{{ }}）高亮正确

### Scenario: 分屏编辑

WHEN 用户点击「水平分屏」按钮
THEN 编辑器区域水平拆分为两个 pane
AND 每个 pane 有独立的 Tab 列表
AND 当前文件在新 pane 中打开
WHEN 用户点击「垂直分屏」按钮
THEN 编辑器区域垂直拆分为两个 pane

### Scenario: 多 Tab 管理

WHEN 用户打开多个文件
THEN Tab 栏显示所有已打开文件的 Tab
WHEN 用户点击某个 Tab
THEN 该 Tab 激活，编辑器显示对应文件内容
WHEN 用户点击 Tab 关闭按钮
THEN 该 Tab 关闭（如有未保存变更弹出确认）
AND 相邻 Tab 激活
WHEN 用户右键 Tab 选择「关闭其他」
THEN 除当前 Tab 外所有 Tab 关闭

### Scenario: 文件外部变更刷新

WHEN 文件在工作区被外部修改（如 git checkout）
THEN VFS 文件变更监听器触发缓存失效
AND 编辑器下次访问时重新加载文件内容
AND 如编辑器中有未保存变更，提示用户冲突

### Scenario: 未知文件类型纯文本显示

WHEN 用户打开一个 `.xyz` 扩展名的文件（不在文件类型映射表中）
THEN 编辑器以纯文本模式显示文件内容
AND 无语法高亮
AND 行号正常显示
