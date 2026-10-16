/**
 * Heimdall Phase 2 行级暂存 E2E 测试。
 *
 * 覆盖 8 个验收场景（POST /api/repos/{id}/diff/lines）：
 *   1. 行级暂存选中行 —— 选择某变更块的行 stage，该块从未暂存 diff 消失
 *   2. 行级取消暂存 —— 选择已暂存行 unstage，行移回未暂存区，工作区内容不变
 *   3. 行级回滚 —— 选择某变更块的行 revert，所选行恢复到 HEAD 版本
 *   4. 行级暂存跨 hunk —— 一次 apply 把第 1、3 hunk 移入暂存
 *   5. 二进制文件禁用 —— 二进制文件调 diff/lines 被拒绝（>=400）
 *   6. 部分暂存 —— 某 hunk 部分行已暂存，再 stage 其余行
 *   7. 部分暂存状态下回滚 —— 选中未暂存行 revert，已暂存部分不受影响
 *   8. 未跟踪文件禁用 —— 未跟踪文件调 diff/lines 被拒绝（>=400）
 *
 * 约束：
 *   - 用 Node.js 直接 HTTP 调用后端 API（helpers.mjs 的 nodeApi），不用 Playwright。
 *   - 后端已在 HEIMDALL_PORT（默认 2652）运行。
 *   - CSRF token 由后端随机生成，故先 GET 首页从 <meta name="heimdall-csrf"> 解析真实 token。
 *   - 每个场景独立创建临时 git 仓库，通过 POST /api/projects/open 打开获取 repo id。
 *   - 行号取自 diff API 返回的 right_lines/left_lines（kind/text/left_number/right_number）。
 */
// Ensure localhost connections bypass any corporate proxy (Node fetch
// respects NO_PROXY). Without this, fetch to localhost fails on machines
// behind a proxy that intercepts loopback traffic.
process.env.NO_PROXY = process.env.NO_PROXY || 'localhost,127.0.0.1';
process.env.no_proxy = process.env.no_proxy || 'localhost,127.0.0.1';

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { makeReporter, gitIn, nodeApi, TEST_PORT } from './helpers.mjs';

const BASE = `http://localhost:${TEST_PORT}`;
const { check, summary } = makeReporter();

/** 带超时重试的 API 调用：后端短暂饱和 / 网络瞬断时重试，超时 10s 防止请求
 *  悬挂至 TCP 超时（数分钟）导致套件卡住。重试上限 3 次，退避 300ms 起递增。
 *  仅重试网络层错误与 5xx 瞬时错误；4xx（CSRF/校验）确定性错误直接抛出。
 *  内部复用 nodeApi，CSRF 已由 nodeApi 校验，此处不再重复传。 */
const FETCH_TIMEOUT_MS = 10_000;
async function apiWithRetry(method, ep, body, retries = 3) {
  let lastErr;
  for (let i = 0; i < retries; i++) {
    try {
      return await nodeApi(
        BASE,
        method,
        ep,
        body,
        CSRF,
        AbortSignal.timeout(FETCH_TIMEOUT_MS),
      );
    } catch (e) {
      lastErr = e;
      const netErr = e.name === 'TimeoutError' || e.message.includes('fetch failed')
        || e.cause?.code === 'ECONNREFUSED' || e.cause?.code === 'UND_ERR_SOCKET';
      if (netErr) {
        await new Promise((r) => setTimeout(r, 300 * (i + 1)));
        continue;
      }
      throw e;
    }
  }
  throw lastErr;
}

// ---- 获取真实 CSRF token（后端随机生成，从首页 <meta> 解析）----
async function fetchCsrfToken() {
  const res = await fetch(`${BASE}/`);
  const html = await res.text();
  const m = html.match(/<meta name="heimdall-csrf" content="([^"]+)">/);
  return m ? m[1] : 'test-token';
}
const CSRF = await fetchCsrfToken();
console.log(`CSRF token acquired: ${CSRF.slice(0, 6)}…`);

// ---- 临时仓库根目录 ----
const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-phase2-line-'));

/** 在 tmpRoot 下创建一个已初始化的 git 仓库（含一次基线提交）。 */
function makeRepo(name) {
  const p = path.join(tmpRoot, name);
  fs.mkdirSync(p, { recursive: true });
  gitIn(p, 'init', '-b', 'main');
  gitIn(p, 'config', 'user.email', 'test@test.com');
  gitIn(p, 'config', 'user.name', 'Test');
  return p;
}

