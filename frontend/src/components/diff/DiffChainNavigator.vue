<template>
  <div class="diff-chain" data-test="diff-chain-navigator">
    <div class="chain-toolbar">
      <el-button size="small" data-test="chain-prev" :disabled="!hasPrev" @click="goPrev">◀ 上一文件</el-button>
      <span class="chain-count" data-test="chain-count">{{ total ? currentIndex + 1 : 0 }} / {{ total }}</span>
      <el-button size="small" data-test="chain-next" :disabled="!hasNext" @click="goNext">下一文件 ▶</el-button>
      <span v-if="currentPath" class="chain-path" :title="currentPath">{{ currentPath }}</span>
      <span v-if="isPending" class="chain-loading">加载中...</span>
      <span v-else-if="isFailed" class="chain-failed">加载失败</span>
    </div>
    <div class="chain-body">
      <slot :diff="currentDiff" :path="currentPath"></slot>
    </div>
  </div>
</template>

<script setup>
import { computed, ref, watch } from 'vue'

const props = defineProps({
  // DiffRequestChain: [{ path, mode }] —— 链中文件顺序与元信息
  files: { type: Array, default: () => [] },
  // 与 files 一一对齐的 diff 列表；null 表示该文件尚未加载（A19 懒加载）
  diffs: { type: Array, default: () => [] },
  // 与 files 一一对齐的失败标记；true 表示该文件懒加载失败（best-effort）
  failed: { type: Array, default: () => [] },
  // 与 files 一一对齐的已加载标记；true 表示已请求过（可能返回空 diff）
  loaded: { type: Array, default: () => [] },
  // 受控索引：父组件通过 @navigate 回写后应同步到此 prop
  initialIndex: { type: Number, default: 0 },
})
const emit = defineEmits(['navigate', 'load-more'])

function clampIndex(value) {
  const max = Math.max(0, props.files.length - 1)
  if (!Number.isFinite(value)) return 0
  return Math.max(0, Math.min(Math.trunc(value), max))
}

const currentIndex = ref(clampIndex(props.initialIndex))

const total = computed(() => props.files.length)
const hasPrev = computed(() => currentIndex.value > 0)
const hasNext = computed(() => currentIndex.value < props.files.length - 1)

const currentDiff = computed(() => props.diffs[currentIndex.value] || null)
const currentPath = computed(() => props.files[currentIndex.value]?.path || '')
// 懒加载占位：null/undefined 表示该文件尚未加载（与"已加载但无变更"的空 diff 区分）
const isFailed = computed(() => props.failed[currentIndex.value] === true)
const isPending = computed(() => {
  if (isFailed.value) return false
  // 已请求过（即使返回空 diff）不再显示加载中
  if (props.loaded[currentIndex.value] === true) return false
  if (currentIndex.value >= props.diffs.length) return true
  return props.diffs[currentIndex.value] == null
})

function goPrev() {
  if (!hasPrev.value) return
  currentIndex.value -= 1
  emit('navigate', currentIndex.value)
}

function goNext() {
  if (!hasNext.value) return
  currentIndex.value += 1
  emit('navigate', currentIndex.value)
  // A19 懒加载：预加载下一个（越界时由父组件忽略）
  emit('load-more', currentIndex.value + 1)
}

// 父组件回写索引（@navigate → setChainIndex）后同步本地游标
watch(
  () => props.initialIndex,
  function (val) {
    currentIndex.value = clampIndex(val)
  }
)

// 链被替换或文件数变化时，保证游标不越界
watch(
  () => props.files.length,
  function () {
    currentIndex.value = clampIndex(currentIndex.value)
  }
)
</script>

<style scoped>
.diff-chain { height: 100%; display: flex; flex-direction: column; min-height: 0; }
.chain-toolbar { display: flex; align-items: center; gap: 12px; padding: 8px 12px; border-bottom: 1px solid var(--el-border-color-lighter); }
.chain-count { font-size: 12px; color: var(--el-text-color-secondary); }
.chain-path { font-family: monospace; font-size: 12px; color: var(--el-text-color-regular); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
.chain-loading { font-size: 12px; color: var(--el-color-primary); }
.chain-failed { font-size: 12px; color: var(--el-color-danger); }
.chain-body { flex: 1; min-height: 0; }
</style>