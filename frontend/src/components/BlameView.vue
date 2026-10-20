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
      <!-- Virtual scroll window: spacer 占位总行高，确保 scrollHeight 正确 -->
      <div
        class="blame-spacer"
        :style="{ paddingTop: startIdx * ROW_H + 'px', paddingBottom: (lines.length - endIdx) * ROW_H + 'px' }"
      >
        <div class="blame-row" v-for="line in visibleLines" :key="line.line_number">
          <span class="blame-meta" :style="{ color: colorFor(line.short_hash) }">{{ line.short_hash }}</span>
          <span class="blame-author">{{ line.author }}</span>
          <span class="blame-date">{{ line.relative_date }}</span>
          <span class="blame-num">{{ line.line_number }}</span>
          <span class="blame-content" :title="line.content">{{ line.content }}</span>
        </div>
        <div v-if="loading" class="loading-hint">
          <el-skeleton :rows="3" animated />
        </div>
        <div v-if="hasMore" class="sentinel" ref="sentinel"></div>
      </div>
    </div>
  </div>
</template>

<script setup>
import { computed, onMounted, ref } from 'vue'
import MainAreaHeader from './MainAreaHeader.vue'
import { useUiStore } from '../stores/ui'

const ui = useUiStore()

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

// 提取 start/end 为独立 computed，供模板 spacer 占位使用
const startIdx = computed(() => Math.max(0, Math.floor(scrollTop.value / ROW_H) - 30))
const endIdx = computed(() => Math.min(props.lines.length, startIdx.value + 60 + Math.ceil((scrollContainer.value?.clientHeight || 600) / ROW_H) + 30))
const visibleLines = computed(() => props.lines.slice(startIdx.value, endIdx.value))

function onScroll() {
  scrollTop.value = scrollContainer.value?.scrollTop || 0
}

// Stable color per commit hash.
// 前 5 个从 CSS 主题变量（--el-color-*）动态读取，跟随主题且规避 JS 内硬编码；
// 若变量缺失则回退到 Element Plus 默认语义色。后 3 个为固定补充色。
// 改为函数每次调用时读取，以响应主题切换后 CSS 变量值的变化。
function getPalette() {
  const cs = getComputedStyle(document.documentElement)
  const read = (name, fallback) => {
    const v = cs.getPropertyValue(name).trim()
    return v || fallback
  }
  return [
    read('--el-color-primary', '#409eff'),
    read('--el-color-success', '#67c23a'),
    read('--el-color-warning', '#e6a23c'),
    read('--el-color-danger', '#f56c6c'),
    read('--el-text-color-secondary', '#909399'),
    '#b88230',
    '#7a5cff',
    '#2f9e8f',
  ]
}
function colorFor(hash) {
  void ui.theme // 建立响应式依赖，主题切换时触发重新渲染重新读取调色板
  const palette = getPalette()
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
.empty { height: 100%; display: flex; align-items: center; justify-content: center; color: var(--el-text-color-secondary); }
.blame-body { flex: 1; overflow-y: auto; font-family: 'Cascadia Mono', Consolas, monospace; font-size: 12px; }
.blame-spacer { min-width: max-content; }
.blame-row { display: flex; height: 22px; line-height: 22px; min-width: max-content; }
.blame-meta { width: 70px; flex-shrink: 0; text-align: right; padding-right: 8px; font-family: monospace; }
.blame-author { width: 90px; flex-shrink: 0; color: var(--el-text-color-regular); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.blame-date { width: 70px; flex-shrink: 0; color: var(--el-text-color-secondary); font-size: 11px; }
.blame-num { width: 40px; flex-shrink: 0; text-align: right; color: var(--el-border-color); padding-right: 6px; user-select: none; }
.blame-content { flex: 1; white-space: pre; overflow: hidden; text-overflow: ellipsis; border-left: 1px solid var(--el-border-color-lighter); padding-left: 6px; }
.loading-hint { padding: 8px; }
.sentinel { height: 1px; }
</style>
