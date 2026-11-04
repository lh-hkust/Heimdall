<template>
  <div class="ide-frame">
    <IdeMenuBar :menus="menus" />
    <IdeToolBar
      @open-project="$emit('open-project')"
      @settings="$emit('open-settings')"
      @refresh="$emit('refresh')"
      @toggle-theme="$emit('toggle-theme')"
      :theme-label="themeLabel"
    />

    <div class="ide-body" :data-max="tw.maximizedSide || 'none'">
      <div
        v-show="tw.leftExpanded"
        class="ide-left-pane"
        :style="{ width: tw.leftWidth + 'px' }"
      >
        <IdeToolWindowPane
          side="left"
          :project-id="projectId"
          :project-name="projectName"
          :project-path="projectPath"
          @select-file="$emit('select-file', $event)"
          @delete-file="$emit('delete-file', $event)"
          @rename-file="$emit('rename-file', $event)"
          @create-file="$emit('create-file', $event)"
        />
        <div class="ide-resizer-h" title="拖动调整宽度" @mousedown="startResizeLeft"></div>
      </div>
      <IdeStripe side="left" />

      <div class="ide-center">
        <slot name="editor">
          <div class="ide-editor-empty">
            <slot name="welcome" />
          </div>
        </slot>
      </div>

      <IdeStripe side="right" />
      <div
        v-show="tw.rightExpanded"
        class="ide-right-pane"
        :style="{ width: tw.rightWidth + 'px' }"
      >
        <!-- R3 审计 P1：右栏此前没有 resizer，宽度无法拖动 -->
        <div class="ide-resizer-h ide-resizer-h-right" title="拖动调整宽度" @mousedown="startResizeRight"></div>
        <IdeToolWindowPane side="right" :project-id="projectId" :project-name="projectName" :project-path="projectPath" />
      </div>

      <div
        v-show="tw.bottomExpanded"
        class="ide-bottom-pane"
        :style="{ height: tw.bottomHeight + 'px' }"
      >
        <IdeToolWindowPane side="bottom" :project-id="projectId" :project-name="projectName" :project-path="projectPath" />
        <div class="ide-resizer-v" title="拖动调整高度" @mousedown="startResizeBottom"></div>
      </div>
      <IdeStripe side="bottom" />

      <!-- 浮动工具窗口（右键菜单 → 浮动窗口）；最小可用：标题条拖动 + 停靠还原 -->
      <div
        v-if="tw.floating && floatingWindow"
        class="ide-floating-pane"
        :style="{
          left: tw.floating.x + 'px',
          top: tw.floating.y + 'px',
          width: tw.floating.width + 'px',
          height: tw.floating.height + 'px',
        }"
      >
        <div class="ide-floating-header" @mousedown="startFloatDrag">
          <span class="ide-floating-title">{{ floatingWindow.title }}</span>
          <button class="ide-floating-btn" title="停靠回原栏" @click.stop="tw.dockWindow()">
            <CloseIcon :size="12" />
          </button>
        </div>
        <IdeToolWindowPane
          :window-id="tw.floating.id"
          :project-id="projectId"
          :project-name="projectName"
          :project-path="projectPath"
        />
      </div>
    </div>

    <IdeStatusBar
      :project-name="projectName"
      :branch="branch"
      :git-status="gitStatus"
      :op-state="opState"
      :detached="detached"
      :ahead="ahead"
      :behind="behind"
      :upstream="upstream"
      :eol="eol"
      :encoding="encoding"
      @project-click="$emit('status-project')"
      @branch-click="$emit('status-branch')"
      @status-click="$emit('status-status')"
      @op-click="$emit('status-op')"
      @sync-click="$emit('status-sync')"
      @cursor-click="$emit('status-cursor', $event)"
      @encoding-click="$emit('status-encoding')"
      @eol-click="$emit('status-eol')"
    />
  </div>
</template>

<script setup>
/**
 * IDE 外壳框架（菜单栏 / 工具栏 / 三栏 + 三 stripe / 状态栏）。
 *
 * R3 审计 P1「底部 stripe 被 CSS Grid 自动排布挤到右上角 8×28px」修复：
 * `.ide-body` 改为**显式网格**（`grid-template-areas` + `grid-area`），
 * 底部工具窗口面板与底部 stripe 分别钉在第 2、3 行整行，不再依赖自动排布；
 * 底部 stripe 宽 = 整行宽，可点击、可拖拽调整。
 *
 * 同时补齐：右栏 resizer、最大化栏、浮动窗口、三栏空态（由 pane 组件负责）。
 */
