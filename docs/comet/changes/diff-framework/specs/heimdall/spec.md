## Requirement: diff-framework Diff 框架（3.3.3）

为 Heimdall VCS 平台抽象增加 Diff 框架，提供统一的文件内容比对能力，覆盖数据模型、Diff 算法、双栏 Diff Viewer、Diff 内容缓存与 Changes 视图入口。本次实现核心子集：DiffContent / ContentRevision / DiffRequest / DiffRequestChain 数据模型，similar crate 驱动的行级/Word 级/字符级/三方合并算法，纯 DOM 双栏 Diff Viewer（虚拟滚动 + Word 级高亮 + 同步滚动 + 折叠未变更区域），ContentRevisionCache 内存 LRU + 磁盘 SHA-256 持久化，以及 Changes 视图双击入口。三栏 Merge Viewer、Git Diff 命令集成入口（Git Log / Gutter / Annotate / Compare with Branch）由下游 3.4.6 / 3.4.7 / 3.4.10 change 实现。

### Scenario: DiffContent 抽象覆盖文件/文档/空内容

Given 后端 `backend/src/diff/model.rs` 定义 `DiffContent` 枚举，When 构造 `DiffContent::File { path, content }`，Then `content_type()` 返回 `"file"` 且 `get_content()` 返回原始字节；When 构造 `DiffContent::Document { content, charset, has_bom }`，Then `content_type()` 返回 `"document"` 且 `has_bom()` 反映传入值；When 构造 `DiffContent::Empty`，Then `content_type()` 返回 `"empty"` 且 `get_content()` 返回空字节切片。

### Scenario: ContentRevision 抽象版本化内容

Given `ContentRevision` trait 定义 `get_content` / `get_file` / `get_revision_number`，When 构造 `CurrentContentRevision { path }`，Then `get_file()` 返回该路径且 `get_revision_number()` 返回 `None`；When 构造 `ByteBackedContentRevision { path, sha, bytes }`，Then `get_content_as_bytes()` 返回字节切片且 `get_revision_number()` 返回 `Some(sha)`。

### Scenario: DiffRequest 体系支持 2-way 与 3-way

Given `DiffRequest` trait 与 `ContentDiffRequest` 子 trait，When 构造 `SimpleDiffRequest { title, contents: [left, right] }`，Then `get_contents().len() == 2` 且 `get_title() == title`；When 构造 `SimpleDiffRequest { contents: [local, base, remote] }`，Then `get_contents().len() == 3` 用于三方合并；When 构造 `ErrorDiffRequest { title, error }`，Then `get_title() == title` 且前端渲染时显示错误信息而非 Diff 内容。

### Scenario: DiffRequestChain 多文件顺序浏览

Given `DiffRequestChain` 持有 `Vec<DiffRequestProducer>`，When 构造 `DiffRequestChain::new(producers)` 含 3 个 producer，Then 链长度为 3 且按序调用 `producer.process()` 可分别获取 3 个 `DiffRequest`；When 文件列表本身需要异步加载（如大 commit），Then `AsyncDiffRequestChain` 先返回 `LoadingDiffRequest` 占位，后台完成后替换为实际 `DiffRequest`。

### Scenario: DiffRequestProducer 懒加载

Given `SimpleDiffRequestProducer` 通过 `ThrowableComputable` 包装构造逻辑，When 链浏览到第 N 个 producer，Then 才调用其 `process()` 实际加载该文件的 DiffRequest，前 N-1 个 producer 不被调用；When `process()` 返回 `Err`，Then 链返回 `ErrorDiffRequest` 占位且不影响其他文件浏览。

### Scenario: 行级 Diff 算法 compare_lines

