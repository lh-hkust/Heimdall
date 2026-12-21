# 测试编写规范（E2E/集成测试）

> **目标**：引导 Coding Agent 编写 E2E/集成测试时避免常见弹窗、浏览器、代理陷阱，确保测试不干扰前台任务、可自动化、可重复。
>
> 本规范源于 `test-infra-ui-coverage` change R1 审查（`audit/test-infra-and-ui-coverage-change-audit-r1.md`）+ 测试规范专项审查（`audit/testing-guidelines-audit.md`）。

---

## 如何使用本文档（分层阅读）

| 层级 | 内容 | 何时读 |
|------|------|--------|
| **第 0 层：核心原则** | 下方 6 条速览 | **每次写测试前必读**（30 秒） |
| **第 1 层：禁止项清单** | 10 条红线 | 写完测试后自查（1 分钟） |
| **第 2 层：细节章节** | §1-§9 逐项展开 | 遇到具体问题再按索引查阅 |
| **第 3 层：检查措施** | pre-commit hook + 检查脚本 | 提交时自动执行（无需手动） |

---

## 第 0 层：核心原则（速览）

1. **测试不得弹窗**：Node `spawnSync`/`spawn` 必须设 `windowsHide: true`；Rust `Command::new` 必须加 `CREATE_NO_WINDOW`（0x08000000）。
2. **浏览器必须 headless + 必须关闭**：`headless: true` + `--no-proxy-server`；`browser.close()` 必须在 try/finally 内（或用 `withBrowser` 封装）。
3. **本地访问用 `localhost` 不用 `127.0.0.1`**：公司代理拦截 `127.0.0.1` 回环。
4. **git fixture 用 `file://` bare repo**：避免触发 git credential / ssh-add / GIT_ASKPASS 弹窗。
5. **openProject 必须配对 closeProject**：避免 watcher 累积。
6. **杀进程按 PID/端口，禁止 `taskkill //IM`**：避免误杀其它会话后端。

---

## 第 1 层：禁止项清单（违反即阻断合并）

### 弹窗类
- ❌ 禁止 `spawnSync`/`spawn` 不设 `windowsHide: true`
- ❌ 禁止 Rust `Command::new` 不加 `CREATE_NO_WINDOW`
- ❌ 禁止 `chromium.launch` 不设 `headless: true`
- ❌ 禁止 `browser.close()` 不在 try/finally 内（或不用 `withBrowser`）

### 代理类
- ❌ 禁止访问本地服务用 `127.0.0.1`（必须用 `localhost`）
- ❌ 禁止浏览器不加 `--no-proxy-server`

### git 类
- ❌ 禁止测试 fixture 用真实远程仓库（必须用 `file://` bare repo）
- ❌ 禁止测试不对 git config user.email/user.name

### 进程类
- ❌ 禁止 `taskkill //IM`（必须按 PID/端口杀）
- ❌ 禁止 `openProject` 不配对 `closeProject`

---

## 第 2 层：细节章节

### §1 弹窗问题（CMD 窗口闪现）

**问题描述**：Windows 上，Node.js `spawnSync`/`spawn` 调用控制台程序（git/tasklist/netstat 等）时，若无控制台父进程（CI/PowerShell Start-Job/GUI 子系统），会新建可见控制台窗口（标题为程序所在目录），干扰前台任务。

**根因**：
- Node.js 默认 `windowsHide: false`（spawn 新建可见控制台）
- Rust `Command` 默认不加 `CREATE_NO_WINDOW`（OS 不为 GUI 子系统父进程隐式加）

**规范**：

Node.js 测试代码——所有 `spawnSync`/`spawn` 必须设 `windowsHide: true`：
```js
// ✅ 正确
const r = spawnSync('git', ['status'], { encoding: 'utf8', windowsHide: true });

// ❌ 错误（会弹 CMD 窗口）
const r = spawnSync('git', ['status'], { encoding: 'utf8' });
```

