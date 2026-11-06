<template>
  <el-dialog
    :model-value="modelValue"
    title="Rebase"
    width="680px"
    @update:model-value="$emit('update:modelValue', $event)"
  >
    <el-form label-width="80px">
      <el-form-item label="模式">
        <el-radio-group v-model="mode" size="small" data-testid="rebase-mode">
          <el-radio value="plain">普通 Rebase（直接 rebase）</el-radio>
          <el-radio value="interactive">交互式（编辑 todo）</el-radio>
        </el-radio-group>
      </el-form-item>
      <el-form-item label="起始 ref">
        <el-input v-model="upstream" size="small" placeholder="main / origin/main / @{upstream}" />
      </el-form-item>
    </el-form>

    <template v-if="mode === 'plain'">
      <div class="plain-actions">
        <el-button size="small" :loading="previewing" data-testid="rebase-preview" @click="runPreview">
          预览（只读）
        </el-button>
        <span class="plain-hint">预览不写 refs/index/工作区；结果可能与实际 rebase 不同（近似）。</span>
      </div>
      <div v-if="preview" class="preview-box" data-testid="rebase-preview-box">
        <div class="preview-summary">
          <el-tag size="small" type="info">待重放 {{ preview.total }} 个提交</el-tag>
          <el-tag v-if="preview.can_apply" size="small" type="success">预计可应用</el-tag>
          <el-tag v-else size="small" type="danger">预计有冲突</el-tag>
          <el-tag size="small" type="warning">近似预览</el-tag>
        </div>
        <el-alert
          v-if="!preview.can_apply"
          type="warning"
          show-icon
          :closable="false"
          data-testid="rebase-preview-conflict-warning"
          :title="`预计冲突文件：${(preview.estimated_conflicts || []).join('、') || '（未知）'}`"
        />
        <div class="preview-list">
          <div v-for="c in preview.commits" :key="c.old_hash" class="preview-row">
            <span class="preview-hash">{{ c.old_hash.slice(0, 7) }}</span>
            <span class="preview-subject">{{ c.subject }}</span>
            <el-tag
              v-if="c.conflicts_with && c.conflicts_with.length"
              size="small"
              type="danger"
              class="preview-conflict-tag"
            >
{{ c.conflicts_with.join(', ') }}
</el-tag>
          </div>
          <el-empty v-if="!preview.commits.length" description="无待重放提交" :image-size="40" />
        </div>
      </div>
      <el-alert
        v-if="cleanState === false"
        type="info"
        show-icon
        :closable="false"
        title="工作区有未提交改动：rebase 前会自动 stash，成功后自动恢复（恢复冲突时保留 stash@{0}）。"
        style="margin-top: 8px"
      />
    </template>

    <template v-else>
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
        <div class="todo-unsupported">
          <el-tag size="small" type="info">edit / exec 暂不支持</el-tag>
          <span>（提案 P2 项，UI 显式置灰，不静默）</span>
        </div>
      </template>
    </template>

    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">取消</el-button>
      <el-button
        type="primary"
        :loading="rebasing"
        :disabled="mode === 'plain' ? !upstream.trim() : (state !== 'ready' && state !== 'empty')"
        data-testid="rebase-start"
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
const mode = ref('interactive')
const entries = ref([])
const state = ref('loading') // loading | ready | empty | error
const errorMsg = ref('')
const rebasing = ref(false)
const previewing = ref(false)
const preview = ref(null)
const cleanState = ref(true)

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

async function runPreview() {
  const ref = upstream.value.trim()
  if (!ref) return
  previewing.value = true
  try {
    preview.value = await repo.loadRebasePreview(ref)
  } catch (e) {
    preview.value = null
    ElMessage.error(e?.response?.data?.error?.message || '无法预览 rebase')
  } finally {
    previewing.value = false
  }
}

