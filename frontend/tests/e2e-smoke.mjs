/**
 * Heimdall E2E smoke test: verifies the core Phase 1 UI flow.
 * Uses the system Chrome via Playwright channel.
 * Prereq: backend running (release build with embedded frontend).
 */
import { chromium } from 'playwright';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const BACKEND_PORT = Number(process.env.HEIMDALL_PORT || 2652);
const BASE = `http://localhost:${BACKEND_PORT}`;

// --- fixture repo setup ---
const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-e2e-'));
const repoPath = path.join(tmpRoot, 'repo');
fs.mkdirSync(repoPath, { recursive: true });
function git(...args) {
  const r = spawnSync('git', args, { cwd: repoPath, encoding: 'utf8' });
  if (r.status !== 0) throw new Error(`git ${args.join(' ')} failed: ${r.stderr}`);
  return r.stdout.trim();
}
git('init', '-b', 'main');
fs.writeFileSync(path.join(repoPath, 'file1.txt'), 'line1\nline2\nline3\n');
git('add', '.');
git('commit', '-m', 'initial commit');
// Create a modified file + untracked file
fs.appendFileSync(path.join(repoPath, 'file1.txt'), 'line4\n');
fs.writeFileSync(path.join(repoPath, 'untracked.txt'), 'new\n');

let passed = 0;
let failed = 0;
function check(name, cond) {
  if (cond) { passed++; console.log(`  ✅ ${name}`); }
  else { failed++; console.log(`  ❌ ${name}`); }
}

const results = [];

const browser = await chromium.launch({
  channel: 'chrome',
  headless: true,
  args: ['--no-proxy-server', '--proxy-bypass-list=*'],
});
const page = await browser.newPage();
page.setDefaultTimeout(15000);

// Accept CSRF host check by navigating directly.
await page.goto(BASE);

// --- Scenario A1: 打开项目（有变更）---
console.log('\n[Scenario A1] 打开项目（有变更）');
await page.waitForSelector('text=打开项目', { timeout: 10000 });
await page.click('text=打开项目');
await page.waitForSelector('.el-dialog');
// Fill the path input (placeholder 当前路径).
await page.locator('input[placeholder="当前路径"]').fill(repoPath);
await page.waitForTimeout(300);
await page.click('.el-dialog .toolbar .el-button--primary');
await page.waitForTimeout(3000);
// Should navigate to repo view.
check('导航到仓库视图', page.url().includes('/repo/'));

// --- Scenario A5: 查看 Diff ---
console.log('\n[Scenario A5] 查看 Diff');
await page.waitForSelector('text=file1.txt', { timeout: 10000 });
await page.locator('.change-list .file-row', { hasText: 'file1.txt' }).click();
await page.waitForTimeout(800);
const diffText = await page.locator('.diff-body').innerText().catch(() => '');
check('Diff 显示新增行 line4', diffText.includes('line4'));
check('Diff 显示绿色新增行', await page.locator('.line-content.right.plus').count() > 0);

// --- Scenario A4: 提交变更（全文件）---
console.log('\n[Scenario A4] 提交变更（全文件）');
// Select both files via checkboxes, then stage.
await page.locator('.change-list .file-row', { hasText: 'file1.txt' }).locator('.el-checkbox').click();
await page.locator('.change-list .file-row', { hasText: 'untracked.txt' }).locator('.el-checkbox').click();
await page.click('text=暂存选中');
await page.waitForTimeout(1000);
// Open 提交 tab and commit.
await page.locator('.el-tabs__item', { hasText: '提交' }).click();
await page.waitForSelector('.commit-editor input');
await page.fill('.commit-editor input', 'e2e commit');
await page.click('.commit-editor .el-button--primary');
await page.waitForTimeout(2000);
const historyText = await page.locator('.commit-history').innerText().catch(() => '');
check('提交历史包含 e2e commit', historyText.includes('e2e commit'));

// --- Scenario A8: 打开非 Git 目录 → init ---
console.log('\n[Scenario A8] 打开非 Git 目录');
const nonGitDir = path.join(tmpRoot, 'non-git');
fs.mkdirSync(nonGitDir, { recursive: true });
await page.click('text=← 返回');
await page.waitForSelector('text=打开项目');
await page.click('text=打开项目');
// Wait for the dialog to be fully visible (old dialog fades out first).
await page.waitForSelector('.el-dialog', { state: 'visible' });
await page.waitForTimeout(800);
const pathInput2 = page.locator('input[placeholder="当前路径"]');
await pathInput2.fill(nonGitDir);
await page.waitForTimeout(300);
await page.click('.el-dialog .toolbar .el-button--primary');
// Wait for the confirm box to appear (ElMessageBox has open animation).
const confirmBox = await page
  .waitForSelector('.el-message-box', { timeout: 8000 })
  .then(() => true)
  .catch(() => false);
check('提示非 Git 仓库并提供初始化', confirmBox);
if (confirmBox) {
  const boxText = await page.locator('.el-message-box').innerText().catch(() => '');
  check('包含初始化按钮', boxText.includes('初始化 Git 仓库'));
  check('包含重新选择按钮', boxText.includes('重新选择'));
}
// Click 初始化 to complete the flow (confirm button = 初始化 Git 仓库).
await page.locator('.el-message-box__btns .el-button--primary').click().catch(() => {});
await page.waitForTimeout(3000);

// --- Scenario A16: fetch (file:// remote) ---
console.log('\n[Scenario A16] fetch 操作');
// Setup bare remote in fixture
const bareRepo = path.join(tmpRoot, 'remote.git');
spawnSync('git', ['init', '--bare', bareRepo], { encoding: 'utf8' });
git('remote', 'add', 'origin', bareRepo);
git('push', 'origin', 'main');

// We are on the initialized repo view; navigate back to the project list.
await page.goto(`${BASE}/#/`);
await page.waitForSelector('text=打开项目');
await page.click('text=打开项目');
await page.waitForSelector('.el-dialog', { state: 'visible' });
await page.waitForTimeout(800);
await page.locator('input[placeholder="当前路径"]').fill(repoPath);
await page.waitForTimeout(300);
await page.click('.el-dialog .toolbar .el-button--primary');
await page.waitForTimeout(3000);

// Navigate to remote tab
await page.locator('.el-tabs__item', { hasText: '远程' }).click();
await page.waitForTimeout(800);
await page.click('text=Fetch');
await page.waitForTimeout(2500);
const msg = await page.locator('.el-message').last().innerText().catch(() => '');
check('Fetch 完成提示', msg.includes('Fetch'));

await browser.close();

console.log(`\n===== 测试结果: ${passed} 通过, ${failed} 失败 =====`);
process.exit(failed > 0 ? 1 : 0);
