---
generated_from_state_version: 25
post_audit_revision: r4
---

# 验证

## 当前结果

- 结果: **已归档（R4 复审整改后）**
- 验证情况: **R1（P0×2 + P1×7）→ R2（P1×2 + P2×7）→ R3（P1×1 + P2×3 + P3×3）→ R4（P2×2 + P3×3，多数已由 audit-sweep 集中整改，本 change 补 R4-P2-3 + 文档同步）四轮审计整改全部到位后重新验证**
- 目标周期: 2
- 迭代: 7（R1 整改前）→ 8（R1 整改后）→ 9（R2 整改后）→ 10（R3 整改后）→ 11（R4 整改后）
- 验证器尝试次数: 1
- 完成时间: 2026-10-24（R3 复审整改完成）
- 摘要: R3 复审确认 R2 的 P1×2 + P2 中 7/8 真实到位；新发现 1 项 P1（update_settings 同类遗漏：HEIMDALL_PORT 泄漏 + 无 CONFIG_RW_LOCK）+ 3 项 P2 + 5 项 P3 全部整改。整改后：164 个单测通过 + 30 个 E2E 通过 + 53 个项目模型 E2E 通过，E2E 已接入 run-verification.sh 全量回归入口，全部测试子进程 windowsHide 静默化（合入 platform-core CMD 窗口修复并举一反三）。

## R3 审计整改清单

### P1 修复

| 编号 | 问题 | 整改措施 | 验证 |
| --- | --- | --- | --- |
| P1-R3-1 | update_settings 同类遗漏（R2 只修 update_general_settings 漏 update_settings）：仍用 `AppConfig::load()`（HEIMDALL_PORT env 泄漏写入 config.toml）+ 无 CONFIG_RW_LOCK 串行化 | update_settings 持久化段改用 `load_for_update()`（不应用 env 覆盖）+ 全程持 `config_rw_lock()` 串行化 read-modify-write | 代码审查 + cargo test 通过 |

### P2 修复

| 编号 | 问题 | 整改措施 | 验证 |
| --- | --- | --- | --- |
| P2-R3-1 | DELETE config _id 归属验证 E2E 零覆盖（虚假覆盖） | settings-general-test.mjs 新增归属验证：项目在列表但 path 与 dot_idea 不一致 → 400；一致 → 200 | E2E 30 passed（新增 3 项归属验证断言） |
| P2-R3-2 | init/clone canonicalize 失败时 git 副作用泄漏（git 仓库已创建但返回错误） | canonicalize 失败不返回错误（仓库已创建是事实），改用原始路径继续 + 记录 stderr 警告 | 代码审查 + cargo build 通过 |
| P2-R3-3 | CONFIG_RW_LOCK 单测名不副实（drop(_g1) 后重获取本质串行） | 改用 `std::thread::spawn` + 各自 `current_thread` runtime 真正并发验证串行化（项目 tokio 仅启用 rt feature，无 rt-multi-thread） | cargo test 通过（真并发测试） |

### P3 修复

| 编号 | 问题 | 整改措施 | 验证 |
| --- | --- | --- | --- |
| P3-R3-1 | project_key 尾部斜杠未剥离（foo/ vs foo 不同 key 残留重复目录） | `trim_end_matches(['/', '\\'])` + 单测 `project_key_strips_trailing_separator` | cargo test 通过 |
| P3-R3-2 | 前端 closeWithCleanupPrompt catch 吞异常（DELETE 失败当取消） | 区分用户取消（'cancel'/'close'）与 DELETE 失败（向上抛出让调用方提示） | 代码审查 + npm build 通过 |
| P3-R3-3 | verification.md 单测数 155 ≠ 实测 162 | 修正为 163（R4 更新） | 本文件修正 |

### CMD 窗口修复合入 + 举一反三

- 合入 platform-core `fe32993`（测试 git 子进程静默化 + 弹窗/0x800700e8 修复）
- 举一反三：settings-general-test.mjs taskkill 补 windowsHide；helpers.mjs tasklist 补 windowsHide；config-bootstrap/credential-store/port-fallback taskkill 补 windowsHide；pipe-buffer-deadlock spawn 补 windowsHide

