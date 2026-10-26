# Outcome

为 Heimdall 建立完整的 UI 框架，对齐 Rebased 经典 UI 风格与用户感知行为，使后续编辑器、Diff、VCS Log、Changes 视图等上层 UI 模块可在此框架之上并行开发。重构现有 MVP 前端代码（当前为扁平路由切换式布局），建立三栏工具窗口 stripe 布局、项目树、主题与图标体系、设置 UI 框架、Non-modal Welcome Screen。

# Scope

## Source coverage

来源文档目录：`<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-1-platform-core\01-ui-framework.md`

### 来源单元 1：提案 §3.1 主窗口布局
- 定位：`01-ui-framework.md` 第 47-56 行，§3.1
- 读取状态：complete
- 保留语义：三栏工具窗口 stripe（左/右/下）、编辑器拆分区、状态栏、可选菜单栏与主工具栏
- 可执行内容：
  - 主窗口三栏 stripe + 编辑器区 + 状态栏布局
  - 自定义标题栏（setFileTitle）、全屏切换（toggleFullScreen）、窗口边界持久化
  - Project Frame Capability 机制（id 标识、reopenWhenHidden、toolWindowLayoutProfile、excludedActions）
  - Capability 枚举：WELCOME_EXPERIENCE、SUPPRESS_VCS_UI、SUPPRESS_PROJECT_VIEW 等
  - 欢迎屏 Frame 与项目 Frame 共存（Non-modal Welcome Screen）
- Spec 位置：`specs/ui-framework/spec.md` §Main Window Layout、§Project Frame Capability
- 验收 ID：A1、A2、A3
- 覆盖状态：covered

### 来源单元 2：提案 §3.2 工具窗口机制
- 定位：`01-ui-framework.md` 第 58-66 行，§3.2
- 读取状态：complete
- 保留语义：左/右/下三栏 stripe 布局、注册/显示/隐藏/停靠/浮动/拆分、多 Tab、内嵌编辑器
- 可执行内容：
  - 工具窗口三栏 stripe 显示与隐藏
  - 工具窗口多 Tab（TabbedContent、SingleContent、ComboContent）
  - 工具窗口内嵌编辑器（ToolWindowInEditorSupport）预留
  - 启动时激活/隐藏/独占显示策略（ProjectFrameUiPolicy）
- Spec 位置：`specs/ui-framework/spec.md` §Tool Window Mechanism
- 验收 ID：A4、A5
- 覆盖状态：covered

### 来源单元 3：提案 §3.3 项目树
- 定位：`01-ui-framework.md` 第 68-76 行，§3.3
- 读取状态：complete
- 保留语义：项目内容根下文件与目录、异步刷新、上下文菜单、拖拽剪切复制粘贴删除、Select In Project View
- 可执行内容：
  - 项目树显示文件与目录（对接已有 `GET /projects/:id/tree` API）
  - 文件变更后异步刷新
  - 上下文菜单
  - 拖拽、剪切、复制、粘贴、删除文件
- Spec 位置：`specs/ui-framework/spec.md` §Project Tree
- 验收 ID：A6、A7
- 覆盖状态：covered

### 来源单元 4：提案 §3.4 主题与图标
- 定位：`01-ui-framework.md` 第 78-88 行，§3.4
- 读取状态：complete
- 保留语义：经典 UI 风格、颜色方案切换、图标三层体系、主题切换动态刷新
- 可执行内容：
  - 默认经典 UI 风格（三栏 stripe + 经典图标）
  - 主题颜色方案切换（至少默认 + 1 套附加）
  - 应用图标体系（SVG 内联）
  - 主题切换后图标动态刷新
- Spec 位置：`specs/ui-framework/spec.md` §Theme and Icons
- 验收 ID：A8、A9
- 覆盖状态：covered

### 来源单元 5：提案 §3.5 设置 UI 框架
- 定位：`01-ui-framework.md` 第 90-98 行，§3.5
- 读取状态：complete
- 保留语义：设置入口（File 菜单/工具栏/快捷键/Find Action）、树形组织、Configurable 接口、搜索、变更广播、Rebased 徽标
- 可执行内容：
  - 设置对话框（Ctrl+Alt+S 或 File 菜单打开）
  - 树形组织（Appearance & Behavior、Editor、Version Control 至少三个顶层分组）
  - 设置搜索
  - 设置变更保存生效
  - Rebased 独家设置项显示"Rebased setting"徽标
