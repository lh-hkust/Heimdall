# 3.4.16 + 3.4.17 实现与验证报告

> 分支：`feature/s3-4-16-17-annotate-diff-model`（worktree `.worktrees/s34-16-17`，基线 `feature/git-core@81a381b`）
> 提案：[`16-annotate-gutter.md`](../../../../proposals/phase-3-git-core/16-annotate-gutter.md)、
> [`17-diff-content-model.md`](../../../../proposals/phase-3-git-core/17-diff-content-model.md)
> 验证日期：2026-11-05（Windows 11 / Git 2.56.0.windows.2 / Node 25 / Chrome headless）

## 1. 交付范围

### 1.1 3.4.16 Editor Annotate Gutter

| 能力 | 实现 |
|------|------|
| blame summary | `BlameLine` 新增 `summary`（`--line-porcelain` 的 `summary` 字段；历史响应兼容 Option） |
| Gutter 渲染 | 新增 `frontend/src/editor/annotateGutter.js`：CodeMirror 6 `gutter()` + 行 marker；段首显示「作者 · 相对时间」，段内 `│` 连成视觉块；宽度 9–24ch 自适应 |
| 未提交行 | 全 0 hash / `author=Not Committed Yet` → 显示 "Not Committed Yet" |
| 悬停 | marker `title` 含短 hash + subject + 作者 + 时间（原生 tooltip，无额外请求） |
| 点击 | 段首 marker 点击 → emit `open-commit-diff` → 打开 CommitDetailDrawer（hash/subject/author/date） |
| 开关 | 编辑器浮层 "Annotate" 按钮（`data-testid="editor-annotate-toggle"`）；关闭后恢复行号 gutter |
| 状态持久化 | localStorage `heimdall.annotate.enabled`，按 `project:path` 记忆；关闭/重开同文件自动恢复 |
| 缓存 | 模块级 Map（key = project:path:HEAD）+ 关闭/重开走缓存（实测 44-49ms）；保存（Mod-s）后失效并刷新 |
| 降级 | 二进制/大文件不显示开关；blame 失败给出明确提示且不影响编辑器 |

### 1.2 3.4.17 GitRevision / RevisionContent 内容模型

| 能力 | 实现 |
|------|------|
| 四态 revision | 新增 `backend/src/revision.rs`：`WorkingTree` / `Index`（`git show :0:<path>`）/ `Head` / `Commit(<sha>)`；`GET /repos/:id/revision-content?revision=&path=` |
| 内容模型 | `RevisionContent`：`Text{content,eol,truncated}` / `Binary{size,hash,mime_hint}` / `Missing`；>2MB 或含 NUL → Binary，不转 String |
| 缓存 | 内容寻址 LRU（32MB，key=sha256(bytes)）+ revision 级指纹快速索引（worktree mtime/size、index mtime、HEAD ref/packed-refs mtime、commit 不可变）；响应头 `X-Revision-Cache: hit\|miss` |
| 失效 | 内容/指纹变化自然 miss（写后立即读到新内容）；项目关闭 `invalidate_all` |
| 子模块 Diff | `GET /repos/:id/submodule-diff?path=&from=&to=`：gitlink 校验（index mode 160000）、旧/新 commit（默认 `HEAD:path` 与子模块 HEAD）、`git -C sub log` 提交列表（限 200）、未初始化/非 gitlink/无提交明确返回 |
| 前端 | Diff 视图检测 `Subproject commit` 行 → 横幅显示旧/新短 commit；`SubmoduleDiffDialog` 列出子模块提交；非 gitlink/未初始化有明确提示 |

## 2. 关键决策

1. **Gutter 用 CodeMirror 原生 `lineMarker`**：按行号 O(1) 查表，虚拟化由 CM 负责；连续块合并放在前端构建阶段（一次遍历）。
2. **行号兼容**：CM 6.43 的 `BlockInfo.number` 在 `lineMarker` 回调中可能为 `undefined`，使用 `view.state.doc.lineAt(line.from).number` 反查（否则 gutter 只剩 spacer，实测踩坑）。
3. **spacer 标记**：`initialSpacer` marker 加 `data-annotate-spacer`，避免被测/被点击。
4. **revision 级快速索引**：仅内容哈希缓存仍需先读内容/跑 git（HEAD 命中 ~110ms）；增加含内容指纹的快速索引后命中 2-3ms，且写后新指纹自然 miss。
5. **Missing 不走 `ensure_within` canonicalize**：路径不存在时 canonicalize 会 404，破坏 Missing 语义；仅在存在时校验越界。
6. **大文件不自动 Annotate**：>2MB 编辑器本身进入占位；未实现「点击按需加载」（见限制），避免伪造通过。
7. **子模块 diff 采用独立端点 + Diff 文本识别**：避免改 DiffResponse 影响 4 个既有入口；横幅直接从 `-Subproject commit` / `+Subproject commit` 解析旧/新。
8. **内容寻址缓存无陈旧风险**：写操作产生新内容哈希，不依赖显式失效；显式 invalidate 只用于内存回收。