Rust 后端代码——所有 `Command::new` 必须加 `CREATE_NO_WINDOW`：
```rust
// ✅ 正确
const CREATE_NO_WINDOW: u32 = 0x08000000;
cmd.creation_flags(CREATE_NO_WINDOW);

// ❌ 错误（会弹 CMD 窗口）
Command::new("git").arg("log")...
```

**同类模式扩散排查**：新增 `spawn`/`Command::new` 调用时，必须 grep 全仓确认同类调用都设了 `windowsHide: true` / `CREATE_NO_WINDOW`。历史遗漏案例：`git4idea-cmd-framework` 新增 `spawn_log_stream` 遗漏 `CREATE_NO_WINDOW`，导致每次 `GET /api/vcslog/:id/commits` 弹 CMD 窗口。

---

### §2 浏览器页签问题

**问题描述**：Playwright 测试启动 chromium 浏览器，如果 `headless: false` 或未正确关闭，会打开可见浏览器页签干扰前台任务；测试抛错时 `browser.close()` 未执行（不在 try/finally 内）导致 chromium 进程残留累积。

**规范**：

1. 必须 headless + 代理绕过：
```js
const browser = await chromium.launch({
  channel: 'chrome', headless: true,
  args: ['--no-proxy-server', '--proxy-bypass-list=*'],
});
```

2. `browser.close()` 必须在 try/finally 内（或用 `withBrowser` 封装）：
```js
// ✅ try/finally
const browser = await chromium.launch({...});
try {
  const page = await browser.newPage();
  // 测试逻辑
} finally {
  await browser.close().catch(() => {});
}

// ✅ 更优：withBrowser 封装（新套件推荐）
import { withBrowser } from './helpers.mjs';
await withBrowser(async (page, browser) => {
  // 测试逻辑
});
```

3. 移除冗余浏览器启动：套件如无真实 UI 交互（`.click`/`.fill`/`.press` 等 DOM 操作），改为纯 API 测试（`nodeApi` + 从首页 meta 提取 CSRF token），避免不必要的浏览器开销。

**判断「真实 UI 交互」的标准**：
- 有 `.click()`/`.fill()`/`.press()`/`.type()`/`.check()`/`.select()`/`.hover()`/`.drag()` 等 DOM 操作 → 保留浏览器
- 仅有 `page.evaluate(fetch(...))` 调 API → 改纯 API（用 `nodeApi` 替代）
- 仅有 `page.goto(BASE)` + `page.locator('meta[...]')` 获取 CSRF → 改纯 API（用 `getCsrfToken` 替代）

---

### §3 代理拦截问题

**问题描述**：本机公司代理会拦截浏览器/Node 对 `127.0.0.1` 的回环访问，导致测试 ECONNREFUSED 或超时；代理可能弹出认证窗口要求输入用户名/密码。

**规范**：

1. 访问本地服务用 `localhost`，不用 `127.0.0.1`：
```js
const BASE = `http://localhost:${TEST_PORT}`;  // ✅
// const BASE = `http://127.0.0.1:${TEST_PORT}`;  // ❌ 代理拦截
```

2. 浏览器启动加 `--no-proxy-server` + `--proxy-bypass-list=*`（见 §2）

3. Node fetch 设 `NO_PROXY` 环境变量（runner 已设，独立运行时需手动设）：
```bash
NO_PROXY=localhost,127.0.0.1 no_proxy=localhost,127.0.0.1 node tests/x.mjs
```

4. **proxy 认证弹窗处理**：若代理仍弹出认证窗口，设置 `HTTP_PROXY`/`HTTPS_PROXY` 为空或指向本地无认证代理；测试脚本中 `process.env.HTTP_PROXY = ''` 清除系统代理设置。

---

### §4 git credential / ssh-add / GIT_ASKPASS 弹窗

**问题描述**：测试中 git 操作（clone/fetch/push）可能触发多种认证弹窗：git credential helper 弹窗（用户名/密码）、ssh-add 弹窗（passphrase）、GIT_ASKPASS 弹窗。

**规范**：

1. 测试 fixture 用 `file://` 协议的 bare repo（避免触发网络认证）：
```js
// ✅ 正确（本地 file:// bare repo，无认证）
const bare = path.join(tmpRoot, 'origin.git');
spawnSync('git', ['init', '--bare', bare], { encoding: 'utf8', windowsHide: true });
gitIn(repo, 'remote', 'add', 'origin', bare);

// ❌ 错误（可能触发认证弹窗）
gitIn(repo, 'remote', 'add', 'origin', 'https://github.com/user/repo.git');
```