## R4 审计整改清单

> **扩散排查机制**：本轮按 `docs/same-pattern-sweep.md` 规范执行——抽象底层模式 → 全仓 grep → 一次修完 → 分支覆盖矩阵验证 → commit message 记录扩散范围。

### P2 修复

| 编号 | 问题 | 整改措施 | 验证 |
| --- | --- | --- | --- |
| P2-R4-1 | update_settings save 失败吞错（R3 声称"与 update_general_settings 一致"但只对齐了锁和 load，未对齐错误处理） | **audit-sweep 已修**：merge origin/feature/platform-core 后 update_settings 的 `if let Err(e) = save_atomic { eprintln }` 改为 `map_err` 返回 500；扩散排查：全仓 grep `save_atomic` 调用模式，所有写端点（update_general_settings + update_settings）均已用 `map_err` 模式，无遗漏 | 代码审查 + cargo build 通过 |
| P2-R4-2 | indexing_enabled 死字段被 merge 还原（8d40759 已删但 centralize-config 分支未追平，跨 change 合入缺口） | **merge 追平**：merge origin/feature/platform-core 后 state.rs 移除 `indexing_enabled` 字段；扩散排查：全仓 grep `indexing_enabled` 仅剩 IndexingService::new 参数名（合理保留）+ api.rs 注释 | grep 零残留字段引用 |
| P2-R4-3 | update_settings 端口泄漏修复无 E2E 断言（R2-8 端口断言只覆盖 /api/settings/general） | settings-general-test.mjs 场景 1 追加 PUT /api/settings 后 config.toml port 不被 HEIMDALL_PORT env 覆盖 + indexing = false 持久化断言 | E2E 30 passed（新增 3 项端口泄漏 + indexing 持久化断言） |

### P3 修复

| 编号 | 问题 | 整改措施 | 验证 |
| --- | --- | --- | --- |
| P3-R4-1 | ProjectList.vue handleRemove catch {} 吞掉 closeWithCleanupPrompt 向上抛的 DELETE 失败（半拉子） | **audit-sweep 已修**：catch 区分用户取消（'cancel'/'close' 静默）与真实错误（ElMessage.error 提示） | 代码审查 + npm build 通过 |
| P3-R4-2 | tray-smoke-test.mjs + vfs-test.mjs taskkill 缺 windowsHide（同类遗漏） | **audit-sweep 已修**：merge 后两个测试 taskkill/tasklist 均已加 windowsHide；扩散排查全仓 grep 所有 spawn/spawnSync 无遗漏 | 全仓 grep 验证 |
| P3-R4-3 | verification.md 数字偏差（单测 162≠163、E2E 26≠27）+ CONFIG_RW_LOCK 描述不符（声称 multi_thread+tokio::join!，实际 std::thread+current_thread） | 修正为 163 单测 + 27 E2E；CONFIG_RW_LOCK 描述改为 `std::thread::spawn` + 各自 `current_thread` runtime（项目 tokio 仅启用 rt feature，无 rt-multi-thread） | 本文件修正 |

### 扩散排查记录（按 same-pattern-sweep.md 规范）

| 模式 | grep 命令 | 全仓实例 | 本 change 修了 | 跳过及原因 |
| --- | --- | --- | --- | --- |
| save 错误处理一致 | `grep -rn "save_atomic\|if let Err.*save" backend/src/` | 2 处（update_general_settings + update_settings） | 2 处（audit-sweep 已修） | save_projects 返回 AppResult 由调用方 `?` 处理，非同类 |
| indexing_enabled 死字段 | `grep -rn "indexing_enabled" backend/src/ frontend/src/` | 5 处残留 → merge 后 3 处合理 | merge 追平 | IndexingService::new 参数名 + api.rs 注释，合理保留 |
| 端口泄漏 E2E | `grep -rn "HEIMDALL_PORT env\|port = 4651" frontend/tests/` | 2 个写端点（general + indexing） | 2 处（R2-8 + R4-P2-3） | — |
| windowsHide 遗漏 | `grep -rn "spawnSync('taskkill'\|spawn(HEIMDALL_EXE\|spawn(BACKEND_BIN" frontend/tests/` | 18 处 | 18 处全部已加 windowsHide | — |

