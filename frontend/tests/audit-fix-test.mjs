/**
 * Heimdall 审计修复专项验证（Phase 1 遗留 + Phase 3 范围缩水修复的证据）。
 *   A1 首页最近项目列表 UI 渲染（ProjectList storeToRefs 修复——不报 TypeError、列表渲染）
 *   A2 Diff 滚动边界（大 diff 虚拟滚动 spacer 生效——scrollHeight 正确、可滚到末尾）
 *   A3 LogGraph spacer 生效（scrollHeight 正确）
 *   A4 BlameView spacer 生效（scrollHeight 正确）
 *   A5 CommitDetailDrawer 打开（替代 ElMessageBox 降级）
 *   A6 LogGraph 右键菜单（Cherry-pick/Revert/查看详情）
 *   A7 head 端点返回 op_in_progress 字段
 */
process.env.NO_PROXY = process.env.NO_PROXY || 'localhost,127.0.0.1';
process.env.no_proxy = process.env.no_proxy || 'localhost,127.0.0.1';

import { chromium } from 'playwright';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { makeReporter, injectCsrf, pageApi, gitIn, TEST_PORT } from './helpers.mjs';

const BASE = `http://localhost:${TEST_PORT}`;
const { check, summary } = makeReporter();

function setupRepo(prefix) {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), `heimdall-audit-${prefix}-`));
  const repoPath = path.join(tmp, 'repo');
  fs.mkdirSync(repoPath, { recursive: true });
  return { repoPath, tmp };
}

const browser = await chromium.launch({ channel: 'chrome', headless: true, args: ['--no-proxy-server', '--proxy-bypass-list=*'] });
const page = await browser.newPage();
const consoleErrors = [];
page.on('console', (msg) => {
  if (msg.type() === 'error') consoleErrors.push(msg.text());
});
page.on('pageerror', (err) => consoleErrors.push(`pageerror: ${err.message}`));

// ---- A1: 首页最近项目列表 UI 渲染 --------------------------------------
console.log('\n[A1] 首页最近项目列表 UI 渲染（ProjectList storeToRefs 修复）');
{
  const { repoPath, tmp } = setupRepo('a1');
  const git = (...args) => gitIn(repoPath, ...args);
  git('init', '-b', 'main');
  git('config', 'user.email', 't@t.com');
  git('config', 'user.name', 'T');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'hello\n');
  git('add', '.');
  git('commit', '-m', 'init');

  await page.goto(BASE);
  await page.waitForSelector('meta[name="heimdall-csrf"]', { state: 'attached', timeout: 10000 });
  await injectCsrf(page);

  // Open repo via API to register it.
  const opened = await pageApi(page, 'POST', 'projects', { path: repoPath });
  check('A1 open repo', opened.status === 200 && !!opened.body?.id);
  const id = opened.body.id;

  // Navigate back to project list (home page) and verify it renders without errors.
  await page.goto(`${BASE}/#/`);
  await page.waitForSelector('.project-list', { timeout: 10000 });
  await page.waitForTimeout(1500);
  const recentCard = page.locator('.project-list .recent');
  check('A1 最近项目卡片渲染', await recentCard.count() > 0);
  const rows = page.locator('.project-list .recent .el-table__row');
  check('A1 最近项目列表含刚打开的仓库', await rows.count() >= 1);
  const firstRowText = await rows.first().innerText().catch(() => '');
  check('A1 最近项目行含仓库路径', firstRowText.includes('repo'));
  // No TypeError from projects undefined.
  const projListErrors = consoleErrors.filter((e) => e.includes('projects') || e.includes('TypeError'));
  check('A1 无 projects undefined TypeError', projListErrors.length === 0);

  // Cleanup temp repo.
  fs.rmSync(tmp, { recursive: true, force: true });
}

