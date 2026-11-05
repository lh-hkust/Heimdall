<!--
  Copyright (c) 2026 Heimdall Project.
  All rights reserved.
  编辑器面板——封装 CodeMirror 6 实例，集成 TextMate 语法高亮。
  支持加载骨架、错误面板、二进制/大文件占位。
-->
<template>
  <div class="editor-pane">
    <!-- 空状态（无 Tab）——必须先判断，避免访问 null 属性 -->
    <div v-if="!tab" class="editor-empty">
      <div class="empty-icon">
        <el-icon><DocumentAdd /></el-icon>
      </div>
      <div class="empty-text">{{ t('editor.empty') }}</div>
      <div class="empty-hint">{{ t('editor.emptyHint') }}</div>
    </div>

    <!-- 3.3.4-a VcsLog 框架——VcsLog Tab 分支（早于 detectFileType 调用，对齐 D5 决策） -->
    <VcsLogPanel
      v-else-if="tab.tabType === 'vcs-log'"
      :log-id="tab.logId"
      :log-project-id="tab.logProjectId"
      :log-filter="tab.logFilter"
      @close="$emit('close', tab.path)"
      @activate="$emit('activate', tab.path)"
      @context-action="onVcsLogContextAction"
    />

    <template v-else>
      <!-- 3.4.16 Annotate Gutter 开关 -->
      <button
        v-if="!tab.binary && !tab.largeFile"
        class="annotate-toggle"
        :class="{ 'annotate-active': annotateEnabled }"
        data-testid="editor-annotate-toggle"
        :title="t('annotate.toggleHint')"
        @click.stop="toggleAnnotate"
      >Annotate</button>
      <!-- 加载骨架（v-show 保持 editor-host 在 DOM 中，避免 view 销毁） -->
      <div v-show="tab.loading" class="editor-skeleton">
        <div v-for="i in 8" :key="i" class="skeleton-line" :style="{ width: skeletonWidth(i) }" />
      </div>

      <!-- 错误面板（文件不存在/加载失败） -->
      <div v-show="tab.error && !tab.largeFile" class="editor-error">
        <div class="error-icon">
          <el-icon><WarningFilled /></el-icon>
        </div>
        <div class="error-title">{{ t('editor.openFailed') }}</div>
        <div class="error-path">{{ tab.path }}</div>
        <div class="error-message">{{ tab.error }}</div>
        <el-button size="small" type="primary" @click="$emit('reload', tab.path)">{{ t('editor.retry') }}</el-button>
      </div>

      <!-- 大文件占位 -->
      <div v-show="tab.largeFile" class="editor-placeholder">
        <div class="placeholder-icon">
          <el-icon><Files /></el-icon>
        </div>
        <div class="placeholder-text">{{ tab.error || t('editor.largeFile') }}</div>
      </div>

      <!-- 二进制文件占位 -->
      <div v-show="tab.binary" class="editor-placeholder">
        <div class="placeholder-icon">
          <el-icon><Picture /></el-icon>
        </div>
        <div class="placeholder-text">{{ t('editor.binary') }}</div>
      </div>

      <!-- CodeMirror 编辑器实例（v-show 保持 DOM，避免 view 销毁） -->
      <div v-show="!tab.loading && !tab.error && !tab.largeFile && !tab.binary" ref="editorHost" class="editor-host" />
    </template>
  </div>
</template>

<script setup>
/**
 * EditorPane props/emits：
 * - tab: Tab 条目（editor store openTabs 中的一项）
 * - emits: change(path, content), save(path), reload(path)
 *          close(path), activate(path) —— VcsLog Tab 的关闭/激活转发
 */
import { ref, watch, watchEffect, onMounted, onBeforeUnmount, nextTick } from 'vue'
import { EditorView, keymap, lineNumbers, highlightActiveLine, drawSelection, rectangularSelection, gutter, GutterMarker } from '@codemirror/view'
import { EditorState, RangeSetBuilder, Compartment } from '@codemirror/state'
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands'
import { foldGutter, indentUnit, foldKeymap, indentOnInput, syntaxHighlighting, defaultHighlightStyle, bracketMatching } from '@codemirror/language'
import { searchKeymap, highlightSelectionMatches } from '@codemirror/search'
import { annotateGutterExtension } from '../../editor/annotateGutter'
import { repoBlame } from '../../api'
import { WarningFilled, Files, Picture, DocumentAdd } from '@element-plus/icons-vue'

