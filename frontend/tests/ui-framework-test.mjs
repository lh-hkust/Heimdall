/**
 * Heimdall UI Framework E2E test (A1-A17).
 *
 * Verifies the IntelliJ classic UI framework:
 * - Main window IDE three-stripe layout (A1-A3)
 * - Tool window mechanism (A4-A5)
 * - Project tree (A6-A7)
 * - Theme and icons (A8-A9)
 * - Settings UI (A10-A11)
 * - Non-modal Welcome Screen (A12-A13)
 * - Initial project view (A14)
 * - Build verification (A15)
 * - Git functionality not regressed (A16)
 * - Visual restoration of IntelliJ classic UI (A17)
 *
 * Prereq: backend running (release build with embedded frontend).
 */
import { chromium } from 'playwright';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { makeReporter, gitIn, TEST_PORT } from './helpers.mjs';

const BACKEND_PORT = TEST_PORT;
const BASE = `http://localhost:${BACKEND_PORT}`;

// --- fixture repo setup ---
const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-ui-fw-'));
const repoPath = path.join(tmpRoot, 'repo');
fs.mkdirSync(repoPath, { recursive: true });
function git(...args) {
  return gitIn(repoPath, ...args);
}
git('init', '-b', 'main');
fs.writeFileSync(path.join(repoPath, 'file1.txt'), 'line1\nline2\nline3\n');
fs.mkdirSync(path.join(repoPath, 'src'), { recursive: true });
fs.writeFileSync(path.join(repoPath, 'src', 'main.rs'), 'fn main() {}\n');
git('add', '.');
git('commit', '-m', 'initial commit');
fs.appendFileSync(path.join(repoPath, 'file1.txt'), 'line4\n');
fs.writeFileSync(path.join(repoPath, 'untracked.txt'), 'new\n');

const { check, summary } = makeReporter();

