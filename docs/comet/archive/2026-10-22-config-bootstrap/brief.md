# Outcome

为 Heimdall backend 建立应用启动框架、应用生命周期、全局配置存储与应用标识/品牌的最小骨架，使后续阶段（3.1.2~3.1.5、3.2.x）能在统一的应用上下文与配置加载机制上并行开发。本次为 T0 阶段 3.1.1，仅交付骨架，不实现 Rebased 4 项独有功能（配置中心化路径重定向、索引开关、Git Log 位置开关、TextMate vue bundle），这些属于后续阶段。

# Scope

## Source coverage

| 来源单元 | 路径 | 读取状态 | 保留语义 | Spec 位置 | 验收 ID | 覆盖状态 | 理由/替代关系 |
|---|---|---|---|---|---|---|---|
| 需求说明——T0: 3.1.1 范围 | 用户指令 + `analysis/implementation-plan.md` §3.1.1 | complete | 可执行 | spec.md `## Requirement: config-bootstrap` §启动框架/生命周期/配置存储/品牌 | A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12, A13 | covered | 用户明确指定本次仅交付 3.1.1 |
| 应用启动框架规格 | `analysis/platform-core/README.md` §2 + `analysis/implementation-plan.md` §3.1.1 | complete | 可执行 | spec.md `## Requirement: config-bootstrap` §启动框架/生命周期 | A1, A2, A3 | covered | Rebased 五层启动链因仅支持 Git 可裁剪，本次只保留显式阶段抽象 |
| 应用生命周期规格 | `analysis/platform-core/README.md` §2（应用关闭流程） | complete | 可执行 | spec.md `## Requirement: config-bootstrap` §应用生命周期 | A2, A3 | covered | 关闭流程（exit → SaveAndSyncHandlerImpl → System.exit）裁剪为 shutdown 钩子注册表 |
| 全局配置存储规格 | `analysis/platform-core/README.md` §6（配置与持久化） + `analysis/platform-core/low-resource-customization.md` §2.1~2.3 | complete | 可执行 | spec.md `## Requirement: config-bootstrap` §配置存储 | A4, A5, A6, A7, A10, A11 | covered | Rebased 三级存储中 Application 级对应本次全局配置；Project/Module 级属于 3.1.2 |
| 应用标识与品牌规格 | `analysis/rebased-custom/README.md` §2（应用标识定制） + §4（品牌 UI） | complete | 可执行 | spec.md `## Requirement: config-bootstrap` §应用标识与品牌 | A8, A9 | covered | RebasedApplicationInfo.xml 字段映射为 Rust 常量结构；splash/AI 推广窗关闭规格保留 |
| MVP 行为不变量（最近项目持久化） | `backend/src/state.rs`（ProjectsFile, MAX_RECENT_PROJECTS=20, 原子写） | complete | 可执行 | spec.md `## Requirement: config-bootstrap` §保留的 MVP 行为 | A12 | covered | state.rs 未修改，保持 JSON 格式与原子写 |
| MVP 行为不变量（单例互斥） | `backend/src/main.rs`（check_single_instance, 2652..=2699 探测） | complete | 可执行 | spec.md `## Requirement: config-bootstrap` §保留的 MVP 行为 | A13 | covered | 单例互斥逻辑保留，测试模式跳过 |
| 配置中心化（.idea 路径重定向）规格 | `analysis/platform-core/low-resource-customization.md` §2.4~2.7 | complete | 背景 | 不进入本次 Spec | 无 | background | 本次不实现，属于 3.2.4 阶段；项目键算法决策已记录供后续阶段使用 |
| 索引禁用机制规格 | `analysis/platform-core/low-resource-customization.md` §3 | complete | 背景 | 不进入本次 Spec | 无 | background | 本次不实现，属于 3.2.3 阶段 |
| Git Log 位置开关规格 | `analysis/rebased-custom/README.md` §1.1 | complete | 背景 | 不进入本次 Spec | 无 | background | 本次不实现，属于 3.2.1/3.3.4 阶段 |
| Vue TextMate bundle 规格 | `analysis/rebased-custom/README.md` §1.4 | complete | 非目标 | 不进入本次 Spec | 无 | non-goal | 与启动/配置无关，属于 3.2.2 阶段 |
| 当前 MVP backend 架构 | `backend/src/main.rs` 等 9 个源文件 | complete | 背景 | 不进入 Spec | 无 | background | 用于识别需重构部分，不直接产生验收项 |
| 分支与隔离约束 | 用户指令 §2 | complete | 约束 | spec.md `## Requirement: config-bootstrap` §约束 | A7 | covered | feature/config-bootstrap 分支，不直接在 main 提交 |

