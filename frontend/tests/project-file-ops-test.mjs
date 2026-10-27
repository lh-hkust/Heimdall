/**
 * Heimdall 项目树文件操作专项测试（/projects/:id/file 的三个端点）
 *
 * 覆盖验收项：
 * - A25: POST /projects/:id/file 创建文件/目录；空路径、`.`、`..` 越界、已存在 → 400
 * - A26: DELETE /projects/:id/file 删除文件/目录；关键目录（.git/.idea/.hg/.svn）→ 400；
 *        项目根本身 → 400；不存在 → 404
 * - A27: POST /projects/:id/file/rename 重命名；新名含 /、\ 或 `..` → 400；目标已存在 → 400
 * - A28: 三个端点均需 CSRF（缺 CSRF → 403）；项目不存在 → 404
 *
 * 这三个端点在同一提交 920cade 中被删除，但前端 App.vue 仍在调用
 * （createFile/deleteFile/renameFile），修复前必然 404。
 *
 * 依赖共享后端实例（run-verification.sh 启动 HEIMDALL_PORT=2652）。
 * 本套件为纯 API 层测试，不需要浏览器页面。
 */
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { gitIn } from './helpers.mjs';

const BASE = `http://localhost:${process.env.HEIMDALL_PORT || 2652}`;

const passed = [];
const failed = [];
function check(name, cond, detail = '') {
  if (cond) { passed.push(name); console.log(`  OK ${name}`); }
  else { failed.push(name); console.log(`  FAIL ${name} ${detail}`); }
}

// ---- 辅助：Node 侧 HTTP（带 CSRF）--------------------------------------
async function api(method, ep, body, csrf) {
  const headers = { 'Content-Type': 'application/json' };
  if (csrf) headers['X-Heimdall-CSRF'] = csrf;
  const res = await fetch(`${BASE}/api/${ep}`, {
    method,
    headers,
    body: body ? JSON.stringify(body) : undefined,
    signal: AbortSignal.timeout(15000),
  });
  const text = await res.text();
  let json = null;
  try { json = JSON.parse(text); } catch (_) { json = { _raw: text }; }
  return { status: res.status, body: json };
}

// ---- 辅助：无 CSRF 请求 ----------------------------------------------
async function apiNoCsrf(method, ep, body) {
  return api(method, ep, body, null);
}

// ---- 获取 CSRF token --------------------------------------------------
const htmlResp = await fetch(`${BASE}/`);
const html = await htmlResp.text();
const csrfMatch = html.match(/name="heimdall-csrf" content="([^"]+)"/);
if (!csrfMatch) {
  console.error('无法获取 CSRF token');
  process.exit(1);
}
const CSRF = csrfMatch[1];

// ---- fixture：临时项目目录 --------------------------------------------
const tmpRoot = mkdtempSync(join(tmpdir(), 'heimdall-file-ops-'));
const projectRoot = join(tmpRoot, 'file-ops-project');
mkdirSync(projectRoot, { recursive: true });
// 初始化真实 git 仓库（伪造 .git 会让 open_project 的 git status 失败 500）
// 同时提供真实 .git 目录用于验证关键目录保护。
gitIn(projectRoot, 'init', '-q');
gitIn(projectRoot, 'config', 'user.email', 't@t.com');
gitIn(projectRoot, 'config', 'user.name', 'test');
writeFileSync(join(projectRoot, 'README.md'), 'hello\n');
gitIn(projectRoot, 'add', '.');
gitIn(projectRoot, 'commit', '-qm', 'initial');
writeFileSync(join(projectRoot, 'existing.txt'), 'existing\n');
mkdirSync(join(projectRoot, 'existing-dir'), { recursive: true });
writeFileSync(join(projectRoot, 'old.txt'), 'old\n');

// 打开项目，取得 id
const openRes = await api('POST', 'projects', { path: projectRoot }, CSRF);
if (openRes.status !== 200) {
  console.error(`无法打开测试项目：${openRes.status} ${JSON.stringify(openRes.body)}`);
  rmSync(tmpRoot, { recursive: true, force: true });
  process.exit(1);
}
const projectId = openRes.body.id;
// 确保项目根 .idea 不干扰（后端默认模式只计算路径不创建）

