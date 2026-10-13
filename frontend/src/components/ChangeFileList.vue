<template>
  <div class="change-list">
    <div class="group">
      <div class="group-title">
        <span>已暂存 ({{ staged.length }})</span>
        <el-button v-if="staged.length" size="small" text @click="$emit('unstage-all')">全部取消暂存</el-button>
      </div>
      <el-checkbox-group v-model="selectedStaged" @change="emit('selection', { staged: selectedStaged, unstaged: selectedUnstaged })">
        <div v-for="f in staged" :key="f.path" class="file-row" @click="$emit('open-file', f.path, 'staged')">
          <el-checkbox :value="f.path" @click.stop>
            <span :class="statusClass(f)">{{ statusIcon(f) }} {{ f.path }}</span>
          </el-checkbox>
        </div>
      </el-checkbox-group>
      <el-empty v-if="!staged.length" description="暂存区为空" :image-size="40" />
    </div>

    <div class="group">
      <div class="group-title">
        <span>已修改 ({{ unstaged.length }})</span>
        <el-button v-if="unstaged.length" size="small" text @click="$emit('stage-all')">全部暂存</el-button>
      </div>
      <el-checkbox-group v-model="selectedUnstaged" @change="emit('selection', { staged: selectedStaged, unstaged: selectedUnstaged })">
        <div v-for="f in unstaged" :key="f.path" class="file-row" @click="$emit('open-file', f.path, 'unstaged')">
          <el-checkbox :value="f.path" @click.stop>
            <span :class="statusClass(f)">{{ statusIcon(f) }} {{ f.path }}</span>
          </el-checkbox>
        </div>
      </el-checkbox-group>
      <el-empty v-if="!unstaged.length" description="无已修改文件" :image-size="40" />
    </div>

    <div class="group">
      <div class="group-title"><span>未跟踪 ({{ untracked.length }})</span></div>
      <el-checkbox-group v-model="selectedUntracked" @change="emit('selection', { staged: selectedStaged, unstaged: selectedUnstaged, untracked: selectedUntracked })">
        <div v-for="f in untracked" :key="f.path" class="file-row" @click="$emit('open-file', f.path, 'untracked')">
          <el-checkbox :value="f.path" @click.stop>
            <span class="untracked">{{ statusIcon(f) }} {{ f.path }}</span>
          </el-checkbox>
        </div>
      </el-checkbox-group>
      <el-empty v-if="!untracked.length" description="无未跟踪文件" :image-size="40" />
    </div>

    <div v-if="conflicted.length" class="group">
      <div class="group-title"><span>冲突 ({{ conflicted.length }})</span></div>
      <div v-for="f in conflicted" :key="f.path" class="file-row conflict">
        <span>⚠️ {{ f.path }}</span>
      </div>
    </div>
  </div>
</template>

<script setup>
import { ref, watch } from 'vue'

const props = defineProps({
  staged: { type: Array, default: () => [] },
  unstaged: { type: Array, default: () => [] },
  untracked: { type: Array, default: () => [] },
  conflicted: { type: Array, default: () => [] },
})
const emit = defineEmits(['open-file', 'selection', 'stage-all', 'unstage-all'])

const selectedStaged = ref([])
const selectedUnstaged = ref([])
const selectedUntracked = ref([])

watch(() => props.unstaged, () => { selectedUnstaged.value = selectedUnstaged.value.filter((p) => props.unstaged.some((f) => f.path === p)) })
watch(() => props.staged, () => { selectedStaged.value = selectedStaged.value.filter((p) => props.staged.some((f) => f.path === p)) })

function statusIcon(f) {
  const map = { M: '✎', A: '＋', D: '✕', R: '⇄', U: '？' }
  return map[f.status] || '•'
}
function statusClass(f) {
  if (f.conflicted) return 'conflict-text'
  return f.status === 'A' ? 'added' : f.status === 'D' ? 'deleted' : 'modified'
}
</script>

<style scoped>
.group { margin-bottom: 8px; }
.group-title { display: flex; justify-content: space-between; align-items: center; font-weight: 600; padding: 4px 8px; background: #f5f7fa; }
.file-row { padding: 2px 8px; cursor: pointer; border-radius: 4px; }
.file-row:hover { background: #f0f2f5; }
.untracked { color: #909399; }
.added { color: #67c23a; }
.deleted { color: #f56c6c; }
.modified { color: #e6a23c; }
.conflict-text { color: #f56c6c; font-weight: 600; }
</style>
