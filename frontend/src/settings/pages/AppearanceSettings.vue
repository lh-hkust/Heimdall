<template>
  <div class="settings-page">
    <h3>{{ t('settings.appearance.title') }}</h3>
    <div class="settings-row">
      <label>{{ t('settings.appearance.theme') }}</label>
      <select v-model="settings.theme">
        <option v-for="themeName in theme.themes" :key="themeName" :value="themeName">
          {{ themeLabel(themeName) }}
        </option>
      </select>
    </div>
    <div class="settings-row">
      <label>{{ t('settings.appearance.nonModalWelcome') }}</label>
      <input type="checkbox" v-model="settings.nonModalWelcome" disabled />
      <span class="settings-rebased-hint">{{ t('settings.appearance.rebasedHint') }}</span>
    </div>
  </div>
</template>

<script setup>
import { useThemeStore } from '../../stores/theme'
import { useSettingsStore } from '../../stores/settings'
import { t } from '../../i18n/index.js'

// theme store 仅用于读取可选主题列表；设置项的 theme 值由 settings store 管理。
// 编辑期间不立即同步到 theme store，避免 Cancel 时 settings.restore() 回滚
// settings.theme 后 theme store 仍停留在编辑值导致状态分裂。
// 主题统一在 SettingsDialog 的 Apply/OK 时应用（见 SettingsDialog.vue）。
const theme = useThemeStore()
const settings = useSettingsStore()

/** 主题显示名（保持迁移前逐字一致的「经典亮色 / Darcula / GitHub」）。 */
function themeLabel(name) {
  if (name === 'light') return t('welcome.themeLight')
  if (name === 'dark') return t('welcome.themeDark')
  return t('welcome.themeGithub')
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
