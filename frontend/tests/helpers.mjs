/**
 * Shared helpers for the Heimdall E2E verification suites.
 *
 * Every suite used to duplicate these small utilities; keeping them in one
 * module removes ~200+ lines of copy-paste. Suites that need a slightly
 * different flavour (e.g. an emoji log prefix, a bigger git buffer) simply
 * re-declare their local variant — the shared versions here are the canonical
 * defaults used by the run-verification.sh suites.
 *
 * All suites still spawn the Playwright browser themselves so that they stay
 * self-contained; these helpers only cover the stateless glue (git, HTTP via
 * page.evaluate, result counting, Windows RSS measurement).
 *
 * Naming convention note (round-4 audit): suites use three patterns that are
 * all run by run-verification.sh — `*-test.mjs` (focused scenario tests),
 * `e2e-*.mjs` (broad Phase-1 flow suites) and `*-harness.mjs` (acceptance
 * harnesses with generated fixtures). They are kept as-is (renaming would
 * break the runner references) and are functionally equivalent.
 *
 * Some acceptance scenarios intentionally appear in more than one suite
 * (e.g. A27 merge --abort in abort-test.mjs and remaining-tests.mjs, A35 in
 * comprehensive-harness.mjs): that is a deliberate natural overlap, each file
 * covers the scenario from a different angle (API-only vs full UI flow).
 */
import { spawnSync } from 'node:child_process';

// ---- browser launch ----------------------------------------------------
/**
 * Launch a Playwright chromium browser with the standard E2E test options
 * (headless chrome channel, no proxy to bypass the local corporate proxy that
 * intercepts 127.0.0.1) and run `fn(page, browser)` inside a try/finally that
 * guarantees `browser.close()` runs even if the suite throws.
 *
 * Why this wrapper exists: 15/19 browser suites had `browser.close()` after
 * the test body without try/finally. Any throw (assertion failure, page
 * timeout, network error) skipped close, leaving a chromium process behind.
 * Over a full run that accumulated into 10+ zombie chrome processes and
 * measurable memory pressure on the host. The try/finally pattern below is
 * the canonical fix; new suites should use `withBrowser` instead of calling
 * `chromium.launch(...)` directly.
 *
 * `options` extends the launch options (channel/headless/args are merged:
 * caller-provided args are appended to the default `--no-proxy-server` +
 * `--proxy-bypass-list=*`).
 *
 * Returns whatever `fn(page, browser)` returns.
 */
export async function withBrowser(fn, options = {}) {
  // Import lazily so suites that don't use the browser (and test environments
  // without playwright installed) don't pay the import cost.
  const { chromium } = await import('playwright');
  const mergedArgs = ['--no-proxy-server', '--proxy-bypass-list=*', ...(options.args || [])];
  const browser = await chromium.launch({
    channel: 'chrome',
    headless: true,
    ...options,
    args: mergedArgs,
  });
  try {
    const page = await browser.newPage();
    return await fn(page, browser);
  } finally {
    await browser.close().catch(() => { /* best effort; suite error already surfaced */ });
  }
}

// ---- shared test port -------------------------------------------------
// Single source of truth for the E2E test port (2652). run-verification.sh,
// the CI workflow and README all reference the same value. Suites may still
// override via HEIMDALL_PORT (env wins), e.g. when the backend was started
// manually on a different port.
//
// 注意：HEIMDALL_PORT 仅控制端口（不影响托盘/浏览器行为）。
// 测试模式（跳过托盘 + 跳过自动打开浏览器）由独立标记 HEIMDALL_TEST=1 控制，
// 由 run-verification.sh/ps1 在启动共享后端实例时设置——本文件不读取该变量。
export const TEST_PORT = Number(process.env.HEIMDALL_PORT || 2652);

// ---- result counting -------------------------------------------------
export function makeReporter() {
  let passed = 0;
  let failed = 0;
  function check(name, cond) {
    if (cond) { passed++; console.log(`  OK ${name}`); }
    else { failed++; console.log(`  FAIL ${name}`); }
  }
  function summary(label) {
    console.log(`\n===== ${label}: ${passed} passed, ${failed} failed =====`);
    return failed > 0 ? 1 : 0;
  }
  return { passed: () => passed, failed: () => failed, check, summary };
}