## 功能范围

1. **应用启动框架**：将 `main.rs` 的 7 类混合职责拆分为模块化子模块，引入显式生命周期阶段抽象（init → startup → running → shutdown），保留 MVP 现有用户可见行为（单例互斥、托盘、最近项目持久化、2652 端口、CSRF）。
2. **应用生命周期**：定义显式的生命周期阶段与 shutdown 信号传递机制，使后续阶段可注册启动后事件与 shutdown 钩子；修复测试模式下无 shutdown 接入点的问题。
3. **全局配置存储**：引入 Config 结构体与配置加载/保存模块，全局配置文件 `~/.heimdall/config.toml`，支持默认值、加载、原子保存；保留 `projects.json` JSON 格式不变；预留配置中心化项目键算法接口（沿用 Rebased 相对路径算法）供 3.2.4 阶段实现。
4. **应用标识与品牌**：引入应用标识常量结构（产品名 Heimdall、公司、Motto、版本、URL），对齐 Rebased 品牌规格的用户可见行为（不显示启动 splash、不显示 AI 推广窗、关于对话框显示品牌信息），为后续阶段提供品牌信息单一来源。

# Non-goals

- 不实现 Rebased 4 项独有功能中的任何一项（配置中心化路径重定向、索引开关、Git Log 位置开关、TextMate vue bundle）。
- 不引入 IntelliJ 扩展点/服务容器抽象（因仅支持 Git，按 implementation-plan §2.3.1 决策可裁剪）。
- 不引入 VCS 抽象层（因仅支持 Git，按 implementation-plan §2.3.2 可裁剪）。
- 不实现 IJent 进程代理（按 implementation-plan §2.3.3，本地环境直接用 std::process）。
- 不引入新日志框架（保持 `eprintln!` 现状，日志框架属于后续阶段）。
- 不改变 `projects.json` 的 JSON 格式（避免破坏现有最近项目持久化行为）。
- 不改变 MVP 现有用户可见行为（端口 2652、单例互斥、托盘、浏览器自动打开、CSRF、API_PREFIX=/api、MAX_BODY_SIZE、MAX_RECENT_PROJECTS=20）。
- 不重构 `api.rs`、`git.rs`、`model.rs`、`locks.rs`、`fsutil.rs`、`tray.rs`、`error.rs`（这些模块与启动框架耦合低）。
- 不实现跨平台发行版构建（属于 3.6.3 阶段）。

# Acceptance examples

**A1：应用启动后处于 running 阶段，/api/health 返回 200 且 phase=running**
应用以默认配置启动后，生命周期阶段进入 running，HTTP 服务监听 2652 端口，`GET /api/health` 返回 HTTP 200 且响应 JSON `{"status":"ok","phase":"running"}` 中 phase 为 Running。

**A2：托盘退出触发 shutdown 钩子按顺序执行并退出**
Windows 桌面模式下托盘菜单退出触发 shutdown 信号，shutdown 钩子按注册顺序执行（panic 隔离：默认 unwind 下 catch_unwind 捕获单个钩子 panic，后续钩子仍执行；每个钩子在独立线程执行 + 10s 超时上限，死循环钩子被强制跳过），应用在 130s 内退出。注：托盘 UI 点击交互需 Windows 桌面环境人工验收（shutdown 钩子执行链路已由 A3 端到端验证 + tray-smoke A4c 代理证据覆盖）。

