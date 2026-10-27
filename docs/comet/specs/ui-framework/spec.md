# UI 框架完整目标规格

> 对齐 Rebased UI 框架规格（L1 报告 `analysis/ui-editor/README.md` §2、§7、§8、§9、§11）。
> 本 Spec 定义 Heimdall UI 框架的用户可见行为与验收场景。
> **视觉还原约束**：界面效果须还原桌面端 Rebased（IntelliJ IDEA 经典 UI）的视觉风格，用 Web 技术（Vue 3 + CSS）实现。包括：三栏 stripe 的方形小图标按钮、菜单栏的下拉菜单风格、工具栏的扁平图标按钮、状态栏的信息栏布局、项目树的树形缩进与图标、经典配色（亮色主题浅灰背景/深色边框/蓝色选中高亮）。不直接套用 Element Plus 默认主题。

## Requirement: Main Window Layout

主窗口采用 IDE 式三栏布局，包含菜单栏、主工具栏、左/右/下三栏工具窗口 stripe、编辑器区域、状态栏。窗口标题显示当前打开的文件名与项目名。窗口大小与位置在关闭后重启仍保持。

### Scenario: A1 主窗口三栏布局渲染

WHEN 用户启动应用并打开一个项目
THEN 主窗口显示菜单栏（File/Edit/View/Navigate/Help）、主工具栏（打开项目/设置/刷新/主题切换按钮）、左栏 stripe（含 Project View 按钮）、右栏 stripe（空占位）、下栏 stripe（空占位）、编辑器区域（显示空状态"No file open"）、状态栏（显示项目名、分支名、Git 状态摘要）
AND 三栏 stripe 初始仅左栏显示 Project View，右栏与下栏为空 stripe 占位

### Scenario: A2 窗口标题显示文件与项目名

WHEN 用户在项目树中点击一个文件打开
THEN 窗口标题显示格式为 `filename — project-name`
WHEN 用户关闭文件（无文件打开）
THEN 窗口标题显示 `project-name`
WHEN 无项目打开时
THEN 窗口标题显示产品名 `Heimdall`

### Scenario: A3 窗口边界持久化

WHEN 用户调整窗口大小与位置后关闭应用
THEN 窗口边界（x, y, width, height, maximized）通过 `PUT /api/ui/window-bounds` 持久化到后端
WHEN 用户重新启动应用
THEN 通过 `GET /api/ui/window-bounds` 恢复窗口大小与位置

## Requirement: Project Frame Capability

Project Frame Capability 机制通过 id 标识 Frame 类型，承载 `reopenWhenHidden`、`toolWindowLayoutProfile`、`excludedActions` 三类静态策略。Capability 枚举包含 `WELCOME_EXPERIENCE`、`SUPPRESS_VCS_UI`、`SUPPRESS_PROJECT_VIEW`、`FORCE_DISABLE_FILE_COLORS`、`SUPPRESS_BACKGROUND_ACTIVITIES`、`SUPPRESS_INDEXING_ACTIVITIES`、`EXCLUDE_FROM_WINDOW_SWITCH_ORDER`、`EXCLUDE_FROM_PROJECT_WINDOW_SWITCH_ORDER`。欢迎屏 Frame 注入 `WELCOME_EXPERIENCE`、`SUPPRESS_VCS_UI`、`SUPPRESS_PROJECT_VIEW`、`SUPPRESS_INDEXING_ACTIVITIES` capability，抑制非必要 UI。

### Scenario: Welcome Frame capability 抑制

WHEN 无项目打开时显示 Welcome Tab
THEN Welcome Frame 注入 `WELCOME_EXPERIENCE`、`SUPPRESS_VCS_UI`、`SUPPRESS_PROJECT_VIEW`、`SUPPRESS_INDEXING_ACTIVITIES` capability
AND VCS 相关工具窗口（Changes/Commit）不显示
AND Project View 工具窗口不显示
AND 状态栏不显示 Git 状态摘要

## Requirement: Tool Window Mechanism

工具窗口支持左/右/下三栏 stripe 布局。工具窗口支持注册、显示、隐藏、停靠。工具窗口内支持多 Tab 切换。工具窗口的初始显示状态由布局 Profile 定义。

### Scenario: A4 工具窗口显示与隐藏

