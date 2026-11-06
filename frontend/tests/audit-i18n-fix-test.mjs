/**
 * 审计修复回归：i18n 消息目录 / 错误码分流 / 单次 toast / 编辑器设置接线。
 *
 * 覆盖（02-Audit M-02/M-04/M-05 + 阶段1 P1「编辑器设置不生效」）：
 * - E1 后端 `{code,message,detail}` → 前端归一化：code 分流到目录、detail 保留 stderr；
 * - E2 double toast 消除：一次请求错误只出现 1 条 toast（请求层不再 toast）；
 * - E3 绝对路径/凭证不进入用户可见 message（脱敏兜底）；
 * - E4 编辑器字号设置变更 → CodeMirror computed fontSize 即时变化；
 * - E5 行号 / 软换行 / 主题设置变更 → Compartment 动态生效；
 * - E6 `t()` 目录文案与迁移前逐字一致 + 插值正确。
 *
 * Prereq: `VITE_E2E=1` 构建的前端 + release 后端已启动（HEIMDALL_PORT，默认 2683），
 * 且未占用 2652（AGENTS.md 端口约定）。
 * 运行：HEIMDALL_PORT=2683 node tests/audit-i18n-fix-test.mjs
 */
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

import { makeReporter, gitIn, withBrowser, TEST_PORT } from './helpers.mjs'
import { t } from '../src/i18n/index.js'

const BASE = `http://localhost:${TEST_PORT}`

const { check, summary } = makeReporter()

// ---- fixture repo（file:// 无关的本地仓库，无网络/无认证） ----
const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-audit-i18n-'))
const repoPath = path.join(tmpRoot, 'repo')
fs.mkdirSync(path.join(repoPath, 'src'), { recursive: true })
fs.writeFileSync(path.join(repoPath, 'src', 'main.rs'), 'fn main() {\n    let x = 42;\n}\n')
fs.writeFileSync(path.join(repoPath, 'README.md'), '# audit i18n fixture\n')
gitIn(repoPath, 'init', '-b', 'main')
gitIn(repoPath, 'config', 'user.email', 'audit@example.com')
gitIn(repoPath, 'config', 'user.name', 'Audit')
gitIn(repoPath, 'add', '.')
gitIn(repoPath, 'commit', '-m', 'initial')

function safeRmSync(target) {
  try {
    fs.rmSync(target, { recursive: true, force: true })
  } catch (e) {
    if (e.code === 'EPERM' || e.code === 'ENOTEMPTY' || e.code === 'EBUSY') return
    throw e
  }
}

let projectId = null
let csrfToken = null

