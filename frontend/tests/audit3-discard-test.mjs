// Audit B round-3 focused check: file discard (回滚) UI flow — A7/A40/A41
// spec semantics through real UI interactions (complements the API-level
// checks in comprehensive-harness.mjs):
//   A7  : unstaged rollback — confirm box lists file → content restored to HEAD
//   A40 : staged file — "回滚选中" button disabled + tooltip "请先取消暂存"
//   A41 : untracked — strong confirm (将删除文件，不可恢复) → file deleted
// Plus: clean baseline (no selection → disabled), staged+unstaged mix
// (disabled), and unstage-then-rollback full flow.
//
// NOTE on backend status cache: GET /status caches results for 2s and only
// invalidates on write API calls; external file edits don't mark dirty. The
// helpers below therefore refresh + poll with waits >= cache TTL.
import { chromium } from 'playwright';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { makeReporter, gitIn, TEST_PORT, projectIdByPath } from './helpers.mjs';

const PORT = TEST_PORT;
const BASE = `http://localhost:${PORT}`;
const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'audit3-discard-'));
const repoPath = path.join(tmpRoot, 'repo');
fs.mkdirSync(repoPath, { recursive: true });
function g(...a) {
  return gitIn(repoPath, ...a);
}
g('init', '-b', 'main');
fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a-base\n');
fs.writeFileSync(path.join(repoPath, 's.txt'), 's-base\n');
g('add', '.');
g('commit', '-m', 'base');

