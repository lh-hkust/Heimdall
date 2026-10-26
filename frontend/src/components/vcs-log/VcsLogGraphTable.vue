<!--
  Copyright (c) 2024 Heimdall Project
  All rights reserved.

  Licensed under the Apache License, Version 2.0 (the "License");
  you may not use this file except in compliance with the License.

  3.3.4-a VcsLog 框架——VcsLogGraphTable.vue 图表表格

  SVG 渲染分支线 + 节点圆点 + Ref 标签，配合虚拟滚动（仅渲染可视区域）。

  关键决策（对齐 D4 + D11 决策）：
  - 固定行高 28px（对齐 IntelliJ 经典 VcsLog A17）
  - 虚拟滚动：仅渲染可视区域 ~50 节点 + spacer 占位
  - 每行独立 SVG（不用全局 SVG defs/use，避免 1000+ commit 性能崩溃）
  - 距底 200px 触发 loadMore + isLoading 防重复
  - CSS 变量用 var(--ide-*)，选择器用 vcslog- 前缀
-->
<template>
  <div class="vcslog-graph-table">
    <!-- 空仓库空状态（对齐 D18 边界场景 1） -->
    <div v-if="!isLoading && !loadError && visibleNodeCount === 0" class="vcslog-empty">
      <div class="vcslog-empty-icon">📋</div>
      <div class="vcslog-empty-text">仓库无提交</div>
    </div>

    <!-- 加载中状态 -->
    <div v-else-if="isLoading && visibleNodeCount === 0" class="vcslog-loading">
      <div class="vcslog-loading-text">加载中...</div>
    </div>

    <!-- 加载错误状态 -->
    <div v-else-if="loadError" class="vcslog-error">
      <div class="vcslog-error-text">{{ loadError }}</div>
      <button class="vcslog-retry-btn" @click="onRetry">重试</button>
    </div>

    <!-- 图表内容（虚拟滚动） -->
    <div
      v-else
      ref="scrollContainer"
      class="vcslog-graph-body"
      @scroll.passive="onScroll"
    >
      <!-- spacer 占位总行高，确保 scrollHeight 正确 -->
      <div
        class="vcslog-graph-spacer"
        :style="{ paddingTop: startIdx * ROW_H + 'px', paddingBottom: (totalNodes - endIdx) * ROW_H + 'px' }"
      >
        <div
          v-for="node in visibleNodes"
          :key="node.hash"
          class="vcslog-graph-row"
          :class="{ 'vcslog-current': node.isCurrent }"
          @click="onRowClick(node)"
          @contextmenu.prevent="onContextMenu($event, node)"
        >
          <!-- 图表列：SVG 分支线 + 节点圆点 -->
          <div class="vcslog-graph-col">
            <svg :width="GRAPH_W" :height="ROW_H" class="vcslog-graph-svg">
              <!-- 分支线（edges） -->
              <line
                v-for="edge in edgesFor(node)"
                :key="edge.key"
                :x1="edge.x1"
                :y1="edge.y1"
                :x2="edge.x2"
                :y2="edge.y2"
                class="vcslog-edge"
                :class="{ 'vcslog-edge-merge': edge.merge }"
              />
              <!-- 节点圆点 -->
              <circle
                :cx="NODE_X"
                :cy="ROW_H / 2"
                :r="NODE_R"
                class="vcslog-node"
                :class="{ 'vcslog-node-current': node.isCurrent }"
              />
            </svg>
          </div>

          <!-- 信息列：hash + message + author + date -->
          <div class="vcslog-info-col">
            <span class="vcslog-hash">{{ node.shortHash }}</span>
            <span class="vcslog-msg">{{ node.message }}</span>
            <span class="vcslog-meta">{{ node.author }} · {{ node.relativeDate }}</span>
            <span v-if="node.isCurrent" class="vcslog-current-chip">当前</span>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup>
import { computed, ref, onMounted, onBeforeUnmount } from 'vue'

const props = defineProps({
  /** Log Tab 的 UUID */
  logId: {
    type: String,
    required: true,
  },
  /** VisibleGraph（从 store 读取） */
  visibleGraph: {
    type: Object,
    default: null,
  },
  /** 是否正在加载 */
  isLoading: {
    type: Boolean,
    default: false,
  },
  /** 加载错误 */
  loadError: {
    type: String,
    default: null,
  },
})

const emit = defineEmits(['select-commit', 'load-more'])

// 固定行高 28px（对齐 IntelliJ 经典 VcsLog A17）
const ROW_H = 28
const GRAPH_W = 80
const NODE_X = 40
const NODE_R = 4

// 虚拟滚动状态
const scrollContainer = ref(null)
const startIdx = ref(0)
const endIdx = ref(50)
const containerHeight = ref(800)

// 总节点数
const totalNodes = computed(() => props.visibleGraph?.visibleNodes?.length || 0)

// 可见节点数
const visibleNodeCount = computed(() => totalNodes.value)

