# Heimdall 设计原则

本文档记录 Heimdall 项目的设计哲学与关键设计决策的依据。这些原则在代码与文档之间建立单一信息源（SSOT），避免设计意图随时间流逝而丢失。

## 核心定位

**Heimdall（海姆达尔）是极低内存占用的 Web 架构可视化 Git 管理工具。**

名称取自北欧神话中守护 Bifröst（彩虹桥）的守卫神 Heimdall。他将凡间（Midgard）与众神之地（Asgard）连接起来，是神域的第一道与最后一道防线——既能看见远方来敌，也能听到万物之声，是连接两端的「看门人」。

Heimdall（本工具）的定位与之对应：
- **守护者**：以最低的资源占用守护用户的 Git 仓库（RSS 基线 < 10MB，操作峰值 < 50MB）
- **连接者**：在浏览器（前端）与本地 Git 仓库（后端）之间架起轻量的可视化桥梁（类比 Bifröst）
- **看门人**：仅绑定本机（localhost），不对外暴露；启动时随机 CSRF token + Host 头校验构成两道安全门

## 设计原则

### 1. 极低内存优先（Low-memory First）

所有功能增强必须先回答一个问题：「这个特性的内存开销是多少？」

- 单线程 Tokio 运行时（`flavor = "current_thread"`）—— 不引入 worker thread pool
- release 构建配置：`opt-level="z"`、`lto="thin"`、`codegen-units=1`、`strip=true`（已移除 `panic="abort"`，改用默认 `unwind`——保证 `catch_unwind` 在 release 下真实有效，shutdown 钩子/启动后事件的 panic 隔离可工作，对齐 Rebased ShutDownTracker try/catch 惯例）
- 前端按需引入（unplugin-auto-import）+ 内嵌前 gzip 预压缩
- 任何新依赖（crate）引入前必须评估内存与二进制体积影响

### 2. 单一信息源（SSOT, Single Source of Truth）

关键常量与决策只在一个地方定义，其他位置通过引用关联：

- **版本号**：双源一致设计——`backend/Cargo.toml`（cargo manifest 必需字段）与 `frontend/package.json`（npm manifest 必需字段）的 `version` 字段必须一致；4 处校验点（`scripts/build-dist.sh` / `scripts/build-dist.ps1` / `scripts/run-verification.sh` / `githooks/pre-commit`）启动时自动校验，任一不一致即失败。不引入 workspace.package 集中化（cargo workspace 与 npm manifest 各有约定，集中化需破坏任一侧约定）。
- **默认端口**：`backend/src/config/mod.rs` 的 `const DEFAULT_PORT: u16 = 2652`（centralize-config 重构后已迁移；详见下文「默认端口号」）
- **测试端口**：与默认端口一致（2652），通过 `HEIMDALL_PORT` 环境变量在测试/CI 中显式指定——测试端口与默认端口不分裂为两个值
- **测试模式标记**：`HEIMDALL_TEST=1`（独立于 `HEIMDALL_PORT`），跳过托盘 + 跳过自动打开浏览器；`HEIMDALL_PORT` 仅控制端口不影响桌面/测试行为

### 3. 本机优先（Localhost First）

Heimdall 是桌面应用，不是服务器：

- 仅绑定 `127.0.0.1` / `::1`（loopback），不对外暴露
- 启动时随机生成 CSRF token，注入到 index.html 的 `<meta>` 中
- Host 头校验：仅允许 `localhost:<port>` 或 `127.0.0.1:<port>`
- 浏览器访问推荐用 `localhost`（不用 `127.0.0.1`），绕过公司代理对回环地址的拦截

### 4. 单文件分发（Single Binary）

前端构建产物通过 `rust-embed` 内嵌到后端二进制——一个 `.exe` 文件即完整应用：

- 不引入 DLL 动态链接库
- 不依赖外部静态资源文件（图标除外，可选）
- 安装包通过 NSIS 向导分发，便携版直接解压即用

#### 4.1 rust-embed 增量缓存坑防御

用户记忆 `experience_rust-embed-incremental-cache-stale-frontend.md` 警示：`cargo build --release` 增量编译可能跳过 rust-embed 嵌入（0.51s 跳过 vs 58s 全量），导致修改前端后跑 `build-dist` 仍嵌入旧前端 bundle。

