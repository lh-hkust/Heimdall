/**
 * GitHub 集成 UI 接线回归（浏览器）：专治审计中的“实现但未接线”。
 *
 * 断言：
 *  1. 深度链接打开项目后，底部 GitHub 工具窗口可打开并渲染面板；
 *  2. 未登录时面板有登录入口；登录对话框的 **OAuth 分支可见**（W-02 回归：
 *     修复前模板引用未定义变量，OAuth 按钮永不渲染）；
 *  3. 已登录（API 登录）且项目**没有 GitHub 远程**时，空态内出现
 *     「分享到 GitHub」按钮并可打开分享对话框（W-01 回归）。
 *
 * 运行：cd frontend && node tests/github-ui-wiring-test.mjs
 * 依赖：release 二进制 + Playwright（与其它 UI 套件一致，headless + 无代理）。
 */
import { spawn, spawnSync } from 'node:child_process'
import { createServer } from 'node:http'
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { withBrowser, makeReporter, findFreePort, waitForPortExit, killHeimdallPid } from './helpers.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..', '..')
const EXE = process.platform === 'win32'
  ? path.join(ROOT, 'backend', 'target', 'release', 'heimdall.exe')
  : path.join(ROOT, 'backend', 'target', 'release', 'heimdall')

const TOKEN = 'ghp_ui_token'
const CSRF_HEADER = 'X-Heimdall-CSRF'
const reporter = makeReporter()
const summary = reporter.summary
function check(name, ok, detail) {
  reporter.check(name, ok)
  if (!ok && detail) console.log(`       ↳ ${detail}`)
}

function startMock() {
  const server = createServer((req, res) => {
    const url = new URL(req.url, 'http://localhost')
    const send = (code, body) => {
      res.writeHead(code, { 'content-type': 'application/json' })
      res.end(JSON.stringify(body))
    }
    if (url.pathname === '/user') {
      if ((req.headers.authorization || '') !== `Bearer ${TOKEN}`) {
        return send(401, { message: 'Bad credentials' })
      }
      return send(200, { login: 'octocat', id: 1, name: 'Octo', avatar_url: 'x' })
    }
    if (url.pathname === '/rate_limit') {
      return send(200, { resources: { core: { remaining: 100, limit: 5000, reset: 1893456000 } } })
    }
    return send(404, { message: 'no route' })
  })
  return new Promise((resolve) => {
    server.listen(0, 'localhost', () => resolve({ server, port: server.address().port }))
  })
}

const tmp = mkdtempSync(path.join(os.tmpdir(), 'heimdall-github-ui-'))
const cfgDir = path.join(tmp, 'cfg')
const projectDir = path.join(tmp, 'plain')
let child = null
let mock = null
let port = 0

async function waitHealth() {
  for (let i = 0; i < 120; i++) {
    try {
      const r = await fetch(`http://localhost:${port}/api/health`, { signal: AbortSignal.timeout(1200) })
      if (r.ok) return true
    } catch { /* retry */ }
    await new Promise((r) => setTimeout(r, 250))
  }
  return false
}

