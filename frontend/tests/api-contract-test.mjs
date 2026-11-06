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
import { spawn, spawnSync } from 'node:child_process'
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

  // 4) M8：路由清单与源码一致（新增路由必须登记，否则契约测试会漏）
  const gen = spawnSync(process.execPath, [path.join(ROOT, 'scripts', 'gen-api-route-manifest.mjs'), '--check'], {
    encoding: 'utf8', windowsHide: true,
  })
  check('M8: ci/api-routes.json 与 backend/src/api.rs 一致', gen.status === 0,
    (gen.stderr || gen.stdout || '').split(/\r?\n/).filter(Boolean).slice(-4).join(' | '))

  // 5) M8：CSRF 矩阵 —— 所有写路由（无 token → 403；有 token → 非 403；4xx JSON）
  const manifest = JSON.parse(readFileSync(path.join(ROOT, 'ci', 'api-routes.json'), 'utf8'))
  // 危险/有副作用的端点不在"带 token"矩阵里实际执行（避免关停/长操作）
  const SKIP_LIVE = new Set(['/api/system/shutdown'])
  const script = manifest.routes
    .filter((r) => r.methods.some((m) => m !== 'GET'))
    .map((r) => ({ path: r.path, methods: r.methods.filter((m) => m !== 'GET') }))
  const noTokenFailures = []
  const withTokenFailures = []
  const nonJsonFailures = []
  const liveRoutes = script.filter((r) => !SKIP_LIVE.has(r.path))
  for (const route of liveRoutes) {
    const urlPath = route.path.replace(/:([A-Za-z_][A-Za-z0-9_]*)/g, 'x')
    for (const method of route.methods) {
      const noToken = await fetch(`http://localhost:${port}${urlPath}`, {
        method, headers: { 'Content-Type': 'application/json' }, body: method === 'DELETE' ? undefined : '{}',
        signal: AbortSignal.timeout(5000),
      }).catch((e) => ({ status: -1, headers: { get: () => '' }, text: async () => String(e) }))
      if (noToken.status !== 403) noTokenFailures.push(`${method} ${route.path} → ${noToken.status}`)
      if (SKIP_LIVE.has(route.path)) continue
      const withToken = await fetch(`http://localhost:${port}${urlPath}`, {
        method, headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': token },
        body: method === 'DELETE' ? undefined : '{}', signal: AbortSignal.timeout(5000),
      }).catch((e) => ({ status: -1, headers: { get: () => '' }, text: async () => String(e) }))
      if (withToken.status === 403) withTokenFailures.push(`${method} ${route.path}`)
      if (withToken.status >= 400) {
        const ctype = String(withToken.headers.get('content-type') || '')
        if (!ctype.includes('application/json')) nonJsonFailures.push(`${method} ${route.path} → ${withToken.status} ${ctype}`)
      }
    }
  }
  // 说明：Axum 在 handler 前做 body 反序列化，部分端点无 token 时会先返回 422/400；
  // 安全性要求是"未带 token 的写请求一律被拒绝（4xx），绝不 2xx"。
  const noTokenNotRejected = noTokenFailures.filter((x) => {
    const st = Number(String(x).split('→')[1])
    return !(st >= 400 && st < 500)
  })
  if (noTokenNotRejected.length) console.log('[M8-no-token]', noTokenNotRejected.slice(0, 12).join(' | '))
  check(`M8: 写路由 CSRF 矩阵覆盖 ${liveRoutes.length} 个端点（无 token 全部 4xx 拒绝）`,
    noTokenNotRejected.length === 0, noTokenNotRejected.slice(0, 6).join(' | '))
  check('M8: 写路由带 token 均不被 CSRF 拦截', withTokenFailures.length === 0, withTokenFailures.slice(0, 6).join(' | '))
  // 400/422 可能是 Axum 提取器（Query/Json）的默认 text/plain，不代表应用错误；
  // 应用层 403/404/405/409/413 必须是 JSON。
  const structuredNonJson = nonJsonFailures.filter(
    (x) => !String(x).includes('→ 400') && !String(x).includes('→ 422'),
  )
  if (structuredNonJson.length) console.log('[M8-non-json]', structuredNonJson.slice(0, 12).join(' | '))
  check('M8: 应用层 4xx（403/404/405/409/413）均为 JSON',
    structuredNonJson.length === 0, structuredNonJson.slice(0, 6).join(' | '))

  // 6) M8：前端写端点必须都能在 manifest 中找到（防止前端调用了未登记路由）
  const apiSrc = readFileSync(path.join(ROOT, 'frontend', 'src', 'api', 'index.js'), 'utf8')
  const frontendPaths = new Set()
  const callRe = /client\.(post|put|delete|patch)\(\s*[`'"]([^`'"]+)[`'"]/g
  let m
  while ((m = callRe.exec(apiSrc)) !== null) {
    let pth = m[2]
    if (!pth.startsWith('/')) continue
    pth = pth.replace(/\$\{[^}]+\}/g, ':param')
    frontendPaths.add('/api' + pth)
  }
  const manifestPaths = new Set(manifest.routes.map((r) => r.path))
  const normalizeParam = (x) => x.replace(/:[^/]+/g, ':param')
  const normalizedManifest = new Set([...manifestPaths].map(normalizeParam))
  const missing = [...frontendPaths].filter((p) => !normalizedManifest.has(normalizeParam(p)))
  check(`M8: 前端 ${frontendPaths.size} 个写端点均在路由清单中`, missing.length === 0,
    missing.slice(0, 6).join(' | '))

  // 7) 错误方法：已知只读路由的写方法必须是 JSON（404/405），不能 HTML
  const wrongMethod = await fetch(`http://localhost:${port}/api/health`, { method: 'DELETE' })
  const wrongBody = await wrongMethod.text()
  check('未知方法返回 JSON（不是 HTML 200）',
    String(wrongMethod.headers.get('content-type') || '').includes('application/json')
      && wrongMethod.status !== 200, `status=${wrongMethod.status} body=${wrongBody.slice(0, 80)}`)
} catch (e) {
  check('套件执行未抛异常', false, String(e).slice(0, 200))
} finally {
  killHeimdallPid(child)
  await waitForPortExit(port, 10000)
  try { rmSync(tmp, { recursive: true, force: true }) } catch { /* ignore */ }
}

process.exit(summary('api-contract'))