# Outcome

为 Heimdall 建立编辑器框架，使文件可被打开、渲染、编辑并保存到工作区，支持文本渲染、行号、折叠、高亮、文件类型识别、TextMate 语法高亮（含 Vue Bundle）。编辑器框架对齐 Rebased 编辑器用户感知行为，为后续 Diff UI、Annotate、Git Gutter 等上层模块提供编辑器集成基础。

# Scope

## Source coverage

来源文档：`<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-1-platform-core\02-editor.md`

| 来源单元 | 定位 | 读取状态 | 保留语义 | Spec 位置 | 验收 ID | 覆盖状态 | 理由 |
|---------|------|---------|---------|-----------|---------|---------|------|
| §1 目标与范围 | 提案第 1 节 | complete | 可执行 | spec.md §1 | A1-A7 | covered | 编辑器框架目标与范围 |
| §2 上游依赖 | 提案第 2 节 | complete | 可执行 | spec.md §2 | — | background | 依赖 VFS(3.1.3)、配置(3.1.1)、UI框架(3.2.1) |
| §3.1 文件打开流程 | 提案第 3.1 节 | complete | 可执行 | spec.md §3.1 | A1 | covered | FileEditorManager + Tab 容器 |
| §3.2 编辑器视图 | 提案第 3.2 节 | complete | 可执行 | spec.md §3.2 | A7 | covered | 单一/分屏/标签页/骨架/空状态 |
| §3.3 编辑器内容渲染 | 提案第 3.3 节 | complete | 可执行 | spec.md §3.3 | A2 | covered | 行号/折叠/高亮/soft wrap/字体/颜色 |
| §3.4 编辑器交互 | 提案第 3.4 节 | complete | 可执行 | spec.md §3.4 | A3 | covered | 光标/选择/滚动/复制粘贴/查找替换/Inlay |
| §3.5 文件类型识别 | 提案第 3.5 节 | complete | 可执行 | spec.md §3.5 | A5 | covered | FileType 抽象 + 扩展名识别 + 二进制 + 编码 |
| §3.6 TextMate 语法高亮 | 提案第 3.6 节 | complete | 可执行 | spec.md §3.6 | A6 | covered | TextMate 引擎 + Bundles + Vue Bundle |
| §3.7 语法高亮渲染流程 | 提案第 3.7 节 | complete | 可执行 | spec.md §3.6.7 | A6 | covered | 渲染管线 |
| §4 实现要点 | 提案第 4 节 | complete | 背景 | — | — | background | 决策问题已由用户确认（见 Decisions） |
| §5 验收标准 | 提案第 5 节 | complete | 可执行 | spec.md §5 | A1-A7 | covered | 全部验收项映射 |
| §6 关键参考代码路径 | 提案第 6 节 | complete | 背景 | — | — | background | Rebased 参考代码定位 |
| §7 风险与缓解 | 提案第 7 节 | complete | 背景 | — | — | background | 风险已纳入实现策略 |
| §8 会话指引 | 提案第 8 节 | complete | 背景 | — | — | background | 开发顺序参考 |

## 功能范围

- 编辑器视图（对应 `platform/editor`、`platform/editor-ui-api`）。
- 文件打开流程（FileEditorManager + 编辑器 Tab 容器）。
- 文本渲染、行号、折叠、高亮。
- 文件类型识别（扩展名 → FileType → 语法高亮）。
- TextMate 语法高亮（含 Vue Bundle），前端 vscode-textmate 引擎。
- 文件编辑与保存（新增后端文件写入 API）。
- 分屏（水平/垂直）与标签页（多 Tab、关闭/关闭其他）。
- 编辑器骨架与空状态。

# Non-goals

- Diff 编辑器（由 3.3.3 Diff 框架提案负责）。
- VCS Annotate 与 Git Gutter（由 3.4.9 文件历史与 Annotate 提案负责）。
- 设置 UI 中的编辑器配置项（由 3.2.1 UI 框架提案的设置 UI 框架负责）。
- 文件索引与全文搜索（由 3.2.3 文件索引提案负责）。
- 全部 73 种 TextMate Bundles——优先实现 6 种核心语言（Rust、TypeScript、Vue、JSON、YAML、Markdown），其余按需扩展。
- Tab 拖拽重排（提案标注可选后置）。
- 多光标编辑的完整实现——先实现单光标，多光标作为 CodeMirror 6 原生能力启用但验收仅覆盖单光标。

# Acceptance examples

## A1: 文件打开

- 用户从项目树双击文件，编辑器打开该文件，显示在编辑器 Tab 区域。
- 标签栏显示文件名与文件类型图标。
- 窗口标题更新为当前文件名。
- 打开不存在的文件，显示失败面板。
- 无文件打开时，编辑器区域显示空状态。

## A2: 文本渲染

- 文本正确渲染，支持 UTF-8 编码。
- 行号显示在左侧 Gutter，支持绝对行号与相对行号切换。
- 支持代码折叠，点击折叠图标可折叠/展开代码块。
- 支持文本范围高亮（如搜索高亮）。
- 支持 soft wrap（长行软换行）。
- 支持字体族与字体大小配置。
- 支持双向文本（Bidi）渲染。

## A3: 编辑器交互

- 支持光标移动与文本选择。
- 支持复制粘贴（Ctrl+C/Ctrl+V）。
- 支持文件内查找替换（Ctrl+F/Ctrl+R）。
- 支持滚动（滚动条、鼠标滚轮、触控板）。
- 支持文件编辑后保存到工作区（Ctrl+S）。

## A4: 分屏与标签页

- 支持水平分屏与垂直分屏。
- 支持多 Tab 切换。
- 支持关闭 Tab、关闭其他 Tab。

