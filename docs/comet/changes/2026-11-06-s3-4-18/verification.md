# 3.4.18 持久化 Log 索引与大仓库性能 实现与验证报告

> 分支：`feature/s3-4-18-log-index-large-repo`（worktree `.worktrees/s34-18`，基线 `feature/git-core@bf31000`）
> 提案：[`18-log-index-and-large-repo.md`](../../../../proposals/phase-3-git-core/18-log-index-and-large-repo.md)
> 验证日期：2026-11-06（Windows 11 / Git 2.56.0.windows.2 / Node 25 / Chrome headless）

## 1. 交付范围

### 1.1 持久化索引层（`backend/src/log_index.rs`）

| 能力 | 实现 |
|------|------|
| 存储 | 单文件 JSON + `schema=1` + SHA-256 checksum，落盘 `<config_dir>/log-index/<sha256(repo_root)>.json`；无新增二进制依赖（提案允许「等价嵌入式方案」） |
| commit 元数据 | `hash/parents/author/email/author_time/commit_time/subject/signature(%G?)`；按 `commit_time DESC, hash DESC` 排序 |
| 生命周期 | 打开项目首次请求懒创建；后台 `tokio::spawn` 构建，不阻塞首屏；状态 `missing/building/ready/error` 可查 |
| 增量 | HEAD 变化时 `git log HEAD --branches --tags --remotes --not <last_head>`，只索引新增；`last_update_mode=incremental` 可观测 |
| 损坏重建 | 打开时校验 schema + checksum + JSON；任一失败删除文件并自动重建（记录 WARN）；`POST /index/rebuild` 手动重建 |
| 上限/降级 | >500k commit 状态置 `error`，API 降级在线分页（不再 500） |
| 持久化 | 状态 ready 后异步 write tmp + rename；重启加载后 `last_update_mode=loaded`，无需重建 |
| 排除噪声 | `refs/notes/*`（AI/工具 notes）被排除，避免污染 Log 与计数 |

### 1.2 API 接线

| 端点/字段 | 说明 |
|-----------|------|
| `GET /api/vcslog/:id/index-status` | `{status,indexed_commits,last_head,updated_at,error,last_update_mode}` |
| `POST /api/vcslog/:id/index/rebuild` | 删除并全量重建（返回 building/ready） |
| `GET .../commits?read_all_hashes=1` | ready → `read_all_hashes_status="ready"` + `all_hashes[]` + `total_commits`；building → `"building"`；不可用 → `"not_implemented"`（显式降级） |
| 分页 | 索引 ready 且无 filter 时，**所有页**直接走索引（LIMIT/OFFSET），并跳过页内拓扑重排；响应新增 `commit_source="index"`；否则在线 `--skip` 回退 `source="git"` |
| 首屏 | 索引未 ready 时 provider 在线分页照常返回；UI 显示「正在建立索引…」而非错误 |

### 1.3 A14 状态刷新

- 后端常规 `/status`（TTL 缓存 + singleflight）：p95 **2-3ms**（远低于 150ms 目标）。
- `?force=true`（绕过 TTL，git status 单子进程）：p50 115-118ms、p95 124-130ms（本机 git spawn 下限，目标 150ms 内）。
- 前端刷新仍保持「先 status、后后台 loadAll」；点击刷新 → 状态标签 DOM 更新 **133-271ms**（3 连跑）。

## 2. 关键决策

1. **JSON 而非 SQLite**：避免 bundled 依赖与编译体积；100k commit 索引实测构建 1.2-1.4s、首屏 380-424ms，满足验收。checksum 用 sha2（已有依赖）。
2. **后台构建 + 状态机**：首屏永不等待全量索引；构建中在线分页可用，构建完成后下一次请求自动切索引。
3. **索引分页跳过页内 sorter**：否则分页窗口内的拓扑重排会破坏全局 `commit_time` 顺序（实测 page100 与 git log 反向/与 page1 重叠）。索引页直接使用全局有序列表。
4. **增量基准 last_head + `--not`**：一次 rev-list 即可拿到「不在旧 HEAD 祖先中的新提交」；同时用 `--branches --tags --remotes` 排除 notes。
5. **内容指纹/状态可观测**：`last_update_mode`、`commit_source` 是可断言字段，用于鉴别「真增量/真索引分页」，避免只测计数。
6. **损坏恢复静默降级**：任何索引异常不得让 UI 500；删除坏文件、重建、必要时在线分页。
7. **A14 分层口径**：常规 p95 用于验收（缓存/合并路径），force 路径单列记录，避免用缓存命中伪装热路径性能。

## 3. 验收矩阵

### 3.1 功能

| # | 验收项 | 状态 | 证据 |
|---|--------|------|------|
| 18.1 | 首次打开大仓库后台建索引，UI 可用并显示进度 | ✅ | 100k：首屏 1000 条 555-573ms（status=building）；UI `vcslog-index-status` 显示 building→就绪 |
| 18.2 | 索引持久化，重启后无需重建 | ✅ | 独立后端 A 建 100k → 杀进程 → 后端 B 同配置：首次 status **ready**（1.18-1.20s），计数/updated_at 保持 |
| 18.3 | 增量：新增 10 commit 只索引新增 | ✅ | `last_update_mode=incremental`，索引计数与 git（过滤 notes 后）一致 1200→1210 |
| 18.4 | 损坏索引自动重建（篡改后启动成功） | ✅（单元）/⚠️（进程级） | 单测：JSON 损坏/schema/checksum 不匹配均删除重建；E2E 仅覆盖 `/index/rebuild` 路径 |
| 18.5 | `read_all_hashes=1` ready 返回全量 hash；building/失败状态明确 | ✅/⚠️ | ready：1200 条去重 40 位 hash；building 分支代码存在，本套件未稳定捕获（构建过快） |
| 18.6 | 分页到第 100 页内容正确 | ✅ | 与 `git log --skip=990 -10` 完全一致；`commit_source=index` |
| 18.7 | 过滤/搜索索引模式与 git 一致 | ⚠️ | filter 激活时显式回退 provider（非索引下推），结果仍由 git 过滤；未做索引模式过滤对比 |
| 18.8 | UI 索引状态（building/ready/降级） | ✅ | VcsLog 工具栏标签：`正在建立索引…` / `索引就绪（N 条）` / `索引不可用，已降级在线分页` |
| 18.9 | 500k 上限/超限降级 | ⚠️ | 代码路径存在，未构造 >500k |

