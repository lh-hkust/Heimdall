# Outcome

为 Heimdall 补齐「后台运行 + 系统托盘 + 开机自启」三件套：将 Heimdall 从「CMD 窗口前台运行、一不小心关闭即终止服务」的形态升级为「后台运行（无 CMD 窗口）+ 系统托盘图标（打开页面/退出两项，不含重启）+ 开机自动启动（安装向导可选）」。同时重新设计默认端口号（结合 Heimdall 名称/定位赋予含义），实现端口冲突检测与回退。

# Scope

## Source coverage

### 来源文档

- **项目现状**：Heimdall 仓库（`backend/src/main.rs` 端口绑定逻辑、`installer/heimdall.nsi` 安装向导、`scripts/build-dist.sh` 构建脚本、`run-verification.sh` 测试端口 2652）— complete
- **NSIS 安装向导规格**：`docs/comet/archive/2026-10-16-build-install-wizard/` — complete

### 来源单元覆盖状态

| 来源单元 | 覆盖状态 | 映射 |
|---------|---------|------|
| `backend/src/main.rs:33-95`：`#[tokio::main]` 绑定 localhost，`HEIMDALL_PORT` 环境变量覆盖，默认端口 0（随机），端口占用直接 `exit(1)` | complete | → Spec: 默认端口重设计 + 冲突检测 |
| `backend/src/main.rs:82-89`：`println!` 打印监听地址 + `open_browser()` 自动打开浏览器（`HEIMDALL_PORT` 未设置时） | complete | → Spec: 后台运行（窗口隐藏） |
| `installer/heimdall.nsi:73`：`Page custom ConfirmShortcuts CreateShortcuts` 安装选项页（快捷方式选择） | complete | → Spec: 开机自启选项（安装向导最后一步） |
| `installer/heimdall.nsi:80-81`：`MUI_FINISHPAGE_RUN` 完成页运行 Heimdall | complete | → Spec: 安装完成后启动（后台模式） |
| `frontend/tests/helpers.mjs:32`：`TEST_PORT = Number(process.env.HEIMDALL_PORT || 2652)` 测试端口固定 2652 | complete | → Spec: 测试端口保持 2652 |
| `run-verification.sh:39`：`HEIMDALL_PORT=2652` 启动后端 | complete | → Spec: 测试端口保持 2652 |

### 分析说明

当前 Heimdall 以普通控制台程序运行（Windows 下双击 `heimdall.exe` 弹出 CMD 窗口），关闭 CMD 窗口即终止服务。本 change 将其升级为后台运行（无窗口 / 隐藏窗口）+ 系统托盘 + 开机自启。核心技术挑战：

1. **Windows 窗口隐藏**：Rust 程序默认编译为控制台子系统（console subsystem），双击运行必然弹出 CMD 窗口。需通过 `#![windows_subsystem = "windows"]` 切换为窗口子系统（无控制台窗口），但需保留调试模式（`--show-console`）以输出日志。
2. **系统托盘**：Heimdall 是单线程 Tokio + 极低内存设计，托盘图标需轻量实现。采用 `tray-icon` crate（跨平台、无 GTK/Qt 依赖），托盘菜单含「打开页面」「退出」两项。
3. **单例 + 重启语义**：托盘「重启」需终止当前进程并启动新实例；需确保旧进程释放端口后再启动新实例（端口冲突检测 + 递增探测回退 2653..2699）。
4. **开机自启**：Windows 注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 写入 Heimdall 启动项；安装向导最后一步（快捷方式选项页）增加「开机自动启动」复选框（默认勾选），卸载时清理。

# Non-goals

