# 测试编写规范（E2E/集成测试）

> **目标**：引导 Coding Agent 编写 E2E/集成测试时避免常见弹窗、浏览器、代理陷阱，确保测试不干扰前台任务、可自动化、可重复。
>
> 本规范源于 `test-infra-ui-coverage` change R1 审查（`audit/test-infra-and-ui-coverage-change-audit-r1.md`）——用户观察到测试频繁弹出 CMD 窗口、打开浏览器页签、触发 git credential/login/proxy 弹窗，影响前台任务。

---

## 1. 弹窗问题（CMD 窗口闪现）

### 问题描述
Windows 上，Node.js `spawnSync`/`spawn` 调用控制台程序（git/tasklist/netstat 等）时，若无控制台父进程（CI/PowerShell Start-Job/GUI 子系统），会新建可见控制台窗口（标题为程序所在目录），干扰前台任务。

### 根因
- Node.js 默认 `windowsHide: false`（spawn 新建可见控制台）
- Rust `Command` 默认不加 `CREATE_NO_WINDOW`（OS 不为 GUI 子系统父进程隐式加）

### 规范（必须遵守）

**Node.js 测试代码**：所有 `spawnSync`/`spawn` 调用控制台程序必须设 `windowsHide: true`：
```js
// ✅ 正确
const r = spawnSync('git', ['status'], { encoding: 'utf8', windowsHide: true });
const r = spawnSync('tasklist', ['/FI', 'IMAGENAME eq git.exe'], { encoding: 'utf8', windowsHide: true });

// ❌ 错误（会弹 CMD 窗口）
const r = spawnSync('git', ['status'], { encoding: 'utf8' });
```

**Rust 后端代码**：所有 `Command::new` 调用控制台程序必须加 `CREATE_NO_WINDOW`（0x08000000）：
```rust
// ✅ 正确
const CREATE_NO_WINDOW: u32 = 0x08000000;
cmd.creation_flags(CREATE_NO_WINDOW);

// ❌ 错误（会弹 CMD 窗口）
Command::new("git").arg("log")...
```

### 同类模式扩散排查
新增 `spawn`/`Command::new` 调用时，必须 grep 全仓确认同类调用都设了 `windowsHide: true` / `CREATE_NO_WINDOW`。历史教训：
- `backend/src/process/executor.rs:97` 已设
- `backend/src/main.rs:597` 已设
- `backend/src/api.rs:3361` 已设
- **遗漏案例**：`git4idea-cmd-framework` 新增 `spawn_log_stream` 遗漏 `CREATE_NO_WINDOW`，导致每次 `GET /api/vcslog/:id/commits` 弹 CMD 窗口（见 `audit/git4idea-cmd-framework-change-audit-r1.md` §2）

---

## 2. 浏览器页签问题

### 问题描述
Playwright 测试启动 chromium 浏览器，如果 `headless: false` 或未正确关闭，会打开可见浏览器页签干扰前台任务；测试抛错时 `browser.close()` 未执行（不在 try/finally 内）导致 chromium 进程残留累积。

### 规范（必须遵守）

**1. 必须 headless**：
```js
// ✅ 正确
const browser = await chromium.launch({ channel: 'chrome', headless: true, args: ['--no-proxy-server', '--proxy-bypass-list=*'] });

// ❌ 错误（会打开可见浏览器窗口）
const browser = await chromium.launch({ channel: 'chrome' });
```

**2. browser.close() 必须在 try/finally 内**：
```js
// ✅ 正确（抛错时也关闭）
const browser = await chromium.launch({...});
try {
  const page = await browser.newPage();
  // 测试逻辑
} finally {
  await browser.close().catch(() => {});
}

// ✅ 更优（用 withBrowser 封装，新套件推荐）
import { withBrowser } from './helpers.mjs';
await withBrowser(async (page, browser) => {
  // 测试逻辑
});
```

**3. 移除冗余浏览器启动**：套件如无真实 UI 交互（`.click`/`.fill`/`.press` 等 DOM 操作），改为纯 API 测试（`nodeApi` + 从首页 meta 提取 CSRF token），避免不必要的浏览器开销：
```js
// ✅ 纯 API 套件（无浏览器）
async function getCsrfToken() {
  const res = await fetch(BASE, { signal: AbortSignal.timeout(5000) });
  const html = await res.text();
  const m = html.match(/<meta\s+name="heimdall-csrf"\s+content="([^"]+)"/);
  return m ? m[1] : null;
}
const csrf = await getCsrfToken();
const res = await nodeApi(BASE, 'POST', 'projects', { path: repoPath }, csrf);
```

### 判断「真实 UI 交互」的标准
- 有 `.click()`/`.fill()`/`.press()`/`.type()`/`.check()`/`.select()`/`.hover()`/`.drag()` 等 DOM 操作 → 保留浏览器
- 仅有 `page.evaluate(fetch(...))` 调 API → 改纯 API（用 `nodeApi` 替代）
- 仅有 `page.goto(BASE)` + `page.locator('meta[...]')` 获取 CSRF → 改纯 API（用 `getCsrfToken` 替代）