- Spec 位置：`specs/ui-framework/spec.md` §Settings UI Framework
- 验收 ID：A10、A11
- 覆盖状态：covered

### 来源单元 6：提案 §3.6 欢迎屏（Non-modal）
- 定位：`01-ui-framework.md` 第 100-112 行，§3.6
- 读取状态：complete
- 保留语义：Non-modal Welcome Screen（默认启用）、编辑器 Tab 形式显示、左侧最近项目列表、右侧 Theme/Keymap/Startup 切换器、打开/新建/克隆入口、文件拖拽、品牌显示
- 可执行内容：
  - 无项目时编辑器区域显示 Welcome Tab
  - Welcome 左侧显示最近项目列表
  - 打开项目、新建项目、克隆 Git 仓库入口
  - 文件拖拽打开
  - Welcome 显示品牌（图标、产品名、motto）
  - Welcome Frame 注入 WELCOME_EXPERIENCE 等 capability
- Spec 位置：`specs/ui-framework/spec.md` §Non-modal Welcome Screen
- 验收 ID：A12、A13
- 覆盖状态：covered

### 来源单元 7：提案 §3.7 打开项目后的初始界面
- 定位：`01-ui-framework.md` 第 114-124 行，§3.7
- 读取状态：complete
- 保留语义：IdeFrame 创建主窗口、工具窗口布局 Profile 初始化、编辑器区域空状态、状态栏底部
- 可执行内容：
  - 打开目录作为项目后，Project View 显示文件树
  - Changes/Commit 工具窗口在左侧或下方显示
  - 编辑器区域显示空状态或默认 Tab
  - 状态栏显示在底部
- Spec 位置：`specs/ui-framework/spec.md` §Initial Project View
- 验收 ID：A14
- 覆盖状态：covered

### 背景单元（不要求验收 ID）
- 提案 §4 实现要点（决策问题）：技术选型决策参考，本次实现用 Web 前端框架（Vue 3 + CSS Grid/Flexbox）+ CSS 变量主题 + SVG 内联图标。覆盖状态：background。
- 提案 §6 关键参考代码路径：Rebased 源码路径索引，供实现参考。覆盖状态：background。
- 提案 §7 风险与缓解：大仓库项目树性能用虚拟列表，工具窗口先固定三栏后迭代拆分。覆盖状态：background。

## 本次交付范围

1. **主窗口布局重构**：从现有路由切换式（ProjectList → RepoView）重构为 IDE 式三栏布局（菜单栏 + 主工具栏 + 左/右/下 stripe + 编辑器区 + 状态栏），窗口标题显示当前文件与项目名
2. **工具窗口机制**：左/右/下三栏 stripe，支持注册、显示、隐藏、停靠；工具窗口内多 Tab；Project View（左）、Changes/Commit（左/下）默认显示
3. **项目树**：对接已有 `GET /projects/:id/tree` API，支持懒展开、异步刷新、上下文菜单、拖拽/剪切/复制/粘贴/删除
4. **主题与图标体系**：CSS 变量主题系统（默认经典 + 暗色 + 至少 1 套附加颜色方案），SVG 内联图标体系，主题切换动态刷新
5. **设置 UI 框架**：设置对话框（Ctrl+Alt+S），树形组织（Appearance & Behavior、Editor、Version Control 等），设置搜索，设置变更保存生效，Rebased 徽标
6. **Non-modal Welcome Screen**：无项目时编辑器区显示 Welcome Tab，左侧最近项目列表，打开/新建/克隆入口，文件拖拽，品牌显示
7. **窗口边界持久化**：窗口大小/位置在关闭后重启保持
8. **前端架构重构**：从现有扁平组件结构重构为模块化布局组件体系（layout/、toolwindow/、projecttree/、theme/、settings/、welcome/）

# Non-goals

- **不实现编辑器视图与文本渲染**（3.2.2 编辑器提案范围）：编辑器区仅显示空状态或 Welcome Tab
- **不实现 Diff UI**（3.3.3 Diff 框架提案范围）
- **不实现 VCS Log UI**（3.3.4 VcsLog 框架提案范围）：工具窗口 stripe 预留 VCS Log 位置但不实现内容
- **不实现配置中心化**（3.2.4 配置中心化提案范围）：设置项存储用现有 localStorage + 后端配置
- **不实现 Action EP 机制**：简化为命令模式 + Place 判断，不引入 IntelliJ 的完整 Action EP 扩展点
- **不实现工具窗口浮动/拆分**：本次仅固定三栏停靠，浮动与拆分留后续迭代
- **不实现 Scope Pane**：搜索结果作为项目树另一种 Pane 留后续迭代
- **不实现 Navbar**：顶部导航栏留后续迭代
- **不实现多显示器窗口边界处理**：仅单显示器场景
- **不实现 9 套附加颜色方案**：本次仅默认 + 暗色 + 1 套附加（github 风格），其余留后续迭代
- **不重构后端 API**：后端 API 保持不变，仅前端重构

