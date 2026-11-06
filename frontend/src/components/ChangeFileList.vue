<template>
  <div class="change-list">
    <div class="group">
      <div class="group-title">
        <span>已暂存 ({{ staged.length }})</span>
        <el-button v-if="staged.length" size="small" text @click="$emit('unstage-all')">全部取消暂存</el-button>
      </div>
      <el-checkbox-group v-model="selectedStaged" @change="emitSelection">
        <div v-for="f in pagedStaged" :key="f.path" class="file-row" data-test="change-file" @click="$emit('open-file', f.path, 'staged')" @dblclick="$emit('open-editor', f.path)">
          <el-checkbox :value="f.path" @click.stop @change="(val) => onFileChecked(f, val, 'staged')">
            <span :class="statusClass(f)">
              <el-icon v-if="statusIcon(f)"><component :is="statusIcon(f)" /></el-icon>
              <template v-else>•</template>
              {{ f.path }}
            </span>
          </el-checkbox>
          <span v-if="statFor(f)" class="file-stat" data-testid="file-stat">+{{ statFor(f).additions }} -{{ statFor(f).deletions }}</span>
        </div>
      </el-checkbox-group>
      <el-empty v-if="!staged.length" description="暂存区为空" :image-size="40" />
      <PaginationBar
        v-if="staged.length > pageSize"
        :page="stagedPage"
        :page-size="pageSize"
        :total="staged.length"
        @update:page="stagedPage = $event"
      />
    </div>

    <div class="group">
      <div class="group-title">
        <span>已修改 ({{ unstaged.length }})</span>
        <el-button v-if="unstaged.length" size="small" text @click="$emit('stage-all')">全部暂存</el-button>
      </div>
      <el-checkbox-group v-model="selectedUnstaged" @change="emitSelection">
        <div v-for="f in pagedUnstaged" :key="f.path" class="file-row" data-test="change-file" @click="$emit('open-file', f.path, 'unstaged')" @dblclick="$emit('open-editor', f.path)">
          <el-checkbox :value="f.path" @click.stop @change="(val) => onFileChecked(f, val, 'unstaged')">
            <span :class="statusClass(f)">
              <el-icon v-if="statusIcon(f)"><component :is="statusIcon(f)" /></el-icon>
              <template v-else>•</template>
              {{ f.path }}
            </span>
          </el-checkbox>
          <span v-if="statFor(f)" class="file-stat" data-testid="file-stat">+{{ statFor(f).additions }} -{{ statFor(f).deletions }}</span>
        </div>
      </el-checkbox-group>
      <el-empty v-if="!unstaged.length" description="无已修改文件" :image-size="40" />
      <PaginationBar
        v-if="unstaged.length > pageSize"
        :page="unstagedPage"
        :page-size="pageSize"
        :total="unstaged.length"
        @update:page="unstagedPage = $event"
      />
    </div>

    <div class="group">
      <div class="group-title"><span>未跟踪 ({{ untracked.length }})</span></div>
      <el-checkbox-group v-model="selectedUntracked" @change="emitSelection">
        <div
          v-for="f in pagedUntracked"
          :key="f.path"
          class="file-row"
          data-test="change-file"
          @click="$emit('open-file', f.path, 'untracked')"
          @dblclick="$emit('open-editor', f.path)"
          @contextmenu.prevent="$emit('check-ignore', f.path)"
        >
          <el-checkbox :value="f.path" @click.stop @change="(val) => onFileChecked(f, val, 'untracked')">
            <span class="untracked">
              <el-icon v-if="statusIcon(f)"><component :is="statusIcon(f)" /></el-icon>
              <template v-else>•</template>
              {{ f.path }}
            </span>
          </el-checkbox>
          <span v-if="statFor(f)" class="file-stat" data-testid="file-stat">+{{ statFor(f).additions }} -{{ statFor(f).deletions }}</span>
          <el-button
            size="small"
            text
            type="primary"
            class="ignore-btn"
            title="追加到 .gitignore"
            @click.stop="$emit('ignore', f.path)"
          >
忽略
</el-button>
          <el-button
            size="small"
            text
            class="ignore-btn"
            title="右键或点击查看忽略原因"
            data-testid="change-check-ignore"
            @click.stop="$emit('check-ignore', f.path)"
          >
