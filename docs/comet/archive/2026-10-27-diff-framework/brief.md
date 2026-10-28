# 目标

为 Heimdall VCS 平台抽象增加 Diff 框架，提供统一的文件内容比对能力，覆盖数据模型、算法、双栏 Diff Viewer 与 Diff 内容缓存，为后续 Git Diff 集成（3.4.10）、Merge/Rebase/Cherry-pick（3.4.6）、冲突解决（3.4.7）等下游模块提供基础。

## 一句话目标

实现 Diff 数据模型（DiffContent/DiffRequest/DiffRequestChain）、Diff 算法（行级/Word 级/字符级/三方合并）、双栏 Diff Viewer、Diff 内容缓存与 Changes 视图入口，为变更查看提供统一文件内容比对框架。

# 范围

## Source coverage

来源：本地知识库 `proposals/phase-2-vcs-platform/03-diff-framework.md`（完整读取，状态：complete）

来源单元映射：
- §1 目标与范围 → 全部映射到 Spec 验收
- §3.1 Diff 数据模型（DiffContent/ContentRevision/DiffRequest/DiffRequestChain） → 映射到 Spec A1-A4
- §3.2 Diff 算法（行级/Word 级/字符级/三方合并 + ComparisonPolicy） → 映射到 Spec A5-A8
- §3.3 双栏 Diff Viewer（SimpleDiffViewer + 高亮策略 + 同步滚动 + 折叠） → 映射到 Spec A9-A11
- §3.6 Diff 持久化与缓存（ContentRevisionCache + SoftHardCacheMap） → 映射到 Spec A12-A13
- §3.7 用户感知行为 → 映射到 Spec A14-A15
- §5 验收标准（功能/性能/兼容性） → 映射到 Spec A16-A20
- §6 关键参考代码路径（Rebased 原仓库） → 仅作为实现参考，不映射到验收

## 实现内容

### 后端（Rust）

1. **Diff 数据模型**（`backend/src/diff/model.rs`）
   - `DiffContent`：文件内容抽象（含 `FileContent`/`DocumentContent`/`EmptyContent` 三类枚举变体）
   - `ContentRevision`：版本化内容抽象（`CurrentContentRevision`/`ByteBackedContentRevision`）
   - `DiffRequest`：Diff 请求（`SimpleDiffRequest`/`ErrorDiffRequest`/`LoadingDiffRequest`/`NoDiffRequest`/`MessageDiffRequest`）
   - `DiffRequestChain` + `DiffRequestProducer` + `SimpleDiffRequestProducer`：多文件 Diff 请求链与懒加载
   - `DiffFragment`/`LineFragment`：字符级与行级差异片段
   - `ComparisonPolicy`：DEFAULT/TRIM_WHITESPACES/IGNORE_WHITESPACES
   - `HighlightPolicy`：BY_LINE/BY_WORD/BY_CHAR/DO_NOT_HIGHLIGHT
   - `MergeResult`：CANCEL/LEFT/RIGHT/RESOLVED（仅定义，本次不实现三栏 Merge Viewer）

2. **Diff 算法**（`backend/src/diff/algo.rs`）
   - 基于 `similar` crate（v2.x，Rust 生态成熟实现 Myers/Histogram/Patience 算法）
   - `compare_lines(text1, text2, policy, indicator)` → 行级 diff
   - `compare_words(text1, text2, policy, indicator)` → Word 级 diff
   - `compare_chars(text1, text2, policy, indicator)` → 字符级 diff
   - `compare_lines_three_way(text1, text2, text3, policy, indicator)` → 三方合并算法（保留现有 `diff3_blocks` LCS 锚点逻辑，迁移到 algo 模块）
   - `DiffTooBigException`：超大文件阈值触发（默认 50000 行）

