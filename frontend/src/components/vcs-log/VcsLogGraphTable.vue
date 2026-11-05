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
  - 真实渲染：节点/边均来自 VisibleGraph 的 node_elements / edge_elements，
    无数据时显示空状态，禁止伪造 commit 数据（R2 P1-5 整改）
  - emits: select-commit / load-more / context-menu / hover / hover-end
-->
<template>
  <div class="vcslog-graph-table" data-testid="vcslog-graph-table">
    <!-- 空仓库空状态（对齐 D18 边界场景 1） -->
    <div v-if="!isLoading && !loadError && visibleNodeCount === 0" class="vcslog-empty" data-testid="vcslog-empty">
      <div class="vcslog-empty-icon">📋</div>
      <div class="vcslog-empty-text">{{ emptyText }}</div>
    </div>

    <!-- 加载中状态 -->
    <div v-else-if="isLoading && visibleNodeCount === 0" class="vcslog-loading" data-testid="vcslog-loading">
      <div class="vcslog-loading-text">{{ t('vcsLog.graph.loading') }}</div>
    </div>

    <!-- 加载错误状态 -->
    <div v-else-if="loadError" class="vcslog-error" data-testid="vcslog-error">
      <div class="vcslog-error-text">{{ loadError }}</div>
      <button class="vcslog-retry-btn" data-testid="vcslog-retry" @click="onRetry">{{ t('common.retry') }}</button>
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
        :style="{ paddingTop: topPad + 'px', paddingBottom: bottomPad + 'px' }"
      >
        <div
          v-for="node in visibleNodes"
          :key="node.hash"
          class="vcslog-graph-row"
          data-testid="vcslog-row"
          :class="{ 'vcslog-current': node.isCurrent, 'vcslog-selected-row': isSelected(node) }"
          :data-selected="isSelected(node) ? 'true' : 'false'"
          @click="onRowClick(node, $event)"
          @contextmenu.prevent="onContextMenu($event, node)"
          @mouseenter="onRowHover($event, node)"
          @mouseleave="onRowLeave"
        >
          <!-- 图表列：SVG 分支线 + 节点圆点 -->
          <div class="vcslog-graph-col" :style="{ width: graphWidth + 'px' }">
            <svg :width="graphWidth" :height="ROW_H" class="vcslog-graph-svg">
              <!-- 分支线（edges）——从 VisibleGraph.edge_elements 按 child_node 匹配当前行 -->
              <line
                v-for="edge in edgesFor(node)"
                :key="edge.key"
                :x1="edge.x1"
                :y1="edge.y1"
                :x2="edge.x2"
                :y2="edge.y2"
                class="vcslog-edge"
                :class="{ 'vcslog-edge-merge': edge.merge }"
                :style="{ '--vcslog-branch-color': branchColor(edge.column) }"
              />
              <!-- 节点圆点（R3 P2-13：按列号 8 色循环着色，对齐后端 GraphColorGetter/RootColorPalette） -->
              <circle
                :cx="nodeX(node.column)"
                :cy="ROW_H / 2"
                :r="NODE_R"
                class="vcslog-node"
                :class="{ 'vcslog-node-current': node.isCurrent }"
                :style="{ '--vcslog-branch-color': branchColor(node.column) }"
              />
            </svg>
          </div>

          <!-- 信息列：hash + message + author + date -->
          <div class="vcslog-info-col">
            <span class="vcslog-hash">{{ node.shortHash }}</span>
            <span class="vcslog-msg">{{ node.message }}</span>
            <!-- author / date 可能缺失（后端未提供），避免渲染悬空分隔符 -->
            <span v-if="node.author || node.relativeDate" class="vcslog-meta">
              {{ [node.author, node.relativeDate].filter(Boolean).join(' · ') }}
            </span>
            <!-- 审计 L-10/A22：签名 commit 行显示徽章（Verified/Unverified/Unknown） -->
            <span
              v-if="node.signature && node.signature !== 'None'"
              class="vcslog-sig-badge"
              :class="'vcslog-sig-' + node.signature.toLowerCase()"
              :title="sigTitle(node.signature)"
              data-testid="vcslog-row-signature"
            >{{ sigBadge(node.signature) }}</span>
            <span v-if="node.isCurrent" class="vcslog-current-chip" data-testid="vcslog-current-chip">{{ t('vcsLog.graph.current') }}</span>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup>
import { computed, ref, watch, onMounted, onBeforeUnmount } from 'vue'
import { t } from '../../i18n/index.js'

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

const emit = defineEmits(['select-commit', 'load-more', 'context-menu', 'hover', 'hover-end', 'selection-change'])

// 固定行高 28px（对齐 IntelliJ 经典 VcsLog A17）
const ROW_H = 28
const GRAPH_W = 80
const COL_W = 14
const NODE_X = 40
const NODE_R = 4

