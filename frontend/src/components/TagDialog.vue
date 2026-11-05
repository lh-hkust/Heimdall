<template>
  <el-dialog :model-value="modelValue" :title="t('tagDialog.title')" width="560px" data-testid="tag-dialog" @update:model-value="$emit('update:modelValue', $event)">
    <div class="tag-dialog">
      <div class="create-area">
        <el-input v-model="name" :placeholder="t('tagDialog.namePlaceholder')" size="small" style="width: 150px" />
        <!-- 3.4.20：Tag 目标选择器（HEAD / 分支 / 自定义 commit），替代自由文本 ref -->
        <el-select v-model="target" size="small" filterable style="width: 170px" data-testid="tag-target-select">
          <el-option label="HEAD" value="HEAD" />
          <el-option v-for="b in branchOptions" :key="b" :label="b" :value="b" />
          <el-option label="自定义 commit…" value="__custom__" />
        </el-select>
        <el-input
          v-if="target === '__custom__'"
          v-model="customRef"
          placeholder="commit sha"
          size="small"
          style="width: 130px"
          data-testid="tag-target-custom"
        />
        <el-checkbox v-model="annotated" size="small">annotated</el-checkbox>
        <el-input
          v-if="annotated"
          v-model="tagMessage"
          placeholder="Tag 说明（annotated 必填）"
          size="small"
          style="width: 180px"
        />
        <el-button size="small" type="primary" :disabled="!name.trim()" @click="doCreate">{{ t('tagDialog.create') }}</el-button>
      </div>
      <el-alert v-if="name" type="info" :closable="false" :title="t('tagDialog.defaultRef', { ref: resolvedRef })" style="margin: 8px 0" />

      <div class="tag-list">
        <div v-for="tag in tags" :key="tag.name" class="tag-item">
          <span class="tag-name">{{ tag.name }}</span>
          <span class="tag-target">{{ tag.target }}</span>
          <el-tag size="small" :type="tag.annotated ? 'warning' : 'info'">{{ tag.annotated ? 'annotated' : t('tagDialog.lightweight') }}</el-tag>
          <el-tag v-if="tag.pushed" size="small" type="success">{{ t('tagDialog.pushed') }}</el-tag>
          <el-tag v-else size="small" type="info">{{ t('tagDialog.unpushed') }}</el-tag>
          <span class="tag-ops">
            <el-button size="small" text @click="doPush(tag)">{{ t('tagDialog.push') }}</el-button>
            <el-button size="small" text type="danger" @click="doDelete(tag)">{{ t('common.delete') }}</el-button>
          </span>
        </div>
        <el-empty v-if="!tags.length" :description="t('tagDialog.noTags')" :image-size="40" />
      </div>
    </div>
    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">{{ t('tagDialog.close') }}</el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { computed, ref } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { reportError } from '../api'
import { t } from '../i18n/index.js'

const props = defineProps({
  modelValue: { type: Boolean, default: false },
  tags: { type: Array, default: () => [] },
  branches: { type: Array, default: () => [] },
  hasRemote: { type: Boolean, default: false },
})
const emit = defineEmits(['update:modelValue', 'create', 'push', 'delete', 'delete-remote'])

const name = ref('')
const target = ref('HEAD')
const customRef = ref('')
const branchOptions = computed(() => {
  const names = (props.branches || [])
    .filter((b) => (b.kind || 'local') === 'local')
    .map((b) => b.name)
  return [...new Set(names)].sort()
})
const resolvedRef = computed(() =>
  target.value === '__custom__' ? (customRef.value.trim() || 'HEAD') : target.value || 'HEAD',
)
const annotated = ref(false)
const tagMessage = ref('')

async function doCreate() {
  if (!name.value.trim()) return
  if (annotated.value && !tagMessage.value.trim()) {
    ElMessage.error('annotated Tag 必须填写说明')
    return
  }
  // Client-side pre-validation of illegal tag chars.
  if (/[ ~^:?*[\\]/.test(name.value.trim())) {
    ElMessage.error(t('tagDialog.illegalChars'))
    return
  }
  try {
    const refValue = target.value === '__custom__' ? customRef.value.trim() : target.value
    if (!refValue) {
      ElMessage.error('请选择或填写 Tag 目标')
      return
    }
    await emit('create', {
      name: name.value.trim(),
      ref: refValue,
      annotated: annotated.value,
      message: annotated.value ? tagMessage.value.trim() : null,
    })
    name.value = ''
    customRef.value = ''
    ElMessage.success(t('tagDialog.createSuccess'))
  } catch (e) {
    reportError(e, t('tagDialog.createFailed'))
  }
}

async function doPush(tag) {
  try {
    await emit('push', tag)
    ElMessage.success(t('tagDialog.pushSuccess', { name: tag.name }))
  } catch (e) {
    reportError(e, t('tagDialog.pushFailed'))
  }
}

async function doDelete(tag) {
  // For a pushed tag with a configured remote, offer to also delete the
  // remote tag (Phase 3 remote management). The parent handler deletes the
  // remote FIRST, then the local tag (remote failure aborts local deletion).
  if (tag.pushed && props.hasRemote) {
    try {
      await ElMessageBox.confirm(
        t('tagDialog.deleteRemoteConfirm', { name: tag.name }),
        t('tagDialog.deleteRemoteTitle'),
        {
          type: 'warning',
          confirmButtonText: t('tagDialog.deleteLocalAndRemote'),
          cancelButtonText: t('tagDialog.deleteLocalOnly'),
          distinguishCancelAndClose: true,
        },
      )
      await emit('delete-remote', tag)
      ElMessage.success(t('tagDialog.deletedBoth'))
      return
    } catch (e) {
      if (e === 'cancel') {
        // User chose "仅删除本地" — fall through to local-only delete.
        try {
          await ElMessageBox.confirm(t('tagDialog.deleteLocalConfirm', { name: tag.name }), t('tagDialog.deleteTitle'), { type: 'warning' })
          await emit('delete', tag)
          ElMessage.success(t('tagDialog.deletedLocal'))
        } catch (e2) {
          if (e2 !== 'cancel' && e2 !== 'close') reportError(e2, t('common.deleteFailed'))
        }
        return
      }
      if (e !== 'close') reportError(e, t('common.deleteFailed'))
      return
    }
  }
  // Local-only path (unpushed tag or no remote).
  const suffix = tag.pushed ? t('tagDialog.pushedSuffix') : ''
  try {
    await ElMessageBox.confirm(t('tagDialog.deleteConfirm', { name: tag.name, suffix }), t('tagDialog.deleteTitle'), { type: 'warning' })
    await emit('delete', tag)
    ElMessage.success(t('tagDialog.deleted'))
  } catch (e) {
    if (e !== 'cancel' && e !== 'close') reportError(e, t('common.deleteFailed'))
  }
}
</script>

<style scoped>
.tag-dialog { max-height: 60vh; overflow: auto; }
.create-area { display: flex; gap: 8px; align-items: center; }
.tag-list { margin-top: 12px; }
.tag-item { display: flex; gap: 8px; align-items: center; padding: 6px 0; border-bottom: 1px solid var(--el-fill-color-lighter); }
.tag-name { font-family: monospace; font-weight: 600; }
.tag-target { font-family: monospace; color: var(--el-text-color-secondary); }
.tag-ops { margin-left: auto; flex-shrink: 0; }
</style>
