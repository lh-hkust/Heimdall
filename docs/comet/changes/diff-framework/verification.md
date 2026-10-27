# diff-framework 验证报告（R3 整改后）

> 审查基线：`diff-framework-change-audit-r2.md`（1 P0 + 10 P1 + 9 P2 + 5 P3）
> 整改轮次：R3
> 验证时点：2026-10-27
> 基线 commit：`8f7d2a5`（feature/vcs-platform）
> 分支：`feature/diff-framework`

## 1. P0-A 数据丢失修复（阻塞项）

| 项 | 内容 |
|---|---|
| 缺陷 | R1 修复把「仅一侧修改」判为 `Context`，但 `reconstruct_from_choices` 对 context **只取 ours**，静默丢弃 theirs 的修改（实测复现：`THEIRS2` 消失） |
| 修复 | `ThreeWayBlock`/`ConflictBlock` 新增 `resolution_side`（Both/Ours/Theirs/None）；`reconstruct_from_choices` 按生效侧取值；相邻 context 仅在 `merge_resolution_side` 安全时合并；`ConflictViewer` context 块按 `resolution_side` 展示并标注 |
| 单元测试 | `three_way_only_ours_changed_side_is_ours`、`three_way_only_theirs_changed_side_is_theirs`、`three_way_both_same_change_side_is_both`、`three_way_true_conflict_side_is_none`、`three_way_all_identical_side_is_both` |
| E2E 实测 | `diff-fix-test.mjs` P0-A 场景：base=l1..l5，feature 改 l2+l4，main 改 l4 → merge → 全 conflict 选 ours → **落盘文件 `l1/THEIRS2/l3/OURS4/l5`**（双方修改均保留，无 conflict marker） |
| 结果 | ✅ **通过**（30 passed 0 failed，含 5 项 P0-A 断言） |

## 2. P1 整改对照（10 项）

| 编号 | 缺陷 | 修复 | 验证 |
|------|------|------|------|
| P1-A | 磁盘缓存只写不读 | `get_cached_or_disk` 接入 `diff_side`；单测断言新实例 `get_from_cache` miss 但 `get_cached_or_disk` 命中 | ✅ |
| P1-B | cache key 缺 highlight → 跨模式污染 | key = `sha256(mode:highlight:path:raw)` | ✅ |
| P1-C | `.heimdall` 污染用户工作区 | 缓存迁到 `~/.heimdall/diff-cache/<repo-id>/`；单测 `cache_dir_not_in_user_workspace`；E2E A13 断言工作区无 `.heimdall` | ✅ |
| P1-D | 缓存无上限/close 不清理 | `DIFF_CACHE_MAX_BYTES=64MiB` + mtime 淘汰；`close_project` → `release_project`（spawn_blocking 清盘） | ✅ |
| P1-E | A14 选择器不存在（E2E 从未可验证） | `ChangeFileList` 三处加 `data-test="change-file"`；A14 改 `channel:'chrome'` + 通过欢迎页打开项目 + 真实点击 | ✅ **47 passed 中 A14 三条断言全 OK** |
| P1-F | parse_diff 丢弃 `--`/`++` 内容行 | 移除 hunk 内 `---`/`+++` 前缀排除；单测 `parse_diff_keeps_dash_and_plus_prefixed_content_lines` | ✅ |
| P1-孤儿 | `diff-fix-test.mjs` 未纳入 runner | sh + ps1 均已加入 | ✅ |
| P1-死代码 | 抽象层大面积 dead code | `compare_contents`（DiffContent）/`compare_revisions`（ContentRevision）经 `POST /diff/texts` 接线；`DiffManager::three_way` 公开方法交付 | ✅ 无 `never used` 警告 |
| P1-同步IO | async 路径 `std::fs` 冻结 reactor | `insert_async` / `load_from_disk_to_memory_async`；`release_project` 用 `spawn_blocking` | ✅ |
| P1-CSS | diff 组件用 `--el-*` 未对齐 `--ide-*` | 三套主题新增 11 个 `--ide-diff-*` 变量；三个组件引用全部替换（`--el-*` 归零） | ✅ |

## 3. P2 修复（9 项）

`count_file_size`（metadata 短路 + 8MiB 字节阈值，防 minified 单行绕过）、cache-stats 校验 repo（404）、`diff_commit` 文件数上限、chain path 去重、`highlight` prop 接线（`showInner`）+ 切换 UI（`el-select`）、Ctrl+D 快捷键、磁盘写失败不连带禁内存缓存、项目级 cache 回收、`loadCommitDiff` 标注 Non-goal（交接 vcslog）。

## 4. 实测结果

| 命令 | 结果 |
|------|------|
| `cargo build --release` | ✅ 0 errors（无 diff 模块 dead code 警告） |
| `cargo test --release --bin heimdall`（全量） | ✅ **323 passed, 0 failed** |
| `cargo test --release --bin heimdall diff::` | ✅ **65 passed, 0 failed** |
| `npm run build` | ✅ built in 12.50s |
| `node tests/diff-framework.mjs` | ✅ **47 passed, 0 failed** |
| `node tests/diff-fix-test.mjs` | ✅ **30 passed, 0 failed** |

> A14 UI 断言本轮**真实执行并通过**（`channel:'chrome'` + 通过欢迎页打开项目 + 点击文件行）。R2 审计指出的「选择器不存在致 E2E 从未可验证」已修复。

## 5. 跨 change 对接

| Change | 对接点 | 状态 |
|--------|--------|------|
| ui-framework | SimpleDiffViewer 两处渲染 + DiffChainNavigator 真渲染 + 旧 DiffViewer.vue 已删 | ✅ |
| editor-framework | 纯 DOM（brief D3 明确非目标） | ✅ 契约自洽 |
| git-repo-model | diff 全走 DiffManager + 旧 git.rs 实现全删 + conflict_versions 走新 three_way | ✅ |
| 3.4.7 冲突解决 | `ConflictBlock.resolution_side` 契约 + ConflictViewer 展示 | ✅ |
| 3.4.6 Merge/Rebase | `DiffManager::three_way` 公开方法（本轮交付） | ✅ |
| 3.4.10 Git Diff | `GET /diff/commit/:sha` 后端完整；前端交接 vcslog（contract 文档交付） | ✅ 明确边界 |

## 6. 遗留风险

| 等级 | 项 | 说明 |
|------|-----|------|
| 低 | A17/A18 性能验收 | 未做大仓库 fixture 实测；虚拟滚动 + 缓存已就位 |
| 低 | 三栏 Merge Viewer | 明确 Non-goal（D1，3.4.7 实现） |
| 低 | Git Log/Gutter/Annotate 入口 | 明确 Non-goal（D5，3.4.10 实现） |
| 低 | `loadCommitDiff` 前端无调用方 | 明确交接 vcslog（契约已交付） |

## 7. 结论

R2 审计的 **1 项 P0（冲突数据丢失）已修复并端到端实证**（双方修改均保留），**10 项 P1 全部修复**，**9 项 P2 已处理**。后端 323 单测 + diff E2E 47 项 + 冲突回归 30 项全通过，A14 UI 断言首次真实执行通过。无虚假通过项。