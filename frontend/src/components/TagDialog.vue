<template>
  <el-dialog :model-value="modelValue" title="Tags" width="560px" @update:model-value="$emit('update:modelValue', $event)">
    <div class="tag-dialog">
      <div class="create-area">
        <el-input v-model="name" placeholder="Tag 名称" size="small" style="width: 180px" />
        <el-input v-model="refInput" placeholder="指向（默认 HEAD）" size="small" style="width: 140px" />
        <el-button size="small" type="primary" :disabled="!name.trim()" @click="doCreate">创建</el-button>
      </div>
      <el-alert v-if="name" type="info" :closable="false" :title="`默认指向当前 HEAD：${ref || 'HEAD'}`" style="margin: 8px 0" />

      <div class="tag-list">
        <div v-for="t in tags" :key="t.name" class="tag-item">
          <span class="tag-name">{{ t.name }}</span>
          <span class="tag-target">{{ t.target }}</span>
          <el-tag size="small" :type="t.annotated ? 'warning' : 'info'">{{ t.annotated ? 'annotated' : '轻量' }}</el-tag>
          <el-tag v-if="t.pushed" size="small" type="success">已推送</el-tag>
          <el-tag v-else size="small" type="info">未推送</el-tag>
          <span class="tag-ops">
            <el-button size="small" text @click="doPush(t)">推送</el-button>
            <el-button size="small" text type="danger" @click="doDelete(t)">删除</el-button>
          </span>
        </div>
        <el-empty v-if="!tags.length" description="暂无标签" :image-size="40" />
      </div>
    </div>
    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">关闭</el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { ref } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { handleError } from '../api'

const props = defineProps({
  modelValue: { type: Boolean, default: false },
  tags: { type: Array, default: () => [] },
  hasRemote: { type: Boolean, default: false },
})
const emit = defineEmits(['update:modelValue', 'create', 'push', 'delete', 'delete-remote'])

const name = ref('')
const refInput = ref('HEAD')

async function doCreate() {
  if (!name.value.trim()) return
  // Client-side pre-validation of illegal tag chars.
  if (/[ ~^:?*[\\]/.test(name.value.trim())) {
    ElMessage.error('Tag 名称包含非法字符（空格、~^:?*[\\ 等）')
    return
  }
  try {
    await emit('create', { name: name.value.trim(), ref: refInput.value || 'HEAD' })
    name.value = ''
    ElMessage.success('Tag 创建成功')
  } catch (e) {
    ElMessage.error(handleError(e, 'Tag 创建失败'))
  }
}

async function doPush(tag) {
  try {
    await emit('push', tag)
    ElMessage.success(`Tag ${tag.name} 推送成功`)
  } catch (e) {
    ElMessage.error(handleError(e, 'Tag 推送失败'))
  }
}

async function doDelete(tag) {
  // For a pushed tag with a configured remote, offer to also delete the
  // remote tag (Phase 3 remote management). The parent handler deletes the
  // remote FIRST, then the local tag (remote failure aborts local deletion).
  if (tag.pushed && props.hasRemote) {
    try {
      await ElMessageBox.confirm(
        `确定删除 Tag ${tag.name}？将同时删除本地与远程的该 Tag。`,
        '删除 Tag（含远程）',
        {
          type: 'warning',
          confirmButtonText: '删除本地与远程',
          cancelButtonText: '仅删除本地',
          distinguishCancelAndClose: true,
        },
      )
      await emit('delete-remote', tag)
      ElMessage.success('本地与远程 Tag 已删除')
      return
    } catch (e) {
      if (e === 'cancel') {
        // User chose "仅删除本地" — fall through to local-only delete.
        try {
          await ElMessageBox.confirm(`确定仅删除本地 Tag ${tag.name}？（远程仍存在）`, '删除 Tag', { type: 'warning' })
          await emit('delete', tag)
          ElMessage.success('本地 Tag 已删除')
        } catch (e2) {
          if (e2 !== 'cancel' && e2 !== 'close') ElMessage.error(handleError(e2, '删除失败'))
        }
        return
      }
      if (e !== 'close') ElMessage.error(handleError(e, '删除失败'))
      return
    }
  }
  // Local-only path (unpushed tag or no remote).
  const suffix = tag.pushed ? '（该 Tag 已推送，删除仅作用于本地，远程仍存在）' : ''
  try {
    await ElMessageBox.confirm(`确定删除 Tag ${tag.name}？${suffix}`, '删除 Tag', { type: 'warning' })
    await emit('delete', tag)
    ElMessage.success('Tag 已删除')
  } catch (e) {
    if (e !== 'cancel' && e !== 'close') ElMessage.error(handleError(e, '删除失败'))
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