3. **Diff 缓存**（`backend/src/diff/cache.rs`）
   - `ContentRevisionCache`：内存 LRU + 磁盘持久化（`.heimdall/diff-cache/`）
     - 完整 SHA-256 持久化，HEAD/分支名不持久化
     - `get_or_load_as_bytes(repo_root, sha, path)` / `get_from_cache(sha)` / `load_as_bytes(sha)`
   - `SoftHardCacheMap`：5 soft + 5 hard 的 LRU 缓存 DiffRequest

4. **Diff Manager**（`backend/src/diff/manager.rs`）
   - `DiffManager`：入口协调器，接收 `DiffRequest`/`DiffRequestChain`，调用算法生成 `DiffResponse`，使用缓存避免重复加载
   - 现有 `diff_unstaged`/`diff_staged` 重构为通过 `DiffManager` 生成（保持 API 兼容）

5. **API 路由**（`backend/src/api.rs` 扩展）
   - 保留 `GET /repos/:id/diff` 与 `GET /repos/:id/diff/staged`（向后兼容）
   - 新增 `POST /repos/:id/diff/chain`：多文件 DiffRequestChain 浏览（接收文件路径列表，返回每个文件的 DiffRequestProducer 结果）
   - 新增 `GET /repos/:id/diff/commit/:sha`：commit vs parent 的 Diff（接收 sha，返回 DiffRequestChain）

### 前端（Vue 3）

1. **双栏 Diff Viewer 重构**（`frontend/src/components/diff/SimpleDiffViewer.vue`）
   - 沿用纯 DOM spacer 虚拟滚动机制
   - 行级高亮：背景色变化（kind=+ 绿色 / kind=- 红色 / kind= 空格灰色）
   - Word 级高亮：行内 word 级别标记（CSS span 背景）
   - 字符级高亮（增强模式）：字符级精确标记
   - 同步滚动：左右两栏基于行级对应关系同步
   - 折叠未变更区域：超过 5 行的连续未变更块折叠为单行省略
   - 支持 HighlightPolicy 切换（BY_LINE/BY_WORD/BY_CHAR/DO_NOT_HIGHLIGHT）

2. **DiffRequestChain 浏览**（`frontend/src/components/diff/DiffChainNavigator.vue`）
   - 多文件 Diff 顺序浏览（左右切换上一文件/下一文件）
   - 显示当前文件序号 / 总文件数
   - 与现有 ChangeFileList.vue 联动（双击文件触发 chain 中对应位置）

3. **Changes 视图入口**（修改 `frontend/src/views/RepoView.vue` 与 `frontend/src/stores/diff.js`）
   - 双击 Change / Ctrl+D → 弹出双栏 Diff 窗口（已有，增强为通过 DiffManager API）
   - 多文件浏览支持（DiffRequestChain）

### 测试

- 后端单测：算法正确性（行/Word/Char/three-way）、缓存命中、DiffTooBigException、ComparisonPolicy 切换
- 前端单测：行级高亮、Word 级高亮、同步滚动、折叠
- E2E：双栏 Diff 完整流程、多文件 Chain 浏览、大文件阈值提示、缓存命中率

### 入口集成（本次仅做 Changes 视图）

- Changes 视图双击 → 双栏 Diff 窗口（已存在，重构通过 DiffManager API）

# 非目标

明确排除（不在本次范围）：

1. **三栏 Merge Viewer**：`MergeThreesideViewer` 与冲突解决流程编排，由 3.4.7 冲突解决 change 实现。本 change 仅定义 `MergeResult` 数据模型供下游使用
2. **Git Diff 命令集成**（Git Log 双击 commit / Editor Gutter / Annotate / Compare with Branch），由 3.4.10 Git Diff 集成 change 实现。本次仅新增 `GET /repos/:id/diff/commit/:sha` 后端端点，不做前端入口
3. **Annotate 命令**：由 3.4.9 实现
4. **冲突解决流程编排**：由 3.4.7 实现
5. **External Diff Tool 集成**（如 Beyond Compare）：不在框架层支持，留给后续
6. **LineStatusTracker**（用于 Gutter 实时高亮）：独立模块，不在 Diff 框架范围
7. **编辑器组件复用**：双栏 Diff Viewer 本次保持纯 DOM 实现，不迁移到 CodeMirror 6 双实例（迁移成本高、收益有限）
8. **现有 ConflictViewer.vue 重构**：保持现有三栏 `<pre>` 实现，等 3.4.7 change 重写