// ---- git ------------------------------------------------------------
const GIT_MAX_BUFFER = 256 * 1024 * 1024;

/** Run git in `cwd` (defaults to process cwd); returns trimmed stdout. */
export function gitIn(cwd, ...args) {
  const r = spawnSync('git', ['-c', 'core.autocrlf=false', ...args], {
    // windowsHide: 无控制台父进程（CI/PowerShell Start-Job/GUI 子系统）下
    // spawn console 程序 git 会新建可见控制台窗口（标题为 git 所在目录），
    // 显式隐藏避免测试弹窗干扰前台任务（Node 默认 windowsHide:false）。
    cwd, encoding: 'utf8', maxBuffer: GIT_MAX_BUFFER, windowsHide: true,
  });
  if (r.status !== 0) throw new Error(`git in ${cwd}: ${args.join(' ')}: ${(r.stderr || '').slice(0, 300)}`);
  return r.stdout.trim();
}

// ---- HTTP via the page (uses the CSRF token injected as window.__heimdallCsrf)
/**
 * Perform an API call from inside the browser page. Requires the suite to have
 * set `window.__heimdallCsrf` (e.g. from the <meta name="heimdall-csrf"> tag).
 * An explicit `csrf` value overrides the injected token (used by a few suites).
 */
export function pageApi(page, method, ep, body, csrf) {
  return page.evaluate(async ({ m, e, b, t }) => {
    const res = await fetch('/api/' + e, {
      method: m,
      headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': t || window.__heimdallCsrf },
      body: b ? JSON.stringify(b) : undefined,
    });
    const text = await res.text();
    let j = null;
    try { j = JSON.parse(text); } catch (err) { j = { _raw: text }; }
    return { status: res.status, body: j };
  }, { m: method, e: ep, b: body, t: csrf });
}

/** Node-side HTTP helper for self-contained suites (no page required).
 *  Requires a real CSRF token (from the <meta name="heimdall-csrf"> tag): the
 *  backend compares the header against a random per-process token, so a fake
 *  fallback would silently 403 — a missing token is an explicit error instead.
 *  Optional `signal` (e.g. AbortSignal.timeout) is forwarded to fetch so
 *  callers can bound request duration. */
export async function nodeApi(base, method, ep, body, csrf, signal) {
  if (!csrf) {
    throw new Error('nodeApi 需要 CSRF token（从 <meta name="heimdall-csrf"> 获取）');
  }
  const res = await fetch(base + '/api/' + ep, {
    method,
    headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': csrf },
    body: body ? JSON.stringify(body) : undefined,
    signal,
  });
  const text = await res.text();
  let j = null;
  try { j = JSON.parse(text); } catch (err) { j = { _raw: text }; }
  return { status: res.status, body: j };
}

// ---- repo opening through the UI picker ------------------------------
/**
 * Open `p` through the project picker and return the project id.
 *
 * 视图由 store 驱动、未注册 vue-router（审计 D-3），URL 不会变成
 * `#/repo/<id>` —— 不能从 URL 取 id。这里仍走真实 UI 入口（验证入口可用），
 * 再用 `GET /projects` 按路径取 id 返回。
 */
export async function openRepo(page, base, p) {
  // 整页加载回到欢迎页（hash 导航不会切回 WelcomeTab，见审计 D-3）
  await page.goto(base);
  await page.reload();
  await page.waitForSelector('.welcome-btn', { timeout: 10000 });
  await page.locator('.welcome-btn').first().click();
  await page.waitForSelector('.el-dialog', { state: 'visible' });
  await page.waitForTimeout(800);
  await page.locator('input[placeholder="当前路径"]').fill(p);
  await page.waitForTimeout(300);
  await page.click('.el-dialog .toolbar .el-button--primary');
  // 等仓库视图真实渲染（不再靠 URL 判断）
  await page.waitForSelector('.el-tabs__item', { timeout: 15000 }).catch(() => {});
  // 上面整页重载会清空 window.__heimdallCsrf（该变量只存在于 JS 内存），
  // 而多数套件在调用 openRepo **之前**注入过一次。这里重新注入，避免后续
  // pageApi 写请求因缺 CSRF 全部 403（曾导致 reset/merge 等用例集体失败）。
  await injectCsrf(page);
  const projects = await page.evaluate(async () => {
    const r = await fetch('/api/projects');
    return r.ok ? r.json() : [];
  });
  const hit = projects.find((x) => x.path === p);
  return hit ? hit.id : '';
}

