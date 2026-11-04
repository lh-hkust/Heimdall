/**
 * Heimdall UI Framework A33 静态检查：文件拖拽打开实现存在性验证
 *
 * A33 验收：Welcome 显示品牌信息 + 支持文件拖拽打开。
 * 浏览器安全限制下 file.path 在 Web API 中不可用（已知限制），
 * 本检查验证拖放 UI 实现（@dragover/@drop 事件、dragActive 状态、
 * 拖放提示、drop-folder 事件出口）与品牌显示在源码中真实存在。
 *
 * Prereq: 无（静态源码断言，不依赖后端运行）。
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const srcRoot = path.resolve(__dirname, '../src');

let passed = 0;
let failed = 0;
function check(name, cond) {
  if (cond) { passed++; console.log(`  OK ${name}`); }
  else { failed++; console.log(`  FAIL ${name}`); }
}

// --- WelcomeTab.vue 拖放实现 ---
const welcomePath = path.join(srcRoot, 'welcome', 'WelcomeTab.vue');
const welcomeSrc = fs.readFileSync(welcomePath, 'utf8');
// 文案已迁移到 i18n 目录（2026-11-04 审计 M-01）：静态检查需同时验证
// 组件引用 key、目录保留原文，避免“文案被悄悄改掉”或“key 拼错”。
const i18nSrc = fs.readFileSync(path.join(srcRoot, 'i18n', 'zh-CN.js'), 'utf8');

console.log('[A33] Welcome 文件拖拽实现');
check('WelcomeTab.vue 存在', fs.existsSync(welcomePath));
check('模板包含 @dragover.prevent 事件绑定', welcomeSrc.includes('@dragover.prevent'));
check('模板包含 @drop.prevent 事件绑定', welcomeSrc.includes('@drop.prevent'));
check('模板包含 @dragleave.prevent 事件绑定', welcomeSrc.includes('@dragleave.prevent'));
check('存在 dragActive 状态变量', welcomeSrc.includes('dragActive'));
check('模板存在拖放提示文案（i18n 目录）', welcomeSrc.includes('welcome.dragHint') && i18nSrc.includes('释放以打开文件夹作为项目'));
check('拖放区域有 drag-active 样式类绑定', welcomeSrc.includes("'drag-active'"));
check('onDragOver/onDragLeave/onDrop 处理函数存在',
  welcomeSrc.includes('function onDragOver') &&
  welcomeSrc.includes('function onDragLeave') &&
  welcomeSrc.includes('function onDrop'));
check('onDrop 读取 dataTransfer items 处理文件', welcomeSrc.includes('e.dataTransfer?.items'));
check('声明 drop-folder 事件出口', welcomeSrc.includes("'drop-folder'"));
// P0-3 修复验证：onDrop 真正 emit drop-folder（而非死代码注释）
check('onDrop 真正调用 emit drop-folder', welcomeSrc.includes("emit('drop-folder'") || welcomeSrc.includes('emit("drop-folder"'));
check('onDrop 非 drop-folder 死代码注释', !welcomeSrc.includes('// emit drop-folder'));

// --- 品牌显示 ---
console.log('\n[A33] Welcome 品牌显示');
check('模板包含产品名 Heimdall', welcomeSrc.includes('Heimdall'));
check('模板包含 motto 文案（i18n 目录）', welcomeSrc.includes('welcome.motto') && i18nSrc.includes('A git client based on the Intellij platform'));
check('模板包含 HeimdallIcon 组件引用', welcomeSrc.includes('HeimdallIcon'));

// --- App.vue 处理 drop-folder / 打开项目 ---
const appPath = path.join(srcRoot, 'App.vue');
const appSrc = fs.readFileSync(appPath, 'utf8');
console.log('\n[A33] 打开项目入口');
check('App.vue 存在', fs.existsSync(appPath));
check('WelcomeTab 组件已接线', appSrc.includes('WelcomeTab'));
check('App.vue 有打开项目处理 handleOpen', appSrc.includes('handleOpen'));
check('App.vue 有文件夹选择器 FolderPickerModal', appSrc.includes('FolderPickerModal'));
check('App.vue 有克隆对话框 CloneDialog', appSrc.includes('CloneDialog'));
// P0-3 修复验证：App.vue 监听 @drop-folder 事件并触发 handleOpen
check('App.vue 监听 @drop-folder 事件', appSrc.includes('@drop-folder'));
check('App.vue 有 onDropFolder 处理函数', appSrc.includes('onDropFolder'));
check('App.vue onDropFolder 调用 handleOpen', appSrc.includes('handleOpen(path)') || appSrc.includes("handleOpen(path)"));

console.log(`\n===== A33 static check: ${passed} passed, ${failed} failed =====`);
process.exit(failed > 0 ? 1 : 0);
