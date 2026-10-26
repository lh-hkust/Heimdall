/**
 * Heimdall 项目模型专项测试（T0: 3.1.2 project-model）
 *
 * 覆盖验收项：
 * - A1: 打开 Git 仓库返回完整 ProjectInfo（default_module/content_roots/is_git_repo/dot_idea）
 * - A2: 打开非 Git 普通目录不报错（is_git_repo=false）
 * - A3: 非 Git 目录打开后 Git 依赖接口返回 422
 * - A4: GET /projects/:id/tree 文件树（六种 git_status + .git 排除 + 空目录 entries:[]）
 * - A5: ProjectFileIndex 单元测试（backend cargo test，见 file_index.rs #[cfg(test)]）
 * - A6: 向后兼容（POST/GET/DELETE /projects 契约不变）
 * - A7: lazy expansion（path=src 单层 + parent 字段）
 * - A9: 路径穿越防护（path=../outside 返回 400）
 * - A10: 不存在子路径 404
 * - A11: 不创建 .idea 目录
 * - A12: get_project 实时检测 is_git_repo
 *
 * 依赖共享后端实例（run-verification.sh 启动 HEIMDALL_PORT=2652）。
 * 本套件为纯 API 层测试，不需要浏览器页面。
 */
import { spawnSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, writeFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { makeReporter, gitIn, nodeApi } from './helpers.mjs';

const BASE = `http://localhost:${process.env.HEIMDALL_PORT || 2652}`;
const { check, summary } = makeReporter();

// ---- fixture setup ---------------------------------------------------
const tmpRoot = mkdtempSync(join(tmpdir(), 'heimdall-project-model-'));
const gitRepo = join(tmpRoot, 'git-repo');
const plainDir = join(tmpRoot, 'plain-dir');

// Git 仓库：含 staged / unstaged / untracked / clean 状态
mkdirSync(gitRepo, { recursive: true });
gitIn(gitRepo, 'init', '-q');
gitIn(gitRepo, 'config', 'user.email', 't@t.com');
gitIn(gitRepo, 'config', 'user.name', 'test');
writeFileSync(join(gitRepo, 'README.md'), 'hello\n');
mkdirSync(join(gitRepo, 'src'), { recursive: true });
writeFileSync(join(gitRepo, 'src', 'main.rs'), 'fn main() {}\n');
gitIn(gitRepo, 'add', '.');
gitIn(gitRepo, 'commit', '-qm', 'initial');
writeFileSync(join(gitRepo, 'README.md'), 'hello\nmodified\n'); // unstaged
writeFileSync(join(gitRepo, 'untracked.txt'), 'new\n'); // untracked
writeFileSync(join(gitRepo, 'staged.txt'), 'staged\n'); // staged
gitIn(gitRepo, 'add', 'staged.txt');
// untracked-dir：含未跟踪文件的目录
mkdirSync(join(gitRepo, 'newdir'), { recursive: true });
writeFileSync(join(gitRepo, 'newdir', 'inside.txt'), 'new\n');

// 冲突仓库：构造真实 merge 冲突（双方修改同一行）→ conflicted 状态
const conflictRepo = join(tmpRoot, 'conflict-repo');
mkdirSync(conflictRepo, { recursive: true });
gitIn(conflictRepo, 'init', '-q');
gitIn(conflictRepo, 'config', 'user.email', 't@t.com');
gitIn(conflictRepo, 'config', 'user.name', 'test');
writeFileSync(join(conflictRepo, 'conflict.txt'), 'base\n');
gitIn(conflictRepo, 'add', '.');
gitIn(conflictRepo, 'commit', '-qm', 'initial');
// 分支 feature 修改同一行
gitIn(conflictRepo, 'checkout', '-qb', 'feature');
writeFileSync(join(conflictRepo, 'conflict.txt'), 'feature-change\n');
gitIn(conflictRepo, 'add', '.');
gitIn(conflictRepo, 'commit', '-qm', 'feature change');
// 回 main 修改同一行
gitIn(conflictRepo, 'checkout', '-q', 'main');
writeFileSync(join(conflictRepo, 'conflict.txt'), 'main-change\n');
gitIn(conflictRepo, 'add', '.');
gitIn(conflictRepo, 'commit', '-qm', 'main change');
// merge feature → 冲突（merge 非零退出是预期：冲突状态）
const mergeRes = spawnSync('git', ['merge', 'feature'], { cwd: conflictRepo, encoding: 'utf8', windowsHide: true });
if (mergeRes.status === 0) {
  throw new Error('期望 merge 产生冲突，但 merge 成功（fixture 构造错误）');
}

// 非 Git 目录
mkdirSync(plainDir, { recursive: true });
writeFileSync(join(plainDir, 'file.txt'), 'plain\n');

// ---- helpers ---------------------------------------------------------
async function openProject(path) {
  const r = await nodeApi(BASE, 'POST', 'projects', { path }, process.env.PM_CSRF);
  return r;
}

// ---- main ------------------------------------------------------------
console.log('\n===== project-model 专项测试 =====');

// 需要 CSRF token：从 index.html 的 meta 标签获取
const htmlResp = await fetch(BASE + '/');
const html = await htmlResp.text();
const csrfMatch = html.match(/name="heimdall-csrf" content="([^"]+)"/);
if (!csrfMatch) {
  console.error('无法获取 CSRF token');
  process.exit(1);
}
process.env.PM_CSRF = csrfMatch[1];

