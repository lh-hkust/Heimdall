# R4 发行实测缺陷修复验证报告

> 审计报告：`audit/2026-11-06-R4-发行实测缺陷深度排查.md`
> 分支：`feature/r4-release-defects`（worktree `.worktrees/r4-fixes`，基线 `feature/git-core@bc9ccc6`）
> 验证日期：2026-11-06（Windows 11 / Git 2.56 / Node 25 / Chrome headless）

## 1. P0 修复

### P0-1 桌面模式 130s 强制退出

- 根因：`timeout(130s, serve_fut)` 包住了整个 server 生命周期。
- 修复：`serve_fut` 不再被 timeout 包裹；只有 shutdown 信号到达后，才在 shutdown future 内启动 `HEIMDALL_SHUTDOWN_GRACE_SECS`（默认 130s，可配置 1–3600）兜底定时器。
- 证据：桌面模式（非 `HEIMDALL_TEST`）+ `HEIMDALL_SHUTDOWN_GRACE_SECS=2`，等待 6s 后 `/api/health` 仍 200、进程存活。
- 回归：`tray-smoke-test.mjs` 原先把 130s 自杀当正确实现静态断言，已改为断言“不再全局超时 + grace 仅在 shutdown 后生效”。

### P0-2 项目选择器懒挂载后不初始化

- 根因：`v-if` 使组件在 `modelValue=true` 时挂载，Element Plus 的 `@open` 不再触发；`onMounted` 导入未使用。
- 修复：`onMounted(init)`；保留 `@open` 刷新；新增 `loading/loadError` 显式状态（`data-testid="folder-picker-error"`），失败不再只有 toast。
- 证据：Ctrl+O 打开选择器后 `/api/fs/drives` >0、`/api/fs/browse` >0、目录行 >0、无错误横幅。

### P0-3 CSRF 跨进程轮换导致旧页面全站 403

- 根因：token 每进程随机，后端重启（正常事件）后旧页面 token 永久失效，前端无恢复。
- 修复：
  1. 后端 token 持久化到 `<config_dir>/.csrf-token`（32 位随机、Unix 0600、原子写），重启复用；
  2. 前端 403 + CSRF 时自动刷新页面一次（`sessionStorage` 防循环）；
  3. 新增全局离线横幅（见 P2-1）。
- 证据：桌面实例 A 取 token → 杀进程 → 同配置启动 B：token 相同；旧页面用 token A `POST /api/projects` 非 403。

### P0-4 覆盖安装失败/静默升级卡死

- 修复（`installer/heimdall.nsi`）：
  1. 升级前放置 `.heimdall-upgrade` 标记；卸载器识别后**跳过自删 `Uninstall.exe` 与 `RMDir`**，由安装器统一清理；
  2. 正常卸载不再显式 `Delete` 运行中的 `Uninstall.exe`（NSIS 退出自删）；
  3. 静默升级先 `taskkill /F /IM heimdall.exe`，避免文件占用/版本混杂；
  4. 所有失败 MessageBox 在 `${Silent}` 下改为 `DetailPrint + SetErrorLevel 2`，不再阻塞；
  5. 清理改用 `RMDir /r /REBOOTOK`，失败仅记录。
- 证据（真实静默安装/升级/卸载，NSIS 3.x makensis 编译 2.57MB 安装包）：
  - 干净安装 `/S /D=D:\Temp\hm-r4-install` → exit 0；
  - 启动旧实例（health 200）后再次 `/S` 覆盖安装 → exit 0、旧实例被停止、无 `.heimdall-upgrade` 残留；
  - `/S _?=` 卸载 → exit 0、无模态窗口、应用文件删除，仅留 NSIS 自删中的 `Uninstall.exe`。
- 说明：本次沙箱测试最初误用了真实安装注册表（`D:\Tools\Heimdall`），旧卸载器删除了用户已安装的 `heimdall.exe/ico/README`；已用当前构建恢复这三个文件并还原注册表，`D:\Tools\Heimdall` 现可正常使用。后续测试已改为先备份/清空注册表再安装。

## 2. P2/P3 修复

| 项 | 处理 | 证据 |
|---|---|---|
| P2-1 后端失联无 UI 状态 | 新增 `BackendOfflineBanner`：5s 健康探测 + 请求失败事件；显示“后端已断开/重试/刷新”，恢复自动隐藏 | 杀后端 15s 内横幅出现；重启后隐藏 |
| P2-3 测试把缺陷当预期 | tray 断言改写；新增 14 条 R4 运行时断言（P0-1/2/3 + 离线 + 安装器静态） | 3 连跑 14/0 |
| P2-5 品牌/版权 | 关于信息 company/motto 改 Heimdall；`index.html` 标题已是 Heimdall；the project 版权头在 R3 已清零 | `/api/about` 单测更新 |
| 多实例测试隔离 | 新增 `HEIMDALL_ALLOW_MULTI_INSTANCE=1`，避免其它 worktree 的桌面实例占 mutex 导致测试误判 | R4 套件稳定 3 连跑 |
| P3 about 文案 | `Heimdall Project` / `Local-first Git client by Heimdall` | `cargo test brand` |

## 3. 未完全关闭（如实记录）

