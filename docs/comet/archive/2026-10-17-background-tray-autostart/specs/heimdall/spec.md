# Heimdall 规格增量：后台运行 + 系统托盘 + 开机自启

## Requirement: background-tray-autostart

### 概述

将 Heimdall 从「CMD 窗口前台运行、关闭即终止服务」升级为「后台运行（无 CMD 窗口）+ 系统托盘图标（打开页面/退出）+ 开机自动启动」。同时重新设计默认端口号 2652（赋予含义），实现端口冲突检测与自动回退。

### 架构变更

| 层 | 变更 | 说明 |
|----|------|------|
| 后端入口 | `#![cfg_attr(all(target_os="windows", not(debug_assertions)), windows_subsystem="windows")]` | release 构建切换为 Windows GUI 子系统（无 CMD 窗口），debug 构建保留控制台 |
| 默认端口 | `const DEFAULT_PORT: u16 = 2652` | 含义化默认端口（Heimdall 守护 Bifröst）；无 `HEIMDALL_PORT` 环境变量时使用，冲突时回退随机端口 |
| 端口冲突检测 | `bind_port(port, allow_fallback)` | 默认端口冲突→回退随机端口；`HEIMDALL_PORT` 显式端口冲突→退出（测试确定性） |
| 系统托盘 | `tray-icon` crate + 独立线程 + Win32 消息泵 | 托盘图标 + 右键菜单（打开页面/退出）；独立 `std::thread` 运行 Win32 消息循环，通过 `AtomicBool` 传递退出信号 |
| 开机自启 | NSIS 安装向导选项页 + 注册表 `HKCU\...\Run\Heimdall` | 安装时写入 Run 键（默认勾选）；卸载时无条件删除 Run 键；升级时先 DeleteRegValue 再条件 WriteRegStr |
| Shutdown API | `POST /api/system/shutdown` | 触发 `tray::signal_quit()`，使退出路径可通过 HTTP 自动化测试，无需托盘点击 |
| Graceful Shutdown 兜底 | `tokio::time::timeout(130s, serve_fut)` | 防止极端情况（如 git 命令 hang）下 graceful shutdown 永远等不到完成 |

### 默认端口设计

**端口号：2652**

含义：「Heimdall 守护 Bifröst（彩虹桥）」
- `26` = 字母 B（Bifröst 缩写）的字母序映射（2×13=26）
- `52` = 寓意「我守护」（5=我，2=「守」谐音）
- 与测试端口 2652 一致（`HEIMDALL_PORT=2652`），保持单一端口源（SSOT）

完整含义与设计依据写入 `docs/design-principles.md`（项目设计哲学文档）。

### 端口冲突检测策略

| 场景 | 端口来源 | 冲突行为 |
|------|---------|---------|
| 默认启动（无双击/无环境变量） | DEFAULT_PORT (2652) | **递增探测 2653→…→2699**（48 个端口窗口），全占用才回退 OS 随机端口，打印回退日志 |
| 测试/CI（`HEIMDALL_PORT=2652`） | 环境变量 | 直接退出（保留旧行为，测试需确定性） |
| 自定义端口（`HEIMDALL_PORT=8080`） | 环境变量 | 直接退出 |
| 无效值（`HEIMDALL_PORT=abc`） | 环境变量（无法解析） | `eprintln!` 提示后 `exit(1)`（区分「未设置」与「设置但无效」，避免掩盖配置错误） |

### Windows 子系统切换

```rust
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]
```

- release 构建：GUI 子系统（无 CMD 窗口），双击 `heimdall.exe` 无窗口弹出
- debug 构建：console 子系统（`cargo run` 可见日志）
- `--show-console` 参数：release 模式下用 `AllocConsole` + `ShowWindow` 临时创建控制台
- git/ssh-add 子进程加 `CREATE_NO_WINDOW` 创建标志，防止 GUI 子系统下子控制台弹窗

### 系统托盘规格

**托盘图标**：使用 `assets/heimdall.ico`（优先磁盘加载，回退 1×1 像素）

