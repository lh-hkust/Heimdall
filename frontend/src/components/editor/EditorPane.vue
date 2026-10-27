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
      <div class="empty-text">未打开文件</div>
      <div class="empty-hint">从左侧文件列表选择文件打开</div>
    </div>

    <!-- 3.3.4-a VcsLog 框架——VcsLog Tab 分支（早于 detectFileType 调用，对齐 D5 决策） -->
    <VcsLogPanel
      v-else-if="tab.tabType === 'vcs-log'"
      :log-id="tab.logId"
      :log-project-id="tab.logProjectId"
      :log-filter="tab.logFilter"
      @close="$emit('close', tab.path)"
      @activate="$emit('activate', tab.path)"
    />

    <template v-else>
      <!-- 加载骨架（v-show 保持 editor-host 在 DOM 中，避免 view 销毁） -->
      <div v-show="tab.loading" class="editor-skeleton">
        <div v-for="i in 8" :key="i" class="skeleton-line" :style="{ width: skeletonWidth(i) }" />
      </div>

      <!-- 错误面板（文件不存在/加载失败） -->
      <div v-show="tab.error && !tab.largeFile" class="editor-error">
        <div class="error-icon">
          <el-icon><WarningFilled /></el-icon>
        </div>
        <div class="error-title">无法打开文件</div>
        <div class="error-path">{{ tab.path }}</div>
        <div class="error-message">{{ tab.error }}</div>
        <el-button size="small" type="primary" @click="$emit('reload', tab.path)">重试</el-button>
      </div>

      <!-- 大文件占位 -->
      <div v-show="tab.largeFile" class="editor-placeholder">
        <div class="placeholder-icon">
          <el-icon><Files /></el-icon>
        </div>
        <div class="placeholder-text">{{ tab.error || '文件过大，请使用外部编辑器打开' }}</div>
      </div>

      <!-- 二进制文件占位 -->
      <div v-show="tab.binary" class="editor-placeholder">
        <div class="placeholder-icon">
          <el-icon><Picture /></el-icon>
        </div>
        <div class="placeholder-text">二进制文件，无法渲染</div>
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
import { EditorView, keymap, lineNumbers, highlightActiveLine, drawSelection, rectangularSelection } from '@codemirror/view'
import { EditorState } from '@codemirror/state'
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands'
import { foldGutter, indentUnit, foldKeymap, indentOnInput, syntaxHighlighting, defaultHighlightStyle, bracketMatching } from '@codemirror/language'
import { searchKeymap, highlightSelectionMatches } from '@codemirror/search'
import { WarningFilled, Files, Picture, DocumentAdd } from '@element-plus/icons-vue'

import { useEditorStore } from '../../stores/editor'
import { preloadGrammar, getScopeName } from '../../editor/textmate'
import { createTextMateExtension } from '../../editor/textmateHighlight'
import { createTextMateHighlighting } from '../../editor/theme'
// 3.3.4-a VcsLog 框架——VcsLogPanel 组件（tabType==='vcs-log' 时渲染，对齐 D5 决策）
import VcsLogPanel from '../vcs-log/VcsLogPanel.vue'

const props = defineProps({
  tab: { type: Object, default: null },
})

const emit = defineEmits(['change', 'save', 'reload', 'close', 'activate'])

const store = useEditorStore()
const editorHost = ref(null)

/** CodeMirror EditorView 实例 */
let view = null
/** 当前已加载的 grammar（textmate 高亮用） */
let loadedGrammar = null
/** 当前文档行数（相对行号计算用） */
let stateDocLineCount = 0
/** 本实例的 TextMate 扩展（实例级状态，避免分屏共享） */
let textMateExt = null

/** 骨架行宽度（模拟文本缩进） */
function skeletonWidth(i) {
  const widths = ['60%', '80%', '45%', '90%', '70%', '55%', '85%', '40%']
  return widths[i % widths.length]
}

/** 基础 CodeMirror 扩展（与文件无关的通用能力） */
function baseExtensions() {
  return [
    lineNumbers({
      formatNumber: (n) => store.relativeLineNumbers
        ? (n === stateDocLineCount ? '0' : String(Math.abs(n - stateDocLineCount)))
        : String(n),
    }),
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
      { key: 'Mod-s', run: () => { if (props.tab) emit('save', props.tab.path); return true } },
    ]),
  ]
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
      EditorView.updateListener.of((update) => {
        if (update.docChanged) {
          const content = update.state.doc.toString()
          emit('change', props.tab.path, content)
        }
      }),
      EditorView.theme({
        '&': {
          height: '100%',
          fontSize: `${store.fontSize}px`,
          backgroundColor: '#1e1e1e',
          color: '#d4d4d4',
        },
        '.cm-content': {
          fontFamily: "'Cascadia Mono', Consolas, 'Courier New', monospace",
        },
        '.cm-gutters': {
          backgroundColor: '#1e1e1e',
          color: '#858585',
          borderRight: '1px solid #333',
        },
        '.cm-activeLine': { backgroundColor: 'rgba(255,255,255,0.06)' },
        '.cm-activeLineGutter': { backgroundColor: 'rgba(255,255,255,0.06)', color: '#fff' },
        '.cm-selectionBackground': { backgroundColor: '#264f78' },
        // TextMate 语法高亮颜色（对齐 VSCode Dark+ 主题）
        '.cm-tm-comment': { color: '#6a9955', fontStyle: 'italic' },
        '.cm-tm-keyword': { color: '#569cd6' },
        '.cm-tm-string': { color: '#ce9178' },
        '.cm-tm-number': { color: '#b5cea8' },
        '.cm-tm-constant': { color: '#b5cea8' },
        '.cm-tm-type': { color: '#4ec9b0' },
        '.cm-tm-function': { color: '#dcdcaa' },
        '.cm-tm-variable': { color: '#9cdcfe' },
        '.cm-tm-namespace': { color: '#4ec9b0' },
        '.cm-tm-tag': { color: '#569cd6' },
        '.cm-tm-meta': { color: '#d4d4d4' },
        '.cm-tm-punctuation': { color: '#d4d4d4' },
        '.cm-tm-heading': { color: '#569cd6', fontWeight: 'bold' },
        '.cm-tm-bold': { fontWeight: 'bold' },
        '.cm-tm-italic': { fontStyle: 'italic' },
        '.cm-tm-link': { color: '#569cd6', textDecoration: 'underline' },
        '.cm-tm-mono': { fontFamily: 'monospace' },
        '.cm-tm-invalid': { color: '#f48771' },
      }),
      createTextMateHighlighting(),
      ...textMateExt.extension,
      EditorState.tabSize.of(2),
      EditorView.lineWrapping,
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
  } catch (e) {
    // 编辑器初始化失败——标记错误状态，确保 loading 置 false 避免永久骨架
    if (props.tab) {
      props.tab.error = '编辑器初始化失败'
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

/** Tab 变更监听（切换 Tab 时替换文档 + 重载高亮） */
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
</style>
