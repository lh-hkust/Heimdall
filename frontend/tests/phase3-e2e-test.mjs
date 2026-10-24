/**
 * Heimdall Phase 3 E2E 验收套件（纯 API 型）：覆盖 8 项功能 + operation-state。
 *
 * 场景清单（对应 spec Scenario）：
 *   S1  operation-state：cherry-pick 冲突 op_in_progress=cherry-pick
 *   S2  operation-state：revert 冲突 op_in_progress=revert（不被误判 cherry-pick）
 *   S3  operation-state：merge commit parents 字段
 *   S4  cherry-pick 单提交
 *   S5  cherry-pick 冲突 + 中止
 *   S6  cherry-pick 空提交跳过（EMPTY_COMMIT -> skip）
 *   S7  cherry-pick merge commit 拒绝（CHERRY_PICK_MERGE_COMMIT）
 *   S8  cherry-pick 空仓库拒绝（EMPTY_REPO）
 *   S9  cherry-pick 多提交顺序（旧→新）
 *   S10 rebase todo 只读预演（HEAD 不变）
 *   S11 rebase reword
 *   S12 rebase squash
 *   S13 rebase drop
 *   S14 rebase 非法 entries 拒绝（缺 hash）
 *   S15 rebase 上游不存在（404）
 *   S16 worktree 创建/列表/主工作区标记
 *   S17 worktree 删除
 *   S18 worktree dirty 删除拒绝（WORKSPACE_DIRTY）+ 强制删除
 *   S19 worktree BRANCH_IN_USE
 *   S20 submodule 无 .gitmodules 返回空列表
 *   S21 submodule 添加 + 列表
 *   S22 remote 添加/重名（REMOTE_EXISTS）
 *   S23 remote 重命名/删除 + 悬空分支配置清理
 *   S24 revert 提交
 *   S25 revert merge commit 拒绝（REVERT_MERGE_COMMIT）
 *   S26 revert root commit 拒绝（ROOT_COMMIT）
 *   S27 gitignore 追加 + 未跟踪文件消失
 *   S28 gitignore target 越界拒绝
 *   S29 search 按消息
 *   S30 search 按 hash
 *   S31 search 短关键词拒绝（400）
 *   S32 search 空仓库返回空列表
 *   S33 search hash 非 hex 拒绝（400）
 */
process.env.NO_PROXY = process.env.NO_PROXY || 'localhost,127.0.0.1';
process.env.no_proxy = process.env.no_proxy || 'localhost,127.0.0.1';

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { makeReporter, TEST_PORT } from './helpers.mjs';

const BASE = `http://localhost:${TEST_PORT}`;
const { check, summary } = makeReporter();

// CSRF from homepage meta.
const home = await fetch(BASE + '/');
const html = await home.text();
const m = html.match(/name="heimdall-csrf" content="([^"]+)"/);
const TOKEN = m ? m[1] : '1';

async function api(method, ep, body) {
  const res = await fetch(BASE + '/api/' + ep, {
    method,
    headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': TOKEN },
    body: body ? JSON.stringify(body) : undefined,
  });
  let data = null;
  try { data = await res.json(); } catch { data = null; }
  return { status: res.status, body: data };
}

function gitIn(cwd, ...args) {
  const r = spawnSync('git', ['-c', 'core.autocrlf=false', ...args], { cwd, encoding: 'utf8', windowsHide: true });
  if (r.status !== 0) throw new Error(`git ${args.join(' ')}: ${(r.stderr || '').slice(0, 200)}`);
  return r.stdout.trim();
}
function gitRaw(cwd, ...args) {
  const r = spawnSync('git', ['-c', 'core.autocrlf=false', ...args], { cwd, encoding: 'utf8', windowsHide: true });
  return { status: r.status, stdout: r.stdout.trim(), stderr: (r.stderr || '').trim() };
}

function setupRepo(prefix) {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), `heimdall-p3-${prefix}-`));
  const repoPath = path.join(tmp, 'repo');
  fs.mkdirSync(repoPath, { recursive: true });
  const git = (...args) => gitIn(repoPath, ...args);
  git('init', '-b', 'main');
  git('config', 'user.email', 't@t.com');
  git('config', 'user.name', 'Test');
  // Initial commit so branches/checkouts work on a non-empty history.
  fs.writeFileSync(path.join(repoPath, 'README.md'), 'init\n');
  git('add', '.');
  git('commit', '-m', 'initial');
  return { repoPath, git, tmp };
}

