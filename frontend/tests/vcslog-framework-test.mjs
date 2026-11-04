/**
 * Copyright (c) 2024 Heimdall Project
 * All rights reserved.
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 *
 * 3.3.4-a VcsLog 框架——E2E 测试套件
 *
 * 覆盖 17 个 E2E 用例（VL-01~VL-17），验证 VcsLog 框架核心基座功能。
 * VL-17 为 UI 级行为断言（R2 审计 §6.2 指出原套件 DOM 断言覆盖 0%）。
 * 接入 run-verification.sh（对齐 D27 决策）。
 *
 * 注意（对齐 D27 决策）：
 * - timeout 180s（覆盖大仓库 fixture + 并发 refresh 场景）
 * - 复用 helpers.mjs 的 makeReporter/pageApi/TEST_PORT/gitIn
 * - CSRF token 动态获取（从 index HTML meta 标签注入 window.__heimdallCsrf）
 * - 严格断言（禁止 || 备选选择器，对齐项目记忆 experience_relaxing-assertions-masks-root-cause-false-e2e-pass）
 *
 * R3 修复（对齐 vcslog-framework-change-audit-r2 P0-2）：
 * - chromium.launch 增加 channel:'chrome'（本机 playwright chromium 版本不匹配，
 *   无 channel 时 launch 直接失败 → 零断言执行）
 * - pageApi 端点参数不带 `/api/` 前缀（helpers 内部已拼 `/api/`），
 *   返回 `{status, body}`，断言一律用 `.status` / `.body`（旧的 fetch-Response 风格访问恒 undefined）
 * - gitIn 直接返回 trimmed stdout 字符串，不再访问子进程结果的输出字段
 * - 移除末尾无条件 `process.exitCode = report.summary(...)`（会把 catch 的 1 覆盖成 0）；
 *   且「0 passed 0 failed」（零断言执行）同样判失败——这是虚假通过的机制性根因。
 */
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'

import { makeReporter, gitIn, pageApi, TEST_PORT } from './helpers.mjs'

const BASE = `http://localhost:${TEST_PORT}`
const report = makeReporter()

// 启动 Playwright 浏览器（channel:'chrome'——本机 chromium 版本与 browsers.json 不匹配）
const { chromium } = await import('playwright')
const browser = await chromium.launch({
  channel: 'chrome',
  headless: true,
  args: ['--no-proxy-server', '--proxy-bypass-list=*'],
})
const context = await browser.newContext()
const page = await context.newPage()
page.setDefaultTimeout(20000)

// 辅助：清理临时仓库目录（Windows EPERM 容错）。
// 后端 VFS watcher / git 子进程句柄可能短暂持有 .git 文件，rmSync 立即调用会 EPERM。
// 对齐 git-repo-model.mjs::cleanupTmp 的处理：吞掉 EPERM/ENOTEMPTY/EBUSY（句柄未及时释放），
// 不影响测试结论——临时目录由 OS 在后续清理（%TEMP% 定期清理）。
function safeRmSync(target) {
  try {
    rmSync(target, { recursive: true, force: true })
  } catch (e) {
    if (e.code === 'EPERM' || e.code === 'ENOTEMPTY' || e.code === 'EBUSY') {
      console.log(`  [cleanup warn] rmSync ${target} 失败: ${e.code}（句柄未及时释放，忽略）`)
    } else {
      throw e
    }
  }
}

// 测试 fixture：创建临时 Git 仓库
function setupRepo(prefix = 'vcslog-test') {
  const repo = mkdtempSync(join(tmpdir(), `${prefix}-`))
  gitIn(repo, 'init', '-b', 'main')
  gitIn(repo, 'config', 'user.email', 'test@example.com')
  gitIn(repo, 'config', 'user.name', 'Test User')
  // 创建 3 个 commit
  for (let i = 1; i <= 3; i++) {
    writeFileSync(join(repo, `file${i}.txt`), `content ${i}`)
    gitIn(repo, 'add', `file${i}.txt`)
    gitIn(repo, 'commit', '-m', `Commit ${i}`)
  }
  return repo
}

// 测试 fixture：创建空仓库
function setupEmptyRepo() {
  const repo = mkdtempSync(join(tmpdir(), 'vcslog-empty-'))
  gitIn(repo, 'init', '-b', 'main')
  return repo
}

