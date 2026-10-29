import { chromium } from 'playwright';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { makeReporter, gitIn, nodeApi, TEST_PORT, projectIdByPath } from './helpers.mjs';

const PORT = TEST_PORT;
const BASE = `http://localhost:${PORT}`;
const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'a40a41-final-'));
const { check, summary } = makeReporter();
async function api(method, ep, body, csrf) {
  // Node-side fetch (matches the original suite): the CSRF token is passed
  // explicitly, and the Host header is derived from the BASE URL.
  const res = await nodeApi(BASE, method, ep, body, csrf);
  return res;
}

const browser = await chromium.launch({ channel: 'chrome', headless: true, args: ['--no-proxy-server', '--proxy-bypass-list=*'] });
try {
  const page = await browser.newPage();
  page.setDefaultTimeout(20000);
  await page.goto(BASE);
  const csrf = await page.locator('meta[name="heimdall-csrf"]').getAttribute('content') || 't';
  await page.evaluate((t) => { window.__heimdallCsrf = t; }, csrf);
  await page.waitForTimeout(500);
  
  // ===== A40 API semantics =====
  console.log('\n[A40] 回滚已暂存文件（禁用语义）');
  {
    const repo = path.join(tmpRoot, 'a40');
    fs.mkdirSync(repo, { recursive: true });
    gitIn(repo, 'init', '-b', 'main');
    fs.writeFileSync(path.join(repo, 's.txt'), 'base\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'base');
    fs.writeFileSync(path.join(repo, 's.txt'), 'staged change\n');
    const opened = await api('POST', 'projects', { path: repo }, csrf);
    const id = opened.body?.id;
    await api('POST', `repos/${id}/stage`, { files: ['s.txt'] }, csrf);
    const rev = await api('POST', `repos/${id}/discard`, { files: ['s.txt'] }, csrf);
    check('A40 回滚已暂存文件返回 4xx', rev.status >= 400 && rev.status < 500);
    const errMsg = rev.body?.error?.message || rev.body?.message || '';
    check('A40 错误提示含"取消暂存"', errMsg.includes('取消暂存'));
    const stAfter = await api('GET', `repos/${id}/status`, undefined, csrf);
    check('A40 文件仍在暂存列表', (stAfter.body.staged || []).some((e) => e.path === 's.txt'));
    check('A40 文件内容保持不变', fs.readFileSync(path.join(repo, 's.txt'), 'utf8') === 'staged change\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'reset', '-q', 'HEAD', '--', 's.txt');
    fs.writeFileSync(path.join(repo, 's.txt'), 'worktree change\n');
    const rev2 = await api('POST', `repos/${id}/discard`, { files: ['s.txt'] }, csrf);
    check('A40 未暂存文件回滚仍返回 200', rev2.status === 200);
  }
  
  // ===== A41 API semantics =====
  console.log('\n[A41] 回滚未跟踪文件（强确认）');
  {
    const repo = path.join(tmpRoot, 'a41');
    fs.mkdirSync(repo, { recursive: true });
    gitIn(repo, 'init', '-b', 'main');
    fs.writeFileSync(path.join(repo, 'tracked.txt'), 'base\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'base');
    fs.writeFileSync(path.join(repo, 'untracked.txt'), 'will be removed\n');
    const opened = await api('POST', 'projects', { path: repo }, csrf);
    const id = opened.body?.id;
    const revNo = await api('POST', `repos/${id}/discard`, { files: ['untracked.txt'] }, csrf);
    check('A41 未确认时返回 4xx', revNo.status >= 400 && revNo.status < 500);
    const noMsg = revNo.body?.error?.message || revNo.body?.message || '';
    check('A41 错误提示要求确认', noMsg.includes('确认') || noMsg.includes('confirm'));
    check('A41 未确认时文件未被删除', fs.existsSync(path.join(repo, 'untracked.txt')));
    const revYes = await api('POST', `repos/${id}/discard`, { files: ['untracked.txt'], confirm: true }, csrf);
    check('A41 确认后返回 200', revYes.status === 200);
    check('A41 确认后文件已删除', !fs.existsSync(path.join(repo, 'untracked.txt')));
    const stAfter = await api('GET', `repos/${id}/status`, undefined, csrf);
    check('A41 变更列表中文件消失', !(stAfter.body.untracked || []).some((e) => e.path === 'untracked.txt'));
  }
  
  // ===== A40 UI semantics =====
  console.log('\n[A40 UI] 已暂存文件选中后回滚禁用 + tooltip');
  {
    const repo = path.join(tmpRoot, 'a40ui');
    fs.mkdirSync(repo, { recursive: true });
    gitIn(repo, 'init', '-b', 'main');
    fs.writeFileSync(path.join(repo, 's.txt'), 'base\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'base');
    fs.writeFileSync(path.join(repo, 's.txt'), 'staged change\n');
    await page.keyboard.press('Escape').catch(() => {});
    await page.waitForTimeout(200);
    // hash 导航不会切回欢迎页（视图由 store 驱动、未注册 vue-router，审计 D-3），
    // 必须整页重载才能回到 WelcomeTab。
    await page.goto(BASE);
    await page.reload();
    await page.locator('.welcome-btn').first().click();
    await page.waitForSelector('.el-dialog', { state: 'visible' });
    await page.waitForTimeout(800);
    await page.locator('input[placeholder="当前路径"]').fill(repo);
    await page.waitForTimeout(300);
    await page.click('.el-dialog .toolbar .el-button--primary');
    await page.waitForTimeout(2500);
    const id = await projectIdByPath(page, repo);
    await api('POST', `repos/${id}/stage`, { files: ['s.txt'] }, csrf);
    await page.locator('.topbar button', { hasText: '刷新' }).click();
    await page.waitForTimeout(1500);
    const list = page.locator('.change-list');
    await list.locator('.group', { hasText: '已暂存' }).last().locator('.file-row', { hasText: 's.txt' }).locator('.el-checkbox').click();
    await page.waitForTimeout(500);
    const discardBtn = page.locator('.ops .el-button--danger', { hasText: '回滚选中' });
    check('A40 UI 选中已暂存后回滚按钮禁用', await discardBtn.isDisabled());
    const trigger = page.locator('.ops .el-tooltip__trigger');
    const tbox = await trigger.boundingBox().catch(() => null);
    if (tbox) {
      await page.mouse.move(tbox.x + tbox.width / 2, tbox.y + tbox.height / 2);
      await page.waitForTimeout(1200);
      const tips = await page.locator('.el-popper:visible').allInnerTexts().catch(() => []);
      check('A40 UI tooltip 提示"请先取消暂存"', tips.some((t) => t.includes('取消暂存')));
    } else {
      check('A40 UI tooltip 提示"请先取消暂存"', false);
    }
    check('A40 UI 文件内容保持不变', fs.readFileSync(path.join(repo, 's.txt'), 'utf8') === 'staged change\n');
  }
  
  // ===== A41 UI semantics =====
  console.log('\n[A41 UI] 未跟踪文件强确认对话框');
  {
    const repo = path.join(tmpRoot, 'a41ui');
    fs.mkdirSync(repo, { recursive: true });
    gitIn(repo, 'init', '-b', 'main');
    fs.writeFileSync(path.join(repo, 'tracked.txt'), 'base\n');
    gitIn(repo, 'add', '.');
    gitIn(repo, 'commit', '-m', 'base');
    fs.writeFileSync(path.join(repo, 'untracked.txt'), 'will be removed\n');
    await page.keyboard.press('Escape').catch(() => {});
    await page.waitForTimeout(200);
    // hash 导航不会切回欢迎页（视图由 store 驱动、未注册 vue-router，审计 D-3），
    // 必须整页重载才能回到 WelcomeTab。
    await page.goto(BASE);
    await page.reload();
    await page.locator('.welcome-btn').first().click();
    await page.waitForSelector('.el-dialog', { state: 'visible' });
    await page.waitForTimeout(800);
    await page.locator('input[placeholder="当前路径"]').fill(repo);
    await page.waitForTimeout(300);
    await page.click('.el-dialog .toolbar .el-button--primary');
    await page.waitForTimeout(2500);
    const list = page.locator('.change-list');
    const discardBtn = page.locator('.ops .el-button--danger', { hasText: '回滚选中' });
    await list.locator('.group', { hasText: '未跟踪' }).last().locator('.file-row', { hasText: 'untracked.txt' }).locator('.el-checkbox').click();
    await page.waitForTimeout(500);
    check('A41 UI 回滚按钮可用', !(await discardBtn.isDisabled()));
    await discardBtn.click();
    await page.waitForTimeout(800);
    const boxText = await page.locator('.el-message-box').innerText().catch(() => '');
    check('A41 UI 显示强确认对话框（删除+不可恢复）', boxText.includes('删除') && boxText.includes('不可恢复'));
    check('A41 UI 确认按钮为"删除文件"', boxText.includes('删除文件'));
    await page.locator('.el-message-box button', { hasText: '取消' }).click().catch(() => {});
    await page.waitForTimeout(500);
    check('A41 UI 取消后文件保留', fs.existsSync(path.join(repo, 'untracked.txt')));
    await discardBtn.click();
    await page.waitForTimeout(800);
    await page.locator('.el-message-box button', { hasText: '删除文件' }).click();
    await page.waitForTimeout(1000);
    check('A41 UI 确认后文件被删除', !fs.existsSync(path.join(repo, 'untracked.txt')));
  }
} finally {
  await browser.close().catch(() => {});
}
process.exit(summary('A40/A41 final'));
