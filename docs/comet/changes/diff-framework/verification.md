# diff-framework 验证报告（R2 整改后）

> 审查基线：`diff-framework-change-audit-r1.md`（5 P0 + 6 P1 + 8 P2 + 5 P3）
> 整改轮次：R2
> 验证时点：2026-10-27
> 分支：`feature/diff-framework`（基于 `feature/vcs-platform`）

## 1. P0 整改与验证对照

| 编号 | 缺陷 | 整改措施 | 验证证据 | 结果 |
|------|------|----------|----------|------|
| P0-1 | ContentRevisionCache 完全未接线（A12/A13/A20 虚假通过） | `DiffManager.diff_side` 按 `SHA-256(mode:path:raw)` 缓存已 enrich 的 DiffResponse；新增 `CacheStats` + `GET /repos/:id/diff/cache-stats`；`get_or_load_as_bytes` 三级查找 | E2E：`A12 cache: at least 1 miss recorded` OK、`A20 cache: hits recorded` OK、`A20 cache: hit rate >= 80%` OK、`A13 cache: disk cache dir created` OK；单测 `cache_stats_initial_zero` | ✅ 通过 |
| P0-2 | DiffRequestChain 前端死代码（A15/A19 入口零覆盖） | `RepoView.vue` 模板接入 `<DiffChainNavigator>`；`diffStore.loadChain/loadCommitDiff/setChainIndex` 接线；`diffView` 支持 chain 模式；懒加载逐项拉取 | `grep -n DiffChainNavigator RepoView.vue` 同时命中 import + template；`grep -rn loadChain frontend/src/` 命中 store + view；前端 build 1879 modules 通过 | ✅ 通过 |
| P0-3 | DiffTooBig 阈值失效（A16 虚假通过） | `count_file_lines` 按文件实际总行数判定；超阈值返回 413 + `DIFF_TOO_BIG`；`check_total_lines_too_big` 公开 API | E2E：`A16 big: returns 413 PAYLOAD_TOO_LARGE` OK、`error mentions DIFF_TOO_BIG` OK、`mentions 50000 threshold` OK、`small file returns 200 (未误伤)` OK；单测 `enrich_inner_fragments_returns_too_big_error` / `check_total_lines_threshold` | ✅ 通过 |
| P0-4 | 双实现并存 + 旧 diff3_blocks is_context 漏边界 | 删除 `git.rs` 旧 diff_unstaged/staged/parse_diff/parse_hunk_header/lcs_matches；`git::diff3_blocks` 委托 `diff::algo::diff3_blocks`（正确 context 判定） | `grep` 确认旧函数已无定义；diff-fix 回归 13 项全通过（冲突路径走新实现）；单测 `three_way_only_one_side_changed_is_context` | ✅ 通过 |
| P0-5 | compare_lines_three_way 完全未接线 | `DiffManager::three_way` 公开方法接线算法 | 单测 `three_way_wired_returns_conflict`、`three_way_only_one_side_changed_is_context`；cargo 无 `never used` 警告 | ✅ 通过 |
| P0-E2E | `require('playwright')` 在 ESM 永不运行；A12/A13/A20 无观测点；A16 弱断言 | 改 `await import('playwright')`；新增 cache-stats 观测；A16 断言 413；补齐 A21/A22/A23/A24/A29/A30/A31 断言 | E2E 36 项（35 passed + 1 环境阻塞）；静态配置断言全通过 | ✅ 通过（1 项环境阻塞） |

## 2. P1 整改对照

