/**
 * Heimdall Phase 3 UI 冒烟：验证新入口/组件渲染无运行时错误。
 *   U1 顶栏"仓库管理"下拉（Worktree/子模块/.gitignore）
 *   U2 提交 tab"交互式 Rebase"按钮存在
 *   U3 RemotePanel"管理远程"按钮存在 + 无远程时 fetch/pull/push 禁用
 *   U4 CommitHistory 搜索框 + 右键菜单存在
 *   U5 WorktreeDialog 打开渲染列表
 *   U6 冲突横幅 OperationBanner（cherry-pick 冲突后 op_in_progress 显示）
 */
process.env.NO_PROXY = process.env.NO_PROXY || 'localhost,127.0.0.1';
process.env.no_proxy = process.env.no_proxy || 'localhost,127.0.0.1';

import { chromium } from 'playwright';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { makeReporter, injectCsrf, TEST_PORT } from './helpers.mjs';

const BASE = `http://localhost:${TEST_PORT}`;
const { check, summary } = makeReporter();

function setupRepo(prefix) {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), `heimdall-p3ui-${prefix}-`));
  const repoPath = path.join(tmp, 'repo');
  fs.mkdirSync(repoPath, { recursive: true });
  const git = (...args) => {
    const r = spawnSync('git', ['-c', 'core.autocrlf=false', ...args], { cwd: repoPath, encoding: 'utf8', windowsHide: true });
    if (r.status !== 0) throw new Error(`git ${args.join(' ')}: ${(r.stderr || '').slice(0, 200)}`);
    return r.stdout.trim();
  };
  git('init', '-b', 'main');
  git('config', 'user.email', 't@t.com');
  git('config', 'user.name', 'T');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'hello\n');
  git('add', '.');
  git('commit', '-m', 'init');
  return { repoPath, git, tmp };
}