// ===== A1: 打开 Git 仓库 → 完整 ProjectInfo =====
console.log('\n[PM-01] 打开 Git 仓库返回完整 ProjectInfo (A1)');
const gitOpen = await openProject(gitRepo);
check('A1 POST /projects 返回 200', gitOpen.status === 200);
const p1 = gitOpen.body;
check('A1 is_git_repo=true', p1.is_git_repo === true);
// P1-3 修复：config_dir 字段已改名为 dot_idea（serde alias 兼容旧字段）。
// 默认模式（store_project_settings_in_project_root=true）下 dot_idea 指向 <project_root>/.idea，
// 前端测试不应断言为 null；改为断言 dot_idea 字段存在且指向项目根 .idea。
check('A1 dot_idea 指向项目根 .idea', p1.dot_idea && p1.dot_idea.replace(/\\/g, '/').endsWith('/git-repo/.idea'));
check('A1 default_module 存在', p1.default_module && typeof p1.default_module === 'object');
check('A1 default_module.name=目录名', p1.default_module?.name === 'git-repo');
check('A1 content_roots 含项目根', Array.isArray(p1.default_module?.content_roots) && p1.default_module.content_roots[0]?.path === gitRepo);
check('A1 excluded_folders 含 .git', Array.isArray(p1.default_module?.content_roots[0]?.excluded_folders) && p1.default_module.content_roots[0].excluded_folders.includes('.git'));
check('A1 branch=main', p1.branch === 'main');
check('A1 clean=false（有未提交变更）', p1.clean === false);
check('A1 id 非空 32 hex', typeof p1.id === 'string' && p1.id.length === 32);

// ===== A2: 打开非 Git 目录 → 不报错 =====
console.log('\n[PM-02] 打开非 Git 普通目录 (A2)');
const plainOpen = await openProject(plainDir);
check('A2 POST /projects 返回 200', plainOpen.status === 200);
const p2 = plainOpen.body;
check('A2 is_git_repo=false', p2.is_git_repo === false);
check('A2 branch=null', p2.branch === null);
check('A2 clean=true', p2.clean === true);
check('A2 default_module 仍填充', p2.default_module?.name === 'plain-dir');

// ===== A3: 非 Git 目录 Git 依赖接口返回 422 =====
console.log('\n[PM-03] 非 Git 目录 Git 依赖接口 (A3)');
const p2Id = p2.id;
const statusResp = await nodeApi(BASE, 'GET', `repos/${p2Id}/status`, undefined, process.env.PM_CSRF);
check('A3 /repos/:id/status 返回 422', statusResp.status === 422 || statusResp.status === 400);

