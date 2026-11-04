/**
 * UI 框架与桌面交互专项修复的 E2E 验证套件（审计 2026-11-04-01 / 2026-11-04-总览）。
 *
 * 覆盖本次修复的三条**有鉴别力**主线（回退修复必须变红）：
 *  A. R2 Element Plus 暗色桥接：暗色下 `.el-dialog` 背景非白、`--el-bg-color` 非 #fff
 *  B. R3 底部工具窗几何：底部 stripe 占满整行且贴在视口底部（旧实现 8×28px 在右上角）
 *  C. R1 菜单/Action：未实现项点击有「尚未实现」可见反馈且菜单关闭；禁用项给出原因
 * 另外覆盖：changes 工具窗真实内容、设置单一真值源、View 菜单勾选与开关、
 * Alt+1 快捷键、状态栏可点击、底部 resizer 可拖动、右栏 resizer 存在。
 *
 * 自包含：自己 spawn 后端（独立端口 2682 + 临时 HEIMDALL_CONFIG_PATH + HEIMDALL_TEST=1），
 * 不与 run-verification.sh 的 2652 共享实例竞争；结束时按 PID 清理，不残留进程。
 *
 * 运行：cd frontend && node tests/audit-ui-fix-test.mjs
 * 前置：npm run build + cargo build --release（后端内嵌 dist）
 */
