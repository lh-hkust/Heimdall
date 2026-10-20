<template>
  <el-dialog
    :model-value="modelValue"
    title="交互式 Rebase"
    width="620px"
    @update:model-value="$emit('update:modelValue', $event)"
  >
    <el-form label-width="80px">
      <el-form-item label="起始 ref">
        <el-input v-model="upstream" size="small" placeholder="main / @{upstream}" />
      </el-form-item>
    </el-form>

    <div v-if="state === 'loading'" class="todo-loading">
      <el-skeleton :rows="3" animated />
    </div>
    <el-alert
      v-else-if="state === 'error'"
      :title="errorMsg"
      type="error"
      show-icon
      :closable="false"
      style="margin-bottom: 8px"
    />
    <div v-else-if="state === 'empty'" class="todo-empty">
      <el-empty description="当前分支相对该起点无提交可重写" :image-size="40" />
    </div>
    <template v-else>
      <div class="todo-hint">自上而下 = 最早 → 最新</div>
      <div class="todo-list">
        <div v-for="(entry, idx) in entries" :key="entry.hash + idx" class="rebase-todo-item">
          <el-select
            v-model="entry.action"
            size="small"
            style="width: 96px"
            :disabled="idx === 0 && (entry.action === 'squash' || entry.action === 'fixup')"
          >
            <el-option label="pick" value="pick" />
            <el-option label="reword" value="reword" />
            <el-option label="fixup" value="fixup" :disabled="idx === 0" />
            <el-option label="squash" value="squash" :disabled="idx === 0" />
            <el-option label="drop" value="drop" />
          </el-select>
          <span class="todo-hash">{{ entry.hash.slice(0, 7) }}</span>
          <span class="todo-subject">{{ entry.subject }}</span>
          <span class="todo-move">
            <el-button size="small" text :disabled="idx === 0" @click="move(idx, -1)">↑</el-button>
            <el-button size="small" text :disabled="idx === entries.length - 1" @click="move(idx, 1)">↓</el-button>
          </span>
          <div v-if="entry.action === 'reword'" class="todo-reword">
            <el-input v-model="entry.message" type="textarea" :rows="2" size="small" placeholder="输入新的提交消息" />
          </div>
        </div>
      </div>
    </template>

    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">取消</el-button>
      <el-button
        type="primary"
        :loading="rebasing"
        :disabled="state !== 'ready' && state !== 'empty'"
        @click="confirmRebase"
      >
        开始 Rebase
      </el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { onBeforeUnmount, ref, watch } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { useRepoStore } from '../stores/repo'

const props = defineProps({ modelValue: Boolean })
const emit = defineEmits(['update:modelValue', 'done'])

const repo = useRepoStore()
const upstream = ref('main')
const entries = ref([])
const state = ref('loading') // loading | ready | empty | error
const errorMsg = ref('')
const rebasing = ref(false)

let upstreamTimer = null

async function loadTodo() {
  state.value = 'loading'
  try {
    const resp = await repo.loadRebaseTodo(upstream.value)
    entries.value = resp.entries || []
    state.value = entries.value.length ? 'ready' : 'empty'
  } catch (e) {
    state.value = 'error'
    errorMsg.value = e?.response?.data?.error?.message || e?.message || '加载提交列表失败'
  }
}

function move(idx, delta) {
  const target = idx + delta
  if (target < 0 || target >= entries.value.length) return
  const arr = entries.value
  ;[arr[idx], arr[target]] = [arr[target], arr[idx]]
}

async function confirmRebase() {
  try {
    await ElMessageBox.confirm(
      '将重写分支历史，此操作不可恢复。确认继续？',
      '确认 Rebase',
      { type: 'warning', confirmButtonText: '确认 Rebase', cancelButtonText: '取消' },
    )
  } catch { return }
  rebasing.value = true
  try {
    await repo.doRebaseInteractive(upstream.value, entries.value)
    ElMessage.success('Rebase 完成')
    emit('update:modelValue', false)
    emit('done')
  } catch (e) {
    const msg = e?.response?.data?.error?.message || 'Rebase 失败'
    if (e?.response?.data?.error?.code === 'CONFLICT') {
      ElMessageBox.alert('Rebase 产生冲突，请在变更面板解决后继续', '冲突', { type: 'warning' })
      emit('update:modelValue', false)
      emit('done')
    } else {
      ElMessage.error(msg)
    }
  } finally {
    rebasing.value = false
  }
}

watch(() => props.modelValue, (v) => {
  if (v) {
    const head = repo.head || {}
    // Prefer current branch upstream, fall back to main/master.
    upstream.value = repo.status?.branch || 'main'
    loadTodo()
  }
})

// 起始 ref 变更后自动重新加载 todo（防抖 300ms），
// 避免用户输入新起点后列表仍是旧起点数据、误操作开始 Rebase。
watch(upstream, (v) => {
  if (!props.modelValue) return
  clearTimeout(upstreamTimer)
  const trimmed = (v || '').trim()
  if (!trimmed) return
  upstreamTimer = setTimeout(loadTodo, 300)
})

onBeforeUnmount(() => {
  clearTimeout(upstreamTimer)
})
</script>

<style scoped>
.todo-loading { padding: 8px 0; }
.todo-empty { padding: 8px 0; }
.todo-hint {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin-bottom: 4px;
}
.todo-list {
  max-height: 50vh;
  overflow: auto;
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 4px;
}
.rebase-todo-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  border-bottom: 1px solid var(--el-border-color-lighter);
  position: relative;
}
.rebase-todo-item:last-child { border-bottom: none; }
.todo-hash {
  font-family: monospace;
  color: var(--el-text-color-secondary);
  font-size: 12px;
  flex-shrink: 0;
}
.todo-subject {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
}
.todo-move { flex-shrink: 0; }
.todo-reword {
  position: absolute;
  left: 8px;
  right: 8px;
  top: 100%;
  background: var(--el-fill-color-light);
  border-radius: 4px;
  padding: 6px;
  z-index: 2;
}
</style>
