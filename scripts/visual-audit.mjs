#!/usr/bin/env node
/**
 * 视觉巡检脚本（R5 M5，非阻断）。
 *
 * 对 5 个关键界面截图（欢迎/仓库 Diff/Changes/Log/设置），输出到
 * `frontend/test-results/visual-audit/<timestamp>/`，供人工或视觉模型检查。
 * **不设 CI 阻断**：像素/DPI/字体差异会导致 flaky；确认的问题应转成 M1 类 DOM 断言。
 *
 * 用法：node scripts/visual-audit.mjs [--out <dir>]
 *   前置：frontend 已 build（VITE_E2E 可选）、backend release 二进制存在、playwright 可用。
 */
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { spawn, spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..')
const EXE = process.platform === 'win32'
  ? path.join(ROOT, 'backend', 'target', 'release', 'heimdall.exe')
  : path.join(ROOT, 'backend', 'target', 'release', 'heimdall')
const outArg = process.argv.indexOf('--out')
const stamp = new Date().toISOString().replace(/[:.]/g, '-')
const OUT = outArg > 0 ? path.resolve(process.argv[outArg + 1]) : path.join(ROOT, 'frontend', 'test-results', 'visual-audit', stamp)

const git = (cwd, ...args) => spawnSync('git', ['-c', 'core.autocrlf=false', ...args], { cwd, encoding: 'utf8', windowsHide: true })

async function main() {
  if (!fs.existsSync(EXE)) {
    console.warn('[visual] SKIP: release 二进制不存在（先 cargo build --release）')
    return
  }
  let chromium
  try {
    // playwright 安装在前端 workspace；从 scripts/ 解析不到，需从前端 node_modules 加载
    const { createRequire } = await import('node:module')
    const requireFromFrontend = createRequire(path.join(ROOT, 'frontend', 'package.json'))
    ;({ chromium } = requireFromFrontend('playwright'))
  } catch {
    console.warn('[visual] SKIP: playwright 不可用（cd frontend && npm ci）')
    return
  }
  fs.mkdirSync(OUT, { recursive: true })
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-visual-'))
  const repo = path.join(tmp, 'repo')
  const cfgDir = path.join(tmp, 'cfg')
  fs.mkdirSync(repo)
  fs.mkdirSync(cfgDir, { recursive: true })
  git(tmp, 'init', '-q', repo)
  git(repo, 'config', 'user.email', 'v@v')
  git(repo, 'config', 'user.name', 'v')
  fs.writeFileSync(path.join(repo, 'demo.txt'), Array.from({ length: 60 }, (_, i) => `line ${i + 1}`).join('\n') + '\n')
  git(repo, 'add', '.')
  git(repo, 'commit', '-q', '-m', 'init')
  fs.writeFileSync(path.join(repo, 'demo.txt'), Array.from({ length: 60 }, (_, i) => `line ${i + 1}${i === 30 ? ' changed' : ''}`).join('\n') + '\n')

  const port = 4890
  const child = spawn(EXE, ['--no-browser'], {
    env: { ...process.env, HEIMDALL_PORT: String(port), HEIMDALL_TEST: '1', HEIMDALL_CONFIG_PATH: path.join(cfgDir, 'config.toml') },
    windowsHide: true, stdio: 'ignore',
  })
  let browser
  try {
    for (let i = 0; i < 100; i++) {
      try { if ((await fetch(`http://localhost:${port}/api/health`)).ok) break } catch { /* retry */ }
      await new Promise((r) => setTimeout(r, 250))
    }
    const token = fs.readFileSync(path.join(cfgDir, '.csrf-token'), 'utf8').trim()
    const project = await (await fetch(`http://localhost:${port}/api/projects`, {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': token },
      body: JSON.stringify({ path: repo }),
    })).json()

    browser = await chromium.launch({ channel: 'chrome', headless: true, args: ['--no-proxy-server', '--proxy-bypass-list=*'] })
    const page = await browser.newPage({ viewport: { width: 1440, height: 1000 } })
    await page.goto(`http://localhost:${port}/`, { waitUntil: 'domcontentloaded' })
    await page.waitForSelector('.ide-frame', { timeout: 20000 })
    await page.screenshot({ path: path.join(OUT, '01-welcome.png') })

    await page.goto(`http://localhost:${port}/#/repo/${project.id}`, { waitUntil: 'domcontentloaded' })
    await page.waitForSelector('.ide-frame', { timeout: 20000 })
    await page.waitForTimeout(1200)
    await page.screenshot({ path: path.join(OUT, '02-repo-changes.png') })

    await page.waitForSelector('[data-test="change-file"]', { timeout: 20000 }).catch(() => {})
    const first = page.locator('[data-test="change-file"]').first()
    if (await first.count()) {
      await first.click().catch(() => {})
      await page.waitForTimeout(1000)
      await page.screenshot({ path: path.join(OUT, '03-diff.png') })
    }

    // Log tab（VcsLog）
    await page.locator('.el-tabs__item', { hasText: 'Log' }).first().click().catch(() => {})
    await page.waitForTimeout(1200)
    await page.screenshot({ path: path.join(OUT, '04-log.png') })

    // Settings dialog（Ctrl+Alt+S）
    await page.keyboard.press('Control+Alt+s')
    await page.waitForSelector('.settings-dialog', { timeout: 8000 }).catch(() => {})
    await page.screenshot({ path: path.join(OUT, '05-settings.png') })

    console.log(`[visual] 已输出 5 张截图 → ${OUT}`)
    console.log('[visual] 注意：非阻断；确认的问题请转成 DOM/数据断言后进 CI')
  } finally {
    if (browser) await browser.close().catch(() => {})
    try { child.kill() } catch { /* ignore */ }
    await new Promise((r) => setTimeout(r, 500))
    try { fs.rmSync(tmp, { recursive: true, force: true, maxRetries: 5, retryDelay: 150 }) } catch { /* ignore */ }
  }
}

main().catch((e) => {
  console.warn('[visual] 非阻断失败（visual audit 仅作辅助证据）:', String(e).slice(0, 200))
  process.exit(0)
})