// =====================================================================
console.log('\n[A25] POST /projects/:id/file 创建文件与目录');
// =====================================================================
{
  const createFileRes = await api('POST', `projects/${projectId}/file`, { path: 'a.txt' }, CSRF);
  check('A25 创建文件返回 200 + created=true',
    createFileRes.status === 200 && createFileRes.body?.created === true,
    `status=${createFileRes.status} body=${JSON.stringify(createFileRes.body)}`);
  check('A25 创建的文件在文件系统中存在', existsSync(join(projectRoot, 'a.txt')));

  const createDirRes = await api('POST', `projects/${projectId}/file`,
    { path: 'sub/dir', is_dir: true }, CSRF);
  check('A25 创建目录返回 200 + created=true',
    createDirRes.status === 200 && createDirRes.body?.created === true,
    `status=${createDirRes.status} body=${JSON.stringify(createDirRes.body)}`);
  check('A25 创建的目录在文件系统中存在', existsSync(join(projectRoot, 'sub', 'dir')));

  const nestedFileRes = await api('POST', `projects/${projectId}/file`,
    { path: 'sub/nested.txt' }, CSRF);
  check('A25 创建嵌套文件父目录自动创建',
    nestedFileRes.status === 200 && existsSync(join(projectRoot, 'sub', 'nested.txt')),
    `status=${nestedFileRes.status}`);

  // 拒绝场景
  for (const [label, path] of [
    ['空路径', ''],
    ['单点路径', '.'],
    ['带斜点路径', './'],
    ['父目录穿越', '../outside.txt'],
  ]) {
    const res = await api('POST', `projects/${projectId}/file`, { path }, CSRF);
    check(`A25 创建拒绝${label}返回 400`, res.status === 400,
      `path="${path}" status=${res.status} body=${JSON.stringify(res.body)}`);
  }
  const dupRes = await api('POST', `projects/${projectId}/file`, { path: 'existing.txt' }, CSRF);
  check('A25 创建已存在路径返回 400', dupRes.status === 400,
    `status=${dupRes.status}`);
  const dupDirRes = await api('POST', `projects/${projectId}/file`,
    { path: 'existing-dir', is_dir: true }, CSRF);
  check('A25 创建已存在目录返回 400', dupDirRes.status === 400,
    `status=${dupDirRes.status}`);
}