- **不实现 Linux/macOS 托盘**：本次仅 Windows（已确认 D1）；Linux/macOS 保持直接运行二进制（终端可见），托盘留待后续
- **不改动 Heimdall Git 管理功能**：API、前端行为、Git 操作逻辑均不变
- **不实现严格单例检测**（已修订，见 D6）：默认端口冲突时递增探测回退（2653..2699）+ named mutex 单例互斥——第二实例检测到 mutex 已存在时，探测既有实例端口范围（2652..2699）并通过浏览器打开其页面后静默退出，避免「多托盘图标 + 端口漂移 + 多浏览器标签页」堆积。对标 VS Code/微信/Telegram/Dropbox 单实例行为。
- **不实现托盘内重启**：用户原始需求第 3 条提到「托盘支持重启」，但重启涉及「终止旧进程 → 启动新实例」的端口释放时序竞态，与单实例极低内存设计冲突；用户「重启」需求通过「退出 → 用户重新双击/Win+R 启动」达成（详见 D10）
- **不实现系统通知/气泡**：托盘仅静态图标 + 右键菜单，不弹通知（极低内存优先）
- **不实现托盘图标动态变化**：图标静态（不做「有变更时变色」等动态行为，避免轮询开销）
- **不实现远程管理接口**：托盘菜单操作仅限本地（打开页面、退出；不含重启，见 D10）
- **不改变测试端口 2652**：`HEIMDALL_PORT=2652` 测试约定保持不变（向后兼容）
- **不实现管理员权限安装/运行**：开机自启走 HKCU（user 级），不需 UAC
- **不支持静默安装禁用开机自启**：`/S` 静默安装无命令行参数控制 Run 键写入（默认启用），需禁用请安装后手动删除 Run 键或交互式安装取消勾选
- **退出→立即重启端口漂移已知限制**：退出后请等待托盘图标消失再启动新实例，否则新实例可能触发端口递增探测（graceful shutdown 最多 130s，期间双击启动会因 2652 仍被占用而递增到 2653 等）。这是 graceful shutdown 期与端口递增策略的固有交互，记录为已知限制（详见 design-principles.md「后台运行与系统托盘」）

# Acceptance examples

> 验收项分级：[A]=自动化测试 / [S]=静态断言+真实编译 / [M]=人工验收（GUI 交互）/ [B]=blocked

## 端口

- **A1a** [S] 默认端口号常量 `DEFAULT_PORT: u16 = 2652` 存在于 `backend/src/main.rs`，`build-dist-test.mjs` 静态断言
- **A1b** [S] 端口号 2652 的含义写入 `docs/design-principles.md`（含 `Bifröst` 与 `2652` 关键字）；`build-dist-test.mjs` 静态断言文档存在性
- **A1c** [A] 不设置 `HEIMDALL_PORT` 启动 heimdall → 进程监听 `127.0.0.1:2652`；`port-fallback-test.mjs` 断言 stderr 含 `listening on http://127.0.0.1:2652` 且 `http://localhost:2652/api/fs/drives` 返回 200
- **A2a** [A] 默认端口 2652 被 IPv4+IPv6 双栈占用 → 启动 heimdall（无 `HEIMDALL_PORT`） → stderr 含 `Heimdall: 默认端口 2652 被占用，已回退到端口 <N>` 且 `N ∈ [2653, 2699]`（递增探测，blockers 只占 2652 时回退端口应为 2653）；`port-fallback-test.mjs` 自动化
- **A2b** [A] 回退后端口仍可访问：`http://localhost:<N>/api/fs/drives` 返回 200；`port-fallback-test.mjs` 断言
- **A2c** [A] 显式端口冲突退出：`HEIMDALL_PORT=2652` 且 2652 被占用 → 启动 → 退出码 = 1 + stderr 含错误；`port-fallback-test.mjs` 自动化

## 后台运行（无 CMD 窗口）

- **A3a** [S] release 二进制 PE 子系统字段 = `WINDOWS_GUI` (2)；可用 `dumpbin /headers` 或 PE 头解析断言
- **A3b** [A] `--show-console` 参数下 `AllocConsole` 创建控制台：`--show-console` 启动后进程未崩溃（exit code 为超时 kill）；`tray-smoke-test.mjs` 自动化
- **A3c** [M] 双击 release `heimdall.exe` 无 CMD 窗口弹出（人工观察）