2. git config user.email/user.name（避免 commit 时弹窗要求配置）：
```js
gitIn(repo, 'config', 'user.email', 'test@example.com');
gitIn(repo, 'config', 'user.name', 'Test User');
```

3. 避免真实网络 git 操作：测试不应对真实远程仓库做 clone/fetch/push。

4. **ssh-add 弹窗规避**：若 git 操作仍触发 ssh-add 弹窗，设置环境变量 `GIT_ASKPASS=''` + `SSH_ASKPASS_REQUIRE=never`：
```js
process.env.GIT_ASKPASS = '';
process.env.SSH_ASKPASS_REQUIRE = 'never';
```

---

### §5 进程残留问题

**问题描述**：测试启动的 chromium/后端进程未正确清理，累积导致内存压力 + 端口占用。

**规范**：

1. 按端口/PID 杀进程，禁止 `taskkill //IM`：
```js
// ✅ 正确（按 PID 杀）
spawnSync('taskkill', ['/F', '/PID', String(pid)], { encoding: 'utf8', windowsHide: true });

// ❌ 错误（杀掉所有同名进程，包括其它会话的后端）
spawnSync('taskkill', ['/F', '/IM', 'heimdall.exe'], { encoding: 'utf8' });
```

2. openProject 必须配对 closeProject：
```js
// ✅ 正确（open/close 配对）
const id = await openProjectApi(page, repoPath);
try {
  // 测试逻辑
} finally {
  await closeProjectApi(page, id).catch(() => {});
}
```

3. **删夹具目录前必须先 `close_project`**（G4 根因条款）：

   套件删除项目夹具目录（`rmSync`/`safeRmSync`）前，必须先 `DELETE /api/projects/:id`
   关闭项目——或保证夹具目录存活到后端进程退出。后端 watcher（`notify::PollWatcher`）
   不因目录消失而停止：不 close 就删，会留下每 500ms 扫描死目录 + 每次落一条 WARN 的
   孤儿监听器，随套件数线性累积成整机后台搅动（2026-12-16/17 两轮全量各累积
   13.5 万/6.4 万条 walkdir WARN、77MB/38MB 日志，是 run-verification 偶发红的根因）。
   后端已加死目录自注销兜底（`WATCHER_ROOT_LIVENESS_INTERVAL_SECS`），但套件仍必须
   显式 close——不得依赖兜底。

   **孤儿清单（2026-12-21 sweep 登记，不强制回改——后端自注销已使历史套件无害）**：
   - 死目录类（rmSync 删夹具根 + 无 DELETE /api/projects/:id，WARN/线程泄漏元凶）：
     `phase3-e2e-test.mjs`（全量日志路径 + 受控实验双证据，71 用例后 57 线程/20s 静置 1,442 条 WARN）
   - 活目录残留类（不删夹具也不 close，每项目 1 个 watcher 轮询到后端退出，静默 CPU/IO）：
     `phase2` 系、`comprehensive-harness.mjs`（29 open / 0 close，§9 已载）
   - 命中 rmSync 但属自带后端/纯静态套件（watcher 随自有后端消亡，不污染共享后端）：
     `e2e-chain-test.mjs`、`ux-error-copy-test.mjs`、`stage4-modal-commit-test.mjs` 等，不计入

4. 临时目录用后清理（Windows EPERM 容错）：
```js
function safeRmSync(target) {
  try {
    rmSync(target, { recursive: true, force: true });
  } catch (e) {
    if (e.code === 'EPERM' || e.code === 'ENOTEMPTY' || e.code === 'EBUSY') {
      // 句柄未及时释放，忽略（OS 后续清理）
    } else { throw e; }
  }
}
```

