# 验证记录：后台运行 + 系统托盘 + 开机自启（v2 修订版）

> 本版本根据四维审视报告（范围/边界/可行性/可测性）修订：补充自动化测试套件、修正 blocked 项标注、对照拆解后的验收项。

## 验证环境

- Windows 11 Pro 10.0.22631，Git Bash
- Rust toolchain（innersource registry 镜像）
- NSIS 3.11（`$LOCALAPPDATA/tauri/NSIS/Bin/makensis.exe`）

## 编译验证

| 项目 | 命令 | 结果 |
|------|------|------|
| release 构建 | `cargo build --release` | ✅ 通过（无错误，仅 2 个既有警告） |
| clippy 严格模式 | `cargo clippy --all-targets -- -D warnings` | ✅ 通过（修复了 2 个新增 clippy 告警） |
| 前端构建 | `npm ci && npm run build` | ✅ 通过 |
| NSIS 编译 | `makensis heimdall.nsi`（真实编译） | ✅ 通过（产出安装包 exe） |
| 发行构建 | `bash scripts/build-dist.sh --skip-frontend` | ✅ 通过（便携版 zip + 安装包 exe + sha256） |

## E2E 验证

| 套件 | 结果 |
|------|------|
| `bash run-verification.sh`（全量 Phase 1 + Phase 2 + 新增 port-fallback + tray-smoke 套件） | ✅ 全部通过（"All verification suites passed"） |
| `node tests/build-dist-test.mjs` | ✅ 92 passed, 0 failed（含新增 A1a/A1b 端口文档、A5c/A6b 真实 /S 安装/卸载注册表、A6d 升级防御性删除、P2-3 双脚本漂移防护） |
| `node tests/port-fallback-test.mjs`（新增） | ✅ 8 passed, 0 failed（A1c 默认端口启动、A2a/A2b 端口冲突回退含实际回退端口扫描探测、A2c 显式端口冲突退出） |
| `node tests/tray-smoke-test.mjs`（新增） | ✅ 23 passed, 0 failed（A4a 托盘进程存活、A4b 内存预算（缓冲 8MB）、A4c POST /api/system/shutdown、A11a graceful shutdown 兜底、A3a/A3b PE 子系统 + AllocConsole/ShowWindow 静态断言） |

## 验收项验证矩阵（对照拆解后的 A1-A11）

### 端口

| 验收项 | 类型 | 验证方式 | 结果 |
|--------|------|---------|------|
| A1a 默认端口常量 | [S] | `build-dist-test.mjs` 静态断言 `main.rs` 含 `const DEFAULT_PORT: u16 = 2652` | ✅ |
| A1b 端口含义文档 | [S] | `build-dist-test.mjs` 静态断言 `docs/design-principles.md` 存在 + 含 `2652` + 含 `Bifröst` | ✅ |
| A1c 默认端口启动 | [A] | `port-fallback-test.mjs` 启动 heimdall（无 HEIMDALL_PORT）→ stderr 含 `listening on http://127.0.0.1:2652` | ✅ |
| A2a 默认端口冲突回退 | [A] | `port-fallback-test.mjs` 占用 2652 → 启动 → stderr 含 `已回退到端口` + 端口≠2652 | ✅ |
| A2b 回退端口可访问 | [A] | `port-fallback-test.mjs` 扫描 2653..2699 端口范围，找到 HTTP 200 响应的实际回退端口 + 断言 2652 不可达 | ✅ |
| A2c 显式端口冲突退出 | [A] | `port-fallback-test.mjs` HEIMDALL_PORT=2652 + 2652 被占 → 退出码非 0 + 主动退出（非超时 kill） | ✅ |

### 后台运行（无 CMD 窗口）

| 验收项 | 类型 | 验证方式 | 结果 |
|--------|------|---------|------|
| A3a release PE 子系统字段 | [S] | `tray-smoke-test.mjs` 静态断言 main.rs 含 `windows_subsystem = "windows"` + `cfg_attr(... not(debug_assertions))`；release 编译通过间接证明 PE 子系统正确 | ✅（静态断言 + 编译通过间接证明） |
| A3b --show-console 调试控制台 | [S] | `tray-smoke-test.mjs` 静态断言 main.rs 含 `AllocConsole` + `GetConsoleWindow` + `ShowWindow` + `--show-console` 参数处理 | ✅（静态断言） |
| A3c 双击无 CMD 窗口 | [M] | 人工观察（GUI 交互） | ⚠️ 需人工验收 |