// ---- A2: Diff 滚动边界（spacer 生效）------------------------------------
console.log('\n[A2] Diff 虚拟滚动 spacer——scrollHeight 正确、可滚到末尾');
{
  const { repoPath, tmp } = setupRepo('a2');
  const git = (...args) => gitIn(repoPath, ...args);
  git('init', '-b', 'main');
  git('config', 'user.email', 't@t.com');
  git('config', 'user.name', 'T');
  // 3000-line file; change EVERY line so the diff spans the whole file.
  const lines = Array.from({ length: 3000 }, (_, i) => `line ${i}`).join('\n');
  fs.writeFileSync(path.join(repoPath, 'big.txt'), lines + '\n');
  git('add', '.');
  git('commit', '-m', 'init');
  const lines2 = Array.from({ length: 3000 }, (_, i) => `line ${i} CHANGED`).join('\n');
  fs.writeFileSync(path.join(repoPath, 'big.txt'), lines2 + '\n');

  await page.goto(`${BASE}/#/`);
  await page.waitForSelector('meta[name="heimdall-csrf"]', { state: 'attached', timeout: 10000 });
  await injectCsrf(page);
  const opened = await pageApi(page, 'POST', 'projects', { path: repoPath });
  const id = opened.body.id;
  await page.goto(`${BASE}/#/repo/${id}`);
  await page.waitForSelector('.repo-view', { timeout: 10000 });
  await page.waitForTimeout(1200);

  // Open the big file diff.
  await page.locator('.change-list .file-row', { hasText: 'big.txt' }).first().click();
  await page.waitForSelector('.diff-body', { timeout: 15000 });
  await page.waitForTimeout(1200);

  // scrollHeight must reflect total rows (3000 * 22 = 66000px), not rendered rows.
  const dims = await page.evaluate(() => {
    const body = document.querySelector('.diff-body');
    if (!body) return { scrollHeight: 0, clientHeight: 0, rowCount: 0 };
    return {
      scrollHeight: body.scrollHeight,
      clientHeight: body.clientHeight,
      rowCount: document.querySelectorAll('.diff-row').length,
    };
  });
  console.log('  A2 scrollHeight:', dims.scrollHeight, 'clientHeight:', dims.clientHeight, 'rendered rows:', dims.rowCount);
  // With spacer, scrollHeight ≈ totalRows*22 (>= 60000 for 3000 rows). Without spacer it would be ~renderedRows*22.
  check('A2 scrollHeight ≥ 60000（spacer 占位生效）', dims.scrollHeight >= 60000);
  check('A2 渲染行数远小于总行数（虚拟滚动生效）', dims.rowCount < 3000 && dims.rowCount > 0);

  // Scroll to bottom and verify the last change row is reachable.
  await page.evaluate(() => {
    const body = document.querySelector('.diff-body');
    if (body) body.scrollTop = body.scrollHeight;
  });
  await page.waitForTimeout(600);
  const bottomVisible = await page.evaluate(() => {
    const body = document.querySelector('.diff-body');
    if (!body) return false;
    return body.scrollTop > 0 && (body.scrollTop + body.clientHeight >= body.scrollHeight - 50);
  });
  check('A2 可滚动到底部（spacer 提供完整滚动范围）', bottomVisible);

  fs.rmSync(tmp, { recursive: true, force: true });
}

// ---- A3: LogGraph spacer 生效 ------------------------------------------
console.log('\n[A3] LogGraph 虚拟滚动 spacer——scrollHeight 正确');
{
  const { repoPath, tmp } = setupRepo('a3');
  const git = (...args) => gitIn(repoPath, ...args);
  git('init', '-b', 'main');
  git('config', 'user.email', 't@t.com');
  git('config', 'user.name', 'T');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'hello\n');
  git('add', '.');
  git('commit', '-m', 'init');
  // Create 120 commits so the graph list exceeds one viewport.
  for (let i = 0; i < 120; i++) {
    fs.writeFileSync(path.join(repoPath, 'a.txt'), `hello ${i}\n`);
    git('commit', '-am', `commit ${i}`);
  }

  await page.goto(`${BASE}/#/`);
  await page.waitForSelector('meta[name="heimdall-csrf"]', { state: 'attached', timeout: 10000 });
  await injectCsrf(page);
  const opened = await pageApi(page, 'POST', 'projects', { path: repoPath });
  const id = opened.body.id;
  await page.goto(`${BASE}/#/repo/${id}`);
  await page.waitForSelector('.repo-view', { timeout: 10000 });
  await page.waitForTimeout(800);

  // Open log graph (先切到提交 tab，history-head 在该 tab 内).
  await page.locator('.el-tabs__item:has-text("提交")').click();
  await page.waitForTimeout(800);
  await page.locator('.history-head .el-button', { hasText: '日志图' }).click();
  await page.waitForSelector('.graph-body', { timeout: 15000 });
  await page.waitForTimeout(1500);

  const dims = await page.evaluate(() => {
    const body = document.querySelector('.graph-body');
    if (!body) return { scrollHeight: 0, clientHeight: 0, rowCount: 0 };
    return {
      scrollHeight: body.scrollHeight,
      clientHeight: body.clientHeight,
      rowCount: document.querySelectorAll('.graph-row').length,
    };
  });
  console.log('  A3 scrollHeight:', dims.scrollHeight, 'clientHeight:', dims.clientHeight, 'rendered rows:', dims.rowCount);
  // 初始分页加载 100 个提交 × 26px = 2600px；spacer 应为已加载行提供完整滚动高度。
  check('A3 graph scrollHeight ≥ 2500（spacer 生效）', dims.scrollHeight >= 2500);
  check('A3 渲染行数远小于已加载提交数（虚拟滚动生效）', dims.rowCount < 100 && dims.rowCount > 0);

  fs.rmSync(tmp, { recursive: true, force: true });
}