**托盘菜单**（贴近 Tauri/Telegram 惯例：顶部即可点击的「打开页面」，端口并入其文本，避免 Windows 灰色禁用项让用户误以为功能不可用）：
| 菜单项 | 行为 |
|--------|------|
| `打开页面 :<port>` | 打开浏览器到 `http://localhost:<port>`（端口并入可点击项文本，置顶） |
| `---` | 分隔符 |
| `退出` | 设置 `AtomicBool` 退出信号 → 主运行时 graceful shutdown（130s 兜底超时）→ 托盘线程退出并移除图标 |

**Tooltip**：`Heimdall — 运行中（端口 <port>）`（表达运行状态信息，与菜单端口文本不冗余——tooltip 是悬停提示，菜单文本是可点击项标签）

**线程模型**：托盘在独立 `std::thread`（名称 `heimdall-tray`）运行 Win32 消息泵（`PeekMessageW` + `GetMessageW` + `TranslateMessage` + `DispatchMessageW`），同时轮询 `MenuEvent::receiver()` 和主运行时 `mpsc` channel。

**退出路径双重入口**：
1. 托盘菜单「退出」→ `AtomicBool` 置位 → tokio shutdown watcher → `oneshot` → axum graceful shutdown
2. `POST /api/system/shutdown` → `tray::signal_quit()` → 同上路径

两条路径走同一退出逻辑，使 graceful shutdown 可通过 HTTP 自动化测试（无需点击托盘）。

### 开机自启规格

**注册表项**：`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Heimdall` = `"<安装路径>\heimdall.exe"`

**安装向导**：快捷方式选项页（`shortcuts.ini`）增加 Field 4「开机自动启动 Heimdall」复选框（默认勾选 State=1）

**安装行为**（三态）：
| 安装方式 | 选项页 | 行为 |
|---------|--------|------|
| 交互式 | 勾选 | 写入 Run 键 |
| 交互式 | 取消勾选 | 不写 Run 键，且先 DeleteRegValue 清理旧键 |
| 静默 `/S` | 不显示 | `$AUTOSTART_STATE` 空 → `!= "0"` 为真 → 写入 Run 键 |

**卸载行为**：无条件删除 `Run\Heimdall` 键（`DeleteRegValue`），无论安装时是否勾选

**升级安装**：安装段先 `DeleteRegValue` 清理旧 Run 键，再按用户勾选决定 `WriteRegStr`（避免同路径升级取消勾选时旧 Run 键残留）

### 功能规格

## Scenario: 默认端口启动（A1c）

Given 用户双击 `heimdall.exe`（无 `HEIMDALL_PORT` 环境变量）且端口 2652 空闲
When Heimdall 启动
Then 后端绑定 `localhost:2652` 且浏览器自动打开 `http://localhost:2652` 且日志输出 `Heimdall listening on http://127.0.0.1:2652`

## Scenario: 默认端口冲突回退（A2a/A2b）

Given 端口 2652 在 IPv4 与 IPv6 双栈均被占用
When 用户双击 `heimdall.exe`（无 `HEIMDALL_PORT` 环境变量）
Then 后端**递增探测 2653→2654→…→2699** 找到第一个空闲端口绑定（如 2653，因 2652 被占）且日志输出 `Heimdall: 默认端口 2652 被占用，已回退到端口 <N>`（N ∈ [2653, 2699]，N ≠ 2652）且浏览器打开 `http://localhost:<N>` 且 `http://localhost:<N>/api/fs/drives` 返回 200

## Scenario: 显式端口冲突退出（A2c）

Given 用户设置 `HEIMDALL_PORT=2652` 且端口 2652 被占用
When Heimdall 启动
Then 后端输出错误信息并退出（退出码 = 1），不回退到随机端口

## Scenario: HEIMDALL_PORT 无效值退出（A2d，P3-1）

Given 用户设置 `HEIMDALL_PORT=abc`（无法解析为 0-65535 整数）
When Heimdall 启动
Then 后端输出错误信息 `Heimdall: HEIMDALL_PORT 值 'abc' 无效（需为 0-65535 整数），退出` 并退出（退出码 = 1）
And 不当作「未设置」走默认端口回退路径（区分「未设置」与「设置但无效」，避免掩盖配置错误）

## Scenario: 后台运行无 CMD 窗口（A3c）

Given `heimdall.exe` 以 release 模式编译（`windows_subsystem = "windows"`）
When 用户双击 `heimdall.exe`
Then 无 CMD 窗口弹出且后端进程在后台运行且系统托盘出现 Heimdall 图标

