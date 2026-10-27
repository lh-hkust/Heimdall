# ADR-0003：选择 NSIS 而非 MSI 作为 Windows 安装器

## 状态

Accepted（2026-10-16 build-install-wizard change 时确定）

## 上下文

Windows 桌面应用分发需要安装器。主流选项：

1. **NSIS**（Nullsoft Scriptable Install System）：开源、跨平台编译、灵活脚本
2. **MSI**（Windows Installer）：微软原生、企业部署友好、复杂
3. **Inno Setup**：类似 NSIS，Pascal 脚本

## 决策

选择 NSIS（MUI2 双语向导）。

## 理由

1. **开源跨平台编译**：makensis 可在 Linux/macOS 上编译 Windows 安装包，CI 三平台矩阵友好
2. **对标 Rebased**：参考项目 Rebased（基于 IntelliJ 平台）的 Windows 发行用 NSIS MUI2 向导
3. **静默安装支持**：`/S /D=<路径>` 内置静默模式 + 自定义安装目录，CI E2E smoke test 友好
4. **双语向导**：MUI2 LangString 支持 English + SimpChinese，自动选 + 手动切换
5. **轻量**：makensis 工具体积小，choco install nsis 一键安装

## 后果

### 正面

- 跨平台编译，CI windows runner 上 choco install nsis 即可
- 静默安装/卸载 E2E 自动化验证（`/S /D=` + 注册表断言 + 卸载轮询）
- 双语 MUI2 向导，对齐项目中文优先 + 国际用户双语受众

### 负面

- **NSIS 3.x vs 4.x**：当前脚本假设 3.x，未来 4.x 发布需更新（审计 P3 #6 建议改「NSIS ≥ 3.x」）
- **无 code signing**：当前无 sigstore/Authenticode 签名，Windows SmartScreen 会警告（开源早期可接受）
- **MSYS2 路径转换坑**：`/S` 静默参数在 MSYS2 bash 下可能被转成 `S:/`，须 `MSYS2_ARG_CONV_EXCL=*` 禁用

### 风险缓解

- CI 用 `MSYS2_ARG_CONV_EXCL=*` env 防 MSYS2 路径转换
- 静默安装/卸载 + 注册表断言 + 轮询等待卸载完成（避免慢机器偶发失败）
- `installer/heimdall.nsi` 538 行覆盖安装/卸载/升级/静默/注册表/快捷方式全场景

## 相关 ADR

- ADR-0002：选择 rust-embed 内嵌前端
