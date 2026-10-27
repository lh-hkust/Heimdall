<template>
  <div class="diff-chain">
    <div class="chain-toolbar">
      <el-button size="small" :disabled="!hasPrev" @click="goPrev">◀ 上一文件</el-button>
      <span class="chain-count">{{ currentIndex + 1 }} / {{ total }}</span>
      <el-button size="small" :disabled="!hasNext" @click="goNext">下一文件 ▶</el-button>
    </div>
    <div class="chain-body">
      <slot :diff="currentDiff" :path="currentPath"></slot>
    </div>
  </div>
</template>

<script setup>
import { computed, ref, watch } from 'vue'

const props = defineProps({
  // DiffRequestChain: [{ path, mode, highlight, ... }]
  files: { type: Array, default: () => [] },
  // 当前展示的 diff 列表（与 files 对齐）
  diffs: { type: Array, default: () => [] },
  // 初始索引
  initialIndex: { type: Number, default: 0 },
})
const emit = defineEmits(['navigate', 'load-more'])

const currentIndex = ref(Math.max(0, Math.min(props.initialIndex, Math.max(0, props.files.length - 1))))

const total = computed(() => props.files.length)
const hasPrev = computed(() => currentIndex.value > 0)
const hasNext = computed(() => currentIndex.value < props.files.length - 1)

const currentDiff = computed(() => props.diffs[currentIndex.value] || null)
const currentPath = computed(() => props.files[currentIndex.value]?.path || '')

function goPrev() {
  if (!hasPrev.value) return
  currentIndex.value -= 1
  emit('navigate', currentIndex.value)
}

function goNext() {
  if (!hasNext.value) return
  currentIndex.value += 1
  emit('navigate', currentIndex.value)
  // 懒加载：预加载下一个
  emit('load-more', currentIndex.value + 1)
}

watch(
  () => props.initialIndex,
  function (val) {
    currentIndex.value = Math.max(0, Math.min(val, Math.max(0, props.files.length - 1)))
  }
)
</script>

<style scoped>
.diff-chain { height: 100%; display: flex; flex-direction: column; }
.chain-toolbar { display: flex; align-items: center; gap: 12px; padding: 8px 12px; border-bottom: 1px solid var(--el-border-color-lighter); }
.chain-count { font-size: 12px; color: var(--el-text-color-secondary); }
.chain-body { flex: 1; min-height: 0; }
</style>
