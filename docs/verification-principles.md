# Heimdall 验证原则

本文档定义 Heimdall 项目自动化验证的**应该/禁止**项，面向 AI Agent 与开发团队，作为验收与回归证据的**统一标准**。

背景：本原则源于 `build-install-wizard` 特性第 2 轮审计（详见 `docs/comet/archive/2026-10-16-build-install-wizard/`）——早期验证使用交互式 NSIS 安装器弹窗（如 `test Setup: Completed`）且不自动关闭，属**无效自动化**；另存在「静态断言通过但实际构建失败」「本机工具可用性未核实」等问题。

## 核心原则

> **验证必须可自动化、可断言、可重复；凡需要人工点击交互的验证一律不纳入自动化断言。**

| 维度 | 要求 |
|---|---|
| 自动化 | 验证命令无人工交互即可完成（非交互模式、静默模式） |
| 可断言 | 每个验证步骤有明确的通过/失败判定（退出码、产物存在、注册表值、输出匹配） |
| 可重复 | 同一命令在本地与 CI 结果一致，不依赖弹窗、等待人工点击、特定窗口标题 |
| 真实有效 | 验证的是**实际构建链路**，不是与构建参数不一致的旁路编译 |

## 应该项（Do）

- **静默模式验证**：安装器一律用静默参数（NSIS `/S`）运行，配合产物/注册表断言，禁止交互向导模式。
- **真实编译验证**：凡涉及编译器/打包器（makensis、cargo、npm build），必须真实执行编译并断言产物存在且非空；静态字符串断言只能作为**补充**，不能替代编译。
- **产物链路断言**：安装后断言 `heimdall.exe`、`Uninstall.exe` 存在；卸载后断言安装目录删除、注册表清理、快捷方式删除。
- **进程检测验证**：后台启动目标进程（如 `fakeheimdall\heimdall.exe`），用输出断言验证检测逻辑；禁止用 MessageBox 弹窗等待人工确认。
- **边界条件验证**：对数值边界（磁盘空间 2GiB/4GiB、有符号比较、寄存器映射）用模拟计算或 API 断言覆盖，禁止仅凭代码审查。
- **参数一致性**：测试脚本与构建脚本传给编译器的参数必须**完全一致**（如 makensis 的 `-D` 符号集合）；建议测试从构建脚本解析实际参数，避免漂移。
- **工具可用性核实**：使用工具前先核实其真实可用性（`command -v makensis` 等）；声称「本机无某工具」前必须实测确认，禁止未经核实写入验收报告。
- **GUI 交互项**：语言切换、路径选择弹窗、进程检测弹窗等必须人工验收的项，在验证报告中**明确标注「需人工验收」**，不假装通过。
- **CI 真实运行**：依赖真实环境的验证（NSIS 编译、安装/卸载 E2E、Windows 路径行为）必须在 CI windows runner 上执行，本地不可用时不得将 blocked 项主观转为 passed。

## 禁止项（Don't）

- **禁止交互弹窗式自动化验证**：任何弹出窗口等待人工点击的验证（如 NSIS 安装器 `Completed` 弹窗）不自动关闭即无效，禁止作为自动化断言。
- **禁止静态断言替代真实编译**：仅用 `includes('...')` 字符串检查判定编译器产物正确（如 NSIS 脚本 465 行从未编译却被判 passed）。
- **禁止测试与构建参数不一致**：测试传 `-DAPP_LOGO_BMP` 而构建不传（或反之），会导致「测试通过 ≠ 实际构建通过」。
- **禁止跳过静默参数**：NSIS 验证不用 `/S` 而用 GUI 模式（headless 环境会挂起）。
- **禁止未经核实的「不可用」声明**：verification.md 声称「本机无 makensis」但实际可用（subagent 已用其真实编译 12 个 exe），此类声明误导验收。
- **禁止把 blocked 项主观转为 passed**：验证受限（环境/网络）时保持 blocked 并注明原因，不得经「用户接受」将未验证项标记为通过。

## 分层验证模型

| 层 | 方法 | 能发现 | 不能发现 |
|---|---|---|---|
| 1 结构断言 | 静态检查（字符串包含、语法检查 `bash -n`/`node --check`/`python yaml.safe_load`） | 文件缺失、明显语法错误、关键逻辑存在性 | 语义缺陷、编译错误、参数不一致 |
| 2 真实编译 | makensis/cargo/npm build + 产物断言 | 编译错误、未定义符号、参数缺失 | 运行时行为、GUI 交互 |
| 3 冒烟测试 | 静默安装→断言→静默卸载→断言 | 安装/卸载链路、注册表/目录清理、进程检测 | 交互式体验 |
| 4 独立审计 | 主审 + subagent 交叉审核 | 语义缺陷、范围偏差、spec 不一致 | （审计本身不产生运行时证据） |

**规则**：第 1 层通过**不得**跳过第 2/3 层；第 2/3 层在环境受限时保持 blocked，不得转 passed。

## 本项目验证命令参考

```bash
# NSIS 编译验证（makensis 可用时）
bash scripts/build-dist.sh                          # 完整链路（需 makensis 在 PATH）
node tests/build-dist-test.mjs                      # 静态断言 + makensis 可用时真实编译

# 安装/卸载冒烟测试（静默模式，禁止交互弹窗）
INSTALLER=$(ls release/heimdall-setup-*.exe | head -1)
TEST_DIR="$TMPDIR/heimdall-smoke"
"$INSTALLER" /S /D=$TEST_DIR
test -f "$TEST_DIR/heimdall.exe" && test -f "$TEST_DIR/Uninstall.exe"
reg query "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Heimdall" /v DisplayName
"$TEST_DIR/Uninstall.exe" /S
test ! -e "$TEST_DIR/heimdall.exe"
! reg query "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Heimdall" 2>/dev/null
```

> 注意：Git Bash（MSYS）调用 Windows 原生程序时，参数 `/S`、`/v` 会被路径转换破坏（`/S`→`S:/`），需 `export MSYS2_ARG_CONV_EXCL='*'` 或改用 PowerShell 调用。