/** 通过 API 打开仓库，返回 repo id。 */
async function openRepo(repoPath) {
  const r = await apiWithRetry('POST', 'projects', { path: repoPath });
  return r.body?.id;
}

/** 获取指定 path 的未暂存 diff（right_lines / left_lines）。 */
async function getUnstagedDiff(id, filePath) {
  return apiWithRetry('GET', `repos/${id}/diff?path=${encodeURIComponent(filePath)}`, null);
}

/** 获取指定 path 的已暂存 diff。 */
async function getStagedDiff(id, filePath) {
  return apiWithRetry('GET', `repos/${id}/diff/staged?path=${encodeURIComponent(filePath)}`, null);
}

/** 获取仓库状态。 */
async function getStatus(id) {
  return apiWithRetry('GET', `repos/${id}/status`, null);
}

/** 调行级操作 API。 */
async function lineStage(id, filePath, action, ranges) {
  return apiWithRetry(
    'POST',
    `repos/${id}/diff/lines`,
    { path: filePath, action, ranges },
  );
}

/** 把 right_lines 文本拼起来，便于包含断言。 */
function rightText(diff) {
  return (diff?.right_lines || []).map((l) => l.text).join('\n');
}
function leftText(diff) {
  return (diff?.left_lines || []).map((l) => l.text).join('\n');
}

/** diff 中是否存在指定文本的「新增行」（kind='+')。行级暂存后，已暂存的新增行
 *  会从未暂存 diff 的新增行中消失，但仍可能作为上下文行（kind=' ')保留，因此
 *  断言只看新增行，不看全部 right_lines 文本。 */
function hasAddedLine(diff, text) {
  return (diff?.right_lines || []).some((l) => l.kind === '+' && l.text === text);
}
/** diff 中是否存在指定文本的「删除行」（kind='-')。 */
function hasDeletedLine(diff, text) {
  return (diff?.left_lines || []).some((l) => l.kind === '-' && l.text === text);
}

/** 场景隔离：单个场景抛异常不中断整体。 */
let scenarioCount = 0;
async function scenario(label, fn) {
  scenarioCount++;
  try {
    await fn();
  } catch (e) {
    console.log(`  FAIL ${label} 执行异常（已隔离，继续后续场景）: ${String(e).slice(0, 200)}`);
    check(`${label} 未崩溃继续`, false);
  }
}

// ============================================================
// S1: 行级暂存选中行 —— 选择某变更块的行 stage，该块从未暂存 diff 消失
// ============================================================
await scenario('S1 行级暂存选中行', async () => {
  console.log('\n[S1] 行级暂存选中行');
  const repo = makeRepo('s1-stage-selected');
  // 基线：3 行；工作区改第 2 行 + 末尾新增 1 行 → 两个独立变更块
  fs.writeFileSync(path.join(repo, 'a.txt'), 'line1\nline2\nline3\n');
  gitIn(repo, 'add', '.');
  gitIn(repo, 'commit', '-m', 'base');
  fs.writeFileSync(path.join(repo, 'a.txt'), 'line1\nCHANGED2\nline3\nNEW4\n');

  const id = await openRepo(repo);
  check('S1 打开仓库成功', !!id);

  const unstaged = await getUnstagedDiff(id, 'a.txt');
  check('S1 未暂存 diff 返回 200', unstaged.status === 200);
  check('S1 未暂存 diff 非二进制', unstaged.body?.binary === false);
  // 定位 NEW4 的 right_number（新增行）
  const new4 = (unstaged.body?.right_lines || []).find((l) => l.text === 'NEW4');
  check('S1 diff 含 NEW4 新增行', !!new4 && new4.kind === '+');
  check('S1 NEW4 有 right_number', typeof new4?.right_number === 'number');

  // 只暂存 NEW4 这一行（右侧第 4 行）
  const r = await lineStage(id, 'a.txt', 'stage', [
    { side: 'right', from: new4.right_number, to: new4.right_number },
  ]);
  check('S1 stage 返回 200', r.status === 200);
  check('S1 stage applied=true', r.body?.applied === true);

  // 已暂存 diff 应含 NEW4（作为新增行）
  const staged = await getStagedDiff(id, 'a.txt');
  check('S1 已暂存 diff 含 NEW4 新增行', hasAddedLine(staged.body, 'NEW4'));

  // 未暂存 diff 不应再含 NEW4 新增行（该块已移入暂存；NEW4 可能仍作为上下文行存在）
  const unstaged2 = await getUnstagedDiff(id, 'a.txt');
  check('S1 未暂存 diff 不再含 NEW4 新增行', !hasAddedLine(unstaged2.body, 'NEW4'));
  // CHANGED2 仍在未暂存（未被选中，仍为新增行）
  check('S1 未暂存 diff 仍含 CHANGED2 新增行', hasAddedLine(unstaged2.body, 'CHANGED2'));
});