// 虚拟滚动状态
const scrollContainer = ref(null)
const startIdx = ref(0)
const endIdx = ref(50)
const containerHeight = ref(800)

// 节点列坐标（第 0 列固定 40px，每列递增 14px）
function nodeX(column) {
  return NODE_X + (Number(column) || 0) * COL_W
}

// ---- R3 P2-13：8 色循环着色（对齐后端 GraphColorGetter/RootColorPalette，A96）----
// 后端 color.rs 定义 RootColorPalette（10 色 CSS 变量）+ GraphColorGetter（branch head 特殊色），
// 但前端此前零使用 → A96「8 色循环」不可达。此处按节点列号 % 8 分配 CSS 变量，
// 变量未定义时回退到内置 8 色调色板（IntelliJ VcsLog 配色），保证主题缺失也可着色。
const BRANCH_COLOR_COUNT = 8

// 内置回退色板（与 --ide-vcslog-branch-color-0..7 默认值一致）
const FALLBACK_BRANCH_COLORS = [
  '#4a87d6', // 蓝
  '#2ca05a', // 绿
  '#d6a04a', // 橙
  '#a05ad6', // 紫
  '#d65a5a', // 红
  '#2aa0a0', // 青
  '#8a6d3b', // 棕
  '#5a7ad6', // 靛
]

/**
 * 按列号取分支颜色（8 色循环）。
 * 返回 `var(--ide-vcslog-branch-color-N, <fallback>)` 形式，
 * 主题定义了变量时自动响应主题切换（对齐 D29），未定义时用内置回退色。
 *
 * @param {number} column - 节点/边的列号
 * @returns {string} CSS 颜色值
 */
function branchColor(column) {
  const idx = ((Number(column) || 0) % BRANCH_COLOR_COUNT + BRANCH_COLOR_COUNT) % BRANCH_COLOR_COUNT
  return `var(--ide-vcslog-branch-color-${idx}, ${FALLBACK_BRANCH_COLORS[idx]})`
}

// 节点打印元素（真实数据来源：VisibleGraph.node_elements，snake_case 来自后端序列化）
// 无 node_elements（VisibleGraph 未就绪 / 空过滤结果）时返回空数组，由空状态兜底
const nodeElements = computed(() => {
  const elements = props.visibleGraph?.node_elements
  return Array.isArray(elements) ? elements : []
})

// 边打印元素（真实数据来源：VisibleGraph.edge_elements）
const edgeElements = computed(() => {
  const elements = props.visibleGraph?.edge_elements
  return Array.isArray(elements) ? elements : []
})

// 图列宽度随最大列数自适应（至少保留默认宽度，避免多列被裁切）
const graphWidth = computed(() => {
  if (nodeElements.value.length === 0) return GRAPH_W
  let maxColumn = 0
  for (const el of nodeElements.value) {
    const column = Number(el.column) || 0
    if (column > maxColumn) maxColumn = column
  }
  return Math.max(GRAPH_W, NODE_X * 2 + maxColumn * COL_W)
})

// 总节点数
const totalNodes = computed(() => nodeElements.value.length)

// 可见节点数
const visibleNodeCount = computed(() => totalNodes.value)

// spacer 占位（过滤后节点数变少时 startIdx/endIdx 可能越界，需夹紧避免负 padding）
const topPad = computed(() => Math.max(0, Math.min(startIdx.value, totalNodes.value)) * ROW_H)
const bottomPad = computed(() =>
  Math.max(0, totalNodes.value - Math.min(endIdx.value, totalNodes.value)) * ROW_H
)

// 空状态文案：区分「Provider 未就绪」与「无匹配提交」，不伪造数据
const emptyText = computed(() =>
  props.visibleGraph ? t('vcsLog.graph.emptyNoMatch') : t('vcsLog.graph.emptyProvider')
)

// merge commit 集合：出边数 >= 2 的 child_node（node_elements 无 is_merge 字段）
const mergeNodeIds = computed(() => {
  const ids = new Set()
  for (const el of edgeElements.value) {
    if (el.is_merge === true) ids.add(el.child_node)
  }
  return ids
})

/** 审计 L-10/A22：行内签名徽章文案（None 不显示）。 */
function sigBadge(sig) {
  if (sig === 'Verified') return 'GPG ✓'
  if (sig === 'Unverified') return 'GPG ✗'
  return 'GPG ?'
}
function sigTitle(sig) {
  if (sig === 'Verified') return t('vcsLog.graph.sigVerified')
  if (sig === 'Unverified') return t('vcsLog.graph.sigUnverified')
  return t('vcsLog.graph.sigUnknown')
}