Given `compare_lines(text1, text2, policy, indicator)` 基于 `similar::TextDiff::from_lines`，When 调用 `compare_lines("a\nb\nc", "a\nB\nc", DEFAULT, _)`，Then 返回 `Vec<LineFragment>` 标识第 2 行（1-based）有变更（`start1=1, end1=1, start2=1, end2=1, inner_fragments=[]`）；When 调用 `compare_lines("a\nb", "a\nb", DEFAULT, _)`，Then 返回空 Vec（无变更）；When 调用 `compare_lines("a\nb\nc\nd", "a\nc", DEFAULT, _)`，Then 返回 LineFragment 标识删除了第 2-3 行。

### Scenario: Word 级 Diff 算法 compare_words

Given `compare_words(text1, text2, policy, indicator)` 基于 `similar::TextDiff::from_words`（按 Unicode word boundary 切分），When 调用 `compare_words("hello world", "hello world foo", DEFAULT, _)`，Then 返回 word 级 fragments 标识新增 "foo"；When 调用 `compare_words("foo bar baz", "foo baz baz", DEFAULT, _)`，Then 返回 word 级 fragments 标识 "bar" 变为 "baz"。

### Scenario: 字符级 Diff 算法 compare_chars

Given `compare_chars(text1, text2, policy, indicator)` 基于 `similar::TextDiff::from_chars`，When 调用 `compare_chars("abc", "axc", DEFAULT, _)`，Then 返回字符级 fragments 标识 'b' 变为 'x'；When 调用 `compare_chars("abc", "abc", DEFAULT, _)`，Then 返回空 Vec。

### Scenario: 三方合并算法 compare_lines_three_way

Given `compare_lines_three_way(base, ours, theirs, policy, indicator)` 复用现有 `diff3_blocks` LCS 锚点逻辑（迁移到 `algo.rs` 模块），When ours 与 theirs 都修改了同一行且内容不同，Then 返回 type=`"conflict"` 的对齐块；When ours 修改、theirs 未修改，Then 返回 ours 版本无冲突块；When ours 与 theirs 都修改且内容相同，Then 返回该版本无冲突块。

### Scenario: ComparisonPolicy 三档策略

Given `ComparisonPolicy` 枚举，When `DEFAULT`，Then 按原字符逐字节比较；When `TRIM_WHITESPACES`，Then 比较前 trim 行尾与行首空白；When `IGNORE_WHITESPACES`，Then 比较时忽略所有空白字符；且策略切换不破坏 `compare_lines`/`compare_words`/`compare_chars` 三套算法的接口签名。

### Scenario: DiffTooBigException 阈值触发

Given 阈值常量 `DIFF_TOO_BIG_LINE_THRESHOLD = 50000`，When 输入文件行数 > 50000，Then `compare_lines` 返回 `Err(DiffTooBigException)`，错误信息含行数与阈值；When 输入文件行数 ≤ 50000，Then 正常返回 Vec<LineFragment>。

### Scenario: ContentRevisionCache 内存 LRU

Given `ContentRevisionCache` 持有 `SoftHardCacheMap`（5 soft + 5 hard LRU），When 第一次请求 SHA `abc123`，Then 调用底层 git 拉取内容并写入内存 LRU；When 第二次请求同一 SHA，Then 直接从内存 LRU 返回不调用 git；When 内存 LRU 容量超 5 个 hard，Then 淘汰最久未使用项。

### Scenario: ContentRevisionCache 磁盘持久化

Given 完整 SHA-256 内容缓存到内存时同步写入 `.heimdall/diff-cache/<sha>` 磁盘文件，When 进程重启后第一次请求同一 SHA，Then 先从磁盘读取并加载到内存 LRU 再返回；When 传入 `"HEAD"` 或分支名，Then 返回错误 `"动态引用不可缓存，必须使用完整 SHA-256"`。

### Scenario: SoftHardCacheMap 5+5 LRU

Given `SoftHardCacheMap` 持有 5 个 soft slot 与 5 个 hard slot，When 写入第 6 个条目，Then soft 区淘汰最旧项；When soft 区某项被访问，Then 提升到 hard 区（如 hard 区已满则淘汰 hard 最旧项）；当缓存命中由 `get_from_cache` 返回，未命中由 `get_or_load_as_bytes` 拉取后写入。