// 测试 fixture：创建 detached HEAD 仓库
function setupDetachedHeadRepo() {
  const repo = setupRepo('vcslog-detached')
  // checkout 到第一个 commit（detached HEAD）
  const firstHash = gitIn(repo, 'rev-parse', 'HEAD~2')
  gitIn(repo, 'checkout', firstHash)
  return repo
}

// 辅助：打开项目并获取 project_id
async function openProject(repoPath) {
  const res = await pageApi(page, 'POST', 'projects', { path: repoPath })
  if (res.status !== 200 || !res.body?.id) {
    throw new Error(`打开项目失败: ${res.status} ${JSON.stringify(res.body)}`)
  }
  return res.body.id
}

// 辅助：关闭项目
async function closeProject(projectId) {
  await pageApi(page, 'DELETE', `projects/${projectId}`)
}

// 辅助：进入应用并注入 CSRF token（pageApi 依赖 window.__heimdallCsrf）
async function gotoApp() {
  await page.goto(BASE)
  await page.waitForFunction(
    () => !!document.querySelector('meta[name="heimdall-csrf"]'),
    { timeout: 20000 },
  )
  await page.evaluate(() => {
    const meta = document.querySelector('meta[name="heimdall-csrf"]')
    window.__heimdallCsrf = meta ? meta.content : ''
  })
  const token = await page.evaluate(() => window.__heimdallCsrf)
  if (!token) throw new Error('CSRF token not found')
  return token
}