# 验收示例

## A1: DiffContent 抽象
WHEN 后端构造 FileContent("path/to/file.txt") THEN 返回 DiffContent::File { path, content } 且 getContentType() == "file"
WHEN 构造 EmptyContent THEN getContentType() == "empty" 且 getContent() == ""
WHEN 构造 DocumentContent { content, charset: "utf-8", has_bom: false } THEN getContentType() == "document" 且 hasBom() == false

## A2: ContentRevision 抽象
WHEN 构造 CurrentContentRevision { path } THEN getFile() == path 且 getRevisionNumber() == None
WHEN 构造 ByteBackedContentRevision { path, sha, bytes } THEN getContentAsBytes() == bytes 且 getRevisionNumber() == Some(sha)

## A3: DiffRequest 体系
WHEN 构造 SimpleDiffRequest { title, contents: [left, right] } THEN getContents().len() == 2 且 getTitle() == title
WHEN 构造 SimpleDiffRequest { contents: [local, base, remote] } THEN getContents().len() == 3（三方合并）
WHEN 构造 ErrorDiffRequest { title, error } THEN getTitle() == title 且渲染时显示错误信息

## A4: DiffRequestChain
WHEN 构造 DiffRequestChain { producers: [p1, p2, p3] } THEN 链长度为 3，按序浏览可分别获取每个 DiffRequest
WHEN 异步加载大 commit 的文件列表（>100 文件）THEN AsyncDiffRequestChain 返回 LoadingDiffRequest 占位，后台完成后替换为实际 DiffRequest

## A5: 行级 Diff 算法
WHEN compare_lines("a\nb\nc", "a\nB\nc", DEFAULT, _) THEN 返回 [LineFragment { start1:1, end1:1, start2:1, end2:1, inner: [] }] 表示第 2 行有变更
WHEN compare_lines("a\nb", "a\nb", DEFAULT, _) THEN 返回空 Vec（无变更）
WHEN compare_lines("a\nb\nc\nd", "a\nc", DEFAULT, _) THEN 返回 [LineFragment { start1:1, end1:2, start2:1, end2:0 }] 表示删除了第 2-3 行

## A6: Word 级 Diff 算法
WHEN compare_words("hello world", "helloWor  world", DEFAULT, _) THEN 返回 word 级 fragments 标识 "hello" 与 "world" 是相同部分
WHEN compare_words("foo bar baz", "foo baz baz", DEFAULT, _) THEN 返回 word 级 fragments 标识 "bar" 变为 "baz"

## A7: 字符级 Diff 算法
WHEN compare_chars("abc", "axc", DEFAULT, _) THEN 返回字符级 fragments 标识 'b' 变为 'x'
WHEN compare_chars("abc", "abc", DEFAULT, _) THEN 返回空 Vec

## A8: 三方合并算法
WHEN compare_lines_three_way(base, ours, theirs, DEFAULT, _) 且 ours 与 theirs 都修改了同一行且不同 → 返回冲突 block
WHEN compare_lines_three_way(base, ours, theirs, DEFAULT, _) 且 ours 修改、theirs 未修改 → 返回 ours 版本无冲突
WHEN compare_lines_three_way(base, ours, theirs, DEFAULT, _) 且 ours 与 theirs 都修改且内容相同 → 返回该版本无冲突

## A9: 双栏 Diff Viewer 渲染
WHEN 前端 DiffViewer 接收 { left_lines: [...], right_lines: [...] } THEN 左右两栏对齐显示，行号显示在行号列
WHEN left_lines[i].kind == '-' THEN 左栏对应行红色背景
WHEN right_lines[i].kind == '+' THEN 右栏对应行绿色背景
WHEN left_lines[i].kind == ' ' THEN 左右栏对应行显示为上下文（无背景色）