## 系统托盘

- **A4a** [A] 桌面模式（无 `HEIMDALL_PORT`）启动 heimdall → 3 秒后 `tasklist` 确认进程存活 + stderr 无 panic + 无「托盘初始化失败」；`tray-smoke-test.mjs` 自动化
- **A4b** [A] 桌面模式启动 → WorkingSet < 50MB（断言 `tasklist /FI PID eq <pid>` 输出内存）；`tray-smoke-test.mjs` 自动化（覆盖 brief C3「托盘额外开销 < 5MB」间接验证）
- **A4c** [A] `POST /api/system/shutdown` → 进程在 130s 内退出（graceful shutdown 路径，无需托盘点击）；`tray-smoke-test.mjs` 自动化
- **A4d** [M] 托盘图标显示 + 右键菜单含「打开页面」「退出」+ 点击「打开页面」打开浏览器 + 点击「退出」移除图标（人工观察）

## 开机自启

### 三态矩阵（A5/A6/A9 拆解合并）

| 安装方式 | 选项页 | 行为 | 验收 |
|---------|--------|------|------|
| 交互式 | 勾选开机自启 | 安装段写入 `Run\Heimdall` = `"<安装路径>\heimdall.exe"` | A5a |
| 交互式 | 取消勾选 | 安装段不写 Run 键（且先 DeleteRegValue 清理旧键） | A5b |
| 静默 `/S` | 不显示选项页 | `$AUTOSTART_STATE` 空 → `!= "0"` → 写入 Run 键 | A5c |
| 卸载（交互式） | - | `Run\Heimdall` 被删除 | A6a |
| 卸载（静默 `/S`） | - | `Run\Heimdall` 被删除 | A6b |

- **A5a/A5b/A5c** [A] 真实 `heimdall-test-setup.exe /S /D=<临时目录>` 或交互式 `/S` 后 `reg query HKCU\...\Run /v Heimdall` 断言；`build-dist-test.mjs` 扩展自动化
- **A5d** [S] NSIS 脚本含 `WriteRegStr HKCU "...\Run" "Heimdall"` 与 `${If} $AUTOSTART_STATE != "0"`；`build-dist-test.mjs` 静态断言
- **A6a/A6b** [A] 真实 `Uninstall.exe /S` 后 `reg query` 断言 Run\Heimdall 已删除（退出码非 0）；`build-dist-test.mjs` 扩展自动化
- **A6c** [S] NSIS 脚本含 `DeleteRegValue HKCU "...\Run" "Heimdall"`；`build-dist-test.mjs` 静态断言
- **A6d** [S] 安装段先 `DeleteRegValue` 再条件 `WriteRegStr`（防御性删除旧键）；`build-dist-test.mjs` 静态断言

## 安装向导与启动

- **A7** [M] 安装完成页「运行 Heimdall」勾选后启动为后台运行（无 CMD 窗口），托盘图标出现（人工观察）
- **A8** [M] 开机自启启动的 Heimdall 为后台运行（无 CMD 窗口），与手动双击启动行为一致（人工观察）

## 兼容性与编译

- **A9a** [A] `cargo build --release` 编译通过；`cargo clippy --all-targets -- -D warnings` 通过；CI 矩阵 windows-latest 通过
- **A9b** [A] `bash run-verification.sh` 全量 E2E 通过（含新增 port-fallback / tray-smoke 套件）
- **A9c** [A] `node frontend/tests/build-dist-test.mjs` 全部断言通过
- **A9d** [B] Linux/macOS CI 编译通过（tray-icon 在 target.cfg 下不拉入，但当前 CI 矩阵未直接断言「tray-icon 未被拉入」）—— 标 blocked，依赖 CI 三平台 build job 通过间接覆盖
- **A10a** [S] `--show-console` 参数在非 Windows 平台为无操作（`#[cfg(target_os = "windows")]` 隔离）；静态断言
- **A10b** [B] 非 Windows 平台 `cargo build --release` 通过——标 blocked，依赖 CI ubuntu/macos runner 通过

