<template>
  <el-dialog :model-value="modelValue" :title="t('tagDialog.title')" width="560px" @update:model-value="$emit('update:modelValue', $event)">
    <div class="tag-dialog">
      <div class="create-area">
        <el-input v-model="name" :placeholder="t('tagDialog.namePlaceholder')" size="small" style="width: 180px" />
        <el-input v-model="refInput" :placeholder="t('tagDialog.refPlaceholder')" size="small" style="width: 140px" />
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
      <el-alert v-if="name" type="info" :closable="false" :title="t('tagDialog.defaultRef', { ref: ref || 'HEAD' })" style="margin: 8px 0" />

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
import { ref } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { reportError } from '../api'
import { t } from '../i18n/index.js'

const props = defineProps({
  modelValue: { type: Boolean, default: false },
  tags: { type: Array, default: () => [] },
  hasRemote: { type: Boolean, default: false },
})
const emit = defineEmits(['update:modelValue', 'create', 'push', 'delete', 'delete-remote'])

const name = ref('')
const refInput = ref('HEAD')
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
    await emit('create', {
      name: name.value.trim(),
      ref: refInput.value || 'HEAD',
      annotated: annotated.value,
      message: annotated.value ? tagMessage.value.trim() : null,
    })
    name.value = ''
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