import { useEditorStore } from '../../stores/editor'
import { useSettingsStore } from '../../stores/settings'
import { useThemeStore } from '../../stores/theme'
import { useRepoStore } from '../../stores/repo'
import { ElMessage, ElMessageBox } from 'element-plus'
import { preloadGrammar, getScopeName } from '../../editor/textmate'
import { createTextMateExtension } from '../../editor/textmateHighlight'
import { createTextMateHighlighting } from '../../editor/theme'
import { lineStatus, cherryPick, revertCommits, resetRepo, createBranch, reportError } from '../../api'
import { t } from '../../i18n/index.js'
// 3.3.4-a VcsLog 框架——VcsLogPanel 组件（tabType==='vcs-log' 时渲染，对齐 D5 决策）
import VcsLogPanel from '../vcs-log/VcsLogPanel.vue'

const props = defineProps({
  tab: { type: Object, default: null },
})

const emit = defineEmits(['change', 'save', 'reload', 'close', 'activate', 'open-commit-diff'])

const store = useEditorStore()
const settings = useSettingsStore()
const themeStore = useThemeStore()
const repoStore = useRepoStore()
const editorHost = ref(null)

/** CodeMirror EditorView 实例 */
let view = null
/** 当前已加载的 grammar（textmate 高亮用） */
let loadedGrammar = null
/** 当前文档行数（相对行号计算用） */
let stateDocLineCount = 0
/** 本实例的 TextMate 扩展（实例级状态，避免分屏共享） */
let textMateExt = null

/**
 * 编辑器设置 Compartment 化（02-Audit P1「编辑器设置不生效」）。
 * 设置页改动后通过 `view.dispatch({ effects: compartment.reconfigure(...) })`
 * 即时生效，无需销毁重建 CodeMirror，也不丢失光标/滚动位置。
 */
const fontSizeCompartment = new Compartment()
const lineNumbersCompartment = new Compartment()
const lineWrappingCompartment = new Compartment()
const themeCompartment = new Compartment()

/** 字号扩展（`&` 指向 `.cm-editor` 根节点，E2E 可断言 computed fontSize）。 */
function fontSizeExtension(px = settings.fontSize) {
  return EditorView.theme({
    '&': { fontSize: `${px}px` },
    '.cm-content': { fontFamily: "'Cascadia Mono', Consolas, 'Courier New', monospace" },
  })
}

/** 行号扩展（相对行号格式化逻辑与迁移前一致）。 */
function lineNumbersExtension(enabled = settings.lineNumbers) {
  if (!enabled) return []
  return lineNumbers({
    formatNumber: (n) => store.relativeLineNumbers
      ? (n === stateDocLineCount ? '0' : String(Math.abs(n - stateDocLineCount)))
      : String(n),
  })
}

/** 软换行扩展。 */
function lineWrappingExtension(enabled = settings.softWrap) {
  return enabled ? EditorView.lineWrapping : []
}

