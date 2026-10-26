## Why

四轮审查（R1→R4）反复出现"修复只做了一半 / 同类路径遗漏"系统性问题：
整改者聚焦审查点名的行号，遗漏同一底层模式的全部实例，导致同类缺陷跨轮次反复出现。

`docs/same-pattern-sweep.md`（扩散排查规范）+ `docs/verification-matrix.md`（分支覆盖矩阵）
已入库但未在真实修复中落地。本 change 是这两个规范首次落地——把当前已知 12 类模式的
全仓实例一次修完，避免各 change 各修各的、互相漏。

任务基线：`<local-workspace>\知识管理\ai-coding\heimdall-project\proposals\phase-1-platform-core\05-audit-sweep.md`
第 2 节「已知模式全仓实例清单」。

## What Changes

按 2026-10-26 HEAD 重新 grep 后实际待修的模式实例（已修复或评估无需改的记录跳过原因）：

### 修复（实际有缺陷）

- **模式 B/G**：`api.rs update_settings` 的 `if let Err(e) = config.save_atomic().await` 静默
  吞 save 失败返回 200 → 改为 `map_err` 返回 500，对齐 `update_general_settings` 基线
  （`api.rs:3804`）
- **模式 C**：`indexing/mod.rs collect_indexable_files_recursive`（`mod.rs:699-728`）同步
  `std::fs::read_dir` 递归无深度限制 → 加 `max_depth` 参数 + 深度上限，防止符号链接环/
  极深目录栈溢出
- **模式 E**：`indexing/mod.rs cancel_and_clear` 锁顺序 `handles → indices → dirty → roots`
  与 `start_scan` 基线 `dirty → indices → handles` 相反 → 统一为 `dirty → indices → handles
  → roots`（P3，无死锁但顺序不一致，R3 报告）
- **模式 I**：`file-indexing verification.md` A12 traversal 验收 reason 为"代码审查确认"，
  无 E2E 实证 → 补 traversal E2E（indexing=false 全文搜索分支），并更新 verification.md
- **模式 J**：`file-indexing verification.md` 测试数滞后（声称 126 实际 142+）→ 修正测试数
  + reason 与实际证据对齐
- **模式 K**：`tray-smoke-test.mjs:52,56` taskkill/tasklist + `vfs-test.mjs:83` taskkill
  缺 `windowsHide:true` → 补齐（R4 已修 helpers.mjs gitIn，但 taskkill 同类遗漏）
- **模式 L**：`ProjectList.vue handleRemove`（`views/ProjectList.vue:122`）catch {} 同时吞
  用户取消和真实 DELETE 失败 → 区分用户取消（ElMessageBox reject 'cancel'/'close'）与
  真实错误，后者补 `ElMessage.error` 提示

### 跳过（已修复或评估无需改，记录原因）

- **模式 A**（res.data 双解包）：R2/R4 已修，2026-10-26 grep 仅在注释行出现，实际用法已
  改 `res?.xxx`。跳过修复，但补 UI 数据流断言（模式 I 的一部分）
- **模式 D**（UTF-8 字节切片）：R2 已修 `char_indices`，2026-10-26 grep 无新实例
- **模式 F**（indexing_enabled 死字段）：platform-core 已删，AppConfig 字段名为 `indexing`
  而非 `indexing_enabled`；`indexing/mod.rs:236` 的 `indexing_enabled` 是构造函数参数名
  （局部，合法），非死字段
- **模式 H**（run_change_consumer shutdown）：评估后无需改。`change_tx` 由
  `IndexingService`（Arc）持有，`run_change_consumer` 通过 `tokio::spawn` 持有 service
  Arc clone。后端 shutdown 时最后一个 Arc drop → change_tx drop → rx.recv() 返回 None
  → 触发 None 分支处理 pending 后退出。None 分支非死代码，是有效的 shutdown 路径

## Capabilities

### New Capabilities

无（hotfix 不新增 capability）

### Modified Capabilities

无（不改 spec-level 行为，仅修复已实现但未达验收标准的代码 + 补测试证据）

本 change 设置 `skip_specs: true`（纯修复 + 测试补充，无 spec 行为变更）。

## Impact

- 后端：`backend/src/api.rs`（update_settings 错误处理）、`backend/src/indexing/mod.rs`
  （collect_indexable_files_recursive 深度限制 + cancel_and_clear 锁顺序）
- 前端：`frontend/src/views/ProjectList.vue`（handleRemove 错误提示）
- 测试：`frontend/tests/tray-smoke-test.mjs`、`frontend/tests/vfs-test.mjs`（windowsHide）、
  新增 `frontend/tests/audit-sweep-test.mjs`（traversal E2E + UI 数据流断言）
- 文档：`docs/comet/changes/file-indexing/verification.md`（测试数 + A12 reason 修正）

不改 spec、不改 API 形状、不动 UI 视觉。改动文件数 7 个（属 hotfix 范围，未触发文件数
tripwire）。
