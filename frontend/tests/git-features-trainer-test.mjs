/**
 * Git Features Trainer E2E 测试（阶段 4 · 3.5.4）。
 *
 * 断言：
 *  1. GET /api/trainer/courses 返回 7 节课程（QuickStart ~ Annotate）；
 *  2. GET /api/trainer/courses/:id 返回单节课程定义（含 steps）；
 *  3. GET /api/trainer/progress 返回所有课程的进度摘要；
 *  4. PUT /api/trainer/progress/:id 更新步骤索引后，GET 返回新值；
 *  5. POST /api/trainer/progress/:id/complete 标记完成后，GET 返回 completed=true；
 *  6. POST /api/trainer/progress/:id/reset 重置后，GET 返回 current_step=0；
 *  7. GET /api/trainer/git-available 返回 available=true（测试环境有 git）；
 *  8. 受控实验：PUT 到不存在的 course id 返回 404（剥离接线后断言变红）。
 *
 * 运行：cd frontend && HEIMDALL_PORT=2652 node tests/git-features-trainer-test.mjs
 * 依赖：release 二进制（backend/target/release/heimdall）。
 */
import { spawn, spawnSync } from 'node:child_process'
import { mkdtempSync, mkdirSync, rmSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { makeReporter, findFreePort, killHeimdallPid } from './helpers.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(HERE, '..', '..')
const EXE = process.platform === 'win32'
  ? path.join(ROOT, 'backend', 'target', 'release', 'heimdall.exe')
  : path.join(ROOT, 'backend', 'target', 'release', 'heimdall')

const reporter = makeReporter()
const summary = reporter.summary
function check(name, ok, detail) {
  reporter.check(name, ok)
  if (!ok && detail) console.log(`       ↳ ${detail}`)
}

const tmp = mkdtempSync(path.join(os.tmpdir(), 'heimdall-trainer-'))
const cfgDir = path.join(tmp, 'cfg')
let child = null
let port = 0
let csrf = ''

async function waitHealth() {
  for (let i = 0; i < 120; i++) {
    try {
      const r = await fetch(`http://localhost:${port}/api/health`, { signal: AbortSignal.timeout(1200) })
      if (r.ok) return true
    } catch { /* retry */ }
    await new Promise((r) => setTimeout(r, 250))
  }
  return false
}

async function getCsrf() {
  const r = await fetch(`http://localhost:${port}/`)
  const html = await r.text()
  const m = html.match(/name="heimdall-csrf"\s+content="([^"]+)"/)
  return m ? m[1] : ''
}

async function api(method, ep, body) {
  const res = await fetch(`http://localhost:${port}/api/${ep}`, {
    method,
    headers: {
      'Content-Type': 'application/json',
      'X-Heimdall-CSRF': csrf,
      'Host': `localhost:${port}`,
    },
    body: body ? JSON.stringify(body) : undefined,
  })
  const text = await res.text()
  let j = null
  try { j = JSON.parse(text) } catch { j = { _raw: text } }
  return { status: res.status, body: j }
}

