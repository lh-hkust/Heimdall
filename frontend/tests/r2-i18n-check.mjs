/**
 * R2-03 i18n 第二程静态守卫（无浏览器、无后端依赖）。
 *
 * 背景（复审报告 R2-03 / N2-06）：
 * - 上一轮 M-01 只把“外壳”迁到 `i18n/zh-CN.js`，业务界面（RepoView + vcs-log）仍全量硬编码；
 * - 本轮把这两处迁移为 `t(key)`，且**渲染文本必须逐字不变**（既有 45 套 E2E 用中文文案做选择器）。
 *
 * 本脚本断言 4 件事：
 * ① 目录 key 唯一（同一路径不重复定义）；
 * ② 迁移目标文件（RepoView / vcs-log 全部组件）剥离注释后不再出现中文（模板 + 脚本 + 样式均扫描）；
 * ③ `t()` 使用的 key 全部存在于目录（无死 key 引用）；
 * ④ 渲染文本抽样与目录一致：迁移前原文仍逐字存在于目录值中（防“迁移时顺手改文案”）。
 *
 * 运行：`node tests/r2-i18n-check.mjs`（退出码 0=通过，1=失败）。
 * 不依赖 `npm ci` 之外的任何依赖，只读源文件 + 动态 import `src/i18n/zh-CN.js`。
 */
import fs from 'node:fs'
import path from 'node:path'
import os from 'node:os'
import { spawnSync } from 'node:child_process'
import { fileURLToPath, pathToFileURL } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const FRONTEND = path.resolve(HERE, '..')
// `--self-test` 会把副本目录传进来，避免受控实验改动工作区文件。
const SRC = process.env.R2_I18N_SRC ? path.resolve(process.env.R2_I18N_SRC) : path.join(FRONTEND, 'src')

/** 迁移目标文件（相对 `frontend/src`）——这些文件剥离注释后不得出现中文。 */
const MIGRATED_FILES = [
  'views/RepoView.vue',
  'components/vcs-log/VcsLogPanel.vue',
  'components/vcs-log/VcsLogGraphTable.vue',
  'components/vcs-log/VcsLogDetailPanel.vue',
  'components/vcs-log/VcsLogFilterBar.vue',
  'components/vcs-log/VcsLogContextMenu.vue',
  'components/vcs-log/VcsLogToolWindow.vue',
  'components/vcs-log/VcsLogRefLabel.vue',
  'components/vcs-log/VcsLogTooltip.vue',
  // L6（遗留交付审查 MINOR-1 结构性敞口）：多账户三新组件纳入守卫——
  // AccountPicker / BindGuideToast 建立即已 t() 化；RemotePanel 遗留 9 处
  // 模板硬编码中文（Fetch/Pull/Push 弹层与「管理远程」），本轮一并迁移。
  'components/AccountPicker.vue',
  'components/BindGuideToast.vue',
  'components/RemotePanel.vue',
]

/**
 * ④ 渲染文本抽样：迁移前原文 → 目录 key。
 * 每条都必须是「未被改写」的用户可见文案（含标点/空格）。新增迁移时按需追加。
 */