---

## 3. 代理拦截问题

### 问题描述
本机公司代理会拦截浏览器/Node 对 `127.0.0.1` 的回环访问，导致测试 ECONNREFUSED 或超时。

### 规范（必须遵守）

**1. 访问本地服务用 `localhost`，不用 `127.0.0.1`**：
```js
// ✅ 正确
const BASE = `http://localhost:${TEST_PORT}`;

// ❌ 错误（代理拦截）
const BASE = `http://127.0.0.1:${TEST_PORT}`;
```

**2. 浏览器启动加 `--no-proxy-server` + `--proxy-bypass-list=*`**：
```js
const browser = await chromium.launch({
  channel: 'chrome', headless: true,
  args: ['--no-proxy-server', '--proxy-bypass-list=*'],
});
```

**3. Node fetch 设 NO_PROXY 环境变量**（runner 已设，独立运行时需手动设）：
```bash
NO_PROXY=localhost,127.0.0.1 no_proxy=localhost,127.0.0.1 node tests/x.mjs
```

---

## 4. git credential / login 弹窗

### 问题描述
测试中 git 操作（clone/fetch/push）可能触发 git credential helper 弹窗（要求输入用户名/密码），阻塞测试。

### 规范（必须遵守）

**1. 测试 fixture 用 `file://` 协议的 bare repo**（避免触发网络认证）：
```js
// ✅ 正确（本地 file:// bare repo，无认证）
const bare = path.join(tmpRoot, 'origin.git');
spawnSync('git', ['init', '--bare', bare], { encoding: 'utf8', windowsHide: true });
gitIn(repo, 'remote', 'add', 'origin', bare);

// ❌ 错误（可能触发认证弹窗）
gitIn(repo, 'remote', 'add', 'origin', 'https://github.com/user/repo.git');
```

**2. git config user.email/user.name**（避免 commit 时弹窗要求配置）：
```js
gitIn(repo, 'config', 'user.email', 'test@example.com');
gitIn(repo, 'config', 'user.name', 'Test User');
```

**3. 避免真实网络 git 操作**：测试不应对真实远程仓库做 clone/fetch/push。

---

## 5. 进程残留问题

### 问题描述
测试启动的 chromium/后端进程未正确清理，累积导致内存压力 + 端口占用。

### 规范（必须遵守）

**1. 按端口/PID 杀进程，禁止 `taskkill //IM`**：
```js
// ✅ 正确（按 PID 杀）
spawnSync('taskkill', ['/F', '/PID', String(pid)], { encoding: 'utf8', windowsHide: true });

// ❌ 错误（杀掉所有同名进程，包括其它会话的后端）
spawnSync('taskkill', ['/F', '/IM', 'heimdall.exe'], { encoding: 'utf8' });
```

**2. openProject 必须配对 closeProject**：
```js
// ✅ 正确（open/close 配对）
const id = await openProjectApi(page, repoPath);
try {
  // 测试逻辑
} finally {
  await closeProjectApi(page, id).catch(() => {});
}

// ❌ 错误（open 不 close，watcher 累积）
const id = await openProjectApi(page, repoPath);
// ... 无 closeProject
```

**3. 临时目录用后清理**（Windows EPERM 容错）：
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

## 6. 检查清单（提交测试前必查）

- [ ] 所有 `spawnSync`/`spawn` 设 `windowsHide: true`
- [ ] 浏览器 `headless: true` + `--no-proxy-server` + `--proxy-bypass-list=*`
- [ ] `browser.close()` 在 try/finally 内（或用 `withBrowser` 封装）
- [ ] 无真实 UI 交互的套件改为纯 API（`nodeApi` + `getCsrfToken`）
- [ ] 访问本地服务用 `localhost`，不用 `127.0.0.1`
- [ ] git fixture 用 `file://` bare repo，不用真实远程
- [ ] `openProject` 配对 `closeProject`
- [ ] 杀进程按 PID/端口，不用 `taskkill //IM`
- [ ] `node --check <file>` 语法验证通过
- [ ] 退出码非 0 表示失败（`process.exit(summary(...))`）

---

## 7. 相关文档

- [验证原则](verification-principles.md)——验证必须可自动化、可断言、可重复
- [AGENTS.md 验证执行规范](../AGENTS.md)——测试构建必须用 `VITE_E2E=1`、单实例后端、HEIMDALL_CONFIG_PATH 隔离
- [同类模式扩散排查](same-pattern-sweep.md)——新增 spawn/Command 调用时全仓 grep 确认

---

## 8. 历史教训来源

- `test-infra-ui-coverage` R1 审查：15/19 套件 browser.close 不在 try/finally → chromium 残留
- `git4idea-cmd-framework` R1 审查：`spawn_log_stream` 遗漏 `CREATE_NO_WINDOW` → CMD 窗口闪现
- `ui-framework` 审查：`spawnSync` 未设 `windowsHide` → CMD 窗口闪现
- `blocked-harness`：`taskkill //IM heimdall.exe` 误杀其它会话后端
- `comprehensive-harness`：29 open / 0 close → watcher 累积 29 个项目