### Scenario: DiffManager 入口协调器

Given `DiffManager` 注入 `ContentRevisionCache` 与算法函数，When 接收 `DiffRequest`，Then 调用对应算法生成 `DiffResponse` 且优先使用缓存避免重复加载；When 接收 `DiffRequestChain`，Then 按序处理每个 producer 并返回 `Vec<DiffResponse>`；现有 `diff_unstaged` / `diff_staged` 重构为通过 `DiffManager` 生成（保持 API 兼容，`DiffResponse { path, binary, left_lines, right_lines }` 格式不变）。

### Scenario: 现有 diff 端点向后兼容

Given 现有 `GET /repos/:id/diff?path=<rel>` 与 `GET /repos/:id/diff/staged?path=<rel>` 端点，When 调用任一端点，Then 返回 `DiffResponse { path, binary, left_lines, right_lines }` 格式不变；When path 参数为空或越界（`..`），Then 返回 400；When path 参数解析通过，Then 经 `DiffManager` 生成 `DiffResponse` 后返回。

### Scenario: 新增 diff/chain 多文件端点

Given 新增 `POST /repos/:id/diff/chain` 端点接收 `{ "paths": ["a.txt", "b.txt"], "mode": "unstaged" }`，When 调用该端点，Then 返回 `Vec<DiffResponse>`（每个文件一个）；当 mode 缺省，Then 默认 `"unstaged"`；当任一 path 越界，Then 整体返回 400（不部分成功）。该端点须 `check_csrf_and_host` 防 CSRF。

### Scenario: 新增 diff/commit/:sha 端点

Given 新增 `GET /repos/:id/diff/commit/:sha?parent=<parent_sha>` 端点，When 调用该端点，Then 返回 `DiffRequestChain` 序列化的多文件 `DiffResponse`（commit 与 parent 的 Diff）；当 sha 不存在，Then 返回 404；当 parent 缺省，Then 默认取 `sha^` 作为 parent。该端点供下游 3.4.10 Git Diff 集成使用，前端本次不接入。

### Scenario: 双栏 Diff Viewer 行级高亮渲染

Given 前端 `frontend/src/components/diff/SimpleDiffViewer.vue` 接收 `DiffResponse`，When `left_lines[i].kind == '-'`，Then 左栏对应行红色背景；When `right_lines[i].kind == '+'`，Then 右栏对应行绿色背景；When `left_lines[i].kind == ' '`，Then 左右栏对应行显示为上下文无背景色；行号显示在行号列（左栏 left_number / 右栏 right_number）。

### Scenario: Word 级高亮 BY_WORD

Given `HighlightPolicy = BY_WORD`，When 行内 word 级变更存在，Then 行内变更的 word 用深色背景 span 标记（增删分别用绿/红深色）；When `HighlightPolicy = BY_LINE`，Then 整行背景色变化不做 word 级标记；When `HighlightPolicy = DO_NOT_HIGHLIGHT`，Then 仅显示文本无任何标记；切换 policy 即时重新渲染不重新请求后端。

### Scenario: 同步滚动与折叠未变更区域

Given 双栏 Viewer 左右栏基于行级对应关系同步滚动，When 用户滚动左栏，Then 右栏跟随同步滚动至对应行；When 连续 6+ 行未变更，Then 折叠为单行省略显示 `… N 行未变更 …`；When 点击折叠区域，Then 展开显示全部行。

### Scenario: DiffRequestChain 前端多文件浏览

Given 前端 `frontend/src/components/diff/DiffChainNavigator.vue` 接收多文件 `paths` 列表，When 用户点击"下一文件"按钮，Then 切换到链中下一个文件的 Diff；当浏览到链中最后一个文件，Then "下一文件"按钮禁用；当用户点击"上一文件"，Then 切换到上一个文件。多文件 Diff 使用 `POST /repos/:id/diff/chain` 端点。