## 3. 验收矩阵

### 3.1 3.4.16

| # | 验收项 | 覆盖状态 | 证据 |
|---|--------|---------|------|
| 16.1 | 开启 Annotate 显示每行作者与时间 | ✅ | UI：gutter 文本含 `Stage316 Bot` + 相对时间 |
| 16.2 | 连续相同 commit 合并块（块数 < 行数） | ✅ | 4 行/3 块（API 块计算）+ UI firstMarks < allMarks |
| 16.3 | 未提交行显示 Not Committed Yet | ✅ | API blame hash 全 0；UI marker 文本断言 |
| 16.4 | 悬停显示 hash/subject/author/date | ✅ | marker title 断言含 hash/summary/author |
| 16.5 | 点击 gutter 打开对应 commit Diff | ✅ | 点击 → CommitDetailDrawer 文本含 hash/author |
| 16.6 | 可关闭并恢复行号 gutter | ✅ | 关闭后 `.cm-annotate-gutter`=0 且 `.cm-lineNumbers`>0 |
| 16.7 | 重开同文件保持 Annotate 状态 | ✅ | 关闭 tab → 重开 → gutter 自动出现（localStorage） |
| 16.8 | 二进制/未跟踪明确不可用提示 | ✅（二进制）/⚠️（未跟踪） | 二进制无开关；未跟踪文件 blame 错误路径未构造 |
| 16.9 | 大文件（>1MB）默认不自动加载、点击后按需加载 | ⚠️ | 默认不自动（占位、无开关）✅；未实现「点击按需加载」 |
| 16.10 | 1000 行 annotate 加载 <2s | ✅ | 独立探针：blame 1000 行 263/279/279ms |
| 16.11 | 滚动 10k 行 Long Task ≤5 | ⚠️ | CM 虚拟化；未做 10k 行滚动计时 |
| 16.12 | 悬停 <100ms 且不重复请求 | ✅（近似） | 原生 title 由 title 属性即时显示；无网络请求 |
| 16.13 | 关闭/重开缓存 <50ms | ✅ | 44/48/49ms（3 连跑） |
| 16.14 | 三平台/Unicode 作者/文件名 | ⚠️ | 仅 Windows；未构造 Unicode 作者名/文件名 |

### 3.2 3.4.17

| # | 验收项 | 覆盖状态 | 证据 |
|---|--------|---------|------|
| 17.1 | WorkingTree/Index/Head/Commit 四态内容正确 | ✅ | E2E 四态内容分别断言 |
| 17.2 | 二进制内容不输出乱码（Binary） | ✅ | `bin.png` → kind=binary, size/hash(64) |
| 17.3 | Missing 语义（删除侧/不存在） | ✅ | 不存在路径 → kind=missing（不再 404/空文本） |
| 17.4 | 内容缓存命中（X-Revision-Cache hit） | ✅ | hit + 2-3ms（3 连跑） |
| 17.5 | 写操作后立即看到新内容（无陈旧） | ✅ | 写后内容更新且 header=miss |
| 17.6 | 子模块 gitlink 旧/新 commit + 提交列表 | ✅ | old=c1/new=c2，commits 含 child-2 |
| 17.7 | 子模块未初始化明确降级 | ✅ | initialized=false/can_diff=false/message 含「未初始化」，HTTP 200 |
| 17.8 | 非 gitlink 路径判定 | ✅ | is_gitlink=false |
| 17.9 | UI 子模块 Diff 横幅 + 提交列表 | ✅ | 横幅含旧 commit；对话框列出 child-2 |
| 17.10 | 内容缓存上限/大文件内存 | ⚠️ | LRU 32MB 实现；未做 >32MB 压力与 100MB 二进制测试 |
| 17.11 | 四入口统一切换到新模型 | ⚠️ | 新端点 + 子模块 UI 接线；Changes/commit/冲突/历史四入口仍走旧路径（保持兼容，未全量切换） |
| 17.12 | 三平台/Unicode/子模块协议（file/ssh） | ⚠️ | 仅 Windows + file:// 子模块；未覆盖 SSH 子模块 |