async function openRepo(repoPath) {
  const r = await api('POST', 'projects', { path: repoPath });
  return r.body?.id;
}

// ================= S1: cherry-pick 冲突 op_in_progress =================
await (async () => {
  const { repoPath, git, tmp } = setupRepo('s1');
  // Track a.txt on main first, then diverge on feature and main.
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'hello\n');
  git('add', '.');
  git('commit', '-m', 'track a');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'feature\n');
  git('commit', '-am', 'feature change');
  git('checkout', 'main');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'main\n');
  git('commit', '-am', 'main change');
  const id = await openRepo(repoPath);
  const featHead = git('rev-parse', 'feature');
  const r = await api('POST', `repos/${id}/cherry-pick`, { commits: [featHead] });
  check('S1 cherry-pick conflict 409', r.status === 409 && r.body?.error?.code === 'CONFLICT');
  const st = await api('GET', `repos/${id}/status`);
  check('S1 op_in_progress=cherry-pick', st.body?.op_in_progress === 'cherry-pick');
  check('S1 conflicted list non-empty', (st.body?.conflicted || []).length >= 1);
  // abort
  const ab = await api('POST', `repos/${id}/cherry-pick/abort`);
  check('S1 abort success', ab.status === 200);
  const st2 = await api('GET', `repos/${id}/status`);
  check('S1 op_in_progress null after abort', st2.body?.op_in_progress === null);
  fs.rmSync(tmp, { recursive: true, force: true });
})();

// ================= S2: revert 冲突 op_in_progress=revert =================
await (async () => {
  const { repoPath, git, tmp } = setupRepo('s2');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'v1\n');
  git('add', '.');
  git('commit', '-m', 'c1');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'v2\n');
  git('commit', '-am', 'c2');
  const id = await openRepo(repoPath);
  // revert c2 (which modified a.txt) — creates c3.
  const c2 = git('rev-parse', 'HEAD');
  const rv = await api('POST', `repos/${id}/revert`, { commits: [c2] });
  check('S2 revert c2 success', rv.status === 200);
  // revert c3 (which is now the revert) — reverting the revert conflicts? No,
  // it applies cleanly. To force a revert conflict, revert c1 after c3.
  const c3 = git('rev-parse', 'HEAD');
  // Now create a conflict: modify a.txt on top, then revert c1.
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'v3\n');
  git('commit', '-am', 'c4');
  const c1 = git('rev-parse', 'HEAD~3');
  const r2 = await api('POST', `repos/${id}/revert`, { commits: [c1] });
  check('S2 revert conflict 409', r2.status === 409 && r2.body?.error?.code === 'CONFLICT');
  const st = await api('GET', `repos/${id}/status`);
  check('S2 op_in_progress=revert', st.body?.op_in_progress === 'revert');
  const ab = await api('POST', `repos/${id}/revert/abort`);
  check('S2 revert abort', ab.status === 200);
  const st2 = await api('GET', `repos/${id}/status`);
  check('S2 op null after abort', st2.body?.op_in_progress === null);
  fs.rmSync(tmp, { recursive: true, force: true });
})();

// ================= S3: merge commit parents =================
await (async () => {
  const { repoPath, git, tmp } = setupRepo('s3');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'f\n');
  git('add', '.');
  git('commit', '-m', 'feature commit');
  git('checkout', 'main');
  fs.writeFileSync(path.join(repoPath, 'm.txt'), 'm\n');
  git('add', '.');
  git('commit', '-m', 'main commit');
  gitRaw(repoPath, 'merge', 'feature', '--no-ff', '-m', 'merge commit');
  const id = await openRepo(repoPath);
  const log = await api('GET', `repos/${id}/log?page=1&per_page=10`);
  const mergeCommit = log.body?.find(c => (c.parents || []).length > 1);
  check('S3 merge commit has parents>1', !!mergeCommit);
  const parentsField = log.body?.some(c => Array.isArray(c.parents));
  check('S3 parents field present', parentsField === true);
  fs.rmSync(tmp, { recursive: true, force: true });
})();