/** 深色/浅色编辑器主题（跟随已应用的 UI 主题，github 视作亮色）。 */
function editorThemeExtension() {
  const dark = themeStore.theme === 'dark'
  const palette = dark
    ? {
        background: '#1e1e1e',
        foreground: '#d4d4d4',
        gutterBg: '#1e1e1e',
        gutterFg: '#858585',
        gutterBorder: '#333',
        activeLine: 'rgba(255,255,255,0.06)',
        selection: '#264f78',
        tm: {
          comment: '#6a9955', keyword: '#569cd6', string: '#ce9178', number: '#b5cea8',
          constant: '#b5cea8', type: '#4ec9b0', function: '#dcdcaa', variable: '#9cdcfe',
          namespace: '#4ec9b0', tag: '#569cd6', meta: '#d4d4d4', punctuation: '#d4d4d4',
          heading: '#569cd6', link: '#569cd6', invalid: '#f48771',
        },
      }
    : {
        background: '#ffffff',
        foreground: '#1f1f1f',
        gutterBg: '#f7f7f7',
        gutterFg: '#6e7681',
        gutterBorder: '#e5e5e5',
        activeLine: 'rgba(0,0,0,0.05)',
        selection: '#add6ff',
        tm: {
          comment: '#008000', keyword: '#0000ff', string: '#a31515', number: '#098658',
          constant: '#098658', type: '#267f99', function: '#795e26', variable: '#001080',
          namespace: '#267f99', tag: '#800000', meta: '#333333', punctuation: '#333333',
          heading: '#0000ff', link: '#0000ff', invalid: '#cd3131',
        },
      }
  const tm = palette.tm
  return [
    EditorView.theme({
      '&': {
        height: '100%',
        backgroundColor: palette.background,
        color: palette.foreground,
      },
      '.cm-content': {
        fontFamily: "'Cascadia Mono', Consolas, 'Courier New', monospace",
      },
      '.cm-gutters': {
        backgroundColor: palette.gutterBg,
        color: palette.gutterFg,
        borderRight: `1px solid ${palette.gutterBorder}`,
      },
      '.cm-activeLine': { backgroundColor: palette.activeLine },
      '.cm-activeLineGutter': { backgroundColor: palette.activeLine, color: palette.foreground },
      '.cm-selectionBackground': { backgroundColor: palette.selection },
      // TextMate 语法高亮颜色（深色对齐 VSCode Dark+；浅色对齐 Light+）
      '.cm-tm-comment': { color: tm.comment, fontStyle: 'italic' },
      '.cm-tm-keyword': { color: tm.keyword },
      '.cm-tm-string': { color: tm.string },
      '.cm-tm-number': { color: tm.number },
      '.cm-tm-constant': { color: tm.constant },
      '.cm-tm-type': { color: tm.type },
      '.cm-tm-function': { color: tm.function },
      '.cm-tm-variable': { color: tm.variable },
      '.cm-tm-namespace': { color: tm.namespace },
      '.cm-tm-tag': { color: tm.tag },
      '.cm-tm-meta': { color: tm.meta },
      '.cm-tm-punctuation': { color: tm.punctuation },
      '.cm-tm-heading': { color: tm.heading, fontWeight: 'bold' },
      '.cm-tm-bold': { fontWeight: 'bold' },
      '.cm-tm-italic': { fontStyle: 'italic' },
      '.cm-tm-link': { color: tm.link, textDecoration: 'underline' },
      '.cm-tm-mono': { fontFamily: 'monospace' },
      '.cm-tm-invalid': { color: tm.invalid },
    }),
    createTextMateHighlighting(dark ? 'dark' : 'light'),
  ]
}

/** 骨架行宽度（模拟文本缩进） */
function skeletonWidth(i) {
  const widths = ['60%', '80%', '45%', '90%', '70%', '55%', '85%', '40%']
  return widths[i % widths.length]
}

/** 基础 CodeMirror 扩展（与文件无关的通用能力） */
function baseExtensions() {
  return [
    // 行号/软换行/主题/字号均为 Compartment——设置页改动后动态 reconfigure
    lineNumbersCompartment.of(lineNumbersExtension()),
    lineWrappingCompartment.of(lineWrappingExtension()),
    fontSizeCompartment.of(fontSizeExtension()),
    themeCompartment.of(editorThemeExtension()),
    annotateCompartment.of([]),
    highlightActiveLine(),
    drawSelection(),
    rectangularSelection(),
    foldGutter(),
    indentOnInput(),
    bracketMatching(),
    highlightSelectionMatches(),
    syntaxHighlighting(defaultHighlightStyle),
    history(),
    indentUnit.of('  '),
    keymap.of([
      ...defaultKeymap,
      ...historyKeymap,
      ...foldKeymap,
      ...searchKeymap,
      indentWithTab,
      { key: 'Mod-s', run: () => {
        if (props.tab) {
          emit('save', props.tab.path)
          // 保存后失效 annotate 缓存并在启用时刷新（等待保存落盘）
          const key = annotateCacheKey()
          setTimeout(() => {
            annotateCache.delete(key)
            if (annotateEnabled.value) loadAnnotate(true)
          }, 800)
        }
        return true
      } },
    ]),
  ]
}