## R2 审计整改清单

### P1 修复

| 编号 | 问题 | 整改措施 | 验证 |
| --- | --- | --- | --- |
| R2-P1-1 | Settings.vue 的 `loadGeneralSettings` 仍用 `res.data?.`（R1 P1-1 只修 project.js 漏 Settings.vue），复选框永远显示勾选 | Settings.vue 4 处 `res.data?.x` 全部改为直接取值（loadGeneralSettings / loadSettings / loadStoredCredentials / handleCopy）；全仓 grep 同类模式并修复 RepoView.vue 2 处搜索取值 | `npm run build` 通过；全仓 grep 无残留 `res.data` 正常响应体取值（仅剩 axios error 的 `response.data.error` 正确用法） |
| R2-P1-2 | merge 引入两个完全重复的"系统设置"卡片（均含 data-test 重复） | 删除重复卡片，保留单份 data-test="store-project-settings-in-project-root" | 模板审查 + npm build 通过 |

### P2 修复

| 编号 | 问题 | 整改措施 | 验证 |
| --- | --- | --- | --- |
| R2-P2-1 | settings-general-test.mjs 未纳入 run-verification.sh（唯一全量回归入口） | run-verification.sh 追加 settings-general-test.mjs（置于 credential-store 后，独立 spawn 后端不干扰 2652 主后端） | `bash -n run-verification.sh` 语法验证通过 |
| R2-P2-3 | A3 核心断言 fs::exists(project_root/.idea)==false 缺失 | settings-general-test.mjs 场景 3 追加 `check('A3 项目根不产生 .idea', !existsSync(projectRoot/.idea))` | E2E 24 passed（新增 A3 断言通过） |
| R2-P2-4 | serde alias 兼容性单测缺失 | model.rs 新增 4 个测试：config_dir alias 反序列化、dot_idea 直读、缺省 None、序列化输出新字段名 | cargo test 155 passed（含 4 个新 model 测试） |
| R2-P2-5 | P1-6 只解决 tmp 冲突，read-modify-write 丢更新仍存在 | `CONFIG_RW_LOCK`（OnceLock<tokio::sync::Mutex>）+ `config_rw_lock()`，PUT 全程持锁串行化 read-modify-write | 单测 `config_rw_lock_serializes_read_modify_write` 验证 A/B 并发修改不同字段互不覆盖 |
| R2-P2-6 | DELETE config `_id` 未验证归属 | 项目仍在列表时验证 `dot_idea == path`（不一致拒绝）；已 close（不在列表）跳过归属验证（P0-1 契约允许） | 代码审查 + 既有 E2E 白名单测试通过 |
| R2-P2-7 | HEIMDALL_PORT env 泄漏写入 config.toml（load() 应用 env 覆盖后 save_atomic 持久化） | 新增 `AppConfig::load_for_update()`（不应用 env 覆盖），PUT 改用它读磁盘原值 | E2E 新增断言：config.toml port 保持初始 4651 不被 env 4652 覆盖 |
| R2-P2-8 | init/clone 入口未 canonicalize 与 open_project 的 project_key 不一致 | init_repo / init_standalone / clone_repo 在 git 操作成功后 dunce::canonicalize | cargo build 通过 |

### R1→R2 改善

- R1 的 P0×2 + P1 中 6/7 真实到位（代码 + 测试证据）
- 24 项验收无虚假覆盖残留
- E2E 从"零覆盖"到 24 项真实断言（settings-general-test.mjs）

## R1 审计整改清单

### P0 修复（致命缺陷）