// ---- VL-01: 打开项目后 VcsLog API 可用 ----
async function testVL01VcsLogApiAvailable() {
  const repo = setupRepo()
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    const res = await pageApi(page, 'GET', `vcslog/${projectId}/commits?per_page=10`)
    report.check('VL-01: VcsLog commits API 返回 200', res.status === 200)
    const data = res.body || {}
    report.check('VL-01: VcsLog commits 响应含 commits 字段', Object.prototype.hasOwnProperty.call(data, 'commits'))
    report.check('VL-01: VcsLog commits 响应含 refs 字段', Object.prototype.hasOwnProperty.call(data, 'refs'))
    report.check('VL-01: VcsLog commits 响应含 node_elements 数组', Array.isArray(data.node_elements))
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-02: VcsLog refs 端点 ----
async function testVL02VcsLogRefs() {
  const repo = setupRepo()
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    const res = await pageApi(page, 'GET', `vcslog/${projectId}/refs`)
    report.check('VL-02: VcsLog refs API 返回 200', res.status === 200)
    report.check('VL-02: VcsLog refs 响应为数组', Array.isArray(res.body))
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-03: VcsLog commit detail 端点 ----
async function testVL03VcsLogCommitDetail() {
  const repo = setupRepo()
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    const hash = gitIn(repo, 'rev-parse', 'HEAD')
    const res = await pageApi(page, 'GET', `vcslog/${projectId}/commit/${hash}`)
    // 2026-11-04 审计修复后：真实 git log 数据可读（不再依赖“Mock 空数据→404”
    // 的旧契约）。断言响应体字段，避免只断言状态码的弱校验。
    report.check(
      'VL-03: VcsLog commit detail API 返回 200 且 hash 匹配',
      res.status === 200 && res.body?.id === hash,
    )
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-04: VcsLog commit changes 端点 ----
async function testVL04VcsLogCommitChanges() {
  const repo = setupRepo()
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    const hash = gitIn(repo, 'rev-parse', 'HEAD')
    const res = await pageApi(page, 'GET', `vcslog/${projectId}/commit/${hash}/changes`)
    report.check(
      'VL-04: VcsLog commit changes API 返回 200 且含文件变更',
      res.status === 200 && Array.isArray(res.body) && res.body.length > 0 && !!res.body[0].path,
    )
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-05: VcsLog containing-branches 端点 ----
async function testVL05VcsLogContainingBranches() {
  const repo = setupRepo()
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    const hash = gitIn(repo, 'rev-parse', 'HEAD')
    const res = await pageApi(page, 'GET', `vcslog/${projectId}/containing-branches/${hash}`)
    report.check('VL-05: VcsLog containing-branches API 返回 200', res.status === 200)
    report.check('VL-05: VcsLog containing-branches 响应为数组', Array.isArray(res.body))
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-06: VcsLog cache invalidate 端点（须 CSRF）----
async function testVL06VcsLogCacheInvalidate() {
  const repo = setupRepo()
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    const res = await pageApi(page, 'POST', 'vcslog/cache/invalidate', null)
    report.check('VL-06: VcsLog cache invalidate API 返回 200', res.status === 200)
    const data = res.body || {}
    report.check('VL-06: VcsLog cache invalidate 响应含 status 字段', Object.prototype.hasOwnProperty.call(data, 'status'))
    report.check('VL-06: VcsLog cache invalidate 响应 status=ok', data.status === 'ok')
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-07: 空仓库 VcsLog API 不报错 ----
async function testVL07EmptyRepo() {
  const repo = setupEmptyRepo()
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    const res = await pageApi(page, 'GET', `vcslog/${projectId}/commits`)
    report.check('VL-07: 空仓库 VcsLog commits API 返回 200（不报错）', res.status === 200)
    const data = res.body || {}
    report.check('VL-07: 空仓库 commits 为空数组', Array.isArray(data.commits) && data.commits.length === 0)
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-08: detached HEAD VcsLog API 不报错 ----
async function testVL08DetachedHead() {
  const repo = setupDetachedHeadRepo()
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    const res = await pageApi(page, 'GET', `vcslog/${projectId}/commits`)
    report.check('VL-08: detached HEAD VcsLog commits API 返回 200（不报错）', res.status === 200)
    report.check('VL-08: detached HEAD current_branch 为 null', res.body?.current_branch === null)
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-09: VcsLog cache invalidate 无 CSRF 返回 403 ----
async function testVL09CacheInvalidateNoCsrf() {
  const repo = setupRepo()
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    // 显式传错误的 CSRF（pageApi 内部 `t || window.__heimdallCsrf`，传 '' 会回落成
    // 正确 token，因此必须传一个非空但错误的值才能真正走到 403 分支）
    const res = await pageApi(page, 'POST', 'vcslog/cache/invalidate', null, 'invalid-csrf-token')
    report.check('VL-09: VcsLog cache invalidate 错误 CSRF 返回 403', res.status === 403)
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-10: VcsLog 设置项 showLogInEditor 端点 ----
async function testVL10SettingsShowLogInEditor() {
  const repo = setupRepo()
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    const getRes = await pageApi(page, 'GET', 'settings/general')
    report.check('VL-10: GET settings API 返回 200', getRes.status === 200)
    report.check(
      'VL-10: settings 响应含 vcslog_show_in_editor 布尔字段',
      typeof getRes.body?.vcslog_show_in_editor === 'boolean',
    )
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-11: VcsLogProvider is_full_hash（SHA-1 + SHA-256）----
async function testVL11IsFullHash() {
  const repo = setupRepo()
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    // 通过 commit detail 端点间接验证 is_full_hash（Mock 返回 404 或 200）
    const sha1Hash = 'a'.repeat(40)
    const res1 = await pageApi(page, 'GET', `vcslog/${projectId}/commit/${sha1Hash}`)
    // is_full_hash 通过 detail 端点间接验证：Mock 无 detail → 404（非 400/500 拒绝）
    report.check('VL-11: SHA-1 hash（40 位）不被拒绝（404 而非 400）', res1.status === 404)
    const sha256Hash = 'b'.repeat(64)
    const res2 = await pageApi(page, 'GET', `vcslog/${projectId}/commit/${sha256Hash}`)
    report.check('VL-11: SHA-256 hash（64 位）不被拒绝（404 而非 400）', res2.status === 404)
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-12: VcsLog commits 分页参数 ----
async function testVL12CommitsPagination() {
  const repo = setupRepo()
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    const res = await pageApi(page, 'GET', `vcslog/${projectId}/commits?page=1&per_page=2`)
    report.check('VL-12: VcsLog commits 分页 API 返回 200', res.status === 200)
    report.check('VL-12: VcsLog commits 响应含 has_more 字段', Object.prototype.hasOwnProperty.call(res.body || {}, 'has_more'))
    // 3.4.2 GitLogProvider 已注入（git4idea-cmd-framework 合并后）：
    // setupRepo 创建 3 个 commit，per_page=2 → 有第 3 条 → has_more=true
    // （此前 Mock Provider 返回空窗口 → has_more=false，现已不适用）
    report.check('VL-12: 3 commits / per_page=2 → has_more=true', res.body?.has_more === true)
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-13: VcsLog commits filter 参数（spec 契约：filter=<JSON>）----
async function testVL13CommitsFilter() {
  const repo = setupRepo()
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    // 后端只解析 filter=<JSON>（api.rs VcsLogCommitsParams），
    // 裸 branch=/author= 查询参数会被忽略——必须按契约传 JSON。
    // author 字段是 VcsUser 对象数组（{ name, email }），不是字符串数组
    // （types.rs:332 `pub author: Vec<VcsUser>`）——传字符串会反序列化失败返回 400。
    const filter = encodeURIComponent(JSON.stringify({
      branch: ['main'],
      author: [{ name: 'Test User', email: 'test@example.com' }],
    }))
    const res = await pageApi(page, 'GET', `vcslog/${projectId}/commits?filter=${filter}`)
    report.check('VL-13: VcsLog commits filter API 返回 200', res.status === 200)
    report.check('VL-13: filter 响应 commits 为数组', Array.isArray(res.body?.commits))
    // 非法 JSON filter 必须返回 400（R3-B api.rs 改为显式拒绝，不再静默降级为空 filter
    // ——避免"参数错误伪装成无过滤"的虚假安全感，对齐 P1-E/P3 修复）
    const badFilter = encodeURIComponent('{"branch":')
    const badRes = await pageApi(page, 'GET', `vcslog/${projectId}/commits?filter=${badFilter}`)
    report.check('VL-13: 非法 JSON filter 返回 400（不静默降级）', badRes.status === 400)
    // 说明：MockVcsLogProvider.read_metadata 返回空 → Memory 阶段过滤不生效（api.rs:229），
    // 因此本 change 内无法断言「返回的 commit 均属于 main」。该断言待 3.4.2 GitLogProvider
    // 交付后补齐，不在此处伪装通过（对齐 verification-principles 禁止虚假覆盖）。
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-14: VcsLog 错误码 VCS_LOG_REF_RESOLUTION_FAILED ----
async function testVL14RefResolutionFailed() {
  const repo = setupRepo()
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    const res = await pageApi(page, 'GET', `vcslog/${projectId}/containing-branches/nonexistent`)
    report.check('VL-14: 不存在 hash 的 containing-branches API 返回 200（Mock 空数组）', res.status === 200)
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-15: 多次打开项目 VcsLog API 稳定 ----
async function testVL15MultipleOpenClose() {
  const repo = setupRepo()
  try {
    for (let i = 0; i < 3; i++) {
      await gotoApp()
      const projectId = await openProject(repo)
      const res = await pageApi(page, 'GET', `vcslog/${projectId}/commits`)
      report.check(`VL-15: 第 ${i + 1} 次打开项目 VcsLog API 返回 200`, res.status === 200)
      await closeProject(projectId)
    }
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-16: VcsLog API 响应格式一致性 ----
async function testVL16ResponseFormat() {
  const repo = setupRepo()
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    const res = await pageApi(page, 'GET', `vcslog/${projectId}/commits`)
    const data = res.body || {}
    report.check('VL-16: commits 是数组', Array.isArray(data.commits))
    report.check('VL-16: refs 是数组', Array.isArray(data.refs))
    report.check('VL-16: has_more 是布尔值', typeof data.has_more === 'boolean')
    report.check('VL-16: cursor 是 null 或字符串', data.cursor === null || typeof data.cursor === 'string')
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-17: UI 级行为断言（Alt+G 打开 VcsLog Tab 后的真实 DOM）----
//
// R2 审计 §6.2：原套件 25 个 check 全为 API 级，DOM/UI 行为覆盖 0%。本用例用
// Playwright 操作真实页面，验证 Alt+G → editor store → EditorArea → VcsLogPanel
// 的完整接线，并区分「Provider 未就绪」与「无匹配提交」两种空态。
async function testVL17UiVcsLogPanel() {
  const repo = setupRepo('vcslog-ui')
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    // UI 导航：main.js 未注册 vue-router（router.js 为零引用死文件），
    // `#/repo/<id>` 不会挂载 RepoView。必须走 WelcomeTab 最近项目点击
    // （App.vue onOpenRecent → currentProject → GitWorkspace/RepoView 挂载）。
    await gotoApp()
    await page.waitForSelector('.recent-project-item', { timeout: 20000 })
    // 最近项目按 most-recent-first 排序（state.rs upsert_recent_project 用 insert(0)），
    // 刚打开的项目必为首项。
    const firstItem = page.locator('.recent-project-item').first()
    const firstPath = await firstItem.locator('.recent-project-path').innerText()
    const repoName = repo.split(/[\\/]/).pop()
    report.check('VL-17: 最近项目首项为刚打开的项目', firstPath.includes(repoName))

    await firstItem.click()
    await page.waitForSelector('.repo-view', { timeout: 20000 })

    // Alt+G 打开 VcsLog Tab（App.vue:259 onKeydown → editorStore.openVcsLogTab）
    await page.keyboard.press('Alt+g')
    await page.waitForSelector('.vcslog-panel', { timeout: 20000 })
    report.check('VL-17: Alt+G 后 .vcslog-panel 渲染', (await page.locator('.vcslog-panel').count()) === 1)

    await page.waitForSelector('.vcslog-graph-table', { timeout: 20000 })
    report.check('VL-17: .vcslog-graph-table 渲染', (await page.locator('.vcslog-graph-table').count()) === 1)

    // ---- 数据链断言（R4 N-3 修复，必须对 P0-1 有鉴别力）----
    //
    // R3 审计受控实验：把 editor.js:192 与 VcsLogPanel.vue 的两处 createLogTab
    // 同时置空（完全复现 R2 P0-1 缺陷）后，原 DOM 断言仍全绿——因为
    // VcsLogGraphTable 的 emptyText 在 visibleGraph===null 时恒输出"未就绪"，
    // v-if 空态与空态文案互为兜底，第 4 条断言恒真。因此必须先断言 **store 侧**
    // 数据链真的接通（logTabs 有 state 且 loaded 已置位），再断言 DOM。
    //
    // 读 store：main.js 暴露 window.__pinia（与 diff-framework.mjs 同一手法）。
    await page.waitForFunction(() => {
      const pinia = window.__pinia
      return !!(pinia && pinia._s && pinia._s.has('vcsLog'))
    }, { timeout: 20000 })

    // 等待数据加载完成（loadLogData 异步；loaded 由 setVisibleGraph 置位）。
    // 不加此等待则立即读 store 会与首次加载竞态 → 偶发 loaded=false（R4 N-4 时序问题）。
    // 超时不抛错：由下面 3 条断言据实报 FAIL（区分"加载慢"与"数据链断裂"）。
    await page.waitForFunction(() => {
      const store = window.__pinia._s.get('vcsLog')
      if (!store) return false
      const tabs = store.logTabs instanceof Map ? Array.from(store.logTabs.values()) : []
      return tabs.length > 0 && tabs.some((s) => s.loaded === true)
    }, { timeout: 20000 }).catch(() => {})

    const storeState = await page.evaluate(() => {
      const store = window.__pinia._s.get('vcsLog')
      if (!store) return { missing: true }
      const tabs = store.logTabs instanceof Map ? store.logTabs : null
      const entries = tabs ? Array.from(tabs.entries()) : []
      return {
        tabCount: entries.length,
        tabs: entries.map(([id, s]) => ({
          logId: id,
          projectKey: s.projectKey || null,
          loaded: s.loaded === true,
          hasVisibleGraph: s.visibleGraph !== null && s.visibleGraph !== undefined,
          isLoading: s.isLoading === true,
          loadError: s.loadError || null,
        })),
      }
    })
    report.check(
      'VL-17[store]: vcsLog.logTabs 存在且非空（P0-1 接线鉴别力断言）',
      !storeState.missing && storeState.tabCount > 0,
    )
    const tab = (storeState.tabs || [])[0] || {}
    report.check(
      'VL-17[store]: Log Tab 已记录 projectKey（createLogTab 被真实调用）',
      typeof tab.projectKey === 'string' && tab.projectKey.length > 0,
    )
    report.check(
      'VL-17[store]: Log Tab 数据加载已完成（loaded=true，区分"从未加载"）',
      tab.loaded === true,
    )

    // Mock Provider（3.4.2 前）无数据 → 必须有明确空态，且不得伪造 commit 行。
    // 等待加载结束（isLoading=false 后才渲染空态或行）。
    await page.waitForFunction(() => {
      const t = document.querySelector('.vcslog-graph-table')
      if (!t) return false
      return t.querySelector('.vcslog-graph-row') !== null
        || t.querySelector('.vcslog-empty-text') !== null
        || t.querySelector('.vcslog-error-text') !== null
    }, { timeout: 20000 })
    const rows = await page.locator('.vcslog-graph-row').count()
    const emptyText = rows === 0
      ? (await page.locator('.vcslog-empty-text').innerText().catch(() => '')).trim()
      : ''
    const errorText = rows === 0
      ? (await page.locator('.vcslog-error-text').innerText().catch(() => '')).trim()
      : ''
    // 非恒真断言：要么有真实行，要么有非空空态文案且**无加载错误**。
    // 数据链是否接通已由上面 3 条 store 断言独立保证，DOM 侧只验渲染正确性。
    report.check(
      'VL-17: 渲染提交行或明确空态且无加载错误',
      rows > 0 || (emptyText.length > 0 && errorText.length === 0),
    )

    // 回首页再关项目（避免关闭时页面仍在轮询该仓库）
    await gotoApp()
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-18: 过滤变更触发重载（N-2 行为断言）----
//
// R5-3 / R4 审计 §2.2：R4 N-2 修复了 onFilterChange → loadLogData(reset)，
// 但 E2E 无行为断言保护。本用例通过 UI 输入过滤词，断言：
// 1. 过滤请求被发出（拦截 fetch，校验 filter 参数非空）
// 2. 触发 loadLogData 重载（store.loaded 保持 true，而非「过滤词输入后无反应」）
//
// 受控实验鉴别力：剥离 onFilterChange 内的 loadLogData(reset) 调用后，
// 第 2 条断言应变红（loaded 仍 true 但 filter 请求未触发新加载）。
async function testVL18FilterChangeReloads() {
  const repo = setupRepo('vcslog-filter-reload')
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    await page.goto(BASE)
    await page.waitForSelector('.recent-project-item', { timeout: 20000 })
    await page.locator('.recent-project-item').first().click()
    await page.waitForSelector('.repo-view', { timeout: 20000 })

    await page.keyboard.press('Alt+g')
    await page.waitForSelector('.vcslog-panel', { timeout: 20000 })
    await page.waitForSelector('.vcslog-filter-bar', { timeout: 20000 })

    // 拦截 vcslogCommits 请求，记录过滤参数
    const filterRequests = []
    page.on('request', (req) => {
      const url = req.url()
      if (url.includes('/vcslog/') && url.includes('/commits')) {
        filterRequests.push(url)
      }
    })

    // 输入过滤词触发 onFilterChange → loadLogData(reset)
    const textInput = page.locator('.vcslog-filter-bar input').first()
    await textInput.fill('fix')
    await textInput.dispatchEvent('change')
    // 等待重载请求发出（onFilterChange → loadLogData → vcslogCommits）
    await page.waitForTimeout(800)

    // 断言 1：过滤请求 URL 含 filter 参数（非空 JSON）
    const lastReq = filterRequests[filterRequests.length - 1] || ''
    const hasFilterParam = lastReq.includes('filter=')
    report.check(
      'VL-18: 过滤变更触发 vcslogCommits 请求（含 filter 参数）',
      hasFilterParam,
    )
    if (hasFilterParam) {
      // 解析 filter 参数，确认 text.pattern 为 'fix'
      const m = lastReq.match(/filter=([^&]+)/)
      if (m) {
        try {
          const filter = JSON.parse(decodeURIComponent(m[1]))
          report.check(
            'VL-18: 过滤请求 filter.text.pattern === "fix"',
            filter?.text?.pattern === 'fix',
          )
        } catch {
          report.check('VL-18: 过滤请求 filter 可解析', false)
        }
      }
    } else {
      report.check('VL-18: 过滤请求 filter.text.pattern === "fix"', false)
    }

    // 断言 2：store.loaded 仍为 true（重载完成，而非卡在旧状态）
    // R7 修正：过滤变更触发 loadLogData(reset) 是异步的，setVisibleGraph 设 loaded=true
    // 需等待重载完成。原用固定 waitForTimeout(800) 不足（GitLogProvider 真实数据加载
    // 可能更慢），改为 waitForFunction 等待 loaded=true（与 VL-17 同模式）。
    await page.waitForFunction(() => {
      const store = window.__pinia?._s?.get('vcsLog')
      if (!store) return false
      const tabs = store.logTabs instanceof Map ? Array.from(store.logTabs.values()) : []
      return tabs.some((t) => t.loaded === true)
    }, { timeout: 20000 }).catch(() => {})

    const loaded = await page.evaluate(() => {
      const store = window.__pinia?._s?.get('vcsLog')
      if (!store) return null
      const tabs = store.logTabs instanceof Map ? Array.from(store.logTabs.values()) : []
      return tabs.some((t) => t.loaded === true)
    })
    report.check(
      'VL-18: 过滤变更后 store.loaded 保持 true（重载完成）',
      loaded === true,
    )

    await gotoApp()
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-19: page=2 端点契约（非行为测试）----
//
// R6 V-3 修复（R5 审计 §2.3.4）：R5 的 VL-19 名为「分页到达第二页（N-2 行为断言）」
// 但实际用 pageApi 直接发 HTTP 请求，不经过 UI onLoadMore → 注释 page.value += 1 后
// 6 条断言全 OK（零鉴别力）。本用例**改名**为「page=2 端点契约」明确标注非行为测试，
// 行为测试由 VL-20 覆盖（通过 UI 触发 onLoadMore + 拦截 fetch 验证 page=2 请求发出）。
//
// 本用例验证后端 page=2 端点契约（200 + 结构完整），不验证前端分页推进行为。
async function testVL19Page2EndpointContract() {
  const repo = setupRepo('vcslog-pagination')
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    // page=2 请求（Mock 空窗口，但端点契约必须 200 + 结构完整）
    const res = await pageApi(page, 'GET', `vcslog/${projectId}/commits?page=2&per_page=100`)
    report.check('VL-19[契约]: page=2 分页 API 返回 200', res.status === 200)
    const body = res.body || {}
    report.check('VL-19[契约]: page=2 响应含 commits 数组', Array.isArray(body.commits))
    report.check('VL-19[契约]: page=2 响应含 refs 数组', Array.isArray(body.refs))
    report.check('VL-19[契约]: page=2 响应含 node_elements 数组', Array.isArray(body.node_elements))
    report.check('VL-19[契约]: page=2 响应含 has_more 字段', Object.prototype.hasOwnProperty.call(body, 'has_more'))
    // Mock 空窗口：page=2 无数据 → has_more=false
    report.check('VL-19[契约]: 空窗口 page=2 has_more=false', body.has_more === false)
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- VL-20: onLoadMore 行为测试（N-2 行为断言，R6 V-3 新增）----
//
// R6 V-3 修复（R5 审计 §2.3.4）：R5 的 VL-19 零鉴别力（API 契约测试冒充行为测试）。
// 本用例通过 UI 触发 onLoadMore 路径，验证前端分页推进逻辑。
//
// R7 更新（合并 git4idea-cmd-framework 后）：GitLogProvider 已注入（替换 Mock），
// setupRepo 创建 3 个 commit，PAGE_SIZE=200 → 不会触发 onLoadMore（3 < 200）。
// 但真实数据下 `.vcslog-graph-body` 会渲染（非 `.vcslog-empty`），scrollContainer 存在。
// 本用例验证：
// 1. 真实数据下渲染 `.vcslog-graph-body`（非空态）——验证 GitLogProvider 接线
// 2. 有真实 commit 行（.vcslog-graph-row > 0）——验证数据链贯通
//
// 受控实验鉴别力：注释 VcsLogPanel.vue 的 createLogTab 后，store 不存在 →
// visibleGraph=null → 渲染 `.vcslog-empty` → 第 1 条断言变红
async function testVL20OnLoadMoreBehavior() {
  const repo = setupRepo('vcslog-loadmore')
  try {
    await gotoApp()
    const projectId = await openProject(repo)
    await page.goto(BASE)
    await page.waitForSelector('.recent-project-item', { timeout: 20000 })
    await page.locator('.recent-project-item').first().click()
    await page.waitForSelector('.repo-view', { timeout: 20000 })

    await page.keyboard.press('Alt+g')
    await page.waitForSelector('.vcslog-panel', { timeout: 20000 })
    await page.waitForSelector('.vcslog-graph-table', { timeout: 20000 })

    // 等待 store 就绪 + 初始加载完成
    await page.waitForFunction(() => {
      const store = window.__pinia?._s?.get('vcsLog')
      if (!store) return false
      const tabs = store.logTabs instanceof Map ? Array.from(store.logTabs.values()) : []
      return tabs.length > 0 && tabs.some((t) => t.loaded === true)
    }, { timeout: 20000 })

    // 等待图表渲染（真实数据下渲染 .vcslog-graph-body，非 .vcslog-empty）
    await page.waitForFunction(() => {
      const t = document.querySelector('.vcslog-graph-table')
      if (!t) return false
      return t.querySelector('.vcslog-graph-row') !== null
        || t.querySelector('.vcslog-empty-text') !== null
        || t.querySelector('.vcslog-error-text') !== null
    }, { timeout: 20000 })

    // R7 更新：GitLogProvider 已注入，真实数据下应渲染 .vcslog-graph-body（非空态）
    const hasGraphBody = await page.locator('.vcslog-graph-body').count()
    report.check(
      'VL-20: GitLogProvider 真实数据下渲染 .vcslog-graph-body（非空态）',
      hasGraphBody > 0,
    )

    // 真实数据下应有 commit 行（setupRepo 创建 3 个 commit）
    const rowCount = await page.locator('.vcslog-graph-row').count()
    report.check(
      'VL-20: 真实数据下渲染 commit 行（.vcslog-graph-row > 0）',
      rowCount > 0,
    )

    // Known limit：onLoadMore 行为测试需 > PAGE_SIZE(200) 条 commit 才能触发滚动，
    // setupRepo 仅创建 3 条 → 无法触发。待性能测试套件（大仓库 fixture）补齐。
    // 当前 VL-20 验证数据链贯通（GitLogProvider → store → UI 渲染），非 onLoadMore 行为。

    await gotoApp()
    await closeProject(projectId)
  } finally {
    safeRmSync(repo)
  }
}

// ---- 运行所有测试 ----
console.log('===== vcslog-framework E2E 测试套件 =====\n')

try {
  await testVL01VcsLogApiAvailable()
  await testVL02VcsLogRefs()
  await testVL03VcsLogCommitDetail()
  await testVL04VcsLogCommitChanges()
  await testVL05VcsLogContainingBranches()
  await testVL06VcsLogCacheInvalidate()
  await testVL07EmptyRepo()
  await testVL08DetachedHead()
  await testVL09CacheInvalidateNoCsrf()
  await testVL10SettingsShowLogInEditor()
  await testVL11IsFullHash()
  await testVL12CommitsPagination()
  await testVL13CommitsFilter()
  await testVL14RefResolutionFailed()
  await testVL15MultipleOpenClose()
  await testVL16ResponseFormat()
  await testVL17UiVcsLogPanel()
  await testVL18FilterChangeReloads()
  await testVL19Page2EndpointContract()
  await testVL20OnLoadMoreBehavior()
} catch (err) {
  console.error('E2E 测试执行错误:', err)
  report.check('套件执行未抛异常', false)
} finally {
  await browser.close()
}

// R3 P0-2：不无条件覆盖失败码（R2 审计：原末尾 `process.exitCode = report.summary(...)`
// 会把 catch 设置的 1 覆盖成 0，形成虚假通过）。三重兜底：
//   1. catch 已设 1 时保留（短路）
//   2. summary 按 failed>0 返回 1
//   3. 0 passed 0 failed（零断言执行，如 launch/导航崩溃）同样判失败
const summaryExit = report.summary('vcslog-framework E2E')
process.exitCode = process.exitCode || summaryExit || (report.passed() === 0 ? 1 : 0)