## A10: Word 级高亮
WHEN HighlightPolicy = BY_WORD THEN 行内 word 级变更部分用深色背景标记
WHEN HighlightPolicy = BY_LINE THEN 整行背景色变化，不做 word 级标记
WHEN HighlightPolicy = DO_NOT_HIGHLIGHT THEN 仅显示文本，无任何标记

## A11: 同步滚动与折叠
WHEN 滚动左栏 THEN 右栏跟随同步滚动（基于行级对应关系）
WHEN 连续 6+ 行未变更 THEN 折叠为单行省略（显示 "… N 行未变更 …"）
WHEN 点击折叠区域 THEN 展开显示全部行

## A12: ContentRevisionCache 内存 LRU
WHEN 第一次加载 SHA abc123 → 调用 git show abc123:path 拉取内容 → 缓存
WHEN 第二次加载 SHA abc123 → 直接从内存 LRU 返回，不调用 git show
WHEN 内存 LRU 容量超 5 个 → 淘汰最久未使用

## A13: ContentRevisionCache 磁盘持久化
WHEN 完整 SHA-256 的内容缓存到内存 → 同步写入 `.heimdall/diff-cache/<sha>` 磁盘文件
WHEN 进程重启后第一次请求同一 SHA → 从磁盘读取并加载到内存 LRU
WHEN 传入 "HEAD" 或分支名 → 报错 "动态引用不可缓存"，必须用完整 SHA

## A14: 双栏 Diff 完整流程
WHEN 用户在 Changes 视图双击文件 → 调用 GET /repos/:id/diff?path=xxx → 返回 DiffResponse → 前端 DiffViewer 渲染
WHEN 用户切换 HighlightPolicy（BY_LINE → BY_WORD）→ 前端重新渲染行内 word 级高亮
WHEN 用户拖动左栏滚动条 → 右栏同步滚动

## A15: 多文件 DiffRequestChain 浏览
WHEN 用户选择多个变更文件 → 调用 POST /repos/:id/diff/chain { paths: [...] } → 返回每个文件的 DiffResponse 列表
WHEN 用户点击 "下一文件" → 切换到链中下一个文件的 Diff
WHEN 链中最后一个文件 → "下一文件" 按钮禁用

## A16: 大文件 DiffTooBigException
WHEN 文件超过 50000 行 → 后端返回 DiffTooBigException 错误 → 前端显示 "文件过大，已超过 50000 行阈值"
WHEN 文件 49999 行 → 正常 Diff

## A17: 性能 - 1000 行文件 Diff 渲染 < 500ms
WHEN 1000 行文件 Diff → 前端渲染耗时 < 500ms（虚拟滚动 + word 级高亮开启）

## A18: 性能 - 10000 行文件 Diff 渲染 < 2 秒
WHEN 10000 行文件 Diff → 前端渲染耗时 < 2 秒

## A19: 性能 - 多文件 Diff 懒加载
WHEN DiffRequestChain 包含 50 个文件 → 仅加载首个 DiffRequest，其余懒加载
WHEN 浏览到第 N 个文件 → 后台预加载第 N+1 个

## A20: 缓存命中率
WHEN 重复查看同一文件 5 次 → 第 2-5 次缓存命中，命中率 ≥ 80%

# 约束与不变量

## 不变量

1. **向后兼容**：现有 `GET /repos/:id/diff` 与 `GET /repos/:id/diff/staged` 端点返回格式不变（`DiffResponse { path, binary, left_lines, right_lines }`），不破坏现有前端调用
2. **CSRF 防护**：所有写端点必须 `check_csrf_and_host`（POST /diff/chain 与 POST 其他写操作）
3. **路径穿越防护**：所有 path 参数必须 `sanitize_path` 与 `ensure_within(repo_root, full_path)`
4. **路径规范化**：使用 `canonicalize` 处理符号链接与相对路径
5. **锁顺序**：rw_lock → dirty 标记 → indices，不在锁内执行同步 IO
6. **错误格式**：`AppError` + `AppResult<T>`，错误码格式遵循 Jalor 异常规范（本仓库已统一）
7. **Cargo.toml 依赖**：新增 `similar = "2.x"`，禁止使用内部镜像 URL（仅公共 registry.npmjs.org / crates.io）
8. **测试与构建参数一致**：所有 `cargo test` 与 `cargo build` 使用相同参数（--release 或一致 features）