try {
  mkdirSync(projectDir, { recursive: true })
  writeFileSync(path.join(projectDir, 'a.txt'), 'a\n')
  spawnSync('git', ['init', '-b', 'main'], { cwd: projectDir, windowsHide: true })

  mock = await startMock()
  port = await findFreePort(4930)
  child = spawn(EXE, ['--no-browser'], {
    env: {
      ...process.env,
      HEIMDALL_PORT: String(port),
      HEIMDALL_TEST: '1',
      HEIMDALL_CONFIG_PATH: path.join(cfgDir, 'config.toml'),
      HEIMDALL_GITHUB_API_BASE: `http://localhost:${mock.port}`,
      // 只为让 /github/accounts 返回 oauth_available=true；本用例不真正发起设备码请求。
      HEIMDALL_GITHUB_OAUTH_CLIENT_ID: 'ui-test-client-id',
    },
    windowsHide: true,
    stdio: 'ignore',
  })
  check('后端启动', await waitHealth())

  const base = `http://localhost:${port}/api`
  const csrf = readFileSync(path.join(cfgDir, '.csrf-token'), 'utf8').trim()
  const api = async (method, endpoint, body) => {
    const headers = { 'Content-Type': 'application/json', [CSRF_HEADER]: csrf }
    const res = await fetch(base + endpoint, {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(15000),
    })
    return { status: res.status, json: await res.json().catch(() => null) }
  }

  const opened = await api('POST', '/projects', { path: projectDir })
  const projectId = opened.json?.id
  check('打开项目', !!projectId)

  const accounts0 = await api('GET', '/github/accounts')
  check('OAuth 可用标记为 true（供 UI 分支）', accounts0.json?.oauth_available === true)

  await withBrowser(async (page) => {
    await page.goto(`http://localhost:${port}/#/repo/${projectId}`, { waitUntil: 'domcontentloaded' })
    await page.waitForSelector('.ide-stripe-bottom', { timeout: 20000 })
    // 深链打开项目后 GitHub 工具窗口应已注册（底部 stripe）。
    const stripe = page.locator('.ide-stripe-bottom button[data-window-id="github"]')
    check('GitHub 工具窗口已注册到底部 stripe', (await stripe.count()) === 1)
    // 工具窗口激活状态会持久化到 localStorage：先看是否已展开，避免点击反而收起。
    if (!(await page.locator('[data-testid="github-panel"]').isVisible().catch(() => false))) {
      await stripe.first().click()
    }
    await page.waitForSelector('[data-testid="github-panel"]', { timeout: 15000 })
    check('GitHub 面板渲染', await page.locator('[data-testid="github-panel"]').isVisible())

    // 未登录：登录入口可见 → 打开对话框 → OAuth 分支可见（W-02）。
    const loginBtn = page.locator('[data-testid="github-login-button"]')
    check('未登录时面板显示登录入口', await loginBtn.isVisible())
    await loginBtn.click()
    await page.waitForSelector('[data-testid="github-login-dialog"]', { timeout: 10000 })
    await page.locator('.el-tabs__item').filter({ hasText: 'OAuth' }).click()
    await page.waitForTimeout(300)
    check('OAuth 分支渲染出授权按钮（W-02）',
      await page.locator('[data-testid="github-oauth-start"]').isVisible())
    await page.keyboard.press('Escape')
    await page.waitForTimeout(300)

    // API 登录后刷新：无 GitHub 远程的项目应能看到“分享到 GitHub”（W-01）。
    const login = await api('POST', '/github/accounts/token', { server: 'github.com', token: TOKEN })
    check('API 登录成功', login.status === 200)
    await page.reload({ waitUntil: 'domcontentloaded' })
    await page.waitForSelector('.ide-stripe-bottom', { timeout: 20000 })
    if (!(await page.locator('[data-testid="github-panel"]').isVisible().catch(() => false))) {
      await page.locator('.ide-stripe-bottom button[data-window-id="github"]').first().click()
    }
    await page.waitForSelector('[data-testid="github-panel"]', { timeout: 15000 })
    // 非 GitHub 项目：空态 + 分享入口（等待账户列表加载完成后出现）
    await page.waitForSelector('[data-testid="github-share-from-empty"]', { timeout: 15000 })
    const shareFromEmpty = page.locator('[data-testid="github-share-from-empty"]')
    check('非 GitHub 项目空态提供分享入口（W-01）', await shareFromEmpty.isVisible())
    await shareFromEmpty.click()
    await page.waitForSelector('[data-testid="github-share-name"]', { timeout: 10000 })
    check('分享对话框可打开', await page.locator('[data-testid="github-share-name"]').isVisible())
  })
} catch (e) {
  check('套件执行未抛异常', false, String(e).slice(0, 300))
} finally {
  if (child) killHeimdallPid(child)
  if (mock) mock.server.close()
  if (port) await waitForPortExit(port, 5000).catch(() => {})
  try { rmSync(tmp, { recursive: true, force: true }) } catch { /* ignore */ }
}

process.exit(summary('github-ui-wiring'))