// ============================================================
// S2: 行级取消暂存 —— 选择已暂存行 unstage，行移回未暂存区，工作区内容不变
// ============================================================
await scenario('S2 行级取消暂存', async () => {
  console.log('\n[S2] 行级取消暂存');
  const repo = makeRepo('s2-unstage');
  fs.writeFileSync(path.join(repo, 'b.txt'), 'line1\nline2\nline3\n');
  gitIn(repo, 'add', '.');
  gitIn(repo, 'commit', '-m', 'base');
  // 工作区整体修改
  fs.writeFileSync(path.join(repo, 'b.txt'), 'line1\nCHANGED2\nline3\nNEW4\n');
  const id = await openRepo(repo);
  check('S2 打开仓库成功', !!id);

  // 先整体 stage（用文件级暂存）
  const stRes = await apiWithRetry('POST', `repos/${id}/stage`, { files: ['b.txt'] });
  check('S2 文件级暂存返回 200', stRes.status === 200);
  const stagedBefore = await getStagedDiff(id, 'b.txt');
  check('S2 已暂存 diff 含 NEW4', rightText(stagedBefore.body).includes('NEW4'));

  // 工作区内容快照（unstage 不应改动工作区）
  const workBefore = fs.readFileSync(path.join(repo, 'b.txt'), 'utf8');

  // 取消暂存 NEW4 行：NEW4 是新增行（kind='+'），按 API 修正 #3：
  // side="right" 对应新增行，使用 right_number
  const new4Staged = (stagedBefore.body?.right_lines || []).find((l) => l.text === 'NEW4');
  check('S2 已暂存 diff 含 NEW4 新增行', !!new4Staged);
  check('S2 NEW4 kind 为 +', new4Staged?.kind === '+');

  const r = await lineStage(id, 'b.txt', 'unstage', [
    { side: 'right', from: new4Staged.right_number, to: new4Staged.right_number },
  ]);
  check('S2 unstage 返回 200', r.status === 200);
  check('S2 unstage applied=true', r.body?.applied === true);

  // 已暂存 diff 不再含 NEW4 新增行（取消暂存后该行移回未暂存区）
  const stagedAfter = await getStagedDiff(id, 'b.txt');
  check('S2 已暂存 diff 不再含 NEW4 新增行', !hasAddedLine(stagedAfter.body, 'NEW4'));

  // 未暂存 diff 应重新含 NEW4 新增行
  const unstagedAfter = await getUnstagedDiff(id, 'b.txt');
  check('S2 未暂存 diff 重新含 NEW4 新增行', hasAddedLine(unstagedAfter.body, 'NEW4'));

  // 工作区内容不变
  const workAfter = fs.readFileSync(path.join(repo, 'b.txt'), 'utf8');
  check('S2 unstage 后工作区内容不变', workAfter === workBefore);
});

// ============================================================
// S3: 行级回滚 —— 选择某变更块的行 revert，所选行恢复到 HEAD 版本
// ============================================================
await scenario('S3 行级回滚', async () => {
  console.log('\n[S3] 行级回滚');
  const repo = makeRepo('s3-revert');
  fs.writeFileSync(path.join(repo, 'c.txt'), 'line1\nline2\nline3\n');
  gitIn(repo, 'add', '.');
  gitIn(repo, 'commit', '-m', 'base');
  // 工作区：改第 2 行 + 末尾新增 NEW4 → 两个变更块
  fs.writeFileSync(path.join(repo, 'c.txt'), 'line1\nCHANGED2\nline3\nNEW4\n');
  const id = await openRepo(repo);
  check('S3 打开仓库成功', !!id);

  const unstaged = await getUnstagedDiff(id, 'c.txt');
  const new4 = (unstaged.body?.right_lines || []).find((l) => l.text === 'NEW4');
  check('S3 未暂存 diff 含 NEW4', !!new4);

  // 回滚 NEW4 行（右侧行号）
  const r = await lineStage(id, 'c.txt', 'revert', [
    { side: 'right', from: new4.right_number, to: new4.right_number },
  ]);
  check('S3 revert 返回 200', r.status === 200);
  check('S3 revert applied=true', r.body?.applied === true);

  // NEW4 行应从工作区消失（恢复到 HEAD：3 行）
  const workAfter = fs.readFileSync(path.join(repo, 'c.txt'), 'utf8');
  check('S3 工作区不再含 NEW4', !workAfter.includes('NEW4'));
  // CHANGED2 仍在（未被 revert）
  check('S3 工作区仍含 CHANGED2', workAfter.includes('CHANGED2'));
  // line1/line3 仍在
  check('S3 工作区仍含 line1', workAfter.includes('line1'));
  check('S3 工作区仍含 line3', workAfter.includes('line3'));
});

