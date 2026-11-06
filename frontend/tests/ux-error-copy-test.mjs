/**
 * 错误文案可读性 E2E（R5 M4）。
 *
 * 目标：用户看到的错误必须包含「发生了什么 + 可做什么」，不能是裸 code/技术串。
 * 场景：通过 UI 打开一个不存在的目录 → 断言 toast 文案含动作词且无技术标记。
 *
 * 运行：cd frontend && node tests/ux-error-copy-test.mjs
 */
import { spawn } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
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
const tmp = mkdtempSync(path.join(os.tmpdir(), 'heimdall-error-copy-'))
const cfgDir = path.join(tmp, 'cfg')
const port = await findFreePort(4860)
const ACTION_WORDS = ['请', '重试', '检查', '重新', '使用', '查看', '清理', '更新', '选择', '确认', '配置', '安装']
let child = null

async function waitHealth() {
  for (let i = 0; i < 100; i++) {
    try {
      const r = await fetch(`http://localhost:${port}/api/health`, { signal: AbortSignal.timeout(1200) })
      if (r.ok) return true
    } catch { /* retry */ }
    await new Promise((r) => setTimeout(r, 250))
  }
  return false
}

try {
  child = spawn(EXE, ['--no-browser'], {
    env: { ...process.env, HEIMDALL_PORT: String(port), HEIMDALL_TEST: '1', HEIMDALL_CONFIG_PATH: path.join(cfgDir, 'config.toml') },
    windowsHide: true, stdio: 'ignore',
  })
  check('后端启动', await waitHealth())
  // Ensure CSRF token file exists before browser phase (backend writes it on startup).
  check('CSRF token 可用', readFileSync(path.join(cfgDir, '.csrf-token'), 'utf8').trim().length > 0)

  await withBrowser(async (page) => {
    await page.goto(`http://localhost:${port}/`, { waitUntil: 'domcontentloaded' })
    await page.waitForSelector('.welcome-btn', { timeout: 20000 })
    await page.locator('.welcome-btn').first().click()
    await page.waitForSelector('input[placeholder="当前路径"]:visible', { timeout: 10000 })
    await page.waitForTimeout(800)

    const missing = process.platform === 'win32'
      ? `C:\\__heimdall_missing_${Date.now()}__`
      : `/__heimdall_missing_${Date.now()}__`
    await page.locator('input[placeholder="当前路径"]:visible').fill(missing)
    await page.waitForTimeout(300)
    await page.locator('.el-dialog:visible .toolbar .el-button--primary').click()

    // 清掉启动阶段的无关 toast（如设置回退提示），只断言本次打开失败产生的消息
    await page.evaluate(() => document.querySelectorAll('.el-message').forEach((e) => e.remove()))
    await page.waitForTimeout(2500)
    const texts = await page.locator('.el-message').allInnerTexts().catch(() => [])
    const text = texts.filter((t) => /路径|目录|打开|不存在|失败/.test(t)).join(' | ')
    check('M4: 错误 toast 可见', text.length > 0, `text="${text}"`)
    check('M4: 错误 toast 含动作词（告诉用户下一步）',
      ACTION_WORDS.some((w) => text.includes(w)), `text="${text}"`)
    check('M4: 错误 toast 不含裸技术标记',
      !/NOT_FOUND|fatal:|exit_code|stderr:|undefined/.test(text), `text="${text}"`)
  })
} catch (e) {
  check('套件执行未抛异常', false, String(e).slice(0, 200))
} finally {
  killHeimdallPid(child)
  await waitForPortExit(port, 10000)
  try { rmSync(tmp, { recursive: true, force: true }) } catch { /* ignore */ }
}

process.exit(summary('ux-error-copy'))