// ---- A4: BlameView spacer 生效 ------------------------------------------
console.log('\n[A4] BlameView 虚拟滚动 spacer——scrollHeight 正确');
{
  const { repoPath, tmp } = setupRepo('a4');
  const git = (...args) => gitIn(repoPath, ...args);
  git('init', '-b', 'main');
  git('config', 'user.email', 't@t.com');
  git('config', 'user.name', 'T');
  const lines = Array.from({ length: 2000 }, (_, i) => `blame line ${i}`).join('\n');
  fs.writeFileSync(path.join(repoPath, 'big.txt'), lines + '\n');
  git('add', '.');
  git('commit', '-m', 'init');
  // 未提交修改 → unstaged diff 可打开 Blame。
  fs.writeFileSync(path.join(repoPath, 'big.txt'), lines + '\nCHANGED\n');

  await page.goto(`${BASE}/#/`);
  await page.waitForSelector('meta[name="heimdall-csrf"]', { state: 'attached', timeout: 10000 });
  await injectCsrf(page);
  const opened = await pageApi(page, 'POST', 'projects', { path: repoPath });
  const id = opened.body.id;
  await page.goto(`${BASE}/#/repo/${id}`);
  await page.waitForSelector('.repo-view', { timeout: 10000 });
  await page.waitForTimeout(800);

  // Open file in diff, then click Blame.
  await page.locator('.change-list .file-row', { hasText: 'big.txt' }).first().click();
  await page.waitForSelector('.diff-body', { timeout: 15000 });
  await page.waitForTimeout(800);
  await page.locator('.main-area-header .el-button', { hasText: 'Blame' }).first().click().catch(() => {});
  await page.waitForSelector('.blame-body', { timeout: 15000 });
  await page.waitForTimeout(1500);

  const dims = await page.evaluate(() => {
    const body = document.querySelector('.blame-body');
    if (!body) return { scrollHeight: 0, clientHeight: 0, rowCount: 0 };
    return {
      scrollHeight: body.scrollHeight,
      clientHeight: body.clientHeight,
      rowCount: document.querySelectorAll('.blame-row').length,
    };
  });
  console.log('  A4 scrollHeight:', dims.scrollHeight, 'clientHeight:', dims.clientHeight, 'rendered rows:', dims.rowCount);
  // Blame 分页加载 500 行/页 × 22px = 11000px；spacer 应为已加载行提供完整滚动高度。
  check('A4 blame scrollHeight ≥ 10000（spacer 生效）', dims.scrollHeight >= 10000);
  check('A4 渲染行数远小于已加载行数（虚拟滚动生效）', dims.rowCount < 500 && dims.rowCount > 0);

  fs.rmSync(tmp, { recursive: true, force: true });
}

// ---- A5: CommitDetailDrawer 打开 ---------------------------------------
console.log('\n[A5] CommitDetailDrawer 打开（替代 ElMessageBox 降级）');
{
  const { repoPath, tmp } = setupRepo('a5');
  const git = (...args) => gitIn(repoPath, ...args);
  git('init', '-b', 'main');
  git('config', 'user.email', 't@t.com');
  git('config', 'user.name', 'T');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'hello\n');
  git('add', '.');
  git('commit', '-m', 'init commit');

  await page.goto(`${BASE}/#/`);
  await page.waitForSelector('meta[name="heimdall-csrf"]', { state: 'attached', timeout: 10000 });
  await injectCsrf(page);
  const opened = await pageApi(page, 'POST', 'projects', { path: repoPath });
  const id = opened.body.id;
  await page.goto(`${BASE}/#/repo/${id}`);
  await page.waitForSelector('.repo-view', { timeout: 10000 });
  await page.waitForTimeout(800);

  // Go to commits tab and click a commit row.
  await page.locator('.el-tabs__item:has-text("提交")').click();
  await page.waitForTimeout(800);
  await page.locator('.commit-history .commit-row').first().click();
  await page.waitForSelector('.el-drawer', { timeout: 8000 });
  await page.waitForTimeout(500);
  const drawerVisible = await page.locator('.el-drawer:visible').count();
  check('A5 提交详情抽屉打开', drawerVisible > 0);
  const drawerText = await page.locator('.el-drawer:visible').innerText().catch(() => '');
  check('A5 抽屉含提交信息', drawerText.includes('init commit'));
  check('A5 抽屉含 Cherry-pick 按钮', drawerText.includes('Cherry-pick'));
  check('A5 抽屉含 Revert 按钮', drawerText.includes('Revert'));
  await page.keyboard.press('Escape');
  await page.waitForTimeout(300);

  fs.rmSync(tmp, { recursive: true, force: true });
}