原因
</el-button>
        </div>
      </el-checkbox-group>
      <el-empty v-if="!untracked.length" description="无未跟踪文件" :image-size="40" />
      <PaginationBar
        v-if="untracked.length > pageSize"
        :page="untrackedPage"
        :page-size="pageSize"
        :total="untracked.length"
        @update:page="untrackedPage = $event"
      />
    </div>

    <div v-if="conflicted.length" class="group">
      <div class="group-title"><span>冲突 ({{ conflicted.length }})</span></div>
      <div
        v-for="f in conflicted"
        :key="f.path"
        class="file-row conflict"
        data-testid="conflict-file-row"
        @click="$emit('open-file', f.path, 'conflict')"
      >
        <span class="conflict-text"><el-icon><Warning /></el-icon> {{ f.path }}</span>
        <el-tag v-if="f.conflict_type" size="small" type="danger" data-testid="conflict-type">
          {{ f.conflict_type }}
        </el-tag>
        <el-tag v-if="f.binary" size="small" type="warning">二进制</el-tag>
        <span v-if="f.ours_exists === false" class="conflict-side">ours 已删除</span>
        <span v-if="f.theirs_exists === false" class="conflict-side">theirs 已删除</span>
      </div>
    </div>
  </div>
</template>

<script setup>
import { computed, ref, watch } from 'vue'
import { Close, EditPen, Plus, QuestionFilled, Sort, Warning } from '@element-plus/icons-vue'
import PaginationBar from './PaginationBar.vue'

const props = defineProps({
  stats: { type: Object, default: () => ({}) },
  staged: { type: Array, default: () => [] },
  unstaged: { type: Array, default: () => [] },
  untracked: { type: Array, default: () => [] },
  conflicted: { type: Array, default: () => [] },
})
function statFor(f) {
  const st = props.stats && props.stats[f.path]
  if (!st) return null
  return { additions: st.additions || 0, deletions: st.deletions || 0 }
}

const emit = defineEmits(['open-file', 'open-editor', 'selection', 'stage-all', 'unstage-all', 'ignore', 'check-ignore'])

const pageSize = 100

const selectedStaged = ref([])
const selectedUnstaged = ref([])
const selectedUntracked = ref([])

const stagedPage = ref(1)
const unstagedPage = ref(1)
const untrackedPage = ref(1)

// 当列表变化时，重置页码到 1（避免越界），并清理已失效的选择项
watch(() => props.staged, () => {
  selectedStaged.value = selectedStaged.value.filter((p) => props.staged.some((f) => f.path === p))
  if ((stagedPage.value - 1) * pageSize > props.staged.length) stagedPage.value = 1
  emitSelection()
})
watch(() => props.unstaged, () => {
  selectedUnstaged.value = selectedUnstaged.value.filter((p) => props.unstaged.some((f) => f.path === p))
  if ((unstagedPage.value - 1) * pageSize > props.unstaged.length) unstagedPage.value = 1
  emitSelection()
})
watch(() => props.untracked, () => {
  selectedUntracked.value = selectedUntracked.value.filter((p) => props.untracked.some((f) => f.path === p))
  if ((untrackedPage.value - 1) * pageSize > props.untracked.length) untrackedPage.value = 1
  emitSelection()
})

function emitSelection() {
  emit('selection', { staged: selectedStaged.value, unstaged: selectedUnstaged.value, untracked: selectedUntracked.value })
}

// F-02: 通过 checkbox 选中文件时（新选中），同步触发 open-file 展示 Diff。
function onFileChecked(row, checked, mode) {
  if (checked) {
    emit('open-file', row.path, mode)
  }
}

function paginate(list, page) {
  const start = (page - 1) * pageSize
  return list.slice(start, start + pageSize)
}

const pagedStaged = computed(() => paginate(props.staged, stagedPage.value))
const pagedUnstaged = computed(() => paginate(props.unstaged, unstagedPage.value))
const pagedUntracked = computed(() => paginate(props.untracked, untrackedPage.value))

// 返回图标组件名（配合 template 中的 <component :is="..."> 渲染）；
// 未知状态返回空串，template 回退为 '•'。
function statusIcon(f) {
  const map = { M: EditPen, A: Plus, D: Close, R: Sort, U: QuestionFilled }
  return map[f.status] || ''
}
function statusClass(f) {
  if (f.conflicted) return 'conflict-text'
  return f.status === 'A' ? 'added' : f.status === 'D' ? 'deleted' : 'modified'
}
</script>

<style scoped>
.group { margin-bottom: 8px; }
.group-title { display: flex; justify-content: space-between; align-items: center; font-weight: 600; padding: 4px 8px; background: var(--el-fill-color-light); }
.file-stat { margin-left: 6px; font-size: 11px; color: var(--el-text-color-secondary); white-space: nowrap; }
.file-row { padding: 2px 8px; cursor: pointer; border-radius: 4px; display: flex; align-items: center; justify-content: space-between; }
.ignore-btn { flex-shrink: 0; }
.file-row:hover { background: var(--el-fill-color-lighter); }
.untracked { color: var(--el-text-color-secondary); }
.added { color: var(--el-color-success); }
.deleted { color: var(--el-color-danger); }
.modified { color: var(--el-color-warning); }
.conflict-side {
  margin-left: 6px;
  font-size: 11px;
  color: var(--el-color-warning);
}
.conflict-text { color: var(--el-color-danger); font-weight: 600; }
</style>
