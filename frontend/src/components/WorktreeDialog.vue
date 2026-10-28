<template>
  <el-dialog
    :model-value="modelValue"
    title="Worktree 管理"
    width="640px"
    @update:model-value="$emit('update:modelValue', $event)"
  >
    <!-- Create form -->
    <el-form label-width="90px" size="small">
      <el-form-item label="目标路径">
        <el-input v-model="newPath" placeholder="如 D:/projects/my-worktree" />
      </el-form-item>
      <el-form-item label="分支来源">
        <el-radio-group v-model="createMode">
          <el-radio value="existing">从现有分支</el-radio>
          <el-radio value="new">创建新分支</el-radio>
        </el-radio-group>
      </el-form-item>
      <el-form-item v-if="createMode === 'existing'" label="分支">
        <el-select v-model="newRef" filterable size="small" style="width: 100%">
          <el-option v-for="b in branches" :key="b.name" :label="b.name" :value="b.name" />
        </el-select>
      </el-form-item>
      <el-form-item v-else label="新分支名">
        <el-input v-model="newBranchName" placeholder="新分支名称" />
      </el-form-item>
      <el-form-item>
        <el-button type="primary" :loading="creating" @click="doCreate">创建 Worktree</el-button>
      </el-form-item>
    </el-form>

    <el-divider />

    <!-- Worktree list -->
    <div v-if="!worktrees.length" class="wt-empty">
      <el-empty description="无 worktree" :image-size="40" />
    </div>
    <div v-else class="wt-list">
      <div
        v-for="wt in worktrees"
        :key="wt.path"
        class="worktree-item"
        :class="{ main: wt.main }"
      >
        <div class="wt-main-row">
          <el-tag v-if="wt.main" type="primary" size="small" style="margin-right: 4px">主</el-tag>
          <span class="wt-path" :title="wt.path">{{ wt.path }}</span>
          <span class="wt-actions">
            <el-tooltip :disabled="!wt.main" content="主工作区不可锁定" placement="top">
              <span style="display: inline-block;">
                <el-button
                  v-if="!wt.locked"
                  size="small"
                  text
                  :disabled="wt.main"
                  @click="doLock(wt.path)"
                >
                  锁定
                </el-button>
              </span>
            </el-tooltip>
            <el-button
              v-if="wt.locked"
              size="small"
              text
              @click="doUnlock(wt.path)"
            >
              解锁
            </el-button>
            <el-tooltip :disabled="!wt.main" content="主工作区不可删除" placement="top">
              <span style="display: inline-block;">
                <el-button
                  size="small"
                  text
                  type="danger"
                  :disabled="wt.main"
                  @click="doDelete(wt.path)"
                >
                  删除
                </el-button>
              </span>
            </el-tooltip>
          </span>
        </div>
        <div class="wt-sub-row">
          <el-tag v-if="wt.branch" size="small">{{ wt.branch }}</el-tag>
          <el-tag v-else-if="wt.bare" size="small" type="info">bare</el-tag>
          <el-tag v-else size="small" type="warning">detached</el-tag>
          <span class="wt-head">{{ wt.head ? wt.head.slice(0, 7) : '' }}</span>
          <span v-if="wt.locked" class="wt-locked">🔒 已锁定</span>
        </div>
      </div>
    </div>

    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">关闭</el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { ref, watch } from 'vue'
import { storeToRefs } from 'pinia'
import { ElMessage, ElMessageBox } from 'element-plus'
import { useRepoStore } from '../stores/repo'

const props = defineProps({ modelValue: Boolean })
const emit = defineEmits(['update:modelValue'])

const repo = useRepoStore()
const { branches, worktrees } = storeToRefs(repo)
const newPath = ref('')
const createMode = ref('existing')
const newRef = ref('')
const newBranchName = ref('')
const creating = ref(false)

async function doCreate() {
  if (!newPath.value) {
    ElMessage.warning('请填写目标路径')
    return
  }
  if (createMode.value === 'new' && !newBranchName.value) {
    ElMessage.warning('请填写新分支名')
    return
  }
  creating.value = true
  try {
    const ref = createMode.value === 'new' ? 'HEAD' : newRef.value
    await repo.doCreateWorktree(
      newPath.value,
      ref,
      createMode.value === 'new',
      createMode.value === 'new' ? newBranchName.value : null,
    )
    ElMessage.success('Worktree 创建成功')
    newPath.value = ''
    newBranchName.value = ''
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '创建失败')
  } finally {
    creating.value = false
  }
}

async function doDelete(path) {
  try {
    await ElMessageBox.confirm(`确认删除 worktree ${path}？`, '删除 Worktree', {
      type: 'warning',
      confirmButtonText: '删除',
      cancelButtonText: '取消',
    })
    await repo.doDeleteWorktree(path, false)
    ElMessage.success('已删除')
  } catch (e) {
    if (e === 'cancel' || e === 'close') return
    const code = e?.response?.data?.error?.code
    if (code === 'WORKSPACE_DIRTY' || code === 'WORKTREE_LOCKED') {
      // Offer force retry after strong confirmation.
      try {
        await ElMessageBox.confirm(
          '该 worktree 有未提交变更或已锁定，强制删除将丢失变更。确认强制删除？',
          '强制删除 Worktree',
          { type: 'error', confirmButtonText: '强制删除', cancelButtonText: '取消' },
        )
        await repo.doDeleteWorktree(path, true)
        ElMessage.success('已强制删除')
      } catch (e2) {
        if (e2 !== 'cancel' && e2 !== 'close') ElMessage.error(e2?.response?.data?.error?.message || '删除失败')
      }
    } else {
      ElMessage.error(e?.response?.data?.error?.message || '删除失败')
    }
  }
}

async function doLock(path) {
  try {
    await repo.doLockWorktree(path)
    ElMessage.success('已锁定')
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '锁定失败')
  }
}

async function doUnlock(path) {
  try {
    await repo.doUnlockWorktree(path)
    ElMessage.success('已解锁')
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '解锁失败')
  }
}

watch(() => props.modelValue, (v) => {
  if (v) {
    repo.loadWorktrees()
    if (branches.value.length && !newRef.value) {
      newRef.value = branches.value.find(b => b.current)?.name || branches.value[0].name
    }
  }
})
</script>

<style scoped>
.wt-empty { padding: 8px 0; }
.wt-list { max-height: 40vh; overflow: auto; border: 1px solid var(--el-border-color-lighter); border-radius: 4px; }
.worktree-item {
  padding: 8px;
  border-bottom: 1px solid var(--el-border-color-lighter);
}
.worktree-item:last-child { border-bottom: none; }
.worktree-item.main { background: var(--el-fill-color-light); }
.wt-main-row { display: flex; align-items: center; gap: 6px; }
.wt-path {
  flex: 1;
  font-family: monospace;
  font-size: 13px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.wt-actions { flex-shrink: 0; }
.wt-sub-row {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 4px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.wt-head { font-family: monospace; }
.wt-locked { color: var(--el-color-warning); }
</style>
