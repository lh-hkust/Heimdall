<!--
  Copyright (c) 2024 Heimdall Project
  All rights reserved.

  Licensed under the Apache License, Version 2.0 (the "License");
  you may not use this file except in compliance with the License.

  3.3.4-a VcsLog 框架——VcsLogPanel.vue 主面板

  组合 VcsLogGraphTable + VcsLogFilterBar + VcsLogDetailPanel。

  关键决策（对齐 D5 决策）：
  - props: { logId, logProjectId, logFilter }（不传整个 tab 对象）
  - emits: ['close', 'activate', 'filter-change', 'refresh']
  - CSS 变量用 var(--ide-*)（ui-framework variables.css），禁用 var(--el-*)
  - 选择器用 vcslog- 前缀（避免与旧 LogGraph.vue 冲突）

  接入 ui-framework 成果（对齐 D11 决策）：
  - IntelliJ 经典 UI 风格（A17）：行高 28px、节点圆点 r=4、分支线粗细 1.5px
  - CSS 变量复用：--ide-bg、--ide-border、--ide-accent 等
  - 主题切换用 CSS 变量自动响应（对齐 D29 决策）
-->
<template>
  <div class="vcslog-panel">
    <!-- 过滤栏 -->
    <VcsLogFilterBar
      :filter="currentFilter"
      @filter-change="onFilterChange"
    />

    <!-- 主内容区：图表 + 详情面板 -->
    <div class="vcslog-content">
      <!-- 图表区 -->
      <div class="vcslog-graph-area">
        <VcsLogGraphTable
          :log-id="logId"
          :visible-graph="visibleGraph"
          :is-loading="isLoading"
          :load-error="loadError"
          @select-commit="onSelectCommit"
          @load-more="onLoadMore"
        />
      </div>

      <!-- 详情面板 -->
      <div class="vcslog-detail-area">
        <VcsLogDetailPanel
          :commit-hash="selectedCommitHash"
          :project-id="logProjectId"
        />
      </div>
    </div>
  </div>
</template>

<script setup>
import { computed, ref, watch } from 'vue'
import { useVcsLogStore } from '../../stores/vcsLog'
import VcsLogGraphTable from './VcsLogGraphTable.vue'
import VcsLogFilterBar from './VcsLogFilterBar.vue'
import VcsLogDetailPanel from './VcsLogDetailPanel.vue'

const props = defineProps({
  /** Log Tab 的 UUID（不传整个 tab 对象，对齐 D5 决策） */
  logId: {
    type: String,
    required: true,
  },
  /** 项目 ID（用于 API 调用） */
  logProjectId: {
    type: String,
    required: true,
  },
  /** VcsLogFilter 快照（初始过滤条件） */
  logFilter: {
    type: Object,
    default: null,
  },
})

// emit 事件名用 kebab-case（前端规范）
const emit = defineEmits(['close', 'activate', 'filter-change', 'refresh'])

const vcsLogStore = useVcsLogStore()

// 当前过滤条件（从 store 读取，fallback 到 props.logFilter）
const currentFilter = computed(
  () => vcsLogStore.logTabs.get(props.logId)?.filter || props.logFilter || defaultFilter()
)

// VisibleGraph（从 store 读取）
const visibleGraph = computed(
  () => vcsLogStore.logTabs.get(props.logId)?.visibleGraph || null
)

// 加载状态
const isLoading = computed(
  () => vcsLogStore.logTabs.get(props.logId)?.isLoading || false
)

// 加载错误
const loadError = computed(
  () => vcsLogStore.logTabs.get(props.logId)?.loadError || null
)

// 选中的 commit hash
const selectedCommitHash = ref(null)

// 默认过滤条件
function defaultFilter() {
  return {
    branch: [],
    author: [],
    date_after: null,
    date_before: null,
    text: null,
    structure: [],
    parent: null,
    range: null,
    hash: [],
  }
}

// 过滤变更处理
function onFilterChange(newFilter) {
  vcsLogStore.setFilter(props.logId, newFilter)
  emit('filter-change', props.logId, newFilter)
}

// 选中 commit 处理
function onSelectCommit(commitHash) {
  selectedCommitHash.value = commitHash
  vcsLogStore.setSelectedCommit(props.logId, commitHash)
}

// 加载更多
function onLoadMore() {
  emit('refresh', props.logId)
}

// 监听 logFilter 变化，初始化 store 中的 filter
watch(
  () => props.logFilter,
  function (newFilter) {
    if (newFilter && !vcsLogStore.logTabs.get(props.logId)?.filter) {
      vcsLogStore.setFilter(props.logId, newFilter)
    }
  },
  { immediate: true }
)
</script>

<style scoped>
/* VcsLogPanel 主面板样式——IntelliJ 经典 UI 风格（A17） */
.vcslog-panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  background: var(--ide-bg, #f5f5f5);
  color: var(--ide-text, #333);
  font-family: 'Cascadia Mono', 'Consolas', monospace;
  font-size: 13px;
}

.vcslog-content {
  display: flex;
  flex: 1;
  overflow: hidden;
}

.vcslog-graph-area {
  flex: 1;
  overflow: hidden;
  border-right: 1px solid var(--ide-border, #d1d5d9);
}

.vcslog-detail-area {
  width: 400px;
  overflow: auto;
  background: var(--ide-bg, #fff);
}
</style>