---

### §6 Windows UAC / 防火墙 / SSL 弹窗

**UAC 弹窗**（用户账户控制）：
- 测试不应触发 UAC（不写注册表、不修改系统目录、不安装服务）
- 若需提权，用 `runas` 预先获取，不在测试中触发

**防火墙弹窗**（Windows 防火墙阻止端口）：
- 测试端口应在 localhost 回环（不触发防火墙弹窗）
- 若触发，用 `netsh advfirewall firewall add rule` 预先添加规则（不在测试中触发）

**SSL 证书弹窗**（自签名证书）：
- 测试用 `http` 不用 `https`
- 若需 https，用 `NODE_TLS_REJECT_UNAUTHORIZED=0` 跳过验证

---

### §7 检查清单（提交测试前必查）

- [ ] 所有 `spawnSync`/`spawn` 设 `windowsHide: true`
- [ ] 浏览器 `headless: true` + `--no-proxy-server` + `--proxy-bypass-list=*`
- [ ] `browser.close()` 在 try/finally 内（或用 `withBrowser` 封装）
- [ ] 无真实 UI 交互的套件改为纯 API（`nodeApi` + `getCsrfToken`）
- [ ] 访问本地服务用 `localhost`，不用 `127.0.0.1`
- [ ] git fixture 用 `file://` bare repo，不用真实远程
- [ ] `openProject` 配对 `closeProject`
- [ ] 删夹具目录前先 `close_project`（或夹具存活到后端退出，见 §5-3）
- [ ] 杀进程按 PID/端口，不用 `taskkill //IM`
- [ ] `node --check <file>` 语法验证通过
- [ ] 退出码非 0 表示失败（`process.exit(summary(...))`）

---

### §8 相关文档

- [验证原则](verification-principles.md)——验证必须可自动化、可断言、可重复
- [AGENTS.md 验证执行规范](../AGENTS.md)——测试构建必须用 `VITE_E2E=1`、单实例后端、HEIMDALL_CONFIG_PATH 隔离（其值必须是 config.toml **文件**路径，非目录：config_dir 取其父目录，传目录会让状态落到该目录的父目录）
- [同类模式扩散排查](same-pattern-sweep.md)——新增 spawn/Command 调用时全仓 grep 确认

---

### §9 历史教训来源

- `test-infra-ui-coverage` R1 审查：15/19 套件 browser.close 不在 try/finally → chromium 残留
- `git4idea-cmd-framework` R1 审查：`spawn_log_stream` 遗漏 `CREATE_NO_WINDOW` → CMD 窗口闪现
- `ui-framework` 审查：`spawnSync` 未设 `windowsHide` → CMD 窗口闪现
- `blocked-harness`：`taskkill //IM heimdall.exe` 误杀其它会话后端
- `comprehensive-harness`：29 open / 0 close → watcher 累积 29 个项目

---

## 第 3 层：检查措施（自动执行）

### pre-commit hook 强制检查

`githooks/pre-commit` 在每次提交时自动检查暂存的 `frontend/tests/*.mjs` + `backend/src/**/*.rs` 文件，违规模式（`spawnSync` 无 `windowsHide` / `Command::new` 无 `CREATE_NO_WINDOW` / `chromium.launch` 无 `headless` / `127.0.0.1` / `taskkill //IM` 等）将阻断提交。

### 手动检查脚本

```bash
# 检查全仓测试规范违规
bash scripts/check-testing-guidelines.sh
```

检查项（grep 违规模式）：
- `spawnSync`/`spawn` 缺 `windowsHide: true`
- `Command::new` 缺 `CREATE_NO_WINDOW`
- `chromium.launch` 缺 `headless: true`
- 访问 `127.0.0.1`（应用 `localhost`）
- `taskkill //IM`（应按 PID/端口杀）
- `chromium.launch` 未用 `withBrowser`（新套件）