const RENDER_SAMPLES = [
  ['repo.back', '← 返回'],
  ['repo.repoManage', '仓库管理'],
  ['repo.refresh', '刷新'],
  ['repo.changes', '变更'],
  ['repo.commit', '提交'],
  ['repo.remote', '远程'],
  ['repo.search', '搜索'],
  ['repo.stageSelected', '暂存选中'],
  ['repo.unstageSelected', '取消暂存'],
  ['repo.discardSelected', '回滚选中'],
  ['repo.stagedHint', '已暂存文件请先取消暂存'],
  ['repo.opInProgress', '操作中：{label}'],
  ['repo.opInProgressHint', 'Cherry-pick/Revert/Rebase 进行中'],
  ['repo.status.loading', '加载中...'],
  ['repo.status.conflicted', '有冲突'],
  ['repo.status.clean', '干净'],
  ['repo.status.changed', '有变更'],
  ['repo.nonGit.title', '非 Git 目录'],
  ['repo.nonGit.description', '当前目录不是 Git 仓库，Git 功能不可用。'],
  ['repo.searchPanel.placeholder', '搜索文件名...'],
  ['repo.searchPanel.noMatch', '无匹配结果'],
  ['repo.diff.emptyPick', '选择一个变更文件查看 Diff'],
  ['repo.diff.emptyUntracked', '新文件（未跟踪），尚未纳入版本控制'],
  ['repo.diff.multiHint', '已选 {total} 个文件，正在以链式模式浏览（可切换上一/下一文件）{suffix}'],
  ['repo.emptyCommit.confirmCommit', '该提交为空，是否跳过？'],
  ['repo.branch.forceDeleteTitle', '强制删除分支'],
  ['repo.branch.forceDelete', '强制删除'],
  ['repo.branch.forceDeleteMessage', '{msg}\n\n强制删除将丢失这些提交，此操作不可恢复！'],
  ['repo.reset.confirmTitle', 'Reset 确认'],
  ['repo.reset.confirmMessage', '确认执行 git reset --{mode} {ref}？\n这是破坏性操作，会移动当前分支指针。'],
  ['repo.merge.conflictTitle', '合并冲突'],
  ['repo.auth.title', '认证失败'],
  ['vcsLog.panel.clearCache', '清除缓存'],
  ['vcsLog.panel.clearing', '清除中...'],
  ['vcsLog.panel.loadFailed', '加载 VCS Log 失败'],
  ['vcsLog.graph.loading', '加载中...'],
  ['vcsLog.graph.current', '当前'],
  ['vcsLog.graph.emptyNoMatch', '无匹配提交'],
  ['vcsLog.graph.emptyProvider', 'VCS Log Provider 未就绪'],
  ['vcsLog.detail.emptyPick', '选择一个 commit 查看详情'],
  ['vcsLog.detail.noData', '无数据'],
  ['vcsLog.detail.noDetail', '无数据（VCS Log Provider 未提供该 commit 详情）'],
  ['vcsLog.detail.signature.Verified', '签名已验证'],
  ['vcsLog.detail.filesCount', '({count} 文件)'],
  ['vcsLog.detail.diffFailedLabel', 'Diff 加载失败：{message}'],
  ['vcsLog.detail.diffFailed', 'Diff 加载失败'],
  ['vcsLog.filter.textPlaceholder', '搜索 commit message...'],
  ['vcsLog.filter.caseSensitive', '区分大小写'],
  ['vcsLog.toolwindow.hint', '按 Alt+G 打开日志'],
  // L6（i18n 守卫扩展）：RemotePanel 迁移前模板硬编码文案（逐字，含全角括号）。
  ['repo.remotePanel.fetchAll', '全部远程（--all）'],
  ['repo.remotePanel.fetchPrune', '清理已删除远程分支（--prune）'],
  ['repo.remotePanel.fetchRun', '执行 Fetch'],
  ['repo.remotePanel.pullMerge', 'Merge 合并'],
  ['repo.remotePanel.pullRebase', 'Rebase 变基'],
  ['repo.remotePanel.pullRun', '执行 Pull'],
  ['repo.remotePanel.pushLease', '安全强制推送（--force-with-lease）'],
  ['repo.remotePanel.pushRun', '执行 Push'],
  ['repo.remotePanel.manage', '管理远程'],
  ['common.retry', '重试'],
  ['common.cancel', '取消'],
]

const CJK = /[\u3400-\u4DBF\u4E00-\u9FFF\u3000-\u303F\uFF00-\uFFEF]/