// ---- A6: LogGraph 右键菜单 ---------------------------------------------
console.log('\n[A6] LogGraph 右键菜单（Cherry-pick/Revert/查看详情）');
{
  const { repoPath, tmp } = setupRepo('a6');
  const git = (...args) => gitIn(repoPath, ...args);
  git('init', '-b', 'main');
  git('config', 'user.email', 't@t.com');
  git('config', 'user.name', 'T');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'hello\n');
  git('add', '.');
  git('commit', '-m', 'init');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'world\n');
  git('commit', '-am', 'second');

  await page.goto(`${BASE}/#/`);
  await page.waitForSelector('meta[name="heimdall-csrf"]', { state: 'attached', timeout: 10000 });
  await injectCsrf(page);
  const opened = await pageApi(page, 'POST', 'projects', { path: repoPath });
  const id = opened.body.id;
  await page.goto(`${BASE}/#/repo/${id}`);
  await page.waitForSelector('.repo-view', { timeout: 10000 });
  await page.waitForTimeout(800);

  // Open log graph and right-click a node (先切到提交 tab).
  await page.locator('.el-tabs__item:has-text("提交")').click();
  await page.waitForTimeout(800);
  await page.locator('.history-head .el-button', { hasText: '日志图' }).click();
  await page.waitForSelector('.graph-body', { timeout: 15000 });
  await page.waitForTimeout(1200);
  await page.locator('.graph-row').first().click({ button: 'right' });
  await page.waitForTimeout(400);
  const ctxMenu = page.locator('.ctx-menu');
  check('A6 右键菜单出现', await ctxMenu.count() > 0);
  if (await ctxMenu.count() > 0) {
    const ctxItems = await ctxMenu.allInnerTexts();
    check('A6 菜单含 Cherry-pick', ctxItems.some((t) => t.includes('Cherry-pick')));
    check('A6 菜单含 Revert', ctxItems.some((t) => t.includes('Revert')));
    check('A6 菜单含查看详情', ctxItems.some((t) => t.includes('查看详情')));
    // Click "查看详情" → CommitDetailDrawer opens.
    await page.locator('.ctx-item', { hasText: '查看详情' }).click();
    await page.waitForSelector('.el-drawer:visible', { timeout: 8000 });
    check('A6 查看详情打开抽屉', await page.locator('.el-drawer:visible').count() > 0);
  }

  fs.rmSync(tmp, { recursive: true, force: true });
}

// ---- A7: head 端点返回 op_in_progress ----------------------------------
console.log('\n[A7] head 端点返回 op_in_progress 字段');
{
  const { repoPath, tmp } = setupRepo('a7');
  const git = (...args) => gitIn(repoPath, ...args);
  git('init', '-b', 'main');
  git('config', 'user.email', 't@t.com');
  git('config', 'user.name', 'T');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'hello\n');
  git('add', '.');
  git('commit', '-m', 'init');

  await page.goto(`${BASE}/#/`);
  await page.waitForSelector('meta[name="heimdall-csrf"]', { state: 'attached', timeout: 10000 });
  await injectCsrf(page);
  const opened = await pageApi(page, 'POST', 'projects', { path: repoPath });
  const id = opened.body.id;

  const head = await pageApi(page, 'GET', `repos/${id}/head`);
  check('A7 head 200', head.status === 200);
  check('A7 head 含 op_in_progress 字段', head.body && 'op_in_progress' in head.body);
  check('A7 无操作时 op_in_progress 为 null', head.body?.op_in_progress === null);

  fs.rmSync(tmp, { recursive: true, force: true });
}

const exitCode = summary('AUDIT-FIX');
await browser.close();
process.exit(exitCode);