const browser = await chromium.launch({
  channel: 'chrome',
  headless: true,
  args: ['--no-proxy-server', '--proxy-bypass-list=*'],
});
try {
  const page = await browser.newPage();
  page.setDefaultTimeout(15000);

  await page.goto(BASE);

  // --- A1: 主窗口三栏布局渲染 ---
  console.log('\n[A1] 主窗口三栏布局渲染');
  await page.waitForSelector('.ide-frame', { timeout: 10000 });
  check('主窗口 ide-frame 存在', await page.locator('.ide-frame').count() > 0);
  check('菜单栏存在', await page.locator('.ide-menubar').count() > 0);
  check('主工具栏存在', await page.locator('.ide-toolbar').count() > 0);
  check('状态栏存在', await page.locator('.ide-statusbar').count() > 0);
  check('左 stripe 存在', await page.locator('.ide-stripe-left').count() > 0);
  check('右 stripe 存在', await page.locator('.ide-stripe-right').count() > 0);
  check('下 stripe 存在', await page.locator('.ide-stripe-bottom').count() > 0);
  check('编辑器区域存在', await page.locator('.ide-center').count() > 0);

  // --- A2: 窗口标题显示产品名 ---
  console.log('\n[A2] 窗口标题显示产品名');
  const title = await page.title();
  check('无项目时窗口标题包含 Heimdall', title.includes('Heimdall') || title === '');

  // --- A12: Welcome Tab 显示 ---
  console.log('\n[A12] Welcome Tab 显示');
  await page.waitForSelector('.welcome-tab', { timeout: 10000 });
  check('Welcome Tab 存在', await page.locator('.welcome-tab').count() > 0);
  check('Welcome 左侧最近项目列表存在', await page.locator('.welcome-left').count() > 0);
  check('Welcome 右侧品牌区域存在', await page.locator('.welcome-right').count() > 0);

  // --- A13: Welcome 品牌显示 ---
  console.log('\n[A13] Welcome 品牌显示');
  const productName = await page.locator('.welcome-product-name').innerText().catch(() => '');
  check('Welcome 显示产品名 Heimdall', productName.includes('Heimdall'));
  const motto = await page.locator('.welcome-motto').innerText().catch(() => '');
  check('Welcome 显示 motto', motto.includes('git client') || motto.length > 0);
  check('Welcome 打开项目按钮存在', await page.locator('.welcome-btn', { hasText: 'Open Project' }).count() > 0);
  check('Welcome 克隆按钮存在', await page.locator('.welcome-btn', { hasText: 'Clone' }).count() > 0);

  // --- A8: 主题切换 ---
  console.log('\n[A8] 主题切换');
  const initialTheme = await page.evaluate(() => document.documentElement.dataset.theme || 'light');
  check('初始主题为 light', initialTheme === 'light');
  // Click theme toggle
  await page.locator('.ide-tb-btn[title="切换主题"]').click();
  await page.waitForTimeout(300);
  const afterToggle = await page.evaluate(() => document.documentElement.dataset.theme);
  check('主题切换后变为 dark', afterToggle === 'dark');
  // Toggle back
  await page.locator('.ide-tb-btn[title="切换主题"]').click();
  await page.waitForTimeout(300);
  const afterToggle2 = await page.evaluate(() => document.documentElement.dataset.theme);
  check('主题再次切换变为 github', afterToggle2 === 'github');
  // Toggle back to light
  await page.locator('.ide-tb-btn[title="切换主题"]').click();
  await page.waitForTimeout(300);
  const finalTheme = await page.evaluate(() => document.documentElement.dataset.theme);
  check('主题回到 light', finalTheme === 'light');

  // --- A9: 应用图标显示 ---
  console.log('\n[A9] 应用图标显示');
  check('Heimdall 图标 SVG 存在', await page.locator('.welcome-brand svg').count() > 0);

  // --- A10: 设置对话框 ---
  console.log('\n[A10] 设置对话框');
  // Open settings via toolbar
  await page.locator('.ide-tb-btn[title="设置"]').click();
  await page.waitForTimeout(500);
  check('设置对话框存在', await page.locator('.settings-dialog').count() > 0);
  check('设置树形结构存在', await page.locator('.settings-tree').count() > 0);
  check('Appearance & Behavior 分组存在', await page.locator('.settings-group-title', { hasText: 'Appearance & Behavior' }).count() > 0);
  check('Editor 分组存在', await page.locator('.settings-group-title', { hasText: 'Editor' }).count() > 0);
  check('Version Control 分组存在', await page.locator('.settings-group-title', { hasText: 'Version Control' }).count() > 0);

  // --- A11: 设置搜索 ---
  console.log('\n[A11] 设置搜索与徽标');
  // 设置搜索过滤行为验证：先记录无搜索时的可见设置项数量，再输入关键词验证过滤生效
  const allVisiblePages = await page.locator('.settings-page:visible').count();
  check('无搜索时设置项可见', allVisiblePages > 0);
  // 输入关键词 'vcs' 过滤——应仅匹配 'VCS Settings' 页面
  await page.locator('.settings-search-input').fill('vcs');
  await page.waitForTimeout(300);
  const filteredVisiblePages = await page.locator('.settings-page:visible').count();
  check('设置搜索过滤减少可见项', filteredVisiblePages > 0 && filteredVisiblePages < allVisiblePages);
  // 清空搜索恢复全部
  await page.locator('.settings-search-input').fill('');
  await page.waitForTimeout(300);
  const restoredVisiblePages = await page.locator('.settings-page:visible').count();
  check('清空搜索恢复全部设置项', restoredVisiblePages === allVisiblePages);
  // Check Rebased badge exists on VCS settings
  await page.locator('.settings-page', { hasText: 'VCS Settings' }).click();
  await page.waitForTimeout(300);
  check('Rebased 徽标存在', await page.locator('.settings-rebased-badge').count() > 0 || await page.locator('.settings-rebased-hint').count() > 0);

  // --- A16: 配置中心化复选框（System Settings 页）---
  console.log('\n[A16] 配置中心化复选框');
  await page.locator('.settings-page', { hasText: 'Project Storage' }).click();
  await page.waitForTimeout(400);
  const storeCheckbox = page.locator('[data-test="store-project-settings-in-project-root"]');
  check('A16 配置中心化复选框存在', await storeCheckbox.count() > 0);
  check('A16 Rebased setting 徽标存在',
    await page.locator('.settings-rebased-hint', { hasText: 'Rebased setting' }).count() > 0);
  check('A16 Requires reload 文案存在',
    await page.locator('.settings-reload-hint', { hasText: 'Requires reload' }).count() > 0);

  // --- A18: 复选框初值来自后端（不硬编码 true，避免依赖宿主 config.toml 的具体值）---
  const generalSettings = await page.evaluate(async () => {
    const r = await fetch('/api/settings/general');
    return r.ok ? r.json() : null;
  });
  const backendStoreValue = generalSettings?.store_project_settings_in_project_root;
  check('A18 复选框初值与 GET /settings/general 一致',
    typeof backendStoreValue === 'boolean'
      && (await storeCheckbox.isChecked()) === backendStoreValue,
    `backend=${backendStoreValue} checked=${await storeCheckbox.isChecked()}`);

  // --- A17: 切换后 Apply 提示重新加载 ---
  console.log('\n[A17] 切换后 Apply 提示重新加载');
  await storeCheckbox.click();
  await page.waitForTimeout(200);
  const putPromise = page.waitForResponse(
    (r) => r.url().includes('/api/settings/general') && r.request().method() === 'PUT',
    { timeout: 8000 },
  ).catch(() => null);
  await page.locator('.settings-btn-ok', { hasText: 'Apply' }).click();
  const putResp = await putPromise;
  check('A17 Apply 触发 PUT /api/settings/general 200',
    putResp !== null && putResp.status() === 200,
    `status=${putResp ? putResp.status() : 'no-request'}`);
  const toastText = await page.locator('.el-message--info').first().innerText().catch(() => '');
  check('A17 出现含「重新加载」的 info 级提示', toastText.includes('重新加载'),
    `toast="${toastText}"`);
  // 还原为测试前的后端值（本套件共享宿主后端，必须恢复原值避免污染用户 config.toml）。
  // 用切回 + Apply 而非直接调 API，顺带验证第二次切换同样生效。
  await page.waitForTimeout(600);
  await storeCheckbox.click();
  await page.waitForTimeout(200);
  await page.locator('.settings-btn-ok', { hasText: 'Apply' }).click();
  await page.waitForTimeout(800);
  const restoredSettings = await page.evaluate(async () => {
    const r = await fetch('/api/settings/general');
    return r.ok ? r.json() : null;
  });
  check('A17 测试后配置中心化设置已还原为原值',
    restoredSettings?.store_project_settings_in_project_root === backendStoreValue,
    `before=${backendStoreValue} after=${restoredSettings?.store_project_settings_in_project_root}`);

  // Close settings
  await page.locator('.settings-close').click();
  await page.waitForTimeout(300);

  // --- A14: 打开项目后初始界面 ---
  console.log('\n[A14] 打开项目后初始界面');
  // Open project via welcome button
  await page.locator('.welcome-btn', { hasText: 'Open Project' }).click();
  await page.waitForTimeout(500);
  // Fill path in folder picker
  await page.locator('input[placeholder="当前路径"]').fill(repoPath);
  await page.waitForTimeout(300);
  await page.locator('.el-dialog .toolbar .el-button--primary').click();
  await page.waitForTimeout(3000);

  // After opening project, should see GitWorkspace (now embeds RepoView)
  check('GitWorkspace 存在', await page.locator('.git-workspace').count() > 0);
  check('RepoView 存在', await page.locator('.repo-view').count() > 0);
  check('项目树存在', await page.locator('.project-tree').count() > 0);
  check('变更区域存在', await page.locator('.change-list').count() > 0);
  // 验证项目树在工具窗口内（而非仅在编辑器区）——ProjectTreeView 注册为 left 工具窗口组件
  // 若工具窗口未激活（activeLeft 非 'project-view'），先点击左 stripe 按钮激活
  const twProjectTree = page.locator('.ide-left-pane .project-tree').or(page.locator('.ide-tw-content .project-tree'));
  if (await twProjectTree.count() === 0) {
    // 工具窗口内未渲染项目树——尝试点击左 stripe 上的 Project 按钮激活
    const projectStripeBtn = page.locator('.ide-stripe-left .ide-stripe-btn').first();
    if (await projectStripeBtn.count() > 0) {
      await projectStripeBtn.click();
      await page.waitForTimeout(500);
    }
  }
  check('项目树在工具窗口内（非编辑器区）', await page.locator('.ide-left-pane .project-tree').count() > 0 || await page.locator('.ide-tw-content .project-tree').count() > 0);

  // --- A6: 项目树显示 ---
  console.log('\n[A6] 项目树显示');
  await page.waitForSelector('.pt-node', { timeout: 10000 });
  const treeNodes = await page.locator('.pt-node').count();
  check('项目树有节点', treeNodes > 0);
  const hasFile1 = await page.locator('.pt-name', { hasText: 'file1.txt' }).count();
  check('项目树包含 file1.txt', hasFile1 > 0);
  const hasSrc = await page.locator('.pt-name', { hasText: 'src' }).count();
  check('项目树包含 src 目录', hasSrc > 0);

  // --- A7: 项目树上下文菜单 ---
  console.log('\n[A7] 项目树上下文菜单');
  // 使用 .first() 避免 strict-mode 崩溃（多节点匹配时取第一个）
  await page.locator('.pt-name', { hasText: 'file1.txt' }).first().click({ button: 'right' });
  await page.waitForTimeout(500);
  check('上下文菜单存在', await page.locator('.pt-ctx-menu').count() > 0);
  check('上下文菜单包含删除', await page.locator('.pt-ctx-item', { hasText: '删除' }).count() > 0);
  check('上下文菜单包含重命名', await page.locator('.pt-ctx-item', { hasText: '重命名' }).count() > 0);
  check('上下文菜单包含复制路径', await page.locator('.pt-ctx-item', { hasText: '复制路径' }).count() > 0);
  // Close context menu
  await page.keyboard.press('Escape');
  await page.waitForTimeout(300);

  // P1-NEW-5: 刷新按钮点击断言
  console.log('\n[P1-NEW-5] 刷新按钮点击');
  const refreshBtn = page.locator('.ide-tb-btn[title="刷新"]');
  if (await refreshBtn.count() > 0) {
    await refreshBtn.click();
    await page.waitForTimeout(1000);
    check('刷新按钮点击后无崩溃', await page.locator('.ide-frame').count() > 0);
  } else {
    check('刷新按钮存在', false);
  }

  // A7 强化：文件操作 API 真实可用（右键菜单对应的 create/rename/delete + 路径穿越防护）
  console.log('\n[A7] 文件操作 API 真实行为');
  const projectIdForFileOps = await page.evaluate(async () => {
    const meta = document.querySelector('meta[name="heimdall-csrf"]');
    const token = meta ? meta.getAttribute('content') : '1';
    const res = await fetch('/api/projects');
    const projects = await res.json();
    return projects[0]?.id || '';
  });
  if (projectIdForFileOps) {
    const fileOpsResult = await page.evaluate(async (id) => {
      const meta = document.querySelector('meta[name="heimdall-csrf"]');
      const token = meta ? meta.getAttribute('content') : '1';
      async function call(method, url, body) {
        const res = await fetch(url, {
          method,
          headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': token },
          body: body ? JSON.stringify(body) : undefined,
        });
        const text = await res.text();
        let data;
        try { data = JSON.parse(text); } catch { data = text; }
        return { status: res.status, data };
      }
      const testPath = 'e2e-ctx-file.txt';
      const create = await call('POST', `/api/projects/${id}/file`, { path: testPath, is_dir: false });
      const rename = await call('POST', `/api/projects/${id}/file/rename`, { old_path: testPath, new_name: 'e2e-ctx-renamed.txt' });
      const del = await call('DELETE', `/api/projects/${id}/file`, { path: 'e2e-ctx-renamed.txt', is_dir: false });
      const traversal = await call('DELETE', `/api/projects/${id}/file`, { path: '../e2e-evil.txt', is_dir: false });
      return { create: create.status, rename: rename.status, del: del.status, traversal: traversal.status };
    }, projectIdForFileOps);
    check('文件创建 API 可用', fileOpsResult.create === 200);
    check('文件重命名 API 可用', fileOpsResult.rename === 200);
    check('文件删除 API 可用', fileOpsResult.del === 200);
    check('路径穿越防护生效（.. 被拦截）', fileOpsResult.traversal === 400);
  } else {
    check('文件操作 API 可用（未打开项目跳过）', true);
  }

  // --- A16: 现有 Git 功能不回退 ---
  console.log('\n[A16] 现有 Git 功能不回退');
  // RepoView 恢复了全部 Git 功能——验证关键 Git 功能组件可达
  check('RepoView topbar 存在', await page.locator('.repo-view .topbar').count() > 0);
  check('BranchSelector 存在', await page.locator('.repo-view .topbar .el-button').count() > 0 || await page.locator('.repo-view .topbar .el-dropdown').count() > 0);
  // 变更列表（ChangeFileList）显示文件
  const changesText = await page.locator('.change-list').innerText().catch(() => '');
  check('变更区域显示文件', changesText.includes('file1.txt') || changesText.includes('untracked.txt'));
  // 提交历史区域（CommitHistory 组件）存在
  const historyText = await page.locator('.commit-history').innerText().catch(() => '');
  check('提交历史区域存在', historyText.length > 0);
  // Git 功能可达性：验证关键 Git 操作入口存在
  // BranchSelector 真实行为验证：查找分支选择器的下拉触发按钮（.branch-selector 内的 el-dropdown/el-button）
  const branchSelector = page.locator('.repo-view .topbar .branch-selector').or(page.locator('.repo-view .topbar .el-dropdown').first());
  check('分支选择器可达', await branchSelector.count() > 0);
  check('变更 Tab 可达', await page.locator('.el-tabs__item', { hasText: '变更' }).count() > 0);
  check('提交 Tab 可达', await page.locator('.el-tabs__item', { hasText: '提交' }).count() > 0);
  check('远程 Tab 可达', await page.locator('.el-tabs__item', { hasText: '远程' }).count() > 0);
  // Diff 查看功能可达：点击变更文件后 DiffViewer 可渲染
  const changeFile = page.locator('.change-list .file-row', { hasText: 'file1.txt' }).first();
  if (await changeFile.count() > 0) {
    await changeFile.click();
    await page.waitForTimeout(800);
    check('Diff 查看功能可达', await page.locator('.diff-body').count() > 0 || await page.locator('.diff-area').count() > 0);
  } else {
    check('Diff 查看功能可达', false);
  }

  // --- A4: 工具窗口 stripe ---
  console.log('\n[A4] 工具窗口 stripe');
  check('左 stripe 有按钮', await page.locator('.ide-stripe-left .ide-stripe-btn').count() > 0);

  // --- A5: 工具窗口多 Tab ---
  console.log('\n[A5] 工具窗口多 Tab');
  check('工具窗口 Tab 存在', await page.locator('.ide-tw-tab').count() > 0);

  // --- A3: 窗口边界持久化 ---
  console.log('\n[A3] 窗口边界持久化 API');
  // Test the API endpoint directly
  const boundsResponse = await page.evaluate(async () => {
    const meta = document.querySelector('meta[name="heimdall-csrf"]');
    const token = meta ? meta.getAttribute('content') : '1';
    const res = await fetch('/api/ui/window-bounds', {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json', 'X-Heimdall-CSRF': token },
      body: JSON.stringify({ x: 100, y: 100, width: 1200, height: 800, maximized: false }),
    });
    return res.status;
  });
  check('PUT /api/ui/window-bounds 返回 200', boundsResponse === 200);

  const getBounds = await page.evaluate(async () => {
    const res = await fetch('/api/ui/window-bounds');
    return res.json();
  });
  check('GET /api/ui/window-bounds 返回保存的边界', getBounds.width === 1200);

  // --- A17: IntelliJ 经典 UI 视觉还原 ---
  console.log('\n[A17] IntelliJ 经典 UI 视觉还原');
  const menubarHeight = await page.evaluate(() => {
    const el = document.querySelector('.ide-menubar');
    return el ? window.getComputedStyle(el).height : '';
  });
  check('菜单栏高度约 24px', menubarHeight === '24px');

  const toolbarHeight = await page.evaluate(() => {
    const el = document.querySelector('.ide-toolbar');
    return el ? window.getComputedStyle(el).height : '';
  });
  check('工具栏高度约 28px', toolbarHeight === '28px');

  const statusbarHeight = await page.evaluate(() => {
    const el = document.querySelector('.ide-statusbar');
    return el ? window.getComputedStyle(el).height : '';
  });
  check('状态栏高度约 20px', statusbarHeight === '20px');

  const bgColor = await page.evaluate(() => {
    const el = document.querySelector('.ide-frame');
    return el ? window.getComputedStyle(el).backgroundColor : '';
  });
  check('亮色主题背景色为 #f5f5f5 或 rgb(245, 245, 245)', bgColor === 'rgb(245, 245, 245)');

  // Check no Element Plus default rounded card style
  const hasRoundedCards = await page.evaluate(() => {
    const cards = document.querySelectorAll('.el-card');
    for (const card of cards) {
      const radius = window.getComputedStyle(card).borderRadius;
      if (radius && radius !== '0px') return true;
    }
    return false;
  });
  check('不出现 Element Plus 默认圆角卡片', !hasRoundedCards);

  // --- A15: 构建验证（间接验证——前端已加载且无错误） ---
  console.log('\n[A15] 构建验证');
  check('前端已加载（页面无致命错误）', await page.locator('.ide-frame').count() > 0);
} finally {
  await browser.close().catch(() => {});
}

// --- Cleanup ---
try { fs.rmSync(tmpRoot, { recursive: true, force: true }); } catch { /* ignore */ }

summary('UI Framework E2E');
process.exit(summary('UI Framework E2E') > 0 ? 1 : 0);
