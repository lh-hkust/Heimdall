# 审计整改 · 阶段 0 基础设施 / 阶段 1 持久化 / 阶段 2 VCS 接线缺口 · 验证记录

> 分支 `feature/audit-fix-infra`，基线 `1776c02`（审计对象 `feature/git-core @ 5dde071`）。
> 审计来源：`2026-11-04-03-阶段0基础设施.md`、`-04-阶段1平台核心.md`、`-05-阶段2VCS平台.md`、`-总览-…§3/§4`。
> 本文件记录逐项结论、证据、受控实验与遗留项；**未把 blocked 项写成 passed**。

## 1. 逐项结论

| # | 审计项 | 结论 | 证据 |
|---|---|---|---|
| 1 | R7 配置/状态目录分裂（P1） | **fixed** | 新增 `HeimdallDirs`（`config.toml` 父目录为唯一派生源）；`grep -rn 'join(".heimdall")' backend/src` 仅剩 `config/mod.rs`；`logging.rs:74` / `locks.rs:90` / `diff/cache.rs:284` / `api.rs`（view-state ×2、ui-config ×2）/ `state.rs` projects.json 全部改派生；`ContentRevisionCache` 在构造时固定 `cache_base`（避免运行期 env 变动导致读写目录漂移）。测试：`config::tests::all_state_paths_derive_from_config_dir_env_override`、`infra_fix_integration::all_state_paths_derive_from_single_config_dir`、`diff::cache::tests::cache_root_uses_configured_base`；实机：`HEIMDALL_CONFIG_PATH=<tmp>` 启动后状态目录只出现 `logs/`、`projects.json`，真实 `~/.heimdall` mtime 不变。 |
| 2 | 进程执行：超时未杀进程树（P1） | **fixed** | `process/executor.rs::kill_process_tree`：Windows `taskkill /T /F /PID`（`CREATE_NO_WINDOW`）+ `start_kill` 兜底；Unix `process_group(0)` + `kill -KILL -pgid`；reap 仍有界 ≤3s。测试：`infra_fix_integration::process_tree_timeout_kills_grandchild_on_windows`（哨兵 `ping.exe` 副本作孙进程，超时后 `tasklist` 不再出现；4 连跑稳定）。 |
| 3 | 进程执行：输出无上限（P2） | **fixed** | `read_capped` 流式读取，上限 stdout 32MiB / stderr 256KiB；超限截断并置 `ProcessOutput.stdout_truncated/stderr_truncated`，**继续排空管道**防死锁。测试：`read_capped_truncates_and_drains`（cap=16/输出 200B/duplex 64B 背压）、`read_capped_exact_cap_is_not_truncated`、`read_capped_keeps_small_output_intact`、`process_executor_marks_small_output_untruncated`。 |
| 4 | `CREATE_NO_WINDOW` 多副本（R10） | **partial（本模块 fixed）** | `process/executor.rs` 收敛为模块级唯一 `CREATE_NO_WINDOW` + 直接复用；`git_cmd_adapter.rs` / `main.rs` / `api.rs` / `git_log_provider.rs` 的副本不在本批文件所有权内，**移交对应修复员**。 |
| 5 | 窗口边界写而不读（P2/F1-01） | **N/A（审计建议 a）** | 浏览器页签形态后端无法 `SetWindowPos`：保留 `GET/PUT /api/ui/window-bounds`（避免破坏既有 E2E），改为顶层键**合并**式持久化 + 64KB 上限，删除"启动读取并应用窗口尺寸"的误导语义（`api.rs` 注释明写 non-goal）。`persistBounds` 前端死代码由 UI/i18n 修复员按同结论处理。 |
| 6 | VFS 保存丢 BOM / CRLF→LF（P1 F6-01） | **fixed** | `VirtualFileContent` 增 `bom`/`eol`（`lf|crlf|mixed|none`）；`encode_text_for_save` 以磁盘现有文件为准原样回写；混合行尾行数不变时逐行复用原终止符；显式 `bom`/`eol` 覆盖才转换；`PUT` 请求体新增可选字段；顺带保留原权限位（F6-04 同一保存路径）。测试：`utf8_bom_roundtrip_preserves_bom`、`crlf_roundtrip_preserves_crlf`、`mixed_endings_preserved_when_line_count_unchanged`、`explicit_eol_override_converts_line_endings`、`detect_line_ending_boundaries`；实机（2684）`bom.txt` GET → `bom:true,eol:"crlf"`，提交 LF 内容后磁盘仍为 `EF BB BF … \r\n`。 |
| 7 | 行级暂存未处理 autocrlf（P1 F2-12③） | **fixed** | `git.rs::normalize_worktree_side_for_index`：以 index/HEAD blob 行尾为准，工作区 CRLF→LF（git clean 语义），CRLF 仓库不误改。测试：真实临时仓库 + `core.autocrlf=true`：行级 stage 后 `git show :0:a.txt` 为纯 LF、`git status` 为 `M  a.txt`（无工作区差异）；另 4 条纯函数分支。**同时修复** `ProcessExecutor` stdin 写后不关闭导致 `git apply --cached -` 挂到 15s 超时（该回归测试首次运行即暴露），新增 `stdin_is_closed_after_write_so_child_sees_eof`。 |
| 8 | VFS 事件无出口（P2 R6/F4-02） | **fixed（后端）** | VFS 全局 sink（`WatcherKind::Events`）+ `broadcast`(256) + 单调 `change_seq`；`GET /api/events` SSE（15s 心跳、断开自动释放 receiver、`Lagged` 降级事件）、`GET /api/events/seq`（轮询降级 + `subscribers` 可观测）。测试：`publish_change_increments_seq_and_broadcasts`、`app_state_exposes_change_event_bus`；实机：SSE 收到 `event: change` + `{seq,project_key,kind,path}`，断开后 `subscribers:0`。前端订阅由 UI/i18n 修复员接线（契约见 §3）。 |
| 9 | 多仓库变更聚合（F2-08/F2-09） | **fixed** | `Change` 增 `repo_id`/`root`（Option + 序列化跳过）；`merge_repo_changes` 按 `(root,file,staged)` 去重；`repo_status` 两路径统一 `collect_project_changes`（循环内收集、循环外单次 `update_changes`）；子模块变更加子模块 `root` 分桶。测试：`multi_repo_changes_are_merged_not_overwritten`（N=2 不退化、同名文件可区分）、`merge_dedupes_by_root_file_and_staged`、`submodule_changes_carry_their_own_root`。 |
| 10 | 多 Git root 发现（F2-03） | **fixed（发现层）/ partial（性能验收）** | `git_discovery::discover` 在 content_root 非仓库时**有界递归**（深度 ≤3、跳过 `node_modules/target/.*`、命中不下钻）；根是仓库时行为不变；`api.rs` 注册入口改读项目模型 `default_module.content_roots`（缺省回退项目根）。测试：`discovers_nested_repos_in_monorepo_root`、`root_repo_does_not_descend_into_children`、`nested_discovery_respects_max_depth`、`nested_discovery_skips_dependency_dirs`。**未做**：10+ 仓库 <500ms 性能夹具（审计 §5.2），建议后续 change 承接。 |
| 11 | 持久化 Git Log 索引（F2-19） | **deferred** | `git_log_indexer.rs` 属 git-core 修复员所有权；无承接 change（审计已指出 3.3.4-b 从未立项）。建议单独立项，本批不动。 |

