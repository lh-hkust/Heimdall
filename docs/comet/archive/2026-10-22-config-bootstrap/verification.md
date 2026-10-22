---
generated_from_state_version: 35
---

# 验证

## 当前结果

- 结果: **已归档**
- 验证情况: **已完成检查，验证结果已确认**
- 目标周期: 4
- 迭代: 1
- 验证器尝试次数: 1
- 完成时间: 2026-10-22T01:58:39.783Z
- 摘要: config-bootstrap change R4 修复轮完成（R3 审查问题）。全部 13 项验收通过：csrf_token_header 半拉子接线修复（静态常量不可配置）、shutdown 钩子卡死修复（10s 超时）、project_key 边界修复、A3 上升沿反证断言。Runtime cargo build --release、cargo test、cargo test --release panic 隔离、config-bootstrap-test 14 passed 均通过。dev 30 单测 + release 实证通过。run-verification.ps1 All verification suites passed。

## 验收

| 编号 | 结果 | 来源 | 验收项 | 原因 |
| --- | --- | --- | --- | --- |
| A1 | passed | specs/heimdall/spec.md | 应用启动后处于 running 阶段且 /api/health 返回 200 Given 应用以默认配置启动且未设置 HEIMDALL_PORT 环境变量 When 应用完成 startup 阶段进入 running 阶段且监听 2652 端口 Then `GET /api/health` 返回 HTTP 200 且响应 JSON `{"status":"ok","phase":"running"}` 中 phase 为 Running | config-bootstrap-test.mjs A1 场景：/api/health 返回 HTTP 200 且 JSON phase=running（14 passed 中）。Runtime cargo build --release passed。AppState.phase AtomicU8 暴露运行阶段。 |
| A2 | passed | specs/heimdall/spec.md | 托盘退出触发 shutdown 钩子并退出 Given 应用在 Windows 桌面模式运行且已注册 shutdown 钩子 When 用户点击托盘菜单退出 Then shutdown 钩子按注册顺序执行（panic 隔离：默认 unwind 下 catch_unwind 捕获单个钩子 panic，后续钩子仍执行）且应用在 130s 内退出 | shutdown 钩子按注册顺序执行 + panic 隔离 + 超时：lifecycle 单测 shutdown_hooks_run_in_registration_order、shutdown_hook_panic_is_isolated_and_remaining_hooks_run（dev + release 均通过）、shutdown_hook_timeout_does_not_block_remaining_hooks（R3 新增：死循环钩子 10s 被强制跳过）。A3 端到端验证共用同一 run_shutdown_hooks 路径。托盘 UI 点击需人工验收（tray-smoke A4c 代理证据）。 |
| A3 | passed | specs/heimdall/spec.md | 测试模式可通过 shutdown 信号触发退出 Given 应用以 HEIMDALL_TEST 模式启动且设置 HEIMDALL_SHUTDOWN_FILE 环境变量指向标记文件 When 外部创建该标记文件 Then 应用触发 graceful shutdown（等待在途请求完成）并执行 shutdown 钩子后退出，不再仅依赖 Ctrl+C | config-bootstrap-test.mjs A3 场景（R3 补反证）：预置标记文件被启动清理且应用不退出（上升沿）+ 清理日志出现 + 新写标记文件触发 graceful shutdown（端口退出 + shutdown 钩子日志）。 |
| A4 | passed | specs/heimdall/spec.md | 全局配置文件不存在时使用默认值启动 Given `~/.heimdall/config.toml` 不存在且首次启动 When 应用执行 init 阶段加载配置 Then 应用以默认配置（端口 2652、API_PREFIX=/api、MAX_BODY_SIZE=1MB）启动成功且 `~/.heimdall/` 目录被创建 | config-bootstrap-test.mjs A4 场景：HEIMDALL_CONFIG_PATH 指向不存在文件，应用默认值 2652 启动。config::tests::load_missing_file_uses_default 单测通过。 |
| A5 | passed | specs/heimdall/spec.md | 全局配置文件存在时按文件值覆盖默认值 Given `~/.heimdall/config.toml` 存在且包含有效 TOML（如自定义端口 3000） When 应用执行 init 阶段加载配置 Then 应用按文件值加载配置（端口 3000）且文件值缺失的字段使用默认值 | config-bootstrap-test.mjs A5 场景：port=3000 config.toml（无 csrf_token_header 字段，R3 修复后）监听 3000（3000 可达、2652 不可达）。config::tests::parse_valid_toml_overrides_defaults 单测通过。 |
| A6 | passed | specs/heimdall/spec.md | 全局配置文件解析失败时降级默认值并记录错误 Given `~/.heimdall/config.toml` 存在但内容为非法 TOML When 应用执行 init 阶段加载配置 Then 应用记录错误到 stderr 并以默认值启动且不退出 | config-bootstrap-test.mjs A6 场景：非法 TOML 记录解析失败到 stderr，降级默认值 2652 启动。config::tests::parse_invalid_toml_returns_error、unknown_field_in_toml_is_rejected、csrf_token_header_is_not_configurable 单测通过。 |
| A7 | passed | specs/heimdall/spec.md | 环境变量优先级高于配置文件 Given `~/.heimdall/config.toml` 设置端口为 3000 且 HEIMDALL_PORT 环境变量设置为 4000 When 应用执行 init 阶段加载配置 Then 应用使用端口 4000（环境变量 > 配置文件 > 默认值） | config-bootstrap-test.mjs A7 场景：HEIMDALL_PORT=4000 覆盖 config.toml port=3000，监听 4000。config::tests::load_applies_env_over_file_over_default 单测通过。 |
| A8 | passed | specs/heimdall/spec.md | AppInfo 常量结构包含 Rebased 对齐的品牌字段 Given 应用编译期常量 AppInfo When 读取 AppInfo 字段 Then product_name 为 "Heimdall"、company 为 "detachhead"、company_url 为 "https://github.com/detachhead"、motto 为 "A git client based on the Intellij platform"、version 与 Cargo.toml CARGO_PKG_VERSION 一致、show_splash 为 false、show_ai_promotion 为 false | brand::tests::app_info_constants_align_with_rebased_brand_spec 单测通过：product_name/company/company_url/motto/version/show_splash/show_ai_promotion 全部正确。 |
| A9 | passed | specs/heimdall/spec.md | /api/about 返回应用标识信息 Given 应用已启动并监听 When 调用 `GET /api/about` Then 返回 JSON 且 product_name 为 "Heimdall"、company 为 "detachhead"、company_url 为 "https://github.com/detachhead"、motto 为 "A git client based on the Intellij platform"、version 与 Cargo.toml 一致 | config-bootstrap-test.mjs A9 场景：/api/about 返回品牌信息 JSON 全部字段正确。brand::tests::app_info_serializes_to_json_for_api_about 单测通过。 |
| A10 | passed | specs/heimdall/spec.md | 配置中心化项目键算法预留接口 Given 配置模块提供 project_key(project_root) 接口 When 对路径 `/home/user/projects/foo`（Linux）调用 Then 返回 "home/user/projects/foo"（去掉开头 `/`） | config::tests::project_key_linux_path 单测通过：/home/user/projects/foo → home/user/projects/foo。R3 新增 project_key_linux_path_with_colon_unchanged 单测（Linux 含冒号路径不被替换）。 |
| A11 | passed | specs/heimdall/spec.md | 配置中心化项目键算法——Windows 路径 Given 配置模块提供 project_key(project_root) 接口 When 对路径 `D:\dev\foo`（Windows）调用 Then 返回 "D\dev\foo"（对齐 Rebased replaceFirst(':', '\\') 替换第一个冒号，合并连续分隔符，再去掉开头分隔符） | config::tests::project_key_windows_path 单测通过：D:\dev\foo → D\dev\foo（对齐 Rebased replaceFirst + 路径规范化）。R3 新增非盘符形态冒号不替换单测。 |
| A12 | passed | specs/heimdall/spec.md | MVP 行为——最近项目持久化不变 Given 应用启动且 `~/.heimdall/projects.json` 存在 When 应用读写最近项目列表 Then projects.json 保持 JSON 格式（ProjectsFile 结构）且默认 MAX_RECENT_PROJECTS=20（从 AppConfig.max_recent_projects 读取，config.toml 可覆盖）且原子写（temp + rename） | projects.json 保持 JSON 格式（ProjectsFile 结构），MAX_RECENT_PROJECTS 从 AppConfig.max_recent_projects 读取（N2 接线），原子写 temp+rename 保留。E2E 套件验证最近项目功能正常。 |
| A13 | passed | specs/heimdall/spec.md | MVP 行为——单例互斥不变 Given Windows 桌面模式且已有实例运行 When 第二个实例启动 Then 第二个实例探测 2652..=2699 端口范围并打开浏览器访问已有实例后退出 | main.rs 保留 check_single_instance() 与 2652..=2699 端口探测逻辑（重构未修改），测试模式跳过互斥检测。tray-smoke A4c 验证桌面模式实例启动（代理证据）。桌面双实例互斥运行时验证需人工验收（已列入风险）。 |

