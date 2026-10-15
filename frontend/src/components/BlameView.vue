<template>
  <div class="blame-view">
    <MainAreaHeader
      :path="path"
      mode="blame"
      :count="`${lines.length} 行`"
      :closable="false"
    >
      <template #actions>
        <el-button size="small" @click="$emit('back-diff')">返回 Diff</el-button>
      </template>
    </MainAreaHeader>

    <div v-if="disabledReason" class="empty">
      <el-empty :description="disabledReason" />
    </div>
    <div v-else class="blame-body" ref="scrollContainer" @scroll.passive="onScroll">
      <div class="blame-row" v-for="line in visibleLines" :key="line.line_number">
        <span class="blame-meta" :style="{ color: colorFor(line.short_hash) }">{{ line.short_hash }}</span>
        <span class="blame-author">{{ line.author }}</span>
        <span class="blame-date">{{ line.relative_date }}</span>
        <span class="blame-num">{{ line.line_number }}</span>
        <span class="blame-content">{{ line.content }}</span>
      </div>
      <div v-if="loading" class="loading-hint">
        <el-skeleton :rows="3" animated />
      </div>
      <div v-if="hasMore" class="sentinel" ref="sentinel"></div>
    </div>
  </div>
</template>

<script setup>
import { computed, onMounted, ref } from 'vue'
import MainAreaHeader from './MainAreaHeader.vue'

const props = defineProps({
  path: { type: String, default: '' },
  lines: { type: Array, default: () => [] },
  hasMore: { type: Boolean, default: false },
  loading: { type: Boolean, default: false },
  disabledReason: { type: String, default: '' },
})
const emit = defineEmits(['load-more', 'back-diff'])

const ROW_H = 22
const scrollContainer = ref(null)
const sentinel = ref(null)
const scrollTop = ref(0)

const visibleLines = computed(() => {
  const start = Math.max(0, Math.floor(scrollTop.value / ROW_H) - 30)
  const end = Math.min(props.lines.length, start + 60 + Math.ceil((scrollContainer.value?.clientHeight || 600) / ROW_H) + 30)
  return props.lines.slice(start, end)
})

function onScroll() {
  scrollTop.value = scrollContainer.value?.scrollTop || 0
}

// Stable color per commit hash.
function colorFor(hash) {
  const palette = ['#409eff', '#67c23a', '#e6a23c', '#f56c6c', '#909399', '#b88230', '#7a5cff', '#2f9e8f']
  let sum = 0
  for (const ch of hash) sum += ch.charCodeAt(0)
  return palette[sum % palette.length]
}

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
.blame-view { height: 100%; display: flex; flex-direction: column; }
.empty { height: 100%; display: flex; align-items: center; justify-content: center; color: #909399; }
.blame-body { flex: 1; overflow-y: auto; font-family: 'Cascadia Mono', Consolas, monospace; font-size: 12px; }
.blame-row { display: flex; height: 22px; line-height: 22px; }
.blame-meta { width: 70px; flex-shrink: 0; text-align: right; padding-right: 8px; font-family: monospace; }
.blame-author { width: 90px; flex-shrink: 0; color: #606266; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.blame-date { width: 70px; flex-shrink: 0; color: #909399; font-size: 11px; }
.blame-num { width: 40px; flex-shrink: 0; text-align: right; color: #c0c4cc; padding-right: 6px; user-select: none; }
.blame-content { flex: 1; white-space: pre; overflow: hidden; text-overflow: ellipsis; border-left: 1px solid #e4e7ed; padding-left: 6px; }
.loading-hint { padding: 8px; }
.sentinel { height: 1px; }
</style>