## 约束

1. 不在 `main` 分支直接提交
2. worktree 隔离，不干扰主工作区
3. 提交前 fetch + merge main/rebase 到 feature/diff-framework
4. 提交信息遵循 Conventional Commits：`<type>(<scope>): <subject>`，subject 用中文
5. 新增测试必须纳入 `run-verification.sh`

# 决策

## D1: 范围取舍 — 只做核心数据模型 + 双栏 Viewer
**决定**：本次 change 只实现 Diff 数据模型 + 算法 + 双栏 Diff Viewer + 缓存 + Changes 视图入口。
**理由**：提案 5 大子系统 + 5 类入口一次做工作量极大且与现有 MVP 高度耦合；三栏 Merge Viewer 与冲突解决耦合（提案明确在 3.4.7 实现），提前做会越界；Git Log / Gutter / Annotate / Compare with Branch 入口依赖未实现模块。
**影响**：MergeResult 仅定义数据模型供下游使用；CommitHistory.vue 不接入 commit diff 端点（端点提供但前端不做入口）；ConflictViewer.vue 保持现有实现。

## D2: 算法选型 — 用 similar crate
**决定**：使用 `similar = "2.x"` crate 实现行级/Word 级/字符级 Diff，三方合并保留现有 `diff3_blocks` LCS 锚点逻辑。
**理由**：similar 是 Rust 生态最成熟的 Diff 库（IntelliJ 也是 Myers/Histogram 思想），零自研算法风险，性能足够；自研 Myers/Histogram 工作量大、收益低。
**影响**：依赖增加 similar 2.x（来自 crates.io，公共 registry）；三方合并逻辑迁移到 algo.rs 模块但保留 LCS 实现。

## D3: 双栏 Viewer 渲染 — 纯 DOM 虚拟滚动
**决定**：双栏 Diff Viewer 沿用纯 DOM spacer 虚拟滚动，不迁移到 CodeMirror 6 双实例。
**理由**：现有 DiffViewer.vue 的 spacer 虚拟滚动机制可用，迁移到 CodeMirror 6 双实例成本高（需自写 mark decoration + 跨栏 line mapping + 同步滚动），收益有限。提案 3.3 节"复用编辑器组件"作为后续重构目标。
**影响**：双栏 Viewer 不带语法高亮（后续可注入 TextMate 单行 token）；同步滚动基于行级对应关系。

## D4: Diff 内容缓存 — 内存 LRU + 磁盘持久化
**决定**：ContentRevisionCache 实现内存 LRU（5 个软 + 5 个硬）+ 磁盘持久化（`.heimdall/diff-cache/<sha>`），完整 SHA 持久化，HEAD/分支名不持久化。
**理由**：提案 3.6 节明确要求完整 SHA 持久化，HEAD/分支名内容会变化不可缓存；进程重启后缓存命中需要磁盘层。
**影响**：缓存目录在用户工作区根目录 `.heimdall/diff-cache/`，需加入 .gitignore。

## D5: 入口集成 — 只做 Changes 视图
**决定**：本次仅做 Changes 视图双击 → 双栏 Diff 入口（已存在，重构通过 DiffManager API）。
**理由**：5 类入口中 Git Log / Gutter / Annotate / Compare with Branch 依赖未实现模块（LineStatusTracker、Annotate 命令、Compare action），越界风险高。
**影响**：后端提供 `GET /repos/:id/diff/commit/:sha` 端点供下游 3.4.10 Git Diff 集成使用，但前端本次不接入。