// ============================================================
// S4: 行级暂存跨 hunk —— 一次 apply 把第 1、3 hunk 移入暂存
// ============================================================
await scenario('S4 行级暂存跨 hunk', async () => {
  console.log('\n[S4] 行级暂存跨 hunk');
  const repo = makeRepo('s4-cross-hunk');
  // 基线：3 段，每段 3 行，段间空行分隔 → 3 个独立 hunk
  const base =
    'section1-A\nsection1-B\nsection1-C\n\n' +
    'section2-A\nsection2-B\nsection2-C\n\n' +
    'section3-A\nsection3-B\nsection3-C\n';
  fs.writeFileSync(path.join(repo, 'd.txt'), base);
  gitIn(repo, 'add', '.');
  gitIn(repo, 'commit', '-m', 'base');
  // 修改每段的第 1 行 → 3 个 hunk
  const changed =
    'CHANGED-1-A\nsection1-B\nsection1-C\n\n' +
    'section2-A\nsection2-B\nsection2-C\n\n' +
    'CHANGED-3-A\nsection3-B\nsection3-C\n';
  fs.writeFileSync(path.join(repo, 'd.txt'), changed);
  const id = await openRepo(repo);
  check('S4 打开仓库成功', !!id);

  const unstaged = await getUnstagedDiff(id, 'd.txt');
  // 找到两个新增行（右侧）的行号
  const h1 = (unstaged.body?.right_lines || []).find((l) => l.text === 'CHANGED-1-A');
  const h3 = (unstaged.body?.right_lines || []).find((l) => l.text === 'CHANGED-3-A');
  check('S4 diff 含 CHANGED-1-A 新增行', !!h1 && h1.kind === '+');
  check('S4 diff 含 CHANGED-3-A 新增行', !!h3 && h3.kind === '+');

  // 一次调用传两组 ranges，同时暂存第 1、3 hunk
  const r = await lineStage(id, 'd.txt', 'stage', [
    { side: 'right', from: h1.right_number, to: h1.right_number },
    { side: 'right', from: h3.right_number, to: h3.right_number },
  ]);
  check('S4 跨 hunk stage 返回 200', r.status === 200);
  check('S4 跨 hunk stage applied=true', r.body?.applied === true);

  // 已暂存 diff 应同时含两个 hunk 的新增行
  const staged = await getStagedDiff(id, 'd.txt');
  check('S4 已暂存 diff 含 CHANGED-1-A 新增行', hasAddedLine(staged.body, 'CHANGED-1-A'));
  check('S4 已暂存 diff 含 CHANGED-3-A 新增行', hasAddedLine(staged.body, 'CHANGED-3-A'));

  // 未暂存 diff 不应再含这两个变更块的新增行（已移入暂存；可能仍作为上下文行存在）
  const unstaged2 = await getUnstagedDiff(id, 'd.txt');
  check('S4 未暂存 diff 不再含 CHANGED-1-A 新增行', !hasAddedLine(unstaged2.body, 'CHANGED-1-A'));
  check('S4 未暂存 diff 不再含 CHANGED-3-A 新增行', !hasAddedLine(unstaged2.body, 'CHANGED-3-A'));
});

