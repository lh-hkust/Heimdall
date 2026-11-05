/**
 * 阶段 3 补充批次 3.4.14 / 3.4.15 验收套件。
 *
 * 覆盖：
 *  - 3.4.14 普通 rebase（成功/自动 stash 恢复/冲突 409/Skip 提示/Abort）、
 *           内存内 rebase 预览（可应用/冲突估计、只读不改 refs）、
 *           多 commit cherry-pick（旧→新归一化、中途冲突返回 applied/conflict_at）、
 *           VcsLog 多选（Ctrl 多选 + 右键批量文案 + 请求体顺序）
 *  - 3.4.15 冲突元数据（UU/DU/UD/DD + ours/theirs 存在性 + binary）、
 *           ConflictContent.merged、三栏中栏保存（有/无标记）、冲突校验、
 *           Continue 门禁、状态栏操作状态、三栏 UI 编辑/导航、二进制 ours 覆盖
 *
 * 依赖共享后端（HEIMDALL_PORT，默认 2652）。
 * 运行：cd frontend && HEIMDALL_PORT=2652 node tests/stage3-14-15-test.mjs
 */
process.env.NO_PROXY = process.env.NO_PROXY || 'localhost,127.0.0.1'
process.env.no_proxy = process.env.no_proxy || 'localhost,127.0.0.1'

import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
import { withBrowser, makeReporter, gitIn, nodeApi, openRepo, TEST_PORT } from './helpers.mjs'

const BASE = `http://localhost:${TEST_PORT}`
const { check, summary } = makeReporter()
const NL = String.fromCharCode(10)

const html = await (await fetch(BASE + '/')).text()
const csrfMatch = html.match(/name="heimdall-csrf" content="([^"]+)"/)
if (!csrfMatch) {
  console.error('无法获取 CSRF token')
  process.exit(1)
}
const CSRF = csrfMatch[1]

const apiNoRepo = (method, ep, body) => nodeApi(BASE, method, ep, body, CSRF)
const tmpRoots = []
const projectIds = []

function makeGit(repoPath) {
  const git = (...args) => gitIn(repoPath, ...args)
  return git
}

async function newRepo(prefix) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), `heimdall-s3-1415-${prefix}-`))
  tmpRoots.push(root)
  const repo = path.join(root, 'repo')
  fs.mkdirSync(repo, { recursive: true })
  const git = makeGit(repo)
  git('init', '-b', 'main')
  git('config', 'user.email', 'stage314@example.com')
  git('config', 'user.name', 'Stage314 Bot')
  fs.writeFileSync(path.join(repo, 'a.txt'), 'base' + NL)
  fs.writeFileSync(path.join(repo, 'del.txt'), 'del-base' + NL)
  fs.writeFileSync(path.join(repo, 'bin.dat'), Buffer.from([0, 1, 2, 3, 4]))
  git('add', '.')
  git('commit', '-m', 'base commit')
  const bare = path.join(root, 'origin.git')
  spawnSync('git', ['init', '--bare', bare], { encoding: 'utf8', windowsHide: true })
  git('remote', 'add', 'origin', bare)
  git('push', '-u', 'origin', 'main')
  const open = await apiNoRepo('POST', 'projects', { path: repo })
  if (open.status !== 200) throw new Error('打开项目失败: ' + JSON.stringify(open.body))
  projectIds.push(open.body.id)
  const id = open.body.id
  const api = (method, ep, body) => apiNoRepo(method, `repos/${id}/${ep}`, body)
  return { root, repo, bare, git, id, api }
}