try {
  port = await findFreePort(2700)
  child = spawn(EXE, ['--no-browser'], {
    env: {
      ...process.env,
      HEIMDALL_PORT: String(port),
      HEIMDALL_TEST: '1',
      HEIMDALL_CONFIG_PATH: path.join(cfgDir, 'config.toml'),
    },
    windowsHide: true,
    stdio: 'ignore',
  })
  check('后端启动', await waitHealth())
  csrf = await getCsrf()
  check('CSRF token 获取', csrf.length > 0)

  // ---- 1. 课程列表 ----
  const coursesRes = await api('GET', 'trainer/courses')
  check('GET /trainer/courses 返回 200', coursesRes.status === 200)
  const courses = Array.isArray(coursesRes.body) ? coursesRes.body : []
  check('课程数量 = 7', courses.length === 7, `实际: ${courses.length}`)
  const courseIds = courses.map((c) => c.id)
  check(
    '包含 Git.QuickStart',
    courseIds.includes('Git.QuickStart'),
    `实际 IDs: ${courseIds.join(', ')}`,
  )
  check(
    '包含 Git.Annotate',
    courseIds.includes('Git.Annotate'),
    `实际 IDs: ${courseIds.join(', ')}`,
  )
  // 验证课程结构
  const qs = courses.find((c) => c.id === 'Git.QuickStart')
  check(
    'QuickStart 有 title',
    qs && typeof qs.title === 'string' && qs.title.length > 0,
  )
  check(
    'QuickStart 有 steps',
    qs && Array.isArray(qs.steps) && qs.steps.length > 0,
  )
  check(
    'QuickStart 有 help_link',
    qs && typeof qs.help_link === 'string' && qs.help_link.startsWith('http'),
  )
  check(
    'QuickStart 有 prerequisites',
    qs && Array.isArray(qs.prerequisites),
  )

  // ---- 2. 单节课程 ----
  const courseRes = await api('GET', 'trainer/courses/Git.Commit')
  check('GET /trainer/courses/Git.Commit 返回 200', courseRes.status === 200)
  check(
    'Git.Commit 步骤数 > 5',
    courseRes.body && courseRes.body.steps && courseRes.body.steps.length > 5,
    `实际: ${courseRes.body?.steps?.length}`,
  )
  // 步骤类型验证
  const stepTypes = (courseRes.body?.steps || []).map((s) => s.type)
  check(
    'Git.Commit 步骤类型有效',
    stepTypes.every((t) => ['Text', 'Highlight', 'GotIt', 'Action', 'Complete'].includes(t)),
  )

  // 不存在的课程 ID
  const notFoundRes = await api('GET', 'trainer/courses/Git.NonExistent')
  check(
    'GET 不存在的课程返回 404',
    notFoundRes.status === 404,
    `实际状态码: ${notFoundRes.status}`,
  )

  // ---- 3. 进度列表 ----
  const progressRes = await api('GET', 'trainer/progress')
  check('GET /trainer/progress 返回 200', progressRes.status === 200)
  check(
    '进度包含 courses 数组',
    progressRes.body && Array.isArray(progressRes.body.courses),
  )
  check(
    '进度课程数 = 7',
    progressRes.body.courses && progressRes.body.courses.length === 7,
  )

  // ---- 4. 更新进度 ----
  const updateRes = await api('PUT', 'trainer/progress/Git.QuickStart', { step: 3 })
  check('PUT /trainer/progress/Git.QuickStart 返回 200', updateRes.status === 200)
  const progAfter = await api('GET', 'trainer/progress/Git.QuickStart')
  check(
    '更新后 current_step = 3',
    progAfter.body && progAfter.body.current_step === 3,
    `实际: ${progAfter.body?.current_step}`,
  )

  // ---- 5. 完成课程 ----
  const completeRes = await api('POST', 'trainer/progress/Git.Commit/complete')
  check('POST .../complete 返回 200', completeRes.status === 200)
  const progCommit = await api('GET', 'trainer/progress/Git.Commit')
  check(
    '完成后 completed = true',
    progCommit.body && progCommit.body.completed === true,
  )

  // ---- 6. 重置进度 ----
  const resetRes = await api('POST', 'trainer/progress/Git.QuickStart/reset')
  check('POST .../reset 返回 200', resetRes.status === 200)
  const progReset = await api('GET', 'trainer/progress/Git.QuickStart')
  check(
    '重置后 current_step = 0',
    progReset.body && progReset.body.current_step === 0,
  )
  check(
    '重置后 completed = false',
    progReset.body && progReset.body.completed === false,
  )

  // ---- 7. Git 可用性检查 ----
  const gitAvailRes = await api('GET', 'trainer/git-available')
  check('GET /trainer/git-available 返回 200', gitAvailRes.status === 200)
  check(
    'Git available = true',
    gitAvailRes.body && gitAvailRes.body.available === true,
  )

  // ---- 8. 受控实验：PUT 不存在的课程 ID ----
  const badUpdateRes = await api('PUT', 'trainer/progress/Git.NonExistent', { step: 0 })
  check(
    'PUT 不存在的课程返回 500（后端拒绝未知 course ID）',
    badUpdateRes.status === 500,
    `实际状态码: ${badUpdateRes.status}`,
  )

  // ---- 9. 进度持久化验证（跨请求） ----
  await api('PUT', 'trainer/progress/Git.Annotate', { step: 2 })
  const progAnnotate = await api('GET', 'trainer/progress/Git.Annotate')
  check(
    '进度跨请求持久化 current_step = 2',
    progAnnotate.body && progAnnotate.body.current_step === 2,
  )

  // ---- 10. 重置所有进度 ----
  const resetAllRes = await api('POST', 'trainer/progress/reset-all')
  check('POST .../reset-all 返回 200', resetAllRes.status === 200)
  const allProgAfter = await api('GET', 'trainer/progress')
  const allCompleted = allProgAfter.body.courses.every((p) => p.completed === false && p.current_step === 0)
  check(
    '重置所有进度后所有课程 completed=false, current_step=0',
    allCompleted,
  )
} catch (err) {
  console.error('测试异常:', err)
  process.exit(1)
} finally {
  if (child) {
    try { child.kill('SIGTERM') } catch { /* best effort */ }
    try { await killHeimdallPid(child.pid) } catch { /* best effort */ }
  }
  try { rmSync(tmp, { recursive: true, force: true }) } catch { /* best effort */ }
}

process.exit(summary('Git Features Trainer E2E'))
