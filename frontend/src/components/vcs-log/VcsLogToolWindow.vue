<!--
  Copyright (c) 2024 Heimdall Project
  All rights reserved.

  Licensed under the Apache License, Version 2.0 (the "License");
  you may not use this file except in compliance with the License.

  3.3.4-a VcsLog 框架——工具窗口模式的 Log 容器（A33/A39）

  Setting `Show the log in the editor window`（后端 vcslog_show_in_editor）为 false 时，
  Log 显示在工具窗口而不是编辑器 Tab（对齐 Rebased 行为）。

  R4 P2-6 修复：此前该设置只落盘、生产端零消费方 → 开关不改变 Log 的显示位置
  （A33/A39 语义未实现）。本组件作为工具窗口 `vcs-log` 的内容，读取
  vcsLog store 的 activeLogId 渲染同一个 VcsLogPanel（单一数据路径，对齐 D13）。
-->
<template>
  <div class="vcslog-toolwindow" data-testid="vcslog-toolwindow">
    <VcsLogPanel
      v-if="activeLog"
      :log-id="activeLog.logId"
      :log-project-id="activeLog.projectKey"
      :log-filter="activeLog.filter"
    />
    <div v-else class="vcslog-tw-empty" data-testid="vcslog-toolwindow-hint">
      {{ t('vcsLog.toolwindow.hint') }}
    </div>
  </div>
</template>

<script setup>
import { computed } from 'vue'
import { t } from '../../i18n/index.js'
import { useVcsLogStore } from '../../stores/vcsLog'
import VcsLogPanel from './VcsLogPanel.vue'

const vcsLogStore = useVcsLogStore()

// 当前激活的 Log 状态（openVcsLogTab 在工具窗口模式下直接 setActiveLogTab）
const activeLog = computed(() =>
  vcsLogStore.activeLogId
    ? vcsLogStore.logTabs.get(vcsLogStore.activeLogId) || null
    : null
)
</script>

<style scoped>
.vcslog-toolwindow {
  display: flex;
  flex-direction: column;
  height: 100%;
  overflow: hidden;
}

.vcslog-tw-empty {
  display: flex;
  align-items: center;
  justify-content: center;
  height: 100%;
  color: var(--ide-fg-secondary, #808080);
  font-size: var(--ide-font-size-small, 12px);
}
</style>