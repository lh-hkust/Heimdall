# Outcome

为 Heimdall 补齐「构建脚本 + 发行产物」：产出**免安装便携版**与**安装向导安装包**两种 Windows 分发形态，安装/卸载体验对标 rebased（`https://github.com/DetachHead/rebased`，IntelliJ 平台 Windows 发行基于 NSIS 安装器）的「构建、安装向导」规格。同时补齐配套的构建脚本（一键产出各分发产物）与文档。

# Scope

## Source coverage

### 来源文档

- **参考项目（构建/安装向导规格来源）**：`https://github.com/DetachHead/rebased` — complete（本次通过对源码的直接调查确认）
- **项目现状**：Heimdall 仓库（`backend/`、`frontend/`、`run-verification.sh`、`RELEASING.md`）— complete

### 来源单元覆盖状态

| 来源单元 | 覆盖状态 | 映射 |
|---------|---------|------|
| rebased Windows 发行 = `.exe` 安装器 + `.win.zip` 便携版双形态（`README.md:29-34`、`.github/workflows/ide_build_and_upload.yml:43-66`） | complete | → Spec: 发行形态 |
| rebased 安装器基于 NSIS 构建（`WinExeInstallerBuilder.kt:29-143`：`buildNsisInstaller` → `makensis` 生成 `.exe` + `Uninstall-*.exe` 卸载器） | complete | → Spec: 安装器技术栈 |
| 安装向导多语言选择（`idea.nsi:239-246`：`MUI_LANGUAGE English/SimpChinese/Japanese/Korean` + `idea_en/zh_CN/ja/ko.nsi`；`adjustLanguage` 按系统 UI 语言自动选择） | complete | → Spec: 安装向导-语言 |
| 安装向导路径选择 + 空目录校验（`idea.nsi:203-215`：`MUI_PAGE_DIRECTORY` + `OnDirectoryPageLeave` → `isDirEmpty`，非空报 `choose_empty_folder`；默认 `$PROGRAMFILES64\` 或 `$LOCALAPPDATA\Programs\`） | complete | → Spec: 安装向导-路径 |
| 多文件/DLL 释放（`NsisFileListGenerator.kt`：递归生成 `SetOutPath`+`File` 指令释放整个分发目录树；`WindowsDistributionBuilder.kt` 分发 `bin/*.exe`、`*.dll`、`lib/*.jar` 等） | complete | → Spec: 安装向导-多文件释放 |
| 卸载时自动检测/停止运行进程（`idea.nsi:1039-1050`：`un.checkIfIDEIsRunning` → `PS::Enum` 检测产品 exe / JBR java.exe，运行中弹 `application_running` 对话框，OK=重试 Cancel=中止） | complete | → Spec: 卸载-进程停止 |
| 卸载允许用户确认是否删除程序数据（`idea.nsi:1053-1080` `un.ConfirmDeleteSettings` + `DeleteSettings.ini`：两个复选框「删除缓存/本地历史」「删除设置/插件」，默认**不勾选**保留；`un.CachesAndSettings:1181-1210` 按勾选删除） | complete | → Spec: 卸载-数据删除确认 |
| 卸载器写入系统卸载记录（`idea.nsi:534-552` `UninstallRecord`：`CurrentVersion\Uninstall` 注册表） | complete | → Spec: 卸载-系统集成 |
| 安装选项（桌面快捷方式 / PATH / 右键菜单 / 文件关联，`desktop.ini` + `ConfirmDesktopShortcut`） | complete | → Spec: 安装向导-选项（可选子集） |
| 静默安装 `/S /CONFIG=`（`idea.nsi:255-331`） | complete | → Spec: 安装向导-静默安装（可选） |
| UAC 提权 + 磁盘空间检查（`idea.nsi:739-863`） | complete | → Spec: 安装向导-系统校验 |
| 卸载旧版本对话框（`idea.nsi:343-400` `uninstallOldVersionDialog`：枚举已装版本可选卸载） | complete | → Spec: 安装向导-旧版本处理（可选） |

### 分析说明

本次需求聚焦「构建脚本 + 便携版 + 安装向导 + 卸载确认」四部分。rebased 的安装向导规格已通过源码调查确认（NSIS 技术栈、多语言、路径选择、进程停止、卸载确认删除数据）。Heimdall 与 rebased 的关键差异：Heimdall 是 **Rust 单文件**（rust-embed 内嵌前端，无 JBR/Java 运行时依赖），因此便携版即单个 `heimdall.exe`（或含少量辅助文件的目录），安装器打包内容远小于 IntelliJ 产品树。

# Non-goals

- **不实现 Linux/macOS 安装器**：本次仅覆盖 Windows（已确认 D1）
- **不引入 DLL 动态链接库形态**：保持单文件（已确认 D2）
- **不实现日语/韩语向导语言**：仅简体中文 + English（已确认 D4）
- **不实现 winget/homebrew 发布渠道**：本次不推送到包管理器（D8 接入 CI 但仅 artifact，不自动发 release）
- **不实现自动更新机制**（rebased AppImage 自动更新属 Linux 生态；Windows 无对应）
- **不改动 Heimdall 应用自身功能**（Git 管理功能、API、前端行为均不变）
- **不实现安装时的文件关联/右键菜单/PATH 更新**（Heimdall 是 Web 工具非 IDE，这些 IntelliJ 专属集成不适用）
- **不支持 Windows aarch64**：仅 x64（`win-x64` 文件名），aarch64 留待后续
- **不支持跨平台交叉构建**：构建脚本仅 Windows 上运行（bash 脚本在 Git Bash/PowerShell 下执行），Linux/macOS 交叉产出 Windows exe 留待后续
- **不实现安装/卸载中断回滚**：NSIS 生态普遍不做安装事务回滚，中途取消可能残留半装状态（Spec 明确标注为已知限制）
- **不支持多版本共存与数据隔离**：`~/.heimdall/` 为全局共享目录，卸载任一版本勾选删除数据会影响所有版本；建议同一时刻只保留一个安装版本
- **不实现代码签名**：无证书，SmartScreen 首次运行警告由用户手动越过（明确影响安装向导首次启动的验收方式，见 Verification expectations）
- **不实现静默卸载删除数据参数**：`Uninstall.exe /S` 静默卸载默认保留数据；需删除数据请使用交互式卸载
- **不实现 UAC 提权**：仅支持 user 级安装（D13）；`%ProgramFiles%` 路径不支持，注册表全部 HKCU 无 HKLM 分支
- **便携版端口/数据冲突属应用层行为**：HEIMDALL_PORT 默认随机分配，安装版与便携版同时运行时由应用层锁与随机端口兜底（Spec 说明不建议同时运行）

# Acceptance examples

- A1a: 一键构建脚本（`scripts/build-dist.sh`）端到端产出「便携版 zip（目录结构包）」与「安装包 exe」，两产物存在且非空
- A1b: 产物文件名版本号与 `backend/Cargo.toml`/`frontend/package.json` 的 version 一致
- A1c: 每个产物旁生成同名 `.sha256` 校验和文件，内容正确
- A2: 便携版解压后直接运行 `heimdall.exe` 即可启动服务并打开浏览器，无需安装、无注册表写入；解压目录含 PORTABLE.txt 数据位置提示；`scripts/cleanup-portable.sh` 可一键删除解压目录与 `~/.heimdall/` 数据
- A3a: 安装向导语言按系统 UI 语言自动选择（中文变体→简体中文，否则 English）
- A3b: 语言下拉框可手动切换「简体中文 / English」，切换后文案即时切换且已填路径/选项状态保留
- A4: 安装向导支持选择安装路径；目标目录非空（除系统隐藏文件外）时给出明确提示；路径含中文/空格可正常安装
- A5a: 安装完成后安装目录含 `heimdall.exe` 与 `Uninstall.exe`
- A5b: 开始菜单/桌面快捷方式生成；系统「应用和功能」列表出现 Heimdall 记录（含 DisplayIcon 图标）；完成页「运行 Heimdall」勾选后自动启动
- A6a: 卸载时检测到安装目录内 `heimdall.exe` 运行，提示用户手动关闭后重试（不自动 kill）；取消则中止卸载
- A6b: 安装时检测到旧版 Heimdall 运行，提示用户手动关闭后继续（不自动 kill）
- A7: 卸载向导让用户确认是否删除程序数据（「删除 Heimdall 程序数据」复选框默认不勾选），勾选后删除 `~/.heimdall/`，不勾选则保留
- A8a: 卸载后系统「应用和功能」列表记录与 `Software\Heimdall` 注册表键被删除
- A8b: 卸载后开始菜单与桌面快捷方式被移除
- A8c: 卸载后安装目录被完整删除
- A9: 升级安装：已装旧版本时新安装器检测并提示「建议先卸载旧版」，确认后自动卸载旧版并继续安装新版
- A10: 静默安装 `/S /D=<path>` 与静默卸载 `Uninstall.exe /S` 可用；`/D` 为最后参数且路径不加引号
- A11: 磁盘空间不足时安装向导提示并阻止继续
- A12: 构建脚本中途失败（前端构建失败/NSIS 缺失或编译失败）时以非零退出码退出并输出明确错误指引；NSIS 缺失时提示安装并加入 PATH

# Constraints and invariants

- 保持 Heimdall 现有「单文件可执行 + rust-embed 内嵌前端」架构；不引入 DLL 动态链接库形态（已确认 D2）
- 遵循 AGENTS.md：中文单语项目（文档、提交信息用中文）；构建命令不引入内部镜像 URL；npm registry 必须公共
- 新增构建脚本与产物规则入库；`backend/target/`、`frontend/dist/`、`release/`（发行产物目录）保持 gitignore
- 版本一致性：便携版/安装包版本号与 `backend/Cargo.toml`、`frontend/package.json` 一致（沿用现有单一版本源；构建脚本读版本号不依赖 git 仓库存在）
- 构建脚本用 bash（`scripts/build-dist.sh`），与项目现有 bash 生态一致；Windows 上经 Git Bash 运行
- 测试端口/构建命令遵循现有约定（`HEIMDALL_PORT=2652`、`bash run-verification.sh`）
- 本 change 使用 feature 分支 `feature/build-install-wizard` + worktree（`.worktrees/build-install-wizard`），所有合并用 Squash，提交前 fetch 并合并 main 最新内容

# Decisions

- **D1 目标平台**：仅 Windows。Linux/macOS 保持直接运行二进制，安装器留待后续迭代。
- **D2 多文件/DLL**：保持单文件架构（rust-embed 内嵌前端）。「释放为多个文件」指安装目录含主 exe + 卸载器 + 图标 + README 等辅助文件；**不引入 DLL 动态链接库形态**。
- **D3 安装器技术**：NSIS（对标 rebased）。利用 NSIS MUI2 多语言向导能力；精简实现，不复制 rebased 的 NsisFileListGenerator/文件关联/PATH/右键菜单等 IntelliJ 专属机制。
- **D4 向导语言**：简体中文 + English 两种，按系统 UI 语言自动选择（中文变体 `PRIMARYLANGID == LANG_CHINESE_*` → 简体中文，否则 English；对标 rebased `adjustLanguage` 思路但实现正向逻辑）。
- **D5 卸载数据删除**：默认**保留**（不勾选删除）。卸载向导提供「删除 Heimdall 程序数据（项目列表与设置）」单个复选框，用户确认后才删除 `~/.heimdall/` 数据；单次确认不二次弹窗（对标 rebased DeleteSettings.ini）。
- **D6 便携版形态**：目录结构包 `heimdall/`（含 `heimdall.exe` + README + 图标 + PORTABLE.txt 数据位置提示），zip 压缩分发。
- **D7 升级/覆盖安装**：纳入。安装向导检测到已装旧版（读注册表 `Software\Heimdall\Install`）时提示「建议先卸载旧版」，提供「自动卸载旧版后继续」按钮（对标 rebased `uninstallOldVersionDialog` 简化版）；旧版未运行时自动卸载，旧版运行中先提示关闭。
- **D8 CI 集成**：接入 CI。现有 `.github/workflows/ci.yml` 的 windows runner 执行构建脚本并上传 zip/exe/sha256 为 artifact（不自动发 release）。
- **D9 图标资源**：产出占位图标 `assets/heimdall.ico`（多尺寸，安装器/快捷方式/卸载器/便携版统一使用），后续可替换。
- **D10 进程处理**：统一为**仅提示手动关闭**。安装/卸载检测到运行中的 heimdall.exe 时提示用户手动关闭后重试，**不自动 kill**（Git 写操作中 kill 会丢数据）。
- **D11 便携版数据残留**：便携版解压目录含 `PORTABLE.txt`（明示数据存于 `~/.heimdall/`、如何完全移除），并提供 `scripts/cleanup-portable.sh` 一键清理（删解压目录 + `~/.heimdall/`）。
- **D12 便携版内容**：`heimdall/` 含 exe + README（使用与配置说明）+ 图标 + PORTABLE.txt；**不含「配置示例」**（Heimdall 数据全部由程序自动生成到 `~/.heimdall/`，无预置配置概念）。
- **D13 UAC 提权**：**Non-goal**。仅支持 user 级安装（默认 `%LOCALAPPDATA%\Programs\Heimdall`，免 UAC）；`%ProgramFiles%` 路径不支持（需管理员手动安装）。理由：Heimdall 是单用户 Web 工具，user 级安装足够；UAC 提权实现成本高且引入第三方插件依赖，与「精简版、不依赖第三方插件」精神冲突。注册表全部 HKCU（无 HKLM 分支）。

## 自主决定的实现选择（不影响用户可见结果）

- **NSIS 获取**：构建脚本检测 PATH 中 `makensis`，缺失时输出错误指引（提示从 NSIS 官方下载安装并加入 PATH）；不自动下载（对标 rebased 内部源不可用）。
- **进程检测插件**：放弃第三方 `PS::Enum` 插件，改用 NSIS 原生 `nsExec::ExecToStack` 调 PowerShell `Get-Process` 按路径匹配检测（无插件依赖）。
- **构建脚本语言**：`scripts/build-dist.sh`（bash），与项目现有 bash 生态（run-verification.sh）一致；Windows 上经 Git Bash 运行。
- **构建流程**：版本校验 → `npm run build`（前端产物就位）→ `cargo build --release`（单次，rust-embed 内嵌前端）→ 打包便携版 zip + NSIS 编译安装器；**不做冗余的两次 cargo build**。
- **产物输出目录**：`release/`（仓库根，gitignore），与 `frontend/dist/`、`backend/target/` 完全隔离。
- **磁盘空间检查**：纳入（对标 rebased `CheckAvailableDiskSpace`，`GetDiskFreeSpaceEx` 实现）。
- **注册表字段**：含 `DisplayIcon`（指向 `$INSTDIR\heimdall.exe,0`）。
- **非空判定**：目录中除系统隐藏文件（`.DS_Store`、`Thumbs.db`、`desktop.ini`）外无其他文件视为空；含只读文件视为非空。
- **静默 `/D` 约束**：NSIS 原生 `/D` 必须为命令行最后参数，路径含空格也不加引号（示例：`heimdall-setup.exe /S /D=C:\Program Files\Heimdall`）。
- **安装默认路径**：`RequestExecutionLevel user`，默认 `%LOCALAPPDATA%\Programs\Heimdall`（免 UAC）；用户改选 `%ProgramFiles%` 时触发 UAC 提权，拒绝则回退 `%LOCALAPPDATA%`。

# Open questions

（已全部解决，Shape 已确认）

## 最终确认摘要

- **目标**：为 Heimdall 补齐 Windows「构建脚本 + 便携版（zip 目录结构包）+ NSIS 安装向导（exe）+ 卸载（确认删除数据）+ CI 发行 artifact」，对标 rebased 的构建/安装向导规格（精简版，不复制 IntelliJ 专属机制）。
- **范围**：① 一键构建脚本（`scripts/build-dist.sh`，bash）② 便携版（`heimdall/` 目录 zip，含 PORTABLE.txt 提示 + 清理脚本）③ NSIS 安装向导（简体中文/English 双语自动选择、路径选择+空目录校验+磁盘空间检查、快捷方式、系统卸载记录含 DisplayIcon、静默安装、检测旧版提示卸载升级）④ 卸载（进程检测仅提示手动关闭、数据删除确认默认保留、注册表/快捷方式/目录清理）⑤ CI 接入产出发行 artifact（zip/exe/sha256）⑥ 占位图标（`assets/heimdall.ico`）⑦ 更新 RELEASING.md/README。
- **关键决定**：D1 仅 Windows；D2 保持单文件不引入 DLL；D3 NSIS 精简实现；D4 中英双语按系统语言自动选；D5 卸载默认保留数据；D6 便携版目录结构包；D7 升级检测旧版提示卸载；D8 CI 接入 artifact；D9 占位图标；D10 进程仅提示手动关闭；D11 便携版数据提示+清理脚本；D12 便携版无配置示例。
- **验收项**：A1a/A1b/A1c、A2、A3a/A3b、A4、A5a/A5b、A6a/A6b、A7、A8a/A8b/A8c、A9-A12（共 17 项，覆盖构建产出与版本/校验和、便携版、语言、路径、安装内容与系统集成、进程检测双侧、数据删除确认、卸载三路清理、升级、静默、磁盘空间、构建失败与 NSIS 缺失）。
- **非目标**：Linux/macOS 安装器、DLL 形态、日韩语、winget/homebrew、自动更新、改动应用功能、文件关联/右键菜单/PATH 更新、Windows aarch64、跨平台交叉构建、安装中断回滚、多版本共存数据隔离、代码签名（SmartScreen 警告用户手动越过）、静默卸载删除数据参数。

# Verification expectations

- **自动化验收（node .mjs 或脚本断言）**：A1a（构建产物存在+非空）、A1b（版本一致性）、A1c（sha256 正确）、A2（便携版运行+HTTP）、A5a（安装目录内容，静默安装后检查）、A7（静默卸载后数据保留）、A8a/A8b/A8c（静默卸载后注册表/快捷方式/目录检查）、A10（静默安装/卸载行为）、A12（构建脚本失败退出码与提示）。
- **静态检查（NSIS 脚本断言）**：A3a/A3b（MUI_LANGUAGE 声明 + adjustLanguage 逻辑 + 语言文件存在）、A4（MUI_PAGE_DIRECTORY + isDirEmpty + 磁盘检查）、A6a/A6b（Get-Process 路径匹配进程检测逻辑存在）。
- **人工验收（NSIS GUI 交互，SmartScreen 拦截手动越过）**：A3b 语言切换观察、A4 非空目录提示观察、A5b 快捷方式与应用列表观察、A6a/A6b 进程检测弹窗观察、A7 勾选删除观察、A9 升级安装流程观察、A11 磁盘空间不足提示观察。
- 全部验收项通过后更新 RELEASING.md 与 README。