/** Extract the repo id from the current page URL. */
export function repoIdFromUrl(url) {
  return url.split('#/repo/')[1]?.split('/')[0] || '';
}

/** Inject the CSRF token from the page <meta> tag into window.__heimdallCsrf. */
export async function injectCsrf(page) {
  const csrfToken = await page.locator('meta[name="heimdall-csrf"]').getAttribute('content') || 'test-token';
  await page.evaluate((t) => { window.__heimdallCsrf = t; }, csrfToken);
}

// ---- API sentinels (M7, R5) -------------------------------------------
/**
 * Install reusable API sentinels on a page (R5 M7: 单点正常 ≠ 串联正常).
 *
 * Returns a live state object:
 *   { responses, failures, missingCsrf }
 * - `responses`: every `/api/` response (method/url/status/content-type)
 * - `failures`: HTML-on-API, 4xx/5xx, request failures
 * - `missingCsrf`: non-GET `/api/` requests without the CSRF header
 *
 * Options:
 * - `allowHtmlPaths`: URL substrings where an HTML response is expected
 *   (e.g. optional probes); default none.
 * - `allowStatuses`: HTTP statuses not treated as failures (e.g. 404 probes).
 */
export function installApiSentinels(page, options = {}) {
  const allowHtmlPaths = options.allowHtmlPaths || []
  const allowStatuses = options.allowStatuses || []
  const state = { responses: [], failures: [], missingCsrf: [] }

  page.on('response', async (res) => {
    const url = res.url()
    if (!url.includes('/api/')) return
    const req = res.request()
    const ctype = String(res.headers()['content-type'] || '')
    const rec = { url, status: res.status(), method: req.method(), ctype }
    state.responses.push(rec)
    if (ctype.includes('text/html') && !allowHtmlPaths.some((p) => url.includes(p))) {
      state.failures.push(`HTML on API: ${rec.method} ${url} → ${rec.status()}`)
    }
    if (res.status() >= 400 && !allowStatuses.includes(res.status())) {
      state.failures.push(`HTTP ${res.status()}: ${rec.method} ${url}`)
    }
    if (req.method() !== 'GET' && !String(req.headers()['x-heimdall-csrf'] || '').trim()) {
      state.missingCsrf.push(`${req.method()} ${url}`)
    }
  })
  page.on('requestfailed', (req) => {
    if (req.url().includes('/api/')) {
      state.failures.push(`requestfailed: ${req.method()} ${req.url()} ${req.failure()?.errorText || ''}`)
    }
  })
  return state
}

// ---- Windows RSS measurement -----------------------------------------
/**
 * Measure RSS (WorkingSet) in KB for a given PID on Windows via tasklist.
 * Returns -1 if the pid is unknown or tasklist fails.
 * Note: `tasklist` is a native Windows executable; on Git-Bash the args must
 * NOT be slash-mangled, so use single-slash /FI + /FO here (unlike git flags).
 */
export function measureRss(pid) {
  if (!pid || pid < 0) return -1;
  // windowsHide: 无控制台父进程下 tasklist 会弹 CMD 窗口（fe32993 修复同类问题）
  const r = spawnSync('tasklist', ['/FI', `PID eq ${pid}`, '/FO', 'LIST'], {
    encoding: 'utf8', windowsHide: true,
  });
  if (r.status !== 0) return -1;
  // tasklist LIST output: "Mem Usage: 11,716 K" (locale may vary slightly).
  const m = r.stdout.match(/Mem(?:ory)? Usage:\s*([\d,.]+)\s*K/i);
  if (!m) return -1;
  return parseInt(m[1].replace(/,/g, ''), 10); // KB
}

// ---- targeted process cleanup ----------------------------------------
/**
 * Kill a single heimdall process by PID.
 *
 * Why not `taskkill /F /IM heimdall.exe`: that kills **every** heimdall.exe on
 * the machine, including the shared backend started by run-verification.sh and
 * backends belonging to other concurrent agent sessions. Suites that use it
 * consequently break each other (and slow the run down by forcing restarts).
 *
 * The `child.kill()` call every suite already makes is a no-op for GUI-subsystem
 * binaries on Windows (no console to receive the signal), hence the PID-targeted
 * taskkill here. Pass `child` when available; `pid` alone is accepted too.
 */