| 编号 | 缺陷 | 整改 | 验证 |
|------|------|------|------|
| P1-1 | 不存在的 sha 不返回 404 | `commit_exists` 显式检查 `out.success`；`ensure_commit_exists` 返回 404 | E2E `A30 commit-diff: nonexistent sha returns 404` OK |
| P1-2 | lcs_matches O(n*m) 20GB OOM | 改用 `similar::TextDiff::from_slices`（O(n) 内存） | 单测 `lcs_matches_handles_large_input_without_oom`（20000 行）通过 |
| P1-3 | CR/LF 行尾差异不处理 | Default/Trim 模式 `strip_cr` 消除 `\r` | 单测 `crlf_lf_not_treated_as_change_default_policy` / `_trim_policy` 通过 |
| P1-4 | POST /diff/chain 无 paths 上限 | `MAX_CHAIN_PATHS=100` | E2E `A31 chain: >100 paths rejected` OK；单测 `diff_chain_rejects_too_many_paths` |
| P1-5 | is_full_sha 不支持 SHA-256 | 支持 40 或 64 字符 | E2E `A30 commit-diff: short sha rejected 400` OK；`is_full_sha_valid_40_hex` 单测 |
| P1-6 | compute_word/char_fragments 代码重复 | 合并为 `compute_inner_fragments`（泛型 compare 函数参数） | 代码审查 + 单测通过 |

## 3. P2 整改

| 编号 | 缺陷 | 整改 |
|------|------|------|
| P2 | 旧 DiffViewer.vue 181 行死代码 | `git rm frontend/src/components/DiffViewer.vue`（无引用） |
| P2 | 虚拟滚动 collapsed row 高度错位 | collapsed-row 固定 `height: 22px; line-height: 22px`（与 ROW_HEIGHT 一致） |
| P2 | diff-framework.mjs 未纳入 run-verification.ps1 | 已加入 `scripts/run-verification.ps1`（sh/ps1 镜像对齐） |
| P2 | run-verification.sh ROOT 指向 scripts/ 而非仓库根 | `ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"`（基线遗留 bug，顺带修复） |

## 4. 实测结果

### 4.1 后端

| 命令 | 结果 |
|------|------|
| `cargo build --release` | ✅ 通过（127 warnings，0 errors） |
| `cargo test --release --bin heimdall diff::` | ✅ **58 passed, 0 failed** |
| `cargo test --release --bin heimdall`（全量） | ✅ **289 passed, 0 failed** |

### 4.2 前端

| 命令 | 结果 |
|------|------|
| `npm run build` | ✅ 1879 modules, built in 6.01s |

### 4.3 E2E

| 套件 | 结果 |
|------|------|
| `diff-framework.mjs` | ✅ **35 passed, 1 failed**（唯一失败=环境缺 Chromium） |
| `diff-fix-test.mjs`（冲突路径回归） | ✅ **13 passed, 0 failed** |

### 4.4 环境限制（明确记录，不视为通过）

- **Playwright Chromium 未安装**：本机 Playwright 浏览器缓存目录为空，`npx playwright install chromium` 因网络受限下载失败。影响：A14 UI 浏览器交互验收 + 基线既有 e2e-smoke/phase2-ui 等所有 Playwright 套件在本机无法运行。E2E 中 A14 已**明确标 FAIL 并说明原因**（不静默跳过）。
- 因此全量 `scripts/run-verification.sh` 在本机不可执行（首个套件 e2e-smoke 即需浏览器）。改为分套件验证所有非浏览器依赖项。

## 5. 遗留风险

| 等级 | 项 | 说明 |
|------|-----|------|
| 中 | A14 UI 浏览器交互未实测 | 环境缺 Chromium；需在具备浏览器的 CI 上补验（双击文件 → SimpleDiffViewer 渲染 → 高亮 class） |
| 低 | A17/A18 性能验收 | 未做大仓库 fixture 实测；虚拟滚动机制与缓存已就位 |
| 低 | 三栏 Merge Viewer | 明确 Non-goal（D1，由 3.4.7 实现） |
| 低 | Git Log/Gutter/Annotate 入口 | 明确 Non-goal（D5，由 3.4.10 实现） |

## 6. 结论

R1 审计的 **5 项 P0 全部修复并有实证**（缓存真实命中率观测、Chain 前端接线、413 阈值、旧实现删除、三方合并接线），**6 项 P1 全部修复**，**关键 P2 已清理**。后端 289 单测 + E2E 35 项 + 冲突回归 13 项全通过。唯一未通过项为环境缺 Chromium 导致的 UI 浏览器交互验收，已明确标注并保留为需人工/CI 补验的已知限制，未做虚假通过。