**A3：测试模式可通过 shutdown 信号触发退出**
应用以 HEIMDALL_TEST 模式启动且设置 HEIMDALL_SHUTDOWN_FILE 指向标记文件，外部创建该标记文件后，应用触发 graceful shutdown（等待在途请求完成）并执行 shutdown 钩子后退出，不再仅依赖 Ctrl+C。

**A4：全局配置文件 ~/.heimdall/config.toml 不存在时使用默认值启动**
首次启动时 `~/.heimdall/config.toml` 不存在，应用以默认配置（端口 2652、API_PREFIX=/api、MAX_BODY_SIZE=1MB 等）启动成功，并创建 `~/.heimdall/` 目录。

**A5：全局配置文件存在时按文件值覆盖默认值**
`~/.heimdall/config.toml` 存在且包含有效 TOML，应用按文件值加载配置（如自定义端口 3000 实际生效，监听 3000）；文件值缺失的字段使用默认值。

**A6：全局配置文件解析失败时记录错误并以默认值启动**
`~/.heimdall/config.toml` 存在但内容非法 TOML，应用记录错误到 stderr 并以默认值启动（不退出），用户可后续修正文件。

**A7：环境变量优先级高于配置文件**
`~/.heimdall/config.toml` 设置端口为 3000 且 HEIMDALL_PORT 环境变量设置为 4000，应用使用端口 4000（环境变量 > 配置文件 > 默认值）。

**A8：应用标识常量结构包含 Rebased 对齐的品牌字段**
应用标识结构包含：产品名 `Heimdall`、公司 `detachhead`、公司 URL `https://github.com/detachhead`、Motto `A git client based on the Intellij platform`、版本（从 Cargo.toml 读取）、不显示启动 splash（常量 `false`）、不显示 AI 推广窗（常量 `false`）。

**A9：关于端点 /api/about 返回应用标识信息**
`GET /api/about` 返回 JSON，包含 product_name、company、company_url、motto、version 字段，值与 A8 一致。

**A10：配置中心化项目键算法预留接口（Linux 路径）**
配置模块提供 `project_key(project_root)` 接口，对路径 `/home/user/projects/foo`（Linux）调用返回 `home/user/projects/foo`（去掉开头 `/`）。

**A11：配置中心化项目键算法预留接口（Windows 路径）**
配置模块提供 `project_key(project_root)` 接口，对路径 `D:\dev\foo`（Windows）调用返回 `D\dev\foo`（去掉盘符冒号，保留反斜杠，去掉开头分隔符）。

**A12：MVP 行为——最近项目持久化不变**
`~/.heimdall/projects.json` 保持 JSON 格式（ProjectsFile 结构，MAX_RECENT_PROJECTS=20），读写往返（原子写 temp + rename）行为不变。

**A13：MVP 行为——单例互斥不变**
Windows 桌面模式且已有实例运行时，第二实例探测 2652..=2699 端口范围并打开浏览器访问已有实例后退出；测试模式（HEIMDALL_TEST=1）跳过互斥检测。

# Constraints and invariants