// ================= S4-S9: cherry-pick =================
await (async () => {
  // S4 single commit + S9 multi-commit order
  const { repoPath, git, tmp } = setupRepo('s4');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'a1\n');
  git('add', '.');
  git('commit', '-m', 'feat a');
  fs.writeFileSync(path.join(repoPath, 'b.txt'), 'b1\n');
  git('add', '.');
  git('commit', '-m', 'feat b');
  git('checkout', 'main');
  const id = await openRepo(repoPath);
  const a = git('rev-parse', 'feature~1');
  const b = git('rev-parse', 'feature');
  // S4: single commit (b)
  const r = await api('POST', `repos/${id}/cherry-pick`, { commits: [b] });
  check('S4 cherry-pick single', r.status === 200 && r.body?.cherry_picked === true);
  check('S4 b applied', git('log', '--format=%s', '-1') === 'feat b');
  // reset back, then S9 multi-commit order — frontend sends old→new [a, b].
  gitRaw(repoPath, 'reset', '--hard', 'HEAD~1');
  const r9 = await api('POST', `repos/${id}/cherry-pick`, { commits: [a, b] });
  check('S9 multi cherry-pick', r9.status === 200);
  const order = git('log', '--format=%s', '-2').split('\n');
  check('S9 old-first order (feat a then feat b)', order[1] === 'feat a' && order[0] === 'feat b');
  fs.rmSync(tmp, { recursive: true, force: true });
})();

await (async () => {
  // S6 empty commit skip
  const { repoPath, git, tmp } = setupRepo('s6');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'base\n');
  git('add', '.');
  git('commit', '-m', 'base');
  git('checkout', '-b', 'feature');
  // Commit that is empty relative to main (already contains same change).
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'base\n');
  git('commit', '--allow-empty', '-m', 'empty feature');
  git('checkout', 'main');
  const id = await openRepo(repoPath);
  const emptyHead = git('rev-parse', 'feature');
  const r = await api('POST', `repos/${id}/cherry-pick`, { commits: [emptyHead] });
  // Empty cherry-pick => git may apply cleanly as empty or report empty.
  // Either way the op must resolve; if EMPTY_COMMIT, skip works.
  if (r.status === 409 && r.body?.error?.code === 'EMPTY_COMMIT') {
    const sk = await api('POST', `repos/${id}/cherry-pick/skip`);
    check('S6 cherry-pick skip', sk.status === 200);
  } else {
    check('S6 cherry-pick empty resolved', r.status === 200);
  }
  const st = await api('GET', `repos/${id}/status`);
  check('S6 op null after empty resolved', st.body?.op_in_progress === null);
  fs.rmSync(tmp, { recursive: true, force: true });
})();

await (async () => {
  // S7 merge commit cherry-pick rejected
  const { repoPath, git, tmp } = setupRepo('s7');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'f\n');
  git('add', '.');
  git('commit', '-m', 'feat');
  git('checkout', 'main');
  fs.writeFileSync(path.join(repoPath, 'm.txt'), 'm\n');
  git('add', '.');
  git('commit', '-m', 'main');
  gitRaw(repoPath, 'merge', 'feature', '--no-ff', '-m', 'merge');
  const id = await openRepo(repoPath);
  const mergeHead = git('rev-parse', 'HEAD');
  const r = await api('POST', `repos/${id}/cherry-pick`, { commits: [mergeHead] });
  check('S7 merge commit cherry-pick rejected', r.status === 400 && r.body?.error?.code === 'CHERRY_PICK_MERGE_COMMIT');
  fs.rmSync(tmp, { recursive: true, force: true });
})();

await (async () => {
  // S8 empty repo (no commits at all)
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-p3-s8-'));
  const repoPath = path.join(tmp, 'repo');
  fs.mkdirSync(repoPath, { recursive: true });
  const git = (...args) => gitIn(repoPath, ...args);
  git('init', '-b', 'main');
  git('config', 'user.email', 't@t.com');
  git('config', 'user.name', 'Test');
  const id = await openRepo(repoPath);
  const r = await api('POST', `repos/${id}/cherry-pick`, { commits: ['abc1234'] });
  check('S8 empty repo rejected', r.status === 422 && r.body?.error?.code === 'EMPTY_REPO');
  fs.rmSync(tmp, { recursive: true, force: true });
})();