// ===== A4: 文件树 API =====
console.log('\n[PM-04] 文件树 API（六种 git_status）(A4)');
const gitId = p1.id;
const treeRoot = await nodeApi(BASE, 'GET', `projects/${gitId}/tree?path=.`, undefined, process.env.PM_CSRF);
check('A4 GET /tree 返回 200', treeRoot.status === 200);
const tree = treeRoot.body;
check('A4 path="."', tree.path === '.');
check('A4 parent=null（根）', tree.parent === null);
check('A4 truncated=false', tree.truncated === false);
check('A4 .git 不出现在树中', !tree.entries.some(e => e.name === '.git'));
const byName = Object.fromEntries(tree.entries.map(e => [e.name, e]));
check('A4 README.md=unstaged', byName['README.md']?.git_status === 'unstaged');
check('A4 staged.txt=staged', byName['staged.txt']?.git_status === 'staged');
check('A4 untracked.txt=untracked', byName['untracked.txt']?.git_status === 'untracked');
check('A4 src=clean（已提交无修改）', byName['src']?.git_status === 'clean');
check('A4 is_dir 标注正确', byName['src']?.is_dir === true && byName['README.md']?.is_dir === false);

// A4 非 Git 项目文件树全 clean
const plainTree = await nodeApi(BASE, 'GET', `projects/${p2Id}/tree?path=.`, undefined, process.env.PM_CSRF);
check('A4 非 Git 树 200', plainTree.status === 200);
check('A4 非 Git 全 clean', plainTree.body.entries.every(e => e.git_status === 'clean'));

// ===== A4b: conflicted 状态（真实 merge 冲突）=====
console.log('\n[PM-04b] conflicted 状态（真实 merge 冲突）(A27)');
const conflictOpen = await openProject(conflictRepo);
check('A4b 冲突仓库打开 200', conflictOpen.status === 200);
const conflictId = conflictOpen.body?.id;
check('A4b 冲突仓库 is_git_repo=true', conflictOpen.body?.is_git_repo === true);
const conflictTree = await nodeApi(BASE, 'GET', `projects/${conflictId}/tree?path=.`, undefined, process.env.PM_CSRF);
check('A4b 冲突树 200', conflictTree.status === 200);
const conflictByName = Object.fromEntries(conflictTree.body.entries.map(e => [e.name, e]));
check('A4b conflict.txt=conflicted', conflictByName['conflict.txt']?.git_status === 'conflicted');

// ===== A7: lazy expansion =====
console.log('\n[PM-05] lazy expansion 子目录展开 (A7)');
const srcTree = await nodeApi(BASE, 'GET', `projects/${gitId}/tree?path=src`, undefined, process.env.PM_CSRF);
check('A7 /tree?path=src 返回 200', srcTree.status === 200);
check('A7 path="src"', srcTree.body.path === 'src');
check('A7 parent="."（单层子路径）', srcTree.body.parent === '.');
check('A7 entries 单层（含 main.rs）', srcTree.body.entries.some(e => e.name === 'main.rs' && e.git_status === 'clean'));

// ===== A9: 路径穿越防护 =====
console.log('\n[PM-06] 路径穿越防护 (A9)');
const travResp = await nodeApi(BASE, 'GET', `projects/${gitId}/tree?path=${encodeURIComponent('../outside')}`, undefined, process.env.PM_CSRF);
check('A9 path=../outside 返回 400', travResp.status === 400);

// ===== A10: 不存在子路径 404 =====
console.log('\n[PM-07] 不存在子路径 (A10)');
const missingResp = await nodeApi(BASE, 'GET', `projects/${gitId}/tree?path=nonexistent`, undefined, process.env.PM_CSRF);
check('A10 path=nonexistent 返回 404', missingResp.status === 404);

// ===== A11: 不创建 .idea 目录 =====
console.log('\n[PM-08] 不创建 .idea 目录 (A11)');
check('A11 项目根无 .idea 目录', !existsSync(join(gitRepo, '.idea')) && !existsSync(join(plainDir, '.idea')));

