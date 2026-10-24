<template>
  <div class="settings-page">
    <h3>Appearance</h3>
    <div class="settings-row">
      <label>Theme</label>
      <select v-model="settings.theme">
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

// theme store 仅用于读取可选主题列表；设置项的 theme 值由 settings store 管理。
// 编辑期间不立即同步到 theme store，避免 Cancel 时 settings.restore() 回滚
// settings.theme 后 theme store 仍停留在编辑值导致状态分裂。
// 主题统一在 SettingsDialog 的 Apply/OK 时应用（见 SettingsDialog.vue）。
const theme = useThemeStore()
const settings = useSettingsStore()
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