**强制约束**：所有 `cargo build --release` 调用前必须 `touch src/main.rs` 强制重编译。`scripts/build-dist.sh:91` 与 `scripts/build-dist.ps1:133` 已实施此防御。

#### 4.2 workspace 重构前置约束

当前 backend 是**单 crate**（`backend/Cargo.toml` 是 `[package]` 段开头，非 workspace root），profile.release 放在 `backend/Cargo.toml` 是正确位置。

**未来若重构为 Cargo workspace**（如合入 git-repo-model change 的多 crate 结构），重构前必须：

1. 创建仓库根 `Cargo.toml` 含 `[workspace] members = ["backend", ...]`
2. 创建 `.cargo/config.toml` 显式 `[build] target-dir = "backend/target"`（保持路径不变，避免破坏所有体积断言与脚本路径）
3. 将 `backend/Cargo.toml` 的 `[profile.release]` 迁移到 workspace root `Cargo.toml`（用户记忆 `experience_cargo-workspace-target-dir-not-in-workspace-section.md`：member crate 的 profile 会被忽略，导致二进制膨胀）
4. **禁止**在 `[workspace]` 段写 `target-dir`（unused manifest key 警告，须用 `.cargo/config.toml`）
5. 重构后立即 `cargo build --release` 验证体积在 `BIN_SIZE_LIMIT_BYTES`（当前 8MB）内

## 默认端口号 2652

**端口号：2652**

含义：「Heimdall 守护 Bifröst」

| 数字 | 含义 |
|------|------|
| `26` | Bifröst 缩写「B」的字母序映射（B = 第 2 个字母 × 13 = 26）；同时隐喻 Bifröst 作为「26 字母之外」的彩虹桥连接两个世界 |
| `52` | 「我守护」的谐音寓意——5 = 我，2 = 「守」谐音；Heimdall 是守护者，5+2 = 7 是北欧神话中 Heimdall 的 7 个名字之数 |

### 为什么不用随机端口？

- 用户重启 Heimdall 后端口会变，浏览器书签/快捷方式失效
- 托盘菜单虽显示实际端口，但用户从托盘复制 URL 体验差
- 固定端口便于防火墙规则配置、代理绕过列表维护

### 为什么不选 8080 / 3000 / 8000 等常见端口？

- 8080 / 8000：常见 Web 开发服务器占用，易冲突
- 3000：React/Vue dev server 默认占用
- 2652：低冲突概率（非特权端口 > 1024；非常见开发端口；非 IANA 注册端口）

### 端口冲突策略

| 场景 | 端口来源 | 冲突行为 |
|------|---------|---------|
| 桌面启动（无环境变量） | `DEFAULT_PORT` (2652) | **递增探测 2653→…→2699**（保留可预测性），48 个端口全占用才回退 OS 随机端口，打印回退日志 |
| 测试/CI（`HEIMDALL_PORT=2652`） | 环境变量 | 直接退出（保留测试确定性） |
| 自定义（`HEIMDALL_PORT=8080`） | 环境变量 | 直接退出（用户已显式指定，不静默回退） |

**为什么递增探测而非直接随机回退？** 因为端口冲突场景正是「书签最可能失效」的场景——如果默认端口 2652 被占，递增到 2653 仍保留「连续小范围端口」的可预测性，浏览器书签可在小范围内手动调整或维护一组 `localhost:2652..2699` 的快捷方式；防火墙/代理绕过列表也只需覆盖小范围端口区间，而非追踪完全随机的端口。48 个端口的上限避免无限探测（2652+48=2700，仍位于 2652 附近的「Heimdall 端口区」）。

### HEIMDALL_PORT 与 HEIMDALL_TEST 的语义分离

> **关键约束**：`HEIMDALL_PORT` 仅控制监听端口，不改变桌面/测试行为。
> 测试模式由独立标记 `HEIMDALL_TEST=1` 显式控制。

为何不沿用「HEIMDALL_PORT 存在即测试模式」？因为这与文档推荐用法冲突：
README/便携版 `README.txt`/本文件均向最终用户推荐「用 `HEIMDALL_PORT` 指定固定端口」——
若把该变量当作测试模式标记，用户照文档设置后双击启动 → 无托盘、无浏览器、GUI 子系统无控制台 →
进程后台运行但用户**完全无法交互**。这是「文档推荐用法」与「实现语义」的直接冲突。