const browser = await chromium.launch({
  channel: 'chrome', headless: true, args: ['--no-proxy-server', '--proxy-bypass-list=*'],
});
const { check, summary } = makeReporter();
try {
  const page = await browser.newPage();
  page.setDefaultTimeout(20000);
  await page.goto(BASE);
  await page.waitForTimeout(1000);

  async function tryWait(fn, timeout = 6000) {
    try { await fn({ timeout }); return true; } catch (e) { return false; }
  }
  // Poll until the discard button reaches the expected disabled state (Vue
  // reactivity + emitSelection can lag a tick behind a checkbox click).
  async function waitDiscardDisabled(expected, timeout = 5000) {
    return tryWait(() => page.waitForFunction((exp) => {
      const btns = Array.from(document.querySelectorAll('.ops .el-button--danger'));
      const btn = btns.find((b) => b.textContent.includes('回滚选中'));
      return !!btn && btn.disabled === exp;
    }, expected, { timeout: timeout }), timeout + 1000);
  }

  // ---- open repo through the picker ----
  await page.locator('.welcome-btn').first().click();
  await page.waitForSelector('.el-dialog', { state: 'visible' });
  await page.waitForTimeout(800);
  await page.locator('input[placeholder="当前路径"]').fill(repoPath);
  await page.waitForTimeout(300);
  await page.click('.el-dialog .toolbar .el-button--primary');
  await page.waitForTimeout(2500);
  const id = await projectIdByPath(page, repoPath);
  check('repo opened', !!id);

  const discardBtn = page.locator('.ops .el-button--danger', { hasText: '回滚选中' });
  const list = page.locator('.change-list');

  async function refresh() {
    await page.locator('.topbar button', { hasText: '刷新' }).click();
  }
  function rowInGroup(file, groupLabel) {
    return list.locator('.group', { hasText: groupLabel }).last().locator('.file-row', { hasText: file });
  }
  async function selectFile(file, groupLabel) {
    await rowInGroup(file, groupLabel).locator('.el-checkbox').click();
    // Wait for the checkbox v-model update + emitSelection to propagate before
    // asserting button state (Vue reactive update can lag a tick behind the click).
    await page.waitForTimeout(300);
  }
  // Poll for a file to appear in a group, refreshing until found (2s cache TTL
  // means one retry after refresh is usually enough).
  async function waitFileInGroup(file, groupLabel, maxTries = 4) {
    for (let i = 0; i < maxTries; i++) {
      if (await tryWait(() => rowInGroup(file, groupLabel).waitFor({ state: 'visible' }), 4000)) return true;
      await refresh();
      await new Promise((r) => setTimeout(r, 2200));
    }
    return false;
  }
  async function goneFromGroup(file, groupLabel) {
    return tryWait(() => page.waitForFunction(([f, gl]) => {
      for (const grp of document.querySelectorAll('.change-list .group')) {
        if (grp.innerText.includes(gl) && grp.innerText.includes(f)) return false;
      }
      return true;
    }, [file, groupLabel], { timeout: 8000 }), 9000);
  }
  async function confirmBoxText() {
    if (!(await tryWait(() => page.waitForSelector('.el-message-box', { state: 'visible' }), 8000))) return '';
    return (await page.locator('.el-message-box').innerText().catch(() => '')) || '';
  }
  async function clickConfirm() {
    return tryWait(() => page.locator('.el-message-box__btns .el-button--primary').click(), 8000);
  }
  async function newToast(text) {
    const before = await page.locator('.el-message', { hasText: text }).count();
    return tryWait(() => page.waitForFunction(([t, n]) => {
      return Array.from(document.querySelectorAll('.el-message')).filter((m) => m.innerText.includes(t)).length > n;
    }, [text, before], { timeout: 6000 }), 7000);
  }

  // ============================================================
  // S1: clean baseline — nothing selected → 回滚选中 disabled
  // ============================================================
  console.log('\n[S1] 干净仓库基线：无选择时回滚按钮禁用');
  await tryWait(() => page.waitForSelector('.change-list'));
  check('S1 无变更时回滚按钮禁用', await waitDiscardDisabled(true));

  // ============================================================
  // S2 (A7): unstaged file rollback via UI
  // ============================================================
  console.log('\n[S2] A7 已修改文件回滚（UI）');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a-change\n');
  check('S2 修改后 a.txt 出现在已修改列表', await waitFileInGroup('a.txt', '已修改'));
  await selectFile('a.txt', '已修改');
  check('S2 选择后回滚按钮可用', await waitDiscardDisabled(false));
  await discardBtn.click();
  const box2 = await confirmBoxText();
  check('S2 确认框标题为"回滚变更"', box2.includes('回滚变更') || box2.includes('回滚'));
  check('S2 确认框列出文件名 a.txt', box2.includes('a.txt'));
  check('S2 点击确认', await clickConfirm());
  check('S2 回滚成功提示出现', await newToast('回滚成功'));
  check('S2 a.txt 内容恢复到 HEAD', fs.readFileSync(path.join(repoPath, 'a.txt'), 'utf8') === 'a-base\n');
  check('S2 变更列表中 a.txt 消失', await goneFromGroup('a.txt', '已修改'));
  check('S2 回滚后按钮重新禁用', await waitDiscardDisabled(true));

  // ============================================================
  // S3 (A41): untracked strong confirm via UI
  // ============================================================
  console.log('\n[S3] A41 未跟踪文件回滚（强确认）');
  fs.writeFileSync(path.join(repoPath, 'untracked.txt'), 'new file\n');
  check('S3 未跟踪文件出现在列表', await waitFileInGroup('untracked.txt', '未跟踪'));
  await selectFile('untracked.txt', '未跟踪');
  check('S3 选择未跟踪后回滚按钮可用', await waitDiscardDisabled(false));
  await discardBtn.click();
  const box3 = await confirmBoxText();
  check('S3 强确认框提示删除且不可恢复', box3.includes('删除') && box3.includes('不可恢复'));
  check('S3 强确认框列出文件名', box3.includes('untracked.txt'));
  check('S3 点击确认', await clickConfirm());
  check('S3 回滚成功提示出现', await newToast('回滚成功'));
  check('S3 未跟踪文件已被删除', !fs.existsSync(path.join(repoPath, 'untracked.txt')));
  check('S3 变更列表中 untracked.txt 消失', await goneFromGroup('untracked.txt', '未跟踪'));

  // ============================================================
  // S4 (A40): staged file → 回滚选中 disabled + tooltip hint
  // ============================================================
  console.log('\n[S4] A40 已暂存文件回滚被禁用');
  fs.writeFileSync(path.join(repoPath, 's.txt'), 's-change\n');
  check('S4 修改后 s.txt 出现在已修改列表', await waitFileInGroup('s.txt', '已修改'));
  await selectFile('s.txt', '已修改');
  check('S4 选择未暂存时回滚按钮可用', await waitDiscardDisabled(false));
  await page.locator('.ops .el-button', { hasText: '暂存选中' }).click();
  check('S4 暂存成功提示出现', await newToast('暂存成功'));
  check('S4 暂存后 s.txt 出现在已暂存列表', await waitFileInGroup('s.txt', '已暂存'));
  check('S4 暂存后（未选择）回滚按钮禁用', await waitDiscardDisabled(true));
  // Select the staged file: 回滚选中 must stay disabled (A40 禁用语义).
  await selectFile('s.txt', '已暂存');
  check('S4 选中已暂存文件后回滚按钮禁用', await waitDiscardDisabled(true));
  // Tooltip "请先取消暂存" on hover. The 回滚选中 button itself is disabled, so
  // hover the el-tooltip trigger span wrapper (element-plus shows the popper on
  // pointerenter of the trigger; hovering a disabled native button can be a no-op).
  let tooltipText = '';
  const tooltipTrigger = page.locator('.ops .el-tooltip__trigger').first();
  const triggerOk = await tryWait(() => tooltipTrigger.waitFor({ state: 'visible' }), 5000);
  if (triggerOk) {
    await tooltipTrigger.hover();
    // Wait for Vue reactivity + the tooltip open animation before reading text.
    const tooltipOk = await tryWait(() =>
      page.locator('.el-popper:visible', { hasText: '请先取消暂存' }).first().waitFor({ state: 'visible' }), 5000);
    if (tooltipOk) {
      tooltipText = (await page.locator('.el-popper:visible').last().innerText().catch(() => '')) || '';
    }
    await page.mouse.move(0, 0).catch(() => {});
  }
  check('S4 悬停显示"请先取消暂存"提示', tooltipText.includes('请先取消暂存') || tooltipText.includes('取消暂存'));
  check('S4 已暂存文件内容保持不变', fs.readFileSync(path.join(repoPath, 's.txt'), 'utf8') === 's-change\n');
  check('S4 文件仍在已暂存列表', await tryWait(() => rowInGroup('s.txt', '已暂存').waitFor({ state: 'visible' }), 6000));

  // ============================================================
  // S5: staged + unstaged mix selected → 回滚选中 disabled
  // ============================================================
  console.log('\n[S5] 同时选中已暂存+已修改 → 回滚禁用');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a-change2\n');
  check('S5 修改后 a.txt 出现在已修改列表', await waitFileInGroup('a.txt', '已修改'));
  // s.txt (staged) is still selected from S4; select a.txt too.
  await selectFile('a.txt', '已修改');
  check('S5 混合选择时回滚按钮禁用', await waitDiscardDisabled(true));
  check('S5 文件内容未被改动', fs.readFileSync(path.join(repoPath, 'a.txt'), 'utf8') === 'a-change2\n');

  // ============================================================
  // S6: unstage then rollback staged file (full restore to HEAD)
  // ============================================================
  console.log('\n[S6] 取消暂存后回滚已暂存文件');
  // Deselect a.txt so the staged s.txt is the only selected file for unstage.
  await selectFile('a.txt', '已修改');
  await page.locator('.ops .el-button', { hasText: '取消暂存' }).click();
  check('S6 取消暂存成功提示出现', await newToast('取消暂存成功'));
  check('S6 取消暂存后 s.txt 移入已修改', await waitFileInGroup('s.txt', '已修改'));
  await selectFile('s.txt', '已修改');
  check('S6 选择 s.txt 后回滚按钮可用', await waitDiscardDisabled(false));
  await discardBtn.click();
  const box6 = await confirmBoxText();
  check('S6 确认框列出 s.txt', box6.includes('s.txt'));
  check('S6 点击确认', await clickConfirm());
  check('S6 回滚成功提示出现', await newToast('回滚成功'));
  check('S6 s.txt 内容恢复到 HEAD', fs.readFileSync(path.join(repoPath, 's.txt'), 'utf8') === 's-base\n');
  check('S6 变更列表中 s.txt 消失', await goneFromGroup('s.txt', '已修改'));
} finally {
  await browser.close().catch(() => {});
}

process.exit(summary('audit3-discard'));