WHEN 用户点击左栏 stripe 上的 Project View 按钮
THEN Project View 工具窗口在左栏展开显示
WHEN 用户再次点击 Project View stripe 按钮
THEN Project View 工具窗口隐藏（stripe 按钮仍显示）
WHEN 用户点击下栏 stripe 上的 Changes 按钮
THEN Changes 工具窗口在下栏展开显示

### Scenario: A5 工具窗口多 Tab

WHEN 左栏工具窗口区域同时注册了 Project View 与 Changes 两个工具窗口
THEN 工具窗口顶部显示两个 Tab（Project View、Changes）
WHEN 用户点击 Changes Tab
THEN 工具窗口内容切换为 Changes 视图

## Requirement: Project Tree

项目树显示项目内容根下的文件与目录。项目树支持懒展开（点击目录节点加载子层）。文件变更后可手动刷新。项目树支持上下文菜单与文件操作。

### Scenario: A6 项目树显示与懒展开

WHEN 用户打开一个 Git 项目
THEN 左侧 Project View 工具窗显示文件树，根节点为项目根目录
AND 每个目录节点可点击展开（调用 `GET /projects/:id/tree?path=<subdir>` 加载子层）
AND 每个文件节点显示对应图标（文件夹/文件/Git 状态标注）
AND `.git` 目录不显示
WHEN 用户点击刷新按钮
THEN 项目树重新加载根目录，保留已展开的目录状态

### Scenario: A7 项目树上下文菜单与文件操作

WHEN 用户右键文件节点
THEN 显示上下文菜单（新建文件、删除、重命名、复制路径）
WHEN 用户选择"删除"
THEN 弹出确认对话框，确认后删除文件（调用后端 API）
AND 项目树自动刷新

## Requirement: Theme and Icons

默认 UI 风格为经典 UI（三栏 stripe + 经典图标）。主题支持颜色方案切换（至少默认 + 暗色 + 1 套附加）。图标用 SVG 内联，主题切换后图标颜色适配。

### Scenario: A8 主题切换

WHEN 应用启动
THEN 默认显示经典 UI 风格（亮色主题）
WHEN 用户点击主工具栏的主题切换按钮
THEN 主题在亮色 → 暗色 → github 风格之间循环切换
AND 整个 UI 即时刷新（CSS 变量重写）
WHEN 用户切换到暗色主题
THEN 所有 UI 元素（菜单栏、工具栏、stripe、项目树、状态栏）颜色适配暗色主题

### Scenario: A9 应用图标显示

WHEN 应用窗口标题栏显示
THEN 显示 Heimdall 应用图标（SVG 内联）
WHEN Welcome 屏显示
THEN Welcome 区域显示 Heimdall 应用图标、产品名 `Heimdall`、motto
WHEN 主题切换后
THEN 图标颜色适配当前主题（通过 `currentColor`）

## Requirement: Settings UI Framework

设置入口为 Ctrl+Alt+S 快捷键或 File→Settings 菜单。设置对话框按树形组织，顶层分组至少包含 Appearance & Behavior、Editor、Version Control。设置支持搜索。设置变更保存后生效。Rebased 独家设置项显示"Rebased setting"徽标。

### Scenario: A10 设置对话框打开与树形组织

WHEN 用户按下 Ctrl+Alt+S 或点击 File→Settings
THEN 打开设置对话框
AND 左侧树形结构至少包含三个顶层分组：Appearance & Behavior、Editor、Version Control
AND 每个分组下有对应的设置页面

### Scenario: A11 设置搜索、保存与徽标

WHEN 用户在设置对话框顶部搜索栏输入关键词（如"theme"）
THEN 设置项按 title 与 keywords 过滤，仅显示匹配的设置项
WHEN 用户修改一个设置项（如切换主题）并点击 OK
THEN 设置变更保存到 localStorage 或后端，并即时生效
WHEN 设置对话框中显示 Rebased 独家设置项（如"Log 默认在编辑器"、"Non-modal Welcome 默认启用"）
THEN 该设置项旁边显示"Rebased setting"徽标（灰色标签）

## Requirement: Non-modal Welcome Screen

无项目打开时，在编辑器区域显示 Welcome Tab（而非独立路由页面）。Welcome 左侧显示最近项目列表。Welcome 支持打开项目、新建项目、克隆 Git 仓库入口。Welcome 支持文件拖拽打开。Welcome 显示品牌信息。

### Scenario: A12 Welcome Tab 显示与项目入口

