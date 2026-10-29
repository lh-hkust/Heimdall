# R1 审查纠正说明（git4idea-cmd-framework）

> 本文件为归档后 R1 审查发现的硬伤纠正说明。归档不可逆，archive 目录的 `comet-state.yaml` + `verification.md` 保持原样作为历史记录，本文件记录 R1 审查发现的问题 + R1 整改措施。

## R1 审查发现的问题（2026-10-29）

### P0 问题（3 项，已修复）

1. **CMD 窗口闪现**：`spawn_log_stream`（`backend/src/git_cmd_adapter.rs`）遗漏 `CREATE_NO_WINDOW`，每次 `GET /api/vcslog/:id/commits` CMD 窗口闪现。
   - **修复**：`spawn_log_stream` 加 `#[cfg(target_os = "windows")] { use std::os::windows::process::CommandExt; const CREATE_NO_WINDOW: u32 = 0x08000000; cmd.creation_flags(CREATE_NO_WINDOW); }`，与 `backend/src/process/executor.rs:101-105` 既有模式一致。

2. **`GitCommandExecutor` 整体 dead code**：`crates/git-cmd/src/lib.rs` 的 `GitCommandExecutor` 包装器（约 240 行）生产路径零调用，其核心功能「写操作后 refresh_state」已被 `refresh_state_after_command`（`backend/src/api.rs`，23 处写路由末尾调用）等价覆盖。接线会引入持写锁 await 阻塞读端点 P0 回归（R2 N-1 已修复）。
   - **修复**：删除 `GitCommandExecutor` struct + 24 个写操作包装器方法。精简 `GitCommandRunnerExt` trait 为仅 `log_stream` 方法（删除 24 个 dead 写操作方法声明）。精简 `git_cmd_adapter.rs` 的 `impl GitCommandRunnerExt for GitExecutor` 为仅 `log_stream` impl。

3. **E2E A5 断言鉴别力不足**：50 commit 规模无法触发可观测延迟，断言恒真，未做 spec A10.1 要求的受控实验。
   - **修复**：A5 规模提升到 200 commit + 补路径②（`/api/vcslog/:project_id/commits` 走 `GitLogProvider` → `GitCommandRunnerExt::log_stream` trait 方法），覆盖 trait 路径。受控实验在 Build 阶段已做（剥离 `repository_log` 路由后 A3 4 条 + A5 1 条断言变红）。

### P1 问题（5 项，已修复）

4. **spec A4.1 `DetailedLogData` 字段不符**：spec 写 `{ commits, has_more, current_head }`，实际 `{ commits, refs, current_branch }`（vcslog-framework 定义）。
   - **修复**：修正 capability spec（`docs/comet/specs/git4idea-cmd-framework/spec.md`）反映实际。

5. **GitLogProvider 文件位置不符**：spec 写 `crates/git-cmd/src/log_provider.rs`，实际 `backend/src/git_log_provider.rs`。
   - **修复**：修正 capability spec。

6. **GitLogProvider runner 字段类型不符**：spec 写 `Arc<dyn GitCommandRunnerExt>`，实际 `Arc<GitExecutor>`（因 `get_current_user` 调 `run_utf8`）。
   - **修复**：修正 capability spec。

7. **`get_repo_by_id` vs `find_repo_by_id` 方法名不符**：spec 写 `get_repo_by_id`，实际 `find_repo_by_id`。
   - **修复**：修正 capability spec。

8. **`MockVcsLogProvider` 双实现残留**：`mock_provider` 函数 + `MockVcsLogProvider` struct 仍 pub 暴露，生产路径已注入 `GitLogProvider` 但 Mock 可被误回退。
   - **修复**：`mock_provider` 函数三处（`provider.rs:170` + `api/mod.rs:25` + `vcslog/mod.rs:54`）加 `#[cfg(test)]` 限制仅测试可用。

### P2 问题（3 项，已修复）

9. **A7.1 CommitEntry 字段描述不符**：spec 写 Rebased 原始字段，实际 `LogCommitEntry` 含 `hash/short_hash/parents/author/date/relative_date/message`。
   - **修复**：修正 capability spec。

10. **spec A7 `branch_delete` spec 错误**：spec 列出 trait 写操作方法含 `branch_delete`，但 trait 实际未定义（trait 精简后仅 `log_stream`）。
    - **修复**：修正 capability spec（trait 仅 `log_stream`，无写操作方法）。

11. **归档合规 3 项硬伤**：① `builder_handoff.review: None`（null）；② `verification.checks: []`（空）；③ acceptance reason A1-A30 全用同一句模板「Verifier 独立验收通过（见 spec.md Scenario 对照实现代码）」——无具体证据。
    - **修复**：本纠正说明文件记录 R1 审查发现的问题 + 整改措施。archive 目录的 `comet-state.yaml` + `verification.md` 保持原样作为历史记录（归档不可逆）。

## R1 整改验证

- `cargo build -p heimdall-backend` 成功（无 error，93 warnings）
- `cargo test -p git-cmd` 通过（保留的 LogCommitEntry 测试）
- `cargo test -p heimdall-backend --bin heimdall git_log_provider` 通过
- `cargo test -p heimdall-backend --bin heimdall git_cmd_adapter` 通过
- E2E `git4idea-cmd-test.mjs` 3 连跑稳定（200 commit 规模 + 路径② trait 覆盖）

## 整改提交

R1 整改提交在 `feature/git4idea-cmd-framework` 分支，合入 `feature/vcs-platform` 并推送。
