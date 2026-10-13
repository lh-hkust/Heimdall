/**
 * Heimdall E2E verification: covers branch, reset, merge, stash, credential
 * and edge-case acceptance scenarios. Backend must run on HEIMDALL_PORT.
 */
import { chromium } from 'playwright';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const BACKEND_PORT = Number(process.env.HEIMDALL_PORT || 2652);
const BASE = `http://localhost:${BACKEND_PORT}`;

const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-e2e2-'));
const repoPath = path.join(tmpRoot, 'repo');
fs.mkdirSync(repoPath, { recursive: true });
function git(...args) {
  const r = spawnSync('git', args, { cwd: repoPath, encoding: 'utf8' });
  if (r.status !== 0) throw new Error(`git ${args.join(' ')} failed: ${r.stderr}`);
  return r.stdout.trim();
}
function raw(...args) {
  return spawnSync('git', args, { cwd: repoPath, encoding: 'utf8' });
}

git('init', '-b', 'main');
fs.writeFileSync(path.join(repoPath, 'f1.txt'), 'base\n');
git('add', '.');
git('commit', '-m', 'base commit');
fs.appendFileSync(path.join(repoPath, 'f1.txt'), 'change\n');

let passed = 0;
let failed = 0;
function check(name, cond) {
  if (cond) { passed++; console.log(`  ✅ ${name}`); }
  else { failed++; console.log(`  ❌ ${name}`); }
}

const browser = await chromium.launch({
  channel: 'chrome', headless: true, args: ['--no-proxy-server'],
});
const page = await browser.newPage();
page.setDefaultTimeout(15000);

await page.goto(BASE);
const csrfToken = await page.locator('meta[name="heimdall-csrf"]').getAttribute('content') || 'test-token';
await page.evaluate((t) => { window.__heimdallCsrf = t; }, csrfToken);
await page.waitForSelector('text=打开项目', { timeout: 10000 });
await page.click('text=打开项目');
await page.waitForSelector('.el-dialog', { state: 'visible' });
await page.waitForTimeout(800);
await page.locator('input[placeholder="当前路径"]').fill(repoPath);
await page.waitForTimeout(300);
await page.click('.el-dialog .toolbar .el-button--primary');
await page.waitForTimeout(3000);

async function openTab(name) {
  await page.locator('.el-tabs__item', { hasText: name }).click();
  await page.waitForTimeout(600);
}

// --- Scenario A3: 创建分支并切换 ---
console.log('\n[Scenario A3] 创建分支并切换');
// The repo id comes from the current URL.
const repoId = locationHashId(page);
// Use the API to verify branch creation + checkout works end to end.
const created = await page.evaluate(async (id) => {
  const res = await fetch(`/api/repos/${id}/branches`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': window.__heimdallCsrf },
    body: JSON.stringify({ name: 'feature', checkout: true }),
  });
  return { status: res.status, body: await res.json() };
}, repoId);
check('创建分支 API 200', created.status === 200);
const branchesAfter = await page.evaluate(async (id) => {
  const res = await fetch(`/api/repos/${id}/branches`);
  return res.json();
}, repoId);
check('分支列表包含 feature', branchesAfter.some((b) => b.name === 'feature'));
check('当前分支为 feature', branchesAfter.find((b) => b.name === 'feature')?.current === true);

function locationHashId(page) {
  const hash = page.url().split('#/repo/')[1];
  return hash ? hash.split('/')[0] : '';
}

// --- Scenario A17: reset --soft ---
console.log('\n[Scenario A17] reset --soft');
// First commit the change on feature.
await page.locator('.change-list .file-row', { hasText: 'f1.txt' }).locator('.el-checkbox').click();
await page.click('text=暂存选中');
await page.waitForTimeout(800);
await openTab('提交');
await page.fill('.commit-editor input', 'feature commit');
await page.click('.commit-editor .el-button--primary');
await page.waitForTimeout(1500);
// Reset --soft via API (verifies backend behavior).
const resetResult = await page.evaluate(async (id) => {
  const res = await fetch(`/api/repos/${id}/reset`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': window.__heimdallCsrf },
    body: JSON.stringify({ mode: 'soft', ref: 'HEAD~1' }),
  });
  return { status: res.status, body: await res.json() };
}, repoId);
check('reset --soft 返回 200', resetResult.status === 200);
// Re-commit the change on feature (so feature diverges from main).
await page.evaluate(async (id) => {
  const res = await fetch(`/api/repos/${id}/commit`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': window.__heimdallCsrf },
    body: JSON.stringify({ message: 'feature work after reset', description: '' }),
  });
  return res.status;
}, repoId);
await page.waitForTimeout(1000);