await withBrowser(async (page) => {
  page.setDefaultTimeout(20000)

  // ---- E6: 纯函数目录断言（不依赖浏览器） ----
  console.log('\n[E6] i18n 目录文案逐字一致')
  check('t(editor.empty) 与迁移前一致', t('editor.empty') === '未打开文件')
  check('t(errors.requestFailed) 插值一致', t('errors.requestFailed', { status: 500 }) === '请求失败 (500)')
  check('t(settings.editor.title) 与迁移前一致', t('settings.editor.title') === 'Editor — General')
  check('缺失 key 回退 fallback（不出现空白）', t('no.such.key', {}, '兜底') === '兜底')

  // ---- 打开项目 ----
  console.log('\n[Setup] 打开测试项目')
  await page.goto(BASE)
  await page.waitForSelector('.ide-frame', { timeout: 15000 })
  const csrf = await page.locator('meta[name="heimdall-csrf"]').getAttribute('content')
  csrfToken = csrf
  projectId = await page.evaluate(async ({ token, dir }) => {
    const res = await fetch('/api/projects', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': token },
      body: JSON.stringify({ path: dir }),
    })
    const body = await res.json()
    return body.id || null
  }, { token: csrf, dir: repoPath })
  check('项目已打开（API 返回 id）', typeof projectId === 'string' && projectId.length > 0)
  if (!projectId) {
    summary('audit-i18n-fix')
    safeRmSync(tmpRoot)
    process.exit(1)
  }

  // App.vue 不用 vue-router 驱动仓库视图：必须点击最近项目条目进入 GitWorkspace。
  await page.reload()
  await page.waitForSelector('.ide-frame', { timeout: 15000 })
  await page.waitForSelector('.recent-project-item', { timeout: 15000 })
  const clicked = await page.evaluate((dir) => {
    const items = Array.from(document.querySelectorAll('.recent-project-item'))
    const target = items.find((el) => {
      const p = el.querySelector('.recent-project-path')?.innerText?.trim()
      return p === dir
    })
    if (!target) return false
    target.click()
    return true
  }, repoPath)
  check('最近项目条目可点击（路径匹配 fixture）', clicked === true)
  await page.waitForSelector('.repo-view', { timeout: 15000 })
  await page.waitForFunction(() => !!window.__pinia, { timeout: 10000 })
  await page.evaluate(async (id) => {
    const repo = window.__pinia._s.get('repo')
    await repo.loadAll(id)
  }, projectId)

  // ---- E1/E2: 真实请求错误 → 单次 toast + code 分流 ----
  console.log('\n[E1/E2] 错误码分流 + 单次 toast')
  const errInfo = await page.evaluate(async (id) => {
    const { client, reportError } = window.__heimdallApi
    const before = Array.from(document.querySelectorAll('.el-message'))
      .filter((m) => m.innerText.includes('Git 操作失败')).length
    try {
      // 不存在的文件 → git add pathspec 失败 → 后端 GIT_ERROR + stderr detail
      await client.post(`/repos/${id}/stage`, { files: ['audit-no-such-file.txt'] })
      return { ok: true, before }
    } catch (e) {
      const shown = reportError(e)
      // 等 Element Plus toast 渲染
      await new Promise((r) => setTimeout(r, 300))
      const after = Array.from(document.querySelectorAll('.el-message'))
        .filter((m) => m.innerText.includes('Git 操作失败')).length
      return {
        ok: false,
        before,
        after,
        shown,
        code: e.heimdall?.code,
        message: e.heimdall?.message,
        detail: e.heimdall?.detail,
      }
    }
  }, projectId)

  check('错误请求确实失败', errInfo.ok === false)
  check('归一化携带后端 code=GIT_ERROR', errInfo.code === 'GIT_ERROR')
  check('用户可见文案来自目录（Git 操作失败）', String(errInfo.message).startsWith('Git 操作失败'))
  check('双 toast 消除：同文案只出现 1 条', errInfo.after - errInfo.before === 1)
  check('detail 保留 git stderr 供排障', typeof errInfo.detail === 'string' && errInfo.detail.includes('pathspec'))

  // ---- E3: 绝对路径/凭证脱敏 ----
  console.log('\n[E3] 绝对路径与凭证脱敏')
  const sanitized = await page.evaluate(() => {
    const { normalizeError } = window.__heimdallApi
    return normalizeError({
      response: {
        status: 500,
        data: {
          error: {
            code: 'SOME_UNKNOWN_CODE',
            message: "git 失败: fatal: 'C:\\Users\\alice\\secret\\repo' 无法访问 https://user:token@example.com/x.git",
          },
        },
      },
    })
  })
  check('用户可见 message 不含 Windows 绝对路径', !/C:\\Users/.test(sanitized.message))
  check('未知 code 的 stderr 也归类为稳定摘要', String(sanitized.message).startsWith('Git 操作失败'))
  check('用户可见 message 不含 URL 凭证 token', !sanitized.message.includes('token'))
  check('用户可见 message 不含 git 英文原文 fatal', !sanitized.message.includes('fatal:'))

  // ---- E4/E5: 编辑器设置接线 ----
  console.log('\n[E4/E5] 编辑器设置 Compartment 即时生效')
  await page.evaluate(async (id) => {
    const editor = window.__pinia._s.get('editor')
    await editor.openFile(id, 'src/main.rs')
  }, projectId)
  await page.waitForSelector('.cm-editor', { timeout: 15000 })
  await page.waitForTimeout(300)

  const fontBefore = await page.evaluate(() =>
    getComputedStyle(document.querySelector('.cm-editor')).fontSize)
  await page.evaluate(() => {
    window.__pinia._s.get('settings').fontSize = 21
  })
  await page.waitForTimeout(300)
  const fontAfter = await page.evaluate(() =>
    getComputedStyle(document.querySelector('.cm-editor')).fontSize)
  check('初始字号来自 settings（13px）', fontBefore === '13px')
  check('字号设置改变 → CodeMirror computed fontSize=21px', fontAfter === '21px')

  const lineNumbersOff = await page.evaluate(async () => {
    window.__pinia._s.get('settings').lineNumbers = false
    await new Promise((r) => setTimeout(r, 200))
    return document.querySelectorAll('.cm-lineNumbers').length
  })
  const lineNumbersOn = await page.evaluate(async () => {
    window.__pinia._s.get('settings').lineNumbers = true
    await new Promise((r) => setTimeout(r, 200))
    return document.querySelectorAll('.cm-lineNumbers').length
  })
  check('关闭行号 → gutter 消失', lineNumbersOff === 0)
  check('开启行号 → gutter 恢复', lineNumbersOn > 0)

  const wrapOn = await page.evaluate(async () => {
    window.__pinia._s.get('settings').softWrap = true
    await new Promise((r) => setTimeout(r, 200))
    return document.querySelector('.cm-content')?.classList.contains('cm-lineWrapping') === true
  })
  const wrapOff = await page.evaluate(async () => {
    window.__pinia._s.get('settings').softWrap = false
    await new Promise((r) => setTimeout(r, 200))
    return document.querySelector('.cm-content')?.classList.contains('cm-lineWrapping') === true
  })
  check('开启软换行 → content 带 cm-lineWrapping', wrapOn === true)
  check('关闭软换行 → cm-lineWrapping 移除', wrapOff === false)

  const darkBg = await page.evaluate(async () => {
    window.__pinia._s.get('theme').set('dark')
    await new Promise((r) => setTimeout(r, 250))
    return getComputedStyle(document.querySelector('.cm-editor')).backgroundColor
  })
  const lightBg = await page.evaluate(async () => {
    window.__pinia._s.get('theme').set('light')
    await new Promise((r) => setTimeout(r, 250))
    return getComputedStyle(document.querySelector('.cm-editor')).backgroundColor
  })
  check('主题 dark → 编辑器深色背景', darkBg === 'rgb(30, 30, 30)')
  check('主题 light → 编辑器浅色背景', lightBg === 'rgb(255, 255, 255)')

  // ---- E7: 保存成功后 Changes 立即出现（editor store → repo.refreshStatus(true)） ----
  console.log('\n[E7] 保存后仓库状态刷新')
  const saved = await page.evaluate(async (id) => {
    const editor = window.__pinia._s.get('editor')
    const repo = window.__pinia._s.get('repo')
    editor.updateContent('src/main.rs', 'fn main() {\n    let x = 43;\n}\n')
    const ok = await editor.saveFile(id, 'src/main.rs')
    await new Promise((r) => setTimeout(r, 300))
    const unstaged = (repo.status?.unstaged || repo.status?.modified || []).map((f) => f.path || f)
    return { ok, unstaged, dirty: editor.openTabs.find((t) => t.path === 'src/main.rs')?.dirty }
  }, projectId)
  check('保存返回成功且 dirty 清除', saved.ok === true && saved.dirty === false)
  check('保存后 Changes 立即出现（status.unstaged 含 src/main.rs）', saved.unstaged.includes('src/main.rs'))
}, { args: ['--no-proxy-server', '--proxy-bypass-list=*'] })

// ---- 清理 fixture 项目（open/close 配对） ----
if (projectId) {
  try {
    await fetch(`${BASE}/api/projects/${projectId}`, {
      method: 'DELETE',
      headers: { 'X-Heimdall-CSRF': csrfToken || '' },
    })
  } catch {
    // backend/network 不可用时忽略（fixture 目录随后删除）
  }
}
safeRmSync(tmpRoot)

const code = summary('audit-i18n-fix')
process.exit(code)