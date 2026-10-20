<template>
  <div class="log-graph">
    <MainAreaHeader
      mode="graph"
      :count="`${nodes.length} 个提交`"
      :closable="false"
    >
      <template #actions>
        <el-button size="small" @click="$emit('back-list')">返回列表</el-button>
        <el-button size="small" text :loading="loading" @click="loadMore">加载更多</el-button>
      </template>
    </MainAreaHeader>

    <div v-if="!nodes.length && !loading" class="empty">
      <el-empty description="仓库无提交" />
    </div>
    <div v-else class="graph-body" ref="scrollContainer" @scroll.passive="onScroll">
      <!-- Virtual scroll window: spacer 占位总行高，确保 scrollHeight 正确 -->
      <div
        class="graph-spacer"
        :style="{ paddingTop: startIdx * ROW_H + 'px', paddingBottom: (nodes.length - endIdx) * ROW_H + 'px' }"
      >
        <div
          class="graph-row"
          :class="{ current: node.is_current }"
          v-for="node in visibleNodes"
          :key="node.hash"
          @click="onRowClick(node)"
        >
          <div class="graph-col">
            <svg :width="GRAPH_W" :height="ROW_H" class="graph-svg">
              <!-- Edges from %P parents -->
              <line
                v-for="e in edgesFor(node)"
                :key="e.key"
                :x1="e.x1" :y1="e.y1" :x2="e.x2" :y2="e.y2"
                class="edge" :class="{ 'edge-merge': e.merge }"
              />
              <circle :cx="NODE_X" :cy="ROW_H / 2" r="4" class="node" :class="{ 'node-current': node.is_current }" />
            </svg>
          </div>
          <div class="info-col">
            <span class="hash">{{ node.short_hash }}</span>
            <span class="msg">{{ node.message }}</span>
            <span class="meta">{{ node.author }} · {{ node.relative_date }}</span>
            <el-tag v-if="node.is_current" size="small" type="success" class="current-chip">当前</el-tag>
          </div>
        </div>
        <div v-if="hasMore" class="sentinel" ref="sentinel"></div>
      </div>
    </div>

    <el-drawer v-model="detailVisible" size="420px" :title="selected?.short_hash">
      <template v-if="selected">
        <p><b>提交:</b> {{ selected.hash }}</p>
        <p><b>作者:</b> {{ selected.author }}</p>
        <p><b>时间:</b> {{ selected.relative_date }}</p>
        <p><b>父提交:</b> {{ selected.parents.join(', ') || '（无）' }}</p>
        <el-divider />
        <p class="detail-msg">{{ selected.message }}</p>
      </template>
    </el-drawer>
  </div>
</template>

<script setup>
import { computed, onMounted, ref } from 'vue'
import MainAreaHeader from './MainAreaHeader.vue'

const props = defineProps({
  nodes: { type: Array, default: () => [] },
  hasMore: { type: Boolean, default: false },
  loading: { type: Boolean, default: false },
})
const emit = defineEmits(['load-more', 'back-list'])

const GRAPH_W = 160
const ROW_H = 26
const NODE_X = 30

const scrollContainer = ref(null)
const sentinel = ref(null)
const scrollTop = ref(0)
const detailVisible = ref(false)
const selected = ref(null)

// 提取 start/end 为独立 computed，供模板 spacer 占位使用
const startIdx = computed(() => Math.max(0, Math.floor(scrollTop.value / ROW_H) - 20))
const endIdx = computed(() => Math.min(props.nodes.length, startIdx.value + 40 + Math.ceil((scrollContainer.value?.clientHeight || 600) / ROW_H) + 20))
const visibleNodes = computed(() => props.nodes.slice(startIdx.value, endIdx.value))

function onScroll() {
  scrollTop.value = scrollContainer.value?.scrollTop || 0
}

// Edges: connect each node to its parents. Since we render top-down and the
// parents appear above in history order (parents are older), draw a vertical
// line from this node up to the parent row (if the parent is loaded).
function edgesFor(node) {
  const edges = []
  const idx = props.nodes.findIndex((n) => n.hash === node.hash)
  if (idx < 0) return edges
  const y = ROW_H / 2
  for (const p of node.parents) {
    const pIdx = props.nodes.findIndex((n) => n.hash === p)
    if (pIdx >= 0 && pIdx < idx) {
      const pY = ((pIdx - Math.floor(scrollTop.value / ROW_H)) * ROW_H) + ROW_H / 2
      edges.push({
        key: `${node.hash}-${p}`,
        x1: NODE_X, y1: y, x2: NODE_X, y2: pY,
        merge: node.parents.length > 1,
      })
    }
  }
  return edges
}

function loadMore() {
  emit('load-more')
}

// 点击节点：内部打开详情抽屉（不向上冒泡 select-node，避免与抽屉产生双重弹窗）
function onRowClick(node) {
  selected.value = node
  detailVisible.value = true
}

// IntersectionObserver for auto-loading more on scroll to bottom.
onMounted(() => {
  if (typeof IntersectionObserver === 'undefined') return
  const obs = new IntersectionObserver((entries) => {
    if (entries[0]?.isIntersecting && props.hasMore && !props.loading) {
      emit('load-more')
    }
  })
  if (sentinel.value) obs.observe(sentinel.value)
})
</script>

<style scoped>
.log-graph { height: 100%; display: flex; flex-direction: column; }
.empty { height: 100%; display: flex; align-items: center; justify-content: center; color: var(--el-text-color-secondary); }
.graph-body { flex: 1; overflow-y: auto; }
.graph-spacer { min-width: max-content; }
.graph-row { display: flex; height: 26px; line-height: 26px; cursor: pointer; min-width: max-content; }
.graph-row:hover { background: var(--el-fill-color-light); }
.graph-row.current { box-shadow: inset 3px 0 0 var(--el-color-success); background: var(--el-color-success-light-9); }
.graph-col { width: 160px; flex-shrink: 0; position: relative; }
.graph-svg { display: block; }
.node { fill: var(--el-color-primary); }
.node-current { fill: var(--el-color-success); }
.edge { stroke: var(--el-border-color); stroke-width: 1.5; }
.edge-merge { stroke: var(--el-color-warning); stroke-width: 2; }
.info-col { flex: 1; display: flex; align-items: center; gap: 8px; min-width: 0; overflow: hidden; }
.hash { font-family: monospace; color: var(--el-color-primary); flex-shrink: 0; }
.msg { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.meta { color: var(--el-text-color-secondary); font-size: 12px; flex-shrink: 0; }
.current-chip { flex-shrink: 0; }
.sentinel { height: 1px; }
.detail-msg { white-space: pre-wrap; }
</style>