# Acceptance examples

- **A1**：启动应用，显示主窗口，包含菜单栏（File/Edit/View/Navigate/Help）、主工具栏（打开项目/设置/刷新/主题切换）、左/右/下三栏 stripe、编辑器区域、状态栏。三栏 stripe 初始仅左栏显示 Project View，右栏与下栏为空 stripe 占位。
- **A2**：窗口标题显示当前打开的文件名与项目名（格式：`filename — project-name`）；无文件打开时显示 `project-name`；无项目时显示产品名 `Heimdall`。
- **A3**：窗口大小与位置在关闭后重启仍保持（通过后端 `PUT /api/ui/window-bounds` 持久化，重启后 `GET /api/ui/window-bounds` 恢复）。
- **A4**：工具窗口可在左/右/下三栏 stripe 显示与隐藏（点击 stripe 按钮切换）；支持停靠模式（固定在 stripe 内）。
- **A5**：工具窗口内支持多 Tab 切换（如左侧工具窗口可含 Project View 与 Changes 两个 Tab）。
- **A6**：打开项目后，左侧 Project View 工具窗显示文件树（对接 `GET /projects/:id/tree`），支持懒展开（点击目录节点加载子层），文件变更后可手动刷新。
- **A7**：右键文件节点显示上下文菜单（新建文件、删除、重命名、复制路径）；支持删除文件操作（调用后端 API）。
- **A8**：默认显示经典 UI 风格（亮色主题）；可切换到暗色主题与至少 1 套附加颜色方案（github 风格）；主题切换后整个 UI 即时刷新。
- **A9**：应用图标在窗口标题栏与 Welcome 屏显示（SVG 内联）；主题切换后图标颜色适配。
- **A10**：Ctrl+Alt+S 或 File→Settings 菜单可打开设置对话框；设置按树形组织，至少包含 Appearance & Behavior、Editor、Version Control 三个顶层分组。
- **A11**：设置支持搜索（在设置对话框顶部搜索栏输入关键词过滤设置项）；设置变更后保存并生效（主题切换即时生效，其他设置保存到 localStorage 或后端）；Rebased 独家设置项（如 Log 默认在编辑器、Non-modal Welcome 默认启用）显示"Rebased setting"徽标。
- **A12**：无项目打开时，在编辑器区域显示 Welcome Tab（而非独立路由页面）；Welcome 左侧显示最近项目列表（对接 `GET /projects`）；可从 Welcome 打开项目、新建项目、克隆 Git 仓库。
- **A13**：Welcome 显示品牌信息（Heimdall 图标、产品名、motto）；支持文件拖拽打开（拖拽文件夹到 Welcome 区域触发打开项目）。
- **A14**：打开目录作为项目后，Project View 显示文件树（左栏）；编辑器区域显示空状态（"No file open" 或 Welcome Tab）；状态栏显示在底部（显示当前项目名、分支名、Git 状态摘要）。
- **A15**：`cd frontend && npm run build` 通过；`cargo build --release` 通过（后端新增 window-bounds API）；现有 E2E 套件（`run-verification.sh`）全量通过（含新增 ui-framework-test.mjs）。
- **A16**：现有 Git 功能（变更列表、提交、分支、Diff、Log 等）在新 UI 框架下正常工作——现有 RepoView 组件迁移到工具窗口布局中，功能不回退。
- **A17**：主窗口视觉风格还原 IntelliJ IDEA 经典 UI（菜单栏约 24px 高白底深字 hover 浅蓝高亮、主工具栏约 28px 高扁平图标按钮、三栏 stripe 约 24px 方形小图标按钮 active 蓝色背景、工具窗口标题栏含齿轮+收起箭头、项目树经典树形缩进 16px/层+16px 图标+蓝色选中高亮、状态栏约 20px 高浅灰背景、亮色主题 #f5f5f5/#d1d5d9/#4a87d6、暗色主题 #2b2b2b/#3c3f41/#2d4f8a），不出现 Element Plus 默认圆角卡片/阴影/Material 风格。