const browser = await chromium.launch({ channel: 'chrome', headless: true, args: ['--no-proxy-server', '--proxy-bypass-list=*'] });
try {
  const page = await browser.newPage();

  async function api(method, ep, body) {
    const csrf = await page.evaluate(() => window.__heimdallCsrf);
    const res = await page.evaluate(async ({ method, ep, body, csrf }) => {
      const r = await fetch('/api/' + ep, {
        method, headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': csrf },
        body: body ? JSON.stringify(body) : undefined,
      });
      let data = null;
      try { data = await r.json(); } catch { data = null; }
      return { status: r.status, body: data };
    }, { method, ep, body, csrf });
    return res;
  }

  // Navigate + inject csrf + open repo.
  await page.goto(BASE);
  await page.waitForSelector('meta[name="heimdall-csrf"]', { state: 'attached', timeout: 10000 });
  await injectCsrf(page);

  const { repoPath, git, tmp } = setupRepo('u1');
  // Make main and feature both edit a.txt differently so cherry-pick conflicts.
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'feature line\n');
  git('commit', '-am', 'feature change');
  git('checkout', 'main');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'main line\n');
  git('commit', '-am', 'main change');

  const opened = await api('POST', 'projects', { path: repoPath });
  check('U0 open repo', opened.status === 200 && !!opened.body?.id);
  const id = opened.body.id;

  // U1: 顶栏"仓库管理"下拉
  await page.goto(`${BASE}/#/repo/${id}`);
  await page.waitForSelector('.repo-view', { timeout: 10000 });
  await page.waitForTimeout(800);
  const mgmtBtn = page.locator('.topbar .right .el-button', { hasText: '仓库管理' });
  check('U1 repo mgmt button', await mgmtBtn.count() > 0);
  await mgmtBtn.first().click();
  await page.waitForTimeout(500);
  const mgmtItems = await page.locator('.el-dropdown-menu__item').allInnerTexts();
  check('U1 mgmt dropdown items', mgmtItems.some(t => t.includes('Worktree')) && mgmtItems.some(t => t.includes('子模块')) && !mgmtItems.some(t => t.includes('.gitignore')));

  // U1b: .gitignore 入口移至变更 tab ops 行
  await page.keyboard.press('Escape');
  await page.waitForTimeout(300);
  const giBtn = page.locator('.sidebar .ops .el-button', { hasText: '.gitignore' });
  check('U1b gitignore in changes ops', await giBtn.count() > 0);

  // U2: 提交 tab 交互式 Rebase 按钮
  await page.click('.el-tabs__item:has-text("提交")');
  await page.waitForTimeout(500);
  const rebaseBtn = page.locator('.history-head .el-button', { hasText: '交互式 Rebase' });
  check('U2 rebase button', await rebaseBtn.count() > 0);

  // U3: 远程 tab
  await page.click('.el-tabs__item:has-text("远程")');
  await page.waitForTimeout(500);
  const manageBtn = page.locator('.remote-panel .el-button', { hasText: '管理远程' });
  check('U3 manage remote button', await manageBtn.count() > 0);
  // fetch/pull/push disabled (no remotes)
  const fetchDisabled = await page.locator('.remote-panel .el-button', { hasText: 'Fetch' }).first().isDisabled();
  check('U3 fetch disabled without remote', fetchDisabled === true);

  // U4: 提交 tab 搜索框 + 右键菜单
  await page.click('.el-tabs__item:has-text("提交")');
  await page.waitForTimeout(500);
  const searchInput = page.locator('.commit-history .search-input input');
  check('U4 search input', await searchInput.count() > 0);
  // Right-click a commit row
  const firstRow = page.locator('.commit-history .commit-row').first();
  await firstRow.click({ button: 'right' });
  await page.waitForTimeout(400);
  const ctxMenu = page.locator('.ctx-menu');
  check('U4 context menu', await ctxMenu.count() > 0);
  const ctxItems = await ctxMenu.allInnerTexts();
  check('U4 ctx has cherry-pick/revert', ctxItems.some(t => t.includes('Cherry-pick')) && ctxItems.some(t => t.includes('Revert')));

  // U5: WorktreeDialog 打开
  await page.click('.topbar .right .el-button:has-text("仓库管理")');
  await page.waitForTimeout(300);
  await page.click('.el-dropdown-menu__item:has-text("Worktree")');
  await page.waitForSelector('.el-dialog', { timeout: 5000 });
  await page.waitForTimeout(1500);
  check('U5 worktree dialog opens', await page.locator('.el-dialog:visible').count() > 0);
  const wtRows = page.locator('.worktree-item');
  check('U5 worktree list renders', (await wtRows.count()) >= 1);
  if (await wtRows.count() > 0) {
    const firstWt = await wtRows.first().innerText();
    check('U5 worktree row has path', firstWt.length > 0);
  }
  await page.keyboard.press('Escape');
  await page.waitForTimeout(500);

  // U6: cherry-pick 冲突横幅（op_in_progress 判别）
  // Create a conflict: main and feature both edit a.txt differently.
  await page.click('.el-tabs__item:has-text("变更")');
  await page.waitForTimeout(300);
  const cp = await api('POST', `repos/${id}/cherry-pick`, { commits: [git('rev-parse', 'feature')] });
  // API call doesn't refresh the frontend store; click refresh to propagate.
  await page.click('.topbar .right .el-button:has-text("刷新")');
  await page.waitForTimeout(1500);
  const banner = page.locator('.operation-banner');
  check('U6 conflict banner appears', await banner.count() > 0);
  if (await banner.count() > 0) {
    const bannerText = await banner.innerText();
    check('U6 banner text cherry-pick', bannerText.includes('Cherry-pick 冲突'));
    const abortBtn = page.locator('.banner-actions .el-button', { hasText: '中止' });
    check('U6 abort button', await abortBtn.count() > 0);
  }
  // abort to clean up —— R3 起中止操作需二次确认（ElMessageBox.confirm），
  // 旧断言只点「中止」不点确认，banner 永远不消失（既有红断言，非产品缺陷）。
  await page.locator('.banner-actions .el-button', { hasText: '中止' }).first().click();
  const confirmShown = await page
    .waitForSelector('.el-message-box', { state: 'visible', timeout: 8000 })
    .then(() => true)
    .catch(() => false);
  check('U6 中止操作弹出二次确认', confirmShown);
  if (confirmShown) {
    await page.locator('.el-message-box__btns .el-button--primary').click();
  }
  await page.waitForTimeout(2500);
  check('U6 banner gone after abort', await page.locator('.operation-banner').count() === 0);
} finally {
  await browser.close().catch(() => {});
}

process.exit(summary('P3-UI-SMOKE'));