export function killHeimdallPid(childOrPid) {
  if (childOrPid == null) return;
  const pid = typeof childOrPid === 'number' ? childOrPid : childOrPid.pid;
  if (!pid) return;
  try {
    if (process.platform === 'win32') {
      spawnSync('taskkill', ['/F', '/PID', String(pid)], { encoding: 'utf8', windowsHide: true });
    } else {
      try { process.kill(pid, 'SIGKILL'); } catch (_) { /* already gone */ }
    }
  } catch (_) { /* best effort */ }
}

/**
 * Wait until `port` stops answering /api/health (or the timeout expires).
 * Used instead of a fixed `sleep(1s)` after killing a backend.
 */
export async function waitForPortExit(port, timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`http://localhost:${port}/api/health`, {
        signal: AbortSignal.timeout(1000),
      });
      if (!res.ok) return true;
    } catch (_) {
      return true;
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  return false;
}

/** Find a free TCP port starting at `start` (best-effort, for isolated suites). */
export async function findFreePort(start = 4700) {
  const net = await import('node:net');
  for (let p = start; p < start + 200; p++) {
    const free = await new Promise((resolve) => {
      const srv = net.createServer();
      srv.once('error', () => resolve(false));
      srv.once('listening', () => srv.close(() => resolve(true)));
      srv.listen(p, '127.0.0.1');
    });
    if (free) return p;
  }
  throw new Error(`找不到空闲端口（${start}-${start + 200}）`);
}

/**
 * Kill the heimdall process listening on `port` (Windows/macOS/Linux).
 *
 * Used by suites that start the backend with `spawnSync` (no child handle is
 * available after the timeout kills the direct child, which is a no-op for
 * GUI-subsystem binaries). Targeting the port keeps the blast radius to the
 * backend started by this suite instead of every heimdall.exe on the machine.
 *
 * Returns true if a process was found and killed.
 */
export function killHeimdallByPort(port) {
  const pids = new Set();
  if (process.platform === 'win32') {
    const r = spawnSync('netstat', ['-ano', '-p', 'TCP'], { encoding: 'utf8', windowsHide: true });
    if (r.status === 0 && r.stdout) {
      for (const line of r.stdout.split(/\r?\n/)) {
        // "  TCP    127.0.0.1:2652   0.0.0.0:0   LISTENING   12345"
        if (!line.includes(`:${port}`) || !line.includes('LISTENING')) continue;
        const pid = line.trim().split(/\s+/).pop();
        // 不得杀死自身：端口可能正是本测试进程为「端口占用」场景打开的 blocker，
        // 误杀会表现为套件无输出直接退出（v0.3.0 发布实测 port-fallback 静默 exit=1）。
        if (/^\d+$/.test(pid) && pid !== String(process.pid)) pids.add(pid);
      }
    }
    for (const pid of pids) {
      spawnSync('taskkill', ['/F', '/PID', pid], { encoding: 'utf8', windowsHide: true });
    }
  } else {
    const r = spawnSync('lsof', ['-ti', `tcp:${port}`, '-sTCP:LISTEN'], { encoding: 'utf8', windowsHide: true });
    if (r.status === 0 && r.stdout) {
      for (const pid of r.stdout.split(/\s+/)) {
        if (/^\d+$/.test(pid)) {
          try { process.kill(Number(pid), 'SIGKILL'); pids.add(pid); } catch (_) { /* gone */ }
        }
      }
    }
  }
  return pids.size > 0;
}

/**
 * Resolve a project id by its filesystem path via `GET /projects`.
 *
 * 替代 `page.url().split('#/repo/')[1]`：视图由 store 驱动、未注册 vue-router
 * （审计 D-3），URL 不会变化，从 URL 取 id 恒为 undefined。
 */
export async function projectIdByPath(page, p) {
  const projects = await page.evaluate(async () => {
    const r = await fetch('/api/projects');
    return r.ok ? r.json() : [];
  });
  const hit = projects.find((x) => x.path === p);
  if (!hit) throw new Error(`项目未出现在最近列表: ${p}`);
  return hit.id;
}
