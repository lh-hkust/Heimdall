<template>
  <div class="ide-tw-pane">
    <template v-if="activeWindow">
      <div
        class="ide-tw-header"
        :title="headerHint"
        @dblclick="onHeaderDblClick"
        @contextmenu.prevent="onHeaderContextMenu"
      >
        <div class="ide-tw-tabs">
          <button
            v-for="win in sideWindows"
            :key="win.id"
            class="ide-tw-tab"
            :class="{ active: activeWindowId === win.id }"
            @click="tw.activate(win.id)"
          >
            {{ win.title }}
          </button>
        </div>
        <button class="ide-tw-close" title="隐藏" @click="tw.hide(activeWindowId)">
          <CloseIcon :size="14" />
        </button>
      </div>
      <div class="ide-tw-content">
        <component
          :is="activeWindow.component"
          v-if="activeWindow.component"
          :project-id="projectId"
          :project-name="projectName"
          :project-path="projectPath"
          @select-file="$emit('select-file', $event)"
          @delete-file="$emit('delete-file', $event)"
          @rename-file="$emit('rename-file', $event)"
          @create-file="$emit('create-file', $event)"
        />
        <div v-else class="ide-tw-empty">
          <div>{{ activeWindow.title }}</div>
          <div class="ide-tw-empty-hint">该工具窗口尚未接入内容</div>
        </div>
      </div>
    </template>
    <div v-else class="ide-tw-empty">
      <div>该栏没有打开的工具窗口</div>
      <div class="ide-tw-empty-hint">视图 → 工具窗口 可开启（Alt+1..9 快速切换）</div>
    </div>

    <IdeContextMenu
      :visible="menu.visible"
      :x="menu.x"
      :y="menu.y"
      :items="menu.items"
      @select="onMenuSelect"
      @close="menu.visible = false"
    />
  </div>
</template>

<script setup>
/**
 * 工具窗口内容面板（含多 Tab 标题栏）。
 *
 * R3 审计 P1 修复点：
 * - 双击标题条最大化/还原该栏（IntelliJ 行为）
 * - 标题条右键菜单（与 stripe 一致：隐藏/移动/浮动/勾选）
 * - 空态给出可执行引导，而非一行标题文本
 * - `windowId` 供浮动窗口渲染单个窗口
 */
import { computed, reactive } from 'vue'
import { useToolWindowStore } from '../stores/toolwindow'
import { CloseIcon } from '../icons'
import IdeContextMenu from './IdeContextMenu.vue'
import { buildToolWindowMenu } from './toolwindowMenu'

const props = defineProps({
  side: { type: String, default: 'left' },
  projectId: { type: String, default: '' },
  projectName: { type: String, default: '' },
  projectPath: { type: String, default: '' },
  windowId: { type: String, default: '' },
})
defineEmits(['select-file', 'delete-file', 'rename-file', 'create-file'])

const tw = useToolWindowStore()
const menu = reactive({ visible: false, x: 0, y: 0, items: [] })

const sideWindows = computed(() => {
  if (props.windowId) {
    const win = tw.windowById(props.windowId)
    return win ? [win] : []
  }
  if (props.side === 'left') return tw.leftWindows
  if (props.side === 'right') return tw.rightWindows
  return tw.bottomWindows
})

const activeWindowId = computed(() => {
  if (props.windowId) return props.windowId
  if (props.side === 'left') return tw.activeLeft
  if (props.side === 'right') return tw.activeRight
  return tw.activeBottom
})

const activeWindow = computed(() => {
  return sideWindows.value.find((w) => w.id === activeWindowId.value) || sideWindows.value[0] || null
})

const headerHint = computed(() => {
  if (props.windowId) return `${activeWindow.value?.title || '工具窗口'}（双击标题栏最大化/还原）`
  return '双击标题栏最大化/还原该栏；右键查看隐藏/移动/浮动'
})

function onHeaderDblClick() {
  if (props.windowId) {
    tw.dockWindow()
    return
  }
  tw.toggleMaximize(props.side)
}

function onHeaderContextMenu(e) {
  if (!activeWindow.value) return
  menu.items = buildToolWindowMenu(tw, activeWindow.value.id)
  menu.x = e.clientX
  menu.y = e.clientY
  menu.visible = true
}

function onMenuSelect(item) {
  menu.visible = false
  if (typeof item.run === 'function') item.run()
}
</script>

<style scoped>
.ide-tw-pane {
  display: flex;
  flex-direction: column;
  flex: 1;
  overflow: hidden;
  background: var(--ide-bg-tree);
  position: relative;
}

.ide-tw-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  height: 24px;
  border-bottom: 1px solid var(--ide-border-light);
  background: var(--ide-bg-toolbar);
  flex: 0 0 auto;
}

.ide-tw-tabs {
  display: flex;
  align-items: center;
  height: 100%;
  overflow: hidden;
}

.ide-tw-tab {
  height: 100%;
  padding: 0 10px;
  border: none;
  background: transparent;
  color: var(--ide-fg-secondary);
  cursor: pointer;
  font-size: var(--ide-font-size-small);
  white-space: nowrap;
}

.ide-tw-tab:hover {
  background: var(--ide-bg-stripe-hover);
}

.ide-tw-tab.active {
  color: var(--ide-fg);
  border-bottom: 2px solid var(--ide-accent);
}

.ide-tw-close {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  border: none;
  background: transparent;
  color: var(--ide-fg-secondary);
  cursor: pointer;
  margin-right: 4px;
  border-radius: 2px;
}

.ide-tw-close:hover {
  background: var(--ide-bg-stripe-hover);
  color: var(--ide-fg);
}

.ide-tw-content {
  flex: 1;
  overflow: auto;
  min-height: 0;
}

.ide-tw-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 4px;
  height: 100%;
  color: var(--ide-fg-secondary);
  font-size: var(--ide-font-size-small);
  text-align: center;
  padding: 12px;
}

.ide-tw-empty-hint {
  font-size: 11px;
  opacity: 0.8;
}
</style>