// ================= S10-S15: interactive rebase =================
await (async () => {
  // S10 todo read-only + S11 reword
  const { repoPath, git, tmp } = setupRepo('s10');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), '1\n');
  git('add', '.');
  git('commit', '-m', 'c1');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), '2\n');
  git('commit', '-am', 'c2');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), '3\n');
  git('commit', '-am', 'c3');
  const id = await openRepo(repoPath);
  const headBefore = git('rev-parse', 'HEAD');
  // rebase onto the first commit (rewrite c2,c3)
  const upstream = git('rev-parse', 'HEAD~2');
  const todo = await api('GET', `repos/${id}/rebase/todo?upstream=${upstream}`);
  check('S10 todo list 2 entries', todo.status === 200 && todo.body?.entries?.length === 2);
  const headAfter = git('rev-parse', 'HEAD');
  check('S10 todo read-only (HEAD unchanged)', headBefore === headAfter);
  // S11 reword the last entry (newest = last in reverse todo).
  const todoEntries = todo.body.entries;
  const entries = todoEntries.map((e, i) => ({
    ...e,
    action: i === todoEntries.length - 1 ? 'reword' : 'pick',
    message: i === todoEntries.length - 1 ? 'reworded c3' : undefined,
  }));
  const rw = await api('POST', `repos/${id}/rebase`, { upstream, entries });
  check('S11 reword rebase', rw.status === 200 && rw.body?.rebased === true);
  const msgs = git('log', '--format=%s', '-3').split('\n');
  check('S11 reword applied', msgs.includes('reworded c3'));
  check('S11 total count unchanged', msgs.length === 3);
  fs.rmSync(tmp, { recursive: true, force: true });
})();

await (async () => {
  // S12 squash
  const { repoPath, git, tmp } = setupRepo('s12');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), '1\n');
  git('add', '.');
  git('commit', '-m', 'c1');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), '2\n');
  git('commit', '-am', 'c2');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), '3\n');
  git('commit', '-am', 'c3');
  const id = await openRepo(repoPath);
  const upstream = git('rev-parse', 'HEAD~2');
  const todo = await api('GET', `repos/${id}/rebase/todo?upstream=${upstream}`);
  const entries = todo.body.entries.map((e, i) => ({ ...e, action: i === 1 ? 'squash' : 'pick' }));
  const r = await api('POST', `repos/${id}/rebase`, { upstream, entries });
  check('S12 squash rebase', r.status === 200);
  const count = git('rev-list', '--count', `${upstream}..HEAD`);
  check('S12 count reduced by 1', count === '1');
  fs.rmSync(tmp, { recursive: true, force: true });
})();

await (async () => {
  // S13 drop
  const { repoPath, git, tmp } = setupRepo('s13');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), '1\n');
  git('add', '.');
  git('commit', '-m', 'c1');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), '2\n');
  git('commit', '-am', 'c2');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), '3\n');
  git('commit', '-am', 'c3');
  const id = await openRepo(repoPath);
  const upstream = git('rev-parse', 'HEAD~2');
  const todo = await api('GET', `repos/${id}/rebase/todo?upstream=${upstream}`);
  const entries = todo.body.entries.map((e, i) => ({ ...e, action: i === 1 ? 'drop' : 'pick' }));
  const r = await api('POST', `repos/${id}/rebase`, { upstream, entries });
  check('S13 drop rebase', r.status === 200);
  const count = git('rev-list', '--count', `${upstream}..HEAD`);
  check('S13 count reduced by 1', count === '1');
  fs.rmSync(tmp, { recursive: true, force: true });
})();

await (async () => {
  // S14 invalid entries (missing hash) + S15 upstream not found
  const { repoPath, git, tmp } = setupRepo('s14');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), '1\n');
  git('add', '.');
  git('commit', '-m', 'c1');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), '2\n');
  git('commit', '-am', 'c2');
  const id = await openRepo(repoPath);
  const upstream = git('rev-parse', 'HEAD~1');
  const headBefore = git('rev-parse', 'HEAD');
  const r = await api('POST', `repos/${id}/rebase`, {
    upstream,
    entries: [{ action: 'pick', hash: '0000000000000000000000000000000000000000', subject: 'x' }],
  });
  check('S14 invalid entries rejected', r.status === 400);
  check('S14 HEAD unchanged', git('rev-parse', 'HEAD') === headBefore);
  const r15 = await api('GET', `repos/${id}/rebase/todo?upstream=no-such-branch`);
  check('S15 upstream not found 404', r15.status === 404);
  fs.rmSync(tmp, { recursive: true, force: true });
})();