WHEN 无项目打开时
THEN 编辑器区域显示 Welcome Tab（标题为"Welcome"）
AND Welcome 左侧显示最近项目列表（对接 `GET /projects` 返回的项目列表）
AND Welcome 右侧显示 Theme 切换器与 Startup 行为切换器
AND Welcome 提供三个入口按钮：打开项目、新建项目、克隆 Git 仓库
WHEN 用户点击"打开项目"
THEN 弹出文件夹选择器，选择目录后打开项目
WHEN 用户点击"克隆 Git 仓库"
THEN 弹出克隆对话框

### Scenario: A13 Welcome 品牌显示与文件拖拽

WHEN Welcome Tab 显示
THEN Welcome 区域顶部显示 Heimdall 应用图标、产品名 `Heimdall`、motto `A git client based on the Intellij platform`
WHEN 用户拖拽一个文件夹到 Welcome 区域
THEN 触发打开项目（调用 `POST /projects {path}` 打开拖拽的目录）

## Requirement: Initial Project View

打开目录作为项目后，IdeFrame 创建主窗口，装配工具窗口 stripe。Project View（左栏）显示文件树。编辑器区域显示空状态。状态栏显示在底部。

### Scenario: A14 打开项目后初始界面

WHEN 用户从 Welcome 打开一个目录作为项目
THEN 主窗口切换到项目视图
AND 左栏 Project View 工具窗显示文件树（对接 `GET /projects/:id/tree`）
AND 编辑器区域显示空状态（"No file open" 或 Welcome Tab）
AND 状态栏显示在底部，包含当前项目名、分支名、Git 状态摘要（clean/有变更/有冲突）
AND 左栏 stripe 可见 Project View 按钮，下栏 stripe 可见 Changes 按钮

## Requirement: Build and Test Verification

前端构建、后端构建、E2E 套件全量通过。现有 Git 功能在新 UI 框架下正常工作。

### Scenario: A15 构建与测试通过

WHEN 执行 `cd frontend && npm run build`
THEN 构建通过，无编译错误
WHEN 执行 `cargo build --release --manifest-path backend/Cargo.toml`
THEN 构建通过（含新增 window-bounds API）
WHEN 执行 `bash scripts/run-verification.sh`
THEN 现有 E2E 套件全量通过，含新增 ui-framework-test.mjs

### Scenario: A16 现有 Git 功能不回退

WHEN 用户在新 UI 框架下打开一个 Git 项目
THEN 现有 Git 功能（变更列表、暂存/取消暂存、提交、分支切换、Diff 查看、Log 图、Blame、Stash、Tag、Merge、Rebase、Cherry-pick、Revert、Worktree、Submodule、Remote 管理）全部正常工作
AND 现有 RepoView 组件迁移到工具窗口布局中，功能不回退

## Requirement: Visual Restoration of IntelliJ Classic UI

界面效果须还原桌面端 Rebased（IntelliJ IDEA 经典 UI）的视觉风格，用 Web 技术（Vue 3 + CSS）实现，不套用 Element Plus 默认主题。

### Scenario: A17 IntelliJ 经典 UI 视觉还原

WHEN 用户启动应用查看主窗口
THEN 主窗口的视觉风格还原 IntelliJ IDEA 经典 UI：
AND 菜单栏约 24px 高，白底深色文字，hover 浅蓝高亮，点击展开下拉菜单带边框阴影
AND 主工具栏约 28px 高，扁平图标按钮（约 24×24px），hover 浅灰高亮
AND 左/右/下三栏 stripe 约 24px 宽/高，方形小图标按钮（约 24×24px），active 蓝色背景
AND 工具窗口标题栏含标题文字 + 齿轮图标 + 收起箭头
AND 项目树还原经典树形缩进（每层约 16px 缩进），文件夹/文件图标约 16×16px，蓝色选中高亮
AND 状态栏约 20px 高，浅灰背景，左侧显示项目名+分支名+Git 状态
AND 亮色主题配色：浅灰背景（#f5f5f5）、深色边框（#d1d5d9）、蓝色选中高亮（#4a87d6）
AND 暗色主题配色：深灰背景（#2b2b2b）、浅灰边框（#3c3f41）、蓝色选中高亮（#2d4f8a）
AND 不出现 Element Plus 默认的圆角卡片/阴影/Material 风格组件外观
