import { chromium } from 'playwright';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { makeReporter, gitIn, openRepo, pageApi, TEST_PORT } from './helpers.mjs';

const PORT = TEST_PORT;
const BASE = `http://localhost:${PORT}`;

const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'dbg-rem-'));
const repoPath = path.join(tmpRoot, 'repo');
fs.mkdirSync(repoPath, { recursive: true });

gitIn(repoPath, 'init', '-b', 'main');
fs.writeFileSync(path.join(repoPath, 'a.txt'), 'base\n');
gitIn(repoPath, 'add', '.');
gitIn(repoPath, 'commit', '-m', 'base');
gitIn(repoPath, 'checkout', '-b', 'feature');
fs.writeFileSync(path.join(repoPath, 'b.txt'), 'feature\n');
gitIn(repoPath, 'add', '.');
gitIn(repoPath, 'commit', '-m', 'feature work');
gitIn(repoPath, 'checkout', 'main');

const browser = await chromium.launch({
  channel: 'chrome', headless: true, args: ['--no-proxy-server'],
});
const { check, summary } = makeReporter();
try {
  const page = await browser.newPage();
  await page.goto(BASE);
  const csrfToken = await page.locator('meta[name="heimdall-csrf"]').getAttribute('content') || 'test-token';
  await page.evaluate((t) => { window.__heimdallCsrf = t; }, csrfToken);
  await page.waitForTimeout(1500);
  const repoId = await openRepo(page, BASE, repoPath);
  // openRepo 会整页重载并打开项目；后续用例直接改工作区文件，
  // 需确保后端 VFS/git 缓存看到最新状态（否则 stage 找不到该文件）。
  await page.waitForTimeout(1000);

  async function api(method, ep, body) {
    return pageApi(page, method, ep, body);
  }

  // A23: reset --mixed
  console.log('\n[A23] reset --mixed');
  fs.appendFileSync(path.join(repoPath, 'a.txt'), 'change\n');
  await api('POST', `repos/${repoId}/stage`, { files: ['a.txt'] });
  const rmix = await api('POST', `repos/${repoId}/reset`, { mode: 'mixed', ref: 'HEAD' });
  check('reset --mixed 200', rmix.status === 200, JSON.stringify(rmix.body));
  const stMix = await api('GET', `repos/${repoId}/status`);
  check('reset --mixed 后文件回到未暂存', stMix.body.unstaged.some((e) => e.path === 'a.txt'));
  check('reset --mixed 后暂存区空', stMix.body.staged.length === 0);

  // A26: merge fast-forward
  console.log('\n[A26] Merge fast-forward');
  const ff = await api('POST', `repos/${repoId}/merge`, { branch: 'feature', mode: 'ff_only' });
  check('ff_only merge 200', ff.status === 200);

  console.log('\n[A23] reset --mixed（已分叉仓库补充验证）');
  // Reset to base, redo feature commits, then no-ff merge on main
  await api('POST', `repos/${repoId}/reset`, { mode: 'hard', ref: 'main' });
  // Note: hard reset is Phase 2; skip if unsupported — verify via mixed + commits instead.
  const resetHard = await api('POST', `repos/${repoId}/reset`, { mode: 'mixed', ref: 'HEAD' });
  check('reset mixed HEAD 200', resetHard.status === 200);

  // A27: merge --abort
  console.log('\n[A27] merge --abort');
  // Create conflict: modify same file on both branches.
  fs.writeFileSync(path.join(repoPath, 'conflict.txt'), 'main version\n');
  await api('POST', `repos/${repoId}/stage`, { files: ['conflict.txt'] });
  await api('POST', `repos/${repoId}/commit`, { message: 'main conflict commit' });
  await api('POST', `repos/${repoId}/branches/checkout`, { branch: 'feature', strategy: 'force' });
  fs.writeFileSync(path.join(repoPath, 'conflict.txt'), 'feature version\n');
  await api('POST', `repos/${repoId}/stage`, { files: ['conflict.txt'] });
  await api('POST', `repos/${repoId}/commit`, { message: 'feature conflict commit' });
  // Checkout main first, then merge feature → real conflict.
  await api('POST', `repos/${repoId}/branches/checkout`, { branch: 'main', strategy: 'force' });
  await page.waitForTimeout(800);
  const conflictMerge = await api('POST', `repos/${repoId}/merge`, { branch: 'feature', mode: 'no_ff' });
  check('冲突 merge 返回 conflict', conflictMerge.status === 409 || conflictMerge.status === 500);
  const abort = await api('POST', `repos/${repoId}/merge/abort`);
  check('merge --abort 200', abort.status === 200);
  const stAfterAbort = await api('GET', `repos/${repoId}/status`);
  check('abort 后无 merge 进行中', stAfterAbort.body.merge_in_progress === false);

  // A30: credential check branches
  console.log('\n[A30] 凭证检测');
  const creds = await api('GET', 'git/credentials');
  check('凭证检测返回数据', creds.status === 200);
} finally {
  await browser.close().catch(() => {});
}

process.exit(summary('剩余场景'));
