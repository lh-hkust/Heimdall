# Heimdall（海姆达尔）

**极低内存的 Web 架构 Git 可视化管理工具** — Rust 后端 + 浏览器前端，编译为单个可执行文件，启动即用。

后端 RSS 基线 < 10MB（峰值 < 50MB），仅绑定 localhost，不对外暴露。

## 为什么用 Heimdall？

- **极低内存**：后端基线 < 10MB，比 IDE 内置 Git 管理器轻量一个数量级
- **单文件分发**：一个 `.exe` 搞定，无需安装运行时，便携版解压即用
- **浏览器即界面**：启动后自动打开浏览器，不安装额外 GUI 框架
- **本机安全**：仅绑定 localhost，CSRF token + Host 校验，不对外暴露

## 功能一览

### 仓库管理
- 打开 / 创建 Git 仓库，项目历史记忆
- 仓库状态一览（变更 / 暂存 / 未跟踪 / 冲突）
- Clone 远程仓库

### 提交与暂存
- 全文件 / 行级暂存（Diff 视图按行选择提交范围）
- 模态提交对话框（`Ctrl+K`，支持 amend / sign-off / fixup / Author 覆盖）
- 文件回滚（按状态定义语义，强确认防误操作）

### 分支与合并
- 分支创建 / 切换 / 删除（智能切换：stash → checkout → unstash）
- Merge（冲突可 abort） / Cherry-pick / Revert / Rebase
- 三路冲突解决（base/ours/theirs 逐块采纳，rebase 场景自动反转）
- Git 日志图（分支拓扑 SVG 可视化）

### 远程操作
- Fetch / Pull（merge / rebase / ff-only）/ Push
- Tag 创建 / 删除 / 推送
- Stash 管理（查看 / 应用 / 删除）

### GitHub / GitLab 集成
- 克隆远程仓库（Token / SSH 认证）

### 其他
- Blame / Annotate（行级追溯，大文件虚拟滚动）
- Reset（--soft / --mixed / --hard，强确认 + 防护）
- Git 操作交互式教程（内置示例工程，可跟做学习）

> 完整功能清单与版本历史见 [CHANGELOG.md](CHANGELOG.md)。

## 下载与安装

Heimdall 提供两种 Windows 分发形态（由 `scripts/build-dist.sh` 一键产出）：

### 便携版

解压 `heimdall-<version>-win-x64.zip` 得到 `heimdall/` 目录，直接运行 `heimdall.exe` 即可启动本地服务并自动打开浏览器。**无需安装、无注册表写入**。

- 程序数据存储于 `%USERPROFILE%\.heimdall\`（项目列表、设置、视图状态）
- 完全移除：删除解压目录 + `~/.heimdall\`

### 安装包

运行 `heimdall-setup-<version>-win-x64.exe` 进入安装向导：

- **语言**：简体中文 / English，按系统 UI 语言自动选择
- **路径**：默认 `%LOCALAPPDATA%\Programs\Heimdall`（免管理员，user 级安装）
- **快捷方式**：开始菜单 + 桌面（可在选项页取消）
- **开机自启**：选项页含「开机自动启动 Heimdall」复选框（默认勾选）；卸载时自动清理
- **升级**：检测到已装旧版本时提示先卸载，可自动卸载旧版后继续（程序数据保留）
- **卸载**：从系统「应用和功能」触发；可确认是否删除程序数据（默认保留）
- **快速启动**：安装后可用 `Win+R` 输入 `heimdall` 直接启动

> 提示：安装包未代码签名，Windows SmartScreen 首次运行可能显示警告，点击「更多信息」→「仍要运行」即可。

## 快速开始

```bash
# 1. 克隆并进入仓库
git clone <repo-url> heimdall
cd heimdall

# 2. 构建后端（release，约 1-3 分钟）
cd backend
cargo build --release

# 3. 启动（默认自动打开浏览器）
./target/release/heimdall
```

浏览器自动打开 `http://localhost:2652` 后：

1. 点「打开项目」，选择（或新建）一个 Git 仓库目录；
2. 修改一个文件，变更会出现在「变更」列表；输入提交信息并点「提交」；
3. 推送前先在顶部选择分支并配置远程（`git remote add origin <url>`），然后点「推送」。

<details>
<summary>前端开发模式</summary>

```bash
cd frontend
npm install
npm run dev
```

开发模式下由 Vite 提供热更新，API 请求通过代理转发到后端（需后端已启动）。修改前端后需重新 `cargo build --release` 才会体现到二进制。

</details>

## 技术栈

| 层 | 技术 |
|------|------|
| 后端 | Rust + Axum + tokio（`current_thread` 单线程）+ rust-embed |
| 前端 | Vue 3 + Element Plus + Pinia + Vite |
| Git | Git CLI（`tokio::process::Command`，参数数组防注入） |
| 分发 | 单可执行文件（前端内嵌），NSIS 安装包 / 便携版 zip |

> 设计决策与 ADR 见 [docs/explanation/](docs/explanation/)。

## 项目结构

```
backend/     Rust 后端（Axum REST API + Git CLI 封装）
frontend/    Vue 3 前端（Element Plus + Playwright E2E 测试）
installer/   NSIS 安装向导脚本
scripts/     构建与验证脚本
docs/        项目文档（Diátaxis 架构）
```

## 参与贡献

- **贡献指南**：[CONTRIBUTING.md](CONTRIBUTING.md)（分支管理、Worktree 规范、PR 流程）
- **AI Agent 指引**：[AGENTS.md](AGENTS.md)（命令速查、门禁、验证规范）
- **发布流程**：[docs/how-to/releasing.md](docs/how-to/releasing.md)

## 文档

项目文档按 [Diátaxis](https://diataxis.fr/) 四象限组织，详见 [docs/README.md](docs/README.md)：

- **教程**：手把手入门（`docs/tutorials/`）
- **操作指南**：验证原则、交付门禁、测试规范（`docs/how-to/`）
- **参考手册**：API 端点、配置项、缺陷模式（`docs/reference/`）
- **原理与决策**：设计哲学、ADR（`docs/explanation/`）

## 许可证

[MIT](LICENSE)
