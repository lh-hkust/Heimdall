import { chromium } from 'playwright';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const PORT = Number(process.env.HEIMDALL_PORT || 2652);
const BASE = `http://localhost:${PORT}`;

const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'dbg-abort-'));
const repoPath = path.join(tmpRoot, 'repo');
fs.mkdirSync(repoPath, { recursive: true });
function g(...a) {
  const r = spawnSync('git', a, { cwd: repoPath, encoding: 'utf8' });
  if (r.status !== 0) throw new Error(r.stderr);
  return r.stdout.trim();
}

g('init', '-b', 'main');
fs.writeFileSync(path.join(repoPath, 'c.txt'), 'shared\n');
g('add', '.');
g('commit', '-m', 'base');
// feature branch diverges
g('checkout', '-b', 'feature');
fs.writeFileSync(path.join(repoPath, 'c.txt'), 'feature\n');
g('add', '.');
g('commit', '-m', 'feature change');
g('checkout', 'main');
fs.writeFileSync(path.join(repoPath, 'c.txt'), 'main\n');
g('add', '.');
g('commit', '-m', 'main change');

const browser = await chromium.launch({
  channel: 'chrome', headless: true, args: ['--no-proxy-server'],
});
const page = await browser.newPage();
await page.goto(BASE);
const csrfToken = await page.locator('meta[name="heimdall-csrf"]').getAttribute('content') || 'test-token';
await page.evaluate((t) => { window.__heimdallCsrf = t; }, csrfToken);
await page.waitForTimeout(1500);
await page.click('text=打开项目');
await page.waitForSelector('.el-dialog', { state: 'visible' });
await page.waitForTimeout(800);
await page.locator('input[placeholder="当前路径"]').fill(repoPath);
await page.waitForTimeout(300);
await page.click('.el-dialog .toolbar .el-button--primary');
await page.waitForTimeout(3000);
const repoId = page.url().split('#/repo/')[1].split('/')[0];

let passed = 0, failed = 0;
function check(name, cond) {
  if (cond) { passed++; console.log(`  ✅ ${name}`); }
  else { failed++; console.log(`  ❌ ${name}`); }
}

async function api(method, ep, body) {
  return page.evaluate(async ({ m, e, b }) => {
    const res = await fetch('/api/' + e, {
      method: m,
      headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': window.__heimdallCsrf },
      body: b ? JSON.stringify(b) : undefined,
    });
    return { status: res.status, body: await res.json() };
  }, { m: method, e: ep, b: body });
}

console.log('\n[A27] merge --abort（冲突场景）');
// Merge feature into main → conflict expected (same file changed differently).
const conflictMerge = await api('POST', `repos/${repoId}/merge`, { branch: 'feature', mode: 'no_ff' });
console.log('  merge 返回:', conflictMerge.status, JSON.stringify(conflictMerge.body));
check('冲突 merge 返回 CONFLICT', conflictMerge.status === 409);
check('错误码 CONFLICT', conflictMerge.body?.error?.code === 'CONFLICT');

// Status should show merge in progress + conflicted files.
const st = await api('GET', `repos/${repoId}/status`);
check('merge 进行中状态', st.body.merge_in_progress === true);
check('冲突文件标记', st.body.conflicted.length > 0);

// Abort the merge.
const abort = await api('POST', `repos/${repoId}/merge/abort`);
check('merge --abort 200', abort.status === 200);
const st2 = await api('GET', `repos/${repoId}/status`);
check('abort 后 merge 状态清除', st2.body.merge_in_progress === false);
check('abort 后冲突文件消失', st2.body.conflicted.length === 0);

await browser.close();
console.log(`\n===== A27 结果: ${passed} 通过, ${failed} 失败 =====`);
process.exit(failed > 0 ? 1 : 0);