// ============================================================
// S5: 二进制文件禁用 —— 二进制文件调 diff/lines 被拒绝（>=400）
// ============================================================
await scenario('S5 二进制文件禁用', async () => {
  console.log('\n[S5] 二进制文件禁用');
  const repo = makeRepo('s5-binary');
  // 基线：文本文件
  fs.writeFileSync(path.join(repo, 'bin.dat'), 'text-base\n');
  gitIn(repo, 'add', '.');
  gitIn(repo, 'commit', '-m', 'base');
  // 工作区：写入含 NUL 字节的二进制内容
  const binContent = Buffer.from([0x42, 0x49, 0x4e, 0x00, 0x01, 0x02, 0x03, 0x00, 0xff]);
  fs.writeFileSync(path.join(repo, 'bin.dat'), binContent);

  const id = await openRepo(repo);
  check('S5 打开仓库成功', !!id);

  // 确认 diff API 把它识别为二进制
  const diff = await getUnstagedDiff(id, 'bin.dat');
  check('S5 diff 识别为二进制', diff.body?.binary === true);

  // 行级操作应被拒绝（后端 git.rs line_stage 对二进制文件返回 400 BAD_REQUEST）
  const r = await lineStage(id, 'bin.dat', 'stage', [
    { side: 'right', from: 1, to: 1 },
  ]);
  check('S5 二进制文件行级操作被拒绝（400）', r.status === 400);
  check('S5 错误信息含二进制', String(r.body?.error?.message || '').includes('二进制'));
  check('S5 二进制文件未被改动（仍含 NUL）',
    fs.readFileSync(path.join(repo, 'bin.dat')).includes(0));
});

// ============================================================
// S6: 部分暂存 —— 某 hunk 部分行已暂存，再 stage 其余行
// ============================================================
await scenario('S6 部分暂存', async () => {
  console.log('\n[S6] 部分暂存');
  const repo = makeRepo('s6-partial-stage');
  // 基线：3 行
  fs.writeFileSync(path.join(repo, 'e.txt'), 'line1\nline2\nline3\n');
  gitIn(repo, 'add', '.');
  gitIn(repo, 'commit', '-m', 'base');
  // 工作区：同一 hunk 内连续新增两行
  fs.writeFileSync(path.join(repo, 'e.txt'), 'line1\nline2\nNEW-A\nNEW-B\nline3\n');
  const id = await openRepo(repo);
  check('S6 打开仓库成功', !!id);

  const unstaged = await getUnstagedDiff(id, 'e.txt');
  const newA = (unstaged.body?.right_lines || []).find((l) => l.text === 'NEW-A');
  const newB = (unstaged.body?.right_lines || []).find((l) => l.text === 'NEW-B');
  check('S6 diff 含 NEW-A', !!newA && newA.kind === '+');
  check('S6 diff 含 NEW-B', !!newB && newB.kind === '+');

  // 先只暂存 NEW-A
  const r1 = await lineStage(id, 'e.txt', 'stage', [
    { side: 'right', from: newA.right_number, to: newA.right_number },
  ]);
  check('S6 第一次 stage（NEW-A）返回 200', r1.status === 200);

  // 已暂存 diff 含 NEW-A 新增行，不含 NEW-B 新增行
  const staged1 = await getStagedDiff(id, 'e.txt');
  check('S6 已暂存 diff 含 NEW-A 新增行', hasAddedLine(staged1.body, 'NEW-A'));
  check('S6 已暂存 diff 不含 NEW-B 新增行', !hasAddedLine(staged1.body, 'NEW-B'));

  // 未暂存 diff 仍含 NEW-B 新增行
  const unstaged1 = await getUnstagedDiff(id, 'e.txt');
  check('S6 未暂存 diff 仍含 NEW-B 新增行', hasAddedLine(unstaged1.body, 'NEW-B'));

  // 再暂存 NEW-B（剩余行）
  const r2 = await lineStage(id, 'e.txt', 'stage', [
    { side: 'right', from: newB.right_number, to: newB.right_number },
  ]);
  check('S6 第二次 stage（NEW-B）返回 200', r2.status === 200);

  // 已暂存 diff 现在含两行新增行
  const staged2 = await getStagedDiff(id, 'e.txt');
  check('S6 已暂存 diff 含 NEW-A 与 NEW-B 新增行',
    hasAddedLine(staged2.body, 'NEW-A') && hasAddedLine(staged2.body, 'NEW-B'));

  // 未暂存 diff 不再含任一新增行（可能仍作为上下文行存在）
  const unstaged2 = await getUnstagedDiff(id, 'e.txt');
  check('S6 未暂存 diff 不再含 NEW-A/NEW-B 新增行',
    !hasAddedLine(unstaged2.body, 'NEW-A') && !hasAddedLine(unstaged2.body, 'NEW-B'));
});

