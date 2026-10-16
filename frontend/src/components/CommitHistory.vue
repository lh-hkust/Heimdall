<template>
  <div class="commit-history">
    <div v-for="c in commits" :key="c.hash" class="commit-row">
      <span class="hash">{{ c.short_hash }}</span>
      <span class="msg">{{ c.message }}</span>
      <span class="meta">{{ c.author }} · {{ c.relative_date }}</span>
    </div>
    <div v-if="hasMore" class="more">
      <el-button size="small" text @click="$emit('load-more')">加载更多</el-button>
    </div>
    <el-empty v-if="!commits.length" description="暂无提交" :image-size="40" />
  </div>
</template>

<script setup>
defineProps({
  commits: { type: Array, default: () => [] },
  hasMore: { type: Boolean, default: false },
})
defineEmits(['load-more'])
</script>

<style scoped>
.commit-row { display: flex; gap: 8px; padding: 6px 8px; border-bottom: 1px solid var(--el-border-color-lighter); align-items: baseline; }
.hash { font-family: monospace; color: var(--el-color-primary); flex-shrink: 0; }
.msg { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.meta { color: var(--el-text-color-secondary); font-size: 12px; flex-shrink: 0; }
.more { text-align: center; padding: 4px; }
</style>