# Constraints and invariants

- **向后兼容不变量**：后端 `/repos/:id/*` 系列 API 不变；`/projects` 系列 API 不变；前端 Git 功能不回退。
- **端口与测试不变量**：测试端口固定 `HEIMDALL_PORT=2652`；单实例后端；E2E 套件单次有超时、失败即停。
- **技术栈不变量**：前端保持 Vue 3 + Element Plus + Pinia + Vue Router；不引入新的 UI 框架或状态管理库。
- **后端最小改动**：后端仅新增 `GET/PUT /api/ui/window-bounds` 端点用于窗口边界持久化，不重构现有 API。
- **CSS 变量主题**：主题系统用 CSS 自定义属性（`--heimdall-bg`、`--heimdall-fg` 等），主题切换重写 CSS 变量即可，不引入 CSS-in-JS。
- **SVG 内联图标**：图标用 Vue 组件包装 SVG 内联，不引入 Icon Font 或雪碧图。
- **IntelliJ 经典 UI 视觉还原**：界面效果须还原桌面端 Rebased（IntelliJ IDEA 经典 UI）的视觉风格，包括：stripe 按钮的方形小图标样式、菜单栏的下拉菜单风格、工具栏的扁平图标按钮、状态栏的信息栏布局、项目树的树形缩进与图标、经典配色（亮色主题的浅灰背景/深色边框/蓝色选中高亮）。用 CSS 精细还原桌面端外观，不直接套用 Element Plus 默认主题。
- **虚拟列表**：项目树大目录（>500 条目）用虚拟列表渲染，仅渲染可视区域节点。
- **模块化前端架构**：前端 `src/` 下按功能模块组织（`layout/`、`toolwindow/`、`projecttree/`、`theme/`、`settings/`、`welcome/`），不保留扁平 `components/` 结构。
- **提交规范**：Conventional Commits，subject 中文；不直接提交到 main；squash 合并。
- **工作区隔离**：开发在 `.worktrees/ui-framework` worktree 中进行，主工作区不受干扰。

# Decisions

