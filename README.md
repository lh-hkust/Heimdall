<!-- TODO(发布前替换): 本 README 的徽章与 Releases 链接使用 GITHUB_OWNER/GITHUB_REPO 占位。
     迁移到 GitHub 后全局替换为真实 owner/repo（同时更新仓库 description）。 -->

<a id="readme-top"></a>

<div align="center">

<img alt="Heimdall banner" src="docs/assets/banner.png" width="100%">

# Heimdall

**极低内存的 Git 可视化管理工具** — Rust 后端 + 浏览器前端，编译为单个可执行文件，启动即用。

[![Release](https://img.shields.io/github/v/release/GITHUB_OWNER/GITHUB_REPO)](https://github.com/GITHUB_OWNER/GITHUB_REPO/releases)
[![License](https://img.shields.io/github/license/GITHUB_OWNER/GITHUB_REPO)](LICENSE)
[![CI](https://github.com/GITHUB_OWNER/GITHUB_REPO/actions/workflows/ci.yml/badge.svg)](https://github.com/GITHUB_OWNER/GITHUB_REPO/actions/workflows/ci.yml)
[![Downloads](https://img.shields.io/github/downloads/GITHUB_OWNER/GITHUB_REPO/total)](https://github.com/GITHUB_OWNER/GITHUB_REPO/releases)
[![Rust](https://img.shields.io/badge/Rust-1.88%2B-000000?logo=rust&logoColor=white)](rust-toolchain.toml)
[![Vue](https://img.shields.io/badge/Vue-3-42b883?logo=vuedotjs&logoColor=white)](frontend/package.json)
[![Platform](https://img.shields.io/badge/Windows-x64-0078d4?logo=windows&logoColor=white)](#-下载与安装)

[下载](#-下载与安装) · [特性](#-特性) · [快速开始](#-快速开始) · [文档](docs/README.md) · [贡献](CONTRIBUTING.md)

</div>

## 🎯 这是什么

Heimdall 是一个跑在本机的 Git 图形界面。它不像 IDE 那样吃掉几百 MB 内存——后端 RSS 基线 **< 10MB**、操作峰值 **< 50MB**，以 `current_thread` 单线程模型运行，前端内嵌进同一个 `.exe`，双击启动后自动在浏览器打开界面。

- **它解决的问题**：命令行太抽象、IDE 太重、Electron 版 Git 客户端内存失控。
- **它不做什么**：不托管远程仓库、不上传任何代码、不监听非本机地址。

> [!NOTE]
> 仅绑定 `localhost`，配合 CSRF token 与 Host 头校验；Git 操作全部通过本机 `git` CLI 执行，参数以数组传递以防注入。

## ✨ 特性

- **🪶 极低内存** — RSS 基线 < 10MB、峰值 < 50MB，比 IDE 内置 Git 管理器轻量一个数量级
- **📦 单文件分发** — 前端资源用 `rust-embed` 内嵌，一个 `.exe` 搞定，便携版解压即用、无注册表写入
- **🌐 浏览器即界面** — 启动后自动打开浏览器，无需安装额外 GUI 运行时
- **🔒 本机安全** — 只绑定 localhost，请求带 Host 校验与 CSRF token，不对外暴露端口
- **🧩 工作流派生自 Rebased** — 行级暂存、`Ctrl+K` 模态提交、三路冲突解决，迁移成本几乎为零

<details>
<summary><b>📋 完整功能清单</b>（点开查看）</summary>

**仓库管理**
- 打开 / 创建 Git 仓库，项目历史记忆
- 仓库状态一览（变更 / 暂存 / 未跟踪 / 冲突）
- Clone 远程仓库（Token / SSH 认证）

**提交与暂存**
- 全文件 / 行级暂存（Diff 视图按行选择提交范围）
- 模态提交对话框（`Ctrl+K`，支持 amend / sign-off / fixup / Author 覆盖，另有 `git.non.modal.commit` 开关回落非模态）
- 文件回滚（按状态定义语义，强确认防误操作）

**分支与合并**
- 分支创建 / 切换 / 删除（智能切换：stash → checkout → unstash）
- Merge（冲突可 abort） / Cherry-pick / Revert / Rebase
- 三路冲突解决（base / ours / theirs 逐块采纳，rebase 场景自动反转）
- Git 日志图（分支拓扑 SVG 可视化）

**远程操作**
- Fetch / Pull（merge / rebase / ff-only）/ Push
- Tag 创建 / 删除 / 推送
- Stash 管理（查看 / 应用 / 删除）

**追溯与救援**
- Blame / Annotate（行级追溯，大文件虚拟滚动）
- Reset（`--soft` / `--mixed` / `--hard`，强确认 + 防护）
- Push 预检（`Ctrl+Shift+K`）

**学习**
- Git 操作交互式教程（内置示例工程，可跟做学习）

> 版本历史与逐项变更见 [CHANGELOG.md](CHANGELOG.md)。

</details>

## 🚀 下载与安装

Heimdall 目前提供 Windows x64 分发形态，由 `scripts/build-dist.sh`（或 `scripts/build-dist.ps1`）一键产出。

### 方式一：便携版（推荐先试）

```bash
# 从 Releases 下载后解压，得到 heimdall/ 目录
unzip heimdall-0.3.0-win-x64.zip -d heimdall

# 直接运行，自动启动本地服务并打开浏览器
./heimdall/heimdall.exe
```

无需安装、无注册表写入。程序数据存于 `%USERPROFILE%\.heimdall\`（项目列表、设置、视图状态）；完全移除 = 删除解压目录 + `~/.heimdall\`。

### 方式二：安装包

```powershell
# 下载 heimdall-setup-0.3.0-win-x64.exe 后运行
.\heimdall-setup-0.3.0-win-x64.exe
```

安装向导要点：

| 项 | 说明 |
|---|---|
| 语言 | 简体中文 / English，按系统 UI 语言自动选择 |
| 路径 | 默认 `%LOCALAPPDATA%\Programs\Heimdall`（user 级安装，免管理员） |
| 快捷方式 | 开始菜单 + 桌面（可在选项页取消） |
| 开机自启 | 选项页复选框，默认勾选；卸载时自动清理 |
| 升级 | 检测到旧版本时提示先卸载，可自动卸载旧版后继续（程序数据保留） |
| 卸载 | 从系统「应用和功能」触发；可选是否删除程序数据（默认保留） |
| 快速启动 | 安装后 `Win+R` 输入 `heimdall` 直接启动 |

### 方式三：从源码运行

见下一节 [快速开始](#-快速开始)。

> [!TIP]
> 安装包未做代码签名，Windows SmartScreen 首次运行可能拦截：点「更多信息」→「仍要运行」即可。

## ⚡ 快速开始

### 前置条件

- **Rust 1.88+**（版本由 [rust-toolchain.toml](rust-toolchain.toml) 固定）
- **Node.js 20+**（版本由 [.nvmrc](.nvmrc) 固定）
- **本机 `git` CLI**（Heimdall 所有 Git 操作都调用它）

### 构建并启动

```bash
# 1. 克隆并进入仓库
git clone <repo-url> heimdall
cd heimdall

# 2. 构建前端（产物会被内嵌进二进制，必须先于后端构建）
cd frontend && npm ci && npm run build && cd ..

# 3. 构建后端（release，约 1-3 分钟）
cargo build --release --manifest-path backend/Cargo.toml

# 4. 启动（默认自动打开浏览器）
./backend/target/release/heimdall
```

浏览器自动打开 `http://localhost:2652` 后：

1. 点「打开项目」，选择（或新建）一个 Git 仓库目录；
2. 修改一个文件，变更会出现在「变更」列表；输入提交信息并点「提交」（或按 `Ctrl+K` 打开模态提交框）；
3. 推送前先在顶部选择分支并配置远程（`git remote add origin <url>`），然后点「推送」。

<details>
<summary><b>🛠 前端开发模式（Vite 热更新）</b></summary>

```bash
cd frontend
npm install
npm run dev
```

开发模式下由 Vite 提供热更新，API 请求通过代理转发到后端（需后端已启动）。修改前端后需重新 `cargo build --release` 才会体现到二进制。

</details>

<details>
<summary><b>📦 发行构建（便携版 + NSIS 安装包）</b></summary>

```bash
# 一次性产出 heimdall-<version>-win-x64.zip 与 heimdall-setup-<version>-win-x64.exe
bash scripts/build-dist.sh
```

产物落在 `release/`，每个文件附 `.sha256` 校验侧车文件。

</details>

## 🏗 技术栈

| 层 | 技术 |
|------|------|
| 后端 | Rust + Axum + tokio（`current_thread` 单线程）+ rust-embed |
| 前端 | Vue 3 + Element Plus + Pinia + Vite |
| Git | Git CLI（`tokio::process::Command`，参数数组防注入） |
| 分发 | 单可执行文件（前端内嵌），NSIS 安装包 / 便携版 zip |

工作区拆分为 `backend` 主程序 + 8 个 lib crate（`git-repo` / `git-discovery` / `git-remote` / `git-worktree` / `git-cmd` / `git-changes` / `github` / `gitlab`）。设计决策与 ADR 见 [docs/explanation/](docs/explanation/)。

## 🗂 项目结构

```
backend/     Rust 后端（Axum REST API + Git CLI 封装）
crates/      Git 能力拆分的 lib crate（repo / changes / remote / worktree / github / gitlab…）
frontend/    Vue 3 前端（Element Plus + Playwright E2E 测试）
installer/   NSIS 安装向导脚本
scripts/     构建、门禁与验证脚本
docs/        项目文档（Diátaxis 架构）
release/     发行产物（便携版 zip / NSIS 安装包 / sha256）
```

## 📚 文档

项目文档按 [Diátaxis](https://diataxis.fr/) 四象限组织，详见 [docs/README.md](docs/README.md)：

| 象限 | 内容 | 位置 |
|---|---|---|
| 教程 | 手把手入门 | [`docs/tutorials/`](docs/tutorials/) |
| 操作指南 | 验证原则、交付门禁、测试规范、发布流程 | [`docs/how-to/`](docs/how-to/) |
| 参考手册 | API 端点、配置项、缺陷模式 | [`docs/reference/`](docs/reference/) |
| 原理与决策 | 设计哲学、ADR | [`docs/explanation/`](docs/explanation/) |

## 🤝 参与贡献

欢迎 PR 与 issue。开始前请阅读 [CONTRIBUTING.md](CONTRIBUTING.md)（分支命名、Worktree 规范、提交规范、PR 流程）。

```bash
# 提交前门禁（退出码非 0 不得提交）
node scripts/agent-preflight.mjs          # 快速（<60s）
node scripts/agent-preflight.mjs --full   # 含 clippy + cargo 告警棘轮

# 全量验证
bash scripts/run-verification.sh
```

AI Agent 协作指引见 [AGENTS.md](AGENTS.md)（命令速查、门禁、验证规范）。

## 📄 License

[MIT](LICENSE)