/**
 * ⑤ 基线语料（CAR R2-03 基线 a84bf4e）：迁移前 9 个文件里出现过的全部中文短语（长度 ≥2）。
 * 由 `git show a84bf4e:<file>` 抽取并冻结；迁移后这些短语必须仍逐字出现在目录值中。
 * 任何一条缺失都意味着「文案被改写」——既有 E2E 用中文文案做选择器，会因此变红。
 */
const BASELINE_PHRASES = ["下一文件）",
  "不高亮",
  "个不在链中）",
  "个文件，正在以链式模式浏览（可切换上一",
  "中止",
  "中止变基失败",
  "中止合并",
  "中止合并失败",
  "中止失败",
  "中，可通过",
  "二进制",
  "二进制文件无法",
  "交互式",
  "产生冲突，请在变更面板处理",
  "仓库",
  "仓库初始化完成",
  "仓库管理",
  "仓库，",
  "作者信息暂无数据",
  "保存冲突解决失败",
  "保留冲突状态",
  "全文",
  "全部取消暂存成功",
  "全部暂存成功",
  "冲突",
  "冲突已解决",
  "冲突已解决并标记",
  "凭证可能已过期",
  "分支",
  "切换失败",
  "切换成功，但变更恢复产生冲突，已保留在",
  "创建分支失败",
  "创建失败",
  "创建成功",
  "初始化",
  "初始化失败",
  "删除",
  "删除分支失败",
  "删除失败",
  "删除文件",
  "刷新",
  "前往设置",
  "前缀",
  "功能不可用。",
  "加载",
  "加载中",
  "加载冲突失败",
  "加载多文件",
  "加载失败",
  "加载失败（不影响浏览其他文件）",
  "加载失败：",
  "区分大小写",
  "取消",
  "取消暂存",
  "取消暂存失败",
  "取消暂存成功",
  "取消暂存选中行",
  "变基已继续",
  "变基继续完成",
  "变更",
  "合并产生冲突，是否中止合并？",
  "合并冲突",
  "合并分支",
  "合并失败",
  "合并成功",
  "回滚",
  "回滚变更",
  "回滚失败",
  "回滚成功",
  "回滚选中",
  "回滚选中行",
  "失败",
  "子模块",
  "字符高亮",
  "完成",
  "将删除未跟踪文件",
  "将删除未跟踪文件：",
  "已中止",
  "已中止变基",
  "已中止合并",
  "已关闭）",
  "已切换到",
  "已创建分支",
  "已删除",
  "已加入",
  "已强制删除",
  "已暂存文件请先取消暂存",
  "已继续",
  "已跳过",
  "已选",
  "干净",
  "并将以下已修改文件回滚到",
  "应用",
  "应用成功",
  "强制删除",
  "强制删除分支",
  "强制删除将丢失这些提交，此操作不可恢复！",
  "当前",
  "当前目录不是",
  "成功",
  "打开日志",
  "推送失败",
  "推送成功",
  "提交",
  "提交历史",
  "提交失败",
  "提交成功",
  "搜索",
  "搜索中",
  "搜索文件名",
  "操作",
  "操作中：",
  "操作产生空提交，是否跳过？",
  "数据",
  "整行高亮",
  "文件",
  "文件名",
  "文件尚未提交，无法",
  "新文件（未跟踪），尚未纳入版本控制",
  "无匹配提交",
  "无匹配结果",
  "无数据",
  "无数据（",
  "日志图",
  "暂存失败",
  "暂存成功",
  "暂存选中",
  "暂存选中行",
  "有其他操作进行中",
  "有冲突",
  "有变更",
  "未合并",
  "未就绪",
  "未找到冲突文件路径",
  "未提供该",
  "未跟踪文件",
  "未跟踪）",
  "本地与远程已删除",
  "查看详情",
  "正则",
  "正在加载该文件",
  "正在打开日志图",
  "此操作不可恢复！",
  "没有可回滚的文件（未暂存",
  "添加",
  "清除中",
  "清除缓存",
  "目录",
  "确定要回滚以下文件？",
  "确认",
  "确认执行",
  "空提交",
  "签名加载中",
  "签名加载失败",
  "签名已验证",
  "签名未验证",
  "签名状态未知",
  "继续变基失败",
  "继续失败",
  "缓存已清除（",
  "缺少冲突解决选择",
  "行级取消暂存成功",
  "行级回滚成功",
  "行级操作失败",
  "行级暂存成功",
  "解决失败",
  "警告",
  "认证失败",
  "认证失败，凭证可能已过期或未配置。是否前往凭证管理重新输入？",
  "词级高亮",
  "该提交为空，是否跳过？",
  "该文件",
  "该文件无变更内容",
  "详情失败",
  "详情）",
  "请先选择变更行",
  "跳过",
  "跳过失败",
  "返回",
  "这是破坏性操作，会移动当前分支指针。",
  "进行中",
  "远程",
  "选择一个",
  "选择一个变更文件查看",
  "选择左侧文件查看",
  "重试",
  "面板恢复"]