// 可见节点列表（虚拟滚动 slice，从 node_elements 读取真实字段）
const visibleNodes = computed(() => {
  return nodeElements.value.slice(startIdx.value, endIdx.value).map((el) => {
    const commitHash = el.commit_hash || ''
    const nodeId = el.node_id
    return {
      nodeId,
      // hash 仅作 v-for :key 与事件载荷（后端未提供 commit_hash 时用 node_id 兜底标识）
      hash: commitHash || `node-${nodeId}`,
      shortHash: (commitHash || `${nodeId}`).slice(0, 7),
      message: el.subject || el.message || '',
      author: el.author || '',
      relativeDate: el.relative_date || '',
      isCurrent: el.is_current_head === true,
      isBranchHead: el.is_branch_head === true,
      isMerge: el.is_merge === true || mergeNodeIds.value.has(nodeId),
      column: Number(el.column) || 0,
      // P2-5 修复：真实父提交列表（后端 NodePrintElement.parents），
      // 原实现不做传递 → commitPayload 里只能硬编码 []，合并徽标恒 false
      parents: Array.isArray(el.parents) ? el.parents : [],
      // 审计 L-10/A22：行内签名状态（后端 %G? 快照，Verified/Unverified/Unknown/None）
      signature: el.signature || null,
    }
  })
})

// 选择集在 graph 变化时剔除不存在项（过滤/刷新后不残留幽灵选中）
watch(
  () => props.visibleGraph,
  () => {
    const existing = new Set(nodeElements.value.map((el) => el.commit_hash || '').filter(Boolean))
    let changed = false
    for (const h of selectedHashes.value) {
      if (!existing.has(h)) {
        selectedHashes.value.delete(h)
        changed = true
      }
    }
    if (changed) {
      selectedHashes.value = new Set(selectedHashes.value)
      emitSelection()
    }
  },
)

// 边按 child_node / parent_node 建索引，避免每行全量遍历
const edgesByChild = computed(() => {
  const index = new Map()
  for (const el of edgeElements.value) {
    const list = index.get(el.child_node)
    if (list) {
      list.push(el)
    } else {
      index.set(el.child_node, [el])
    }
  }
  return index
})

const edgesByParent = computed(() => {
  const index = new Map()
  for (const el of edgeElements.value) {
    const list = index.get(el.parent_node)
    if (list) {
      list.push(el)
    } else {
      index.set(el.parent_node, [el])
    }
  }
  return index
})