import { computed } from 'vue'
import { useToolWindowStore } from '../stores/toolwindow'
import { useThemeStore } from '../stores/theme'
import { buildMainMenu } from '../actions/registry'
import { CloseIcon } from '../icons'
import IdeMenuBar from './IdeMenuBar.vue'
import IdeToolBar from './IdeToolBar.vue'
import IdeStatusBar from './IdeStatusBar.vue'
import IdeStripe from './IdeStripe.vue'
import IdeToolWindowPane from './IdeToolWindowPane.vue'

const props = defineProps({
  projectId: { type: String, default: '' },
  projectName: { type: String, default: '' },
  projectPath: { type: String, default: '' },
  branch: { type: String, default: '' },
  gitStatus: { type: String, default: '' },
  opState: { type: String, default: '' },
  detached: { type: Boolean, default: false },
  ahead: { type: Number, default: null },
  behind: { type: Number, default: null },
  upstream: { type: String, default: '' },
  eol: { type: String, default: 'LF' },
  encoding: { type: String, default: 'UTF-8' },
})
const emit = defineEmits([
  'open-project', 'open-settings', 'refresh', 'toggle-theme',
  'select-file', 'delete-file', 'rename-file', 'create-file',
  'status-project', 'status-branch', 'status-status', 'status-op',
  'status-sync', 'status-cursor', 'status-encoding', 'status-eol',
])

const tw = useToolWindowStore()
const theme = useThemeStore()
const themeLabel = computed(() => theme.themeLabel)

// 菜单由 Action 注册表生成（含 View → 工具窗口 的勾选态子菜单）
const menus = computed(() => buildMainMenu())

const floatingWindow = computed(() => (tw.floating ? tw.windowById(tw.floating.id) : null))

let resizing = null

function startResizeLeft(e) {
  e.preventDefault()
  resizing = { side: 'left', startX: e.clientX, startW: tw.leftWidth }
  document.addEventListener('mousemove', onResize)
  document.addEventListener('mouseup', stopResize)
}

function startResizeRight(e) {
  e.preventDefault()
  resizing = { side: 'right', startX: e.clientX, startW: tw.rightWidth }
  document.addEventListener('mousemove', onResize)
  document.addEventListener('mouseup', stopResize)
}

function startResizeBottom(e) {
  e.preventDefault()
  resizing = { side: 'bottom', startY: e.clientY, startH: tw.bottomHeight }
  document.addEventListener('mousemove', onResize)
  document.addEventListener('mouseup', stopResize)
}

function onResize(e) {
  if (!resizing) return
  if (resizing.side === 'left') {
    const delta = e.clientX - resizing.startX
    tw.setLeftWidth(Math.max(180, Math.min(600, resizing.startW + delta)))
  } else if (resizing.side === 'right') {
    const delta = e.clientX - resizing.startX
    tw.setRightWidth(Math.max(180, Math.min(600, resizing.startW - delta)))
  } else if (resizing.side === 'bottom') {
    const delta = e.clientY - resizing.startY
    tw.setBottomHeight(Math.max(100, Math.min(500, resizing.startH - delta)))
  }
}

function stopResize() {
  resizing = null
  document.removeEventListener('mousemove', onResize)
  document.removeEventListener('mouseup', stopResize)
}

// ---- 浮动窗口拖动 ----
let floatDrag = null

function startFloatDrag(e) {
  if (!tw.floating) return
  e.preventDefault()
  floatDrag = { startX: e.clientX, startY: e.clientY, x: tw.floating.x, y: tw.floating.y }
  document.addEventListener('mousemove', onFloatDrag)
  document.addEventListener('mouseup', stopFloatDrag)
}

function onFloatDrag(e) {
  if (!floatDrag || !tw.floating) return
  tw.moveFloating(floatDrag.x + (e.clientX - floatDrag.startX), floatDrag.y + (e.clientY - floatDrag.startY))
}

function stopFloatDrag() {
  floatDrag = null
  document.removeEventListener('mousemove', onFloatDrag)
  document.removeEventListener('mouseup', stopFloatDrag)
}
</script>

<style src="../theme/variables.css"></style>
<style scoped>
.ide-frame {
  display: grid;
  grid-template-rows: var(--ide-menubar-height) var(--ide-toolbar-height) 1fr var(--ide-statusbar-height);
  height: 100%;
  background: var(--ide-bg);
  color: var(--ide-fg);
  font-family: var(--ide-font-family);
  font-size: var(--ide-font-size);
  overflow: hidden;
  position: relative;
}

/* 显式网格：列 = 左栏 | 左stripe | 编辑器 | 右stripe | 右栏；行 = 主体 | 底部栏 | 底部stripe */
.ide-body {
  display: grid;
  grid-template-columns: auto auto 1fr auto auto;
  grid-template-rows: 1fr auto auto;
  grid-template-areas:
    'left-pane left-stripe center right-stripe right-pane'
    'bottom-pane bottom-pane bottom-pane bottom-pane bottom-pane'
    'bottom-stripe bottom-stripe bottom-stripe bottom-stripe bottom-stripe';
  overflow: hidden;
  background: var(--ide-bg);
}