// ============================================================
// S7: 部分暂存状态下回滚 —— 选中未暂存行 revert，已暂存部分不受影响
// ============================================================
await scenario('S7 部分暂存状态下回滚', async () => {
  console.log('\n[S7] 部分暂存状态下回滚');
  const repo = makeRepo('s7-partial-revert');
  fs.writeFileSync(path.join(repo, 'f.txt'), 'line1\nline2\nline3\n');
  gitIn(repo, 'add', '.');
  gitIn(repo, 'commit', '-m', 'base');
  // 工作区：连续新增两行
  fs.writeFileSync(path.join(repo, 'f.txt'), 'line1\nline2\nNEW-A\nNEW-B\nline3\n');
  const id = await openRepo(repo);
  check('S7 打开仓库成功', !!id);

  const unstaged0 = await getUnstagedDiff(id, 'f.txt');
  const newA = (unstaged0.body?.right_lines || []).find((l) => l.text === 'NEW-A');
  const newB = (unstaged0.body?.right_lines || []).find((l) => l.text === 'NEW-B');
  check('S7 diff 含 NEW-A', !!newA);
  check('S7 diff 含 NEW-B', !!newB);

  // 先暂存 NEW-A
  const r1 = await lineStage(id, 'f.txt', 'stage', [
    { side: 'right', from: newA.right_number, to: newA.right_number },
  ]);
  check('S7 stage NEW-A 返回 200', r1.status === 200);
  const stagedBefore = await getStagedDiff(id, 'f.txt');
  check('S7 已暂存 diff 含 NEW-A', rightText(stagedBefore.body).includes('NEW-A'));

  // 回滚未暂存的 NEW-B 行
  const r2 = await lineStage(id, 'f.txt', 'revert', [
    { side: 'right', from: newB.right_number, to: newB.right_number },
  ]);
  check('S7 revert NEW-B 返回 200', r2.status === 200);

  // 工作区不再含 NEW-B，但仍含 NEW-A
  const workAfter = fs.readFileSync(path.join(repo, 'f.txt'), 'utf8');
  check('S7 工作区不再含 NEW-B', !workAfter.includes('NEW-B'));
  check('S7 工作区仍含 NEW-A', workAfter.includes('NEW-A'));

  // 已暂存部分不受影响：仍含 NEW-A
  const stagedAfter = await getStagedDiff(id, 'f.txt');
  check('S7 已暂存 diff 仍含 NEW-A（未受 revert 影响）',
    rightText(stagedAfter.body).includes('NEW-A'));
});

// ============================================================
// S8: 未跟踪文件禁用 —— 未跟踪文件调 diff/lines 被拒绝（>=400）
// ============================================================
await scenario('S8 未跟踪文件禁用', async () => {
  console.log('\n[S8] 未跟踪文件禁用');
  const repo = makeRepo('s8-untracked');
  fs.writeFileSync(path.join(repo, 'tracked.txt'), 'base\n');
  gitIn(repo, 'add', '.');
  gitIn(repo, 'commit', '-m', 'base');
  // 创建一个未跟踪文件
  fs.writeFileSync(path.join(repo, 'untracked.txt'), 'untracked-line1\nuntracked-line2\n');
  const id = await openRepo(repo);
  check('S8 打开仓库成功', !!id);

  // 确认它在未跟踪列表
  const st = await getStatus(id);
  check('S8 状态含 untracked.txt',
    (st.body?.untracked || []).some((e) => e.path === 'untracked.txt'));

  // 行级操作应被拒绝（未跟踪文件无 index 记录，git apply --cached 失败 → 400）
  const r = await lineStage(id, 'untracked.txt', 'stage', [
    { side: 'right', from: 1, to: 1 },
  ]);
  check('S8 未跟踪文件行级操作被拒绝（400）', r.status === 400);
  check('S8 错误信息含未跟踪', String(r.body?.error?.message || '').includes('未跟踪'));
  // 未跟踪文件内容未被改动
  check('S8 未跟踪文件内容不变',
    fs.readFileSync(path.join(repo, 'untracked.txt'), 'utf8') === 'untracked-line1\nuntracked-line2\n');
});

console.log(`\n共执行 ${scenarioCount} 个场景（每个场景独立隔离）`);
process.exit(summary('Phase 2: Line Staging') === 0 ? 0 : 1);
