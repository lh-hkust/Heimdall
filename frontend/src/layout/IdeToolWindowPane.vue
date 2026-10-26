<template>
  <div class="ide-tw-pane">
    <template v-if="activeWindow">
      <div class="ide-tw-header">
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
          @select-file="$emit('select-file', $event)"
          @delete-file="$emit('delete-file', $event)"
          @rename-file="$emit('rename-file', $event)"
          @create-file="$emit('create-file', $event)"
        />
        <div v-else class="ide-tw-empty">{{ activeWindow.title }}</div>
      </div>
    </template>
    <div v-else class="ide-tw-empty">No tool window</div>
  </div>
</template>

<script setup>
import { computed } from 'vue'
import { useToolWindowStore } from '../stores/toolwindow'
import { CloseIcon } from '../icons'

const props = defineProps({
  side: { type: String, required: true },
  projectId: { type: String, default: '' },
  projectName: { type: String, default: '' },
})
defineEmits(['select-file', 'delete-file', 'rename-file', 'create-file'])

const tw = useToolWindowStore()

const sideWindows = computed(() => {
  if (props.side === 'left') return tw.leftWindows
  if (props.side === 'right') return tw.rightWindows
  return tw.bottomWindows
})

const activeWindowId = computed(() => {
  if (props.side === 'left') return tw.activeLeft
  if (props.side === 'right') return tw.activeRight
  return tw.activeBottom
})

const activeWindow = computed(() => {
  return sideWindows.value.find((w) => w.id === activeWindowId.value) || null
})
</script>

<style scoped>
.ide-tw-pane {
  display: flex;
  flex-direction: column;
  flex: 1;
  overflow: hidden;
  background: var(--ide-bg-tree);
}

.ide-tw-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  height: 24px;
  border-bottom: 1px solid var(--ide-border-light);
  background: var(--ide-bg-toolbar);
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
}

.ide-tw-empty {
  display: flex;
  align-items: center;
  justify-content: center;
  height: 100%;
  color: var(--ide-fg-secondary);
  font-size: var(--ide-font-size-small);
}
</style>