- **D1 主窗口布局技术方案**：用 CSS Grid 实现三栏 stripe 布局（`grid-template-columns: auto 1fr auto` + `grid-template-rows: auto 1fr auto`），而非 Flexbox 或第三方布局库。理由：CSS Grid 天然适合二维布局（行+列同时控制），三栏 stripe + 编辑器区 + 状态栏是经典 IDE 二维布局，Grid 比 Flexbox 更简洁。现有 MVP 用 Element Plus 的 `el-container/el-aside/el-main` 是 Flexbox 方案，缺乏对三栏 stripe 的精细控制。**视觉还原约束**：布局尺寸、间距、边框颜色须还原 IntelliJ IDEA 经典 UI 的视觉比例（如 stripe 宽度约 24px 图标 + 12px padding，菜单栏高度约 24px，工具栏高度约 28px，状态栏高度约 20px）。
- **D2 工具窗口机制实现**：工具窗口用 Vue 3 组合式函数（`useToolWindow`）管理注册/显示/隐藏状态，stripe 按钮用自定义组件（非 Element Plus 组件），以对齐 Rebased 经典 UI 的 stripe 按钮外观。工具窗口内容用动态组件（`<component :is="...">`）渲染。理由：Element Plus 无原生 stripe 组件，自定义实现更灵活且对齐 Rebased 外观。**视觉还原约束**：stripe 按钮还原 IntelliJ 经典 UI 的方形小图标按钮样式（约 24×24px，hover 高亮，active 蓝色背景），工具窗口标题栏还原经典样式（标题文字 + 齿轮图标 + 收起箭头）。
- **D3 项目树虚拟列表**：项目树用 `vue3-virtual-scroll-list` 或自实现虚拟列表（仅渲染可视区域节点）。目录节点懒展开（点击展开时调用 `GET /projects/:id/tree?path=<subdir>`）。理由：大仓库（如 Linux kernel）项目树可达百万文件，常规 DOM 树渲染会卡死浏览器。
- **D4 主题系统 CSS 变量**：主题用 CSS 自定义属性定义在 `:root` 下，主题切换通过修改 `document.documentElement.dataset.theme` 属性触发 CSS 变量重写。颜色方案（默认/暗色/github 风格）用预定义的 CSS 变量集合。理由：CSS 变量是浏览器原生能力，零运行时开销，主题切换即时生效，不需要 CSS-in-JS 库。
- **D5 图标体系 SVG 内联**：图标用 Vue 单文件组件包装 SVG 内联（`IconFolder.vue`、`IconFile.vue`、`IconGitBranch.vue` 等），通过 `currentColor` 适配主题。理由：SVG 内联支持动态颜色（`fill="currentColor"`）、无需额外 HTTP 请求、可按需 tree-shaking。
- **D6 设置 UI 树形组织**：设置对话框用 Element Plus `el-dialog` + `el-tree` + `el-form` 组合，设置项实现 `Configurable` 接口（`{ id, title, render(), apply() }`）。设置搜索用前端过滤（遍历设置项 title 与 keywords）。理由：Element Plus 已有树形与表单组件，无需引入额外设置 UI 库。
- **D7 Non-modal Welcome Screen 实现**：Welcome Tab 在编辑器区域显示（复用编辑器 Tab 容器接口），Welcome 内容独立渲染。左侧 Panel 复用项目树组件显示最近项目列表（对接 `GET /projects`）。理由：对齐 Rebased Non-modal Welcome Screen 设计——Welcome 以编辑器 Tab 形式显示在项目窗口中，而非独立 Frame。
- **D8 窗口边界持久化**：新增后端 `GET/PUT /api/ui/window-bounds` 端点，窗口边界（x, y, width, height, maximized）持久化到 `~/.heimdall/ui-config.json`。理由：前端无法直接持久化窗口边界（浏览器环境无窗口管理 API），需后端配合。但 Heimdall 是桌面应用（Rust 后端启动浏览器窗口），后端可管理窗口边界。
- **D9 前端架构模块化**：`src/` 下按功能模块组织：`layout/`（IdeFrame、Stripe、StatusBar）、`toolwindow/`（ToolWindowManager、ToolWindowPane、各工具窗口内容）、`projecttree/`（ProjectTreeView、TreeNode、虚拟列表）、`theme/`（ThemeProvider、颜色方案、CSS 变量）、`settings/`（SettingsDialog、Configurable 接口、各设置页）、`welcome/`（WelcomeTab、WelcomeLeftPanel、WelcomeRightTab）。现有 `components/` 下的 Git 功能组件迁移到 `toolwindow/changes/` 与 `toolwindow/commit/`。现有 `stores/` 保留，新增 `stores/toolwindow.js`、`stores/theme.js`。理由：模块化组织使后续编辑器、Diff、VCS Log 等上层 UI 模块可清晰定位扩展点。
- **D10 菜单栏实现**：菜单栏用自定义 Vue 组件（非 Element Plus `el-menu`），对齐 Rebased 经典 UI 的菜单栏外观（File/Edit/View/Navigate/Help 顶层菜单）。菜单项触发 Action（命令模式），Action 根据 Place 判断可见性。理由：Element Plus `el-menu` 是横向导航菜单，不适合 IDE 式下拉菜单栏。**视觉还原约束**：菜单栏还原 IntelliJ 经典 UI 的菜单栏外观（约 24px 高，白底深色文字，hover 浅蓝高亮，点击展开下拉菜单带边框阴影）。
- **D11 状态栏实现**：状态栏用自定义 Vue 组件，显示当前项目名、分支名、Git 状态摘要（clean/有变更/有冲突）。状态栏内容从 `useRepoStore` 与 `useProjectStore` 获取数据。理由：对齐 Rebased `IdeStatusBarImpl` 的用户可见行为。**视觉还原约束**：状态栏还原 IntelliJ 经典 UI 的信息栏外观（约 20px 高，浅灰背景，左侧显示项目名+分支名+Git 状态，右侧显示只读/编码等状态图标）。
- **D12 工具窗口布局 Profile**：工具窗口的初始显示状态由布局 Profile 定义（`ProjectViewToolWindowFactory` 等工厂注册到 `ToolWindowManager`）。默认 Profile：左侧 Project View + Changes，右侧空，下方空。理由：对齐 Rebased `ProjectFrameUiPolicy` 的 `startupToolWindowIdToActivate` 与 `toolWindowIdsToHideOnStartup`。

# Open questions

（所有用户决策已解决，无阻塞项）

# Verification expectations

- `cd frontend && npm run build` 通过
- `cargo build --release --manifest-path backend/Cargo.toml` 通过（后端新增 window-bounds API）
- 现有 E2E 套件（`run-verification.sh`）全量通过
- 新增 UI 框架专项 E2E 测试覆盖 A1-A16
