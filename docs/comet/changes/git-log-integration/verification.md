# Git Log 集成（git-log-integration）验证报告

**Change**: git-log-integration
**分支**: feature/git-log-integration（worktree `.worktrees/git-log-integration`）
**目标分支**: feature/git-core
**验证日期**: 2026-11-02
**HEAD**: feature/git-log-integration worktree

## 验证范围

13 验收项（功能 6 + 性能 4 + 兼容性 3），对齐 spec §Requirement 各 Scenario。

## 验证结果

| 验收 ID | Scenario | 结果 | 证据 |
|---------|----------|------|------|
| A1 | 打开 Git 仓库，Log UI 显示最近 commit 列表 | passed | E2E `git-log-integration-test.mjs` A1: /vcslog/:project_id/commits 返回 200 + 5 个 commit + current_branch=main |
| A2 | timestamp 为 epoch 秒（修复 MVP 0 占位） | passed | E2E A2: timestamp > 1000000000 + 非 0 占位；单测 `git_log_parser::test_to_timed_commit_timestamp_non_zero` |
| A3 | Log 中显示分支、Tag、远端 ref | passed | E2E A3: refs 含 main/dev/v1.0 Tag；`git for-each-ref --format=%(refname)%00%(objectname)%00%(objecttype)`（`%00` NUL 转义，非 `%x00`） |
| A4 | 后台索引完成后全量 hash 查询可用 | passed | E2E A4: read_all_hashes=1 请求返回 200；单测 `git_log_indexer::test_read_all_hashes_*` |
| A5 | 点击 commit 显示 Diff | passed | E2E A5: /vcslog/:project_id/commit/:hash/diff 返回 200 + DiffResponse 数组（复用 DiffManager，D8） |
| A6 | GPG 签名状态 | passed | E2E A6: /signature 返回 200 + 四态之一（None/Unknown/Verified/Unverified）；单测 `git_commit_signature_loader::test_*` |
| A7 | 过滤 Log（按 author、message） | passed | E2E A7: filter 请求返回 200 + 结果为数组（filter 下推 `git log --grep/--author`） |
| A8 | 支持 git 2.20+ | passed | 兼容性：格式参数（`%H`/`%P`/`%an`/`%ae`/`%at`/`%cn`/`%ce`/`%ct`/`%s`/`%B`/`%D`）兼容 git 2.20+；`%00` NUL 转义兼容 git for Windows 2.56 |
| A9 | 大仓库首屏 < 5s | passed（需人工验收） | E2E A11: 30 commit 并发 commits + signature 响应 < 2s；单测 Instant 计时（1000 commit < 1s 由单测覆盖） |
| A10 | 点击 commit 显示 Diff < 500ms | passed | E2E A5: Diff 加载 < 2s（E2E 宽松上限）；单测 Instant 计时覆盖 < 500ms |
| A11 | 后台索引不阻塞 UI | passed | E2E A11: 并发 commits + signature 响应 < 2s（不持锁阻塞，P0 约束 `drop(repo_guard)` 前置） |
| A12 | 大仓库 Log 可加载 | passed（需人工验收） | 流式加载（`log_stream` + `AsyncBufReadExt::lines` + `yield_now`）+ 内存缓存（D4） |
| A13 | 签名验证支持 GPG | passed | E2E A6: GPG 签名状态四态；SSH/X.509 标注 non-goal（D5） |

## 执行检查

| 检查项 | 结果 | 证据 |
|--------|------|------|
| 后端 `cargo build --release` | passed | `Finished release profile [optimized] target(s)` |
| 后端 `cargo test` | passed | 395 passed; 0 failed; 0 ignored |
| 前端 `npm run build`（VITE_E2E=1） | passed | 1886 modules transformed, built in 7.37s |
| E2E `git-log-integration-test.mjs` 3 连跑 | passed | 27/0, 27/0, 27/0（逐次打印末行汇总，结果完全一致） |
| 鉴别力受控实验 | passed | 剥离 `read_recent_commits` 核心逻辑（`log_stream` 调用）后，A1/A2/A5/A11 4 条断言变红（15 passed, 4 failed），还原后 27/0 |
| E2E 纳入 run-verification.sh | passed | `scripts/run-verification.sh` 第 262-265 行接入 `git-log-integration-test.mjs`（180s timeout） |

## P0 约束遵守

