<template>
  <div class="settings-page">
    <h3>Editor — General</h3>
    <div class="settings-row">
      <label>Font size</label>
      <input type="number" v-model="fontSize" min="8" max="32" />
    </div>
    <div class="settings-row">
      <label>Show line numbers</label>
      <input type="checkbox" v-model="lineNumbers" />
    </div>
    <div class="settings-row">
      <label>Soft wrap</label>
      <input type="checkbox" v-model="softWrap" />
    </div>
  </div>
</template>

<script setup>
import { ref } from 'vue'

const fontSize = ref(13)
const lineNumbers = ref(true)
const softWrap = ref(false)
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