| 项 | 状态 | 原因 |
|---|---|---|
| P1 110 warnings | ⚠️ | 已修复 crates 的 clippy 真实错误（git-repo/git-changes/git-discovery/git-cmd 的 format/doc/type 等），并清理部分生产警告；后端剩余约 100 条历史 dead_code/unused/style 警告未全量清理，`cargo clippy -D warnings` 仍不绿 |
| P1 CI 触发 | ⚠️ | 未改 `ci.yml` 触发分支（改后因上述 clippy 仍红）；建议 clippy 清零后同时改 push/PR 覆盖 all branches |
| P1 前端 ESLint | ⚠️ | 仓库无 ESLint 依赖/配置；本轮以静态检查 + E2E 覆盖 FolderPicker 回归，未新增 lint 工具链 |
| P1 chunk >500KB | ⚠️ | 未拆包 |
| P2-2 生产/测试端口同一 2652 | ⚠️ | 未改默认端口（涉及单实例探测窗口/文档/安装器迁移）；当前通过独立端口 + 多实例开关隔离测试 |
| P2-4 打包脚本无警告门禁 | ⚠️ | `build-dist` 仍未把 warnings 当失败；安装冒烟为人工/沙箱执行 |
| P0-4 自动化覆盖安装 | ⚠️ | 已手工真实执行并验证；未写入 CI 自动化（需注册表备份/恢复与安装包，风险高） |

## 4. 测试与鉴别力

### 4.1 新套件

`frontend/tests/stage4-release-runtime-test.mjs`（14 断言，**不依赖共享测试后端**，自启桌面模式实例）：

- 桌面模式启动健康检查 → 超过 grace 6s 仍存活（P0-1）；
- 项目选择器请求 drives/browse + 渲染行（P0-2）；
- 杀后端 → 离线横幅；重启同配置 → token 复用 + 旧 token 写非 403 + 横幅隐藏（P0-3/P2-1）；
- 安装器源码静态守卫：upgrade marker、无自删 Uninstall.exe、SetErrorLevel、`RMDir /r /REBOOTOK`（P0-4）。

### 4.2 3 连跑

```
run1: ===== R4 release runtime: 14 passed, 0 failed =====
run2: ===== R4 release runtime: 14 passed, 0 failed =====
run3: ===== R4 release runtime: 14 passed, 0 failed =====
```

### 4.3 受控实验

- 注入“全局 timeout 包住 serve_fut” → **1 条 FAIL / exit=1**（桌面存活断言）；
- 注入“移除 onMounted(init) + 离线横幅永不显示” → **2 条 FAIL / exit=1**（P0-2 两条；横幅缺失导致后续等待超时）。

合计观察到 3 条断言变红、exit=1；还原后重新编译 14/0。

### 4.4 回归

| 套件 | 结果 |
|---|---|
| `stage4-release-runtime-test.mjs` | 14/0 ×3 |
| `r2-i18n-check.mjs` | 7/7 |
| `stage3-r3-regressions-test.mjs` | 15/0 |
| `stage3-remaining-test.mjs` | 36/0 |
| `phase3-e2e-test.mjs` | 71/0 |
| NSIS 编译（tauri makensis 3.x） | 成功，产物 2,569,810 bytes |
| 静默安装/升级/卸载 | exit 0 / 0 / 0，无模态窗口、无 marker 残留 |

## 5. 举一反三（同类型扩散排查）

| 模式 | 排查与修复 |
|---|---|
| 全局超时包住生命周期 | 检查 main.rs 所有 `timeout`；改为仅 shutdown 后 grace；tray 测试改为反向断言 |
| 懒挂载 + 依赖 `@open` | FolderPicker 改 `onMounted`；同时检查其他 `v-if` 弹窗（About/Settings 已用 `v-if` 但无数据加载依赖） |
| 每进程随机状态被当永久 | CSRF token 持久化；检查 instance_id/端口/缓存类状态，避免同上 |
| 静默模式仍弹 MessageBox | 卸载器 data/file 删除失败全部 `${IfNot} ${Silent}` + SetErrorLevel；检查安装器其它 MessageBox |
| 测试断言“缺陷行为” | tray 静态断言改为验证正确语义；新增运行时行为断言而非源码字符串（除安装器静态守卫） |
| 工具链/发行形态未入测 | 新增桌面模式/离线/CSRF/安装器路径；R4 套件不依赖 HEIMDALL_TEST 共享后端 |
| 品牌残留 | 全仓 the project 头 = 0；about company/motto 更新 |

## 6. 变更文件

- 后端：`backend/src/main.rs`（shutdown 语义、多实例开关）、`backend/src/state.rs`（CSRF 持久化）、`backend/src/brand/mod.rs`、若干 clippy 修复（crates/git-repo、git-changes、git-discovery、git-cmd）
- 前端：`FolderPickerModal.vue`、`BackendOfflineBanner.vue`（新）、`api/client.js`、`App.vue`
- 安装器：`installer/heimdall.nsi`
- 测试：`frontend/tests/stage4-release-runtime-test.mjs`（新）、`tray-smoke-test.mjs`
- 脚本：`scripts/run-verification.sh/.ps1`（新增 R4 套件）