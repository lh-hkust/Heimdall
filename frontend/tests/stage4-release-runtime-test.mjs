/**
 * R4 发行形态回归套件（P0：桌面生命周期 / 懒挂载项目选择器 / CSRF 跨重启 / 离线横幅）。
 *
 * 与其它套件不同，本套件**故意不使用 HEIMDALL_TEST=1**（共享后端仍可为测试模式），
 * 在独立端口/独立配置目录启动“生产桌面路径”的 heimdall 进程，验证：
 *  1. 桌面模式不再在 130s（测试用 HEIMDALL_SHUTDOWN_GRACE_SECS=2）后自行退出；
 *  2. 项目选择器懒挂载后仍会请求 /api/fs/drives 并渲染条目（onMounted 初始化）；
 *  3. 后端重启后 CSRF token 复用（旧页面写请求不 403）；
 *  4. 后端断开时显示离线横幅，恢复后自动隐藏。
 *
 * 运行：cd frontend && node tests/stage4-release-runtime-test.mjs
 */
process.env.NO_PROXY = process.env.NO_PROXY || 'localhost,127.0.0.1'
process.env.no_proxy = process.env.no_proxy || 'localhost,127.0.0.1'

import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { spawn, spawnSync } from 'node:child_process'
import { withBrowser, makeReporter, gitIn } from './helpers.mjs'

const { check, summary } = makeReporter()
const PORT = 2671
const BASE = `http://localhost:${PORT}`
const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-r4-runtime-'))
const configDir = path.join(tmpRoot, 'cfg')
const repo = path.join(tmpRoot, 'repo')
fs.mkdirSync(configDir, { recursive: true })
fs.mkdirSync(repo, { recursive: true })
const configPath = path.join(configDir, 'config.toml')
const exe = path.resolve(process.cwd(), '..', 'backend', 'target', 'release', 'heimdall.exe')

function startDesktop() {
  const child = spawn(exe, ['--no-browser'], {
    windowsHide: true,
    env: {
      ...process.env,
      HEIMDALL_PORT: String(PORT),
      HEIMDALL_CONFIG_PATH: configPath,
      HEIMDALL_SHUTDOWN_GRACE_SECS: '2',
      HEIMDALL_ALLOW_MULTI_INSTANCE: '1',
      NO_PROXY: 'localhost,127.0.0.1',
      no_proxy: 'localhost,127.0.0.1',
    },
    stdio: 'ignore',
  })
  return child
}

async function waitHealthy(timeoutMs = 15000) {
  const started = Date.now()
  while (Date.now() - started < timeoutMs) {
    try {
      const r = await fetch(BASE + '/api/health')
      if (r.ok) return true
    } catch { /* 启动中 */ }
    await new Promise((res) => setTimeout(res, 150))
  }
  return false
}

function stop(child) {
  if (!child?.pid) return
  // M9: platform-agnostic cleanup (Windows taskkill / POSIX kill).
  if (process.platform === 'win32') {
    spawnSync('taskkill', ['/F', '/PID', String(child.pid)], { windowsHide: true })
  } else {
    try { process.kill(Number(child.pid), 'SIGTERM') } catch { /* already gone */ }
  }
}

