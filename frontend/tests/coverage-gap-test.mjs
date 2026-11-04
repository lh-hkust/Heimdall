/**
 * Heimdall round-5 audit coverage-gap test.
 *
 * Covers the acceptance areas that previous suites left open:
 *   1. 智能切换分支全流程（spec A3/A4）：有未提交变更时切换分支 →
 *      stash → checkout → unstash（API + UI），以及 on_conflict 冲突恢复
 *      （keep_stashed / abort 语义）。
 *   2. Stash 恢复子集：GET/POST/DELETE `/stash` 端点 + UI 面板。
 *   3. Staged diff 端点：`GET /api/repos/{id}/diff/staged`。
 *   4. 安全测试：无 CSRF header 的写操作返回 403；非法 Host 返回 403；
 *      路径遍历（path=../..）返回 400。
 *
 * All fixtures are local (no network), the browser uses localhost +
 * --no-proxy-server, and every scenario is isolated: a thrown exception is
 * recorded as a FAIL and the next scenario still runs.
 */
import { chromium } from 'playwright';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { makeReporter, gitIn, openRepo, pageApi, TEST_PORT } from './helpers.mjs';

const PORT = TEST_PORT;
const BASE = `http://localhost:${PORT}`;
const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-gap-'));

const { check, summary } = makeReporter();

function makeRepo(name) {
  const p = path.join(tmpRoot, name);
  fs.mkdirSync(p, { recursive: true });
  gitIn(p, 'init', '-b', 'main');
  return p;
}