## graceful shutdown

- **A11a** [A] graceful shutdown 超时兜底：触发 shutdown 后 130s 内进程退出（防止极端情况卡死）；`tray-smoke-test.mjs` 自动化
- **A11b** [S] main.rs 含 `tokio::time::timeout(Duration::from_secs(130), serve_fut)`；静态断言

# Constraints and invariants

- 保持 Heimdall 现有「单文件可执行 + rust-embed 内嵌前端」架构；不引入 DLL 动态链接库
- 保持「极低内存」约束：托盘图标额外内存开销 < 5MB（RSS 预算仍 < 50MB）
- 保持单线程 Tokio 运行时（`flavor = "current_thread"`）；托盘事件循环与 Tokio 运行时共存（托盘在独立线程，通过 channel 通信）
- 遵循 AGENTS.md：中文单语项目（文档、提交信息用中文）；构建命令不引入内部镜像 URL；npm registry 必须公共
- 测试端口 2652 保持不变（`HEIMDALL_PORT=2652` 测试约定向后兼容）
- **`HEIMDALL_PORT` 与测试模式语义分离**：`HEIMDALL_PORT` 仅控制监听端口，不影响托盘/浏览器行为；测试模式由独立标记 `HEIMDALL_TEST=1` 控制（跳过托盘 + 跳过自动打开浏览器）。避免「用户照文档设置 `HEIMDALL_PORT=8080` 后双击启动 → 无托盘无浏览器无法交互」的文档推荐用法冲突
- **开机自启不弹浏览器**：Run 键启动加 `--no-browser` 参数抑制自动打开浏览器，对标 Dropbox/OneDrive/Telegram 自启不弹主界面的惯例；安装完成页「运行 Heimdall」仍直接启动（无参数，用户刚装完期望看到界面）
- 本 change 使用 feature 分支 `feature/background-tray-autostart` + worktree（`.worktrees/`），所有合并用 Squash，提交前 fetch 并合并 main 最新内容
- 端口绑定仅 `127.0.0.1` IPv4 loopback（不对外暴露，不被 hosts 篡改）；浏览器 URL 仍用 `localhost` 绕过公司代理对 127.0.0.1 的拦截
- 不改动前端代码（托盘/端口/窗口隐藏均为后端 + 安装器层变更；前置假设：托盘打开页面与启动时自动打开为同一首页 URL，不区分进入来源；如未来需按入口差异化首页，需前端配合）

# Decisions

- **D1 目标平台**：仅 Windows 后台运行 + 托盘 + 开机自启。Linux/macOS 保持现状（终端运行），`#![windows_subsystem = "windows"]` 和托盘代码用 `#[cfg(target_os = "windows")]` 条件编译隔离。
- **D2 默认端口**：**2652**。含义：「Heimdall 守护 Bifröst」——`26` 对应字母 B（Bifröst，2×13），`52` 寓意「我守护」（5=我、2=守护的「守」谐音）。同时与现有测试端口 2652 一致，保持单一端口源（SSOT），避免测试端口与默认端口分裂。
- **D3 端口冲突检测与回退**：
  - **检测方式**：由 `tokio::net::TcpListener::bind(("127.0.0.1", port))` 系统调用返回 `AddrInUse` 被动检测，不做 `netstat` 预探测（避免子进程开销，与极低内存约束一致）；不识别占用者 PID。
  - 默认端口 2652 被占用 → **递增探测 2653→2654→…→2699（上限 48 个端口）**，找到第一个空闲端口绑定；48 个端口全部被占用才回退 OS 随机端口（`bind(("127.0.0.1", 0))`，极端兜底），打印回退日志
  - `HEIMDALL_PORT` 显式指定端口被占用 → 直接退出（保留旧行为，测试/CI 需确定性）
  - **`HEIMDALL_PORT=abc` 等无效值处理（P3-1）**：区分「未设置」与「设置但无效」——无效值（非 0-65535 整数）`eprintln!` 提示后 `exit(1)`，避免静默当作未设置掩盖配置错误
  - **`HEIMDALL_PORT` 仅控制端口不影响托盘/浏览器**：测试模式由独立标记 `HEIMDALL_TEST=1` 控制（跳过托盘 + 跳过自动打开浏览器）。理由：文档（README/README.txt/design-principles.md）向最终用户推荐「用 `HEIMDALL_PORT` 指定固定端口」，若把该变量当测试模式标记，用户照文档设置后双击启动 → 无托盘无浏览器无法交互。
  - **递增探测而非随机回退的理由**：端口冲突场景正是「书签最可能失效」的场景——递增到 2653 仍保留「连续小范围端口」的可预测性，浏览器书签/防火墙/代理绕过列表只需覆盖 `localhost:2652..2699` 小范围；48 个端口上限避免无限探测。与 `design-principles.md`「为什么不用随机端口」一致。
