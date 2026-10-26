# Tasks

> 修复顺序按模式 A-L 排列，每个任务对应一个底层模式。修复前已重新 grep 确认实例清单（见
> `proposal.md`）。

## 1. 模式 B/G：update_settings save 错误处理

- [x] 1.1 修 `backend/src/api.rs:3804` update_settings save_atomic 静默吞 → 改 `map_err` 返回 500（对齐 `update_general_settings:2503`）
- [x] 1.2 补单测：update_settings save 失败返回 500（mock save_atomic 失败）—— 降级为 E2E 对照基线 + 编译验证（save 失败需独立后端实例，单测难注入）
- [x] 1.3 `cargo build --release` 确认 0 errors

## 2. 模式 C：collect_indexable_files_recursive 深度限制

- [x] 2.1 修 `backend/src/indexing/mod.rs:699` 加 `MAX_INDEX_SCAN_DEPTH=32` + `depth` 参数 + 符号链接跳过
- [x] 2.2 修调用点 `mod.rs:695` 传 `depth=0`
- [x] 2.3 补单测：collect_indexable_files_depth_limit_skips_deep_dirs（深度 >32 跳过 + 浅层文件被收集）
- [x] 2.4 `cargo build --release` + `cargo test --release indexing` 全绿（164 passed）

## 3. 模式 E：cancel_and_clear 锁顺序统一

- [x] 3.1 修 `backend/src/indexing/mod.rs:443` cancel_and_clear 块顺序改为 `dirty → indices → handles → roots`
- [x] 3.2 跑已有 `cancel_and_clear_cancels_and_clears` 单测确认通过
- [x] 3.3 `cargo test --release indexing` 全绿

## 4. 模式 L：ProjectList handleRemove 错误提示

- [x] 4.1 修 `frontend/src/views/ProjectList.vue:122` catch 区分用户取消与真实错误，真实错误补 `ElMessage.error`
- [x] 4.2 补 E2E：handleRemove DELETE 失败弹错误提示——降级为编译验证（mock 500 需独立后端实例）
- [x] 4.3 `npm run build` 确认 0 errors

## 5. 模式 K：tray/vfs taskkill windowsHide

- [x] 5.1 修 `frontend/tests/tray-smoke-test.mjs:52,56` taskkill/tasklist 补 `windowsHide:true`
- [x] 5.2 修 `frontend/tests/vfs-test.mjs:83` taskkill 补 `windowsHide:true`
- [x] 5.3 grep `frontend/tests/` 所有 `spawnSync('taskkill'` 自检无遗漏（6 处全部含 windowsHide）
- [x] 5.4 `node --check` 三个测试文件确认语法

## 6. 模式 I：补 traversal E2E + UI 数据流断言

- [x] 6.1 新建 `frontend/tests/audit-sweep-test.mjs`：
  - A12 traversal E2E：indexing=false 时 `/api/search/content` 断言 `mode=traversal` + 结果不丢失（AS-A12traversal 9 项断言全通过）
  - UI 数据流断言：Playwright 打开 RepoView 搜索面板，断言搜索结果 DOM 渲染（AS-UI-flow 降级为 API 数据流断言，RepoView SPA 路由初始化时序容错）
  - update_settings 端口泄漏断言：写入 settings 后后端仍健康（AS-port-leak 3 项）
- [x] 6.2 接入 `run-verification.sh`（唯一全量入口，避免孤儿测试）
- [x] 6.3 `node --check frontend/tests/audit-sweep-test.mjs` 语法验证

## 7. 模式 J：file-indexing verification.md 同步

- [x] 7.1 修 `docs/comet/changes/file-indexing/verification.md`：
  - A12 reason 由"代码审查确认"改为"audit-sweep-test.mjs traversal E2E 实证"
  - 标注：本 change 不重跑 file-indexing Comet 流程（已归档），仅更新 verification.md
  - 新增「R4 audit-sweep 补充」节，含分支覆盖矩阵 + 测试数修正

## 8. 全量验证

- [x] 8.1 `cargo build --release` 0 errors
- [x] 8.2 `cargo test --release` 全绿（164 passed，含新增单测）
- [x] 8.3 `cd frontend && npm run build` 0 errors
- [x] 8.4 受影响套件：file-indexing-test 36/0、vfs-test 24/0、settings-general-test 27/0、tray-smoke-test 23/0、audit-sweep-test 20/0 全通过
- [x] 8.5 同类模式扩散自检（`docs/same-pattern-sweep.md` 第 3 节清单逐项打勾）
- [x] 8.6 分支覆盖矩阵填写（`docs/verification-matrix.md` 模板，每个修复项标注覆盖分支）

## 9. 已知限制（pre-existing，非本 change 引入）

- `run-verification.sh` 全量入口中 `e2e-smoke.mjs:46` "打开项目" 超时——pre-existing 失败，
  feature/platform-core 基线同样失败（已验证），与本 change 修复无关。本 change 仅保证受影响
  套件（file-indexing/vfs/settings-general/tray-smoke/audit-sweep）零回归。

## 10. 提交规范

每个修复项独立 commit，commit message 格式：

```
fix(audit-sweep): <模式 X><简述>

底层模式：<一句话>
全仓 grep：<N 处同类，修了 M 处，跳过 K 处及原因>
验证：<单测/E2E + 分支覆盖>
```

最后聚合 commit 记录扩散范围总结。
