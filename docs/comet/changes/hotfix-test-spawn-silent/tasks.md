# 任务清单

- [x] 1. 修改 `frontend/tests/helpers.mjs`：`gitIn` 加 `windowsHide: true`
- [x] 2. 修改 `frontend/tests/phase2-conflict-graph-test.mjs`：`gitRaw` 加 `windowsHide: true`
- [x] 3. 修改 `frontend/tests/phase2-stash-tag-blame-reset-history-branch-test.mjs`：本地 git spawn 加 `windowsHide: true`
- [x] 4. 修改 `frontend/tests/phase2-ui-test.mjs`：`gitRaw` 加 `windowsHide: true`
- [x] 5. 修改 `frontend/tests/phase3-e2e-test.mjs`：`git`/`gitRaw` 加 `windowsHide: true`
- [x] 6. 修改 `frontend/tests/phase3-ui-smoke-test.mjs`：`gitRaw` 加 `windowsHide: true`
- [x] 7. 修改 `frontend/tests/pipe-buffer-deadlock-test.mjs`：直接 `spawnSync('git', ...)` 加 `windowsHide: true`
- [x] 8. 修改 `frontend/tests/vfs-test.mjs`：直接 `spawnSync('git', ...)` 加 `windowsHide: true`
- [x] 9. 修改 `frontend/tests/diff-fix-test.mjs`：直接 `spawnSync('git', ...)` 加 `windowsHide: true`
- [x] 10. 修改 `frontend/tests/process-exec-test.mjs`：`setupTempRepo` 的 `spawnSync('git', ...)` 加 `windowsHide: true`
- [x] 11. 修改 `frontend/tests/e2e-extended.mjs`：`git` 加 `windowsHide: true`
- [x] 12. 修改 `backend/src/process/git_executor.rs`：测试模块 git spawn 统一 `CREATE_NO_WINDOW`
- [x] 13. 修改 `scripts/run-verification.ps1`：补全 7 个缺失套件，与 sh 镜像对齐
- [x] 14. 删除调试残留 `frontend/tests/debug-probe.mjs`、`frontend/tests/editor-framework-ipv4-tmp.mjs`
- [x] 15. 验证：后端 `cargo test`（dev+release）+ `bash scripts/run-verification.sh` 全绿