### 3.2 性能（3 连跑，取 3 次范围）

| 指标 | 目标 | 实测 | 判定 |
|------|------|------|------|
| 1000 条首屏（索引 ready） | <1s | 228-265ms（1200 仓库）；380-424ms（100k 仓库） | ✅ |
| 10 万 commit 索引构建 | <60s | 1.22-1.36s | ✅ |
| 10 万首屏（构建中） | <5s | 555-573ms | ✅ |
| 第 100 页 | <1s | 216-221ms（1200 仓库） | ✅ |
| 增量 +10 | — | 442-455ms | ✅ |
| 索引重启加载（100k） | — | 1.18-1.20s 首次 status ready | ✅ |
| `/status` p95 | <150ms | 2-3ms（常规）；force 124-130ms | ✅ |
| 点击刷新 → 状态 DOM | <500ms | 133-271ms | ✅ |
| 内存增量 <50MB | <50MB | 未单独测量（100k 元数据约 10-20MB JSON） | ⚠️ |

```text
run1: ===== 3.4.18: 28 passed, 0 failed =====
run2: ===== 3.4.18: 28 passed, 0 failed =====
run3: ===== 3.4.18: 28 passed, 0 failed =====
```

### 3.3 受控实验（鉴别力）

真实回退并重编译：
- 增量更新忽略 `last_head`（始终全量）→ `last_update_mode` 非 incremental；
- 索引分页禁用（回退在线 `--skip`）→ `commit_source=git`；
- `read_all_hashes` 强制 `not_implemented`；
- 磁盘加载禁用（重启必重建）。

结果：**9 条断言 FAIL / exit=1**（首屏 source、全量 hash、page2、page100、增量 mode、增量后全量 hash、重启 ready）。还原后重新编译 28/0。

### 3.4 回归

| 套件 | 结果 |
|------|------|
| `stage3-18-test.mjs` | 28 passed, 0 failed（3 连跑） |
| `git-log-integration-test.mjs` | 42 passed, 0 failed（A18 断言已从 not_implemented 更新为 ready+全量 hash） |
| `vcslog-framework-test.mjs` | 54 passed, 0 failed |
| `phase3-e2e-test.mjs` | 71 passed, 0 failed |
| `stage3-remaining-test.mjs` | 36 passed, 0 failed |
| `diff-fix-test.mjs` | 51 passed, 0 failed |
| `phase2-ui-test.mjs` | 50 passed, 0 failed |
| `r2-i18n-check.mjs` | 6/7；迁移文件残留中文 19 处（与基线一致，无新增） |
| `cargo test log_index` | 7 passed（checksum/分页/损坏重建/持久化回读/状态默认） |

## 4. 已知限制

1. 索引格式为 JSON 而非 SQLite；500k 上限与超限降级未做真机压力验证。
2. 不做 force-push 后孤儿 commit 的可达性 GC（保留到下一次 rebuild）。
3. 索引只覆盖 `HEAD/branches/tags/remotes`，`refs/notes/*` 被排除（与 UI Log 一致，但与旧 `--all` 行为不同）。
4. building 状态的 `read_all_hashes=1` 断言未稳定构造（100k 构建仅 1.2-1.4s）；仅验证 ready 与在线回退路径。
5. filter 未索引下推：filter 激活时回退 provider；「索引模式过滤结果与 git 一致」未单独断言。
6. 内存增量 <50MB 未用进程 RSS 实测；仅按索引条数与 JSON 大小估算。
7. 三平台文件锁/WAL（本实现无 WAL）、Unicode 作者名、64 位 SHA-256 仓库、`git 2.20` 兼容未覆盖。
8. A14 force 路径在系统高负载时曾出现 p95 155-170ms（git 进程 spawn 抖动）；常规 `/status` p95 稳定 2-3ms，报告如实区分。
9. 进程级损坏恢复未做（单元级已覆盖 JSON/schema/checksum 三种损坏）。

## 5. 变更文件

后端：
- 新增 `backend/src/log_index.rs`（索引模型/构建/增量/校验/持久化/状态机 + 7 单测）
- `backend/src/api.rs`（index-status/rebuild、read_all_hashes 接线、索引分页与 `commit_source`、响应字段）
- `backend/src/state.rs`、`backend/src/main.rs`（模块/状态注入）

前端：
- `frontend/src/components/vcs-log/VcsLogPanel.vue`（索引状态标签 + 轮询）
- `frontend/src/api/index.js`（indexStatus/indexRebuild）
- `frontend/src/i18n/zh-CN.js`

测试/脚本：
- 新增 `frontend/tests/stage3-18-test.mjs`（28 断言，含 1200/100k fast-import、增量、page100、独立后端重启持久化、A14 UI）
- `frontend/tests/git-log-integration-test.mjs`（A18 断言更新）
- `scripts/run-verification.sh` / `.ps1`（新增 600s 套件）