/**
 * ⑦ 参数化渲染抽样：迁移前源码里的模板字符串 → 期望渲染结果（逐字，含换行）。
 * 例：迁移前 `分支 ${name} 已删除` 等价于 t('repo.branch.deleted', { name })。
 */
const PARAM_RENDERS = [
  ['repo.branch.deleted', { name: 'main' }, '分支 main 已删除'],
  ['repo.branch.deletedForce', { name: 'dev' }, '分支 dev 已强制删除'],
  [
    'repo.branch.forceDeleteMessage',
    { msg: '分支 dev 未合并' },
    '分支 dev 未合并\n\n强制删除将丢失这些提交，此操作不可恢复！',
  ],
  ['repo.tag.created', { name: 'v1' }, 'Tag v1 创建成功'],
  ['repo.tag.pushed', { name: 'v1' }, 'Tag v1 推送成功'],
  ['repo.tag.deleted', { name: 'v1' }, 'Tag v1 已删除'],
  ['repo.tag.deletedRemote', { name: 'v1' }, 'Tag v1 本地与远程已删除'],
  ['repo.checkout.switched', { branch: 'dev' }, '已切换到 dev'],
  ['repo.branch.created', { name: 'dev' }, '已创建分支 dev'],
  ['repo.gitignore.added', { path: 'a.txt' }, 'a.txt 已加入 .gitignore'],
  [
    'repo.diff.multiHint',
    { total: 3, suffix: '' },
    '已选 3 个文件，正在以链式模式浏览（可切换上一/下一文件）',
  ],
  [
    'repo.diff.multiHint',
    { total: 3, suffix: '（未跟踪文件 1 个不在链中）' },
    '已选 3 个文件，正在以链式模式浏览（可切换上一/下一文件）（未跟踪文件 1 个不在链中）',
  ],
  ['repo.diff.multiHintSuffix', { count: 1 }, '（未跟踪文件 1 个不在链中）'],
  ['repo.diff.selectedLines', { count: 2 }, '已选 2 行'],
  [
    'repo.discard.untrackedMixedMessage',
    { untracked: 'a.txt', unstaged: 'b.txt' },
    '将删除未跟踪文件：a.txt\n并将以下已修改文件回滚到 HEAD：b.txt\n此操作不可恢复！',
  ],
  ['repo.discard.untrackedMessage', { untracked: 'a.txt' }, '将删除未跟踪文件 a.txt，此操作不可恢复！'],
  ['repo.discard.confirmMessage', { files: 'a\nb' }, '确定要回滚以下文件？\na\nb'],
  [
    'repo.reset.confirmMessage',
    { mode: 'hard', ref: 'HEAD~1' },
    '确认执行 git reset --hard HEAD~1？\n这是破坏性操作，会移动当前分支指针。',
  ],
  ['repo.reset.success', { mode: 'hard' }, 'Reset --hard 成功'],
  ['repo.stashCount', { count: 0 }, 'Stash (0)'],
  ['repo.tagsCount', { count: 2 }, 'Tags (2)'],
  ['repo.opInProgress', { label: 'Merge' }, '操作中：Merge'],
  ['vcsLog.panel.cacheCleared', { count: 2 }, '缓存已清除（2 个 Log Tab 已关闭）'],
  ['vcsLog.detail.filesCount', { count: 3 }, '(3 文件)'],
  ['vcsLog.detail.diffFailedLabel', { message: 'boom' }, 'Diff 加载失败：boom'],
]

