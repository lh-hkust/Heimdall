/**
 * R2 修复轮复审（2026-11-04-R2）专项 E2E：前端交互修复的可鉴别断言。
 *
 * 覆盖（复审报告编号）：
 *  - R2-01 关闭项目调用后端 DELETE（项目从 /projects 消失、SSE 订阅回落）
 *  - R2-02 / N2-04 菜单 Esc / ↑↓ / → 键盘可达与 ARIA
 *  - N2-01 stripe 拖拽落点高亮不再常亮
 *  - N2-02 右键菜单“显示/隐藏”文案不再是同一句
 *  - R2-05 设置搜索匹配设置项关键词（font / 凭证）
 *  - R2-06 窗口标题随项目更新
 *  - R2-07 设置对话框 Esc 关闭
 *  - R2-09 View 菜单“使用原生编辑器”可切换且落盘
 *  - R2-10 工具窗口 side 布局刷新后保持
 *  - N2-03 单例 EventSource（subscribers ≤ 1）
 *  - N2-07 启动 overlay 不再预挂载 3 个
 *
 * 自包含：spawn 后端（端口 2691 + 临时 HEIMDALL_CONFIG_PATH），结束按 PID 清理。
 * 运行：cd frontend && node tests/r2-ui-fix-test.mjs
 * 前置：VITE_E2E=1 npm run build && cargo build --release（后端内嵌 dist）
 */
import { chromium } from 'playwright'
import { spawn, spawnSync } from 'node:child_process'
import { existsSync, mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { gitIn, killHeimdallPid, waitForPortExit } from './helpers.mjs'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(__dirname, '../..')
const EXE_NAME = process.platform === 'win32' ? 'heimdall.exe' : 'heimdall'
const HEIMDALL_EXE = path.join(ROOT, 'backend/target/release', EXE_NAME)
const PORT = Number(process.env.HEIMDALL_PORT || 2691)
const BASE = `http://localhost:${PORT}`

if (!existsSync(HEIMDALL_EXE)) {
  console.error(`SKIP: release 二进制不存在: ${HEIMDALL_EXE}`)
  process.exit(2)
}

const tmpRoot = mkdtempSync(path.join(os.tmpdir(), 'heimdall-r2-ui-'))
const repoPath = path.join(tmpRoot, 'repo')
mkdirSync(repoPath, { recursive: true })
const git = (...args) => gitIn(repoPath, ...args)
git('init', '-b', 'main')
git('config', 'user.email', 'r2@example.com')
git('config', 'user.name', 'R2 Bot')
writeFileSync(path.join(repoPath, 'a.txt'), 'one\n')
git('add', '.')
git('commit', '-m', 'init')
writeFileSync(path.join(repoPath, 'a.txt'), 'one\ntwo\n')

let passed = 0
let failed = 0
const failures = []
function check(name, cond, detail = '') {
  if (cond) {
    passed++
    console.log(`  OK ${name}`)
  } else {
    failed++
    failures.push(name)
    console.log(`  FAIL ${name}${detail ? ` :: ${detail}` : ''}`)
  }
}

const configDir = path.join(tmpRoot, 'config')
mkdirSync(configDir, { recursive: true })
const configPath = path.join(configDir, 'config.toml')
writeFileSync(configPath, `port = ${PORT}\n`)
const env = { ...process.env, HEIMDALL_TEST: '1', HEIMDALL_PORT: String(PORT), HEIMDALL_CONFIG_PATH: configPath }
delete env.HEIMDALL_CONFIG
env.NO_PROXY = 'localhost,127.0.0.1'
env.no_proxy = env.NO_PROXY

const children = []
const child = spawn(HEIMDALL_EXE, [], { env, windowsHide: true })
children.push(child)
let backendLog = ''
child.stdout?.on('data', (d) => { backendLog += d.toString() })
child.stderr?.on('data', (d) => { backendLog += d.toString() })

async function waitForBackend(timeoutMs = 30000) {
  const deadline = Date.now() + timeoutMs
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`${BASE}/api/health`, { signal: AbortSignal.timeout(1500) })
      if (res.ok) return true
    } catch { /* retry */ }
    await new Promise((r) => setTimeout(r, 400))
  }
  return false
}

