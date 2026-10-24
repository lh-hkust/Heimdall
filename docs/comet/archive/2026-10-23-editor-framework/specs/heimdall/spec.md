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
- **大文件**：VFS API 返回 413（文件超过 `MAX_FILE_CONTENT_SIZE` 1 MiB，`AppError::payload_too_large`）时，编辑器显示占位提示（「文件过大（<size>），请使用外部编辑器打开」），不加载内容。前端兼容检查 400 和 413 状态码。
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