## 2. 受控实验（E2E 通过判据第 3 条：断言必须有失败能力）

| 植入缺陷 | 命令 | 观察 | 还原 |
|---|---|---|---|
| 移除 `normalize_worktree_side_for_index` 的 CRLF 归一化（直接返回工作区内容） | `cargo test --manifest-path backend/Cargo.toml line_stage` | **1 条断言变红**：`index blob 必须是 LF（修复前会带 \r）`，`exit=101` | 从备份还原，测试恢复绿 |
| `read_capped` 忽略 cap 全量收集 | `cargo test --manifest-path backend/Cargo.toml read_capped_truncates` | **1 条断言变红**（`read_capped_truncates_and_drains`），`exit=101` | 从备份还原，测试恢复绿 |

## 3. 新增/变更契约（前端待接点）

### 3.1 SSE `GET /api/events`

```
event: change
data: {"seq":3,"project_key":"<config::project_key(project_root)>","kind":"modify","path":"src/a.rs"}
```

- `kind ∈ create|modify|remove|rename`；`path` 相对项目根、`/` 归一化，**可能为空串（目录级事件）**；
- `project_key` 是路径派生分区键，不是 `/api/projects` 的 hash id；单项目场景可忽略；
- `lagged` 事件：`{"missed":N,"seq":M}` → 前端应全量刷新；
- 心跳：每 15s `: heartbeat` 注释行；断开后 `subscribers` 回落（`GET /api/events/seq` 可观测）。
- **前端待接**：`EventSource('/api/events')`，收到 change 后按 `path` 增量刷新项目树 / Changes / 编辑器标签。

