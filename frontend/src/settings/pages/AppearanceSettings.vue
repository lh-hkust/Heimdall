<template>
  <div class="settings-page">
    <h3>Appearance</h3>
    <div class="settings-row">
      <label>Theme</label>
      <select v-model="settings.theme" @change="onThemeChange">
        <option v-for="t in theme.themes" :key="t" :value="t">
          {{ t === 'light' ? '经典亮色' : t === 'dark' ? 'Darcula' : 'GitHub' }}
        </option>
      </select>
    </div>
    <div class="settings-row">
      <label>Use non-modal welcome screen</label>
      <input type="checkbox" v-model="settings.nonModalWelcome" disabled />
      <span class="settings-rebased-hint">Rebased setting</span>
    </div>
  </div>
</template>

<script setup>
import { useThemeStore } from '../../stores/theme'
import { useSettingsStore } from '../../stores/settings'

const theme = useThemeStore()
const settings = useSettingsStore()

// 主题变更时同步到 theme store（立即生效）+ settings store（持久化）
function onThemeChange() {
  theme.set(settings.theme)
}
</script>

<style scoped>
.settings-page h3 {
  margin: 0 0 16px 0;
  font-size: 14px;
  color: var(--ide-fg);
}

.settings-row {
  display: flex;
  align-items: center;
  gap: 12px;
  margin-bottom: 12px;
  font-size: var(--ide-font-size);
  color: var(--ide-fg);
}

.settings-row label {
  min-width: 200px;
}

.settings-row select {
  padding: 2px 8px;
  border: 1px solid var(--ide-border);
  background: var(--ide-bg-input);
  color: var(--ide-fg);
  font-size: var(--ide-font-size-small);
}

.settings-rebased-hint {
  font-size: 10px;
  background: var(--ide-fg-secondary);
  color: var(--ide-bg-panel);
  padding: 1px 4px;
  border-radius: 2px;
}
</style>