### Scenario: 多文件 Chain 懒加载

Given `DiffRequestChain` 含 50 个文件，When 链初始化，Then 仅加载首个 DiffRequest；When 用户浏览到第 N 个文件，Then 后台预加载第 N+1 个（best-effort，失败不影响当前浏览）。

### Scenario: Changes 视图双击入口

Given 现有 Changes 视图 `ChangeFileList.vue` 与 `RepoView.vue`，When 用户双击变更文件，Then 调用 `GET /repos/:id/diff?path=<rel>` 经 `DiffManager` 生成 `DiffResponse` 后渲染到 `SimpleDiffViewer`；当 Ctrl+D 快捷键，Then 触发同一入口。

### Scenario: 大文件 DiffTooBigException 前端提示

Given 后端返回 `DiffTooBigException`（status 413 或 AppError 业务码），When 前端收到错误，Then 显示提示 `"文件过大，已超过 50000 行阈值"`；当文件 49999 行，Then 正常 Diff 不触发阈值。

### Scenario: 性能 — 1000 行文件 Diff 渲染 < 500ms

Given 1000 行文件 Diff 渲染（含虚拟滚动 + Word 级高亮），When 用户从双击触发到双栏 Viewer 首屏可见，Then 端到端耗时 < 500ms（含网络往返 + 后端算法 + 前端渲染）。

### Scenario: 性能 — 10000 行文件 Diff 渲染 < 2 秒

Given 10000 行文件 Diff 渲染，When 用户触发到首屏可见，Then 端到端耗时 < 2 秒。

### Scenario: 性能 — 缓存命中率 ≥ 80%

Given 用户重复查看同一文件 5 次，When 第 2-5 次访问，Then 后端从 `ContentRevisionCache` 命中（不调用 git show），命中率 ≥ 80%（5 次中至少 4 次命中）。

### Scenario: 路径穿越防护与 CSRF

Given 所有写端点（POST /diff/chain 等），When 调用前，Then 必须 `check_csrf_and_host` 防 CSRF；Given 所有 path 参数，When 解析，Then 必须 `sanitize_path` 与 `ensure_within(repo_root, full_path)`；当 path 含 `..`，Then 返回 400；当 path 为绝对路径，Then 返回 400。

### Scenario: Cargo.toml 新增 similar 依赖

Given `backend/Cargo.toml` 新增 `similar = "2.x"`（来自 crates.io 公共 registry），When `cargo build --release`，Then 编译通过；When `cargo test --release`，Then 单测全通过；禁止使用内部镜像 URL（仅公共 registry）。

### Scenario: .gitignore 排除 diff-cache 目录

Given 缓存目录 `.heimdall/diff-cache/` 在用户工作区根目录，When 提交代码，Then 该目录被 `.gitignore` 排除（追加 `/.heimdall/diff-cache/` 条目）；不缓存任何用户工作区文件内容到代码库。

### Scenario: 新增测试纳入 run-verification.sh

Given 新增 `frontend/tests/diff-framework.mjs` E2E 测试，When 提交前，Then 该文件被 `grep "diff-framework" run-verification.sh` 命中（已纳入唯一全量入口）；新增后端单测模块 `backend/src/diff/{model,algo,cache,manager}.rs` 含 `#[cfg(test)] mod tests`，`cargo test --release` 全通过。

### Scenario: 双栏 Diff 完整流程端到端

Given 用户在 Changes 视图双击文件，When 后端 `DiffManager` 接收请求，Then 经 `ContentRevisionCache`（未命中）调用 git 拉取内容 → 调用 `compare_lines` + `compare_words` 生成 fragments → 序列化为 `DiffResponse` → 前端 `SimpleDiffViewer` 渲染（行级 + Word 级高亮 + 同步滚动）；当用户重复查看同一文件，Then 第 2 次起缓存命中，跳过 git 调用。
