<template>
  <div class="settings-page">
    <h3>{{ t('settings.editor.title') }}</h3>
    <div class="settings-row">
      <label>{{ t('settings.editor.fontSize') }}</label>
      <input type="number" v-model="fontSize" min="8" max="32" />
    </div>
    <div class="settings-row">
      <label>{{ t('settings.editor.lineNumbers') }}</label>
      <input type="checkbox" v-model="lineNumbers" />
    </div>
    <div class="settings-row">
      <label>{{ t('settings.editor.softWrap') }}</label>
      <input type="checkbox" v-model="softWrap" />
    </div>
  </div>
</template>

<script setup>
import { storeToRefs } from 'pinia'
import { useSettingsStore } from '../../stores/settings'
import { t } from '../../i18n/index.js'

const settings = useSettingsStore()
const { fontSize, lineNumbers, softWrap } = storeToRefs(settings)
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

.settings-row input[type="number"] {
  width: 60px;
  padding: 2px 4px;
  border: 1px solid var(--ide-border);
  background: var(--ide-bg-input);
  color: var(--ide-fg);
}

.settings-row input[type="checkbox"] {
  cursor: pointer;
}
</style>