// 3.3.2 git-change-track：Git Change Gutter 行级状态标注（三方投影 HEAD↔Staged↔Local）
// 对齐 Rebased GitStageLineStatusTracker 的 Gutter 渲染规则：
// - unstaged 新增：绿色实心矩形（cm-git-added）
// - unstaged 修改：黄色实心矩形（cm-git-modified）
// - unstaged 删除：灰色三角形（cm-git-deleted-triangle）
// - staged 新增：绿色边框矩形（cm-git-staged-added）
// - staged 修改：黄色边框矩形（cm-git-staged-modified）
// - staged 删除：灰色边框三角形（cm-git-staged-deleted-triangle）
// - 同行 staged + unstaged：半圆角矩形（cm-git-both）
const gitChangeMarkers = {
  added: new (class extends GutterMarker { toDOM() { const e = document.createElement('div'); e.className = 'cm-git-gutter cm-git-added'; return e } eq() { return false } }),
  modified: new (class extends GutterMarker { toDOM() { const e = document.createElement('div'); e.className = 'cm-git-gutter cm-git-modified'; return e } eq() { return false } }),
  deleted: new (class extends GutterMarker { toDOM() { const e = document.createElement('div'); e.className = 'cm-git-gutter cm-git-deleted-triangle'; return e } eq() { return false } }),
  stagedAdded: new (class extends GutterMarker { toDOM() { const e = document.createElement('div'); e.className = 'cm-git-gutter cm-git-staged-added'; return e } eq() { return false } }),
  stagedModified: new (class extends GutterMarker { toDOM() { const e = document.createElement('div'); e.className = 'cm-git-gutter cm-git-staged-modified'; return e } eq() { return false } }),
  stagedDeleted: new (class extends GutterMarker { toDOM() { const e = document.createElement('div'); e.className = 'cm-git-gutter cm-git-staged-deleted-triangle'; return e } eq() { return false } }),
  both: new (class extends GutterMarker { toDOM() { const e = document.createElement('div'); e.className = 'cm-git-gutter cm-git-both'; return e } eq() { return false } }),
}

/** 根据 StagedRange 选择对应 GutterMarker（三方投影规则） */
function pickMarker(range) {
  if (range.has_staged && range.has_unstaged) return gitChangeMarkers.both
  if (range.has_staged) return gitChangeMarkers.stagedModified // 简化：staged 用 modified 标记
  if (range.has_unstaged) return gitChangeMarkers.modified
  return null
}

/** 构造 Git Change Gutter 扩展（基于 line-status API 返回的 staged_ranges） */
function gitChangeGutterExtension(stagedRanges) {
  // P0-4 修复（R3 审查）：用 lineMarker 回调（每行返回 marker），而非 markers RangeSet
  // lineMarker 更简单且可靠——每行回调，返回 GutterMarker 或 null
  var lineMap = new Map()
  for (var i = 0; i < stagedRanges.length; i++) {
    var r = stagedRanges[i]
    for (var line = r.start_line; line <= r.end_line; line++) {
      var marker = pickMarker(r)
      if (marker) lineMap.set(line, marker)
    }
  }
  return gutter({
    class: 'cm-git-change-gutter',
    initialSpacer: function () {
      return gitChangeMarkers.modified
    },
    lineMarker: function (view, line) {
      var marker = lineMap.get(line.number)
      return marker || null
    },
  })
}

/**
 * Git Change Gutter Compartment（实例级）
 * 用于运行时 reconfigure gutter 扩展，避免空 dispatch 不触发更新
 */
const gitGutterCompartment = new Compartment()