## Scenario: 调试模式显示控制台（A3b）

Given 用户以 `heimdall.exe --show-console` 参数启动（release 模式）
When Heimdall 启动
Then 临时创建控制台窗口且日志输出（端口信息/错误信息）可见于控制台

## Scenario: 系统托盘打开页面（A4d）

Given Heimdall 已在后台运行且系统托盘有 Heimdall 图标
When 用户右键托盘图标并点击「打开页面」
Then 浏览器打开 `http://localhost:<实际端口>`

## Scenario: 系统托盘退出（A4d）

Given Heimdall 已在后台运行且系统托盘有 Heimdall 图标
When 用户右键托盘图标并点击「退出」
Then 后端进程在 130s 内优雅关闭且托盘图标从通知区域消失且端口释放

## Scenario: 通过 API 触发退出（A4c）

Given Heimdall 已在后台运行
When 客户端 `POST /api/system/shutdown`
Then 响应 `{ "shutdown": true, "via": "tray_signal" }` 且后端进程在 130s 内退出（与托盘点击走同一路径）

## Scenario: 开机自启写入（A5a）

Given 用户运行安装向导且到达快捷方式选项页
When 用户保持「开机自动启动 Heimdall」复选框勾选并完成安装
Then 注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Heimdall` 值为 `"<安装路径>\heimdall.exe"`

## Scenario: 开机自启不勾选（A5b）

Given 用户运行安装向导且到达快捷方式选项页
When 用户取消勾选「开机自动启动 Heimdall」并完成安装
Then 注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 下无 `Heimdall` 值（即使旧版本写过该键，升级时也会被先 DeleteRegValue 清理）

## Scenario: 静默安装默认开机自启（A5c）

Given 用户执行 `heimdall-setup.exe /S /D=<路径>`
When 安装完成
Then 注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Heimdall` 值存在（静默安装默认勾选）

## Scenario: 卸载清理开机自启（A6a/A6b）

Given Heimdall 已安装且注册表 `Run\Heimdall` 存在
When 用户执行卸载（交互式或静默 `/S`）
Then 注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Heimdall` 值被删除

## Scenario: 升级安装时旧 Run 键清理（A6d）

Given 旧版本已安装且注册表 `Run\Heimdall` 存在
When 用户运行新版本安装向导，在选项页取消勾选「开机自动启动」并完成安装
Then 安装段先 `DeleteRegValue HKCU "...\Run" "Heimdall"` 清理旧键，再因取消勾选不写入新键，最终 `Run\Heimdall` 不存在

## Scenario: 安装完成启动后台运行（A7）

Given 用户在安装向导完成页保持「运行 Heimdall」勾选
When 用户点击「完成」
Then Heimdall 以后台模式启动（无 CMD 窗口）且系统托盘出现图标

## Scenario: 开机自启启动为后台运行（A8）

Given 注册表 `Run\Heimdall` 存在且系统开机
When Windows 自动启动 Heimdall
Then Heimdall 以后台模式运行（无 CMD 窗口），与手动双击启动行为一致

## Scenario: graceful shutdown 超时兜底（A11a）

Given Heimdall 正在运行且有一个 git 命令 hang 死（超过 120s）
When 用户点托盘「退出」或 POST /api/system/shutdown
Then graceful shutdown 等待至多 130s 后强制退出（`std::process::exit(0)`），不会永远卡死

## Scenario: 测试端口不受影响（A9b）

Given `HEIMDALL_PORT=2652` 环境变量已设置且端口 2652 空闲
When `run-verification.sh` 启动后端
Then 后端绑定 `localhost:2652`（与现有测试端口一致）且全部 E2E 测试通过

## Scenario: 非 Windows 平台无影响（A10a）

Given `heimdall` 在 Linux/macOS 上运行
When 用户启动 `./heimdall`
Then 无 `--show-console` 效果（无操作）且无托盘（条件编译跳过）且行为与变更前一致

## Scenario: 端口绑定地址族与浏览器 URL 一致（A1 边界）

Given Windows 系统 hosts 同时含 `127.0.0.1 localhost` 与 `::1 localhost`
When Heimdall 启动并绑定默认端口 2652
Then 监听器绑定到 `127.0.0.1:2652`（IPv4 单栈，不被 hosts 篡改监听到非本机网卡）
And 浏览器访问 `http://localhost:2652` 立即访问到服务（无 250ms IPv6→IPv4 回退延迟，因 hosts 解析 `127.0.0.1 localhost` 命中监听器）