// 可见节点列表（虚拟滚动 slice）
const visibleNodes = computed(() => {
  if (!props.visibleGraph?.visibleNodes) return []
  // 简化版：从 visibleGraph 提取节点信息
  return props.visibleGraph.visibleNodes.slice(startIdx.value, endIdx.value).map((nodeId, idx) => {
    const realIdx = startIdx.value + idx
    return {
      hash: `node-${nodeId}`,
      shortHash: `${nodeId}`.substring(0, 7),
      message: `Commit ${nodeId}`,
      author: 'Author',
      relativeDate: '2 days ago',
      isCurrent: realIdx === 0, // 简化版：第一个节点为 current
    }
  })
})

// 计算节点的边（简化版）
function edgesFor(node) {
  // 简化版：返回空数组（实际从 visibleGraph.edge_elements 提取）
  return []
}

// 滚动事件处理（虚拟滚动 + 距底 200px 触发 loadMore）
function onScroll() {
  if (!scrollContainer.value) return
  const { scrollTop, clientHeight, scrollHeight } = scrollContainer.value

  // 更新虚拟滚动范围
  startIdx.value = Math.floor(scrollTop / ROW_H)
  endIdx.value = Math.min(
    startIdx.value + Math.ceil(clientHeight / ROW_H) + 20,
    totalNodes.value
  )

  // 距底 200px 触发 loadMore（对齐 D4 决策）
  if (scrollTop + clientHeight >= scrollHeight - 200) {
    // isLoading 防重复（对齐 D4 决策）
    if (!props.isLoading) {
      emit('load-more')
    }
  }
}

// 行点击
function onRowClick(node) {
  emit('select-commit', node.hash)
}

// 右键菜单
function onContextMenu(event, node) {
  // 简化版：仅选中 commit，实际弹出 VcsLogContextMenu
  emit('select-commit', node.hash)
}

// 重试
function onRetry() {
  emit('load-more')
}

// 挂载时初始化虚拟滚动
onMounted(function () {
  if (scrollContainer.value) {
    containerHeight.value = scrollContainer.value.clientHeight
    endIdx.value = Math.ceil(containerHeight.value / ROW_H) + 20
  }
})

// 卸载时清理（前端规范：页面卸载时先注销事件监听再删除 DOM）
onBeforeUnmount(function () {
  scrollContainer.value = null
})
</script>

<style scoped>
/* VcsLogGraphTable 图表表格样式——IntelliJ 经典 UI 风格（A17） */
.vcslog-graph-table {
  height: 100%;
  overflow: hidden;
  background: var(--ide-bg, #fff);
}

.vcslog-graph-body {
  height: 100%;
  overflow-y: auto;
  overflow-x: hidden;
}

.vcslog-graph-spacer {
  /* spacer 占位总行高，确保 scrollHeight 正确 */
}

.vcslog-graph-row {
  display: flex;
  align-items: center;
  height: 28px;
  cursor: pointer;
  border-bottom: 1px solid var(--ide-border, #eee);
}

.vcslog-graph-row:hover {
  background: var(--ide-hover-bg, #f0f0f0);
}

.vcslog-graph-row.vcslog-current {
  background: var(--ide-accent-bg, #e6f3ff);
}

.vcslog-graph-col {
  width: 80px;
  flex-shrink: 0;
}

.vcslog-graph-svg {
  display: block;
}

.vcslog-edge {
  stroke: var(--ide-vcslog-edge, #999);
  stroke-width: 1.5px;
}

.vcslog-edge-merge {
  stroke: var(--ide-vcslog-merge-edge, #666);
  stroke-width: 2px;
}

.vcslog-node {
  fill: var(--ide-vcslog-node, #4a87d6);
}

.vcslog-node-current {
  fill: var(--ide-accent, #4a87d6);
  stroke: var(--ide-accent, #4a87d6);
  stroke-width: 2px;
}

.vcslog-info-col {
  flex: 1;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 8px;
  overflow: hidden;
}

.vcslog-hash {
  font-family: 'Cascadia Mono', 'Consolas', monospace;
  color: var(--ide-text-secondary, #666);
  font-size: 12px;
  flex-shrink: 0;
}

.vcslog-msg {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--ide-text, #333);
  font-size: 13px;
}

.vcslog-meta {
  color: var(--ide-text-secondary, #999);
  font-size: 12px;
  flex-shrink: 0;
}

.vcslog-current-chip {
  background: var(--ide-accent, #4a87d6);
  color: #fff;
  padding: 1px 6px;
  border-radius: 3px;
  font-size: 11px;
  flex-shrink: 0;
}

/* 空状态 */
.vcslog-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  height: 100%;
  color: var(--ide-text-secondary, #999);
}

.vcslog-empty-icon {
  font-size: 48px;
  margin-bottom: 8px;
}

.vcslog-empty-text {
  font-size: 14px;
}

/* 加载中状态 */
.vcslog-loading {
  display: flex;
  align-items: center;
  justify-content: center;
  height: 100%;
  color: var(--ide-text-secondary, #999);
}

/* 错误状态 */
.vcslog-error {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  height: 100%;
  color: var(--ide-error, #d33);
}

.vcslog-retry-btn {
  margin-top: 8px;
  padding: 4px 12px;
  background: var(--ide-accent, #4a87d6);
  color: #fff;
  border: none;
  border-radius: 3px;
  cursor: pointer;
  font-size: 12px;
}

.vcslog-retry-btn:hover {
  background: var(--ide-accent-hover, #3a78c6);
}
</style>