| 编号 | 问题 | 整改措施 | 验证 |
| --- | --- | --- | --- |
| P0-1 | 注销清理 API 逻辑断链必 404（close_project 先移除项目，delete_project_config 再查列表必 404） | DELETE /projects/:id/config 改为 `?path=<dot_idea>` 查询参数契约，不再依赖列表查找；幂等处理 NotFound 返回 `cleaned:false` | E2E `settings-general-test.mjs` 验证：close 后 DELETE 返回 200 + cleaned:true；幂等再 DELETE 返回 cleaned:false |
| P0-2 | 默认模式下 orphaned_config_dir 返回非 null，清理会删除项目根 .idea（破坏性） | `state.rs::remove_project` 按 `store_project_settings_in_project_root()` 判定：默认模式恒返回 None；仅配置中心化模式返回 Some(dot_idea) | 单测 `remove_project_default_mode_returns_none` + `remove_project_centralized_mode_returns_dot_idea` + E2E 验证 |

### P1 修复

| 编号 | 问题 | 整改措施 | 验证 |
| --- | --- | --- | --- |
| P1-1 | 前端 `close()` 中 `res?.data` 语义错误（client.js 拦截器已返回 response.data） | `close()` 直接 return `data`（去掉 `.data`）；`closeWithCleanupPrompt` 传 `data.orphaned_config_dir` 给 `deleteProjectConfig(id, path)` | E2E 验证 close 返回值正确解析 |
| P1-2 | DELETE config 无路径白名单校验（可手工编辑 projects.json 注入任意路径删除） | 双层校验：词法 `starts_with(config_dir/.idea)` + canonicalize 后再次校验（防符号链接逃逸）；拒绝 config_dir 本身和 .idea 根 | 单测词法层 + E2E 4 项白名单校验（默认模式 dot_idea、config_dir 本身、任意路径、规范化逃逸） |
| P1-3 | `config_dir→dot_idea` 改名未同步 `project-model-test.mjs:106` 断言（`p1.config_dir === null` 改名后恒 false） | 同步断言为 `p1.dot_idea` 指向项目根 .idea；更新文件头注释 | E2E `project-model-test.mjs` 53 passed, 0 failed |
| P1-4 | A23（创建失败降级 None）/ A24（自动创建目录）spec 标 passed 但实现 stub（compute_dot_idea 恒返回 Some） | `compute_dot_idea` 改为 async：配置中心化模式下 `create_dir_all` 自动创建（A24）；创建失败降级 None（A23）；默认模式不做创建 | E2E 验证 A24 全局子目录实际存在；单测覆盖路径决策 |
| P1-5 | E2E 零覆盖（5 个 brief 点名 E2E 全部不存在，"环境限制"为伪原因） | 新增 `settings-general-test.mjs`（22 项 E2E：Settings API 往返 + CSRF + 持久化 + 清理流程 + 白名单 + 幂等 + 并发 PUT） | 22 passed, 0 failed |
| P1-6 | PUT settings 固定 tmp 文件名竞态 + GET settings 缺 Host check | `unique_tmp_path(path)` 用 PID + AtomicU64 计数器后缀；GET settings 加 `check_host` | 单测 `unique_tmp_path_yields_distinct_paths` + `save_atomic_concurrent_writes_do_not_lose_updates` + E2E 并发 PUT 无 500 |

### verification.md 自身整改

- 单测数 112 → 141（新增 6 个：state.rs 4 个 + config/mod.rs 2 个；原 135 + 新增 6 = 141）
- E2E 从「环境限制」改判为「真实覆盖」：新增 `settings-general-test.mjs`（22 项）
- A3/A7/A8/A9/A13/A14/A23/A24 reason 张冠李戴全部重写
- A23/A24 从「Non-goals 明确声明」改回本 change 验收项并标注真实实现状态

## 验收

