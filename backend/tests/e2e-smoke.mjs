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

const BACKEND_PORT = process.env.HEIMDALL_PORT || 2617;
const BASE = `http://127.0.0.1:${BACKEND_PORT}`;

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

const browser = await chromium.launch({ channel: 'chrome', headless: true });
const page = await browser.newPage();
page.setDefaultTimeout(15000);

// Accept CSRF host check by navigating directly.
await page.goto(BASE);

// --- Scenario A1: 打开项目（有变更）---
console.log('\n[Scenario A1] 打开项目（有变更）');
await page.waitForSelector('text=打开项目', { timeout: 10000 });
await page.click('text=打开项目');
await page.waitForSelector('.el-dialog');
// Use the path input in the folder picker.
const pathInput = page.locator('.el-dialog .el-input input').last();
await pathInput.fill(repoPath);
await page.click('.el-dialog .toolbar .el-button--primary');
await page.waitForTimeout(1500);
// Should navigate to repo view.
check('导航到仓库视图', page.url().includes('/repo/'));

// --- Scenario A5: 查看 Diff ---
console.log('\n[Scenario A5] 查看 Diff');
await page.waitForSelector('text=file1.txt', { timeout: 10000 });
await page.click('text=file1.txt');
await page.waitForTimeout(800);
const diffText = await page.locator('.diff-body').innerText().catch(() => '');
check('Diff 显示新增行 line4', diffText.includes('line4'));
check('Diff 显示绿色新增行', await page.locator('.line-content.right.plus').count() > 0);

// --- Scenario A5b: 暂存 + 提交 ---
console.log('\n[Scenario A4] 提交变更（全文件）');
// Stage file1 + untracked
await page.click('.change-list >> text=file1.txt');
await page.click('.change-list >> text=untracked.txt');
await page.click('text=暂存选中');
await page.waitForTimeout(800);
// Commit
await page.click('text=提交');
await page.waitForSelector('.commit-editor input');
await page.fill('.commit-editor input', 'e2e commit');
await page.click('.commit-editor .el-button--primary');
await page.waitForTimeout(1500);
// Verify commit appears in history
await page.click('text=提交', { force: true });
await page.waitForTimeout(800);
const historyText = await page.locator('.commit-history').innerText().catch(() => '');
check('提交历史包含 e2e commit', historyText.includes('e2e commit'));

// --- Scenario A8: 打开非 Git 目录 → init ---
console.log('\n[Scenario A8] 打开非 Git 目录');
const nonGitDir = path.join(tmpRoot, 'non-git');
fs.mkdirSync(nonGitDir, { recursive: true });
await page.click('text=← 返回');
await page.waitForSelector('text=打开项目');
await page.click('text=打开项目');
await page.waitForSelector('.el-dialog');
const pathInput2 = page.locator('.el-dialog .el-input input').last();
await pathInput2.fill(nonGitDir);
await page.click('.el-dialog .toolbar .el-button--primary');
await page.waitForTimeout(800);
// Should show error message about non-git
const alertText = await page.locator('.el-message').innerText().catch(() => '');
check('提示非 Git 仓库', alertText.includes('Git'));

// --- Scenario A16: fetch (file:// remote) ---
console.log('\n[Scenario A16] fetch 操作');
// Setup bare remote in fixture
const bareRepo = path.join(tmpRoot, 'remote.git');
spawnSync('git', ['init', '--bare', bareRepo], { encoding: 'utf8' });
git('remote', 'add', 'origin', bareRepo);
git('push', 'origin', 'main');
git('remote', 'add', 'origin2', bareRepo); // avoid "already exists" — actually add fresh origin

// Navigate to remote tab
await page.click('text=远程');
await page.waitForTimeout(600);
await page.click('text=Fetch');
await page.waitForTimeout(2000);
const msg = await page.locator('.el-message').last().innerText().catch(() => '');
check('Fetch 完成提示', msg.includes('Fetch'));

await browser.close();

console.log(`\n===== 测试结果: ${passed} 通过, ${failed} 失败 =====`);
process.exit(failed > 0 ? 1 : 0);