- **D4 窗口隐藏**：`#![windows_subsystem = "windows"]`（release 模式），debug 模式保留控制台（`#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`）。`--show-console` 参数通过 `AllocConsole` 临时创建控制台窗口。
  - **CMD 窗口语义澄清**：用户表述「CMD窗口支持关闭」存在 (a) 不弹窗 / (b) 可关闭窗口但进程存活两种语义。本 change 选 (a)（GUI 子系统无窗口）作为更彻底的解决方案，(b) 语义（detach 模式仍短暂闪窗且与托盘交互模型不协调）作为非目标排除。
- **D5 托盘实现**：`tray-icon` crate（跨平台、轻量、无 GTK/Qt 依赖）。托盘菜单：「打开页面 :<port>」「退出」两项（不含「重启」，见 D10）。托盘在独立 `std::thread` 运行 Win32 消息泵；退出信号通过 `static AtomicBool`（tray 线程 set / 主运行时 poll，200ms 间隔）传递，触发 Tokio graceful shutdown；`std::sync::mpsc` channel 为预留的 `TrayAction` 通道（当前未承载退出信号，预留用于未来 main → tray 动作）。
  - **桌面模式自动打开浏览器 + `--no-browser` 抑制**：桌面模式（无 `HEIMDALL_TEST=1`）启动后自动打开浏览器到 `http://localhost:<port>`；`--no-browser` 命令行参数抑制此行为，用于开机自启 Run 键场景（对标 Dropbox/OneDrive/Telegram 自启不弹主界面）。安装完成页「运行 Heimdall」仍直接启动（无 `--no-browser`，用户刚装完期望看到界面）。