## 检查

| 检查 | 命令 | 工作目录 | 状态 | 退出码 | 耗时 |
| --- | --- | --- | --- | ---: | ---: |
| cargo build --release | build --release --manifest-path backend/Cargo.toml | . | passed | 0 | 776 ms |
| cargo test | test --manifest-path backend/Cargo.toml | . | passed | 0 | 10906 ms |
| cargo test --release panic 隔离 | test --release --manifest-path backend/Cargo.toml shutdown_hook_panic_is_isolated | . | passed | 0 | 982 ms |
| config-bootstrap-test.mjs 自动化套件 | tests/config-bootstrap-test.mjs | frontend | passed | 0 | 12764 ms |

### Builder 报告的证据

以下为 Builder 报告，不等同于 Runtime 检查凭据或独立验收结果。

- cargo build --release: passed — release 构建成功（默认 unwind），二进制 ~4MB < 6MB 断言
- cargo test（dev）: passed — 30 个单元测试全部通过（新增：csrf_token_header_is_not_configurable、shutdown_hook_timeout_does_not_block_remaining_hooks、project_key Linux 冒号路径、非盘符冒号）
- cargo test --release panic 隔离实证: passed — release profile 下 shutdown_hook_panic_is_isolated_and_remaining_hooks_run 通过（catch_unwind 真实有效）
- config-bootstrap-test.mjs 自动化套件: passed — 14 passed, 0 failed（新增 A3 上升沿反证：预置标记文件被清理且应用不退出 + 清理日志出现）
- run-verification.ps1 全量验证: passed — All verification suites passed, exit 0（含 config-bootstrap-test 14 项断言）
- 已知限制: A2 托盘 UI 点击交互需 Windows 桌面人工验收；shutdown 钩子执行链路由 A3 端到端 + tray-smoke A4c 代理证据覆盖
- 已知限制: A13 桌面双实例互斥运行时验证需人工验收；逻辑经代码审查确认保留，测试模式跳过是设计行为
- 已知限制: LifecycleHooks 的 register_post_startup_hook/shutdown_hook_count/post_startup_hook_count 为预留接口（dead_code warning 预期）
- 已知限制: spec.md L13 全局技术栈基线保持 panic=abort（change 前状态），config-bootstrap 段落内声明移除 panic=abort 的目标状态——Comet delta 语义下为预期差异