// ================= S16-S19: worktree =================
await (async () => {
  const { repoPath, git, tmp } = setupRepo('s16');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'f\n');
  git('add', '.');
  git('commit', '-m', 'feature');
  git('checkout', 'main');
  const id = await openRepo(repoPath);
  // S16 create
  const wt = path.join(tmp, 'wt');
  const r = await api('POST', `repos/${id}/worktrees`, { path: wt, ref: 'feature' });
  check('S16 worktree create', r.status === 200 && r.body?.created === true);
  check('S16 wt dir exists', fs.existsSync(wt));
  // list + main marker
  const list = await api('GET', `repos/${id}/worktrees`);
  check('S16 list >= 2', list.body?.length >= 2);
  check('S16 main marked', list.body?.some(w => w.main));
  check('S16 branch shown', list.body?.some(w => w.branch === 'feature'));
  // S17 delete
  const del = await api('DELETE', `repos/${id}/worktrees?path=${encodeURIComponent(wt)}`, {});
  check('S17 worktree delete', del.status === 200 && del.body?.removed === true);
  check('S17 dir gone', !fs.existsSync(wt));
  // S19 BRANCH_IN_USE: recreate on feature (already checked out on main? no—main is the worktree root).
  // Use the main worktree's branch (main) as ref: already checked out in root.
  const r2 = await api('POST', `repos/${id}/worktrees`, { path: path.join(tmp, 'wt2'), ref: 'main' });
  check('S19 BRANCH_IN_USE', r2.status === 400 && r2.body?.error?.code === 'BRANCH_IN_USE');
  fs.rmSync(tmp, { recursive: true, force: true });
})();

await (async () => {
  // S18 dirty delete rejected + force
  const { repoPath, git, tmp } = setupRepo('s18');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'f\n');
  git('add', '.');
  git('commit', '-m', 'feature');
  git('checkout', 'main');
  const id = await openRepo(repoPath);
  const wt = path.join(tmp, 'wt');
  await api('POST', `repos/${id}/worktrees`, { path: wt, ref: 'feature' });
  // Make it dirty
  fs.writeFileSync(path.join(wt, 'dirty.txt'), 'dirty\n');
  const del = await api('DELETE', `repos/${id}/worktrees?path=${encodeURIComponent(wt)}`, {});
  check('S18 dirty delete rejected', del.status === 409 && del.body?.error?.code === 'WORKSPACE_DIRTY');
  check('S18 dir kept', fs.existsSync(wt));
  const force = await api('DELETE', `repos/${id}/worktrees?path=${encodeURIComponent(wt)}`, { force: true });
  check('S18 force delete', force.status === 200);
  check('S18 dir gone', !fs.existsSync(wt));
  fs.rmSync(tmp, { recursive: true, force: true });
})();

// ================= S20-S21: submodule =================
await (async () => {
  // S20 no .gitmodules -> empty
  const { repoPath, tmp } = setupRepo('s20');
  const id = await openRepo(repoPath);
  const r = await api('GET', `repos/${id}/submodules`);
  check('S20 empty list no 500', r.status === 200 && Array.isArray(r.body) && r.body.length === 0);
  fs.rmSync(tmp, { recursive: true, force: true });
})();

await (async () => {
  // S21 submodule add + list (local bare)
  const { repoPath, git, tmp } = setupRepo('s21');
  // Create submodule origin (regular repo pushed to bare)
  const subTmp = path.join(tmp, 'sub');
  fs.mkdirSync(subTmp, { recursive: true });
  const subGit = (...args) => gitIn(subTmp, ...args);
  subGit('init', '-b', 'main');
  subGit('config', 'user.email', 't@t.com');
  subGit('config', 'user.name', 'Test');
  fs.writeFileSync(path.join(subTmp, 's.txt'), 'sub\n');
  subGit('add', '.');
  subGit('commit', '-m', 'sub commit');
  const bare = path.join(tmp, 'sub.git');
  spawnSync('git', ['init', '--bare', bare], { encoding: 'utf8', windowsHide: true });
  // Push the submodule source into the bare so clone has content.
  const bareUrl = bare.split(path.sep).join('/');
  subGit('remote', 'add', 'origin', bareUrl);
  subGit('push', '-u', 'origin', 'main');
  const url = 'file:///' + bareUrl;
  // Allow file protocol for submodule clone.
  git('config', 'protocol.file.allow', 'always');
  const id = await openRepo(repoPath);
  const add = await api('POST', `repos/${id}/submodules`, { url, path: 'libs/sub' });
  check('S21 submodule add', add.status === 200 && add.body?.added === true);
  const list = await api('GET', `repos/${id}/submodules`);
  check('S21 list has submodule', list.body?.some(s => s.path === 'libs/sub'));
  check('S21 .gitmodules written', fs.existsSync(path.join(repoPath, '.gitmodules')));
  fs.rmSync(tmp, { recursive: true, force: true });
})();