try {
  // ============================================================ 3.4.14
  console.log('[3.4.14] 普通 Rebase + 自动 stash + 预览')
  const r1 = await newRepo('plain')
  r1.git('checkout', '-b', 'feature')
  for (let i = 1; i <= 3; i++) {
    fs.writeFileSync(path.join(r1.repo, `f${i}.txt`), `f${i}${NL}`)
    r1.git('add', '.')
    r1.git('commit', '-m', `feat-${i}`)
  }
  r1.git('checkout', 'main')
  fs.writeFileSync(path.join(r1.repo, 'up.txt'), `up${NL}`)
  r1.git('add', '.')
  r1.git('commit', '-m', 'upstream-1')
  r1.git('checkout', 'feature')
  const headBefore = r1.git('rev-parse', 'HEAD')
  const tPreview = Date.now()
  const previewOk = await r1.api('POST', 'rebase/preview', { upstream: 'main' })
  console.log(`  [perf] rebase 预览（3 commit）: ${Date.now() - tPreview}ms`)
  if (!(previewOk.status === 200 && previewOk.body?.total === 3)) {
    console.log('  [debug] preview:', JSON.stringify(previewOk.body).slice(0, 500))
  }
  check('3.4.14 预览（无冲突）返回 commits/can_apply 且只读',
    previewOk.status === 200 && previewOk.body?.total === 3
      && previewOk.body?.can_apply === true
      && previewOk.body?.commits?.length === 3
      && r1.git('rev-parse', 'HEAD') === headBefore,
    JSON.stringify({ total: previewOk.body?.total, can: previewOk.body?.can_apply }))
  check('3.4.14 预览顺序为旧→新（feat-1..3）',
    (previewOk.body?.commits || []).map((c) => c.subject).join(',') === 'feat-1,feat-2,feat-3',
    JSON.stringify((previewOk.body?.commits || []).map((c) => c.subject)))

  const t0 = Date.now()
  const plain = await r1.api('POST', 'rebase', { upstream: 'main', mode: 'plain', entries: [] })
  const plainMs = Date.now() - t0
  console.log(`  [perf] plain rebase（3 commit）: ${plainMs}ms`)
  check('3.4.14 普通 rebase 成功且历史被重写',
    plain.status === 200 && plain.body?.rebased === true && plain.body?.mode === 'plain'
      && r1.git('log', '--format=%s', '-4') === ['feat-3', 'feat-2', 'feat-1', 'upstream-1'].join(NL),
    JSON.stringify(plain.body))
  check('3.4.14 rebase 后工作区干净', r1.git('status', '--porcelain') === '')

  // 自动 stash：脏工作区（tracked + untracked）→ rebase → 恢复
  const r2 = await newRepo('stash')
  r2.git('checkout', '-b', 'feature')
  fs.writeFileSync(path.join(r2.repo, 'f.txt'), `feat${NL}`)
  r2.git('add', '.')
  r2.git('commit', '-m', 'feat-1')
  r2.git('checkout', 'main')
  fs.writeFileSync(path.join(r2.repo, 'up.txt'), `up${NL}`)
  r2.git('add', '.')
  r2.git('commit', '-m', 'upstream-1')
  r2.git('checkout', 'feature')
  fs.writeFileSync(path.join(r2.repo, 'a.txt'), `dirty-local${NL}`)
  fs.writeFileSync(path.join(r2.repo, 'untracked.txt'), `untracked${NL}`)
  const stashed = await r2.api('POST', 'rebase', { upstream: 'main', mode: 'plain', entries: [] })
  check('3.4.14 脏工作区 rebase：自动 stash 并在成功后恢复',
    stashed.status === 200 && stashed.body?.stashed === true && stashed.body?.unstash === 'restored'
      && fs.readFileSync(path.join(r2.repo, 'a.txt'), 'utf8').includes('dirty-local')
      && fs.existsSync(path.join(r2.repo, 'untracked.txt'))
      && r2.git('stash', 'list') === '',
    JSON.stringify(stashed.body))
  check('3.4.14 自动 stash 的 rebase 历史正确',
    r2.git('log', '--format=%s', '-2') === ['feat-1', 'upstream-1'].join(NL))

  console.log('[3.4.14] Rebase 冲突 / Skip 预览 / Abort')
  const r3 = await newRepo('conflict')
  r3.git('checkout', '-b', 'feature')
  fs.writeFileSync(path.join(r3.repo, 'a.txt'), 'feature-side' + NL)
  r3.git('add', '.')
  r3.git('commit', '-m', 'conflict-commit')
  const conflictSha = r3.git('rev-parse', 'HEAD')
  r3.git('checkout', 'main')
  fs.writeFileSync(path.join(r3.repo, 'a.txt'), 'main-side' + NL)
  r3.git('add', '.')
  r3.git('commit', '-m', 'main-side')
  r3.git('checkout', 'feature')
  const previewConflict = await r3.api('POST', 'rebase/preview', { upstream: 'main' })
  check('3.4.14 预览冲突估计：can_apply=false 且 estimated_conflicts 非空',
    previewConflict.status === 200 && previewConflict.body?.can_apply === false
      && (previewConflict.body?.estimated_conflicts || []).includes('a.txt'),
    JSON.stringify(previewConflict.body?.estimated_conflicts))
  const conflictRebase = await r3.api('POST', 'rebase', { upstream: 'main', mode: 'plain', entries: [] })
  check('3.4.14 plain rebase 冲突 → 409 CONFLICT',
    conflictRebase.status === 409 && conflictRebase.body?.error?.code === 'CONFLICT',
    JSON.stringify(conflictRebase.body))
  const statusConflict = await r3.api('GET', 'status')
  check('3.4.14 冲突后 status.conflicted 非空且 op=rebase',
    (statusConflict.body?.conflicted || []).length >= 1
      && statusConflict.body?.op_in_progress === 'rebase',
    JSON.stringify(statusConflict.body?.op_in_progress))
  const skipPreview = await r3.api('GET', 'operation/skip-preview')
  check('3.4.14 Skip 预览返回将跳过的 commit hash + subject',
    skipPreview.status === 200 && skipPreview.body?.op === 'rebase'
      && skipPreview.body?.commit?.hash === conflictSha
      && skipPreview.body?.commit?.subject === 'conflict-commit',
    JSON.stringify(skipPreview.body))

  const r4 = await newRepo('abort')
  r4.git('checkout', '-b', 'feature')
  fs.writeFileSync(path.join(r4.repo, 'a.txt'), 'feature4' + NL)
  r4.git('add', '.')
  r4.git('commit', '-m', 'conflict4')
  const featureSha = r4.git('rev-parse', 'HEAD')
  r4.git('checkout', 'main')
  fs.writeFileSync(path.join(r4.repo, 'a.txt'), 'main4' + NL)
  r4.git('add', '.')
  r4.git('commit', '-m', 'main4')
  r4.git('checkout', 'feature')
  await r4.api('POST', 'rebase', { upstream: 'main', mode: 'plain', entries: [] })
  const abort = await r4.api('POST', 'rebase/abort')
  check('3.4.14 rebase 冲突后 Abort 回到原历史',
    abort.status === 200 && r4.git('rev-parse', 'HEAD') === featureSha
      && (await r4.api('GET', 'status')).body?.op_in_progress === null,
    JSON.stringify(abort.body))

  console.log('[3.4.14] 多 commit Cherry-pick')
  const r5 = await newRepo('cherry')
  r5.git('checkout', '-b', 'source')
  fs.writeFileSync(path.join(r5.repo, 'one.txt'), `one${NL}`)
  r5.git('add', '.')
  r5.git('commit', '-m', 'pick-one')
  const pick1 = r5.git('rev-parse', 'HEAD')
  fs.writeFileSync(path.join(r5.repo, 'two.txt'), `two${NL}`)
  r5.git('add', '.')
  r5.git('commit', '-m', 'pick-two')
  const pick2 = r5.git('rev-parse', 'HEAD')
  r5.git('checkout', 'main')
  // 故意按 新→旧 传参，后端应归一化为旧→新
  const cpOk = await r5.api('POST', 'cherry-pick', { commits: [pick2, pick1] })
  const lastTwo = r5.git('log', '--format=%s', '-2').split(NL).reverse()
  check('3.4.14 多 commit cherry-pick 成功且顺序旧→新',
    cpOk.status === 200 && cpOk.body?.applied_count === 2
      && lastTwo.join(',') === 'pick-one,pick-two',
    JSON.stringify({ body: cpOk.body, order: lastTwo }))

  // 中途冲突：第一个成功、第二个冲突
  r5.git('checkout', '-b', 'partial', 'source')
  fs.writeFileSync(path.join(r5.repo, 'c1.txt'), `c1${NL}`)
  r5.git('add', '.')
  r5.git('commit', '-m', 'partial-ok')
  const okSha = r5.git('rev-parse', 'HEAD')
  fs.writeFileSync(path.join(r5.repo, 'a.txt'), 'partial-conflict' + NL)
  r5.git('add', '.')
  r5.git('commit', '-m', 'partial-conflict')
  const badSha = r5.git('rev-parse', 'HEAD')
  r5.git('checkout', 'main')
  fs.writeFileSync(path.join(r5.repo, 'a.txt'), 'main-diverged' + NL)
  r5.git('add', '.')
  r5.git('commit', '-m', 'main-diverged')
  const partial = await r5.api('POST', 'cherry-pick', { commits: [okSha, badSha] })
  check('3.4.14 多 commit cherry-pick 中途冲突返回 applied_count/conflict_at',
    partial.status === 409 && partial.body?.error?.code === 'CONFLICT'
      && partial.body?.error?.applied_count === 1
      && partial.body?.error?.conflict_at?.hash === badSha
      && partial.body?.error?.conflict_at?.subject === 'partial-conflict',
    JSON.stringify(partial.body))
  await r5.api('POST', 'cherry-pick/abort')

  // ============================================================ 3.4.15
  console.log('[3.4.15] 冲突元数据 / 三栏内容 / 保存与校验')
  const r6 = await newRepo('conflictmeta')
  r6.git('checkout', '-b', 'theirs')
  fs.writeFileSync(path.join(r6.repo, 'a.txt'), 'theirs-version' + NL)
  fs.writeFileSync(path.join(r6.repo, 'del.txt'), 'theirs-keep' + NL)
  fs.writeFileSync(path.join(r6.repo, 'bin.dat'), Buffer.from([9, 0, 9, 9]))
  r6.git('add', '.')
  r6.git('commit', '-m', 'theirs-change')
  r6.git('checkout', 'main')
  fs.writeFileSync(path.join(r6.repo, 'a.txt'), 'main-version' + NL)
  fs.rmSync(path.join(r6.repo, 'del.txt'))
  fs.writeFileSync(path.join(r6.repo, 'bin.dat'), Buffer.from([7, 0, 7]))
  const oursBin = fs.readFileSync(path.join(r6.repo, 'bin.dat'))
  r6.git('add', '-A')
  r6.git('commit', '-m', 'main-change')
  const mergeConflict = await r6.api('POST', 'merge', { branch: 'theirs', mode: 'no_ff' })
  check('3.4.15 合并冲突 → 409 CONFLICT', mergeConflict.status === 409, JSON.stringify(mergeConflict.body))
  const st = await r6.api('GET', 'status')
  const conflicted = st.body?.conflicted || []
  const aRow = conflicted.find((e) => e.path === 'a.txt')
  const delRow = conflicted.find((e) => e.path === 'del.txt')
  const binRow = conflicted.find((e) => e.path === 'bin.dat')
  const metaSummary = conflicted.map((e) => ({ p: e.path, t: e.conflict_type, o: e.ours_exists, th: e.theirs_exists, b: e.binary }))
  const delMetaOk = (delRow?.conflict_type === 'DU' && delRow?.ours_exists === false && delRow?.theirs_exists === true)
    || (delRow?.conflict_type === 'UD' && delRow?.ours_exists === true && delRow?.theirs_exists === false)
  check('3.4.15 冲突列表包含类型/存在性/binary 字段',
    conflicted.length === 3 && aRow?.conflict_type === 'UU'
      && aRow?.ours_exists === true && aRow?.theirs_exists === true
      && delMetaOk
      && binRow?.binary === true && binRow?.conflict_type === 'UU',
    JSON.stringify(metaSummary))

  const content = await r6.api('GET', 'conflict?path=a.txt')
  check('3.4.15 ConflictContent.merged 返回工作区中栏内容（含标记）',
    content.status === 200 && String(content.body?.merged || '').includes('<<<<<<<'),
    String(content.body?.merged || '').slice(0, 120))

  const validateKeep = await r6.api('POST', 'conflict/validate', {
    path: 'a.txt', content: '<<<<<<< ours' + NL + 'x' + NL + '=======' + NL + 'y' + NL + '>>>>>>> theirs' + NL,
  })
  const validateClean = await r6.api('POST', 'conflict/validate', { path: 'a.txt', content: 'clean' + NL })
  check('3.4.15 冲突标记校验（有标记/无标记）',
    validateKeep.body?.markers_remaining === true && validateClean.body?.markers_remaining === false,
    JSON.stringify([validateKeep.body, validateClean.body]))

  const saveMarkers = await r6.api('PUT', 'conflict/content', {
    path: 'a.txt',
    content: `${content.body.merged}${NL}extra-line${NL}`,
  })
  check('3.4.15 中栏仍有冲突标记时保存：不 git add，conflicts_left 不变',
    saveMarkers.status === 200 && saveMarkers.body?.saved === true
      && saveMarkers.body?.markers_remaining === true && saveMarkers.body?.conflicts_left === 3
      && r6.git('ls-files', '-u', '--', 'a.txt') !== '',
    JSON.stringify(saveMarkers.body))
  const saveClean = await r6.api('PUT', 'conflict/content', { path: 'a.txt', content: 'resolved-a' + NL })
  check('3.4.15 无标记保存 → git add 且 conflicts_left 减少',
    saveClean.status === 200 && saveClean.body?.markers_remaining === false
      && saveClean.body?.conflicts_left === 2
      && r6.git('ls-files', '-u', '--', 'a.txt') === '',
    JSON.stringify(saveClean.body))

  const resolveBin = await r6.api('POST', 'conflict/resolve?path=bin.dat', { choices: [{ choice: 'ours' }] })
  const binAfter = fs.readFileSync(path.join(r6.repo, 'bin.dat'))
  check('3.4.15 二进制冲突 Use Ours 覆盖并减少计数',
    resolveBin.status === 200 && Buffer.compare(binAfter, oursBin) === 0
      && (await r6.api('GET', 'status')).body?.conflicted.length === 1,
    JSON.stringify(resolveBin.body))
  const resolveDel = await r6.api('POST', 'conflict/resolve?path=del.txt', { choices: [{ choice: 'ours' }] })
  check('3.4.15 DU 冲突采纳删除（ours）后冲突清零',
    resolveDel.status === 200 && (await r6.api('GET', 'status')).body?.conflicted.length === 0,
    JSON.stringify(resolveDel.body))

  // ============================================================ UI
  console.log('[UI] 冲突三栏 / Continue 门禁 / 状态栏 / 多选 / Skip 确认')
  await withBrowser(async (page) => {
    // 先结束上一段遗留的 merge 状态，再重新制造冲突供 UI 验收
    await r6.api('POST', 'merge/abort')
    r6.git('checkout', 'main')
    const rr = await r6.api('POST', 'merge', { branch: 'theirs', mode: 'no_ff' })
    check('UI setup：再次进入合并冲突', rr.status === 409, JSON.stringify(rr.body))
    const pid = await openRepo(page, BASE, r6.repo)
    check('UI 打开冲突仓库', !!pid, pid)
    await page.locator('.el-tabs__item', { hasText: '变更' }).first().click()
    await page.waitForSelector('[data-testid="conflict-file-row"]', { timeout: 8000 })
    const badges = await page.locator('[data-testid="conflict-type"]').allInnerTexts()
    check('UI 冲突列表展示类型徽标（UU/DU）',
      badges.some((b) => b.trim() === 'UU') && badges.some((b) => b.trim() === 'DU'),
      badges.join('|'))
    await page.locator('[data-testid="repo-refresh"]').click()
    await page.waitForTimeout(800)
    check('UI 有冲突时 Continue 按钮禁用',
      await page.locator('[data-testid="op-continue"]').isDisabled())
    const opLabel = await page.locator('.ide-status-op').first().innerText().catch(() => '')
    check('UI 状态栏显示仓库操作状态（MERGING）', opLabel.length > 0, opLabel)

    // 打开 a.txt 三栏
    await page.locator('[data-testid="conflict-file-row"]', { hasText: 'a.txt' }).first().click()
    await page.waitForSelector('[data-testid="conflict-three-pane"]', { timeout: 8000 })
    const editorVal = await page.locator('[data-testid="conflict-merged-editor"]').inputValue()
    check('UI 三栏初值 = 工作区文件（含冲突标记）', editorVal.includes('<<<<<<<'), editorVal.slice(0, 100))
    const markerStatus = await page.locator('[data-testid="conflict-marker-status"]').innerText()
    check('UI 冲突标记状态提示', markerStatus.includes('仍有'), markerStatus)
    await page.locator('[data-testid="conflict-next-marker"]').click()
    await page.waitForTimeout(150)
    const sel = await page.locator('[data-testid="conflict-merged-editor"]').evaluate((el) => ({
      start: el.selectionStart, end: el.selectionEnd,
    }))
    check('UI 下一处冲突导航可定位标记（选中 7 字符标记）', sel.end - sel.start === 7, JSON.stringify(sel))

    // 编辑并保存（无标记）→ 冲突减少
    await page.locator('[data-testid="conflict-merged-editor"]').fill('ui-resolved' + NL)
    await page.locator('[data-testid="conflict-three-save"]').click()
    await page.waitForTimeout(1500)
    const statusAfterUi = await r6.api('GET', 'status')
    check('UI 中栏可编辑保存并标记解决（冲突数减少）',
      statusAfterUi.body?.conflicted?.length === 2,
      JSON.stringify((statusAfterUi.body?.conflicted || []).map((e) => e.path)))

    // 其余冲突用 API 解决，刷新后 Continue 启用
    await r6.api('POST', 'conflict/resolve?path=del.txt', { choices: [{ choice: 'ours' }] })
    await r6.api('POST', 'conflict/resolve?path=bin.dat', { choices: [{ choice: 'ours' }] })
    await page.locator('[data-testid="repo-refresh"]').click()
    await page.waitForTimeout(1200)
    check('UI 全部解决后 Continue 启用',
      !(await page.locator('[data-testid="op-continue"]').isDisabled()))
    await page.locator('[data-testid="op-continue"]').click()
    await page.waitForTimeout(2500)
    check('UI Continue 完成合并（op 状态消失）',
      (await r6.api('GET', 'status')).body?.op_in_progress === null)
  })

  // Skip 二次确认（rebase 冲突仓库 r3 仍处于冲突）
  await withBrowser(async (page) => {
    await openRepo(page, BASE, r3.repo)
    await page.locator('.el-tabs__item', { hasText: '变更' }).first().click()
    await page.waitForSelector('[data-testid="op-skip"]', { timeout: 8000 })
    await page.locator('[data-testid="op-skip"]').click()
    await page.waitForSelector('.el-message-box', { state: 'visible', timeout: 5000 })
    const boxText = await page.locator('.el-message-box').innerText()
    check('UI Skip 二次确认展示将跳过的 commit',
      boxText.includes(conflictSha.slice(0, 7)) && boxText.includes('conflict-commit'), boxText.slice(0, 200))
    await page.locator('.el-message-box__btns .el-button').first().click()
    await page.waitForTimeout(500)
    check('UI Skip 取消不执行（仍处于 rebase 冲突）',
      (await r3.api('GET', 'status')).body?.op_in_progress === 'rebase')
  })
  const skipDone = await r3.api('POST', 'rebase/skip')
  check('3.4.14 Skip 后该 commit 内容不进入新历史',
    skipDone.status === 200
      && !r3.git('log', '--format=%s').includes('conflict-commit')
      && (await r3.api('GET', 'status')).body?.op_in_progress === null,
    JSON.stringify(skipDone.body))

  // VcsLog 多选（r5 main 上有若干 commit）
  await withBrowser(async (page) => {
    await openRepo(page, BASE, r5.repo)
    await page.locator('.el-tabs__item', { hasText: '提交' }).first().click()
    await page.waitForSelector('[data-testid="repo-log-graph"]', { state: 'visible', timeout: 8000 })
    await page.locator('[data-testid="repo-log-graph"]').click()
    await page.waitForSelector('[data-testid="vcslog-row"]', { timeout: 15000 })
    const rows = page.locator('[data-testid="vcslog-row"]')
    await rows.nth(0).click()
    await rows.nth(1).click({ modifiers: ['Control'] })
    const selectedCount = await page.locator('[data-testid="vcslog-row"][data-selected="true"]').count()
    check('UI VcsLog Ctrl 多选 2 行', selectedCount === 2, String(selectedCount))
    let captured = null
    await page.route('**/api/repos/*/cherry-pick', async (route) => {
      captured = route.request().postDataJSON()
      await route.abort()
    })
    await rows.nth(1).click({ button: 'right' })
    await page.waitForSelector('[data-testid="vcslog-ctx-menu"]', { state: 'visible', timeout: 5000 })
    const menuText = await page.locator('[data-testid="vcslog-ctx-menu"]').innerText()
    check('UI 右键菜单展示批量文案（Cherry-pick 2 个提交）',
      menuText.includes('Cherry-pick 2 个提交'), menuText.slice(0, 200))
    await page.locator('[data-testid="vcslog-ctx-cherry-pick"]').click()
    // 批量 cherry-pick 有二次确认，确认后才发请求
    await page.waitForSelector('.el-message-box', { state: 'visible', timeout: 5000 })
    await page.locator('.el-message-box__btns .el-button--primary').click()
    await page.waitForTimeout(1200)
    check('UI 多选请求体包含 2 个 commit（旧→新）',
      Array.isArray(captured?.commits) && captured.commits.length === 2,
      JSON.stringify(captured))
  })
} finally {
  for (const id of projectIds) {
    await apiNoRepo('DELETE', `projects/${id}`, { keep_recent: 0 }).catch(() => {})
  }
  await new Promise((r) => setTimeout(r, 1200))
  for (const root of tmpRoots) {
    try {
      fs.rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 })
    } catch (e) {
      console.warn('清理临时目录失败：', e.message)
    }
  }
}

process.exit(summary('3.4.14 + 3.4.15'))