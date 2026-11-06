# 缺陷模式库（Heimdall 交付防线）

> 来源：R1–R4 审计 + 用户实测逃逸。每个模式给出**识别信号 / 真实案例 / 必带测试**。
> 新增代码或修复时逐条自查；修复 P2/P3 时尤其注意"降噪改动破坏核心行为"。

---

## P1 生命周期定时器包围过宽

**识别信号**
- `tokio::time::timeout(Duration, serve_fut)` / `Promise.race([longTask, timer])`；
- 超时值被写在"整个长期任务"外面，而不是"收到退出信号之后的收尾阶段"。

**真实案例（R4 / P0）**
`backend/src/main.rs` 旧实现：
```rust
tokio::time::timeout(Duration::from_secs(130), serve_fut).await
// 应用运行 130s 后 timeout 命中 → eprintln + exit(0)
```
用户侧表现：**应用用两分钟后所有请求 `ERR_CONNECTION_REFUSED`**，随后重启导致 CSRF 失效。

**必带测试**
- 以**生产模式**（不设 `HEIMDALL_TEST`）启动，等待 > 超时值，断言进程存活 + `/api/health` 200
  → `frontend/tests/desktop-soak-test.mjs`。
- 禁止"断言源码含 `from_secs(130)`"这类静态断言充当验收。

---

## P2 懒加载 + 事件初始化

**识别信号**
- 组件从"常驻挂载"改成 `v-if` / `v-show` 懒挂载；
- 初始化逻辑挂在 `@open`（Element Plus dialog 的打开事件）而不是 `onMounted`；
- 挂载时组件已经处于 visible 状态。

**真实案例（R4 / P0）**
`App.vue` 为减少启动 overlay 改成 `<FolderPickerModal v-if="pickerVisible" …>`，
而 `FolderPickerModal.vue` 仍依赖 `@open="init"` → `init()` 从不执行：
不请求 `/api/fs/drives`、目录列表 0 行、盘符下拉消失（用户："只弹框、选不到目录"）。
该文件甚至残留 `import { onMounted }` 却从未调用——**Lint 门禁可提前发现**。

**必带测试**
- 打开对话框后断言**副作用**：至少一次网络请求 + 渲染行数 > 0；
  → `frontend/tests/picker-load-test.mjs`。
- 禁止"测试手填路径再断言输入框值"（它绕过了被抓坏的初始化）。

---

## P3 跨进程状态（token / 端口 / 实例）

**识别信号**
- 每进程随机生成的安全令牌（CSRF）注入页面 meta；
- 前端一次性读取并长期缓存；
- 单实例/自启/重启路径大量存在。

**真实案例（R4 / P0）**
CSRF token 每进程随机（`state.rs`），后端重启后旧页面仍带旧 token →
所有写请求 `403 FORBIDDEN / CSRF 校验失败`，前端无任何恢复。

**修复模式**
- `/api/health` 暴露 `instance_id`（非 token）→ 前端轮询发现变化即重载；
- 任何 403 + `CSRF` 文案 → 一次性自动重载（带去重，避免风暴）；
- 全局离线横幅 + 重试按钮。

**必带测试**
- 加载页面 → 杀后端 → 重启 → 等自动重载 → 写请求成功；
  → `frontend/tests/csrf-restart-test.mjs`。

---

## P4 安装器原地卸载

**识别信号**
- NSIS `ExecWait '"…\Uninstall.exe" /S _?=$INSTDIR'`（`_?=` = 不自我复制）；
- 卸载脚本内 `Delete "$INSTDIR\Uninstall.exe"` 或 `RMDir "$INSTDIR"`；
- 错误提示 `MessageBox` 没有 `${IfNot} ${Silent}` 保护。

**真实案例（R4 / P0）**
升级时原地运行旧卸载器：`RMDir` 因"目录是进程 CWD"必然失败 →
弹 `file_delete_failed`（"部分文件无法删除…残留路径…"）；
`/S` 静默安装仍会弹模态框 → 自动化永久挂起（已用最小 NSIS 复现）。

**修复模式**
- 升级前显式停止旧实例（探测 PID → 用户确认/静默强制），并等待退出；
- 卸载器支持 `/UPGRADE`：跳过自删与 `RMDir`，由安装器统一 `RMDir /r` + 重试；
- 所有 MessageBox 在 `${Silent}` 下改为 `DetailPrint` + 非零退出码。

**必带测试**
- `HEIMDALL_INSTALLER_E2E=1 node frontend/tests/installer-matrix-test.mjs`
  （干净/覆盖 × 交互/静默；断言无残留、无模态、退出码 0）。

---

## P5 断言无鉴别力（假绿）