// ---- 3.4.16 Annotate Gutter ----
const annotateCompartment = new Compartment()
const ANNOTATE_LS_KEY = 'heimdall.annotate.enabled'
const annotateCache = new Map() // key = repo:path:head -> BlameLine[]
const annotateEnabled = ref(false)

function annotateStateMap() {
  try {
    return JSON.parse(localStorage.getItem(ANNOTATE_LS_KEY) || '{}') || {}
  } catch {
    return {}
  }
}

function annotatePersistKey() {
  return `${repoStore.id || props.tab?.repoId || ''}:${props.tab?.path || ''}`
}

function annotateWanted() {
  return annotateStateMap()[annotatePersistKey()] === true
}

function setAnnotatePersisted(value) {
  const map = annotateStateMap()
  const key = annotatePersistKey()
  if (value) map[key] = true
  else delete map[key]
  try {
    localStorage.setItem(ANNOTATE_LS_KEY, JSON.stringify(map))
  } catch { /* localStorage 不可用时仅本会话生效 */ }
}

function annotateCacheKey() {
  const head = repoStore.head?.hash || repoStore.head?.short_hash || repoStore.status?.branch || ''
  return `${repoStore.id || props.tab?.repoId || ''}:${props.tab?.path || ''}:${head}`
}

function applyAnnotateExtension(lines) {
  if (!view) return
  const ext = annotateGutterExtension(lines || [], {
    onClick: (info) => {
      emit('open-commit-diff', {
        hash: info.hash,
        shortHash: info.shortHash,
        message: info.summary,
        author: info.author,
        relativeDate: info.date,
      })
    },
  })
  view.dispatch({ effects: annotateCompartment.reconfigure(ext) })
}

/** 加载并启用 annotate（force=true 跳过缓存）。 */
async function loadAnnotate(force = false) {
  if (!props.tab || !props.tab.path) return
  const tab = props.tab
  if (tab.binary) {
    ElMessage.warning(t('annotate.binaryUnavailable'))
    return
  }
  if (tab.largeFile) {
    ElMessage.info(t('annotate.largeFileHint'))
    return
  }
  const key = annotateCacheKey()
  let lines = force ? null : annotateCache.get(key)
  if (!lines) {
    try {
      lines = await repoBlame(tab.repoId || repoStore.id, tab.path)
      annotateCache.set(key, lines)
    } catch (e) {
      annotateEnabled.value = false
      setAnnotatePersisted(false)
      applyAnnotateExtension([])
      ElMessage.warning(e?.response?.data?.error?.message || t('annotate.unavailable'))
      return
    }
  }
  applyAnnotateExtension(lines)
  annotateEnabled.value = true
  setAnnotatePersisted(true)
}

function disableAnnotate() {
  annotateEnabled.value = false
  setAnnotatePersisted(false)
  if (view) view.dispatch({ effects: annotateCompartment.reconfigure([]) })
}

function toggleAnnotate() {
  if (annotateEnabled.value) {
    disableAnnotate()
    return
  }
  loadAnnotate()
}

/** 切换/重载 Tab 后恢复该文件上次的 Annotate 状态。 */
async function syncAnnotateForTab() {
  if (!view || !props.tab) return
  if (annotateWanted()) {
    await loadAnnotate(false)
  } else {
    annotateEnabled.value = false
    view.dispatch({ effects: annotateCompartment.reconfigure([]) })
  }
}

/** 异步加载 line-status 并更新 Gutter */
async function refreshGitGutter() {
  if (!props.tab || !props.tab.repoId || !props.tab.path) return
  if (!view) return
  try {
    const resp = await lineStatus(props.tab.repoId, props.tab.path)
    const stagedRanges = (resp && resp.staged_ranges) ? resp.staged_ranges : []
    // 通过 Compartment.reconfigure 注入新 extension，触发 view 实际更新
    const ext = gitChangeGutterExtension(stagedRanges)
    view.dispatch({
      effects: gitGutterCompartment.reconfigure(ext),
    })
  } catch (e) {
    // line-status 失败时静默降级（不显示 Gutter），不影响编辑器正常使用
  }
}