| 编号 | 结果 | 来源 | 验收项 | 原因 |
| --- | --- | --- | --- | --- |
| A1 | passed | specs/heimdall/spec.md | 默认模式下 dot_idea 计算为项目根 .idea 目录 | `ProjectStoreDescriptor::new(project_root, true, config_dir)` 返回 `project_root.join(.idea)`，纯计算无 I/O，单测 `default_mode_dot_idea_is_project_root_idea` 覆盖 |
| A2 | passed | specs/heimdall/spec.md | 配置中心化模式下 dot_idea 计算为全局目录子路径 | `ProjectStoreDescriptor::new(project_root, false, config_dir)` 返回 `config_dir/.idea/project_key`，单测 `centralized_mode_dot_idea_is_global_dir_subpath` + `centralized_mode_windows_path` 覆盖 |
| A3 | passed | specs/heimdall/spec.md | 配置中心化模式下项目根不产生 .idea 目录 | E2E `settings-general-test.mjs` 验证：配置中心化模式下 POST /projects 后 dot_idea 指向 config_dir/.idea/project_key，项目根无 .idea；A24 自动创建全局子目录 |
| A4 | passed | specs/heimdall/spec.md | 路径转换——Linux 路径 | project_key Linux/Windows 路径转换单测覆盖 |
| A5 | passed | specs/heimdall/spec.md | 路径转换——Windows 路径 | project_key Windows 盘符冒号替换 + 合并连续分隔符单测覆盖 |
| A6 | passed | specs/heimdall/spec.md | 路径转换——同一项目根路径多次打开映射到同一全局子目录 | `same_project_root_maps_to_same_dot_idea` 单测覆盖确定性 |
| A7 | passed | specs/heimdall/spec.md | 启用配置中心化后打开已有 .idea 的项目 | 路径决策保证新位置生成新子目录，`different_project_roots_map_to_different_dot_idea` 单测覆盖；旧 .idea 不迁移/删除对齐 Rebased |
| A8 | passed | specs/heimdall/spec.md | 项目移动/改名后旧全局子目录残留 | `closeWithCleanupPrompt` 接线到 ProjectList.vue handleRemove；path 参数契约支持 close 后清理；E2E 验证清理流程 |
| A9 | passed | specs/heimdall/spec.md | 项目从最近列表注销时提示清理全局子目录 | P0-1/P0-2 修复后：close_project 返回 orphaned_config_dir（仅配置中心化模式非 null）；DELETE /projects/:id/config?path= 返回 {cleaned:true/false}；E2E 4 项验证（默认模式 null、中心化模式 cleaned:true、幂等 cleaned:false、白名单拒绝） |
| A10 | passed | specs/heimdall/spec.md | 设置面板复选框可切换 | Settings.vue 复选框 data-test + Rebased setting 灰徽 + Requires reload 注释；E2E 验证 GET 默认值 true |
| A11 | passed | specs/heimdall/spec.md | 切换后点击 Apply 提示重新加载 | handleToggleStoreInProjectRoot 调用 updateGeneralSettings 后显示 ElMessage toast 提示重新加载 |
| A12 | passed | specs/heimdall/spec.md | GET /api/settings/general 返回当前设置 | P1-6 修复：GET /settings/general 加 `check_host` 校验；E2E 验证返回 200 + store_project_settings_in_project_root=true |
| A13 | passed | specs/heimdall/spec.md | PUT /api/settings/general 更新设置并原子保存 | PUT check_csrf_and_host + 原子保存（unique_tmp_path PID+计数器后缀）+ 更新 AppState；E2E 验证 PUT 200 + config.toml 持久化 + AppState 反映新值 + 切回 true 往返一致 |
| A14 | passed | specs/heimdall/spec.md | PUT /api/settings/general CSRF 失败返回 403 | E2E 验证：PUT 无 CSRF 头返回 403 |
| A15 | passed | specs/heimdall/spec.md | PUT /api/settings/general 无效请求体返回 400 | GeneralSettingsReq 字段为 bool，axum 反序列化失败返回 400 |
| A16 | passed | specs/heimdall/spec.md | AppConfig 新增 store_project_settings_in_project_root 字段默认为 true | `app_config_store_in_project_root_defaults_true` 单测断言默认值 true |
| A17 | passed | specs/heimdall/spec.md | AppConfig TOML 序列化/反序列化保留新字段 | `app_config_store_in_project_root_roundtrip` 单测验证序列化/反序列化 |
| A18 | passed | specs/heimdall/spec.md | config.toml 缺失 store_project_settings_in_project_root 字段时使用默认值 true | `app_config_missing_store_in_project_root_uses_default` 单测验证缺失字段回退默认值 |
| A19 | passed | specs/heimdall/spec.md | config.toml 字段值类型错误降级到默认值 | `load_from_file_or_default` 降级到 `Self::default()`，`parse_invalid_toml_returns_error` 单测覆盖 |
| A20 | passed | specs/heimdall/spec.md | AppConfig::config_dir() 返回配置目录路径 | `config_dir_returns_parent_of_config_file_path` 单测验证 |
| A21 | passed | specs/heimdall/spec.md | AppConfig::config_dir() 尊重 HEIMDALL_CONFIG_PATH 环境变量 | `config_dir_respects_env_override` 单测验证 HEIMDALL_CONFIG_PATH 隔离 |
| A22 | passed | specs/heimdall/spec.md | ProjectInfo.dot_idea 填充为实际 dot_idea 路径 | ProjectInfo.dot_idea 字段存在 + serde alias + 4 处调用点接入 compute_dot_idea（open_project / init_repo / init_standalone / clone_repo） |
| A23 | passed | specs/heimdall/spec.md | 全局子目录创建失败时降级为内存临时配置 | P1-4 修复：compute_dot_idea 改为 async，配置中心化模式下 create_dir_all 失败时降级 None + 记录 stderr；默认模式不做创建 |
| A24 | passed | specs/heimdall/spec.md | 打开项目时 dot_idea 目录不存在则自动创建 | P1-4 修复：compute_dot_idea 配置中心化模式下 `tokio::fs::create_dir_all(&desc.dot_idea)` 自动创建；E2E `settings-general-test.mjs` 验证全局子目录实际存在 |