## A5: 文件类型识别

- 根据扩展名识别文件类型（.rs → Rust，.ts → TypeScript，.vue → Vue）。
- 二进制文件显示占位提示而非乱码。
- 大文件（>10MB）显示占位提示或分块加载。
- 文件编码正确识别（UTF-8、UTF-8 BOM）。

## A6: TextMate 语法高亮

- Rust 文件语法高亮正确（keyword、string、comment、type 等不同颜色）。
- TypeScript 文件语法高亮正确。
- Vue 单文件组件语法高亮正确（template、script、style 三块）。
- JSON 文件语法高亮正确。
- YAML 文件语法高亮正确。
- Markdown 文件语法高亮正确。
- 未知文件类型以纯文本显示（无高亮）。
- Vue Bundle 的 7 个语法文件全部加载。

## A7: 编辑器骨架

- 打开大文件时，先显示编辑器骨架，再渲染内容。

# Constraints and invariants

- 保持 `tokio current_thread` flavor——不引入多线程 runtime。
- 前端内嵌为单个可执行文件（rust-embed），新增前端依赖（CodeMirror 6、vscode-textmate）须纳入 Vite 构建产物。
- 文件保存 API 须遵循现有 CSRF 保护机制（X-Heimdall-CSRF header）。
- 文件路径须经过 `sanitize_path` + `ensure_within` 校验（复用现有安全机制）。
- 大文件保护：超过 VFS `MAX_FILE_CONTENT_SIZE`（1 MiB）的文件不通过 JSON 端点加载，编辑器显示占位提示。
- 二进制文件不渲染内容，显示占位提示。
- TextMate Bundles 作为前端静态资源打包（不运行时从文件系统读取）。
- 不破坏现有 `/api/vfs/:id/file`、`/api/repos/:id/file` 端点行为。
- 编辑器集成不破坏现有 RepoView 的 diff/conflict/graph/blame 视图切换。

# Decisions

## D1: 编辑器引擎选型——CodeMirror 6

**决定**：使用 CodeMirror 6 作为编辑器文本区引擎。

**理由**：CodeMirror 6 是轻量级（~150KB gzip）专为 Web 设计的编辑器库，原生支持行号、折叠、多光标、语法高亮、查找替换，Vue 3 友好。与 Heimdall 的 Rust+Web 低内存定位一致。Monaco 体积过大（~2MB+ gzip），自研 contenteditable 开发量过大且边界 case 多。

## D2: 编辑器支持编辑+保存

**决定**：编辑器支持编辑文件内容并保存到工作区文件，新增 `PUT /api/vfs/:project_id/file` 端点写入文件内容。

**理由**：验收标准中的复制粘贴、多光标编辑等交互在只读模式下无意义。编辑器应支持完整的编辑-保存流程。新增后端文件写入 API，复用现有 `sanitize_path` + `ensure_within` 安全校验和 CSRF 保护。

## D3: TextMate 引擎——前端 vscode-textmate + vscode-oniguruma WASM

**决定**：在前端使用 npm 包 `vscode-textmate` + `vscode-oniguruma`（WASM）实现 TextMate 语法高亮。TextMate Bundles 作为前端静态资源打包。

**理由**：vscode-textmate 是成熟的 TextMate 实现，与 VSCode 一致，自带 oniguruma WASM 引擎（~466KB）。后端无需新增 Rust 依赖，避免自研 TextMate 引擎（plist 解析 + scope 匹配 + LRU 缓存）的大量开发量。

## D4: 编辑器 Tab 区域集成方式

**决定**：在 RepoView 的 `el-main` 主区域新增 `mainView: 'editor'` 视图模式，与现有 diff/conflict/graph/blame 并列。用户从变更列表/项目树打开文件时切换到 editor 视图。编辑器 Tab 容器（EditorTabBar + EditorPane）作为独立 Vue 组件实现。

**理由**：不破坏现有视图切换机制。编辑器作为主区域的一种视图模式，与 diff 等视图互斥显示。EditorTabBar 管理多 Tab，EditorPane 封装 CodeMirror 实例。

## D5: 文件类型识别——前端扩展名映射表

**决定**：在前端维护扩展名 → FileType 映射表（静态声明），不运行时探测文件内容。二进制文件通过 VFS `encoding: "hex"` 标识识别。

**理由**：扩展名映射覆盖绝大多数场景（.rs/.ts/.vue/.json/.yaml/.md 等）。运行时内容探测增加复杂度且 VFS 已处理二进制检测。文件编码由 VFS `read_file_content` 的 UTF-8 解码尝试处理。

## D6: TextMate Bundles 范围——6 种核心语言 + Vue Bundle

**决定**：优先打包 Rust、TypeScript、JSON、YAML、Markdown 5 种语言 Bundle + Vue Bundle（含 7 个语法文件）。其余语言按需扩展。

**理由**：提案验收标准要求 6 种语言高亮正确。Vue Bundle 是 Rebased 定制关键点，须完整移植。其余 67 种语言不在验收范围内，后续按需添加只需放入 bundles 目录。

# Open questions

所有用户可见决定已确认（D1-D6）。无未解决问题。

# Verification expectations

- 前端构建（`npm run build`）成功，CodeMirror 6 + vscode-textmate 依赖正确打包。
- 后端构建（`cargo build --release`）成功，新增文件保存端点编译通过。
- E2E 测试覆盖：文件打开、文本渲染、行号、折叠、语法高亮（6 种语言）、文件保存、分屏、标签页、空状态、大文件占位。
- 现有 E2E 套件不回归（diff/conflict/graph/blame 视图不受影响）。
