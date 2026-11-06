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

## 使用方式

1. 设计/实现前扫一遍本表，标注"本次改动可能触发哪些模式"；
2. 每个模式至少有一条对应断言（否则视为未完成）；
3. 逃逸复盘时把新模式追加到本文件（并链接对应测试）。