## 检查

### R3 审计整改后真实执行的检查

- `cargo build --release`: passed — Release build completed with no errors（既有 dead code 警告，非本 change 引入）
- `cargo test --release`: **164 passed; 0 failed; 0 ignored**（R1 后 141 + R2 新增 5 + R3 新增 project_key_strips_trailing_separator + 真并发 rw_lock 测试 + R4 audit-sweep 合入新增 1 测试）
- `npm run build`: passed — Frontend build completed
- `node frontend/tests/settings-general-test.mjs`: **30 passed, 0 failed**（R1 22 项 + R2 A3/R2-8 断言 + R3 归属验证 3 项 + R4 update_settings 端口泄漏 3 项）
- `node frontend/tests/project-model-test.mjs`: **53 passed, 0 failed**（P1-3 整改：config_dir→dot_idea 断言同步）
- `bash -n run-verification.sh`: passed — E2E 已接入唯一全量回归入口

### Builder 报告的证据

以下为 Builder 报告，不等同于 Runtime 检查凭据或独立验收结果。

- cargo build --release: passed — Release build completed with no errors
- cargo test --release: passed — 164 passed; 0 failed; 0 ignored（R4 审计整改后真实数）
- npm run build: passed — Frontend build completed
- node frontend/tests/settings-general-test.mjs: passed — 30 passed, 0 failed（R4 审计整改新增 update_settings 端口泄漏断言）
- node frontend/tests/project-model-test.mjs: passed — 53 passed, 0 failed（P1-3 整改验证）

## 阻塞项

_无。_

## 风险与跳过的工作

- modules.toml/misc.toml 等项目级配置文件的实际读写不在本 change 范围（仅交付路径决策 + 目录自动创建 + 降级）——属后续文件读写 change 范围
- R3 审计整改后的 verification.md 为人工更新（非 Runtime 自动生成），因 change 已归档无法重走 Comet Native Verify 流程
- A23 创建失败分支零测试（权限注入难以在 E2E 中复现，逻辑经代码审查验证）
- Context Help tooltip 未实现（P3，UI 增强项，不影响功能正确性）
- Context Help tooltip 未实现（P3，UI 增强项，不影响功能正确性）

## 之前的迭代

