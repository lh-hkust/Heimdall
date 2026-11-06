/**
 * API 契约测试（R5 交付防线：跨层串联的正确性底座）。
 *
 * 为什么需要：单点测试"接口能返回"不等于"串联正确"。最危险的形态是：
 * - 未知 /api 路由被静态 fallback 成 index.html + 200 → 前端把 HTML 当成功；
 * - 写请求被 CSRF 中间件 403，但测试只断言"点击后有请求"（请求确实发了）。
 *
 * 断言：
 *   1. /api/health、/api/about 返回 JSON（content-type）
 *   2. 未知 /api/* 返回 404 + JSON + code=NOT_FOUND（绝不能是 HTML 200）
 *   3. 写请求无 CSRF → 403 + JSON；带 CSRF → 2xx
 *
 * 运行：cd frontend && node tests/api-contract-test.mjs
 */
import { spawn } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { makeReporter, findFreePort, waitForPortExit, killHeimdallPid } from './helpers.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..', '..')
const EXE = process.platform === 'win32'
  ? path.join(ROOT, 'backend', 'target', 'release', 'heimdall.exe')
  : path.join(ROOT, 'backend', 'target', 'release', 'heimdall')

const { check, summary } = makeReporter()
const tmp = mkdtempSync(path.join(os.tmpdir(), 'heimdall-api-contract-'))
const port = await findFreePort(4780)
const cfgDir = path.join(tmp, 'cfg')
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
  const token = readFileSync(path.join(cfgDir, '.csrf-token'), 'utf8').trim()

  // 1) JSON 契约
  for (const ep of ['/api/health', '/api/about']) {
    const r = await fetch(`http://localhost:${port}${ep}`)
    check(`${ep} 返回 JSON（不是 HTML）`, r.ok && String(r.headers.get('content-type')).includes('application/json'),
      `status=${r.status} ctype=${r.headers.get('content-type')}`)
  }

  // 2) 未知 API 路由：必须 JSON 404（旧实现 HTML 200）
  const unknown = await fetch(`http://localhost:${port}/api/__no_such_route__`)
  const unknownBody = await unknown.text()
  check('未知 /api/* 返回 404（不是 HTML 200）', unknown.status === 404, `status=${unknown.status}`)
  check('未知 /api/* 返回 JSON 错误体', String(unknown.headers.get('content-type')).includes('application/json') && unknownBody.includes('NOT_FOUND'),
    unknownBody.slice(0, 120))

  // 3) CSRF 中间件：选真正受保护的写端点（PUT /vfs/:id/file）
  const opened = await fetch(`http://localhost:${port}/api/projects`, {
    method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': token },
    body: JSON.stringify({ path: tmp }),
  })
  const project = await opened.json()
  writeFileSync(path.join(tmp, 'probe.txt'), 'hello')
  const writeUrl = `http://localhost:${port}/api/vfs/${project.id}/file?path=probe.txt`

  const noCsrf = await fetch(writeUrl, {
    method: 'PUT', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ content: 'changed' }),
  })
  const noCsrfBody = await noCsrf.text()
  check('写请求无 CSRF → 403', noCsrf.status === 403, `status=${noCsrf.status} body=${noCsrfBody.slice(0, 80)}`)
  check('403 响应是 JSON（前端可识别 code）', noCsrfBody.includes('CSRF') || noCsrfBody.includes('FORBIDDEN'), noCsrfBody.slice(0, 120))

  const withCsrf = await fetch(writeUrl, {
    method: 'PUT', headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': token },
    body: JSON.stringify({ content: 'changed' }),
  })
  check('写请求带 CSRF → 非 403', withCsrf.status !== 403, `status=${withCsrf.status}`)
} catch (e) {
  check('套件执行未抛异常', false, String(e).slice(0, 200))
} finally {
  killHeimdallPid(child)
  await waitForPortExit(port, 10000)
  try { rmSync(tmp, { recursive: true, force: true }) } catch { /* ignore */ }
}

process.exit(summary('api-contract'))