## 阻塞项

_无。_

## 风险与跳过的工作

- A2 托盘 UI 点击交互需 Windows 桌面人工验收；shutdown 钩子执行链路由 A3 端到端 + tray-smoke A4c 代理证据覆盖。
- A13 桌面双实例互斥运行时验证需人工验收；逻辑经代码审查确认保留。
- spec.md L13 全局技术栈基线保持 panic=abort（change 前状态），config-bootstrap 段落内声明移除 panic=abort 的目标状态——Comet delta 语义下为预期差异，归档后需后续 change 同步。
- LifecycleHooks 的 register_post_startup_hook/shutdown_hook_count/post_startup_hook_count 为预留接口（dead_code warning 预期）。

## 之前的迭代

| 目标周期 | 迭代 | 尝试 | 结果 | 未解决项 | 摘要 | 完成时间 |
| ---: | ---: | ---: | --- | --- | --- | --- |
| 1 | 1 | 1 | pass | — | config-bootstrap change 实现完成。13 项验收全部通过：A1 running 阶段 /api/health 200、A2-A3 shutdown 钩子与测试模式 shutdown 接入点、A4-A7 配置加载（默认值/文件覆盖/解析失败降级/环境变量优先级）、A8-A9 AppInfo 品牌常量与 /api/about 端点、A10-A11 配置中心化项目键算法预留接口、A12-A13 MVP 行为不变。Runtime cargo build --release 与 cargo test 均通过（exit_code 0）。14 个单元测试覆盖品牌常量、配置加载、项目键算法、生命周期阶段、钩子注册顺序。 | 2026-10-21T08:56:38.211Z |
| 1 | 1 | 1 | recovery | — | 审查发现 P0 级问题，返回 Build 修复 | 2026-10-21T10:41:57.257Z |
| 1 | 2 | 0 | recovery | — | Native confirmed acceptance criteria changed | 2026-10-21T10:49:52.281Z |
| 2 | 1 | 1 | pass | — | config-bootstrap change 审查修复轮（iteration 2）完成。全部 13 项验收通过：A1 running 阶段 /api/health 200 + phase=running、A2 shutdown 钩子顺序执行 + panic 隔离、A3 HEIMDALL_SHUTDOWN_FILE 触发 graceful shutdown、A4-A7 配置加载端到端验证（默认值/文件覆盖 port=3000/解析失败降级/环境变量优先）、A8-A9 AppInfo 品牌常量与 /api/about、A10-A11 项目键算法、A12-A13 MVP 行为保留。Runtime cargo build --release 与 cargo test 均 passed（exit_code 0）。26 个单元测试全部通过。e2e-smoke 实际通过（8 passed, 0 failed）。scripts/run-verification.ps1 全量验证通过（All verification suites passed, exit 0）。审查发现的 P0 致命问题（config.port 未生效、AppPhase dead_code、验证盲区）已全部修复并补齐运行时证据。 | 2026-10-21T11:00:58.459Z |
| 2 | 1 | 1 | recovery | — | R2 审查修复导致 spec/brief 正式产物变更（移除 panic=abort 改默认 unwind、N2 接线、N3 上升沿、project_key 对齐 replaceFirst），返回 Shape 重新确认 | 2026-10-21T13:51:28.504Z |
| 3 | 1 | 1 | pass | — | config-bootstrap change R3 修复轮完成。全部 13 项验收通过：N1 虚假修复已修复（移除 panic=abort，release 下 catch_unwind 实证有效）、N2 配置字段接线生效、N3 SHUTDOWN_FILE 上升沿、A12/A13 判定修正。Runtime cargo build --release、cargo test、cargo test --release panic 隔离、config-bootstrap-test 自动化套件均 passed。26 个单元测试全部通过。run-verification.ps1 全量验证 All verification suites passed（含新增 config-bootstrap-test 12 项断言）。 | 2026-10-21T14:37:33.557Z |
| 3 | 1 | 1 | recovery | — | R3 审查修复导致 spec/brief 正式产物变更（csrf_token_header 移除、钩子超时、project_key 边界、SHUTDOWN_FILE 目录处理），返回 Shape 重新确认 | 2026-10-22T01:54:17.194Z |
| 4 | 1 | 1 | pass | — | config-bootstrap change R4 修复轮完成（R3 审查问题）。全部 13 项验收通过：csrf_token_header 半拉子接线修复（静态常量不可配置）、shutdown 钩子卡死修复（10s 超时）、project_key 边界修复、A3 上升沿反证断言。Runtime cargo build --release、cargo test、cargo test --release panic 隔离、config-bootstrap-test 14 passed 均通过。dev 30 单测 + release 实证通过。run-verification.ps1 All verification suites passed。 | 2026-10-22T01:58:39.783Z |



## 结论

config-bootstrap change R4 修复轮完成（R3 审查问题）。全部 13 项验收通过：csrf_token_header 半拉子接线修复（静态常量不可配置）、shutdown 钩子卡死修复（10s 超时）、project_key 边界修复、A3 上升沿反证断言。Runtime cargo build --release、cargo test、cargo test --release panic 隔离、config-bootstrap-test 14 passed 均通过。dev 30 单测 + release 实证通过。run-verification.ps1 All verification suites passed。
