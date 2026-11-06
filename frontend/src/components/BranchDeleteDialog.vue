<template>
  <el-dialog :model-value="modelValue" title="删除分支" width="520px" @update:model-value="$emit('update:modelValue', $event)">
    <div class="branch-delete-dialog">
      <el-input v-model="query" placeholder="搜索分支..." size="small" clearable />
      <div class="branch-list">
        <div v-for="b in filteredBranches" :key="b.name" class="branch-item">
          <span class="branch-name">{{ b.name }}</span>
          <el-tag v-if="b.current" size="small" type="success">当前</el-tag>
          <el-tag v-if="b.remote" size="small" type="info">远程跟踪</el-tag>
          <span class="branch-ops">
            <el-tooltip :content="b.current ? '不能删除当前分支' : b.remote ? '不能删除远程跟踪分支' : ''">
              <span>
                <el-button
                  size="small"
                  type="danger"
                  :disabled="b.current || !!b.remote"
                  @click="doDelete(b)"
                >删除</el-button>
              </span>
            </el-tooltip>
          </span>
        </div>
        <el-empty v-if="!filteredBranches.length" description="无匹配分支" :image-size="40" />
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
import { reportError } from '../api'
import { normalizeError, isCancelled } from '../api/error.js'
import { t } from '../i18n/index.js'

const props = defineProps({
  modelValue: { type: Boolean, default: false },
  branches: { type: Array, default: () => [] },
})
const emit = defineEmits(['update:modelValue', 'delete', 'delete-force'])

const query = ref('')

const filteredBranches = computed(() => {
  if (!query.value) return props.branches
  return props.branches.filter((b) => b.name.includes(query.value))
})

async function doDelete(branch) {
  try {
    await ElMessageBox.confirm(
      `确定删除分支 ${branch.name}？`,
      '删除分支',
      { confirmButtonText: '删除', cancelButtonText: '取消', type: 'warning' }
    )
    await emit('delete', branch.name)
    ElMessage.success('分支已删除')
  } catch (e) {
    if (!isCancelled(e)) {
      // 归一化但不提示：先判断是否「未合并」以决定弹强确认还是报错（每错误只提示一次）
      const msg = normalizeError(e, t('repo.branch.deleteFailed')).message
      if (msg.includes('未合并')) {
        try {
          await ElMessageBox.confirm(
            `${msg}\n\n强制删除将丢失这些提交，此操作不可恢复！`,
            '强制删除分支',
            { confirmButtonText: '强制删除 (git branch -D)', cancelButtonText: '取消', type: 'warning' }
          )
          await emit('delete-force', branch.name)
          ElMessage.success('分支已强制删除')
        } catch (e2) {
          if (e2 !== 'cancel' && e2 !== 'close') reportError(e2, t('repo.branch.forceDeleteFailed'))
        }
      } else {
        ElMessage.error(msg)
      }
    }
  }
}
</script>

<style scoped>
.branch-delete-dialog { max-height: 60vh; overflow: auto; }
.branch-list { margin-top: 12px; }
.branch-item { display: flex; gap: 8px; align-items: center; padding: 6px 0; border-bottom: 1px solid var(--el-fill-color-lighter); }
.branch-name { font-family: monospace; flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.branch-ops { flex-shrink: 0; }
</style>