.ide-left-pane {
  grid-area: left-pane;
  display: flex;
  align-items: stretch;
  background: var(--ide-bg-tree);
  border-right: 1px solid var(--ide-border);
  overflow: hidden;
  min-width: 0;
}

.ide-left-pane :deep(.ide-stripe) {
  display: none;
}

.ide-right-pane {
  grid-area: right-pane;
  display: flex;
  background: var(--ide-bg-tree);
  border-left: 1px solid var(--ide-border);
  overflow: hidden;
  min-width: 0;
}

.ide-bottom-pane {
  grid-area: bottom-pane;
  display: flex;
  flex-direction: column;
  background: var(--ide-bg-tree);
  border-top: 1px solid var(--ide-border);
  overflow: hidden;
  min-height: 0;
}

.ide-center {
  grid-area: center;
  background: var(--ide-bg-editor);
  overflow: hidden;
  display: flex;
  flex-direction: column;
  min-width: 0;
}

/* stripe 的网格定位由其自身 class 决定（避免依赖 DOM 顺序的自动排布） */
.ide-body :deep(.ide-stripe-left) { grid-area: left-stripe; }
.ide-body :deep(.ide-stripe-right) { grid-area: right-stripe; }
.ide-body :deep(.ide-stripe-bottom) { grid-area: bottom-stripe; }

.ide-editor-empty {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  background: var(--ide-bg-editor-empty);
  color: var(--ide-fg-editor-empty);
  overflow: auto;
}

.ide-resizer-h {
  width: 4px;
  flex: 0 0 4px;
  cursor: col-resize;
  background: transparent;
}
.ide-resizer-h:hover {
  background: var(--ide-border-focus);
}

.ide-resizer-h-right {
  order: -1;
}

.ide-resizer-v {
  height: 4px;
  flex: 0 0 4px;
  cursor: row-resize;
  background: transparent;
}
.ide-resizer-v:hover {
  background: var(--ide-border-focus);
}

/* ---- 最大化栏（双击工具窗口标题触发） ---- */
.ide-body[data-max='left'] .ide-center,
.ide-body[data-max='left'] :deep(.ide-stripe-right),
.ide-body[data-max='left'] .ide-right-pane,
.ide-body[data-max='left'] .ide-bottom-pane,
.ide-body[data-max='left'] :deep(.ide-stripe-bottom) {
  display: none !important;
}
.ide-body[data-max='left'] .ide-left-pane {
  grid-column: 1 / -1;
  width: 100% !important;
}

.ide-body[data-max='right'] .ide-center,
.ide-body[data-max='right'] :deep(.ide-stripe-left),
.ide-body[data-max='right'] .ide-left-pane,
.ide-body[data-max='right'] .ide-bottom-pane,
.ide-body[data-max='right'] :deep(.ide-stripe-bottom) {
  display: none !important;
}
.ide-body[data-max='right'] .ide-right-pane {
  grid-column: 1 / -1;
  width: 100% !important;
}

.ide-body[data-max='bottom'] .ide-center,
.ide-body[data-max='bottom'] :deep(.ide-stripe-left),
.ide-body[data-max='bottom'] :deep(.ide-stripe-right),
.ide-body[data-max='bottom'] .ide-left-pane,
.ide-body[data-max='bottom'] .ide-right-pane {
  display: none !important;
}
.ide-body[data-max='bottom'] .ide-bottom-pane {
  height: 100% !important;
}

/* ---- 浮动工具窗口 ---- */
.ide-floating-pane {
  position: fixed;
  z-index: 2500;
  display: flex;
  flex-direction: column;
  background: var(--ide-bg-tree);
  border: 1px solid var(--ide-border);
  box-shadow: var(--ide-shadow-dialog);
  overflow: hidden;
}

.ide-floating-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  height: 24px;
  padding: 0 4px 0 8px;
  background: var(--ide-bg-toolbar);
  border-bottom: 1px solid var(--ide-border-light);
  cursor: move;
  user-select: none;
  flex: 0 0 auto;
}

.ide-floating-title {
  font-size: var(--ide-font-size-small);
  color: var(--ide-fg);
}

.ide-floating-btn {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  border: none;
  background: transparent;
  color: var(--ide-fg-secondary);
  cursor: pointer;
  border-radius: 2px;
}

.ide-floating-btn:hover {
  background: var(--ide-bg-stripe-hover);
  color: var(--ide-fg);
}
</style>