function move(idx, delta) {
  const target = idx + delta
  if (target < 0 || target >= entries.value.length) return
  const arr = entries.value
  ;[arr[idx], arr[target]] = [arr[target], arr[idx]]
}

async function confirmRebase() {
  const ref = upstream.value.trim()
  if (!ref) {
    ElMessage.warning('请输入起始 ref')
    return
  }
  if (mode.value === 'plain' && preview.value && preview.value.can_apply === false) {
    try {
      await ElMessageBox.confirm(
        `预览显示预计冲突文件：${(preview.value.estimated_conflicts || []).join('、')}。仍要直接执行 rebase？`,
        '预计有冲突',
        { type: 'warning', confirmButtonText: '仍要执行', cancelButtonText: '取消' },
      )
    } catch { return }
  } else {
    try {
      await ElMessageBox.confirm(
        '将重写分支历史，此操作不可恢复。确认继续？',
        '确认 Rebase',
        { type: 'warning', confirmButtonText: '确认 Rebase', cancelButtonText: '取消' },
      )
    } catch { return }
  }
  rebasing.value = true
  try {
    if (mode.value === 'plain') {
      const result = await repo.doRebasePlain(ref)
      if (Array.isArray(result?.warnings) && result.warnings.length) {
        ElMessage.warning(result.warnings.join('；'))
      } else {
        ElMessage.success('Rebase 完成')
      }
    } else {
      await repo.doRebaseInteractive(ref, entries.value)
      ElMessage.success('Rebase 完成')
    }
    emit('update:modelValue', false)
    emit('done')
  } catch (e) {
    const err = e?.response?.data?.error || {}
    if (err.code === 'CONFLICT') {
      ElMessageBox.alert(
        `Rebase 产生冲突，请在变更面板解决后继续。${err.stash_ref ? `（自动 stash：${err.stash_ref}）` : ''}`,
        '冲突',
        { type: 'warning' },
      )
      emit('update:modelValue', false)
      emit('done')
    } else {
      ElMessage.error(err.message || 'Rebase 失败')
    }
  } finally {
    rebasing.value = false
  }
}

watch(() => props.modelValue, (v) => {
  if (v) {
    upstream.value = repo.status?.branch || 'main'
    preview.value = null
    cleanState.value = repo.status
      ? !(repo.status.staged?.length || repo.status.unstaged?.length || repo.status.untracked?.length)
      : true
    if (mode.value === 'interactive') loadTodo()
  }
})

watch(mode, (m) => {
  preview.value = null
  if (m === 'interactive' && props.modelValue) loadTodo()
})

watch(upstream, (v) => {
  if (!props.modelValue) return
  preview.value = null
  clearTimeout(upstreamTimer)
  const trimmed = (v || '').trim()
  if (!trimmed) return
  if (mode.value === 'interactive') {
    upstreamTimer = setTimeout(() => loadTodo(), 300)
  }
})

onBeforeUnmount(() => clearTimeout(upstreamTimer))
</script>

<style scoped>
.plain-actions { display: flex; gap: 8px; align-items: center; margin-bottom: 8px; }
.plain-hint { font-size: 12px; color: var(--el-text-color-secondary); }
.preview-box { border: 1px solid var(--el-border-color-lighter); border-radius: 4px; padding: 8px; }
.preview-summary { display: flex; gap: 8px; align-items: center; margin-bottom: 6px; flex-wrap: wrap; }
.preview-list { max-height: 240px; overflow: auto; margin-top: 6px; }
.preview-row { display: flex; gap: 8px; align-items: center; font-size: 12px; padding: 2px 0; }
.preview-hash { font-family: monospace; color: var(--el-text-color-secondary); }
.preview-subject { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.preview-conflict-tag { max-width: 220px; overflow: hidden; }
.todo-unsupported { margin-top: 8px; font-size: 12px; color: var(--el-text-color-secondary); display: flex; gap: 6px; align-items: center; }
</style>