## D6: 算法策略 — ComparisonPolicy 三档 + HighlightPolicy 四档
**决定**：
- ComparisonPolicy：DEFAULT / TRIM_WHITESPACES / IGNORE_WHITESPACES
- HighlightPolicy：BY_LINE / BY_WORD / BY_CHAR / DO_NOT_HIGHLIGHT
**理由**：对齐 IntelliJ Diff 框架抽象，避免后续重构成本。
**影响**：默认 DEFAULT + BY_WORD（兼顾性能与可视性）。

## D7: R1 审计整改 — 5 项 P0 全部接线（2026-10-27）
**决定**：
1. **P0-1 ContentRevisionCache 接线**：`DiffManager.diff_side` 按 `SHA-256(mode:path:raw_diff)` 缓存已 enrich 的 `DiffResponse` JSON；新增 `CacheStats{hits,misses,hit_rate}` + `GET /repos/:id/diff/cache-stats` 供 E2E 观测真实命中率（替代原「仅 HTTP 200」弱断言）。`ContentRevisionCache::get_or_load_as_bytes` 实现内存→磁盘→loader 三级查找。
2. **P0-2 DiffRequestChain 前端接线**：`RepoView.vue` 模板新增 `<DiffChainNavigator>`（多文件变更列表），`diffStore.loadChain/loadCommitDiff/setChainIndex` 接入，`diffView` 支持 `mode==='chain'`，懒加载由 store 逐项拉取。
3. **P0-3 DiffTooBig 阈值**：改为**按文件实际总行数**判定（`count_file_lines` 读工作区文件，避免 git diff hunk 行数漏判），超阈值返回 `AppError::payload_too_large`（HTTP 413 + `DIFF_TOO_BIG` 业务码），不再静默降级。
4. **P0-4 双实现清理**：删除 `git.rs` 旧 `diff_unstaged`/`diff_staged`/`parse_diff`/`parse_hunk_header`/`lcs_matches`；`git::diff3_blocks` 改为委托 `diff::algo::diff3_blocks`（含 only_one_side_changed / both_sides_same 正确 context 判定），`conflict_versions` 随之修复。
5. **P0-5 compare_lines_three_way 接线**：`DiffManager::three_way` 公开方法接线算法，供下游 3.4.7 冲突解决调用；补 2 项单测（conflict / only-one-side-changed）。
**理由**：R1 审计判定 5 项 P0 阻塞（缓存完全未接线、Chain 前端死代码、阈值失效、旧实现 bug 仍主用、三方合并未接线），spec A12/A13/A16/A19/A20 属虚假通过。
**影响**：删除旧 DiffViewer.vue 181 行死代码；E2E 由 16 项（有效覆盖 ≈3%）扩展到 36 项（35 passed + 1 环境阻塞），新增缓存真实命中/413 阈值/404 sha/路径穿越/CSRF/上限/静态配置断言。

## D8: R1 审计 P1 六项整改
**决定**：P1-1 sha 不存在返回 404（`commit_exists` 显式检查 `out.success`）；P1-2 `lcs_matches` 改用 `similar::TextDiff::from_slices`（O(n) 内存，替代 O(n*m) DP 表 20GB OOM）；P1-3 Default/Trim 模式消除 `\r`（CRLF/LF 不误判全变更）；P1-4 `MAX_CHAIN_PATHS=100` 上限；P1-5 `is_full_sha` 支持 64 字符 SHA-256；P1-6 `compute_inner_fragments` 合并 word/char 重复代码。
**理由**：R1 审计 P1 项均影响正确性或可用性（尤其 lcs OOM 与 CRLF 误判）。

## D9: R2 审计整改 — P0-A 数据丢失 + 10 项 P1（2026-10-27）