/**
 * VcsLog 右键菜单动作消费者（F2-18：此前 9 个 `context-action` 零消费者）。
 *
 * 最小可用接线：复制 SHA / Cherry-pick / Revert / Reset / Create Branch 复用
 * RepoView 既有 API；Compare / Show Diff / GoTo Parent / GoTo Child 暂无直接
 * 后端支持，给可见“尚未实现”反馈（禁止静默无响应）。
 */
async function onVcsLogContextAction(action, hash) {
  const projectId = props.tab?.logProjectId || repoStore.id
  if (!hash || !projectId) return
  try {
    if (action === 'copy-sha') {
      await navigator.clipboard.writeText(hash)
      ElMessage.success(t('vcsLog.copiedSha'))
      return
    }
    if (action === 'cherry-pick') {
      await cherryPick(projectId, [hash])
      ElMessage.success(t('vcsLog.cherryPickDone'))
      await repoStore.loadAll(projectId, true)
      return
    }
    if (action === 'revert') {
      await revertCommits(projectId, [hash])
      ElMessage.success(t('vcsLog.revertDone'))
      await repoStore.loadAll(projectId, true)
      return
    }
    if (action === 'reset') {
      const { value } = await ElMessageBox.prompt(
        t('vcsLog.resetPromptMessage'),
        t('vcsLog.resetPromptTitle'),
        { inputValue: hash, confirmButtonText: t('common.confirm'), cancelButtonText: t('common.cancel') },
      )
      if (!value) return
      await resetRepo(projectId, 'hard', value)
      ElMessage.success(t('vcsLog.resetDone'))
      await repoStore.loadAll(projectId, true)
      return
    }
    if (action === 'create-branch') {
      const { value } = await ElMessageBox.prompt(
        t('vcsLog.branchPromptMessage'),
        t('vcsLog.branchPromptTitle'),
        { inputValue: '', confirmButtonText: t('common.create'), cancelButtonText: t('common.cancel') },
      )
      if (!value) return
      await createBranch(projectId, value, hash, true)
      ElMessage.success(t('vcsLog.branchCreated', { name: value }))
      await repoStore.loadAll(projectId, true)
      return
    }
    // compare / show-diff / goto-parent / goto-child：无现成后端接口
    ElMessage.info(t('vcsLog.actionUnavailable'))
  } catch (e) {
    if (e === 'cancel' || e === 'close') return
    reportError(e, t('vcsLog.actionFailed'))
  }
}

/** 创建 CodeMirror 编辑器 */
async function createEditor() {
  if (!props.tab || !editorHost.value) return
  try {
    // 预加载 TextMate grammar（WASM/grammar 失败时降级为纯文本模式）
    const scopeName = getScopeName(props.tab.fileType?.id)
    try {
      loadedGrammar = await preloadGrammar(scopeName)
    } catch (e) {
      // WASM fetch/loadWASM 失败——降级为纯文本（无语法高亮）
      loadedGrammar = null
    }
    // 创建实例级 TextMate 扩展（闭包绑定本 pane 的状态）
    textMateExt = createTextMateExtension()
    textMateExt.setActive(scopeName, loadedGrammar)
    stateDocLineCount = (props.tab.content || '').split('\n').length

    const extensions = [
      ...baseExtensions(),
      // 3.3.2 git-change-track：Git Change Gutter 占位扩展（refreshGitGutter 异步加载后通过 Compartment reconfigure）
      gitGutterCompartment.of(gutter({ class: 'cm-git-change-gutter', markers: () => new RangeSetBuilder().finish() })),
      EditorView.updateListener.of((update) => {
        if (update.docChanged) {
          const content = update.state.doc.toString()
          emit('change', props.tab.path, content)
        }
      }),
      ...textMateExt.extension,
      EditorState.tabSize.of(2),
    ]

    const state = EditorState.create({
      doc: props.tab.content || '',
      extensions,
    })
    view = new EditorView({
      state,
      parent: editorHost.value,
    })
    // grammar 就绪后触发 TextMate 高亮重新计算（实例级 setActive）
    textMateExt.setActive(scopeName, loadedGrammar, view)
    // 3.3.2 git-change-track：异步加载 Git Change Gutter（line-status API）
    refreshGitGutter()
    // 3.4.16：恢复该文件上次的 Annotate 状态（大文件/二进制自动跳过）
    syncAnnotateForTab()
  } catch (e) {
    // 编辑器初始化失败——标记错误状态，确保 loading 置 false 避免永久骨架
    if (props.tab) {
      props.tab.error = t('editor.initFailed')
      props.tab.loading = false
    }
  }
}

