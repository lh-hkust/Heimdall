/**
 * 项目选择器"挂载即加载"测试（R4 交付防线 P0-2）。
 *
 * 背景：App.vue 把 FolderPickerModal 改成 `v-if` 懒挂载，但组件初始化仍依赖
 * `el-dialog` 的 `@open` 事件——挂载时已 visible，open 不再触发 → 只弹前端框、
 * 不发 `/api/fs/*` 请求、选不到盘符/目录。旧测试只"手填路径并断言输入框值"，
 * 恰好绕过了被破坏的数据加载。
 *
 * 断言（剥离 onMounted(init) 后必须变红）：
 *   1. 打开选择器后至少发生 1 次 `/api/fs/drives`
 *   2. 至少发生 1 次 `/api/fs/browse`
 *   3. 表格行数 > 0（真实目录项渲染）
 *   4. 无"无法获取驱动器列表"错误 toast
 *
 * 运行：cd frontend && node tests/picker-load-test.mjs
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
const tmp = mkdtempSync(path.join(os.tmpdir(), 'heimdall-picker-'))
const port = await findFreePort(4730)
let child = null

async function waitHealth(timeoutMs = 25000) {
  const deadline = Date.now() + timeoutMs
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`http://localhost:${port}/api/health`, { signal: AbortSignal.timeout(1500) })
      if (res.ok) return true
    } catch { /* retry */ }
    await new Promise((r) => setTimeout(r, 250))
  }
  return false
}

try {
  const env = {
    ...process.env,
    HEIMDALL_PORT: String(port),
    HEIMDALL_TEST: '1',
    HEIMDALL_CONFIG_PATH: path.join(tmp, 'config.toml'),
  }
  child = spawn(EXE, ['--no-browser'], { env, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] })
  check('后端启动（测试模式，隔离配置）', await waitHealth())

  await withBrowser(async (page) => {
    await page.goto(`http://localhost:${port}/`, { waitUntil: 'domcontentloaded' })
    await page.waitForSelector('.ide-frame', { timeout: 20000 })

    // 通过 DOM 点击 File → 打开项目（避免 locator hasText 的实现差异）
    await page.evaluate(() => {
      const item = [...document.querySelectorAll('.ide-menu-item')].find((e) => e.firstChild.textContent.trim() === 'File')
      item?.click()
    })
    await page.waitForTimeout(250)
    await page.evaluate(() => {
      const it = [...document.querySelectorAll('.ide-menu-dropdown > .ide-menu-action')].find((e) => e.innerText.includes('打开项目'))
      it?.click()
    })
    await page.waitForSelector('.picker', { timeout: 10000 })

    // 等待异步加载（真实实现：onMounted → /api/fs/drives → /api/fs/browse）
    await page.waitForTimeout(2500)

    const observed = await page.evaluate(() => {
      const resources = performance.getEntriesByType('resource').map((r) => r.name)
      return {
        drivesRequests: resources.filter((u) => u.includes('/api/fs/drives')).length,
        browseRequests: resources.filter((u) => u.includes('/api/fs/browse')).length,
        rows: document.querySelectorAll('.picker .el-table__row').length,
        hasDriveSelect: !!document.querySelector('.picker .el-select'),
        toasts: [...document.querySelectorAll('.el-message')].map((m) => m.innerText.trim()),
      }
    })

    check('打开选择器后请求了 /api/fs/drives', observed.drivesRequests >= 1, JSON.stringify(observed))
    check('打开选择器后请求了 /api/fs/browse', observed.browseRequests >= 1, JSON.stringify(observed))
    check('目录列表渲染出行（rows > 0）', observed.rows > 0, `rows=${observed.rows}`)
    check('无"无法获取驱动器列表"错误提示', !observed.toasts.some((t) => t.includes('无法获取驱动器列表')), observed.toasts.join(' | '))
    if (process.platform === 'win32') {
      check('多盘环境显示盘符下拉', observed.hasDriveSelect, 'expected .el-select when drives.length > 1')
    }
  })
} catch (e) {
  check('套件执行未抛异常', false, String(e).slice(0, 200))
} finally {
  killHeimdallPid(child)
  await waitForPortExit(port, 10000)
  try { rmSync(tmp, { recursive: true, force: true }) } catch { /* ignore */ }
}

const code = summary('picker-load')
process.exit(code)