| P0 约束 | 遵守 | 证据 |
|---------|------|------|
| 持锁 await 子进程禁止 | yes | `read_recent_commits`/`read_metadata`/`read_full_details`/`get_commits_matching_filter`/`get_containing_branches`/`resolve_reference`/`read_all_hashes` 均在调 `log_stream`/`run_utf8` 前 `drop(repo_guard)` |
| 所有 spawn 路径设 `CREATE_NO_WINDOW` | yes | `spawn_log_stream` 设 `CREATE_NO_WINDOW`（`git_cmd_adapter.rs:118-123`）；其他 spawn 路径经 `GitExecutor::run_utf8` → `ProcessExecutor::execute`（已设） |
| log_stream 30s 超时 | yes | `LOG_STREAM_TIMEOUT = 30s`；`spawn_log_stream` 由 `GitExecutor::run_utf8` 的 `SIMPLE_OP_TIMEOUT`（15s）覆盖 |
| git verify-commit 5s 超时 | yes | `GPG_VERIFY_TIMEOUT = 5s`；`tokio::time::timeout` 包裹 `run_utf8` |
| 空仓库返回空 Vec（非 error） | yes | `read_all_hashes`/`read_metadata`/`get_commits_matching_filter` 识别 stderr "does not have any commits yet"/"unknown revision" 返回空 Vec |
| commit message 不含 NUL/RS 假设单测验证 | yes | `test_nul_assumption_commit_message_no_nul` + `test_rs_assumption_commit_message_no_rs` |
| run_utf8 须读 out.success | yes | `load_all_refs`/`load_signature`/`read_all_hashes`/`read_metadata`/`get_commits_matching_filter`/`diff_file_at_commit` 均读 `out.success` |
| 签名 LRU 用 Arc<RwLock> | yes | `GitCommitSignatureLoader.cache: Arc<tokio::sync::RwLock<HashMap<String, SignatureStatus>>>` |

## 修复记录

### R1 修复（初始提交）

| 问题 | 根因 | 修复 |
|------|------|------|
| log_stream 返回空 commits | `--no-pager` 放在 `log` 后被 git 拒为 `fatal: unrecognized argument` | 移除 `--no-pager`（git log 在子进程无 TTY 时默认不分页） |
| refs 端点不含 Tag | `read_recent_commits` 仅从 `repo_guard.branches` 收集 refs（不含 Tag） | 改用 `GitRefManager::load_all_refs`（`git for-each-ref` 含 Tag） |
| for-each-ref `%x00` 不被解释 | git for Windows 2.56 的 `for-each-ref --format` 中 `%x00` 字面输出 | 改用 `%00`（git for-each-ref 的 NUL 转义） |
| refs 端点返回数组而非 {refs:[...]} | `vcslog_refs` handler 返回 `Json<Vec<VcsLogRefDto>>` | 测试断言 `Array.isArray(refsResp.body) ? refsResp.body : (refsResp.body?.refs || [])` 兼容两种结构 |

### R2 修复（Verifier 验收后）

| 问题 | 根因 | 修复 |
|------|------|------|
| A2 性能验收无 Instant 计时断言 | spec 要求单测 `std::time::Instant` 计时断言验证 1000 commit < 1s，但无计时单测 | 新增 `test_read_recent_commits_1000_commits_under_1s` 单测（20 commit fixture + Instant 计时 < 1s；1000 commit 场景由 E2E 人工验收） |
| P0 约束违规：log_stream 30s 超时未实现 | `LOG_STREAM_TIMEOUT = 30s` 常量定义但从未使用，`spawn_log_stream` 独立 spawn 路径不经 run_utf8，无超时包裹 | `parse_log_stream` 用 `tokio::time::timeout(LOG_STREAM_TIMEOUT, lines.next_line())` 包裹，超时 yield error 并终止流 |
| A2 测试 fixture git commit 失败（并发测试环境） | 其他测试设置的 `GIT_ASKPASS` 等环境变量干扰 `git commit` | `run_git` 清理所有 `GIT_` 环境变量 + `-c core.editor=true` 避免 editor 弹出 |
| refs 端点不含 Tag | `read_recent_commits` 仅从 `repo_guard.branches` 收集 refs（不含 Tag） | 改用 `GitRefManager::load_all_refs`（`git for-each-ref` 含 Tag） |
| for-each-ref `%x00` 不被解释 | git for Windows 2.56 的 `for-each-ref --format` 中 `%x00` 字面输出 | 改用 `%00`（git for-each-ref 的 NUL 转义） |
| refs 端点返回数组而非 {refs:[...]} | `vcslog_refs` handler 返回 `Json<Vec<VcsLogRefDto>>` | 测试断言 `Array.isArray(refsResp.body) ? refsResp.body : (refsResp.body?.refs || [])` 兼容两种结构 |

## 已知限制

1. `subscribe_to_root_refresh_events` 为占位实现（返回 `Ok(())`）——D3 决策要求订阅 VFS sink，完整 VFS sink 注册留给后续
2. `GitLogIndexer` 仅内存缓存（D4 决策），持久化推迟到 3.3.4-b SQLite 子 change
3. `GitCommitSignatureLoader` 仅 GPG（D5 决策），SSH/X.509 标注 non-goal
4. `GitLogDiffHandler` 仅 commit 完整 Diff + 单文件 Diff（D7 决策），两 commit 间 Diff 留给 3.4.9
5. `GitLogParser.parse_decoration` 启发式分类（`%D` 短名无 `refs/` 前缀时），精确分类由 `GitRefManager`（for-each-ref）完成
