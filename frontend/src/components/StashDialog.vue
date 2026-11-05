<template>
  <el-dialog :model-value="modelValue" title="Stash 管理" width="620px" @update:model-value="$emit('update:modelValue', $event)">
    <div class="stash-dialog">
      <div class="create-area">
        <el-input v-model="message" placeholder="Stash 消息（可选）" size="small" style="flex: 1" />
        <el-checkbox v-model="includeUntracked" size="small">包含未跟踪文件</el-checkbox>
        <el-checkbox v-model="keepIndex" size="small" title="保留暂存区（--keep-index）">保留暂存区</el-checkbox>
        <el-button size="small" type="primary" :disabled="!canStash" @click="doCreate">
          {{ canStash ? '暂存变更' : '无变更可暂存' }}
        </el-button>
        <el-button size="small" type="danger" text :disabled="!stash.length" @click="doClearAll">清空全部</el-button>
      </div>
      <el-alert v-if="!canStash && stash.length > 0" type="info" :closable="false" title="工作区干净，无变更可暂存" style="margin: 8px 0" />

      <div class="stash-list">
        <div v-for="s in stash" :key="s.id" class="stash-item">
          <div class="stash-head">
            <span class="stash-name">{{ 'stash@{' + s.id + '}' }}</span>
            <span class="stash-msg">{{ s.message || '（无消息）' }}</span>
            <span v-if="s.branch" class="stash-branch" :title="s.commit_hash || ''">{{ s.branch }}</span>
            <span class="stash-date">{{ s.date }}</span>
            <span class="stash-ops">
              <el-button size="small" text @click="doApply(s.id, false)">应用</el-button>
              <el-button size="small" text :loading="droppingId === s.id" :disabled="droppingId !== null" @click="doApply(s.id, true)">应用并删除</el-button>
              <el-button size="small" text @click="toggleShow(s.id)">查看</el-button>
              <el-button size="small" text type="danger" :loading="droppingId === s.id" :disabled="droppingId !== null" @click="doDrop(s.id)">删除</el-button>
            </span>
          </div>
          <div v-if="showId === s.id" class="stash-detail">
            <template v-if="showContent">
              <div class="stat-list">
                <div v-for="f in showContent.files" :key="f.path" class="stat-row">
                  <span>{{ f.path }}</span>
                  <span class="stat-count">+{{ f.additions }} -{{ f.deletions }}</span>
                </div>
              </div>
              <pre class="diff-pre">{{ showContent.diff }}</pre>
            </template>
            <el-skeleton v-else :rows="3" animated />
          </div>
        </div>
        <el-empty v-if="!stash.length" description="暂无 stash" :image-size="40" />
      </div>
    </div>
    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">关闭</el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { computed, ref } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { showStash, reportError } from '../api'
import { normalizeError, isCancelled } from '../api/error.js'
import { t } from '../i18n/index.js'

const props = defineProps({
  modelValue: { type: Boolean, default: false },
  stash: { type: Array, default: () => [] },
  canStash: { type: Boolean, default: true },
  repoId: { type: String, default: '' },
})
const emit = defineEmits(['update:modelValue', 'create', 'apply', 'drop'])

const message = ref('')
const includeUntracked = ref(true)
const keepIndex = ref(false)
const showId = ref(null)
const showContent = ref(null)
const droppingId = ref(null)

async function doCreate() {
  try {
    await emit('create', {
      message: message.value,
      include_untracked: includeUntracked.value,
      keep_index: keepIndex.value,
    })
    message.value = ''
    ElMessage.success('Stash 创建成功')
  } catch (e) {
    reportError(e, t('stashDialog.createFailed'))
  }
}

async function doApply(id, drop) {
  if (drop) droppingId.value = id
  try {
    await emit('apply', { stashId: id, drop })
    showId.value = null
  } catch (e) {
    // 归一化但不提示：先判断是否冲突（冲突走确认框，不弹错误 toast）
    if (isCancelled(e)) return
    const msg = normalizeError(e, t('stashDialog.applyFailed')).message
    if (msg.includes('冲突')) {
      try {
        await ElMessageBox.confirm(
          'Stash 与工作区产生冲突，stash 已保留；冲突文件已标记为冲突状态。请手动编辑解决后删除该 stash。',
          'Stash 应用冲突',
          { confirmButtonText: '保留并手动解决', cancelButtonText: '删除此 stash', type: 'warning' }
        )
      } catch (cancel) {
        if (cancel === 'cancel' || cancel === 'close') {
          await emit('drop', { stashId: id })
        }
      }
    } else {
      ElMessage.error(msg)
    }
  } finally {
    droppingId.value = null
  }
}

async function doDrop(id) {
  droppingId.value = id
  try {
    await ElMessageBox.confirm(`确定删除 stash@{${id}}？`, '删除 Stash', { type: 'warning' })
    await emit('drop', { stashId: id })
    ElMessage.success('Stash 已删除')
  } catch (e) {
    if (e !== 'cancel' && e !== 'close') reportError(e, t('common.deleteFailed'))
  } finally {
    droppingId.value = null
  }
}

async function doClearAll() {
  try {
    await ElMessageBox.confirm('确定清空全部 stash？该操作不可恢复。', '清空 Stash', {
      type: 'warning',
      confirmButtonText: '清空',
      cancelButtonText: '取消',
    })
  } catch {
    return
  }
  try {
    await emit('clear')
    ElMessage.success('Stash 已清空')
  } catch (e) {
    reportError(e, t('common.deleteFailed'))
  }
}

async function toggleShow(id) {
  if (showId.value === id) {
    showId.value = null
    showContent.value = null
    return
  }
  showId.value = id
  showContent.value = null
  try {
    showContent.value = await showStash(props.repoId, id)
  } catch (e) {
    reportError(e, t('stashDialog.viewFailed'))
  }
}
</script>

<style scoped>
.stash-dialog { max-height: 60vh; overflow: auto; }
.create-area { display: flex; gap: 8px; align-items: center; }
.stash-list { margin-top: 12px; }
.stash-item { border-bottom: 1px solid var(--el-fill-color-lighter); padding: 6px 0; }
.stash-head { display: flex; gap: 8px; align-items: center; }
.stash-name { font-family: monospace; color: var(--el-color-primary); flex-shrink: 0; }
.stash-msg { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.stash-date { color: var(--el-text-color-secondary); font-size: 12px; flex-shrink: 0; }
.stash-branch { font-size: 11px; color: var(--el-color-primary); flex-shrink: 0; }
.stash-ops { flex-shrink: 0; }
.stash-detail { margin-top: 8px; background: var(--el-fill-color-light); padding: 8px; border-radius: 4px; }
.stat-list { margin-bottom: 8px; }
.stat-row { display: flex; justify-content: space-between; font-size: 12px; padding: 2px 0; }
.stat-count { color: var(--el-text-color-secondary); }
.diff-pre { max-height: 200px; overflow: auto; font-size: 11px; background: var(--el-bg-color); padding: 8px; border-radius: 4px; }
</style>
