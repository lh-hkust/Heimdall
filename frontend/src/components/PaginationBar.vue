<template>
  <div class="pagination-bar">
    <el-button size="small" :disabled="page <= 1" @click="go(page - 1)">上一页</el-button>
    <span class="info">第 {{ page }} / {{ totalPages }} 页（共 {{ total }} 项）</span>
    <el-button size="small" :disabled="page >= totalPages" @click="go(page + 1)">下一页</el-button>
  </div>
</template>

<script setup>
import { computed } from 'vue'

const props = defineProps({
  page: { type: Number, required: true },
  pageSize: { type: Number, default: 100 },
  total: { type: Number, required: true },
})
const emit = defineEmits(['update:page'])

const totalPages = computed(() => Math.max(1, Math.ceil(props.total / props.pageSize)))

function go(p) {
  if (p < 1 || p > totalPages.value) return
  emit('update:page', p)
}
</script>

<style scoped>
.pagination-bar { display: flex; align-items: center; justify-content: center; gap: 8px; padding: 6px 8px; font-size: 12px; color: var(--el-text-color-regular); }
.info { white-space: nowrap; }
</style>
