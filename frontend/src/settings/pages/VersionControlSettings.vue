<template>
  <div class="settings-page">
    <h3>Version Control — VCS Settings</h3>
    <div class="settings-row">
      <label>Show VCS Log in editor</label>
      <input type="checkbox" v-model="showLogInEditor" />
      <span class="settings-rebased-hint">Rebased setting</span>
    </div>
    <div class="settings-row">
      <label>Auto-fetch on project open</label>
      <input type="checkbox" v-model="autoFetch" />
    </div>
    <div class="settings-row">
      <label>Commit message max length</label>
      <input type="number" v-model="maxCommitLength" min="10" max="500" />
    </div>
  </div>
</template>

<script setup>
import { storeToRefs } from 'pinia'
import { useSettingsStore } from '../../stores/settings'

const settings = useSettingsStore()
const { showLogInEditor, autoFetch, maxCommitLength } = storeToRefs(settings)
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
  min-width: 220px;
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

.settings-rebased-hint {
  font-size: 10px;
  background: var(--ide-fg-secondary);
  color: var(--ide-bg-panel);
  padding: 1px 4px;
  border-radius: 2px;
}
</style>