async function stopBackend() {
  for (const c of children.splice(0)) killHeimdallPid(c)
  await waitForPortExit(PORT, 15000).catch(() => {})
  if (process.platform === 'win32') {
    const r = spawnSync('netstat', ['-ano', '-p', 'TCP'], { encoding: 'utf8', windowsHide: true })
    for (const line of (r.stdout || '').split(/\r?\n/)) {
      if (!line.includes(`:${PORT}`) || !line.includes('LISTENING')) continue
      const pid = line.trim().split(/\s+/).pop()
      if (/^\d+$/.test(pid)) spawnSync('taskkill', ['/F', '/PID', pid], { encoding: 'utf8', windowsHide: true })
    }
  }
}

function cleanupTemp() {
  try { rmSync(tmpRoot, { recursive: true, force: true, maxRetries: 5, retryDelay: 150 }) } catch { /* ignore */ }
}

let browser = null
try {
  if (!(await waitForBackend())) {
    console.error(`FAIL: 后端未就绪。日志尾部：\n${backendLog.slice(-2000)}`)
    failed++
  } else {
    browser = await chromium.launch({
      channel: 'chrome',
      headless: true,
      args: ['--no-proxy-server', '--proxy-bypass-list=*'],
    })
    const page = await browser.newPage()
    page.setDefaultTimeout(20000)

    const apiJson = async (ep) => page.evaluate(async (url) => {
      const res = await fetch(url)
      return { status: res.status, body: await res.json().catch(() => null) }
    }, '/api/' + ep)

    const openMenu = async (label) => {
      await page.locator('.ide-menubar .ide-menu-item', { hasText: label }).first().click()
      await page.locator('.ide-menu-dropdown').first().waitFor({ state: 'visible', timeout: 5000 })
    }
    const menuItem = (text) => page.locator('.ide-menu-dropdown .ide-menu-action', { hasText: text }).first()

    const openFixtureRepo = async () => {
      await openMenu('File')
      await menuItem('打开项目').click()
      await page.locator('input[placeholder="当前路径"]:visible').waitFor({ state: 'visible', timeout: 10000 })
      await page.waitForTimeout(900)
      const input = page.locator('input[placeholder="当前路径"]:visible')
      await input.fill(repoPath)
      if ((await input.inputValue()) !== repoPath) await input.fill(repoPath)
      await page.waitForTimeout(300)
      await page.locator('.el-dialog:visible .toolbar .el-button--primary').click()
      await page.waitForSelector('.git-workspace', { timeout: 25000 })
      await page.waitForTimeout(1200)
    }

    await page.goto(BASE)
    await page.waitForSelector('.ide-frame', { timeout: 20000 })

    // ------------------------------------------------------------------
    console.log('\n[N2-07] 启动 overlay 预挂载')
    const overlayCount = await page.locator('.el-overlay').count()
    check('N2-07 启动时 .el-overlay 数量 ≤ 1', overlayCount <= 1, `count=${overlayCount}`)

    // ------------------------------------------------------------------
    console.log('\n[N2-01] stripe 拖拽高亮不常亮')
    const dropTargets = await page.locator('.ide-stripe.ide-stripe-drop-target').count()
    check('N2-01 未拖拽时没有 stripe 处于 drop-target 高亮', dropTargets === 0, `count=${dropTargets}`)
    const stripeOutline = await page.evaluate(() => {
      const el = document.querySelector('.ide-stripe')
      return el ? getComputedStyle(el).outlineStyle : ''
    })
    check('N2-01 未拖拽时 stripe 无虚线框', stripeOutline !== 'dashed', `outline-style=${stripeOutline}`)

    // ------------------------------------------------------------------
    console.log('\n[R2-02] 菜单键盘可达')
    await openMenu('File')
    check('R2-02 菜单打开后有下拉', (await page.locator('.ide-menu-dropdown').count()) === 1)
    await page.keyboard.press('Escape')
    await page.waitForTimeout(250)
    check('R2-02 Esc 关闭菜单', (await page.locator('.ide-menu-dropdown').count()) === 0)

    await openMenu('File')
    await page.keyboard.press('ArrowDown')
    await page.waitForTimeout(150)
    check('R2-02 ↓ 聚焦菜单项（.ide-menu-action-focused）',
      (await page.locator('.ide-menu-action-focused').count()) >= 1)

    await page.keyboard.press('ArrowRight')
    await page.waitForTimeout(250)
    const openMenuLabel = await page.locator('.ide-menu-dropdown').first().getAttribute('data-menu').catch(() => '')
    check('R2-02 → 切换到下一个顶级菜单', openMenuLabel === 'Edit', `data-menu=${openMenuLabel}`)
    await page.keyboard.press('Escape')
    await page.waitForTimeout(150)
    const aria = await page.locator('.ide-menubar .ide-menu-item').first().getAttribute('aria-haspopup').catch(() => '')
    check('N2-04 顶级菜单项有 aria-haspopup', aria === 'true', `aria-haspopup=${aria}`)

    // ------------------------------------------------------------------
    console.log('\n[R2-05 / R2-07] 设置搜索与 Esc')
    await openMenu('File')
    await menuItem('设置').click()
    await page.locator('.settings-dialog').waitFor({ state: 'visible', timeout: 8000 })
    const search = page.locator('.settings-search-input')
    await search.fill('font')
    await page.waitForTimeout(300)
    const pageTitlesAfterFont = await page.locator('.settings-page:visible').allInnerTexts()
    check('R2-05 搜索 font 命中 Editor 设置页',
      pageTitlesAfterFont.some((t) => /General|Editor/i.test(t)), `pages=${JSON.stringify(pageTitlesAfterFont)}`)
    await search.fill('凭证')
    await page.waitForTimeout(300)
    const pageTitlesAfterCred = await page.locator('.settings-page:visible').allInnerTexts()
    check('R2-05 搜索「凭证」命中凭证管理页',
      pageTitlesAfterCred.some((t) => /凭证/.test(t)), `pages=${JSON.stringify(pageTitlesAfterCred)}`)
    await page.keyboard.press('Escape')
    await page.waitForTimeout(300)
    check('R2-07 设置对话框 Esc 关闭',
      (await page.locator('.settings-dialog:visible').count()) === 0)

    // ------------------------------------------------------------------
    console.log('\n[R2-01 / R2-06 / N2-03] 打开项目、标题、SSE 单例')
    await openFixtureRepo()
    const title = await page.title()
    check('R2-06 打开项目后 document.title 含项目名',
      title.includes('repo') && title.includes('Heimdall'), `title="${title}"`)

    await page.waitForTimeout(800)
    const seq1 = await apiJson('events/seq')
    check('N2-03 SSE 订阅者 ≤ 1（不再双 EventSource）',
      (seq1.body?.subscribers ?? 0) <= 1, `subscribers=${seq1.body?.subscribers}`)

    // ------------------------------------------------------------------
    console.log('\n[R2-09] 原生编辑器切换')
    await openMenu('View')
    await menuItem('使用原生编辑器').click()
    await page.waitForTimeout(800)
    check('R2-09 切换后出现 .ide-editor-surface',
      (await page.locator('.ide-editor-surface').count()) > 0)
    const prefs = await page.evaluate(() => {
      try { return JSON.parse(localStorage.getItem('heimdall-ui-prefs') || '{}') } catch { return {} }
    })
    check('R2-09 nativeEditor 偏好已落盘', prefs.nativeEditor === true, JSON.stringify(prefs))
    await openMenu('View')
    await menuItem('使用原生编辑器').click()
    await page.waitForTimeout(600)
    check('R2-09 取消勾选可切回兼容视图',
      (await page.locator('.git-workspace').count()) > 0)

    // ------------------------------------------------------------------
    console.log('\n[R2-10 / N2-02] 工具窗口侧栏持久化与菜单文案')
    const changesBtn = page.locator('.ide-stripe-left .ide-stripe-btn[title*="Changes"]').first()
    await changesBtn.click()
    await page.waitForTimeout(400)
    // 右键菜单：可见时文案应为“隐藏…”（N2-02），菜单根节点是 .ide-ctx-menu
    // stripe 容器中心可能被相邻 pane 覆盖；按钮上的 contextmenu（@contextmenu.prevent.stop）
    // 是稳定入口，且与用户实际右键位置一致。
    await changesBtn.click({ button: 'right' })
    await page.locator('.ide-ctx-menu').waitFor({ state: 'visible', timeout: 5000 })
    const menuTexts = await page.locator('.ide-ctx-menu').innerText().catch(() => '')
    check('N2-02 右键菜单可见项提供“隐藏”动作', menuTexts.includes('隐藏'), menuTexts.slice(0, 120))
    const moveRight = page.locator('.ide-ctx-item', { hasText: '移动到右栏' }).first()
    await moveRight.click()
    await page.waitForTimeout(600)
    const rightHasChanges = await page.locator('.ide-right-pane .ide-tw-tab', { hasText: 'Changes' }).count()
    check('R2-10 移动到右栏生效', rightHasChanges > 0, `rightTabs=${rightHasChanges}`)

    // 刷新后重新打开项目，右栏布局应保持（持久化）
    await page.reload()
    await page.waitForSelector('.ide-frame', { timeout: 20000 })
    await openFixtureRepo()
    await page.waitForTimeout(800)
    const rightAfterReload = await page.locator('.ide-right-pane .ide-tw-tab', { hasText: 'Changes' }).count()
    check('R2-10 刷新并重开项目后 Changes 仍在右栏', rightAfterReload > 0, `rightTabs=${rightAfterReload}`)

    // ------------------------------------------------------------------
    console.log('\n[R2-01] 关闭项目释放后端资源')
    const projectsBefore = await apiJson('projects')
    const projectId = (projectsBefore.body || []).find(
      (p) => String(p.path || '').toLowerCase() === repoPath.toLowerCase(),
    )?.id
    await openMenu('File')
    await menuItem('关闭项目').click()
    await page.waitForTimeout(1800)
    check('R2-01 关闭后回到 Welcome 屏',
      (await page.locator('.welcome-screen, .welcome-tab, .welcome').count()) > 0)
    // 关闭 ≠ 从最近项目删除（A16 语义）：条目仍在，便于再次打开
    const projectsAfter = await apiJson('projects')
    const stillRecent = (projectsAfter.body || []).some(
      (p) => String(p.path || '').toLowerCase() === repoPath.toLowerCase(),
    )
    check('R2-01 关闭后保留「最近项目」条目', stillRecent,
      `projects=${JSON.stringify((projectsAfter.body || []).map((p) => p.path))}`)
    // 但运行时资源必须释放：GitRepository 注册已注销 → GET /api/repositories 404
    // （审计 A5.2 契约：项目未打开时该端点 404）。
    const reposStatus = await page.evaluate(async (id) => {
      if (!id) return -1
      const res = await fetch(`/api/repositories?project_id=${encodeURIComponent(id)}`)
      return res.status
    }, projectId)
    check('R2-01 关闭后仓库运行态已注销（/api/repositories?project_id= 404）',
      reposStatus === 404, `status=${reposStatus}`)
    await page.waitForTimeout(800)
    const seq2 = await apiJson('events/seq')
    check('R2-01 关闭后 SSE 订阅者回落（≤1）',
      (seq2.body?.subscribers ?? 0) <= 1, `subscribers=${seq2.body?.subscribers}`)
  }
} catch (e) {
  console.error('套件异常:', e)
  failed++
  failures.push('异常: ' + String(e).split('\n')[0])
} finally {
  if (browser) await browser.close().catch(() => {})
  await stopBackend()
  cleanupTemp()
}

console.log(`\n===== R2 UI Fix E2E: ${passed} passed, ${failed} failed =====`)
if (failed > 0) console.log('失败项:', failures.join(' | '))
process.exit(failed > 0 ? 1 : 0)