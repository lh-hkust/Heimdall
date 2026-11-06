/**
 * CSRF 跨进程重启韧性测试（R4 交付防线 P0-3）——适配"token 持久化"设计。
 *
 * 背景：CSRF token 每进程随机时，后端重启会让旧页面所有写请求 403；R4 修复采用
 * **token 持久化到 config_dir/.csrf-token**（重启复用）+ 前端 403 兜底刷新。
 *
 * 断言（剥离 token 持久化或 403 兜底后必须变红）：
 *   1. 实例 A / B 的 token 相同（持久化生效）
 *   2. 后端断连期间出现离线横幅（data-testid=backend-offline-banner）
 *   3. 实例 B 恢复后横幅消失
 *   4. 旧页面用旧 token 发起写请求成功（不再 403 CSRF）
 *
 * 运行：cd frontend && node tests/csrf-restart-test.mjs
 */
import { spawn } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { makeReporter, withBrowser, findFreePort, waitForPortExit, killHeimdallPid } from './helpers.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..', '..')
const EXE = process.platform === 'win32'
  ? path.join(ROOT, 'backend', 'target', 'release', 'heimdall.exe')
  : path.join(ROOT, 'backend', 'target', 'release', 'heimdall')

const { check, summary } = makeReporter()
const tmp = mkdtempSync(path.join(os.tmpdir(), 'heimdall-csrf-'))
const port = await findFreePort(4750)
const cfg = path.join(tmp, 'config.toml')
let child = null

function startBackend() {
  const env = {
    ...process.env,
    HEIMDALL_PORT: String(port),
    HEIMDALL_TEST: '1',
    HEIMDALL_CONFIG_PATH: cfg,
  }
  return spawn(EXE, ['--no-browser'], { env, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] })
}

async function waitHealthJson(timeoutMs = 20000) {
  const deadline = Date.now() + timeoutMs
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`http://localhost:${port}/api/health`, { signal: AbortSignal.timeout(1500) })
      if (res.ok) return await res.json()
    } catch { /* retry */ }
    await new Promise((r) => setTimeout(r, 250))
  }
  return null
}

try {
  child = startBackend()
  check('实例 A 启动', !!(await waitHealthJson()))

  await withBrowser(async (page) => {
    await page.goto(`http://localhost:${port}/`, { waitUntil: 'domcontentloaded' })
    await page.waitForSelector('.ide-frame', { timeout: 20000 })
    const tokenA = await page.evaluate(() => document.querySelector('meta[name="heimdall-csrf"]')?.getAttribute('content'))
    check('页面初始携带 token', !!tokenA)

    // 杀掉 A → 页面进入离线（5s 健康探测）
    killHeimdallPid(child)
    await waitForPortExit(port, 15000)
    let bannerSeen = false
    for (let i = 0; i < 20; i++) {
      bannerSeen = await page.locator('[data-testid="backend-offline-banner"]').count() > 0
      if (bannerSeen) break
      await new Promise((r) => setTimeout(r, 700))
    }
    check('后端断连时显示离线横幅', bannerSeen)

    // 重启 B（同一配置目录 → 持久化 token 应相同）
    child = startBackend()
    check('实例 B 启动', !!(await waitHealthJson()))
    const htmlToken = await (await fetch(`http://localhost:${port}/`)).text()
      .then((t) => (t.match(/name="heimdall-csrf" content="([^"]+)"/) || [])[1])
    check('重启后 token 持久化（A/B 相同）', !!htmlToken && htmlToken === tokenA,
      `A=${String(tokenA).slice(0, 8)} B=${String(htmlToken).slice(0, 8)}`)

    // 横幅应在恢复后消失
    let bannerGone = false
    for (let i = 0; i < 20; i++) {
      bannerGone = (await page.locator('[data-testid="backend-offline-banner"]').count()) === 0
      if (bannerGone) break
      await new Promise((r) => setTimeout(r, 700))
    }
    check('后端恢复后离线横幅消失', bannerGone)

    // 旧页面用旧 token 写请求：应成功（持久化 token 未变；不再是 403 CSRF）
    const write = await page.evaluate(async () => {
      const token = document.querySelector('meta[name="heimdall-csrf"]')?.getAttribute('content')
      const res = await fetch('/api/system/shutdown', { method: 'POST', headers: { 'X-Heimdall-CSRF': token } })
      return { status: res.status, body: (await res.text()).slice(0, 120) }
    })
    check('旧页面写请求不被 403 拒绝（CSRF 跨重启自愈）', write.status !== 403, JSON.stringify(write))
  })
} catch (e) {
  check('套件执行未抛异常', false, String(e).slice(0, 220))
} finally {
  killHeimdallPid(child)
  await waitForPortExit(port, 15000)
  try { rmSync(tmp, { recursive: true, force: true }) } catch { /* ignore */ }
}

const code = summary('csrf-restart')
process.exit(code)