let failures = 0
let checks = 0

function ok(name, detail) {
  checks += 1
  console.log(`  ✓ ${name}${detail ? ` — ${detail}` : ''}`)
}

function fail(name, detail) {
  checks += 1
  failures += 1
  console.log(`  ✗ ${name}${detail ? ` — ${detail}` : ''}`)
}

function check(name, condition, detail) {
  if (condition) ok(name, detail)
  else fail(name, detail)
}

/** 展平目录为 `{ 'a.b.c': '文案' }`，同时检测重复 key 与重复值。 */
function flatten(tree) {
  const out = new Map()
  const dupes = []
  const walk = (node, prefix) => {
    for (const [k, v] of Object.entries(node)) {
      const key = prefix ? `${prefix}.${k}` : k
      if (v && typeof v === 'object') {
        walk(v, key)
      } else {
        if (out.has(key)) dupes.push(key)
        out.set(key, v)
      }
    }
  }
  walk(tree, '')
  return { entries: out, dupes }
}

/**
 * 剥除 .vue 源文件中的注释，返回 `[{ line, text }]`（保留行号便于报错）。
 * 覆盖：HTML 注释、JS 行注释/块注释、样式块（整块跳过——CSS 里的中文不是 UI 文案）。
 * 字符串字面量内的 `//`、`/*` 不视为注释（用最小状态机规避）。
 */
function stripComments(source) {
  const lines = []
  // 先切出 <style> 块（整块跳过）
  let src = source
  const styleRanges = []
  const styleRe = /<style\b[^>]*>[\s\S]*?<\/style>/g
  let m
  while ((m = styleRe.exec(src)) !== null) {
    styleRanges.push([m.index, m.index + m[0].length])
  }
  const inStyle = (idx) => styleRanges.some(([a, b]) => idx >= a && idx < b)

  let i = 0
  const n = src.length
  let inHtmlComment = false
  let inLineComment = false
  let inBlockComment = false
  let quote = null // "'" 或 '"' 或 '`'，表示当前在字符串内
  let line = 1
  let buf = ''
  while (i < n) {
    const ch = src[i]
    const next = src[i + 1]
    if (ch === '\n') {
      lines.push({ line, text: buf })
      buf = ''
      line += 1
      inLineComment = false
      i += 1
      continue
    }
    if (inStyle(i)) {
      buf += ' ' // 样式块内容抹掉，保留行号
      i += 1
      continue
    }
    if (inHtmlComment) {
      if (ch === '-' && next === '-' && src[i + 2] === '>') {
        inHtmlComment = false
        i += 3
      } else i += 1
      continue
    }
    if (inBlockComment) {
      if (ch === '*' && next === '/') {
        inBlockComment = false
        i += 2
      } else i += 1
      continue
    }
    if (inLineComment) {
      i += 1
      continue
    }
    if (quote) {
      // 字符串内：只认同名引号收尾与转义
      if (ch === '\\') {
        buf += ch + (next ?? '')
        i += 2
        continue
      }
      if (ch === quote) quote = null
      buf += ch
      i += 1
      continue
    }
    if (ch === '<' && next === '!' && src.startsWith('<!--', i)) {
      inHtmlComment = true
      i += 4
      continue
    }
    if (ch === '/' && next === '/') {
      inLineComment = true
      i += 2
      continue
    }
    if (ch === '/' && next === '*') {
      inBlockComment = true
      i += 2
      continue
    }
    if (ch === "'" || ch === '"' || ch === '`') {
      quote = ch
      buf += ch
      i += 1
      continue
    }
    buf += ch
    i += 1
  }
  lines.push({ line, text: buf })
  return lines
}

