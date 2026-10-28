// Audit B round-3 focused check: reset dialog flow + picker path input timing.
import { chromium } from 'playwright';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { makeReporter, gitIn, openRepo, TEST_PORT, projectIdByPath } from './helpers.mjs';

const PORT = TEST_PORT;
const BASE = `http://localhost:${PORT}`;
const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'audit3-'));
const repoPath = path.join(tmpRoot, 'repo');
fs.mkdirSync(repoPath, { recursive: true });

gitIn(repoPath, 'init', '-b', 'main');
fs.writeFileSync(path.join(repoPath, 'a.txt'), 'base\n');
gitIn(repoPath, 'add', '.');
gitIn(repoPath, 'commit', '-m', 'base');
fs.writeFileSync(path.join(repoPath, 'a.txt'), 'change\n');
gitIn(repoPath, 'add', '.');
gitIn(repoPath, 'commit', '-m', 'second');
fs.writeFileSync(path.join(repoPath, 'a.txt'), 'worktree change\n');

const browser = await chromium.launch({
  channel: 'chrome', headless: true, args: ['--no-proxy-server', '--proxy-bypass-list=*'],
});
const page = await browser.newPage();
page.setDefaultTimeout(20000);
await page.goto(BASE);
const csrfToken = await page.locator('meta[name="heimdall-csrf"]').getAttribute('content') || 'test-token';
await page.evaluate((t) => { window.__heimdallCsrf = t; }, csrfToken);
await page.waitForTimeout(1000);

const { check, summary } = makeReporter();

// Open repo through the picker (kept inline to verify the path-input timing check).
await page.locator('.welcome-btn').first().click();
await page.waitForSelector('.el-dialog', { state: 'visible' });
await page.waitForTimeout(800);
await page.locator('input[placeholder="当前路径"]').fill(repoPath);
await page.waitForTimeout(300);
// Check the input actually holds the typed value before confirm.
const inputVal = await page.locator('input[placeholder="当前路径"]').inputValue();
check('picker input holds typed path after fill', inputVal === repoPath);
await page.click('.el-dialog .toolbar .el-button--primary');
await page.waitForTimeout(2500);
const id = await projectIdByPath(page, repoPath);
check('repo opened', !!id);

// ---- Reset flow via UI ----
// Go to remote tab to find the Reset button.
await page.locator('.el-tabs__item', { hasText: '远程' }).click();
await page.waitForTimeout(500);
await page.locator('button', { hasText: 'Reset...' }).click();
await page.waitForSelector('.el-dialog', { state: 'visible' });
await page.waitForTimeout(500);
// Default ref HEAD~1, mode soft.
const refInput = page.locator('.el-dialog input[placeholder="HEAD~1"]');
await refInput.fill('HEAD~1');
const resetBtn = page.locator('.el-dialog .el-button--danger');
await resetBtn.click();
// A confirm ElMessageBox should appear.
await page.waitForSelector('.el-message-box', { state: 'visible', timeout: 5000 });
check('reset confirm box appears', true);
await page.locator('.el-message-box__btns .el-button--primary').click();
// Wait for success message / dialog close.
await page.waitForTimeout(2000);
const msg = await page.locator('.el-message').last().innerText().catch(() => '');
check('reset success message', msg.includes('成功'));
// The reset dialog should be closed after success.
const resetDialogVisible = await page.locator('.el-dialog', { hasText: 'Reset 提交' }).isVisible().catch(() => false);
check('reset dialog closed after success', !resetDialogVisible);
// Status should now show the worktree change again (soft reset moved HEAD only).
check('repo still navigable', page.url().includes('/repo/'));

await browser.close();
process.exit(summary('audit3-reset'));
