// Audit B round-3 focused check: reset dialog flow + picker path input timing.
import { chromium } from 'playwright';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const PORT = Number(process.env.HEIMDALL_PORT || 27992);
const BASE = `http://localhost:${PORT}`;
const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'audit3-'));
const repoPath = path.join(tmpRoot, 'repo');
fs.mkdirSync(repoPath, { recursive: true });
function g(...a) {
  const r = spawnSync('git', a, { cwd: repoPath, encoding: 'utf8' });
  if (r.status !== 0) throw new Error(r.stderr);
  return r.stdout.trim();
}
g('init', '-b', 'main');
fs.writeFileSync(path.join(repoPath, 'a.txt'), 'base\n');
g('add', '.');
g('commit', '-m', 'base');
fs.writeFileSync(path.join(repoPath, 'a.txt'), 'change\n');
g('add', '.');
g('commit', '-m', 'second');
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

let passed = 0, failed = 0;
function check(name, cond) {
  if (cond) { passed++; console.log(`  OK ${name}`); }
  else { failed++; console.log(`  FAIL ${name}`); }
}

// Open repo through the picker.
await page.click('text=打开项目');
await page.waitForSelector('.el-dialog', { state: 'visible' });
await page.waitForTimeout(800);
await page.locator('input[placeholder="当前路径"]').fill(repoPath);
await page.waitForTimeout(300);
// Check the input actually holds the typed value before confirm.
const inputVal = await page.locator('input[placeholder="当前路径"]').inputValue();
check('picker input holds typed path after fill', inputVal === repoPath);
await page.click('.el-dialog .toolbar .el-button--primary');
await page.waitForTimeout(2500);
const id = page.url().split('#/repo/')[1]?.split('/')[0];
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
console.log(`\n===== audit3-reset: ${passed} passed, ${failed} failed =====`);
process.exit(failed > 0 ? 1 : 0);