// =====================================================================
console.log('\n[A26] DELETE /projects/:id/file 删除文件与目录');
// =====================================================================
{
  const delFileRes = await api('DELETE', `projects/${projectId}/file`, { path: 'a.txt' }, CSRF);
  check('A26 删除文件返回 200 + deleted=true',
    delFileRes.status === 200 && delFileRes.body?.deleted === true,
    `status=${delFileRes.status} body=${JSON.stringify(delFileRes.body)}`);
  check('A26 删除后文件不存在', !existsSync(join(projectRoot, 'a.txt')));

  const delDirRes = await api('DELETE', `projects/${projectId}/file`, { path: 'sub' }, CSRF);
  check('A26 删除目录返回 200 + deleted=true',
    delDirRes.status === 200 && delDirRes.body?.deleted === true,
    `status=${delDirRes.status} body=${JSON.stringify(delDirRes.body)}`);
  check('A26 删除后目录不存在', !existsSync(join(projectRoot, 'sub')));

  // 关键目录保护
  for (const protectedName of ['.git', '.idea', '.hg', '.svn']) {
    const res = await api('DELETE', `projects/${projectId}/file`, { path: protectedName }, CSRF);
    check(`A26 拒绝删除关键目录 ${protectedName} 返回 400`, res.status === 400,
      `status=${res.status} body=${JSON.stringify(res.body)}`);
  }
  check('A26 .git 目录未被删除', existsSync(join(projectRoot, '.git', 'config')));

  // 嵌套路径同样必须被保护（仅比对 file_name 会漏掉这些）
  for (const nestedPath of ['.git/objects', '.git/refs']) {
    const res = await api('DELETE', `projects/${projectId}/file`, { path: nestedPath }, CSRF);
    check(`A26 拒绝删除嵌套关键路径 ${nestedPath} 返回 400`, res.status === 400,
      `status=${res.status} body=${JSON.stringify(res.body)}`);
  }
  check('A26 嵌套保护后 .git/objects 仍在', existsSync(join(projectRoot, '.git', 'objects')));

  // Windows 大小写不敏感 + 尾点/尾空格归一化变体（同源绕过路径）：
  // `.GIT` / `.Git/refs` / `.git.` / `.git ` 在 Windows 上都指向真实 `.git`。
  for (const variant of ['.GIT', '.Git/refs', '.git.', '.git ', '.IDEA']) {
    const res = await api('DELETE', `projects/${projectId}/file`, { path: variant }, CSRF);
    check(`A26 拒绝大小写/尾点变体 ${JSON.stringify(variant)} 返回 400`, res.status === 400,
      `status=${res.status} body=${JSON.stringify(res.body)}`);
  }
  check('A26 变体尝试后 .git/HEAD 仍存在', existsSync(join(projectRoot, '.git', 'HEAD')));
  check('A26 变体尝试后 .git/refs 仍存在', existsSync(join(projectRoot, '.git', 'refs')));

  // 重命名方向同样受保护（旧名与目标名双向）
  const renameProtected = await api('POST', `projects/${projectId}/file/rename`,
    { old_path: '.Git/refs', new_name: 'refs-moved' }, CSRF);
  check('A26 拒绝重命名大小写变体关键目录返回 400', renameProtected.status === 400,
    `status=${renameProtected.status}`);
  check('A26 重命名尝试后 .git/refs 仍存在', existsSync(join(projectRoot, '.git', 'refs')));
  const renameIntoProtected = await api('POST', `projects/${projectId}/file/rename`,
    { old_path: 'existing.txt', new_name: '.IDEA' }, CSRF);
  check('A26 拒绝重命名「进入」保护名单变体返回 400', renameIntoProtected.status === 400,
    `status=${renameIntoProtected.status}`);

  // NTFS 备用数据流（ADS）通道：`.git::$INDEX_ALLOCATION` 在 Win32 上会把
  // remove_dir_all / rename 作用到整个 `.git` 目录（一条请求即摧毁仓库）。
  for (const adsPath of ['.git::$INDEX_ALLOCATION', '.GIT::$INDEX_ALLOCATION', '.git:$DATA']) {
    const res = await api('DELETE', `projects/${projectId}/file`, { path: adsPath }, CSRF);
    check(`A26 拒绝 NTFS ADS 通道 ${JSON.stringify(adsPath)} 返回 400`, res.status === 400,
      `status=${res.status} body=${JSON.stringify(res.body)}`);
  }
  check('A26 ADS 尝试后 .git/HEAD 仍存在', existsSync(join(projectRoot, '.git', 'HEAD')));
  check('A26 ADS 尝试后 .git 目录仍存在', existsSync(join(projectRoot, '.git')));

  const adsRename = await api('POST', `projects/${projectId}/file/rename`,
    { old_path: '.git::$INDEX_ALLOCATION', new_name: 'stolen' }, CSRF);
  check('A26 拒绝 ADS 通道重命名返回 400', adsRename.status === 400,
    `status=${adsRename.status} body=${JSON.stringify(adsRename.body)}`);
  check('A26 ADS 重命名尝试后 .git 目录仍存在', existsSync(join(projectRoot, '.git')));
  // 创建方向同样必须受保护：否则可 create 空的 .git/hooks/pre-commit，
// 再经 PUT /vfs/:id/file 写入脚本，commit 即触发执行（任意代码执行）。
  for (const createPath of ['.git/hooks/pre-commit', '.GIT/hooks/commit-msg',
    '.git/index.lock', '.idea/x.xml', '.hg/x', '.svn/x']) {
    const res = await api('POST', `projects/${projectId}/file`, { path: createPath }, CSRF);
    check(`A25 拒绝在关键目录内创建 ${JSON.stringify(createPath)} 返回 400`,
      res.status === 400, `status=${res.status} body=${JSON.stringify(res.body)}`);
  }
  check('A25 保护后 .git/hooks/pre-commit 未被创建',
    !existsSync(join(projectRoot, '.git', 'hooks', 'pre-commit')));
  check('A25 保护后 .git/index.lock 未被创建',
    !existsSync(join(projectRoot, '.git', 'index.lock')));

  // 链接绕过（junction / symlink）：项目内 `link -> .git` 时词法路径看不见 `.git`，
  // 必须靠 canonicalize 后的二次检查拦截。
  if (process.platform === 'win32') {
    const linkPath = join(projectRoot, 'link');
    const mk = spawnSync('cmd', ['/c', 'mklink', '/J', linkPath, join(projectRoot, '.git')], {
      windowsHide: true, encoding: 'utf8',
    });
    if (mk.status === 0) {
      const viaLinkCreate = await api('POST', `projects/${projectId}/file`,
        { path: 'link/hooks/pre-commit' }, CSRF);
      check('A25 拒绝经 junction 在 .git 内创建 返回 400',
        viaLinkCreate.status === 400,
        `status=${viaLinkCreate.status} body=${JSON.stringify(viaLinkCreate.body)}`);
      check('A25 经 junction 创建后 .git/hooks/pre-commit 仍不存在',
        !existsSync(join(projectRoot, '.git', 'hooks', 'pre-commit')));

      const viaLinkDelete = await api('DELETE', `projects/${projectId}/file`,
        { path: 'link/hooks' }, CSRF);
      check('A26 拒绝经 junction 删除 .git/hooks 返回 400',
        viaLinkDelete.status === 400,
        `status=${viaLinkDelete.status} body=${JSON.stringify(viaLinkDelete.body)}`);
      check('A26 经 junction 删除后 .git/hooks 仍存在',
        existsSync(join(projectRoot, '.git', 'hooks')));

      const viaLinkRename = await api('POST', `projects/${projectId}/file/rename`,
        { old_path: 'link/hooks', new_name: 'hooks-moved' }, CSRF);
      check('A26 拒绝经 junction 重命名 .git/hooks 返回 400',
        viaLinkRename.status === 400,
        `status=${viaLinkRename.status} body=${JSON.stringify(viaLinkRename.body)}`);
      // junction 用 rmdir 移除（不能 remove_dir_all，否则会递归删掉 .git 内容）
      spawnSync('cmd', ['/c', 'rmdir', linkPath], { windowsHide: true });
    } else {
      console.log(`  （提示：mklink 不可用，跳过 junction 断言）`);
    }
  }

  writeFileSync(join(projectRoot, 'sandbox.txt'), 'x\n');
  const adsNewName = await api('POST', `projects/${projectId}/file/rename`,
    { old_path: 'sandbox.txt', new_name: 'x::$INDEX_ALLOCATION' }, CSRF);
  check('A26 拒绝含 : 的新名称返回 400', adsNewName.status === 400,
    `status=${adsNewName.status} body=${JSON.stringify(adsNewName.body)}`);
  check('A26 含 : 新名称被拒后 sandbox.txt 仍存在', existsSync(join(projectRoot, 'sandbox.txt')));

  const delRootRes = await api('DELETE', `projects/${projectId}/file`, { path: '.' }, CSRF);
  check('A26 拒绝删除项目根本身返回 400', delRootRes.status === 400,
    `status=${delRootRes.status} body=${JSON.stringify(delRootRes.body)}`);
  check('A26 项目根仍存在', existsSync(projectRoot));

  const delEscapeRes = await api('DELETE', `projects/${projectId}/file`, { path: '../outside' }, CSRF);
  check('A26 拒绝删除越界路径返回 400', delEscapeRes.status === 400,
    `status=${delEscapeRes.status}`);

  const delMissingRes = await api('DELETE', `projects/${projectId}/file`, { path: 'nope.txt' }, CSRF);
  check('A26 删除不存在的路径返回 404', delMissingRes.status === 404,
    `status=${delMissingRes.status}`);

  // 前端调用形态回归（P0）：frontend/src/api/index.js 的 deleteFile 必须用 JSON body。
  // 用查询参数传 path 时后端读不到 → 400，说明契约是 body 而非 query。
  writeFileSync(join(projectRoot, 'query-form.txt'), 'x\n');
  const queryForm = await fetch(
    `${BASE}/api/projects/${projectId}/file?path=query-form.txt`,
    { method: 'DELETE', headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': CSRF } },
  );
  check('A26 DELETE 用查询参数（非 body）被拒绝（契约是 JSON body）',
    queryForm.status === 400, `status=${queryForm.status}`);
  check('A26 查询参数形式的删除未生效', existsSync(join(projectRoot, 'query-form.txt')));
  const bodyForm = await api('DELETE', `projects/${projectId}/file`, { path: 'query-form.txt' }, CSRF);
  check('A26 DELETE 用 JSON body 成功（前端 deleteFile 形态）',
    bodyForm.status === 200 && !existsSync(join(projectRoot, 'query-form.txt')),
    `status=${bodyForm.status}`);
}

// =====================================================================
console.log('\n[A27] POST /projects/:id/file/rename 重命名');
// =====================================================================
{
  const renameRes = await api('POST', `projects/${projectId}/file/rename`,
    { old_path: 'old.txt', new_name: 'new.txt' }, CSRF);
  check('A27 重命名返回 200 + renamed=true',
    renameRes.status === 200 && renameRes.body?.renamed === true,
    `status=${renameRes.status} body=${JSON.stringify(renameRes.body)}`);
  check('A27 新名称存在', existsSync(join(projectRoot, 'new.txt')));
  check('A27 旧名称不存在', !existsSync(join(projectRoot, 'old.txt')));

  // 非法新名称
  for (const [label, newName] of [
    ['正斜杠', 'a/b'],
    ['反斜杠', 'a\\b'],
    ['父目录', '..'],
  ]) {
    const res = await api('POST', `projects/${projectId}/file/rename`,
      { old_path: 'new.txt', new_name: newName }, CSRF);
    check(`A27 重命名拒绝新名称含${label}返回 400`, res.status === 400,
      `new_name="${newName}" status=${res.status} body=${JSON.stringify(res.body)}`);
  }
  // 目标已存在
  writeFileSync(join(projectRoot, 'existing.txt'), 'existing\n');
  const dupTargetRes = await api('POST', `projects/${projectId}/file/rename`,
    { old_path: 'new.txt', new_name: 'existing.txt' }, CSRF);
  check('A27 重命名到已存在名称返回 400', dupTargetRes.status === 400,
    `status=${dupTargetRes.status} body=${JSON.stringify(dupTargetRes.body)}`);
  check('A27 原文件在失败重命名后仍存在', existsSync(join(projectRoot, 'new.txt')));
}

// =====================================================================
console.log('\n[A28] 三个端点需 CSRF 且项目不存在返回 404');
// =====================================================================
{
  const noCsrfCreate = await apiNoCsrf('POST', `projects/${projectId}/file`, { path: 'x.txt' });
  check('A28 POST file 缺 CSRF 返回 403', noCsrfCreate.status === 403,
    `status=${noCsrfCreate.status}`);

  const noCsrfDelete = await apiNoCsrf('DELETE', `projects/${projectId}/file`, { path: 'existing.txt' });
  check('A28 DELETE file 缺 CSRF 返回 403', noCsrfDelete.status === 403,
    `status=${noCsrfDelete.status}`);
  check('A28 缺 CSRF 的删除未生效', existsSync(join(projectRoot, 'existing.txt')));

  const noCsrfRename = await apiNoCsrf('POST', `projects/${projectId}/file/rename`,
    { old_path: 'new.txt', new_name: 'z.txt' });
  check('A28 rename 缺 CSRF 返回 403', noCsrfRename.status === 403,
    `status=${noCsrfRename.status}`);

  const fakeId = 'ffffffffffffffffffffffffffffffff';
  const missingCreate = await api('POST', `projects/${fakeId}/file`, { path: 'x.txt' }, CSRF);
  check('A28 POST file 项目不存在返回 404', missingCreate.status === 404,
    `status=${missingCreate.status}`);
  const missingDelete = await api('DELETE', `projects/${fakeId}/file`, { path: 'x.txt' }, CSRF);
  check('A28 DELETE file 项目不存在返回 404', missingDelete.status === 404,
    `status=${missingDelete.status}`);
  const missingRename = await api('POST', `projects/${fakeId}/file/rename`,
    { old_path: 'x.txt', new_name: 'y.txt' }, CSRF);
  check('A28 rename 项目不存在返回 404', missingRename.status === 404,
    `status=${missingRename.status}`);
}

// ---- 清理 ------------------------------------------------------------
{
  const closeRes = await api('DELETE', `projects/${projectId}`, null, CSRF);
  check('清理：关闭测试项目返回 200', closeRes.status === 200, `status=${closeRes.status}`);
}
// best-effort 清理：VFS watcher 可能仍持有临时目录句柄（Windows 报 EPERM），
// 清理失败不影响断言结论。
try {
  rmSync(tmpRoot, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
} catch (_) {
  console.log(`  （提示：临时目录清理失败，可手工删除 ${tmpRoot}）`);
}

// =====================================================================
console.log(`\n===== Summary: ${passed.length} passed, ${failed.length} failed =====`);
if (failed.length > 0) {
  console.log('Failed:');
  for (const f of failed) console.log(`  - ${f}`);
  process.exit(1);
}
process.exit(0);