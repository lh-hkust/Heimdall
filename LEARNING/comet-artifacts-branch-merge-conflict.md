# Comet 产物与 Git 分支合并冲突

## 异常现象
1. Comet 推进状态（Builder↔Verify↔Archive）会不断更新 `docs/comet/changes/<name>/comet-state.yaml` 并生成 `verification.md`，这些是验证证据需入库，但容易在提交时遗漏。
2. 将更新后的 `feature/platform-core`（已合入 main）合并进特性分支时，`backend/src/api.rs` 产生冲突：HEAD 添加了 `/ui/window-bounds` 路由，platform-core 添加了 `/vfs/*` 路由。

## 解决方式
1. Comet 状态产物：验证结束后 `git add` comet-state.yaml + verification.md，单独提交 `chore(ui-framework): 记录 Comet 验证结果`。
2. 路由冲突：两个路由都保留（共存），手工编辑解决冲突：
```rust
.route("/system", get(system_info))
.route("/system/shutdown", post(system_shutdown))
.route("/ui/window-bounds", get(get_window_bounds).put(save_window_bounds))
// VFS（T0: 3.1.3）—— 文件元数据缓存 + 变更监听
.route("/vfs/:project_id/tree", get(vfs_tree))
.route("/vfs/:project_id/file", get(vfs_file))
.route("/vfs/:project_id/refresh", post(vfs_refresh))
```

## 合并流程（用户规范）
1. `git fetch origin` 更新远程。
2. 主仓库 `git merge origin/main` 更新 `feature/platform-core`（公共分支）。
3. worktree 内 `git merge feature/platform-core` 将 main 内容并入特性分支，解决冲突。
4. 合并后验证：`npm run build` + `cargo build --release` + E2E 测试（确认无回退）。
5. 主仓库 `git merge --squash feature/ui-framework` + 提交，squash 合入公共分支。
6. `git diff --stat feature/platform-core feature/ui-framework` 确认 diff 为 0（无遗漏）。
7. 推送公共分支和特性分支；主仓库切回原分支不干扰其它会话。

## 关键教训
- Comet 状态产物（comet-state.yaml/verification.md）必须入库，是验证证据。
- main 合并冲突时，并行 feature 的路由/字段应共存而非互斥。
- 合并后必须真实构建 + E2E 验证，且用 diff 确认两分支内容一致（无遗漏）。