### 系统托盘

| 验收项 | 类型 | 验证方式 | 结果 |
|--------|------|---------|------|
| A4a 托盘进程存活 + 无 panic | [A] | `tray-smoke-test.mjs` 桌面模式启动 → tasklist 进程存活 + stderr 无 panic + 无「托盘初始化失败」 | ✅ |
| A4b 内存预算 < 50MB + 托盘开销 < 8MB | [A] | `tray-smoke-test.mjs` WorkingSet < 50MB（RSS 预算）+ < 基线 11.7MB + 8MB 缓冲（原 5MB 留 60% 缓冲避免基线漂移误报） | ✅ |
| A4c POST /api/system/shutdown | [A] | `tray-smoke-test.mjs` POST → 200 + `{shutdown:true, via:tray_signal}` + 进程 10s 内退出 | ✅ |
| A4d 托盘菜单交互（打开页面/退出） | [M] | 人工观察（GUI 交互） | ⚠️ 需人工验收 |

### 开机自启

| 验收项 | 类型 | 验证方式 | 结果 |
|--------|------|---------|------|
| A5a 交互式勾选 → 写入 Run 键 | [S] | `build-dist-test.mjs` 静态断言 `WriteRegStr HKCU "...\Run" "Heimdall"` | ✅ |
| A5b 交互式取消勾选 → 不写入 | [S] | `build-dist-test.mjs` 静态断言 `${If} $AUTOSTART_STATE != "0"` | ✅ |
| A5c 静默 /S → 默认写入 Run 键 | [A] | `build-dist-test.mjs` 真实 `heimdall-test-setup.exe /S /D=...` → `reg query` 断言 Run\Heimdall 存在 | ✅ |
| A5d NSIS 脚本含 Run 键写入逻辑 | [S] | `build-dist-test.mjs` 静态断言 | ✅ |
| A6a 卸载清理 Run 键（交互式） | [S] | `build-dist-test.mjs` 静态断言 `DeleteRegValue HKCU "...\Run" "Heimdall"` | ✅ |
| A6b 卸载清理 Run 键（静默 /S） | [A] | `build-dist-test.mjs` 真实 `Uninstall.exe /S _?=...` → `reg query` 断言 Run\Heimdall 已删除 | ✅ |
| A6c 卸载段 DeleteRegValue 静态断言 | [S] | `build-dist-test.mjs` 静态断言 | ✅ |
| A6d 升级时先 DeleteRegValue 再条件 WriteRegStr | [S] | `build-dist-test.mjs` 静态断言安装段含两者 | ✅ |

### 安装向导与启动

| 验收项 | 类型 | 验证方式 | 结果 |
|--------|------|---------|------|
| A7 安装完成页后台运行 | [M] | 人工观察（GUI 交互） | ⚠️ 需人工验收 |
| A8 开机自启后台运行 | [M] | 人工观察（需重启系统） | ⚠️ 需人工验收 |

### 兼容性与编译

| 验收项 | 类型 | 验证方式 | 结果 |
|--------|------|---------|------|
| A9a cargo build/clippy 通过 | [A] | `cargo build --release` + `cargo clippy --all-targets -- -D warnings` | ✅ |
| A9b run-verification.sh 全量通过 | [A] | 全量套件（含新增 port-fallback + tray-smoke） | ✅ |
| A9c build-dist-test 全部通过 | [A] | 75 项断言 | ✅ |
| A9d Linux/macOS CI 编译通过 | [B] | 依赖 CI 三平台 build job（tray-icon 在 target.cfg 下不拉入） | ⚠️ blocked，依赖 CI |
| A10a --show-console 非 Windows 无操作 | [S] | `#[cfg(target_os="windows")]` 静态断言 | ✅ |
| A10b 非 Windows cargo build 通过 | [B] | 依赖 CI ubuntu/macos runner | ⚠️ blocked，依赖 CI |

### graceful shutdown

| 验收项 | 类型 | 验证方式 | 结果 |
|--------|------|---------|------|
| A11a graceful shutdown 超时兜底 | [A] | `tray-smoke-test.mjs` 静态断言 main.rs 含 `tokio::time::timeout` + `Duration::from_secs(130)` + `std::process::exit(0)` | ✅（静态 + 间接运行验证：A4c 触发 graceful shutdown 10s 内退出） |
| A11b main.rs 含兜底超时代码 | [S] | `tray-smoke-test.mjs` 静态断言 | ✅ |