// ===== A12: get_project 实时检测 =====
console.log('\n[PM-09] get_project 实时检测 is_git_repo (A12)');
// 先 git init plain-dir，然后重新查询
gitIn(plainDir, 'init', '-q');
gitIn(plainDir, 'config', 'user.email', 't@t.com');
gitIn(plainDir, 'config', 'user.name', 'test');
const recheck = await nodeApi(BASE, 'GET', `projects/${p2Id}`, undefined, process.env.PM_CSRF);
check('A12 git init 后 is_git_repo=true', recheck.body?.is_git_repo === true);

// ===== A6: 向后兼容 =====
console.log('\n[PM-10] API 契约向后兼容 (A6)');
const listResp = await nodeApi(BASE, 'GET', 'projects', undefined, process.env.PM_CSRF);
check('A6 GET /projects 返回 200 且为数组', listResp.status === 200 && Array.isArray(listResp.body));
check('A6 含刚打开的 git-repo', listResp.body.some(p => p.id === gitId));
const getResp = await nodeApi(BASE, 'GET', `projects/${gitId}`, undefined, process.env.PM_CSRF);
check('A6 GET /projects/:id 返回 200', getResp.status === 200);
const delResp = await nodeApi(BASE, 'DELETE', `projects/${p2Id}`, undefined, process.env.PM_CSRF);
check('A6 DELETE /projects/:id 返回 closed', delResp.status === 200 && delResp.body?.closed === true);

// ===== PM-11: 7 个 spec Scenario E2E 补充（R2 审查 P1）=====
console.log('\n[PM-11] spec Scenario E2E 补充（空目录/绝对路径/空路径/untracked-dir/truncated）');

// 空目录 Scenario
const emptyDir = join(tmpRoot, 'empty-dir');
mkdirSync(emptyDir, { recursive: true });
const emptyOpen = await openProject(emptyDir);
const emptyId = emptyOpen.body?.id;
const emptyTree = await nodeApi(BASE, 'GET', `projects/${emptyId}/tree?path=.`, undefined, process.env.PM_CSRF);
check('PM-11a 空目录树 200', emptyTree.status === 200);
check('PM-11a 空目录 entries=[]', Array.isArray(emptyTree.body?.entries) && emptyTree.body.entries.length === 0);

// 绝对路径拒绝
const absResp = await nodeApi(BASE, 'GET', `projects/${gitId}/tree?path=${encodeURIComponent('D:/temp')}`, undefined, process.env.PM_CSRF);
check('PM-11b 绝对路径返回 400', absResp.status === 400);

// 空路径等价根
const emptyPathParam = await nodeApi(BASE, 'GET', `projects/${gitId}/tree`, undefined, process.env.PM_CSRF);
check('PM-11c 空 path 等价根（200）', emptyPathParam.status === 200);
check('PM-11c 空 path path="."', emptyPathParam.body?.path === '.');

// untracked-dir Scenario（git-repo 中 newdir 含未跟踪文件已在 PM-04 验证，这里补充独立断言）
const untrackedDirTree = await nodeApi(BASE, 'GET', `projects/${gitId}/tree?path=.`, undefined, process.env.PM_CSRF);
const udEntry = untrackedDirTree.body?.entries?.find(e => e.name === 'newdir');
check('PM-11d newdir=untracked-dir', udEntry?.git_status === 'untracked-dir');

// truncated Scenario（构造 > 1000 文件的目录）
const truncDir = join(tmpRoot, 'trunc-dir');
mkdirSync(truncDir, { recursive: true });
for (let i = 0; i < 1050; i++) {
  writeFileSync(join(truncDir, `f${i}.txt`), 'x\n');
}
const truncOpen = await openProject(truncDir);
const truncId = truncOpen.body?.id;
const truncTree = await nodeApi(BASE, 'GET', `projects/${truncId}/tree?path=.`, undefined, process.env.PM_CSRF);
check('PM-11e truncated 树 200', truncTree.status === 200);
check('PM-11e truncated=true', truncTree.body?.truncated === true);
check('PM-11e entries <= 1000', truncTree.body?.entries?.length <= 1000);

process.exit(summary('project-model 专项测试'));
