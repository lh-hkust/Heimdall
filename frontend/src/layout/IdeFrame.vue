<template>
  <div class="ide-frame">
    <IdeMenuBar :menus="menus" @action="onMenuAction" />
    <IdeToolBar
      @open-project="$emit('open-project')"
      @settings="$emit('open-settings')"
      @refresh="$emit('refresh')"
      @toggle-theme="$emit('toggle-theme')"
      :theme-label="themeLabel"
    />

    <div class="ide-body">
      <div
        v-show="tw.leftExpanded"
        class="ide-left-pane"
        :style="{ width: tw.leftWidth + 'px' }"
      >
        <IdeToolWindowPane
          side="left"
          :project-id="projectId"
          :project-name="projectName"
          @select-file="$emit('select-file', $event)"
          @delete-file="$emit('delete-file', $event)"
          @rename-file="$emit('rename-file', $event)"
          @create-file="$emit('create-file', $event)"
        />
        <div class="ide-resizer-h" @mousedown="startResizeLeft"></div>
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
        <IdeToolWindowPane side="right" />
      </div>

      <div
        v-show="tw.bottomExpanded"
        class="ide-bottom-pane"
        :style="{ height: tw.bottomHeight + 'px' }"
      >
        <IdeToolWindowPane side="bottom" />
        <div class="ide-resizer-v" @mousedown="startResizeBottom"></div>
      </div>
      <IdeStripe side="bottom" />
    </div>

    <IdeStatusBar
      :project-name="projectName"
      :branch="branch"
      :git-status="gitStatus"
    />
  </div>
</template>

<script setup>
import { computed, onMounted, onUnmounted } from 'vue'
import { useToolWindowStore } from '../stores/toolwindow'
import { useThemeStore } from '../stores/theme'
import IdeMenuBar from './IdeMenuBar.vue'
import IdeToolBar from './IdeToolBar.vue'
import IdeStatusBar from './IdeStatusBar.vue'
import IdeStripe from './IdeStripe.vue'
import IdeToolWindowPane from './IdeToolWindowPane.vue'

const props = defineProps({
  projectId: { type: String, default: '' },
  projectName: { type: String, default: '' },
  branch: { type: String, default: '' },
  gitStatus: { type: String, default: '' },
})
const emit = defineEmits(['open-project', 'open-settings', 'refresh', 'toggle-theme', 'select-file', 'delete-file', 'rename-file', 'create-file'])

const tw = useToolWindowStore()
const theme = useThemeStore()
const themeLabel = computed(() => theme.themeLabel)

const menus = [
  {
    label: 'File',
    items: [
      { label: 'Open Project...', action: 'open-project' },
      { label: 'Clone...', action: 'clone' },
      { label: '---' },
      { label: 'Settings...', action: 'open-settings', shortcut: 'Ctrl+Alt+S' },
      { label: '---' },
      { label: 'Exit', action: 'exit' },
    ],
  },
  {
    label: 'Edit',
    items: [
      { label: 'Undo', action: 'undo', shortcut: 'Ctrl+Z' },
      { label: 'Redo', action: 'redo', shortcut: 'Ctrl+Y' },
    ],
  },
  {
    label: 'View',
    items: [
      { label: 'Tool Windows', action: 'tool-windows' },
      { label: 'Toggle Full Screen', action: 'toggle-fullscreen', shortcut: 'F11' },
    ],
  },
  {
    label: 'Navigate',
    items: [
      { label: 'Project...', action: 'navigate-project', shortcut: 'Alt+1' },
      { label: 'Recent Files', action: 'recent-files', shortcut: 'Ctrl+E' },
    ],
  },
  {
    label: 'Help',
    items: [{ label: 'About', action: 'about' }],
  },
]

function onMenuAction(action) {
  if (action === 'open-project') emit('open-project')
  else if (action === 'open-settings') emit('open-settings')
  else if (action === 'toggle-fullscreen') document.documentElement.requestFullscreen?.()
}

let resizing = null

function startResizeLeft(e) {
  e.preventDefault()
  resizing = { side: 'left', startX: e.clientX, startW: tw.leftWidth }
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

onMounted(() => {
  // theme.apply() 由 App.vue 统一调用，子组件不重复
})

onUnmounted(() => {
  stopResize()
})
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
}

.ide-body {
  display: grid;
  grid-template-columns: auto auto 1fr auto auto;
  grid-template-rows: 1fr auto;
  overflow: hidden;
  background: var(--ide-bg);
}

.ide-left-pane {
  grid-column: 1;
  grid-row: 1;
  display: flex;
  align-items: stretch;
  background: var(--ide-bg-tree);
  border-right: 1px solid var(--ide-border);
  overflow: hidden;
}

.ide-right-pane {
  grid-column: 5;
  grid-row: 1;
  background: var(--ide-bg-tree);
  border-left: 1px solid var(--ide-border);
  overflow: hidden;
}

.ide-bottom-pane {
  grid-column: 1 / -1;
  grid-row: 2;
  display: flex;
  flex-direction: column;
  background: var(--ide-bg-tree);
  border-top: 1px solid var(--ide-border);
  overflow: hidden;
}

.ide-center {
  grid-column: 3;
  grid-row: 1;
  background: var(--ide-bg-editor);
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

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
  width: 3px;
  cursor: col-resize;
  background: transparent;
}
.ide-resizer-h:hover {
  background: var(--ide-border-focus);
}

.ide-resizer-v {
  height: 3px;
  cursor: row-resize;
  background: transparent;
}
.ide-resizer-v:hover {
  background: var(--ide-border-focus);
}
</style>
