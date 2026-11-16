# Heimdall（海姆达尔）

**极低内存 Web 架构可视化 Git 管理工具**

Heimdall 是一个后端进程内存占用极低（RSS < 50MB、基线 < 10MB，不含浏览器）的 Web 架构可视化 Git 管理工具。参考 [rebased](https://github.com/DetachHead/rebased)（从 JetBrains IDE 内置 Git 管理独立出的项目），以 Rust 后端 + 浏览器前端的形式，在浏览器中提供可视化 Git 管理界面。项目分阶段交付：Phase 1 已交付 12 项核心功能；Phase 2 已交付 9 项增强功能（行级暂存、三路冲突解决、Git 日志图、Stash 管理、Tag 管理、Blame、Reset --hard、项目历史管理、分支删除）；Phase 3 已交付 8 项增强功能（冲突行级三路对齐、Cherry-pick、Revert、CommitDetailDrawer、RebaseDialog 等，详见 v0.3.0 CHANGELOG）。

> 项目详情、验收场景与约束见 `docs/comet/archive/2026-10-13-rebased-web-git-tool/brief.md` 与 `docs/comet/specs/heimdall/spec.md`。

## 核心特性（Phase 1，12 项）

1. **项目选择** — 路径选择 Modal（参考内部项目 FolderPickerModal 设计）+ 非 Git 目录一键 `git init`
2. **仓库状态显示** — 变更 / 暂存 / 未跟踪文件分组列表，冲突标记，分页显示
3. **基本提交 + 文件回滚** — 全文件暂存/取消暂存、提交消息编辑；回滚按状态定义语义（未暂存回滚到 HEAD、未跟踪强确认删除、已暂存禁用并提示"请先取消暂存"）
4. **分支管理** — 分支列表、创建、智能切换（stash → checkout → unstash，冲突自动恢复，绝不丢 stash）
5. **基本 Diff 查看器** — 并排对比、文件级、staged/unstaged 双模式、大文件虚拟滚动
6. **远程操作** — fetch / pull（merge / rebase / ff-only 策略）/ push，本地 bare 仓库可离线自动化验证
7. **Reset**（--soft / --mixed）— 提交后撤销的安全网
8. **提交历史查看** — `git log --oneline` 简要列表，分页
9. **基本 Merge** — 非冲突场景默认 `--no-ff`，冲突可 `git merge --abort` 逃生
10. **Clone** — 克隆远程仓库（file:// 离线可测），目标路径已存在时拒绝
11. **最小凭证检测** — 警告制，不阻断操作
12. **Stash 最小恢复子集** — 查看 / 应用 / 删除 stash，供智能切换冲突后恢复用户变更

## 核心特性（Phase 2，9 项）

1. **行级暂存** — Diff 视图按行选择提交范围，`git apply --cached --unidiff-zero` 应用选中 patch；支持跨 hunk 选择、部分暂存、行级回滚；二进制/未跟踪文件禁用
2. **三路冲突解决** — base/ours/theirs 三版本合并视图，逐块接受 ours/theirs；支持 UU/DU/UD/DD/AA 冲突类型矩阵；rebase 场景 ours/theirs 自动反转；rebase abort/continue
3. **Git 日志图** — 分支拓扑可视化（SVG 节点+边），`%P` 父字段为权威数据；分页游标式续传；merge commit 双父边；节点详情抽屉
4. **Stash 管理完整 UI** — 创建/应用/删除/查看 stash；应用冲突引导；删除后序号重排
5. **Tag 管理** — 创建/删除/推送轻量 Tag；客户端非法字符预校验；重名 409；远程已存在拒绝
6. **Blame/Annotate** — 行级 blame，`-L` 分段读取大文件；虚拟滚动增量加载；二进制文件禁用
7. **Reset --hard** — 在 soft/mixed 基础上增加 hard 模式；强确认 checkbox；merge 进行中防护；未跟踪文件保留
8. **项目历史管理** — 最近项目列表持久化 + 视图状态还原（离开时保存，打开时还原，失效降级）
9. **分支删除** — 已合并/未合并确认流程；当前分支拒绝；远程跟踪分支禁用；含斜杠分支名透传

## 技术栈

| 层 | 技术 |
| --- | --- |
| 后端 | Rust + [Axum](https://github.com/tokio-rs/axum) + `tokio`（`flavor = "current_thread"` 单线程运行时）+ [rust-embed](https://github.com/pyrossh/rust-embed)（内嵌前端静态资源） |
| 前端 | Vue 3 + Element Plus + Pinia + vue-router（构建工具：Vite） |
| Git 交互 | Git CLI（`tokio::process::Command` 进程调用，参数数组模式防注入） |
| 部署形态 | 桌面应用内嵌 Web 服务器 — 编译为单个可执行文件，启动后自动打开浏览器，仅绑定本机（localhost） |

### 设计要点

- **极低内存**：单线程 Tokio 运行时；release 构建启用 `opt-level="z"`、`lto="thin"`、`strip=true`（已移除 `panic="abort"`，改用默认 unwind 保证 catch_unwind 真实有效）；前端按需引入（unplugin-auto-import），内嵌前 gzip 预压缩。实测二进制 5.47MB（含 keyring/dbus + notify 平台后端依赖），Windows WorkingSet 基线 11.7MB（≤12MB 预算）
- **并发控制**：`tokio::sync::RwLock` 按仓库维度加锁 + `Semaphore` 限制并发 Git 进程数，获取顺序固定为"先 permit 后锁"，避免环形等待死锁；写操作统一置状态缓存 dirty（singleflight 请求合并）
- **安全防护**：路径遍历校验、Git 命令注入防护、本地请求防护（`X-Heimdall-CSRF` 头 + Host 头校验 + 启动时随机 token）、请求体 1MB 限制
- **跨平台**：Windows / Linux / macOS；所有 git 命令统一 `git -c core.quotepath=false ...` 保证非 ASCII 路径原始 UTF-8 输出；路径规范化使用 `dunce::canonicalize`

## 下载与安装

Heimdall 提供两种 Windows 分发形态（由 `scripts/build-dist.sh` 一键产出）：

### 便携版（免安装）

解压 `heimdall-<version>-win-x64.zip` 得到 `heimdall/` 目录，直接运行 `heimdall.exe` 即可启动本地服务并自动打开浏览器。**无需安装、无注册表写入**。

- 程序数据存储于 `%USERPROFILE%\.heimdall\`（项目列表、设置、视图状态）
- 完全移除：删除解压目录 + `~/.heimdall\`（或用 `bash scripts/cleanup-portable.sh <解压目录>` 一键清理）
- 解压目录内 `PORTABLE.txt` 与 `README.txt` 有完整说明

### 安装包（NSIS 向导）

运行 `heimdall-setup-<version>-win-x64.exe` 进入安装向导：

- **语言**：简体中文 / English，按系统 UI 语言自动选择，可手动切换
- **路径**：默认 `%LOCALAPPDATA%\Programs\Heimdall`（免管理员，user 级安装）；目标目录非空时提示
- **快捷方式**：开始菜单 + 桌面（可在选项页取消）
- **开机自启**：选项页含「开机自动启动 Heimdall」复选框（默认勾选），勾选时注册表写入 `HKCU\...\Run\Heimdall`；卸载时自动清理
- **升级**：检测到已装旧版本时提示先卸载，可自动卸载旧版后继续（程序数据保留）
- **卸载**：从系统「应用和功能」或开始菜单触发；卸载时检测运行中的 Heimdall（提示手动关闭，不自动结束）；可确认是否删除程序数据（默认保留）；清理开机自启注册表项
- **快速启动**：安装后可用 `Win+R` 输入 `heimdall` 直接启动（App Paths 注册）
- **静默安装**：`heimdall-setup.exe /S /D=<路径>`（`/D` 为最后参数、路径不加引号）

> 提示：安装包未代码签名，Windows SmartScreen 首次运行可能显示警告，点击「更多信息」→「仍要运行」即可。

## 快速开始

### 后端（正式运行）

一键构建（含前端内嵌 + 便携版/安装包打包，需 NSIS）。Windows 环境推荐用 PowerShell 脚本（无需 Git Bash）：

```powershell
# PowerShell 版（Windows 原生）
powershell -ExecutionPolicy Bypass -File scripts/build-dist.ps1 -SkipNsis   # 仅产出便携版（不编译 NSIS 安装包）
```

```bash
# Bash 版（等价，Git Bash / Linux）
bash scripts/build-dist.sh --skip-nsis   # 仅产出便携版（不编译 NSIS 安装包）
```

或手动构建后运行：

```bash
cd backend
cargo build --release
HEIMDALL_PORT=2652 ./target/release/heimdall
```

启动后终端会打印监听地址（如 `http://localhost:2652`），并自动打开默认浏览器。不设置 `HEIMDALL_PORT` 时默认使用端口 **2652**（含义：Heimdall 守护 Bifröst——`26`=Bifröst 映射，`52`=「我守护」寓意）；默认端口被占用时自动回退到随机空闲端口。Windows release 构建以后台模式运行（无 CMD 窗口），系统托盘出现 Heimdall 图标（右键菜单：打开页面 / 退出）。添加 `--show-console` 参数可显示控制台窗口用于调试。

### 前端（开发模式）

```bash
cd frontend
npm install
npm run dev
```

开发模式下由 Vite 提供热更新，API 请求通过代理转发到后端（需后端已启动）。

### 前端构建（内嵌到后端二进制）

```bash
cd frontend
npm run build
```

构建产物输出到 `frontend/dist/`，由后端 `rust-embed` 内嵌到可执行文件中。修改前端后需重新 `cargo build --release` 才会体现到二进制。

## 验证

Windows 环境推荐用 PowerShell 版验证脚本（无需 Git Bash）：

```powershell
powershell -ExecutionPolicy Bypass -File scripts/run-verification.ps1
```

```bash
# Bash 版（等价，Git Bash / Linux）
bash scripts/run-verification.sh
```

脚本会清理残留进程、在 2652 端口启动 release 后端，并依次运行全部 Playwright E2E 测试套件（smoke / extended / clone / abort / blocked-harness / remaining / comprehensive / memory / Phase 2 / port-fallback / tray-smoke）。完整结果见 `docs/comet/archive/2026-10-13-rebased-web-git-tool/verification.md`（48/48 验收项通过）。

## 项目结构

```
backend/               Rust 后端（Axum REST API + Git CLI 封装）
  src/
    main.rs            入口：绑定 localhost、打开浏览器、静态资源内嵌、端口冲突检测、后台运行
    api.rs             REST 路由（projects / repos / fs / git / system）
    git.rs             Git 命令封装（锁、超时、环境注入）
    locks.rs           跨进程锁文件与超时语义
    state.rs           状态缓存（singleflight）
    error.rs           统一错误 JSON 格式与 HTTP 状态码映射
    model.rs           数据模型
    fsutil.rs          路径规范化（dunce）
  Cargo.toml           Rust 依赖与 release 构建配置（Rust 侧无独立测试目录，验收由前端 E2E 覆盖）
frontend/              Vue 3 + Element Plus 前端
  src/                 App / router / stores / components / views
  tests/               Playwright E2E 测试套件（对应各验收项，见 "测试组织"）
docs/                  Comet 项目文档 + 工程规范（验证原则 / 扩散排查 / 分支覆盖矩阵）
  comet/archive/2026-10-13-rebased-web-git-tool/   brief / spec / verification（Phase 1 归档）
  comet/specs/heimdall/                规格定义（spec.md）
  comet/archive/2026-10-15-heimdall-phase2/        Phase 2 验证证据
  comet/artifacts/                      构建与验收历史工件归档
assets/                发行资源（heimdall.ico 图标、NSIS 位图）
installer/             NSIS 安装向导脚本（heimdall.nsi + 语言文件 + 页面配置）
scripts/
  build-dist.sh        一键构建脚本（bash，便携版 zip + 安装包 exe + sha256）
  build-dist.ps1       一键构建脚本（PowerShell 版，Windows 原生无需 Git Bash）
  run-verification.sh  一键验证脚本（bash，启动后端并跑全部 E2E 套件）
  run-verification.ps1 一键验证脚本（PowerShell 版，启动后端并跑全部 E2E 套件）
  cleanup-portable.sh  便携版清理脚本（删除解压目录与程序数据）
.github/workflows/      CI 配置（三平台矩阵 + windows 发行产物构建）
```

## 测试组织

`frontend/tests/` 是全部验收测试的载体，按命名约定分组（`scripts/run-verification.sh` 依次调用）：

- `e2e-*.mjs` — 宽覆盖的 Phase 1 主流程套件（smoke / extended）
- `*-test.mjs` — 聚焦场景测试（clone / abort / memory / pipe-buffer-deadlock / audit3-* / coverage-gap / a40a41-final）
- `*-harness.mjs` — 验收 harness，基于本地 bare 仓库 + 生成 fixture 离线驱动（blocked / comprehensive）
- `phase2-line-staging-test.mjs` — 行级暂存 8 场景 66 断言（stage/unstage/revert/跨 hunk/二进制/未跟踪禁用）
- `phase2-conflict-graph-test.mjs` — 三路冲突 7 场景 + 日志图 4 场景 + rebase continue 2 场景（111 断言）
- `phase2-stash-tag-blame-reset-history-branch-test.mjs` — Stash/Tag/Blame/Reset/历史/分支删除 21 场景（118 断言）
- `phase2-ui-test.mjs` — Phase 2 UI 渲染 8 场景（Playwright DOM 断言：ConflictViewer/LogGraph/Stash/Tag/Blame/DiffViewer 行选择/暗色模式/Reset hard）

共享工具（`makeReporter`、`gitIn`、`pageApi`、`openRepo`、`measureRss`）与测试端口常量 `TEST_PORT`（默认 2652，可用 `HEIMDALL_PORT` 环境变量覆盖）集中在 `frontend/tests/helpers.mjs`。

## 快速体验（5 分钟）

面向新用户的一条完整路径：clone → 构建 → 启动 → 打开项目 → 提交 → 推送。

```bash
# 1. 克隆并进入仓库
git clone <repo-url> heimdall
cd heimdall

# 2. 构建后端（release，约 1-3 分钟）
cd backend
cargo build --release

# 3. 启动（默认自动打开浏览器，端口可用 HEIMDALL_PORT 指定）
HEIMDALL_PORT=2652 ./target/release/heimdall
```

浏览器自动打开 `http://localhost:2652` 后：

1. 点「打开项目」，选择（或新建）一个 Git 仓库目录；
2. 修改一个文件，变更会出现在「变更」列表；输入提交信息并点「提交」；
3. 推送前先在顶部选择分支并配置远程（`git remote add origin <url>`），然后点「推送」。

> 提示：本机受公司代理拦截时，浏览器可能无法访问 `127.0.0.1`，请改用 `localhost` 地址访问。完整验证（48 项验收）见「验证」一节。

## 里程碑

| 日期 | 里程碑 |
| --- | --- |
| 2026-10-12 | 项目初始化（Comet Native 工作流立项） |
| 2026-10-13 | Phase 1 实现完成（Rust 后端 + Vue 前端 + E2E 测试套件，48/48 验收项通过） |
| 2026-10-13 | Phase 1 四轮审计修复（P0+P1 缺陷、R-01~R-07、pipe 缓冲区死锁、A40/A41 spec 语义） |
| 2026-10-13 | 代码整洁度修复 |
| 2026-10-15 | Phase 2 实现完成（9 项功能：行级暂存/三路冲突/日志图/Stash/Tag/Blame/Reset --hard/项目历史/分支删除，40/40 验收通过） |
| 2026-10-15 | Phase 2 十轮审计修复（P0 数据完整性 + P1 功能错误 + UI/UX 合规 + 测试方案改进） |
| 2026-10-16 | 构建与安装向导特性（便携版 + NSIS 安装包 + 卸载） |
| 2026-10-16 | 仓库整洁度审计与文档刷新 |
| 2026-10-17 | v0.2.0 发布（后台运行 + 系统托盘 + 开机自启，35/35 验收通过） |
| 2026-11-17 | v0.3.0 发布（阶段 4：GitHub / GitLab 集成 + Modal Commit + Git Features Trainer；含两轮审查修复） |
| 2026-10-20 | v0.2.1 发布（Phase 3 diff hotfix + 审计修复轮：冲突行级三路对齐 + 逐块采纳，34/34 验收通过） |
| 2026-10-20 | Phase 3 已交付 8 项（含 diff hotfix）：冲突行级对齐/Cherry-pick/Revert/CommitDetailDrawer/RebaseDialog 等 |

详见 `CHANGELOG.md`。

## 许可证

[MIT](LICENSE)
