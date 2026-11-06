/**
 * 端到端"串联"测试（R5 交付防线：单点正常 ≠ 链路正常）。
 *
 * 背景：后端接口单测全绿、前端点击也"发出了请求"，但请求可能被 CSRF 中间件 403、
 * 或被静态 fallback 返回 HTML+200——旧测试只看"点了有没有反应"，拦不住这类断链。
 *
 * 本套件在真实浏览器里跑完整链路，并挂三层哨兵：
 *   1. 响应哨兵：/api/* 出现 4xx/5xx 即失败（尤其 403 CSRF）
 *   2. 内容哨兵：/api/* 返回 text/html 即失败（未知路由被 fallback 成页面）
 *   3. 头哨兵：所有非 GET 的 /api 请求必须携带 X-Heimdall-CSRF
 * 同时断言"状态真的变了"：UI 提交后 git log 必须出现该 subject。
 *
 * 运行：cd frontend && node tests/e2e-chain-test.mjs
 */
import { spawn } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { makeReporter, withBrowser, findFreePort, waitForPortExit, killHeimdallPid, gitIn } from './helpers.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..', '..')
const EXE = process.platform === 'win32'
  ? path.join(ROOT, 'backend', 'target', 'release', 'heimdall.exe')
  : path.join(ROOT, 'backend', 'target', 'release', 'heimdall')

const { check, summary } = makeReporter()
const tmp = mkdtempSync(path.join(os.tmpdir(), 'heimdall-chain-'))
const repo = path.join(tmp, 'repo')
const cfgDir = path.join(tmp, 'cfg')
const port = await findFreePort(4820)
let child = null