import { chromium } from 'playwright'
import { spawn, spawnSync } from 'node:child_process'
import { existsSync, mkdtempSync, rmSync, writeFileSync, mkdirSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { gitIn, killHeimdallPid, waitForPortExit } from './helpers.mjs'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(__dirname, '../..')
const EXE_NAME = process.platform === 'win32' ? 'heimdall.exe' : 'heimdall'
const HEIMDALL_EXE = path.join(ROOT, 'backend/target/release', EXE_NAME)
// 审计自测端口：2682（禁止使用 2652——那是 run-verification 的共享实例）
const PORT = Number(process.env.HEIMDALL_PORT || 2682)
const BASE = `http://localhost:${PORT}`

if (!existsSync(HEIMDALL_EXE)) {
  console.error(`SKIP: release 二进制不存在: ${HEIMDALL_EXE}`)
  console.error('请先 `cd frontend && npm run build`，再 `cargo build --release --manifest-path backend/Cargo.toml`。')
  process.exit(2)
}

// ---- fixture 仓库 ----
const tmpRoot = mkdtempSync(path.join(os.tmpdir(), 'heimdall-audit-ui-'))
const repoPath = path.join(tmpRoot, 'repo')
mkdirSync(repoPath, { recursive: true })
function git(...args) {
  return gitIn(repoPath, ...args)
}
git('init', '-b', 'main')
git('config', 'user.email', 'audit@example.com')
git('config', 'user.name', 'Audit Bot')
writeFileSync(path.join(repoPath, 'file1.txt'), 'line1\nline2\nline3\n')
git('add', '.')
git('commit', '-m', 'initial commit')
writeFileSync(path.join(repoPath, 'file1.txt'), 'line1\nline2\nline3\nline4\n')

// ---- 结果统计 ----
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

// ---- 启动隔离后端 ----
const configDir = path.join(tmpRoot, 'config')
mkdirSync(configDir, { recursive: true })
const configPath = path.join(configDir, 'config.toml')
writeFileSync(configPath, `port = ${PORT}\n`)

const env = { ...process.env, HEIMDALL_TEST: '1', HEIMDALL_PORT: String(PORT), HEIMDALL_CONFIG_PATH: configPath }
delete env.HEIMDALL_CONFIG
// 代理绕过：公司代理会拦截回环访问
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

function cleanupTemp() {
  try { rmSync(tmpRoot, { recursive: true, force: true }) } catch { /* ignore */ }
}

async function stopBackend() {
  for (const c of children.splice(0)) killHeimdallPid(c)
  await waitForPortExit(PORT, 15000).catch(() => {})
  // 兜底：按端口清理（仅本套件端口）
  if (process.platform === 'win32') {
    const r = spawnSync('netstat', ['-ano', '-p', 'TCP'], { encoding: 'utf8', windowsHide: true })
    if (r.status === 0 && r.stdout) {
      for (const line of r.stdout.split(/\r?\n/)) {
        if (!line.includes(`:${PORT}`) || !line.includes('LISTENING')) continue
        const pid = line.trim().split(/\s+/).pop()
        if (/^\d+$/.test(pid)) {
          spawnSync('taskkill', ['/F', '/PID', pid], { encoding: 'utf8', windowsHide: true })
        }
      }
    }
  }
}

// =====================================================================
// 主流程
// =====================================================================
let browser = null
try {
  if (!(await waitForBackend())) {
    console.error(`FAIL: 后端未在 ${BASE} 就绪。日志尾部：\n${backendLog.slice(-2000)}`)
    failed++
  } else {
    browser = await chromium.launch({
      channel: 'chrome',
      headless: true,
      args: ['--no-proxy-server', '--proxy-bypass-list=*'],
    })
    const page = await browser.newPage()
    // 记录 /status 请求时间戳：E4 用来断言“写入后确实发生了一次状态刷新”，
    // 避免只看 DOM 文本造成的假绿（旧空壳/陈旧快照下也可能因其它路径恰好出现）。
    const statusReqs = []
    page.on('request', (r) => { const u = r.url(); if (u.includes('/status')) statusReqs.push(Date.now()) })
    page.setDefaultTimeout(20000)

    const csrfToken = async () => {
      const meta = page.locator('meta[name="heimdall-csrf"]')
      return (await meta.getAttribute('content')) || ''
    }

    const putGeneralSettings = async (body) => {
      const token = await csrfToken()
      return page.evaluate(async ({ b, t }) => {
        const res = await fetch('/api/settings/general', {
          method: 'PUT',
          headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': t },
          body: JSON.stringify(b),
        })
        return res.status
      }, { b: body, t: token })
    }

    const lastToastText = async () => {
      const toast = page.locator('.el-message').last()
      await toast.waitFor({ state: 'visible', timeout: 5000 }).catch(() => {})
      return (await toast.innerText().catch(() => '')) || ''
    }

    const openMenu = async (label) => {
      await page.locator('.ide-menubar .ide-menu-item', { hasText: label }).first().click()
      await page.locator('.ide-menu-dropdown').first().waitFor({ state: 'visible', timeout: 5000 })
    }

    const menuItem = (text) => page.locator('.ide-menu-dropdown .ide-menu-action', { hasText: text }).first()

    await page.goto(BASE)
    await page.waitForSelector('.ide-frame', { timeout: 20000 })

    // =================================================================
    // A. 暗色主题桥接（R2 P1）
    // =================================================================
    console.log('\n[A] Element Plus 暗色桥接')
    await page.locator('.ide-tb-btn[title="切换主题"]').click()
    await page.waitForTimeout(300)

    const htmlState = await page.evaluate(() => ({
      cls: document.documentElement.className,
      theme: document.documentElement.dataset.theme,
    }))
    check('A1 切到 dark 后 html.dark 存在（Element Plus 暗色开关）',
      String(htmlState.cls).split(/\s+/).includes('dark') && htmlState.theme === 'dark',
      `class="${htmlState.cls}" theme="${htmlState.theme}"`)

    const elBg = await page.evaluate(() =>
      getComputedStyle(document.documentElement).getPropertyValue('--el-bg-color').trim())
    check('A2 暗色下 --el-bg-color 不再是 #fff', !!elBg && !/^#fff(fff)?$/i.test(elBg), `--el-bg-color="${elBg}"`)

    // 通过注册表菜单打开「打开项目」对话框（顺带验证菜单接线 + 点击后关闭）
    await openMenu('File')
    await menuItem('打开项目').click()
    await page.waitForTimeout(600)
    check('A3 菜单项点击后菜单关闭（冒泡修复）',
      (await page.locator('.ide-menu-dropdown').count()) === 0,
      `dropdown count=${await page.locator('.ide-menu-dropdown').count()}`)

    await page.locator('.el-dialog:visible').first().waitFor({ state: 'visible', timeout: 10000 })
    const dialogBg = await page.evaluate(() => {
      const el = document.querySelector('.el-dialog')
      if (!el) return ''
      return getComputedStyle(el).backgroundColor || ''
    })
    const rgb = (dialogBg.match(/\d+/g) || []).map(Number)
    const luminance = rgb.length >= 3 ? (rgb[0] + rgb[1] + rgb[2]) / 3 : 255
    check('A4 暗色下 .el-dialog 背景非白色（亮度 < 128）',
      rgb.length >= 3 && !(rgb[0] === 255 && rgb[1] === 255 && rgb[2] === 255) && luminance < 128,
      `backgroundColor="${dialogBg}"`)

    // 关闭对话框，回到干净状态
    await page.keyboard.press('Escape')
    await page.waitForTimeout(400)

    // =================================================================
    // C. Action 注册表：未实现反馈 + 禁用原因（R1 P1）
    // =================================================================
    console.log('\n[C] Action 注册表：未实现/禁用反馈')
    await openMenu('Navigate')
    await menuItem('最近文件').click()
    const unimplementedToast = await lastToastText()
    check('C1 未实现菜单项给出「尚未实现」可见反馈',
      unimplementedToast.includes('尚未实现'), `toast="${unimplementedToast}"`)
    check('C2 未实现菜单项点击后菜单也关闭',
      (await page.locator('.ide-menu-dropdown').count()) === 0)

    await page.waitForTimeout(2600) // 等上一条 toast 消失，避免串味
    await openMenu('Git')
    const disabledClass = await menuItem('提交').getAttribute('class').catch(() => '')
    check('C3 无仓库时 Git 菜单项为禁用态（视觉灰显）',
      String(disabledClass).includes('ide-menu-action-disabled'), `class="${disabledClass}"`)
    // 禁用项带 aria-disabled（语义禁用）；真实鼠标仍可点击 → 给出不可用原因。
    // Playwright 对 aria-disabled 元素默认拒绝点击，这里用 force 模拟真实点击。
    await menuItem('提交').click({ force: true })
    const disabledToast = await lastToastText()
    check('C4 禁用项点击给出不可用原因（不静默）',
      disabledToast.includes('需要先打开 Git 仓库') || disabledToast.includes('仓库'),
      `toast="${disabledToast}"`)
    await page.waitForTimeout(2600)

    // =================================================================
    // D. 设置单一真值源（P1）：后端 false → 启动即生效（底部工具窗注册）
    // =================================================================
    console.log('\n[D] 设置单一真值源 + 底部工具窗注册')
    const putStatus = await putGeneralSettings({ vcslog_show_in_editor: false })
    check('D0 PUT /api/settings/general 返回 200', putStatus === 200, `status=${putStatus}`)
    await page.goto(BASE)
    await page.waitForSelector('.ide-frame', { timeout: 20000 })

    // 经 File → 打开项目 打开 fixture 仓库
    await openMenu('File')
    await menuItem('打开项目').click()
    await page.locator('input[placeholder="当前路径"]:visible').waitFor({ state: 'visible', timeout: 10000 })
    // 等 FolderPickerModal 的 @open=init() 完成（它会回填 currentPath=驱动器根目录，
    // 过早 fill 会被 init 覆盖成根目录，导致打开的是 C:/ 而不是 fixture 仓库）
    await page.waitForTimeout(900)
    const pathInput = page.locator('input[placeholder="当前路径"]:visible')
    await pathInput.fill(repoPath)
    if ((await pathInput.inputValue()) !== repoPath) {
      await pathInput.fill(repoPath)
    }
    check('D0b 项目路径选择器已填入 fixture 路径',
      (await pathInput.inputValue()) === repoPath, `value="${await pathInput.inputValue()}"`)
    await page.waitForTimeout(300)
    await page.locator('.el-dialog:visible .toolbar .el-button--primary').click()
    await page.waitForSelector('.git-workspace', { timeout: 25000 })
    await page.waitForSelector('.repo-view', { state: 'attached', timeout: 25000 })
    await page.waitForTimeout(1200)

    const bottomBtnCount = await page.locator('.ide-stripe-bottom .ide-stripe-btn').count()
    check('D1 后端 vcslog_show_in_editor=false 在启动即生效（底部 VCS Log 已注册）',
      bottomBtnCount >= 1, `bottom stripe buttons=${bottomBtnCount}`)

    // =================================================================
    // B. 底部工具窗几何（R3 P1：旧实现 8×28px 在右上角）
    // =================================================================
    console.log('\n[B] 底部工具窗几何')
    await page.locator('.ide-stripe-bottom .ide-stripe-btn').first().click()
    await page.waitForTimeout(600)

    const dims = await page.evaluate(() => {
      const rect = (sel) => {
        const el = document.querySelector(sel)
        if (!el) return null
        const r = el.getBoundingClientRect()
        return { x: r.x, y: r.y, w: r.width, h: r.height }
      }
      return {
        vw: window.innerWidth,
        vh: window.innerHeight,
        stripe: rect('.ide-stripe-bottom'),
        pane: rect('.ide-bottom-pane'),
        status: rect('.ide-statusbar'),
      }
    })

    check('B1 底部 stripe 存在且有几何', !!dims.stripe, JSON.stringify(dims.stripe))
    check('B2 底部 stripe 占满整行（宽度 > 80% 视口，旧实现 8px）',
      !!dims.stripe && dims.stripe.w > dims.vw * 0.8, `width=${dims.stripe?.w} vw=${dims.vw}`)
    const expectedStripeBottom = dims.vh - (dims.status?.h || 0)
    check('B3 底部 stripe 贴在视口底部（y≈vh-状态栏高）',
      !!dims.stripe && Math.abs((dims.stripe.y + dims.stripe.h) - expectedStripeBottom) < 6,
      `stripeBottom=${dims.stripe ? dims.stripe.y + dims.stripe.h : 'n/a'} expected=${expectedStripeBottom}`)
    check('B4 底部工具窗在 stripe 正上方且整行宽',
      !!dims.pane && !!dims.stripe &&
      Math.abs((dims.pane.y + dims.pane.h) - dims.stripe.y) < 6 &&
      dims.pane.w > dims.vw * 0.8,
      `pane=${JSON.stringify(dims.pane)}`)
    check('B5 底部工具窗高度约为设置值 200px',
      !!dims.pane && Math.abs(dims.pane.h - 200) < 12, `height=${dims.pane?.h}`)

    // 底部 resizer 可拖动（拖高 60px）
    const resizer = page.locator('.ide-bottom-pane .ide-resizer-v').first()
    check('B6 底部 resizer 存在', (await resizer.count()) > 0)
    if ((await resizer.count()) > 0) {
      const box = await resizer.boundingBox()
      if (box) {
        await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
        await page.mouse.down()
        await page.mouse.move(box.x + box.width / 2, box.y - 60, { steps: 6 })
        await page.mouse.up()
        await page.waitForTimeout(300)
        const afterH = await page.evaluate(() => document.querySelector('.ide-bottom-pane')?.getBoundingClientRect().height || 0)
        check('B7 拖动底部 resizer 后高度增大（>= 40px）', afterH >= 240, `height=${afterH}`)
      } else {
        check('B7 拖动底部 resizer 后高度增大（>= 40px）', false, 'resizer 无几何')
      }
    }

    check('B8 右栏 resizer 存在（审计：右栏原无 resizer）',
      (await page.locator('.ide-right-pane .ide-resizer-h').count()) > 0)

    // =================================================================
    // E. changes 工具窗真实内容（R3 P1：旧为空壳）
    // =================================================================
    console.log('\n[E] changes 工具窗内容')
    await page.locator('.ide-stripe-left .ide-stripe-btn[title*="Changes"]').first().click()
    check('E1 changes 工具窗不再是空壳（有真实内容组件）',
      (await page.locator('.ide-tw-content [data-test="changes-toolwindow"]').waitFor({ timeout: 8000 }).then(() => true).catch(() => false)))
    // 变更列表由 `repo.loadAll()` 异步加载：用条件等待代替固定 1200ms，
    // 避免后端首帧较慢时把“加载中”误判为空壳（旧空壳实现下这里必然超时 → 仍有鉴别力）。
    const changeListText = await page
      .locator('.ide-tw-content .change-list')
      .filter({ hasText: 'file1.txt' })
      .waitFor({ timeout: 8000 })
      .then(() => page.locator('.ide-tw-content .change-list').innerText())
      .catch(() => page.locator('.ide-tw-content .change-list').innerText().catch(() => ''))
    check('E2 changes 工具窗显示真实变更文件（file1.txt）',
      changeListText.includes('file1.txt'), `text="${changeListText.slice(0, 120)}"`)
    check('E3 changes 工具窗含提交编辑器（CommitEditor）',
      (await page.locator('.ide-tw-content .commit-editor').count()) > 0)

    const writeAt = Date.now()
    // E4：外部改动 → SSE `/api/events` 自动刷新（审计 R6 / F4-02）。
    // 不点击“刷新”按钮、不重新打开项目，仅改磁盘文件；断言同时要求
    // ① DOM 出现新文件 ② 写入后确实发生了一次 `/status` 请求（防止陈旧快照假绿）。
    writeFileSync(path.join(repoPath, 'file2.txt'), 'auto refresh via sse')
    await page.waitForTimeout(3000)
    const domRefreshed = (await page.locator('.ide-tw-content .change-list').filter({ hasText: 'file2.txt' }).count()) > 0
    const refreshedByNetwork = statusReqs.some((ts) => ts >= writeAt)
    check('E4 外部改动后 Changes 自动刷新（SSE 事件，无需手动刷新）', domRefreshed && refreshedByNetwork,
      `dom=${domRefreshed} net=${refreshedByNetwork} reqs=${statusReqs.length} writeAt=${writeAt % 100000}`)

    // =================================================================
    // F. View 菜单勾选态 + 开关生效（R3 P1）
    // =================================================================
    console.log('\n[F] View → 工具窗口 勾选与开关')
    await openMenu('View')
    await menuItem('工具窗口').click() // 展开子菜单
    await page.waitForTimeout(300)
    const subItems = page.locator('.ide-menu-submenu .ide-menu-action')
    const subCount = await subItems.count()
    check('F1 View → 工具窗口 生成子菜单项（含已注册窗口）', subCount >= 3, `count=${subCount}`)
    const vcsLogItem = page.locator('.ide-menu-submenu .ide-menu-action', { hasText: 'VCS Log' }).first()
    const vcsLogCheck = await vcsLogItem.locator('.ide-menu-check').innerText().catch(() => '')
    check('F2 已展开的 VCS Log 在菜单中显示勾选态', vcsLogCheck.trim() === '✓', `check="${vcsLogCheck}"`)
    // 点击即关闭该工具窗口（View 菜单真实生效）
    await vcsLogItem.click()
    await page.waitForTimeout(400)
    const bottomVisibleAfter = await page.locator('.ide-bottom-pane').isVisible().catch(() => false)
    check('F3 点击 View 菜单项可关闭底部工具窗口（开关真实生效）', bottomVisibleAfter === false)

    // =================================================================
    // G. Alt+1 快捷键 + 状态栏可点击（P2）
    // =================================================================
    console.log('\n[G] 快捷键与状态栏')
    await page.keyboard.press('Alt+1')
    await page.waitForTimeout(400)
    const activeTabText = await page.locator('.ide-tw-tab.active').first().innerText().catch(() => '')
    check('G1 Alt+1 激活第 1 个工具窗口（Project）', activeTabText.includes('Project'), `active="${activeTabText}"`)

    const statusButtons = await page.locator('.ide-statusbar [role="button"]').count()
    check('G2 状态栏各项可点击（role=button ≥ 5）', statusButtons >= 5, `count=${statusButtons}`)
    const branchItem = page.locator('.ide-statusbar .ide-status-branch').first()
    check('G3 状态栏分支项存在', (await branchItem.count()) > 0)
    if ((await branchItem.count()) > 0) {
      await branchItem.click()
      const branchToast = await lastToastText()
      check('G4 点击分支项有可见反馈（复制当前分支）',
        branchToast.includes('分支') || branchToast.includes('main'), `toast="${branchToast}"`)
      await page.waitForTimeout(2600)
    }

    // =================================================================
    // H. 设置真值源：Cancel 不再把后端值回滚成陈旧内存值（P1）
    // =================================================================
    console.log('\n[H] 设置真值源（Cancel 不回滚后端型设置）')
    await page.keyboard.press('Control+Alt+s')
    await page.waitForSelector('.settings-dialog', { timeout: 10000 })
    await page.locator('.settings-group-title', { hasText: 'Version Control' }).click()
    await page.locator('.settings-tree .settings-page', { hasText: 'VCS Settings' }).click()
    await page.waitForTimeout(400)
    const vcsCheckbox = page.locator('.settings-row', { hasText: 'Show VCS Log in editor' }).locator('input[type="checkbox"]')
    const beforeCancel = await vcsCheckbox.isChecked().catch(() => null)
    await page.locator('.settings-btn', { hasText: 'Cancel' }).click()
    await page.waitForTimeout(600)
    await page.keyboard.press('Control+Alt+s')
    await page.waitForSelector('.settings-dialog', { timeout: 10000 })
    await page.locator('.settings-group-title', { hasText: 'Version Control' }).click()
    await page.locator('.settings-tree .settings-page', { hasText: 'VCS Settings' }).click()
    await page.waitForTimeout(500)
    const afterCancel = await vcsCheckbox.isChecked().catch(() => null)
    check('H1 设置页勾选态与后端真值一致（false）', beforeCancel === false, `checked=${beforeCancel}`)
    check('H2 Cancel 后后端型设置不被回滚成陈旧内存值',
      beforeCancel === afterCancel, `before=${beforeCancel} after=${afterCancel}`)
    await page.locator('.settings-close').click().catch(() => {})
    await page.waitForTimeout(300)

    check('H3 兼容视图（RepoView）默认仍在编辑器区（既有 E2E 不回归）',
      (await page.locator('.repo-view').count()) > 0)
  }
} catch (e) {
  console.error('套件异常:', e?.stack || e)
  failed++
  failures.push(`异常: ${e?.message || e}`)
} finally {
  if (browser) await browser.close().catch(() => {})
  await stopBackend()
  cleanupTemp()
}

// ---- 汇总（无断言执行判失败：违反"非零执行"判据） ----
const code = failed > 0 || passed === 0 ? 1 : 0
console.log(`\n===== Audit UI Fix E2E: ${passed} passed, ${failed} failed =====`)
if (failures.length) console.log(`失败项: ${failures.join(' | ')}`)
process.exit(code)