- 保持单 crate 结构（不引入 workspace），通过 `mod` 子模块实现模块化。
- 保持 `tokio` `current_thread` flavor（不引入 `rt-multi-thread`）。
- 保持 `profile.release` 体积优化配置（`opt-level="z"`, `lto="thin"`, `codegen-units=1`, `strip=true`）——但移除 `panic="abort"` 改用默认 unwind（支持 shutdown 钩子/启动后事件 panic 隔离）；release 二进制体积由验证脚本 6MB 断言覆盖。
- 保持 Windows-only 托盘与单例互斥行为不变。
- 保持 `~/.heimdall/` 作为应用数据根目录。
- 配置文件路径固定为 `~/.heimdall/config.toml`（可用 `HEIMDALL_CONFIG_PATH` 环境变量覆盖，供集成测试隔离）。
- 配置文件格式为 TOML（新增 `toml` 依赖）。
- 配置文件反序列化：`#[serde(deny_unknown_fields, default)]`——未知字段解析报错，缺失字段回退默认值。
- `projects.json` 路径与格式不变。
- 端口默认 2652、`HEIMDALL_PORT` 环境变量覆盖优先级不变（环境变量 > 配置文件 > 默认值）。
- 测试模式 shutdown 信号：`HEIMDALL_SHUTDOWN_FILE` 环境变量指定标记文件，文件被创建时触发 graceful shutdown（上升沿：启动时清理既有文件，仅新创建触发；只认普通文件，目录/删除失败记录错误）。
- `HEIMDALL_TEST` 与 `--no-browser` 行为不变。
- UI 关于对话框与前端品牌展示不在本次交付范围，留待 3.2.1 阶段实现（本次仅提供 `/api/about` 端点与 AppInfo 单一来源）。
- 分支约束：仅提交到 `feature/config-bootstrap`，最终合入 `feature/infrastructure`，不直接在 main 提交；所有合并用 Squash；推送前 fetch 远程并合并 main。
- CSRF header 名：静态常量 `x-heimdall-csrf`（**不放入 AppConfig**——CSRF header 名是安全协议的一部分，前后端必须一致；可配置化导致自定义值下前端硬编码 header 全部 403，R3 审查问题 1）。
- 配置中心化项目键算法决策（供 3.2.4 阶段使用）：沿用 Rebased 相对路径算法——Windows 盘符形态路径（第二个字符为冒号）替换第一个冒号为反斜杠，非盘符路径不替换；再去掉开头分隔符，合并连续分隔符。
- 钩子执行：每个钩子在独立线程执行 + 10s 超时上限（`HOOK_TIMEOUT_SECS`），死循环钩子被强制跳过（不卡死 130s 强退路径，R3 审查问题 2）。

# Decisions

1. **交付范围深度**：最小骨架 + 重构。仅交付启动框架/生命周期/全局配置存储/应用标识品牌四块骨架；不实现 Rebased 4 项独有功能。理由：4 项独有功能分别属于 3.2.1/3.2.3/3.2.4 阶段，本次为 T0 基础设施层不应越界。
2. **全局配置文件格式**：TOML（`~/.heimdall/config.toml`）。理由：Rust 生态原生支持，可读性好，类型化强；`projects.json` 保持 JSON 不变以避免破坏现有最近项目持久化。
3. **配置中心化项目键算法**（供 3.2.4 阶段使用，本次不实现）：沿用 Rebased 相对路径算法（Linux 去掉开头 `/`，Windows 盘符冒号 `:` 替换为反斜杠 `\` 再去掉开头分隔符）。理由：与 Rebased 完全一致，便于用户迁移和文档对齐；不用 hash 是因为目录名可反推项目，对调试友好。
4. **模块化方式**：单 crate 内 `mod` 子模块（不引入 workspace）。理由：项目规模尚小，workspace 引入复杂度大于收益；现有 9 文件平铺改为 `src/{lifecycle,config,brand,app}/` 子模块即可。
5. **生命周期阶段命名**：init → startup → running → shutdown。理由：对齐 Rebased 五层链的可观察阶段，但因仅支持 Git 可裁剪 bootstrap/starter/ApplicationLoader 中间层。
6. **应用标识结构**：常量结构 `AppInfo`，字段从 Cargo.toml 编译期注入版本，其他字段为 `&'static str` 常量。理由：避免运行期配置覆盖品牌信息（品牌是构建期决定）。
7. **配置加载优先级**：环境变量 > 配置文件 > 默认值。理由：保持 MVP 现有 `HEIMDALL_PORT` 行为不变，配置文件作为新增中间层。
8. **配置路径可隔离**（审查修复）：新增 `HEIMDALL_CONFIG_PATH` 环境变量覆盖配置文件路径。理由：A4-A7 集成测试需要隔离配置目录，避免污染真实用户配置。
9. **测试模式 shutdown 信号**（审查修复）：新增 `HEIMDALL_SHUTDOWN_FILE` 环境变量指定标记文件，文件被创建时触发 graceful shutdown。理由：Windows GUI 子系统进程（`windows_subsystem="windows"`）无控制台，Ctrl+C 信号不可用；标记文件轮询是测试/CI 环境可靠触发 shutdown 的方式。
10. **shutdown 钩子 panic 隔离**（审查修复，R2 修正 + R3 补充）：`run_shutdown_hooks`/`run_post_startup_hooks` 用 `std::panic::catch_unwind` 包裹单个钩子，并**移除 `profile.release` 的 `panic="abort"` 改用默认 unwind**。理由：R2 审查实证确认 `panic="abort"` 下 catch_unwind 无效（panic 直接 abort 不 unwinding），原始修复是虚假修复；改用 unwind 后 release 构建下 catch_unwind 真实捕获 panic（release 单测实证通过）。体积增量由验证脚本 6MB 断言覆盖。R3 补充：每个钩子在独立线程执行 + 10s 超时上限（`HOOK_TIMEOUT_SECS`），死循环钩子被强制跳过——修复 R3 审查问题 2（130s 强退被钩子卡死）。
11. **配置反序列化严格策略**（审查修复）：`#[serde(deny_unknown_fields, default)]`。理由：用户拼错字段名时解析报错（可见），缺失字段回退默认值（宽松）。