try {
  const fs = await import('node:fs')
  fs.mkdirSync(repo)
  fs.mkdirSync(cfgDir, { recursive: true })
  gitIn(tmp, 'init', '-q', repo)
  gitIn(repo, 'config', 'user.email', 't@t')
  gitIn(repo, 'config', 'user.name', 't')
  writeFileSync(path.join(repo, 'chain.txt'), 'line1\nline2\nline3\n')
  gitIn(repo, 'add', '.')
  gitIn(repo, 'commit', '-q', '-m', 'init')
  writeFileSync(path.join(repo, 'chain.txt'), 'line1\nline2-changed\nline3\n')

  child = spawn(EXE, ['--no-browser'], {
    env: { ...process.env, HEIMDALL_PORT: String(port), HEIMDALL_TEST: '1', HEIMDALL_CONFIG_PATH: path.join(cfgDir, 'config.toml') },
    windowsHide: true, stdio: 'ignore',
  })
  let up = false
  for (let i = 0; i < 100; i++) {
    try { if ((await fetch(`http://localhost:${port}/api/health`, { signal: AbortSignal.timeout(1200) })).ok) { up = true; break } } catch { /* */ }
    await new Promise((r) => setTimeout(r, 250))
  }
  check('后端启动', up)
  const token = fs.readFileSync(path.join(cfgDir, '.csrf-token'), 'utf8').trim()
  const opened = await (await fetch(`http://localhost:${port}/api/projects`, {
    method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': token },
    body: JSON.stringify({ path: repo }),
  })).json()
  check('项目注册成功', !!opened.id, JSON.stringify(opened).slice(0, 120))

  await withBrowser(async (page) => {
    const apiResponses = []
    const apiFailures = []
    const missingCsrf = []
    page.on('response', async (res) => {
      const url = res.url()
      if (!url.includes('/api/')) return
      const req = res.request()
      const ctype = String(res.headers()['content-type'] || '')
      const rec = { url, status: res.status(), method: req.method(), ctype }
      apiResponses.push(rec)
      if (ctype.includes('text/html')) apiFailures.push(`HTML on API: ${rec.method} ${url} → ${rec.status()}`)
      if (res.status() >= 400) apiFailures.push(`HTTP ${res.status()}: ${rec.method} ${url}`)
      if (req.method() !== 'GET' && !String(req.headers()['x-heimdall-csrf'] || '').trim()) {
        missingCsrf.push(`${req.method()} ${url}`)
      }
    })
    page.on('requestfailed', (req) => {
      if (req.url().includes('/api/')) apiFailures.push(`requestfailed: ${req.method()} ${req.url()} ${req.failure()?.errorText || ''}`)
    })

    await page.goto(`http://localhost:${port}/#/repo/${opened.id}`, { waitUntil: 'domcontentloaded' })
    await page.waitForSelector('.ide-frame', { timeout: 20000 })

    // 1) 读链路：点击变更文件 → diff 请求必须 200 JSON
    await page.waitForSelector('[data-test="change-file"]', { timeout: 20000 })
    await page.locator('[data-test="change-file"]').first().click()
    await page.waitForTimeout(1200)
    const diffReqs = apiResponses.filter((r) => r.url.includes('/diff'))
    check('点击变更文件触发 /diff 请求', diffReqs.length >= 1, `diffReqs=${diffReqs.length}`)
    check('diff 请求返回 JSON 200', diffReqs.every((r) => r.status === 200 && r.ctype.includes('json')),
      JSON.stringify(diffReqs.map((r) => `${r.status} ${r.ctype}`)))

    // 2) 写链路：暂存（页面上下文 fetch，走真实 CSRF 头）+ UI 提交
    await page.evaluate(async (id) => {
      const tok = document.querySelector('meta[name="heimdall-csrf"]')?.getAttribute('content')
      await fetch(`/api/repos/${id}/stage`, {
        method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': tok },
        body: JSON.stringify({ files: ['chain.txt'] }),
      })
    }, opened.id)
    await page.waitForTimeout(800)
    const staged = await page.evaluate(async (id) => {
      const r = await fetch(`/api/repos/${id}/status`)
      const j = await r.json()
      return { status: r.status, staged: (j.staged || []).map((f) => f.path), unstaged: (j.unstaged || []).map((f) => f.path) }
    }, opened.id)
    check("暂存后 status.staged 含 chain.txt", staged.staged.includes("chain.txt"), JSON.stringify(staged))
    // 打开 Changes 工具窗口（状态栏“变更”），否则提交编辑器不可见
    await page.locator('.ide-status-item').filter({ hasText: '变更' }).first().click().catch(() => {})
    await page.waitForTimeout(800)
    // 刷新 store，让 canCommit 反映刚落地的暂存状态
    await page.locator('.changes-panel button:has-text("刷新")').click().catch(() => {})
    await page.waitForTimeout(1200)
    // 等待提交输入启用（staged>0 才可提交）
    await page.waitForSelector("[data-testid=commit-message]:visible", { timeout: 15000 }).catch(() => {})

    const dbg = await page.evaluate(() => ({
      panel: document.querySelectorAll('.changes-panel').length,
      tw: document.querySelectorAll('[data-test=changes-toolwindow]').length,
      msg: document.querySelectorAll('[data-testid=commit-message]').length,
      inputs: document.querySelectorAll('[data-testid=commit-message] input').length,
      statusItems: [...document.querySelectorAll('.ide-status-item')].map((e) => e.innerText.trim()),
      stripes: [...document.querySelectorAll('.ide-stripe')].map((e) => e.innerText.trim()),
    }))
    console.log('[debug-dom]', JSON.stringify(dbg))
    // Element Plus 会把 data-testid 透传到内部 input；直接填该元素
    const msg = `chain commit ${Date.now()}`
    await page.locator('[data-testid="commit-message"]:visible').fill(msg)
    await page.locator('[data-testid="commit-submit"]:visible').click()
    await page.waitForTimeout(2500)

    // 3) 状态断言：git log 必须出现该提交（否则就是"界面成功、后端没变"）
    const log = gitIn(repo, 'log', '-1', '--format=%s')
    check('UI 提交后 git log 出现该提交（状态真的变了）', log.includes(msg), `log=${log}`)

    // 4) 哨兵断言
    const commitReqs = apiResponses.filter((r) => r.url.includes('/commit') && r.method === 'POST')
    check('提交经由 POST /commit（不是前端假成功）', commitReqs.length >= 1, `commitReqs=${commitReqs.length}`)
    check('无 4xx/5xx、无 HTML-on-API、无请求失败', apiFailures.length === 0, apiFailures.slice(0, 5).join(' | '))
    check('所有非 GET 的 /api 请求都带 CSRF 头', missingCsrf.length === 0, missingCsrf.slice(0, 5).join(' | '))
  })
} catch (e) {
  console.error('[debug]', String(e).slice(0, 400))
  check('套件执行未抛异常', false, String(e).slice(0, 200))
} finally {
  killHeimdallPid(child)
  await waitForPortExit(port, 10000)
  try { rmSync(tmp, { recursive: true, force: true }) } catch { /* ignore */ }
}

process.exit(summary('e2e-chain'))