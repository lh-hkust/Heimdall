<template>
  <div class="ide-toolbar">
    <button class="ide-tb-btn" title="打开项目" @click="$emit('open-project')">
      <OpenProjectIcon :size="16" />
    </button>
    <button class="ide-tb-btn" title="刷新" @click="$emit('refresh')">
      <RefreshIcon :size="16" />
    </button>
    <div class="ide-tb-separator"></div>
    <button class="ide-tb-btn" title="切换主题" @click="$emit('toggle-theme')">
      <ThemeIcon :size="16" />
      <span class="ide-tb-label">{{ themeLabel }}</span>
    </button>
    <div class="ide-tb-separator"></div>
    <button class="ide-tb-btn" title="设置" @click="$emit('settings')">
      <SettingsIcon :size="16" />
    </button>
  </div>
</template>

<script setup>
import { OpenProjectIcon, RefreshIcon, ThemeIcon, SettingsIcon } from '../icons'

defineProps({
  themeLabel: { type: String, default: '' },
})
defineEmits(['open-project', 'settings', 'refresh', 'toggle-theme'])
</script>

<style scoped>
.ide-toolbar {
  display: flex;
  align-items: center;
  height: var(--ide-toolbar-height);
  background: var(--ide-bg-toolbar);
  border-bottom: 1px solid var(--ide-border);
  padding: 0 4px;
  gap: 2px;
  user-select: none;
}

.ide-tb-btn {
  display: flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  padding: 0 6px;
  border: none;
  background: transparent;
  color: var(--ide-fg);
  cursor: pointer;
  border-radius: 2px;
  font-size: var(--ide-font-size);
}

.ide-tb-btn:hover {
  background: var(--ide-bg-stripe-hover);
}

.ide-tb-btn:active {
  background: var(--ide-bg-stripe-active);
}

.ide-tb-label {
  font-size: var(--ide-font-size-small);
  white-space: nowrap;
}

.ide-tb-separator {
  width: 1px;
  height: 16px;
  background: var(--ide-border);
  margin: 0 4px;
}
</style>