// ================= S22-S23: remote management =================
await (async () => {
  const { repoPath, git, tmp } = setupRepo('s22');
  const id = await openRepo(repoPath);
  const bare = path.join(tmp, 'origin.git');
  spawnSync('git', ['init', '--bare', bare], { encoding: 'utf8', windowsHide: true });
  // S22 add + dup
  const r = await api('POST', `repos/${id}/remotes`, { name: 'origin', url: bare });
  check('S22 remote add', r.status === 200 && r.body?.added === true);
  const r2 = await api('POST', `repos/${id}/remotes`, { name: 'origin', url: bare });
  check('S22 remote dup 409 REMOTE_EXISTS', r2.status === 409 && r2.body?.error?.code === 'REMOTE_EXISTS');
  // invalid name with slash
  const r3 = await api('POST', `repos/${id}/remotes`, { name: 'foo/bar', url: bare });
  check('S22 invalid name rejected', r3.status === 400);
  // S23 rename
  const rn = await api('PATCH', `repos/${id}/remotes/origin`, { new_name: 'upstream' });
  check('S23 remote rename', rn.status === 200);
  const remotes = await api('GET', `repos/${id}/remotes`);
  check('S23 remotes has upstream', remotes.body?.some(rem => rem.name === 'upstream'));
  // delete + dangling branch config cleanup
  git('config', 'branch.main.remote', 'upstream');
  git('config', 'branch.main.merge', 'refs/heads/main');
  const del = await api('DELETE', `repos/${id}/remotes/upstream`);
  check('S23 remote delete', del.status === 200 && del.body?.removed === true);
  const cfg = gitRaw(repoPath, 'config', '--get', 'branch.main.remote');
  check('S23 dangling branch remote cleaned', cfg.status !== 0 || cfg.stdout === '');
  fs.rmSync(tmp, { recursive: true, force: true });
})();

// ================= S24-S26: revert =================
await (async () => {
  // S24 revert commit
  const { repoPath, git, tmp } = setupRepo('s24');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'v1\n');
  git('add', '.');
  git('commit', '-m', 'c1');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), 'v2\n');
  git('commit', '-am', 'c2');
  const id = await openRepo(repoPath);
  const c2 = git('rev-parse', 'HEAD');
  const r = await api('POST', `repos/${id}/revert`, { commits: [c2] });
  check('S24 revert success', r.status === 200 && r.body?.reverted === true);
  const content = fs.readFileSync(path.join(repoPath, 'a.txt'), 'utf8');
  check('S24 file reverted', content === 'v1\n');
  fs.rmSync(tmp, { recursive: true, force: true });
})();

await (async () => {
  // S25 revert merge commit rejected
  const { repoPath, git, tmp } = setupRepo('s25');
  git('checkout', '-b', 'feature');
  fs.writeFileSync(path.join(repoPath, 'f.txt'), 'f\n');
  git('add', '.');
  git('commit', '-m', 'feat');
  git('checkout', 'main');
  fs.writeFileSync(path.join(repoPath, 'm.txt'), 'm\n');
  git('add', '.');
  git('commit', '-m', 'main');
  gitRaw(repoPath, 'merge', 'feature', '--no-ff', '-m', 'merge');
  const id = await openRepo(repoPath);
  const mergeHead = git('rev-parse', 'HEAD');
  const r = await api('POST', `repos/${id}/revert`, { commits: [mergeHead] });
  check('S25 revert merge rejected', r.status === 400 && r.body?.error?.code === 'REVERT_MERGE_COMMIT');
  fs.rmSync(tmp, { recursive: true, force: true });
})();

await (async () => {
  // S26 revert root commit rejected (setupRepo's initial README commit is root)
  const { repoPath, git, tmp } = setupRepo('s26');
  const id = await openRepo(repoPath);
  // setupRepo committed README as the root commit; HEAD~0 is that root.
  const root = git('rev-list', '--max-parents=0', 'HEAD');
  const r = await api('POST', `repos/${id}/revert`, { commits: [root] });
  check('S26 revert root rejected', r.status === 400 && r.body?.error?.code === 'ROOT_COMMIT');
  fs.rmSync(tmp, { recursive: true, force: true });
})();