/** 编辑器内容替换（文件重载/切换 Tab 时） */
function setDoc(content) {
  if (!view) return
  const current = view.state.doc.toString()
  if (current === content) return
  view.dispatch({
    changes: { from: 0, to: view.state.doc.length, insert: content },
  })
}

/** Tab 变更监听（切换 Tab 时替换文档 + 重载高亮 + 刷新 Git Gutter） */
watch(
  () => props.tab,
  async (newTab, oldTab) => {
    if (!newTab || !view) return
    if (oldTab && oldTab.path === newTab.path) return
    // 切换到了不同文件——替换文档并更新高亮
    setDoc(newTab.content || '')
    const scopeName = getScopeName(newTab.fileType?.id)
    try {
      loadedGrammar = await preloadGrammar(scopeName)
    } catch (e) {
      // WASM/grammar 失败——降级为纯文本
      loadedGrammar = null
    }
    if (textMateExt) {
      textMateExt.setActive(scopeName, loadedGrammar, view)
    }
    // 3.3.2 git-change-track：切换文件后刷新 Git Gutter（不同文件 line-status 不同）
    refreshGitGutter()
    // 3.4.16：按新文件的持久化状态恢复/关闭 Annotate
    syncAnnotateForTab()
  },
  { deep: false },
)

/** 文件外部内容变化（重新加载）监听 */
watch(
  () => props.tab?.content,
  (newContent) => {
    if (newContent && view) setDoc(newContent)
  },
)

/** 编辑器宿主 div 出现后创建 CodeMirror（loading 结束、非占位状态） */
watch(
  [() => props.tab?.loading, () => props.tab?.error, () => props.tab?.largeFile, () => props.tab?.binary, () => editorHost.value],
  async ([loading, error, largeFile, binary, host]) => {
    if (loading || error || largeFile || binary || !host) return
    if (view) return
    await nextTick()
    await createEditor()
  },
)

/** 编辑器设置变化 → 通过 Compartment 即时重配（无需重建 EditorView，保留光标/滚动）。 */
watch(
  () => settings.fontSize,
  (size) => {
    if (view) view.dispatch({ effects: fontSizeCompartment.reconfigure(fontSizeExtension(size)) })
  },
)

watch(
  () => settings.lineNumbers,
  (enabled) => {
    if (view) view.dispatch({ effects: lineNumbersCompartment.reconfigure(lineNumbersExtension(enabled)) })
  },
)

watch(
  () => settings.softWrap,
  (enabled) => {
    if (view) view.dispatch({ effects: lineWrappingCompartment.reconfigure(lineWrappingExtension(enabled)) })
  },
)

watch(
  () => themeStore.theme,
  () => {
    if (view) view.dispatch({ effects: themeCompartment.reconfigure(editorThemeExtension()) })
  },
)

onMounted(async () => {
  await nextTick()
  if (props.tab && !props.tab.loading && !props.tab.error && !props.tab.largeFile && !props.tab.binary) {
    await createEditor()
  }
})

onBeforeUnmount(() => {
  if (view) {
    view.destroy()
    view = null
  }
})
</script>

<style scoped>
.editor-pane {
  flex: 1;
  height: 100%;
  overflow: hidden;
  position: relative;
}

.editor-host {
  height: 100%;
  overflow: auto;
}

/* 3.3.2 git-change-track：Git Change Gutter 行级状态标注样式
 * 对齐 Rebased GitStageLineStatusTracker 的 Gutter 渲染规则：
 * - unstaged 新增：绿色实心矩形
 * - unstaged 修改：黄色实心矩形
 * - unstaged 删除：灰色三角形
 * - staged 新增/修改：绿色/黄色边框矩形
 * - staged 删除：灰色边框三角形
 * - 同行 staged + unstaged：半圆角矩形（左半边框 + 右半实心）
 */