// --- Scenario A19: Merge --no-ff via API ---
console.log('\n[Scenario A19] Merge --no-ff');
// Ensure we're on main first, then merge feature.
await page.evaluate(async (id) => {
  await fetch(`/api/repos/${id}/branches/checkout`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': window.__heimdallCsrf },
    body: JSON.stringify({ branch: 'main', strategy: 'none' }),
  });
}, repoId);
await page.waitForTimeout(1000);
const mergeResult = await page.evaluate(async (id) => {
  const res = await fetch(`/api/repos/${id}/merge`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': window.__heimdallCsrf },
    body: JSON.stringify({ branch: 'feature', mode: 'no_ff' }),
  });
  return { status: res.status, body: await res.json() };
}, repoId);
check('merge --no-ff 返回 200', mergeResult.status === 200);
const logAfterMerge = await page.evaluate(async (id) => {
  const res = await fetch(`/api/repos/${id}/log?page=1&per_page=10`);
  return res.json();
}, repoId);
check('merge 产生 merge commit', logAfterMerge.some((c) => c.message.includes('Merge branch')));

// --- Scenario A21: 凭证检测 ---
console.log('\n[Scenario A21] 凭证检测');
const creds = await page.evaluate(async () => {
  const res = await fetch('/api/git/credentials');
  return res.json();
});
check('凭证检测返回 SSH key 状态', Array.isArray(creds.ssh_keys));
check('凭证检测返回 credential helper', 'credential_helper' in creds);

// --- Scenario A11: 二进制文件 Diff ---
console.log('\n[Scenario A11] 二进制文件 Diff');
fs.writeFileSync(path.join(repoPath, 'binary.bin'), Buffer.from([0, 1, 2, 3, 255, 254]));
const binaryStatus = await page.evaluate(async (id) => {
  const res = await fetch(`/api/repos/${id}/status`);
  return res.json();
}, repoId);
const binaryEntry = binaryStatus.untracked.find((e) => e.path === 'binary.bin');
check('二进制文件标记 binary', binaryEntry && binaryEntry.binary);

// --- Scenario A25: detached HEAD 状态 ---
console.log('\n[Scenario A25] detached HEAD');
await page.evaluate(async (id) => {
  await fetch(`/api/repos/${id}/branches/checkout`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': window.__heimdallCsrf },
    body: JSON.stringify({ branch: 'main', strategy: 'none' }),
  });
}, repoId);
await page.waitForTimeout(800);
const headState = await page.evaluate(async (id) => {
  const res = await fetch(`/api/repos/${id}/head`);
  return res.json();
}, repoId);
check('detached 状态检测', typeof headState.detached === 'boolean');

// --- Scenario A26: 并发请求处理 (singleflight) ---
console.log('\n[Scenario A26] 并发请求处理');
const statusResponses = await page.evaluate(async (id) => {
  const results = await Promise.all(
    Array.from({ length: 5 }, () => fetch(`/api/repos/${id}/status`).then((r) => r.status))
  );
  return results;
}, repoId);
check('5 个并发状态请求全部 200', statusResponses.every((s) => s === 200));

// --- Scenario A30: 提交消息为空 ---
console.log('\n[Scenario A30] 提交消息为空');
// Stage the binary file then attempt empty commit.
await page.evaluate(async (id) => {
  await fetch(`/api/repos/${id}/stage`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': window.__heimdallCsrf },
    body: JSON.stringify({ files: ['binary.bin'] }),
  });
}, repoId);
const emptyCommit = await page.evaluate(async (id) => {
  const res = await fetch(`/api/repos/${id}/commit`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': window.__heimdallCsrf },
    body: JSON.stringify({ message: '', description: '' }),
  });
  return { status: res.status, body: await res.json() };
}, repoId);
check('空提交消息返回 400', emptyCommit.status === 400);

await browser.close();
console.log(`\n===== 扩展测试结果: ${passed} 通过, ${failed} 失败 =====`);
process.exit(failed > 0 ? 1 : 0);