// ================= S26b: revert 空提交 → EMPTY_COMMIT（A57） =================
await (async () => {
  const { repoPath, git, tmp } = setupRepo('s26b');
  git('config', 'core.hooksPath', '/dev/null');
  // c1: empty commit (--allow-empty). Reverting it produces "nothing to commit"
  // on stdout (not stderr) with exit=1 — must be classified EMPTY_COMMIT.
  git('commit', '--allow-empty', '-m', 'empty revert target');
  const id = await openRepo(repoPath);
  const emptyHead = git('rev-parse', 'HEAD');
  const r = await api('POST', `repos/${id}/revert`, { commits: [emptyHead] });
  check('S26b revert empty → EMPTY_COMMIT', r.status === 409 && r.body?.error?.code === 'EMPTY_COMMIT');
  const st = await api('GET', `repos/${id}/status?force=true`);
  check('S26b op null after empty revert', st.body?.op_in_progress === null);
  fs.rmSync(tmp, { recursive: true, force: true });
})();

// ================= S27-S28: gitignore =================
await (async () => {
  const { repoPath, git, tmp } = setupRepo('s27');
  fs.writeFileSync(path.join(repoPath, 'a.log'), 'log\n');
  fs.writeFileSync(path.join(repoPath, 'keep.txt'), 'keep\n');
  const id = await openRepo(repoPath);
  // a.log should be untracked
  let st = await api('GET', `repos/${id}/status?force=true`);
  check('S27 a.log untracked before', st.body?.untracked?.some(f => f.path === 'a.log') === true);
  // S27 append rule
  const add = await api('POST', `repos/${id}/gitignore/add`, { rules: ['*.log'] });
  check('S27 gitignore append', add.status === 200 && add.body?.added === true);
  st = await api('GET', `repos/${id}/status?force=true`);
  check('S27 a.log gone after ignore', st.body?.untracked?.some(f => f.path === 'a.log') === false);
  check('S27 keep.txt still untracked', st.body?.untracked?.some(f => f.path === 'keep.txt') === true);
  // S28 target traversal
  const r = await api('GET', `repos/${id}/gitignore?target=../../etc/passwd`);
  check('S28 target traversal rejected', r.status === 400);
  fs.rmSync(tmp, { recursive: true, force: true });
})();

// ================= S29-S33: commit search =================
await (async () => {
  const { repoPath, git, tmp } = setupRepo('s29');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), '1\n');
  git('add', '.');
  git('commit', '-m', 'fix login bug');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), '2\n');
  git('commit', '-am', 'add feature');
  fs.writeFileSync(path.join(repoPath, 'a.txt'), '3\n');
  git('commit', '-am', 'fix performance');
  const id = await openRepo(repoPath);
  // S29 search by message
  const r = await api('GET', `repos/${id}/search?q=fix&type=message&page=1&per_page=10`);
  check('S29 search message', r.status === 200 && r.body?.results?.length >= 2);
  // S30 search by hash
  const head = git('rev-parse', 'HEAD');
  const prefix = head.slice(0, 7);
  const rh = await api('GET', `repos/${id}/search?q=${prefix}&type=hash&page=1&per_page=10`);
  check('S30 search hash prefix', rh.status === 200 && rh.body?.results?.length === 1);
  // S31 short keyword rejected
  const rs = await api('GET', `repos/${id}/search?q=a&type=message`);
  check('S31 short keyword 400', rs.status === 400);
  // S33 non-hex hash rejected
  const rhx = await api('GET', `repos/${id}/search?q=main&type=hash`);
  check('S33 non-hex hash 400', rhx.status === 400);
  fs.rmSync(tmp, { recursive: true, force: true });
})();

await (async () => {
  // S32 empty repo search -> empty
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-p3-s32-'));
  const repoPath = path.join(tmp, 'repo');
  fs.mkdirSync(repoPath, { recursive: true });
  const git = (...args) => gitIn(repoPath, ...args);
  git('init', '-b', 'main');
  git('config', 'user.email', 't@t.com');
  git('config', 'user.name', 'Test');
  const id = await openRepo(repoPath);
  const r = await api('GET', `repos/${id}/search?q=fix&type=message`);
  check('S32 empty repo search empty', r.status === 200 && r.body?.results?.length === 0 && r.body?.has_more === false);
  fs.rmSync(tmp, { recursive: true, force: true });
})();

process.exit(summary('Phase 3 E2E'));
