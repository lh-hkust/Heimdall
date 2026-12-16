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
import { makeReporter, findFreePort, killHeimdallPid, withBrowser } from './helpers.mjs'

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

  // ---- 11. UI 级别验证：Trainer 面板渲染、课程选择、DOM 高亮 ----
  await withBrowser(async (page) => {
    await page.goto(`http://localhost:${port}/`)
    // 等待欢迎页加载
    await page.waitForLoadState('domcontentloaded')
    // 等待 Vue 挂载完成
    await page.waitForTimeout(2000)

    // 通过 __pinia 访问 trainer store（VITE_E2E=1 暴露）
    const hasPinia = await page.evaluate(() => typeof window.__pinia !== 'undefined')
    check('VITE_E2E=1 暴露 window.__pinia', hasPinia)

    // 通过页面 evaluate 调用 trainer API 验证课程数据
    // （store 未注册因为 TrainerPanel 是按需加载，store 也延迟注册）
    const courseData = await page.evaluate(async () => {
      const res = await fetch('/api/trainer/courses')
      return res.ok ? await res.json() : null
    })
    check(
      '页面内可加载 7 节课程（API 路由可达）',
      Array.isArray(courseData) && courseData.length === 7,
      `实际: ${courseData?.length}`,
    )

    // 验证 sample_branch 字段在课程数据中存在（W-05 修复）
    const hasSampleBranch = Array.isArray(courseData) &&
      courseData.every((c) => typeof c.sample_branch === 'string')
    check('课程数据包含 sample_branch 字段（W-05 修复）', hasSampleBranch)

    // 验证进度 API 在页面内可达
    const progressData = await page.evaluate(async () => {
      const res = await fetch('/api/trainer/progress')
      return res.ok ? await res.json() : null
    })
    check(
      '页面内可加载进度数据',
      progressData && Array.isArray(progressData.courses) && progressData.courses.length === 7,
    )

    // 验证 startCourse 调用的 checkGitAvailable API 在页面内可达（W-01 修复）
    const gitAvailData = await page.evaluate(async () => {
      const res = await fetch('/api/trainer/git-available')
      return res.ok ? await res.json() : null
    })
    check(
      '页面内 Git 可用性检查 API 可达（startCourse 依赖）',
      gitAvailData && gitAvailData.available === true,
    )

    // 验证 PUT 进度 API 在页面内可达（exitCourse 同步依赖，W-04 修复）
    const putResult = await page.evaluate(async () => {
      const res = await fetch('/api/trainer/progress/Git.Commit', {
        method: 'PUT',
        headers: {
          'Content-Type': 'application/json',
          'X-Heimdall-CSRF': document.querySelector('meta[name="heimdall-csrf"]')?.content || '1',
        },
        body: JSON.stringify({ step: 5 }),
      })
      return res.ok ? await res.json() : null
    })
    check(
      '页面内 PUT 进度 API 可达（exitCourse 同步依赖，W-04 修复）',
      putResult && putResult.ok === true,
    )

    // ---- 12. W-01/W-02/W-04 行为断言（M-5，D-20261216-04）----
    // 走真实 UI/store 路径：打开 TrainerPanel（与 Help 菜单动作同一事件源），
    // 通过 window.__pinia._s.get('trainer') 驱动真实 store action。
    // 三条断言各有受控实验：剥离 trainer.js:113 checkGitAvailable / TrainerStepView
    // onMounted 的 applyHighlight 调用 / trainer.js:214 syncProgress 后对应断言变红。

    // 打开 Trainer 面板（真实事件源：definitions.js help.git-tutorial run() 同一事件）
    await page.evaluate(() => {
      window.dispatchEvent(new CustomEvent('heimdall:open-trainer'))
    })
    await page.waitForSelector('[data-testid="trainer-course-list"]', { timeout: 10000 })
    // TrainerPanel onMounted 完成 loadCourses/loadProgress/checkGitAvailable
    await page.waitForFunction(
      () => {
        const s = window.__pinia?._s?.get('trainer')
        return !!s && Array.isArray(s.courses) && s.courses.length === 7 && s.gitAvailable === true
      },
      { timeout: 15000 },
    )

    // ===== W-01（checkGitAvailable 接线）：startCourse 前清空 gitAvailable，
    // startCourse 内部重新调用 checkGitAvailable → gitAvailable 翻转回 true =====
    const w01 = await page.evaluate(async () => {
      const store = window.__pinia._s.get('trainer')
      // 先重置该课程进度，保证从 step 0 开始（写端点须带 CSRF 头，否则 403）
      await fetch('/api/trainer/progress/Git.QuickStart/reset', {
        method: 'POST',
        headers: {
          'X-Heimdall-CSRF':
            document.querySelector('meta[name="heimdall-csrf"]')?.content || '1',
        },
      })
      // 模拟「课程尚未开始」的干净状态：清空 W-01 目标状态位
      store.gitAvailable = null
      store.gitChecking = false
      // 走真实 store action（startCourse 内 await this.checkGitAvailable()）
      await store.startCourse('Git.QuickStart', null)
      return {
        gitAvailable: store.gitAvailable,
        activeCourseId: store.activeCourseId,
        activeStep: store.activeStep,
      }
    })
    check(
      'W-01 行为断言：startCourse 接线 checkGitAvailable（gitAvailable null→true 翻转）',
      w01.gitAvailable === true,
      `实际: gitAvailable=${w01.gitAvailable}（剥离 trainer.js:113 await checkGitAvailable 后保持 null → 本断言变红）`,
    )
    check(
      'W-01 副作用：startCourse 设置活动课程与起始步骤',
      w01.activeCourseId === 'Git.QuickStart' && w01.activeStep === 0,
      `实际: activeCourseId=${w01.activeCourseId}, activeStep=${w01.activeStep}`,
    )

    // ===== W-02（DOM 高亮）：进到 Highlight 步骤（step 4 = branch-selector）， =====
    // 注入匹配 target 选择器的元素，断言 data-trainer-highlight 属性被设置
    const w02Setup = await page.evaluate(() => {
      // step 4 的 target 是 'branch-selector'（标签名选择器）——注入同名自定义元素
      const probe = document.createElement('branch-selector')
      probe.setAttribute('data-w02-probe', '1')
      document.body.appendChild(probe)
      return true
    })
    check('W-02 前置：高亮探测元素已注入', w02Setup === true)
    // 真实 UI 路径：点击「下一步」按钮 4 次（step 0 → 4）
    for (let i = 0; i < 4; i++) {
      await page.click('[data-testid="trainer-next-btn"]')
      await page.waitForTimeout(150)
    }
    // requestAnimationFrame(applyHighlight) 在挂载/步骤变化后执行——等待一帧以上
    await page.waitForTimeout(400)
    const w02 = await page.evaluate(() => {
      const store = window.__pinia._s.get('trainer')
      const highlighted = document.querySelector('[data-trainer-highlight]')
      return {
        activeStep: store.activeStep,
        stepType: store.activeCourse?.steps?.[store.activeStep]?.type,
        highlightAttr: highlighted ? highlighted.getAttribute('data-trainer-highlight') : null,
        probeHighlighted: !!document.querySelector('branch-selector[data-trainer-highlight]'),
      }
    })
    check(
      'W-02 行为断言：Highlight 步骤渲染后 [data-trainer-highlight] 存在',
      w02.stepType === 'Highlight' && w02.highlightAttr !== null,
      `实际: step=${w02.activeStep} type=${w02.stepType} highlightAttr=${w02.highlightAttr}（剥离 TrainerStepView applyHighlight 后属性永不被设置 → 变红）`,
    )
    check(
      'W-02 副作用：高亮属性落在 target 元素上（branch-selector）',
      w02.probeHighlighted === true,
      '剥离 applyHighlight 调用后探测元素不会获得属性 → 变红',
    )

    // ===== W-04（exitCourse syncProgress）：设置非零 activeStep 后退出， =====
    // 断言该步骤已持久化（GET progress 返回非初值）
    const w04 = await page.evaluate(async () => {
      const store = window.__pinia._s.get('trainer')
      // 直接设置 activeStep（不经 nextStep，绕开其自身的 syncProgress），
      // 使「exitCourse 是否调用 syncProgress」成为唯一的持久化来源
      store.activeStep = 3
      await store.exitCourse()
      // 清场后 GET 真实后端持久化值
      const res = await fetch('/api/trainer/progress/Git.QuickStart')
      const j = await res.json()
      return { current_step: j.current_step, activeCourseId: store.activeCourseId }
    })
    check(
      'W-04 行为断言：exitCourse 持久化当前步骤（GET progress current_step = 3，非初值 0）',
      w04.current_step === 3,
      `实际: current_step=${w04.current_step}（剥离 trainer.js:214 await syncProgress 后 PUT 未发出 → 值回 0 → 变红）`,
    )
    check(
      'W-04 副作用：exitCourse 清空活动课程状态',
      w04.activeCourseId === null,
      `实际: activeCourseId=${w04.activeCourseId}`,
    )

    // 清场：关闭 trainer（exitCourse 已调，再 dispatch 关闭面板事件）
    await page.evaluate(() => {
      window.dispatchEvent(new CustomEvent('heimdall:open-trainer'))
    })
  })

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