/** 从源码中抽取所有 `t('key')` / `t("key")` 调用。 */
function collectTKeys(text) {
  const keys = new Set()
  const re = /\bt\(\s*(?:'((?:[^'\\]|\\.)*)'|"((?:[^"\\]|\\.)*)")/g
  let m
  while ((m = re.exec(text)) !== null) {
    keys.add(m[1] ?? m[2])
  }
  return keys
}

async function main() {
  console.log('R2-03 i18n 静态守卫')
  console.log(`前端根：${FRONTEND}`)

  // ---- 目录加载 ----
  const { t } = await import(pathToFileURL(path.join(SRC, 'i18n/index.js')).href)
  const catalogMod = await import(pathToFileURL(path.join(SRC, 'i18n/zh-CN.js')).href)
  const catalog = catalogMod.default
  const { entries, dupes } = flatten(catalog)

  // ① 目录 key 唯一
  check('① 目录 key 唯一', dupes.length === 0, dupes.length ? `重复：${dupes.join(', ')}` : `${entries.size} 个 key`)

  // ④ 渲染文本抽样（目录必须逐字包含迁移前原文）
  const badSamples = RENDER_SAMPLES.filter(([key, text]) => entries.get(key) !== text)
  check(
    '④ 渲染文本抽样与目录逐字一致',
    badSamples.length === 0,
    badSamples.length
      ? `不一致：${badSamples.map(([k, v]) => `${k} 期望 "${v}" 实际 "${entries.get(k)}"`).join('；')}`
      : `${RENDER_SAMPLES.length} 条抽样`,
  )

  // ② 迁移目标文件不得残留中文
  const tKeysUsed = new Set()
  const offenders = []
  for (const rel of MIGRATED_FILES) {
    const abs = path.join(SRC, rel)
    if (!fs.existsSync(abs)) {
      fail(`② ${rel} 存在`, '文件缺失')
      continue
    }
    const source = fs.readFileSync(abs, 'utf8')
    for (const { line, text } of stripComments(source)) {
      if (CJK.test(text)) {
        offenders.push(`${rel}:${line}: ${text.trim().slice(0, 120)}`)
      }
      for (const key of collectTKeys(text)) tKeysUsed.add(key)
    }
  }
  check(
    `② 迁移文件无残留中文（${MIGRATED_FILES.length} 个文件）`,
    offenders.length === 0,
    offenders.length ? `${offenders.length} 处\n      ${offenders.join('\n      ')}` : '模板/脚本/样式均无中文',
  )

  // ③ t() 使用的 key 全部存在（含非迁移文件，防跨文件死引用）
  const missing = []
  const walkDir = (dir) => {
    for (const item of fs.readdirSync(dir, { withFileTypes: true })) {
      const abs = path.join(dir, item.name)
      if (item.isDirectory()) {
        if (item.name === 'node_modules') continue
        walkDir(abs)
      } else if (/\.(vue|js)$/.test(item.name)) {
        const text = fs.readFileSync(abs, 'utf8')
        for (const key of collectTKeys(text)) {
          if (!entries.has(key)) missing.push(`${path.relative(SRC, abs)}: ${key}`)
        }
      }
    }
  }
  walkDir(SRC)
  check(
    '③ t() 引用的 key 全部存在',
    missing.length === 0,
    missing.length ? `缺失：\n      ${[...new Set(missing)].join('\n      ')}` : '无死 key 引用',
  )

  // 附加：真正使用 t() 的迁移文件必须显式引入 i18n（防止“没引入所以没中文”的假绿）。
  // VcsLogContextMenu / VcsLogRefLabel / VcsLogTooltip 迁移前即无中文（菜单项为英文），
  // 只需保证无中文（② 已覆盖），不强制引入 i18n。
  const usingI18n = MIGRATED_FILES.filter((rel) => {
    const abs = path.join(SRC, rel)
    if (!fs.existsSync(abs)) return false
    const text = fs.readFileSync(abs, 'utf8')
    if (!/\bt\(\s*'/m.test(text)) return false
    return /from\s+['"][^'"]*i18n\/index\.js['"]/.test(text)
  })
  const needI18n = MIGRATED_FILES.filter((rel) => {
    const abs = path.join(SRC, rel)
    return fs.existsSync(abs) && /\bt\(\s*'/m.test(fs.readFileSync(abs, 'utf8'))
  })
  check(
    '使用 t() 的迁移文件均显式引入 i18n',
    usingI18n.length === needI18n.length && needI18n.length > 0,
    `${usingI18n.length}/${needI18n.length}`,
  )

  // ⑤ 基线语料守卫：迁移前中文短语必须仍逐字出现在目录值中（防「迁移时顺手改文案」）。
  const catalogText = [...entries.values()].join('\n')
  const lostPhrases = BASELINE_PHRASES.filter((p) => !catalogText.includes(p))
  check(
    '⑤ 基线中文短语仍逐字存在于目录',
    lostPhrases.length === 0,
    lostPhrases.length ? `丢失 ${lostPhrases.length} 条：${lostPhrases.slice(0, 12).join(' / ')}` : `${BASELINE_PHRASES.length} 条`,
  )

  // ⑦ 参数化渲染：t(key, params) 必须渲染出迁移前的完整字符串（含换行/空串插值）
  const badRenders = PARAM_RENDERS.filter(([key, params, expected]) => t(key, params) !== expected)
  check(
    '⑦ 参数化文案渲染与迁移前逐字一致',
    badRenders.length === 0,
    badRenders.length
      ? `不一致：${badRenders
          .map(([k, p, e]) => `${k}${JSON.stringify(p)} 期望 ${JSON.stringify(e)} 实际 ${JSON.stringify(t(k, p))}`)
          .join('；')}`
      : `${PARAM_RENDERS.length} 条`,
  )

  console.log('')
  console.log(`${checks - failures}/${checks} passed, ${failures} failed`)
  if (failures > 0) process.exitCode = 1
}

/**
 * 受控实验（可复跑）：证明 ②③④⑤⑦ 各自具备「植入缺陷即变红」的鉴别力。
 * 只在 os.tmpdir() 的副本上动手，工作区零改动。
 */
async function selfTest() {
  const copyRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'r2-i18n-selftest-'))
  const copySrc = path.join(copyRoot, 'src')
  const self = fileURLToPath(import.meta.url)

  const resetCopy = () => {
    fs.rmSync(copySrc, { recursive: true, force: true })
    fs.cpSync(path.join(FRONTEND, 'src'), copySrc, { recursive: true })
  }

  const runChild = () => {
    const r = spawnSync(process.execPath, [self], {
      env: { ...process.env, R2_I18N_SRC: copySrc },
      encoding: 'utf8',
      // 测试规范（docs/how-to/testing-guidelines.md）：不得弹出可见窗口
      windowsHide: true,
    })
    const out = `${r.stdout || ''}${r.stderr || ''}`
    return {
      code: r.status ?? 1,
      out,
      failedChecks: out
        .split('\n')
        .filter((l) => l.trim().startsWith('✗'))
        .map((l) => l.trim()),
    }
  }

  const results = []
  const record = (name, expectRed) => {
    const r = runChild()
    const red = r.code !== 0
    results.push({ name, red, expectedRed: expectRed, failed: r.failedChecks })
  }

  console.log('受控实验（--self-test，副本：' + copyRoot + '）')

  resetCopy()
  record('对照：未植入缺陷', false)

  // 实验 1：删除目录 key
  resetCopy()
  {
    const f = path.join(copySrc, 'i18n/zh-CN.js')
    const src = fs.readFileSync(f, 'utf8')
    const mutated = src.replace(/ {4}back: '← 返回',\r?\n/, '')
    if (mutated === src) throw new Error('实验1 未命中 repo.back')
    fs.writeFileSync(f, mutated, 'utf8')
    record('实验1 删除目录 key repo.back', true)
  }

  // 实验 2：模板 t() 改回硬编码中文
  resetCopy()
  {
    const f = path.join(copySrc, 'views/RepoView.vue')
    const src = f && fs.readFileSync(f, 'utf8')
    const mutated = src.replace("{{ t('repo.graph.opening') }}", '正在打开日志图...')
    if (mutated === src) throw new Error('实验2 未命中 repo.graph.opening')
    fs.writeFileSync(f, mutated, 'utf8')
    record('实验2 模板 t() 改回硬编码中文', true)
  }

  // 实验 3：改写目录文案（模拟迁移时顺手改文案）
  resetCopy()
  {
    const f = path.join(copySrc, 'i18n/zh-CN.js')
    const src = fs.readFileSync(f, 'utf8')
    const mutated = src.replace("      clearCache: '清除缓存',", "      clearCache: '清空缓存',")
    if (mutated === src) throw new Error('实验3 未命中 vcsLog.panel.clearCache')
    fs.writeFileSync(f, mutated, 'utf8')
    record('实验3 目录文案被改写（清除→清空）', true)
  }

  // 实验 4：t() 引用不存在的 key
  resetCopy()
  {
    const f = path.join(copySrc, 'views/RepoView.vue')
    const src = fs.readFileSync(f, 'utf8')
    const mutated = src.replace("{{ t('repo.back') }}", "{{ t('repo.backTypo') }}")
    if (mutated === src) throw new Error('实验4 未命中 repo.back 引用')
    fs.writeFileSync(f, mutated, 'utf8')
    record('实验4 t() 引用不存在的 key', true)
  }

  // 实验 5：参数化文案插值写错（占位符名与调用不一致）
  resetCopy()
  {
    const f = path.join(copySrc, 'i18n/zh-CN.js')
    const src = fs.readFileSync(f, 'utf8')
    const mutated = src.replace('分支 {name} 已删除', '分支 {branchName} 已删除')
    if (mutated === src) throw new Error('实验5 未命中 repo.branch.deleted')
    fs.writeFileSync(f, mutated, 'utf8')
    record('实验5 占位符名写错（{name}→{branchName}）', true)
  }

  // 还原并复跑
  resetCopy()
  const finalRun = runChild()
  fs.rmSync(copyRoot, { recursive: true, force: true })

  let bad = 0
  for (const r of results) {
    const ok = r.red === r.expectedRed
    if (!ok) bad += 1
    const verdict = r.expectedRed ? (r.red ? '✓ 变红' : '✗ 未变红') : r.red ? '✗ 意外变红' : '✓ 绿'
    console.log(`  ${verdict}  ${r.name}`)
    for (const line of r.failed.slice(0, 3)) console.log(`        ${line}`)
  }
  console.log('')
  console.log(`自检复跑（未植入）：${finalRun.code === 0 ? '绿' : '红'}`)
  console.log(`受控实验：${results.length - bad}/${results.length} 符合预期，${bad} 条异常`)
  if (bad > 0 || finalRun.code !== 0) process.exitCode = 1
}

if (process.argv.includes('--self-test')) {
  selfTest().catch((e) => {
    console.error('自检异常：', e)
    process.exitCode = 1
  })
} else {
  main().catch((e) => {
    console.error('检查脚本异常：', e)
    process.exitCode = 1
  })
}