# Open questions

无未解决问题。Shape 已由用户确认（2026-10-21），所有用户决定已记录在 # Decisions。

# Verification expectations

- 单元测试覆盖：Config 加载（默认值、文件覆盖、解析失败降级、环境变量优先级、save_atomic roundtrip、未知字段拒绝、缺失字段默认值）、生命周期阶段转换（含 u8 roundtrip）、shutdown 钩子 panic 隔离、AppInfo 常量、项目键算法（Linux/Windows/macOS/UNC/根路径）。
- 集成测试：`cargo build --release` 成功；`cargo test` 全部通过；`scripts/run-verification.ps1` 作为唯一全量验证入口（运行全部 E2E 套件，含 e2e-smoke 实际通过）。
- 端到端配置验证（用 HEIMDALL_CONFIG_PATH 隔离配置目录）：
  - `port = 3000` 的 config.toml → 应用监听 3000，2652 不可达
  - HEIMDALL_PORT=4000 + config.toml port=3000 → 应用监听 4000（环境变量优先）
  - 非法 config.toml → 记录错误到 stderr，降级默认值 2652 启动
  - 部分字段 config.toml → 缺失字段用默认值
- 测试模式 shutdown 验证（HEIMDALL_SHUTDOWN_FILE，上升沿语义）：创建标记文件 → graceful shutdown → shutdown 钩子执行 → 进程退出。
- `/api/health` 返回 200 且 phase=running；`/api/about` 返回正确品牌信息 JSON。
- `config-bootstrap-test.mjs` 自动化套件：A1/A3/A4-A7/A9 端到端断言（已并入 run-verification.sh/ps1，独立 spawn 后端）。
- N2 接线验证：`max_recent_projects` 从 AppConfig 读取生效（upsert_recent_project truncate）；`csrf_token_header` 为静态常量（R3 修正：从 AppConfig 移除，CORS/CSRF 校验用常量，config.toml 中出现该字段被 deny_unknown_fields 拒绝）。
- N1 实证：release profile（默认 unwind）下 `shutdown_hook_panic_is_isolated_and_remaining_hooks_run` 通过；release 二进制体积 ≤ 6MB。
- R3 P0 实证：钩子超时 `shutdown_hook_timeout_does_not_block_remaining_hooks` 单测通过（死循环钩子 10s 被强制跳过，后续钩子仍执行）；project_key Linux 含冒号路径不被破坏单测通过。