- **D6 单例检测**：**实现 named mutex 单例互斥**——通过 `CreateMutexW` + `GetLastError == ERROR_ALREADY_EXISTS` 检测已有实例。若有，第二实例探测既有实例端口范围（2652..=2699）并通过浏览器打开其页面后静默退出；测试模式（`HEIMDALL_TEST=1`）跳过互斥检测，避免单元/集成测试桌面模式 spawn 失败。理由：用户场景「开机自启 + 双击桌面图标」会产生多实例堆积（多托盘图标 + 端口漂移 + 多浏览器标签页），主流对标（VS Code/微信/Telegram/QQ/Dropbox）全部单实例互斥；named mutex 仅 20-30 行实现，符合极简设计。
- **D7 开机自启**：注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Heimdall` = `"<安装路径>\heimdall.exe"`。安装向导快捷方式选项页（`shortcuts.ini`）增加复选框。
  - **安装向导「最后一步」语义说明**：用户表述「安装向导最后一步」对应 NSIS FINISH 完成页，但 MUI_FINISHPAGE 仅支持「立即运行」单一复选框语义，不适合放「开机自启」选项；按 NSIS 社区惯例（tauri/VSCode）将开机自启放在快捷方式选项页，与桌面/开始菜单快捷方式复选框同页。
- **D8 卸载清理**：卸载时无条件删除 `Run\Heimdall` 键（即使未勾选自启也清理，避免残留）。
- **D9 托盘图标资源**：复用 `assets/heimdall.ico`；托盘 crate 在 Windows 下支持 `.ico` 格式；磁盘加载失败时 fallback 到 16×16 黄色 RGBA 像素块（用户可见，避免 1×1 透明像素导致用户看不见托盘）。
- **D10 托盘菜单不含重启**：用户原始需求第 3 条提到「托盘支持重启」，本 change 决定**不实现托盘内重启**——理由：重启涉及「终止旧进程 → 启动新实例」的端口释放时序竞态，与单实例极低内存设计冲突；用户「重启」需求通过「退出 → 系统托盘消失 → 用户重新双击/Win+R 启动」达成。「打开页面」覆盖用户从托盘打开浏览器的需求。

## 自主决定的实现选择（不影响用户可见结果）

- **托盘 crate 选择**：`tray-icon`（tauri 团队维护，API 稳定，无重依赖）优于 `tray` 和 `ksnip` 系方案。
- **窗口子系统工程化**：`#[cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]`——debug 构建保留控制台（便于 `cargo run` 看日志），release 构建隐藏。
- **`--show-console` 实现**：Windows 下用 `windows-sys` crate 调 `AllocConsole` + `GetConsoleWindow` + `ShowWindow`；非 Windows 平台无操作。
- **端口回退日志**：`eprintln!` 输出到 stderr（即使无控制台窗口，重定向时仍可见）；同时通过托盘 tooltip 显示实际端口。递增探测回退时日志格式 `已回退到端口 <N>`（N 为 2653..2699 范围，与 design-principles.md 端口冲突策略一致）；48 个端口窗口全占用才回退 OS 随机端口并打印 `端口 <start>-<end> 均被占用，回退到 OS 随机端口` 警告。
- **托盘初始化失败处理**：托盘初始化失败时调用 `signal_quit()` 触发主运行时优雅退出（避免进程进入「无托盘 + 无控制台 + 无法退出」死锁），不再 `drain_channel` 永久阻塞。
- **端口绑定地址族**：bind 到 `127.0.0.1`（IPv4 loopback）而非 `localhost`，避免 hosts 篡改与双栈不一致；浏览器仍用 `localhost` URL（绕过公司代理对 127.0.0.1 的拦截）。

# Open questions

（已全部解决，见上方 Decisions）

## 最终确认摘要

- **目标**：为 Heimdall 补齐「后台运行（无 CMD 窗口）+ 系统托盘（打开页面/退出）+ 开机自启（安装向导可选）+ 默认端口 2652 含义化与冲突回退」，将「CMD 前台运行一关即终止」升级为「后台常驻 + 托盘管理 + 开机自启」。
- **范围**：① 默认端口 2652（含义化 + 冲突回退）② Windows 子系统切换（无 CMD 窗口 + `--show-console` 调试）③ 系统托盘图标（打开页面/退出）④ 开机自启注册表 + 安装向导选项 + 卸载清理 ⑤ spec delta + 文档更新。
- **关键决定**：D1 仅 Windows；D2 默认端口 2652；D3 默认端口冲突递增探测（2653..2699）回退、显式端口冲突退出；D4 release 隐藏窗口 debug 保留控制台；D5 tray-icon crate；D6 named mutex 单例互斥（第二实例打开既有页面后静默退出）；D7 HKCU Run 键自启；D8 卸载无条件清理；D9 复用 heimdall.ico。
- **验收项**：A1-A12（共 12 项）。
- **非目标**：Linux/macOS 托盘、系统通知、动态图标、远程管理、改测试端口、管理员权限、改动 Git 功能。
