<template>
  <div class="ide-stripe" :class="'ide-stripe-' + side">
    <button
      v-for="win in windows"
      :key="win.id"
      class="ide-stripe-btn"
      :class="{ active: isActive(win.id) }"
      :title="win.title"
      @click="tw.toggle(win.id)"
    >
      <component :is="win.icon" :size="16" />
      <span v-if="win.badge" class="ide-stripe-badge">{{ win.badge }}</span>
    </button>
  </div>
</template>

<script setup>
import { computed } from 'vue'
import { useToolWindowStore } from '../stores/toolwindow'

const props = defineProps({
  side: { type: String, required: true },
})

const tw = useToolWindowStore()

const windows = computed(() => {
  if (props.side === 'left') return tw.leftWindows
  if (props.side === 'right') return tw.rightWindows
  return tw.bottomWindows
})

function isActive(id) {
  if (props.side === 'left') return tw.activeLeft === id && tw.leftExpanded
  if (props.side === 'right') return tw.activeRight === id && tw.rightExpanded
  return tw.activeBottom === id && tw.bottomExpanded
}
</script>

<style scoped>
.ide-stripe {
  display: flex;
  align-items: center;
  background: var(--ide-bg-stripe);
  user-select: none;
}

.ide-stripe-left,
.ide-stripe-right {
  flex-direction: column;
  width: var(--ide-stripe-width);
  border-right: 1px solid var(--ide-border);
  padding: 4px 0;
}

.ide-stripe-right {
  border-right: none;
  border-left: 1px solid var(--ide-border);
}

.ide-stripe-bottom {
  flex-direction: row;
  height: var(--ide-stripe-width);
  border-top: 1px solid var(--ide-border);
  padding: 0 4px;
}

.ide-stripe-btn {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  margin: 1px auto;
  border: none;
  background: transparent;
  color: var(--ide-fg-secondary);
  cursor: pointer;
  border-radius: 2px;
}

.ide-stripe-left .ide-stripe-btn,
.ide-stripe-right .ide-stripe-btn {
  margin: 1px auto;
}

.ide-stripe-bottom .ide-stripe-btn {
  margin: 0 1px;
}

.ide-stripe-btn:hover {
  background: var(--ide-bg-stripe-hover);
  color: var(--ide-fg);
}

.ide-stripe-btn.active {
  background: var(--ide-bg-stripe-active);
  color: var(--ide-fg);
}

.ide-stripe-badge {
  position: absolute;
  top: -2px;
  right: -2px;
  min-width: 14px;
  height: 14px;
  font-size: 10px;
  line-height: 14px;
  text-align: center;
  background: var(--ide-git-modified);
  color: #fff;
  border-radius: 7px;
  padding: 0 3px;
}
</style>