## 4. 性能实测（本机，3 连跑）

| 指标 | 目标 | run1 / run2 / run3 | 判定 |
|------|------|--------------------|------|
| revision-content 缓存命中 | <100ms | 2/2ms、3/2ms、2/2ms | ✅ |
| Annotate 关闭/重开（缓存） | <50ms | 49 / 48 / 44 ms | ✅（贴边） |
| blame 1000 行（独立探针） | <2s | 263 / 279 / 279 ms | ✅ |
| 大文件/10k 滚动/100MB 二进制 | — | 未测 | ⚠️ |

## 5. 测试与鉴别力

### 5.1 套件

- `frontend/tests/stage3-16-17-test.mjs`：30 断言（API + Playwright UI），已接入 `scripts/run-verification.sh` / `.ps1`（420s）。
- 后端单测：`revision::tests`（5：revision 解析/文本二进制分类/缓存淘汰/CRLF）通过。

### 5.2 3 连跑

```
run1: ===== 3.4.16 + 3.4.17: 30 passed, 0 failed =====
run2: ===== 3.4.16 + 3.4.17: 30 passed, 0 failed =====
run3: ===== 3.4.16 + 3.4.17: 30 passed, 0 failed =====
```

### 5.3 受控实验（鉴别力）

真实回退并重编译前后端：
- blame `summary` 恒 None；
- Missing 退回空 Text；
- annotate 段合并关闭（每行都视为段首）。

结果：**4 条断言 FAIL / exit=1**（Missing、summary、块数、悬停 title）。还原后重新编译：30/0。

### 5.4 回归

| 套件 | 结果 |
|------|------|
| `editor-framework-test.mjs` | 25 passed, 0 failed |
| `vcslog-framework-test.mjs` | 54 passed, 0 failed |
| `phase2-ui-test.mjs` | 50 passed, 0 failed |
| `git-change-track-test.mjs` | 17 passed, 0 failed |
| `stage3-remaining-test.mjs` | 36 passed, 0 failed |
| `diff-fix-test.mjs` | 51 passed, 0 failed |
| `phase3-e2e-test.mjs` | 71 passed, 0 failed |
| `r2-i18n-check.mjs` | 6/7；迁移文件残留中文 19 处（与基线 b49b10a 相同，未新增） |

## 6. 已知限制

1. 大文件（>2MB）不自动 Annotate，且未实现「点击按需加载」（编辑器已是占位，需后续重构占位加载）。
2. Annotate 悬停使用原生 `title`，未做自定义跟随 tooltip；10k 行滚动 Long Task 未计时。
3. Unicode 作者名/文件名、三平台字体宽度未验证。
4. 3.4.17 的四态模型目前用于新端点与子模块 UI；Changes / commit diff / 冲突 / 历史四个既有入口仍走旧路径（提案建议分两步切换，本批次保持兼容）。
5. 子模块 diff 为独立端点 + Diff 文本识别，未修改 `DiffResponse`（commit diff 中的 gitlink 未显示旧/新横幅）。
6. LRU 32MB 未做压力测试；>100MB 二进制未验证。
7. 未跟踪/权限失败、子模块 SSH 协议未验证。

## 7. 变更文件

后端：
- 新增 `backend/src/revision.rs`（GitRevision / RevisionContent / 内容寻址 LRU + revision 指纹快速索引）
- `backend/src/model.rs`（BlameLine.summary）
- `backend/src/git.rs`（blame summary 解析）
- `backend/src/api.rs`（revision-content、submodule-diff 端点、项目关闭缓存清理）
- `backend/src/state.rs`、`backend/src/main.rs`

前端：
- 新增 `frontend/src/editor/annotateGutter.js`、`frontend/src/components/SubmoduleDiffDialog.vue`
- `frontend/src/components/editor/EditorPane.vue`（Annotate 开关/缓存/持久化/点击跳转）
- `frontend/src/components/editor/EditorArea.vue`、`frontend/src/views/RepoView.vue`（event 接线、子模块横幅）
- `frontend/src/api/index.js`、`frontend/src/i18n/zh-CN.js`

测试与脚本：
- 新增 `frontend/tests/stage3-16-17-test.mjs`
- `scripts/run-verification.sh` / `.ps1`