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
import { makeReporter, gitIn, openRepo, TEST_PORT } from './helpers.mjs';

const BACKEND_PORT = TEST_PORT;
const BASE = `http://localhost:${BACKEND_PORT}`;

// --- fixture repo setup ---
const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'heimdall-e2e-'));
const repoPath = path.join(tmpRoot, 'repo');
fs.mkdirSync(repoPath, { recursive: true });
function git(...args) {
  return gitIn(repoPath, ...args);
}
git('init', '-b', 'main');
fs.writeFileSync(path.join(repoPath, 'file1.txt'), 'line1\nline2\nline3\n');
git('add', '.');
git('commit', '-m', 'initial commit');
// Create a modified file + untracked file
fs.appendFileSync(path.join(repoPath, 'file1.txt'), 'line4\n');
fs.writeFileSync(path.join(repoPath, 'untracked.txt'), 'new\n');

const { check, summary } = makeReporter();

const browser = await chromium.launch({
  channel: 'chrome',
  headless: true,
  args: ['--no-proxy-server', '--proxy-bypass-list=*'],
});
try {
  const context = await browser.newContext();
  let page = await context.newPage();
  page.setDefaultTimeout(15000);

  // Accept CSRF host check by navigating directly.
  await page.goto(BASE);

  // --- Scenario A0: 启动无「读取通用设置失败」误报（D-20261221-01）---
  // initFromBackend 曾为 void 返回（恒 undefined）→ App.vue !ok 恒真 → 每次启动
  // 误弹「已回退到本地副本」。受控实验：还原 void 形态后本断言红（警告复现）。
  console.log('\n[Scenario A0] 启动无设置读取失败误报');
  await page.waitForTimeout(1500);
  const startupWarns = await page.locator('.el-message')
    .filter({ hasText: '未能从后端读取通用设置' }).count();
  check('启动不弹「读取通用设置失败」误报', startupWarns === 0);

  // --- Scenario A1: 打开项目（有变更）---
  console.log('\n[Scenario A1] 打开项目（有变更）');
  await page.waitForSelector('.welcome-btn', { timeout: 10000 });
  await page.locator('.welcome-btn').first().click();
  await page.waitForSelector('.el-dialog');
  // Fill the path input (placeholder 当前路径).
  await page.locator('input[placeholder="当前路径"]').fill(repoPath);
  await page.waitForTimeout(300);
  await page.click('.el-dialog .toolbar .el-button--primary');
  // 视图由 store 驱动、未注册 vue-router（审计 D-3）：URL 不变化，
  // 以仓库视图真实渲染（tabs + 变更列表）作为"已导航"的判定依据。
  const repoViewShown = await page.waitForSelector('.el-tabs__item', { timeout: 15000 })
    .then(() => true).catch(() => false);
  check('导航到仓库视图', repoViewShown);

  // --- Scenario A6: 查看 Diff ---
  console.log('\n[Scenario A6] 查看 Diff');
  await page.waitForSelector('text=file1.txt', { timeout: 10000 });
  await page.locator('.change-list .file-row', { hasText: 'file1.txt' }).click();
  await page.waitForTimeout(800);
  const diffText = await page.locator('.diff-body').innerText().catch(() => '');
  check('Diff 显示新增行 line4', diffText.includes('line4'));
  check('Diff 显示绿色新增行', await page.locator('.line-content.right.plus').count() > 0);

  // --- Scenario A5: 提交变更（全文件）---
  console.log('\n[Scenario A5] 提交变更（全文件）');
  // Select both files via checkboxes, then stage.
  await page.locator('.change-list .file-row', { hasText: 'file1.txt' }).locator('.el-checkbox').click();
  await page.locator('.change-list .file-row', { hasText: 'untracked.txt' }).locator('.el-checkbox').click();
  const stageBtn = page.locator('button', { hasText: '暂存选中' }).first();
  // 按钮在未选中文件时 disabled —— 等勾选生效后再点
  await page.waitForFunction(() => {
    const btn = [...document.querySelectorAll('button')]
      .find((b) => b.textContent.trim() === '暂存选中');
    return btn && !btn.disabled;
  }, { timeout: 10000 }).catch(() => {});
  await stageBtn.click();
  // 等暂存真正落到 git（以 `git diff --cached` 非空为准，而非固定 sleep）
  const staged = await (async () => {
    for (let i = 0; i < 30; i++) {
      if (gitIn(repoPath, 'diff', '--cached', '--name-only').trim().length > 0) return true;
      await page.waitForTimeout(200);
    }
    return false;
  })();
  check('暂存选中后 git index 非空', staged);
  // Open 提交 tab and commit.
  await page.locator('.el-tabs__item', { hasText: '提交' }).click();
  // 提交输入框仅在存在 staged 变更时可用——等它 enabled 再填
  await page.waitForFunction(() => {
    const el = document.querySelector('.commit-editor input');
    return el && !el.disabled;
  }, { timeout: 15000 }).catch(() => {});
  await page.fill('.commit-editor input', 'e2e commit');
  await page.click('.commit-editor .el-button--primary');
  // 等提交完成提示（真实成功信号），再等历史列表刷新出该提交
  await page.waitForSelector('.el-message--success', { timeout: 15000 }).catch(() => {});
  // 以 git 真实状态为断言依据（UI 历史列表是分页/异步的，且各 change 改过渲染，
  // 用 `git log` 直接验证提交确实落库，再要求 UI 历史最终也出现该消息）。
  // 后端提交是异步完成的（UI 提示先于 git 落盘），轮询 git 直到出现该提交
  const commitLogged = await (async () => {
    for (let i = 0; i < 40; i++) {
      if (gitIn(repoPath, 'log', '--grep', '^e2e commit$', '--format=%H').length > 0) return true;
      await page.waitForTimeout(250);
    }
    return false;
  })();
  check('提交已真实落库（git log 含 e2e commit）', commitLogged);
  const historyOk = await page.waitForFunction(
    () => document.querySelector('.commit-history')?.innerText.includes('e2e commit'),
    { timeout: 15000 },
  ).then(() => true).catch(() => false);
  check('提交历史 UI 包含 e2e commit', historyOk);

  // --- Scenario A8: 打开非 Git 目录 → init ---
  console.log('\n[Scenario A8] 打开非 Git 目录');
  const nonGitDir = path.join(tmpRoot, 'non-git');
  fs.mkdirSync(nonGitDir, { recursive: true });
  await page.click('text=← 返回');
  await page.waitForSelector('.welcome-btn');
  await page.locator('.welcome-btn').first().click();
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
  // A8 结束后当前项目已是 non-git；后续 A16 需要干净的欢迎页状态，
  // 因此回到首页并等待 message-box / dialog 全部关闭，避免遮挡后续点击。
  // 用新页面重开，彻底隔离 A8 留下的视图状态（同页 reload 仍会因 store 复用而残留 tab）
  await page.close();
  page = await context.newPage();
  page.setDefaultTimeout(15000);
  await page.goto(BASE);

  // --- Scenario A16: fetch (file:// remote) ---
  console.log('\n[Scenario A16] fetch 操作');
  // Setup bare remote in fixture
  const bareRepo = path.join(tmpRoot, 'remote.git');
  spawnSync('git', ['init', '--bare', bareRepo], { encoding: 'utf8', windowsHide: true });
  git('remote', 'add', 'origin', bareRepo);
  git('push', 'origin', 'main');

  // 用 API 直接打开 repoPath，并通过「最近项目」首选条目切换视图：
  // 先整页加载项目列表（reload 让 store 重新 listProjects），再点该条目。
  await page.goto(BASE);
  await page.reload();
  await page.waitForSelector('.recent-project-item', { timeout: 15000 });
  const recentItem = page.locator('.recent-project-item',
    { has: page.locator('.recent-project-path', { hasText: repoPath }) }).first();
  await recentItem.waitFor({ timeout: 15000 });
  await recentItem.click();
  await page.waitForSelector('.el-tabs__item', { timeout: 15000 });

  // 通过 refresh 强制 RepoView 重新 loadAll（openRecent 路径不会触发数据加载，
  // 是审计 D-3 的既有缺口；此处用 UI 的刷新按钮走真实用户路径）。
  await page.locator('.ide-tb-btn[title="刷新"]').click().catch(() => {});
  await page.waitForTimeout(2500);

  // Navigate to remote tab
  const remoteTab = page.locator('.el-tabs__item', { hasText: '远程' });
  await remoteTab.click();
  // 等 tab 真正激活（el-tabs 的 is-active class），再等面板可见
  await page.locator('.el-tabs__item.is-active', { hasText: '远程' }).waitFor({ timeout: 10000 });
  await page.locator('.remote-panel:visible').waitFor({ state: 'visible', timeout: 10000 });
  await page.waitForTimeout(800);
  // R5 后 Fetch 改为「Fetch ▾」弹层按钮（data-testid=remote-fetch），
  // 精确文本 'Fetch' 已不存在——改用 data-testid（项目选择器约定）并走弹层「执行 Fetch」。
  // remotes 由 RepoView 挂载时的 repoStore.loadAll 异步拉取；外部 `git remote add` 后
  // store 不会自动刷新，因此显式触发一次 loadAll（等价于重新打开仓库）。
  await page.evaluate(async () => {
    const repoStore = window.__pinia?._s.get('repo')
    if (repoStore?.id) await repoStore.loadAll(repoStore.id)
  });
  await page.waitForFunction(() => {
    const btn = document.querySelector('.remote-panel [data-testid="remote-fetch"]');
    return btn && !btn.disabled;
  }, { timeout: 30000 });
  await page.locator('[data-testid="remote-fetch"]').click();
  await page.waitForSelector('[data-testid="remote-fetch-run"]', { state: 'visible', timeout: 10000 });
  await page.locator('[data-testid="remote-fetch-run"]').click();
  await page.waitForTimeout(2500);
  const msg = await page.locator('.el-message').last().innerText().catch(() => '');
  check('Fetch 完成提示', msg.includes('Fetch'));
} finally {
  await browser.close().catch(() => {});
}

process.exit(summary('测试结果'));