let a = null
let b = null
try {
  gitIn(repo, 'init', '-b', 'main')
  gitIn(repo, 'config', 'user.email', 'r4@example.com')
  gitIn(repo, 'config', 'user.name', 'R4 Bot')
  fs.writeFileSync(path.join(repo, 'a.txt'), 'r4\n')
  gitIn(repo, 'add', '.')
  gitIn(repo, 'commit', '-m', 'r4 fixture')

  // P0-4 安装器静态回归（真实静默安装/升级/卸载已在 R4 修复验证中执行，见报告）：
  // 防止再次出现 _?= 自删/RMDir、静默 MessageBox 阻塞等必然失败路径。
  const nsi = fs.readFileSync(path.resolve(process.cwd(), '..', 'installer', 'heimdall.nsi'), 'utf8')
  check('R4-P0-4 升级调用放置 .heimdall-upgrade 标记并由卸载器识别',
    nsi.includes('.heimdall-upgrade') && nsi.includes('IfFileExists') && nsi.includes('UpgradeMode'))
  check('R4-P0-4 卸载器不再显式删除运行中的 Uninstall.exe',
    !nsi.includes('Delete "$INSTDIR\Uninstall.exe"'))
  check('R4-P0-4 静默失败写错误码而非 MessageBox（SetErrorLevel）',
    nsi.includes('SetErrorLevel 2'))
  check('R4-P0-4 旧目录清理使用 RMDir /r /REBOOTOK',
    nsi.includes('RMDir /r /REBOOTOK'))

  a = startDesktop()
  const healthy = await waitHealthy()
  check('R4-P0-1 桌面模式健康检查通过', healthy, String(healthy))
  const tokenA = (await (await fetch(BASE + '/')).text()).match(/name="heimdall-csrf" content="([^"]+)"/)?.[1]
  check('R4 setup：拿到页面 CSRF token A', !!tokenA)

  // 超过“优雅退出宽限”（2s）后仍应存活：证明 130s 定时器只约束 shutdown 等待。
  await new Promise((res) => setTimeout(res, 6000))
  let alive = false
  try {
    const r = await fetch(BASE + '/api/health')
    alive = r.ok
  } catch { alive = false }
  check('R4-P0-1 桌面模式超过 grace 后仍在运行（不再启动 130s 自杀）', alive)

  await withBrowser(async (page) => {
    const fsRequests = []
    page.on('request', (req) => {
      const u = req.url()
      if (u.includes('/api/fs/drives') || u.includes('/api/fs/browse')) fsRequests.push(u)
    })
    await page.goto(BASE + '/', { waitUntil: 'domcontentloaded' })
    await page.waitForSelector('.ide-menubar', { timeout: 15000 })

    // P0-2：懒挂载后项目选择器必须主动初始化（Ctrl+O 打开）
    await page.keyboard.press('Control+o')
    await page.waitForSelector('.el-dialog', { state: 'visible', timeout: 10000 })
    await page.waitForTimeout(1500)
    const driveRequests = fsRequests.filter((u) => u.includes('/api/fs/drives')).length
    const browseRequests = fsRequests.filter((u) => u.includes('/api/fs/browse')).length
    const rows = await page.locator('.el-dialog .el-table__row').count()
    const errorVisible = await page.locator('[data-testid="folder-picker-error"]').count()
    check('R4-P0-2 项目选择器懒挂载后请求 /api/fs/drives', driveRequests > 0, `requests=${driveRequests}`)
    check('R4-P0-2 项目选择器请求 /api/fs/browse 并渲染目录行',
      browseRequests > 0 && rows > 0 && errorVisible === 0,
      `browse=${browseRequests} rows=${rows} error=${errorVisible}`)
    await page.keyboard.press('Escape')
    await page.waitForTimeout(300)

    // P0-3/P2-1：杀掉后端 → 离线横幅；重启同配置 → token 复用 + 横幅恢复
    stop(a)
    a = null
    await page.waitForSelector('[data-testid="backend-offline-banner"]', { state: 'visible', timeout: 15000 })
    check('R4-P2-1 后端断开后显示全局离线横幅', true)

    b = startDesktop()
    const healthyB = await waitHealthy(15000)
    check('R4-P0-3 后端重启成功', healthyB)
    const tokenB = (await (await fetch(BASE + '/')).text()).match(/name="heimdall-csrf" content="([^"]+)"/)?.[1]
    check('R4-P0-3 CSRF token 跨进程重启复用（旧页面不再全部 403）',
      tokenA === tokenB, `${tokenA?.slice(0, 8)} vs ${tokenB?.slice(0, 8)}`)
    const writeResp = await page.evaluate(async ({ token, repoPath }) => {
      const r = await fetch('/api/projects', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': token },
        body: JSON.stringify({ path: repoPath }),
      })
      return { status: r.status, body: await r.text() }
    }, { token: tokenA, repoPath: repo })
    check('R4-P0-3 旧页面 token 在后端重启后仍可写（非 403）',
      writeResp.status !== 403, `${writeResp.status} ${writeResp.body.slice(0, 120)}`)
    await page.waitForSelector('[data-testid="backend-offline-banner"]', { state: 'hidden', timeout: 15000 })
    check('R4-P2-1 后端恢复后离线横幅自动隐藏', true)
  })
} finally {
  stop(a)
  stop(b)
  try { fs.rmSync(tmpRoot, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }) } catch { /* ignore */ }
}

process.exit(summary('R4 release runtime'))