**P0-A（数据丢失级，R1 修复引入）**：
- 根因：R1 把「仅一侧修改」判为 `Context`，但 `reconstruct_from_choices` 对 context **只取 ours**，静默丢弃 theirs 的修改。
- 修复：`ThreeWayBlock` / `ConflictBlock` 新增 `resolution_side`（`Both`/`Ours`/`Theirs`/`None`）；
  `reconstruct_from_choices` 按生效侧取值（`theirs` 取 theirs，其余取 ours）；
  相邻 context 仅在 `merge_resolution_side` 安全时才合并；
  前端 `ConflictViewer` context 块按 `resolution_side` 展示实际生效侧并标注「仅 ours/theirs 修改」。
- 验证：`diff-fix-test.mjs` 新增 5 项 P0-A 断言，实测落盘文件 `l1/THEIRS2/l3/OURS4/l5`（双方修改均保留）；30 passed 0 failed。

**10 项 P1**：
| 编号 | 修复 |
|------|------|
| P1-A 磁盘缓存只写不读 | `get_cached_or_disk`（内存→磁盘）接入 `diff_side`；重启后首次请求命中磁盘 |
| P1-B 缓存 key 缺 highlight | key = `sha256(mode:highlight:path:raw)`，防跨高亮模式污染 |
| P1-C `.heimdall` 污染工作区 | 缓存迁到 `~/.heimdall/diff-cache/<repo-id>/`；不写用户工作区 |
| P1-D 缓存无上限/不清理 | `DIFF_CACHE_MAX_BYTES=64MiB` + mtime 淘汰；`close_project` 调 `release_project` |
| P1-E A14 选择器不存在 | `ChangeFileList` 加 `data-test="change-file"`；A14 改 `channel:'chrome'` + 真实点击 + 打开项目路径 |
| P1-F parse_diff 丢 `--`/`++` 行 | 移除 hunk 内前缀排除（hunk 内所有 `+`/`-`/` ` 均为内容）；补单测 |
| 孤儿套件 | `diff-fix-test.mjs` 纳入 sh + ps1 runner |
| 抽象层死代码 | `DiffContent`/`ContentRevision` 接线（`compare_contents`/`compare_revisions` + `POST /diff/texts`）；`DiffManager::three_way` 公开方法交付 |
| async 同步 IO | `insert_async`/`load_from_disk_to_memory_async`；`release_project` 用 `spawn_blocking` |
| CSS 变量分裂 | diff 组件 `--el-*` → `--ide-diff-*`（三套主题新增 11 个变量） |

**P2 顺带**：`count_file_size`（metadata 短路 + 字节阈值 8MiB）、cache-stats 校验 repo、chain path 去重、highlight prop 接线 + 切换 UI、Ctrl+D 快捷键、磁盘失败不连带禁内存、项目级 cache 回收。

**交付物**：`docs/comet/changes/diff-framework/simple-diff-viewer-contract.md`（供 vcslog 嵌入的 props 契约，集成审查 P1 任务）。

# 待解决问题

（用户已通过 AskUserQuestion 决策全部问题，无 blocking）

# 验证预期

## 后端单测
- `backend/src/diff/algo.rs`：行级/Word/Char/three-way 算法 + ComparisonPolicy 切换 + DiffTooBigException
- `backend/src/diff/cache.rs`：ContentRevisionCache get_or_load / 磁盘持久化 / HEAD 拒绝
- `backend/src/diff/manager.rs`：DiffManager 协调 + 缓存命中

## 前端单测
- 行级高亮渲染（red/green/gray 背景）
- Word 级高亮渲染（span 内嵌标记）
- 同步滚动联动
- 折叠未变更区域

## E2E
- 双栏 Diff 完整流程（双击文件 → 渲染 → 滚动 → 切换 HighlightPolicy）
- 多文件 Chain 浏览（选多文件 → chain → 下一文件 → 懒加载）
- 大文件阈值提示（>50000 行 → DiffTooBigException）
- 缓存命中率（重复查看 → 第 2 次起缓存命中）

## 性能
- 1000 行 < 500ms
- 10000 行 < 2 秒
- 多文件 Chain 懒加载