:deep(.cm-git-change-gutter) {
  width: 4px;
  background-color: transparent;
  border-right: none;
}
:deep(.cm-git-gutter) {
  width: 4px;
  height: 100%;
  margin-left: 1px;
}
:deep(.cm-git-added) {
  background-color: #22c55e;
}
:deep(.cm-git-modified) {
  background-color: #eab308;
}
:deep(.cm-git-deleted-triangle) {
  width: 0;
  height: 0;
  border-left: 4px solid transparent;
  border-right: 4px solid transparent;
  border-top: 4px solid #6b7280;
  background-color: transparent;
  margin-left: 0;
}
:deep(.cm-git-staged-added) {
  background-color: transparent;
  border-left: 2px solid #22c55e;
  width: 2px;
  margin-left: 2px;
}
:deep(.cm-git-staged-modified) {
  background-color: transparent;
  border-left: 2px solid #eab308;
  width: 2px;
  margin-left: 2px;
}
:deep(.cm-git-staged-deleted-triangle) {
  width: 0;
  height: 0;
  border-left: 4px solid transparent;
  border-right: 4px solid transparent;
  border-top: 4px solid #6b7280;
  background-color: transparent;
  margin-left: 0;
}
:deep(.cm-git-both) {
  background: linear-gradient(to right, transparent 50%, #eab308 50%);
  border-left: 2px solid #eab308;
  width: 4px;
  margin-left: 0;
}

/* 加载骨架 */
.editor-skeleton {
  padding: 16px;
}

.skeleton-line {
  height: 16px;
  margin-bottom: 8px;
  border-radius: 3px;
  background: linear-gradient(90deg, #2a2a2a 25%, #333 50%, #2a2a2a 75%);
  background-size: 200% 100%;
  animation: skeleton-shimmer 1.5s infinite;
}

@keyframes skeleton-shimmer {
  0% { background-position: 200% 0; }
  100% { background-position: -200% 0; }
}

/* 错误面板 */
.editor-error {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  height: 100%;
  gap: 8px;
  color: #d4d4d4;
}

.error-icon {
  font-size: 40px;
  color: #f48771;
}

.error-title {
  font-size: 16px;
  font-weight: 600;
}

.error-path {
  font-size: 13px;
  color: #969696;
}

.error-message {
  font-size: 13px;
  color: #f48771;
}

/* 占位（大文件/二进制） */
.editor-placeholder {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  height: 100%;
  gap: 12px;
  color: #969696;
}

.placeholder-icon {
  font-size: 40px;
}

.placeholder-text {
  font-size: 14px;
}

/* 空状态 */
.editor-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  height: 100%;
  gap: 8px;
  color: #969696;
}

.empty-icon {
  font-size: 40px;
}

.empty-text {
  font-size: 15px;
}

.empty-hint {
  font-size: 13px;
  color: #808080;
}

/* 3.4.16 Annotate Gutter */
.annotate-toggle {
  position: absolute;
  top: 6px;
  right: 12px;
  z-index: 5;
  font-size: 11px;
  padding: 2px 8px;
  border-radius: 3px;
  border: 1px solid var(--el-border-color);
  background: var(--el-bg-color);
  color: var(--el-text-color-secondary);
  cursor: pointer;
}
.annotate-toggle.annotate-active {
  border-color: var(--el-color-primary);
  color: var(--el-color-primary);
}
:deep(.cm-annotate-gutter) {
  min-width: 9ch;
  max-width: 24ch;
  white-space: nowrap;
  border-right: 1px solid var(--el-border-color-lighter);
}
:deep(.cm-annotate-mark) {
  font-size: 10px;
  line-height: 18px;
  padding: 0 6px;
  color: var(--el-text-color-secondary);
  overflow: hidden;
  text-overflow: ellipsis;
  cursor: pointer;
}
:deep(.cm-annotate-cont) {
  color: transparent;
}
</style>