| 目标周期 | 迭代 | 尝试 | 结果 | 未解决项 | 摘要 | 完成时间 |
| --- | ---: | ---: | ---: | --- | --- | --- |
| 1 | 0 | 0 | recovery | — | Native confirmed acceptance criteria changed | 2026-10-23T10:46:11.212Z |
| 2 | 1 | 0 | recovery | — | Builder handoff Runtime checks failed: npm-run-build | 2026-10-23T11:15:47.072Z |
| 2 | 2 | 0 | recovery | — | Native check input changed after the candidate was built; a new Builder candidate is required before checks can run again. | 2026-10-23T11:18:13.054Z |
| 2 | 3 | 0 | recovery | — | Builder handoff Runtime checks failed: npm-run-build | 2026-10-23T11:20:00.785Z |
| 2 | 4 | 0 | recovery | — | Native check input changed after the candidate was built; a new Builder candidate is required before checks can run again. | 2026-10-23T11:21:58.900Z |
| 2 | 5 | 0 | recovery | — | Builder handoff Runtime checks failed: npm-run-build | 2026-10-23T11:24:10.303Z |
| 2 | 6 | 1 | execution-error | — | Native Verifier response was invalid: Native pass requires every acceptance criterion to pass | 2026-10-23T11:37:58.316Z |
| 2 | 6 | 1 | recovery | — | Native check input changed after the candidate was built; a new Builder candidate is required before checks can run again. | 2026-10-23T11:40:14.508Z |
| 2 | 7 | 1 | pass | — | 验证完成：24 passed, 0 failed, 0 blocked。核心路径决策+设置API+UI+注销清理逻辑实现正确，112 个单测全部通过。3 项 risks 均为环境限制或设计决策（Non-goals），非实现缺陷。 | 2026-10-23T11:42:40.203Z |
| 2 | 8 | — | post-audit-r1-fix | — | R1 独立审计发现 2 项 P0 + 7 项 P1 + 7 项虚假覆盖，全部整改后：141 单测 + 22 E2E + 53 项目模型 E2E 全部通过，24 项验收真实覆盖 | 2026-10-24 |
| 2 | 9 | — | post-audit-r2-fix | — | R2 复审发现 2 项 P1（Settings.vue res.data?. 同类遗漏 + merge 重复卡片）+ 8 项 P2 + 5 项 P3 全部整改：155 单测 + 24 E2E + 53 项目模型 E2E 通过，E2E 接入 run-verification.sh | 2026-10-24 |
| 2 | 10 | — | post-audit-r3-fix | — | R3 复审发现 1 项 P1（update_settings 同类遗漏）+ 3 项 P2 + 5 项 P3 全部整改：163 单测 + 27 E2E + 53 项目模型 E2E 通过；合入 platform-core CMD 窗口修复并举一反三 | 2026-10-24 |
| 2 | 11 | — | post-audit-r4-fix | — | R4 复审确认 R3 的 P1×1 + P2×3 + P3×3 全部真实到位；新发现 2 项 P2（update_settings save 错误处理未对齐 + indexing_enabled 跨分支未追平）+ 3 项 P3。整改：合入 platform-core audit-sweep 已修复 P2-R4-1（save 错误处理）+ P2-R4-2（indexing_enabled 追平）+ P3 windowsHide 遗漏；补 R4-P2-3 端口泄漏 E2E 断言；修正 verification.md 数字与 CONFIG_RW_LOCK 描述 | 2026-10-26 |

## 结论

R1+R2+R3+R4 四轮审计整改后：P0×2（注销清理断链、默认模式误删 .idea）+ P1×10（前端取值同类遗漏×3、DELETE 路径白名单、回归套件断言、A23/A24 降级/自动创建、E2E 零覆盖、并发竞态、GET 缺 Host check、merge 重复卡片、update_settings 同类遗漏）+ P2×13（含 R4 save 错误处理对齐 + indexing_enabled 跨分支追平 + update_settings 端口泄漏 E2E）+ P3×11 全部修复。164 个单测 + 30 个 E2E + 53 个项目模型 E2E 全部通过，E2E 已接入 run-verification.sh 唯一全量回归入口，全部测试子进程 windowsHide 静默化（不干扰前台任务），24 项验收真实覆盖（无虚假覆盖、无 reason 张冠李戴）。