// 计算当前行涉及的边（出边向下 + 入边从上方接入），供 SVG line 渲染
// 说明：行高固定 28px，出边画到本行底部、入边从本行顶部画入，构成相邻行连线
function edgesFor(node) {
  if (node.nodeId === undefined || node.nodeId === null) return []
  const edges = []

  const outgoing = edgesByChild.value.get(node.nodeId) || []
  for (let i = 0; i < outgoing.length; i++) {
    const el = outgoing[i]
    edges.push({
      key: `out-${el.child_node}-${el.parent_node}-${i}`,
      x1: nodeX(el.child_column),
      y1: ROW_H / 2,
      x2: nodeX(el.parent_column),
      y2: ROW_H,
      merge: el.is_merge === true,
      // 边颜色按所属列取色（出边跟随父节点列，R3 P2-13）
      column: Number(el.parent_column) || 0,
    })
  }

  const incoming = edgesByParent.value.get(node.nodeId) || []
  for (let i = 0; i < incoming.length; i++) {
    const el = incoming[i]
    edges.push({
      key: `in-${el.child_node}-${el.parent_node}-${i}`,
      x1: nodeX(el.parent_column),
      y1: 0,
      x2: nodeX(node.column),
      y2: ROW_H / 2,
      merge: el.is_merge === true,
      // 入边跟随本行节点列（R3 P2-13）
      column: Number(node.column) || 0,
    })
  }

  return edges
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

// 选中载荷统一为 commit 对象（与 CommitHistory 的 select 事件载荷对齐）。
// 之前 emit 裸 hash 字符串，而消费方 handleCommitSelect 期望对象 → 提交详情抽屉
// 拿到字符串后所有字段为空。这里同时给出 camelCase 与后端 snake_case 字段，
// 便于 CommitDetailDrawer（读 relative_date/parents）直接消费。
function commitPayload(node) {
  return {
    hash: node.hash,
    shortHash: node.shortHash,
    short_hash: node.shortHash,
    message: node.message,
    author: node.author,
    relativeDate: node.relativeDate,
    relative_date: node.relativeDate,
    // P2-5 修复：真实父 commit 列表（原为硬编码 []，导致详情面板父提交行恒空、
    // merge 徽标恒 false）
    parents: node.parents || [],
    isCurrent: node.isCurrent,
  }
}

// ---- 3.4.14：多选（Ctrl/Cmd 切换、Shift 连选），顺序按 Log 旧→新 ----
const selectedHashes = ref(new Set())
const anchorHash = ref('')

function nodeIndex(hash) {
  return nodeElements.value.findIndex((el) => (el.commit_hash || '') === hash)
}

function isSelected(node) {
  return selectedHashes.value.has(node.hash)
}

function orderedSelection() {
  const entries = [...selectedHashes.value]
    .map((hash) => ({ hash, idx: nodeIndex(hash) }))
    .filter((e) => e.idx >= 0)
    .sort((a, b) => b.idx - a.idx)
  return entries.map((e) => e.hash)
}

function emitSelection() {
  emit('selection-change', orderedSelection())
}

function selectOnly(hash) {
  selectedHashes.value = new Set([hash])
  anchorHash.value = hash
  emitSelection()
}

// 行点击
function onRowClick(node, event = {}) {
  if (event.ctrlKey || event.metaKey) {
    const next = new Set(selectedHashes.value)
    if (next.has(node.hash)) next.delete(node.hash)
    else next.add(node.hash)
    selectedHashes.value = next
    anchorHash.value = node.hash
    emitSelection()
  } else if (event.shiftKey && anchorHash.value) {
    const from = nodeIndex(anchorHash.value)
    const to = nodeIndex(node.hash)
    if (from >= 0 && to >= 0) {
      const lo = Math.min(from, to)
      const hi = Math.max(from, to)
      const next = new Set(selectedHashes.value)
      for (let i = lo; i <= hi; i++) {
        const el = nodeElements.value[i]
        const h = el.commit_hash || ''
        if (h) next.add(h)
      }
      selectedHashes.value = next
      emitSelection()
    }
  } else {
    selectOnly(node.hash)
  }
  emit('select-commit', commitPayload(node))
}

// 右键：未选中的行先单选；随后携带多选 hashes
function selectedForContext(node) {
  if (!selectedHashes.value.has(node.hash)) selectOnly(node.hash)
  return orderedSelection()
}

// 右键菜单：选中 commit 并交由 VcsLogPanel 弹出 VcsLogContextMenu
function onContextMenu(event, node) {
  emit('select-commit', commitPayload(node))
  const hashes = selectedForContext(node)
  emit('context-menu', {
    x: event.clientX,
    y: event.clientY,
    hash: node.hash,
    isMerge: node.isMerge,
    hashes,
  })
}

// hover：交由 VcsLogPanel 延迟显示 VcsLogTooltip
function onRowHover(event, node) {
  emit('hover', {
    x: event.clientX,
    y: event.clientY,
    hash: node.hash,
    author: node.author,
    date: node.relativeDate,
    subject: node.message,
  })
}

// 离开行：关闭 tooltip
function onRowLeave() {
  emit('hover-end')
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

// 数据到达时重算可视窗口（首屏为空态时 scrollContainer 不存在，需在数据到位后补算）
watch(totalNodes, function (count) {
  if (count === 0) {
    startIdx.value = 0
    endIdx.value = 50
    return
  }
  // 过滤后节点数可能变少，夹紧 startIdx 避免 slice 越界导致整表空白
  if (startIdx.value > count - 1) {
    startIdx.value = 0
    if (scrollContainer.value) scrollContainer.value.scrollTop = 0
  }
  if (scrollContainer.value) {
    containerHeight.value = scrollContainer.value.clientHeight
  }
  endIdx.value = Math.min(
    startIdx.value + Math.ceil(containerHeight.value / ROW_H) + 20,
    count
  )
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

.vcslog-graph-row.vcslog-selected-row {
  background: var(--ide-accent-bg, #e6f3ff);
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

/* 分支线着色（R3 P2-13）：--vcslog-branch-color 由 template 按列号 8 色循环注入 */
.vcslog-edge {
  stroke: var(--vcslog-branch-color, var(--ide-vcslog-edge, #999));
  stroke-width: 1.5px;
}

.vcslog-edge-merge {
  stroke: var(--vcslog-branch-color, var(--ide-vcslog-merge-edge, #666));
  stroke-width: 2px;
}

/* 节点圆点着色（R3 P2-13）：8 色循环，当前 HEAD 保持 accent 高亮 */
.vcslog-node {
  fill: var(--vcslog-branch-color, var(--ide-vcslog-node, #4a87d6));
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

/* 审计 L-10/A22：commit 行内签名徽章 */
.vcslog-sig-badge {
  font-size: 10px;
  line-height: 14px;
  padding: 0 4px;
  margin-left: 6px;
  border-radius: 3px;
  border: 1px solid var(--ide-border, #444);
  color: var(--ide-text-secondary, #aaa);
  flex-shrink: 0;
  white-space: nowrap;
}
.vcslog-sig-verified {
  color: #4caf50;
  border-color: #4caf50;
}
.vcslog-sig-unverified {
  color: #e6a23c;
  border-color: #e6a23c;
}
.vcslog-sig-unknown {
  color: var(--ide-text-secondary, #999);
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