const browser = await chromium.launch({
  channel: 'chrome', headless: true, args: ['--no-proxy-server', '--proxy-bypass-list=*'],
});
try {
  const page = await browser.newPage();
  page.setDefaultTimeout(20000);
  
  await page.goto(`${BASE}/#/`);
  await page.waitForTimeout(1000);
  const csrfToken = await page.locator('meta[name="heimdall-csrf"]').getAttribute('content') || 'test-token';
  await page.evaluate((t) => { window.__heimdallCsrf = t; }, csrfToken);
  
  async function openRepoLocal(p) {
    await page.keyboard.press('Escape').catch(() => {});
    await page.waitForTimeout(200);
    return openRepo(page, BASE, p);
  }
  
  async function api(method, ep, body, csrf) {
    return pageApi(page, method, ep, body, csrf);
  }

  async function closeProject(id) {
    if (!id) return;
    await pageApi(page, 'DELETE', `projects/${id}`).catch(() => {});
  }
  
  /** Scenario isolation: one exception in a scenario must not stop the rest. */
  let scenarioCount = 0;
  async function scenario(label, fn) {
    scenarioCount++;
    try {
      await fn();
    } catch (e) {
      console.log(`  FAIL ${label} 执行异常（已隔离，继续后续场景）: ${String(e).slice(0, 160)}`);
      check(`${label} 未崩溃继续`, false);
    }
  }
  
  // ============================================================
  // S1: 智能切换分支全流程（API）—— stash → checkout → unstash
  // spec A3 切换分支（无冲突）
  // ============================================================
  await scenario('\n[S1] 智能切换分支全流程（API）', async () => {
    console.log('\n[S1] 智能切换分支全流程（API）');
    const repo = makeRepo('s1-smart-checkout');
    fs.writeFileSync(path.join(repo, 'work.txt'), 'base\n');
    fs.writeFileSync(path.join(repo, 'keep.txt'), 'keep\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'base');
    // Create target branch with the same base so unstash cannot conflict.
    gitIn(repo, 'checkout', '-b', 'feature-s1');
    fs.writeFileSync(path.join(repo, 'feature.txt'), 'feature work\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'feature base');
    gitIn(repo, 'checkout', 'main');
    // Dirty the workspace on main.
    fs.writeFileSync(path.join(repo, 'work.txt'), 'local change\n');
    const id = await openRepoLocal(repo);
    check('S1 打开仓库成功', !!id);
  
    const co = await api('POST', `repos/${id}/branches/checkout`, {
      branch: 'feature-s1', strategy: 'smart', on_conflict: 'keep_stashed',
    });
    check('S1 智能切换返回 200', co.status === 200);
    check('S1 had_changes 为 true', co.body?.had_changes === true);
    check('S1 stash 已创建', co.body?.stash_created === true);
    check('S1 unstash 成功', co.body?.unstash_success === true);
    check('S1 无冲突', (co.body?.conflicts || []).length === 0);
    check('S1 final_state restored', co.body?.final_state === 'restored');
  
    const head = await api('GET', `repos/${id}/head`);
    check('S1 已切换到 feature-s1', head.body?.branch === 'feature-s1');
    // The stashed change must be back in the working tree after pop.
    check('S1 工作区变更已恢复', fs.readFileSync(path.join(repo, 'work.txt'), 'utf8') === 'local change\n');
    const st = await api('GET', `repos/${id}/status`);
    check('S1 变更列表仍显示 work.txt', (st.body.unstaged || []).some((e) => e.path === 'work.txt'));
    await closeProject(id).catch(() => {});
  });
  
  // ============================================================
  // S2: 智能切换 on_conflict=keep_stashed —— 冲突时保留 stash 供恢复
  // spec A4 切换分支（有冲突）
  // ============================================================
  await scenario('\n[S2] 智能切换冲突（keep_stashed）', async () => {
    console.log('\n[S2] 智能切换冲突（keep_stashed）');
    const repo = makeRepo('s2-conflict-keep');
    fs.writeFileSync(path.join(repo, 'shared.txt'), 'base\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'base');
    // Target branch modifies shared.txt differently.
    gitIn(repo, 'checkout', '-b', 'feature-s2');
    fs.writeFileSync(path.join(repo, 'shared.txt'), 'feature version\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'feature change');
    gitIn(repo, 'checkout', 'main');
    // Local workspace change on main for the same file → pop will conflict.
    fs.writeFileSync(path.join(repo, 'shared.txt'), 'main local change\n');
    const id = await openRepoLocal(repo);
    check('S2 打开仓库成功', !!id);
  
    const co = await api('POST', `repos/${id}/branches/checkout`, {
      branch: 'feature-s2', strategy: 'smart', on_conflict: 'keep_stashed',
    });
    // With keep_stashed the checkout itself succeeds but the change stays stashed.
    check('S2 智能切换返回 200（keep_stashed 不视为失败）', co.status === 200);
    check('S2 stash 已创建', co.body?.stash_created === true);
    check('S2 unstash 未成功（冲突保留）', co.body?.unstash_success === false);
    check('S2 final_state kept_stashed', co.body?.final_state === 'kept_stashed');
    check('S2 冲突列表非空', (co.body?.conflicts || []).length > 0);
  
    const head = await api('GET', `repos/${id}/head`);
    check('S2 已切换到 feature-s2', head.body?.branch === 'feature-s2');
  
    // The stash must still exist and be listed by the recovery sub-set.
    const stashList = await api('GET', `repos/${id}/stash`);
    check('S2 stash 列表非空（变更保留在 stash 中）', Array.isArray(stashList.body) && stashList.body.length > 0);
    await closeProject(id).catch(() => {});
  });
  
  // ============================================================
  // S3: 智能切换 on_conflict=abort —— 冲突时回滚到原分支
  // ============================================================
  await scenario('\n[S3] 智能切换冲突（abort 回滚）', async () => {
    console.log('\n[S3] 智能切换冲突（abort 回滚）');
    const repo = makeRepo('s3-conflict-abort');
    fs.writeFileSync(path.join(repo, 'shared.txt'), 'base\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'base');
    gitIn(repo, 'checkout', '-b', 'feature-s3');
    fs.writeFileSync(path.join(repo, 'shared.txt'), 'feature version\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'feature change');
    gitIn(repo, 'checkout', 'main');
    fs.writeFileSync(path.join(repo, 'shared.txt'), 'main local change\n');
    const id = await openRepoLocal(repo);
    check('S3 打开仓库成功', !!id);
  
    const co = await api('POST', `repos/${id}/branches/checkout`, {
      branch: 'feature-s3', strategy: 'smart', on_conflict: 'abort',
    });
    // abort semantics: the switch is rolled back and an error is returned.
    // NOTE (round-5 audit): the spec requires `git checkout -f` back to the
    // original branch (discarding conflict markers) before restoring the stash,
    // but the implementation performs a non-force checkout (which cannot move
    // off the conflicted target branch) and the follow-up stash apply fails
    // ("could not write index"). The checks below truthfully assert the spec
    // contract — they surface a genuine backend defect.
    check('S3 冲突 abort 返回 4xx（切换失败回滚）', co.status >= 400);
    const head = await api('GET', `repos/${id}/head`);
    check('S3 仍停留在 main', head.body?.branch === 'main');
    check('S3 本地变更仍在工作区', fs.readFileSync(path.join(repo, 'shared.txt'), 'utf8') === 'main local change\n');
    await closeProject(id).catch(() => {});
  });
  
  // ============================================================
  // S4: Stash 恢复子集 —— 创建 → 列表 → 应用 → 删除（API）
  // ============================================================
  await scenario('\n[S4] Stash 恢复子集（API）', async () => {
    console.log('\n[S4] Stash 恢复子集（API）');
    const repo = makeRepo('s4-stash');
    fs.writeFileSync(path.join(repo, 'a.txt'), 'base\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'base');
    fs.writeFileSync(path.join(repo, 'a.txt'), 'stashed change\n');
    fs.writeFileSync(path.join(repo, 'untracked-stash.txt'), 'untracked\n');
    const id = await openRepoLocal(repo);
    check('S4 打开仓库成功', !!id);
  
    // GET: empty stash list initially.
    const empty = await api('GET', `repos/${id}/stash`);
    check('S4 初始 stash 列表为空', Array.isArray(empty.body) && empty.body.length === 0);
  
    // POST: create stash (include_untracked).
    const created = await api('POST', `repos/${id}/stash`, { message: 'gap-test-stash', include_untracked: true });
    check('S4 创建 stash 返回 200', created.status === 200);
  
    // GET: stash listed with id 0 and message.
    const listed = await api('GET', `repos/${id}/stash`);
    check('S4 列表非空', Array.isArray(listed.body) && listed.body.length === 1);
    check('S4 stash id 为 0', listed.body[0]?.id === 0);
    // NOTE (round-5 audit): the backend parses `git stash list` with a split
    // that keeps the leading tab in the remainder, so `message` receives the
    // relative time and `date` stays empty. The check below truthfully asserts
    // the spec behavior (message must contain the stash subject).
    check('S4 stash 消息正确', (listed.body[0]?.message || '').includes('gap-test-stash'));
  
    // After stash push the working tree is clean of those changes.
    check('S4 stash 后 a.txt 已恢复 HEAD 内容', fs.readFileSync(path.join(repo, 'a.txt'), 'utf8') === 'base\n');
  
    // POST /stash/0: apply (drop=false) restores the change.
    // NOTE (round-5 audit): the apply/drop handlers declare two separate
    // `AxumPath` extractors on the route `/repos/:id/stash/:stash_id`, which
    // axum rejects at runtime ("must be extracted with a tuple Path<(_, _)>")
    // and returns HTTP 500. These checks truthfully assert the spec contract.
    const applied = await api('POST', `repos/${id}/stash/0`, { drop: false });
    check('S4 应用 stash 返回 200', applied.status === 200);
    check('S4 应用后 a.txt 恢复为暂存内容', fs.readFileSync(path.join(repo, 'a.txt'), 'utf8') === 'stashed change\n');
  
    // DELETE /stash/0: drop the stash.
    const dropped = await api('DELETE', `repos/${id}/stash/0`);
    check('S4 删除 stash 返回 200', dropped.status === 200);
    const afterDrop = await api('GET', `repos/${id}/stash`);
    check('S4 删除后 stash 列表为空', Array.isArray(afterDrop.body) && afterDrop.body.length === 0);
    await closeProject(id).catch(() => {});
  });
  
  // ============================================================
  // S5: Stash 恢复 UI 面板 —— 列表显示 + 应用 + 删除
  // ============================================================
  await scenario('\n[S5] Stash 恢复 UI 面板', async () => {
    console.log('\n[S5] Stash 恢复 UI 面板');
    const repo = makeRepo('s5-stash-ui');
    fs.writeFileSync(path.join(repo, 'u.txt'), 'base\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'base');
    fs.writeFileSync(path.join(repo, 'u.txt'), 'ui change\n');
    const id = await openRepoLocal(repo);
    check('S5 打开仓库成功', !!id);
    // Create a stash via API so the UI panel has something to render.
    await api('POST', `repos/${id}/stash`, { message: 'ui-stash-marker', include_untracked: true });
    // Reload the UI store (loadAll reloads the stash list) so the panel count
    // reflects the stash created through the API.
    await page.locator('.topbar button', { hasText: '刷新' }).click();
    await page.waitForTimeout(1500);
  
    // The topbar stash button opens the Stash dialog (Phase 2: StashDialog).
    const stashButton = page.locator('.topbar button', { hasText: 'Stash' });
    await stashButton.click().catch(() => {});
    await page.waitForTimeout(800);
    const panelText = await page.locator('.el-dialog .stash-list').innerText().catch(() => '');
    check('S5 Stash 面板显示消息', panelText.includes('ui-stash-marker'));
    check('S5 Stash 面板提供应用按钮', await page.locator('.el-dialog .stash-list button', { hasText: '应用' }).count() > 0);
    check('S5 Stash 面板提供删除按钮', await page.locator('.el-dialog .stash-list button', { hasText: '删除' }).count() > 0);
  
    // Click 删除 and verify the stash is gone.
    await page.locator('.el-dialog .stash-list button', { hasText: '删除' }).first().click();
    await page.waitForTimeout(1200);
    const afterDrop = await api('GET', `repos/${id}/stash`);
    check('S5 UI 删除后 stash 列表为空', Array.isArray(afterDrop.body) && afterDrop.body.length === 0);
    await closeProject(id).catch(() => {});
  });
  
  // ============================================================
  // S6: 智能切换 UI 全流程 —— 分支选择器对话框
  // ============================================================
  await scenario('\n[S6] 智能切换 UI 全流程', async () => {
    console.log('\n[S6] 智能切换 UI 全流程');
    const repo = makeRepo('s6-smart-ui');
    fs.writeFileSync(path.join(repo, 'w.txt'), 'base\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'base');
    gitIn(repo, 'checkout', '-b', 'feature-s6');
    // Feature branch must NOT touch w.txt, otherwise the stash pop conflicts
    // and the UI dialog flow would end in a keep_stashed state instead of a
    // clean stash → checkout → unstash cycle (spec A3).
    fs.writeFileSync(path.join(repo, 'feature-only.txt'), 'feature work\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'feature work');
    gitIn(repo, 'checkout', 'main');
    fs.writeFileSync(path.join(repo, 'w.txt'), 'local change\n');
    const id = await openRepoLocal(repo);
    check('S6 打开仓库成功', !!id);
  
    // Open the branch dropdown and select the target branch. Because the
    // workspace has changes, the smart-checkout dialog must appear.
    const branchBtn = page.locator('.branch-selector button').first();
    await branchBtn.click();
    await page.waitForSelector('.el-dropdown-menu', { state: 'visible' });
    await page.locator('.el-dropdown-menu__item', { hasText: 'feature-s6' }).click();
    await page.waitForSelector('.el-dialog', { state: 'visible', timeout: 8000 });
    // 页面上可能残留此前打开过的隐藏 el-dialog（Element Plus 默认不销毁 DOM），
    // 直接 page.locator('.el-dialog') 会命中多个而触发 strict 模式异常；
    // 必须按标题定位本次的“切换分支”对话框。
    const checkoutDialog = page.locator('.el-dialog', { hasText: '切换分支' }).first();
    const dialogText = await checkoutDialog.innerText().catch(() => '');
    check('S6 智能切换对话框出现', dialogText.includes('智能切换') && dialogText.includes('强制切换'));
    // Default strategy is 智能切换; confirm.
    await checkoutDialog.locator('.el-button--primary', { hasText: '确认切换' }).click();
    await page.waitForTimeout(2500);
  
    const head = await api('GET', `repos/${id}/head`);
    check('S6 已切换到 feature-s6', head.body?.branch === 'feature-s6');
    const st = await api('GET', `repos/${id}/status`);
    check('S6 变更恢复到目标分支工作区', (st.body.unstaged || []).some((e) => e.path === 'w.txt'));
    await closeProject(id).catch(() => {});
  });
  
  // ============================================================
  // S7: Staged diff 端点 —— 暂存后 GET /diff/staged
  // ============================================================
  await scenario('\n[S7] Staged diff 端点', async () => {
    console.log('\n[S7] Staged diff 端点');
    const repo = makeRepo('s7-staged-diff');
    fs.writeFileSync(path.join(repo, 'd.txt'), 'line1\nline2\nline3\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'base');
    fs.writeFileSync(path.join(repo, 'd.txt'), 'line1\nCHANGED2\nline3\nNEW LINE\n');
    const id = await openRepoLocal(repo);
    check('S7 打开仓库成功', !!id);
    // Stage the change, then diff must reflect it.
    const stageRes = await api('POST', `repos/${id}/stage`, { files: ['d.txt'] });
    check('S7 暂存返回 200', stageRes.status === 200);
    const staged = await api('GET', `repos/${id}/diff/staged?path=d.txt`);
    check('S7 /diff/staged 返回 200', staged.status === 200);
    check('S7 staged diff 非二进制', staged.body?.binary === false);
    const rightText = (staged.body?.right_lines || []).map((l) => l.text).join('\n');
    const leftText = (staged.body?.left_lines || []).map((l) => l.text).join('\n');
    check('S7 staged diff 右侧含新增 CHANGED2', rightText.includes('CHANGED2'));
    check('S7 staged diff 右侧含新增 NEW LINE', rightText.includes('NEW LINE'));
    check('S7 staged diff 左侧含删除 line2', leftText.includes('line2'));
    // Unstaged diff on the same file must now be empty (change is fully staged).
    const unstaged = await api('GET', `repos/${id}/diff?path=d.txt`);
    const unstagedRight = (unstaged.body?.right_lines || []).map((l) => l.text).join('\n');
    check('S7 unstaged diff 为空（变更已全部暂存）', !unstagedRight.includes('CHANGED2'));
    await closeProject(id).catch(() => {});
  });
  
  // ============================================================
  // S8: 安全 —— 无 CSRF header 的写操作返回 403
  // ============================================================
  await scenario('\n[S8] CSRF 拒绝（无 header 写操作返回 403）', async () => {
    console.log('\n[S8] CSRF 拒绝（无 header 写操作返回 403）');
    const repo = makeRepo('s8-csrf');
    fs.writeFileSync(path.join(repo, 'c.txt'), 'base\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'base');
    fs.writeFileSync(path.join(repo, 'c.txt'), 'change\n');
    const id = await openRepoLocal(repo);
    check('S8 打开仓库成功', !!id);
  
    // POST without the X-Heimdall-CSRF header must be rejected with 403.
    const noCsrf = await page.evaluate(async (rid) => {
      const res = await fetch(`/api/repos/${rid}/stage`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ files: ['c.txt'] }),
      });
      return { status: res.status, body: await res.json().catch(() => null) };
    }, id);
    check('S8 无 CSRF 的 stage 返回 403', noCsrf.status === 403);
    check('S8 错误码 FORBIDDEN', noCsrf.body?.error?.code === 'FORBIDDEN');
    check('S8 文件未被暂存', fs.readFileSync(path.join(repo, 'c.txt'), 'utf8') === 'change\n');
  
    // Wrong token must also be rejected.
    const wrongCsrf = await page.evaluate(async (rid) => {
      const res = await fetch(`/api/repos/${rid}/stage`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': 'definitely-wrong' },
        body: JSON.stringify({ files: ['c.txt'] }),
      });
      return res.status;
    }, id);
    check('S8 错误 CSRF token 返回 403', wrongCsrf === 403);
  
    // Correct token still works.
    const okCsrf = await api('POST', `repos/${id}/stage`, { files: ['c.txt'] });
    check('S8 携带正确 CSRF 的 stage 返回 200', okCsrf.status === 200);
    await closeProject(id).catch(() => {});
  });
  
  // ============================================================
  // S9: 安全 —— Host 校验（非法 Host 返回 403）
  // ============================================================
  await scenario('\n[S9] Host 校验', async () => {
    console.log('\n[S9] Host 校验');
    const { request } = await import('node:http');
    const repo = makeRepo('s9-host');
    fs.writeFileSync(path.join(repo, 'h.txt'), 'base\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'base');
    fs.writeFileSync(path.join(repo, 'h.txt'), 'change\n');
    const id = await openRepoLocal(repo);
    check('S9 打开仓库成功', !!id);
  
    // The Host header is a forbidden header in browser fetch and in Node's
    // fetch (both silently drop it), so the DNS-rebinding guard can only be
    // exercised through a raw HTTP request that controls the Host header.
    function rawPost(hostHeader) {
      return new Promise((resolve, reject) => {
        const body = JSON.stringify({ files: ['h.txt'] });
        const req = request(
          {
            host: 'localhost',
            port: PORT,
            path: `/api/repos/${id}/stage`,
            method: 'POST',
            headers: {
              'Content-Type': 'application/json',
              'X-Heimdall-CSRF': csrfToken,
              Host: hostHeader,
              'Content-Length': Buffer.byteLength(body),
            },
          },
          (res) => {
            let data = '';
            res.on('data', (c) => { data += c; });
            res.on('end', () => {
              let j = null;
              try { j = JSON.parse(data); } catch { j = { _raw: data }; }
              resolve({ status: res.statusCode, body: j });
            });
          }
        );
        req.on('error', reject);
        req.end(body);
      });
    }
  
    // A request with a foreign Host header must be rejected (DNS-rebinding guard).
    const badHost = await rawPost('evil.example.com');
    check('S9 非法 Host 的写操作返回 403', badHost.status === 403);
    check('S9 非法 Host 错误码 FORBIDDEN', badHost.body?.error?.code === 'FORBIDDEN');
    // The file must NOT have been staged by the rejected request.
    const stAfter = await api('GET', `repos/${id}/status`);
    check('S9 非法 Host 请求未产生副作用', !(stAfter.body.staged || []).some((e) => e.path === 'h.txt'));
  
    // A correct localhost Host still works.
    const goodHost = await rawPost(`localhost:${PORT}`);
    check('S9 合法 Host 的写操作返回 200', goodHost.status === 200);
    await closeProject(id).catch(() => {});
  });
  
  // ============================================================
  // S10: 安全 —— 路径遍历（path=../.. 返回 400）
  // ============================================================
  await scenario('\n[S10] 路径遍历防护', async () => {
    console.log('\n[S10] 路径遍历防护');
    const repo = makeRepo('s10-traversal');
    fs.writeFileSync(path.join(repo, 't.txt'), 'base\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'base');
    const id = await openRepoLocal(repo);
    check('S10 打开仓库成功', !!id);
  
    // Diff with a traversal path must be rejected (400 INVALID_PATH).
    const trav = await api('GET', `repos/${id}/diff?path=${encodeURIComponent('../../etc/passwd')}`);
    check('S10 路径遍历 diff 返回 4xx', trav.status >= 400 && trav.status < 500);
    check('S10 错误码 INVALID_PATH', trav.body?.error?.code === 'INVALID_PATH' || trav.body?.code === 'INVALID_PATH');
  
    // File-content endpoint with traversal must also be rejected.
    const travFile = await api('GET', `repos/${id}/file?path=${encodeURIComponent('../x.txt')}`);
    check('S10 路径遍历 file 返回 4xx', travFile.status >= 400 && travFile.status < 500);
  
    // A normal path still works.
    const ok = await api('GET', `repos/${id}/diff?path=t.txt`);
    check('S10 正常路径 diff 返回 200', ok.status === 200);
    await closeProject(id).catch(() => {});
  });
  
  console.log(`\n共执行 ${scenarioCount} 个场景（每个场景均独立隔离，单个失败不中断整体）`);
} finally {
  await browser.close().catch(() => {});
}
process.exit(summary('覆盖缺口测试'));