## Scenario: 托盘初始化失败触发主退出（A3 异常路径）

Given tray-icon crate 内部 `RegisterClassW` 或图标加载失败
When tray 线程的 `TrayIconBuilder::build()` 返回 `Err`
Then tray 线程调用 `signal_quit()` 设置退出标志（不再 `drain_channel` 永久阻塞）
And 主运行时 `_quit_watcher` 在 200ms 内检测到并触发 axum graceful shutdown
And 进程退出（不出现「无托盘 + 无控制台 + 无法退出」死锁）

## Scenario: heimdall.ico 缺失时托盘占位图标可见（A3 异常路径）

Given `heimdall.ico` 不在 exe 同目录（便携版解压不全或文件损坏）
When `load_icon()` 进入 fallback 路径（`Icon::from_path` 返回 `Err`）
Then 托盘区域显示 16×16 黄色 RGBA 占位图标（非 1×1 透明像素）
And 用户能右键看到 Heimdall 菜单并选择「退出」（不会因看不见图标而无法退出）

## Scenario: 升级安装时旧版 Run 键清理（A6d 边界）

Given 旧版本已安装且注册表 `Run\Heimdall` 指向旧路径
When 用户运行新版本安装向导，在 `CheckOldVersion` 弹窗选择「否」（不卸载旧版）并在选项页取消勾选「开机自动启动」并完成安装
Then 安装段先 `DeleteRegValue HKCU "...\Run" "Heimdall"` 清理旧版 Run 键（避免开机自启指向不可用路径）
And 因用户取消勾选，安装段不写入新 Run 键
And 最终 `Run\Heimdall` 不存在（无论旧版是否卸载，新版均按用户勾选决定 Run 键状态）

## Scenario: 单实例互斥（A2 边界，named mutex）

Given 开机自启已拉起 Heimdall@2652 且用户双击桌面图标
When 第二个 Heimdall 启动检测到 named mutex `Heimdall_SingleInstance_Mutex` 已被既有实例持有
Then 第二个实例探测既有实例的端口范围（2652..=2699），找到响应端口（如 2652）后打开浏览器到 `http://localhost:<既有实例端口>`
And 第二个实例自身静默退出（exit 0），系统托盘**不会**出现第二个 Heimdall 图标，端口不漂移，浏览器不堆积新标签页
And 既有实例继续正常运行，托盘图标、端口、浏览器会话保持不变
And 测试模式（`HEIMDALL_TEST=1`）跳过 named mutex 检测，避免单元/集成测试桌面模式 spawn 失败

## Scenario: mutex 残留时降级启动（A2 边界，异常路径）

Given 既有 Heimdall 进程崩溃或被 taskkill 强杀，named mutex 残留但端口已释放
When 新启动的 Heimdall 检测到 mutex 已存在
Then 新实例探测端口范围 2652..=2699，未找到响应端口（mutex 残留但既有实例不在）
And 新实例打印 `mutex 检测到已有实例但端口探测失败，继续启动` 并继续正常启动（不阻塞用户）

## Scenario: 2652 被第三方占用导致端口漂移（A2 边界，已知限制）

Given 默认端口 2652 被第三方应用（非 Heimdall）占用
When 用户双击 `heimdall.exe` 启动
Then Heimdall 递增探测到 2653..2699 范围内第一个空闲端口（如 2653）并启动
And 浏览器书签 `http://localhost:2652` 失效，需从托盘「打开页面」获取实际端口
And 此为已知限制，建议用户关闭占用 2652 的程序或设置 `HEIMDALL_PORT` 环境变量

## Scenario: 托盘菜单不含重启（D10 决策）

Given Heimdall 已在后台运行且系统托盘有 Heimdall 图标
When 用户右键托盘图标查看菜单
Then 菜单仅含「打开页面」「退出」两项，**不含「重启」**
And 用户需「退出」后重新双击/Win+R 启动实现「重启」语义（避免进程终止→启动新实例的端口释放时序竞态）