### 3.2 轮询降级 `GET /api/events/seq` → `{"seq":N,"subscribers":M}`

### 3.3 VFS 文件读写

- `GET /api/vfs/:project_id/file?path=` 新增响应字段 `bom: bool`、`eol: "lf"|"crlf"|"mixed"|"none"`；
- `PUT` 请求体新增可选 `bom: bool`、`eol: "lf"|"crlf"|"mixed"`；**省略即保持磁盘原样**
  （前端 CM6 归一化 LF 后直接保存不会改坏 CRLF 文件）；显式传值才转换。
- 前端待接：`EditorState.lineSeparator(eol==='crlf'?'\r\n':'\n')`，保存时回传 `bom`/`eol`。

### 3.4 `Change` 序列化字段（`crates/git-changes`）

新增可选 `repo_id` / `root`（`Option<String>`，为空不序列化，旧消费者不受影响）。

### 3.5 窗口边界（N/A）

`PUT /api/ui/window-bounds` 改为顶层键合并 + 64KB 上限；语义为 UI 状态持久化/回读，
**不是**窗口控制。Web 页签形态下"重启后窗口尺寸恢复"为 N/A。

## 4. 测试结果

| 套件 | 结果 |
|---|---|
| `cargo build --manifest-path backend/Cargo.toml`（基线） | 通过（101 warnings，既有） |
| `cargo test --manifest-path backend/Cargo.toml` | **436 passed / 0 failed**（bin）+ **53 passed**（git_cmd_framework_integration）+ **63 passed**（infra_fix_integration）；连续 3 次运行结果一致 |
| `cargo test -p git-changes` | **63 passed / 0 failed** |
| `cargo test -p git-discovery` | **24 passed / 0 failed** |
| 实机冒烟（端口 **2684**，临时 `HEIMDALL_CONFIG_PATH`，`localhost`，`--noproxy`） | 配置隔离 ✓、SSE ✓、seq 递增 ✓、断开清理 ✓、BOM+CRLF 保存保真 ✓、无残留进程 ✓ |

> 未使用 2652 端口；未 push；未修改主工作区。
>
> 并行稳定性加固：① `ContentRevisionCache` 构造时固定 `cache_base`（并新增
> `with_base_dir`），diff 缓存测试不再依赖进程级 `HEIMDALL_CONFIG_PATH`；
> ② 新增集成测试二进制通过 `backend/tests/support/process.rs` 只引入 `executor`，
> 避免复制 `git_executor` 既有测试的进程级 `GIT_DIR` 竞态（`git_executor_clears_git_env_vars`
> 在进程内设置 `GIT_DIR=/nonexistent/path`，与并行 git 测试的 setup 竞态——
> pre-existing，该文件不在本批所有权内，未改）。加固前全量测试 3 次出现 2 次
> flaky（`content_revision_cache_clear_disk` / `run_raw_returns_bytes`），加固后
> 连续 3 次全绿且结果一致。

## 5. 与其它修复员的冲突点 / 移交

| 文件+函数 | 归属 | 说明 |
|---|---|---|
| `process/git_executor.rs`（`GIT_ENV_SETS` 缺 `LC_ALL=C`） | git-core | 审计 03 §2 未在本批修（不在所有权内）；本批只改了 `process/executor.rs`。 |
| `git_cmd_adapter.rs` / `main.rs` / `api.rs:credentials` / `git_log_provider.rs` 的 `CREATE_NO_WINDOW` 副本 | 各自负责人 | 本批把 `process/executor.rs` 收敛为单一定义；`api.rs` 的 ssh-add 副本与 `~/.ssh` 读取（非 Heimdall 状态目录）保持不动。 |
| `api.rs` git 路由 / `git_log_indexer.rs` / `git_log_*.rs` | git-core | 未改动；`Change` 新增字段为可选，向后兼容。 |
| 前端 `App.vue::persistBounds`、项目树/Changes 订阅 | UI/i18n | 后端契约见 §3；后端不再有"窗口控制"语义。 |
| `api.rs` `repo_status` 聚合段（F2-08/09） | 本批（已授权） | 抽出 `collect_project_changes`，两路径统一。 |