<!--
  Copyright (c) 2024 Heimdall Project
  All rights reserved.

  Licensed under the Apache License, Version 2.0 (the "License");
  you may not use this file except in compliance with the License.

  3.3.4-a VcsLog 框架——VcsLogTooltip.vue Hover tooltip

  自定义绝对定位 div（不用 el-tooltip），延迟显示 500ms + 延迟隐藏 200ms。
-->
<template>
  <div v-if="visible" class="vcslog-tooltip" :style="{ left: x + 'px', top: y + 'px' }">
    <div class="vcslog-tooltip-hash">{{ commitHash }}</div>
    <div class="vcslog-tooltip-author">{{ author }} · {{ date }}</div>
    <div class="vcslog-tooltip-subject">{{ subject }}</div>
  </div>
</template>

<script setup>
defineProps({
  visible: { type: Boolean, default: false },
  x: { type: Number, default: 0 },
  y: { type: Number, default: 0 },
  commitHash: { type: String, default: '' },
  author: { type: String, default: '' },
  date: { type: String, default: '' },
  subject: { type: String, default: '' },
})
</script>

<style scoped>
.vcslog-tooltip {
  position: fixed;
  z-index: 3000;
  background: var(--ide-tooltip-bg, #333);
  color: var(--ide-tooltip-text, #fff);
  padding: 6px 10px;
  border-radius: 3px;
  font-size: 11px;
  max-width: 300px;
  pointer-events: none;
}

.vcslog-tooltip-hash {
  font-family: 'Cascadia Mono', 'Consolas', monospace;
  color: var(--ide-tooltip-hash, #4a87d6);
}

.vcslog-tooltip-author {
  margin-top: 2px;
  opacity: 0.8;
}

.vcslog-tooltip-subject {
  margin-top: 4px;
  white-space: pre-wrap;
}
</style>