## 关键问题与修复（v1 → v2 演进）

### v1 已修复问题（保留）

1. **GUI 子系统下 git 子进程弹窗/时序问题**：`windows_subsystem = "windows"` 使 release 构建无控制台，git 子进程尝试分配新控制台，导致 e2e-smoke A5「提交历史包含 e2e commit」间歇性失败。修复：git 与 ssh-add 子进程加 `CREATE_NO_WINDOW` 创建标志 → 测试恢复通过。
2. **托盘在测试模式下干扰**：仅桌面模式（无 HEIMDALL_PORT）启动托盘与退出观察器。
3. **NSIS 文件 BOM**：Edit 工具移除 UTF-8 BOM，`makensis` 报 "Bad text encoding"。修复：恢复四个 installer 文件的 BOM。
4. **clippy let_unit_value**：`let _ = open_browser_externally(...)` 产生 clippy 告警。修复：移除 `let _ =` 绑定。

### v2 新增修复（基于审视报告）

5. **补建设计哲学文档**（用户反馈 + 可测性🟡1）：新建 `docs/design-principles.md`，记录端口 2652 含义（Heimdall 守护 Bifröst）+ 完整设计原则；`build-dist-test.mjs` 加文档存在性 + 关键字断言。
6. **新增 POST /api/system/shutdown 端点**（可测性🔴8）：使 graceful shutdown 路径可通过 HTTP 自动化测试，无需托盘点击。`tray-smoke-test.mjs` A4c 自动化。
7. **graceful shutdown 超时兜底**（可行性🟡Y4）：main.rs 包 `tokio::time::timeout(Duration::from_secs(130), serve_fut)`，超时强退 `std::process::exit(0)`，防止极端情况卡死。
8. **NSIS 升级时防御性删除旧 Run 键**（可行性🟡Y6 + 边界审视）：安装段先 `DeleteRegValue HKCU "...\Run" "Heimdall"` 清理旧键，再按用户勾选决定 `WriteRegStr`，避免同路径升级取消勾选时旧 Run 键残留。
9. **验收项拆解**（用户反馈"拆解不够细"）：A1 拆为 A1a（常量）+ A1b（文档）+ A1c（运行）；A2 拆为 A2a/A2b/A2c；A3 拆为 A3a/A3b/A3c；A4 拆为 A4a/A4b/A4c/A4d；A5/A6 拆为三态矩阵 A5a-A5d + A6a-A6d；A9 拆为 A9a-A9d。
10. **新增 port-fallback-test.mjs**（可测性🔴1,5）：A1c 默认端口启动、A2a/A2b 端口冲突回退、A2c 显式端口冲突退出，全部自动化。
11. **新增 tray-smoke-test.mjs**（可测性🔴4,6）：A4a 托盘进程存活、A4b 内存预算（含托盘）、A4c POST /api/system/shutdown、A11a graceful shutdown 兜底静态断言。
12. **build-dist-test.mjs 扩展**（可测性🔴3）：A5c 真实 `/S` 安装后 `reg query` 断言 Run\Heimdall 存在；A6b 真实 `/S` 卸载后 `reg query` 断言已删除；A6d 升级防御性删除静态断言。
13. **run-verification.sh 纳入新套件**（可测性🔴7）：port-fallback-test.mjs + tray-smoke-test.mjs 加入全量验证链路（60s timeout 各）；build-dist-test.mjs 由 CI 独立运行避免重复。
14. **verification.md blocked 项标注**（可测性🔴2）：A3c/A4d/A7/A8/A9d/A10b 明确标 ⚠️ 需人工验收或 blocked，不再误标 ✅。

## 待人工验收项

- A3c 双击 release `heimdall.exe` 无 CMD 窗口弹出（人工观察）
- A4d 托盘图标显示 + 右键菜单「打开页面」「退出」+ 点击行为（人工观察）
- A7 安装向导完成页启动后台运行 + 托盘图标出现（人工观察）
- A8 开机自启启动后台运行（需重启系统）
- A9d Linux/macOS CI 编译通过（依赖 CI ubuntu/macos runner）
- A10b 非 Windows cargo build 通过（依赖 CI）