因此分离为两个独立变量：

- `HEIMDALL_PORT` —— 监听端口（仅影响端口绑定，不影响托盘/浏览器）
- `HEIMDALL_TEST=1` —— 测试模式标记（跳过托盘 + 跳过自动打开浏览器，便于 CI/自动化）

`--no-browser` 命令行参数：抑制桌面模式自动打开浏览器（用于开机自启 Run 键场景，
对标 Dropbox/OneDrive/Telegram 自启不弹主界面的惯例）。

### 与测试端口的 SSOT 关系

测试套件固定使用 `HEIMDALL_PORT=2652`（见 `frontend/tests/helpers.mjs` 的 `TEST_PORT`、`scripts/run-verification.sh`、`AGENTS.md`）。默认端口 `DEFAULT_PORT = 2652` 与测试端口保持一致——这是有意的 SSOT 设计：

- 避免默认端口与测试端口分裂为两个值（分裂会导致「测试用的端口」与「用户实际看到的端口」不一致）
- 测试模式通过 `HEIMDALL_TEST=1` 环境变量显式标记（测试模式不启动托盘、不自动打开浏览器），与桌面模式行为隔离；`HEIMDALL_PORT` 仅控制端口，与桌面/测试模式无关

## 浏览器打开 URL 的 localhost vs 127.0.0.1

- **监听**：绑定 `localhost`（tokio 内部解析为 IPv4/IPv6 loopback，自动选择可用地址族）
- **浏览器打开**：用 `http://localhost:<port>`（不用 `http://127.0.0.1:<port>`），绕过公司代理对 127.0.0.1 的拦截

这是有意的「监听与访问分离」——监听用 loopback IP 保证安全，访问用 localhost 域名保证代理友好。

## 后台运行与系统托盘

### 为什么 release 模式隐藏 CMD 窗口？

- Heimdall 是常驻后台服务，CMD 窗口误关即终止——违背「守护者」定位
- `#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]`：release 切换 GUI 子系统，debug 保留控制台便于 `cargo run` 调试
- `--show-console` 参数：release 模式下用 `AllocConsole` 临时创建控制台查看日志

### 为什么 git 子进程加 CREATE_NO_WINDOW？

- GUI 子系统进程 spawn 控制台子进程（git.exe）时，子进程会尝试分配新控制台窗口
- 这会导致 e2e 测试时间敏感场景（如「提交后历史刷新」）间歇性失败
- `CREATE_NO_WINDOW` (0x08000000) 抑制子进程控制台窗口，同时避免用户感知到闪烁

### 为什么托盘在独立 OS 线程？

- 托盘需要 Win32 消息泵（`PeekMessageW` + `GetMessageW` + `DispatchMessageW`）阻塞循环
- Tokio `current_thread` 运行时不能阻塞主线程——否则 HTTP 请求无法处理
- 托盘线程通过 `AtomicBool` 向主运行时传递退出信号，主运行时通过 `mpsc` channel 向托盘线程传递动作
- 「单线程 Tokio」约束仅指 tokio runtime，托盘是独立 OS 线程不违反此约束

### 已知限制：退出→立即重启端口漂移

- 退出后请等待托盘图标消失再启动新实例，否则端口可能漂移（graceful shutdown 最多 130s，期间双击启动会因 2652 仍被占用触发端口递增探测到 2653 等）
- 这是 graceful shutdown 期与端口递增策略的固有交互——优雅退出需要等待 in-flight git 命令完成（≤120s）后才能释放端口，期间新实例只能递增探测到邻近端口
- 缓解：用户如需立即重启并保留 2652，可先 `taskkill /F /IM heimdall.exe`（强杀会绕过 graceful shutdown 立即释放端口），代价是丢失正在进行的 git 操作

## 开机自启

### 注册表位置

`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Heimdall = "<安装路径>\heimdall.exe"`

- 用 HKCU（user 级），不需 UAC 提权
- 安装向导选项页提供复选框（默认勾选），用户可取消
- 卸载时无条件清理（即使用户未勾选自启，卸载仍清理该键，避免残留）

### 静默安装默认行为

`/S` 静默安装时，自定义选项页不显示，`$AUTOSTART_STATE` 为空 → `!= "0"` 为真 → 默认写入 Run 键。这与交互式安装「默认勾选」行为一致。