**识别信号**
- 只断言"元素存在/文本包含/源码含某字符串"；
- `if (cond) check(...)` 包裹、`catch` 后不失败；
- 测试自己喂数据再断言同一数据（绕过生产加载路径）；
- 用中文文案当选择器（一次文案调整就红一片，团队反向固化硬编码）。

**真实案例**
- `tray-smoke-test.mjs` 断言 `main.rs` 含 `Duration::from_secs(130)`——把缺陷写成预期；
- `audit-ui-fix-test.mjs` 手填路径断言输入框值——绕过 `init()` 回归。

**强制要求**
- 每条修复必须记录**受控实验**：剥离修复 → 断言变红 / exit=1 → 还原；
- 选择器优先 `data-testid`；断言副作用（请求数、行数、DB/文件状态）。

---

## P6 门禁不在开发分支执行

**识别信号**
- CI `on.push.branches` 只有 `main`；
- 本地 `run-verification` 只测功能，不测构建/安装/长稳；
- 版本分支长期直推、从不开 PR。

**真实案例**
`ci.yml` 仅 `push: [main]` + `pull_request: [main, feature/**]`；
`feature/git-core` 直推 32 个提交从未触发 CI → 110 条构建告警、5 条 clippy error、
i18n 守卫红灯、130s 缺陷全部漏到用户。

**修复模式**
- CI 对 `feature/**` push 与 PR 都触发；
- required checks 包含构建告警棘轮、ESLint、i18n、品牌、bundle、桌面 soak。

---


---

## P7 跨层链路无哨兵（单点绿、串联红）

**识别信号**
- 测试分别断言"接口返回 200"和"前端发出了请求"，但没有任何测试断言：
  - 请求**是否被中间件拒绝**（CSRF/CORS/Host 校验）；
  - 响应**是否真的是 JSON**（静态 fallback 可能返回 HTML+200）；
  - 操作后**后端状态是否真的改变**（git log / 文件内容 / DB）。
- 未知 `/api/*` 路由回退到 index.html。

**真实案例（R5 实测）**
- 旧实现：`static_handler` 对所有未知路径返回 index.html + **200**，前端 axios 把 HTML
  字符串当成功响应——"接口 404 被当成成功"。
- 测试只点按钮不断言状态：写请求被 CSRF 403 时，界面无变化但用例仍绿。

**修复模式**
- API 路由兜底返回 **JSON 404**；缺失静态资源返回 404（不再 200）；
- E2E 挂"三层哨兵"：响应状态码、Content-Type、非 GET 的 CSRF 头；
- 断言**状态变化**（git log/文件内容），而不是"发了请求"。

**必带测试**
- `frontend/tests/api-contract-test.mjs`
- `frontend/tests/e2e-chain-test.mjs`

---

## P8 可用性无度量（能用 ≠ 好用）

**识别信号**
- 测试只断言"元素存在/接口有返回"，没有信息质量指标；
- 用户反馈"看不出改了什么 / 找不到差异"；
- 行尾（CRLF/LF）、空白、整文件重排导致 diff 噪声淹没真实改动。

**真实案例（R5 / 用户实测）**
100 行文件改 1 行，diff 呈现 100 删除 + 100 新增（行尾差异被当成内容变更），
用户无法定位"哪一行的哪些字符"。

**修复模式**
- 定义可断言指标：变更行数、上下文行数、行内高亮覆盖率、冲突块比例
  （见 `docs/engineering/ux-metrics.md`）；
- `git diff --ignore-cr-at-eol` + 算法比较前归一 CRLF；
- 冲突视图按 3-way 公共行对齐，只出真实冲突块。

**必带测试**
- `frontend/tests/diff-quality-test.mjs`

---

## P9 开发/验证脚本绑定单一 OS

**识别信号**
- 脚本依赖 `timeout`（macOS 默认不存在）、`taskkill`/`wmic`、特定路径分隔符；
- CI 只在 windows 跑"平台无关"的门禁；
- 本机通过、macOS/CI 上 `command not found`。

**真实案例（R5）**
`run-verification.sh` 直接调用 GNU `timeout` → macOS 上全部套件 127；
desktop-soak job 只在 windows 上跑。

**修复模式**
- `run_with_timeout` 兼容层（timeout → gtimeout → perl alarm）；
- 平台无关门禁（preflight/ESLint/i18n/brand/bundle/rustfmt）在 win+macos+linux 都跑；
- OS 专属能力（NSIS 安装器）用显式守卫（`HEIMDALL_INSTALLER_E2E=1`），并标注"平台限定"。

**必带测试**
- CI 三平台矩阵；`bash -n` / shellcheck；脚本内 `uname` 分支人工评审。


## 使用方式

1. 设计/实现前扫一遍本表，标注"本次改动可能触发哪些模式"；
2. 每个模式至少有一条对应断言（否则视为未完成）；
3. 逃逸复盘时把新模式追加到本文件（并链接对应测试）。