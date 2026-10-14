<template>
  <div class="repo-view" v-loading="repo.loading">
    <el-header class="topbar">
      <div class="left">
        <el-button text @click="$router.push('/')">← 返回</el-button>
        <span class="repo-name">{{ repo.status?.branch || repo.id }}</span>
        <el-tag :type="statusTagType" size="small">{{ statusLabel }}</el-tag>
        <el-tag v-if="repo.status?.merge_in_progress" type="danger" size="small">Merge in progress</el-tag>
      </div>
      <div class="right">
        <BranchSelector
          :branches="repo.branches"
          :current-branch="repo.current"
          :has-changes="hasChanges"
          @checkout="handleCheckout"
          @create="handleCreateBranch"
        />
        <el-button size="small" @click="refresh">🔄 刷新</el-button>
        <StashRestorePanel :stash="repo.stash" @apply="handleApplyStash" @drop="handleDropStash" />
      </div>
    </el-header>

    <el-container class="body">
      <el-aside width="300px" class="sidebar">
        <el-tabs v-model="leftTab">
          <el-tab-pane label="变更" name="changes">
            <ChangeFileList
              :staged="repo.status?.staged || []"
              :unstaged="repo.status?.unstaged || []"
              :untracked="repo.status?.untracked || []"
              :conflicted="repo.status?.conflicted || []"
              @open-file="openFile"
              @selection="onSelection"
              @stage-all="stageAll"
              @unstage-all="unstageAll"
            />
            <div class="ops">
              <el-button size="small" :disabled="!selectedFiles.length" @click="stageSelected">暂存选中</el-button>
              <el-button size="small" :disabled="!selectedFiles.length" @click="unstageSelected">取消暂存</el-button>
              <el-tooltip :disabled="!hasSelectedStaged" content="已暂存文件请先取消暂存" placement="top">
                <span style="display: inline-block;">
                  <el-button
                    size="small"
                    type="danger"
                    :disabled="!selectedFiles.length || hasSelectedStaged"
                    @click="discardSelected"
                  >回滚选中</el-button>
                </span>
              </el-tooltip>
            </div>
          </el-tab-pane>
          <el-tab-pane label="提交" name="commits">
            <CommitEditor
              :staged-count="repo.status?.staged?.length || 0"
              :can-commit="canCommit"
              :merge-in-progress="repo.status?.merge_in_progress"
              :detached="repo.head?.detached"
              @commit="handleCommit"
            />
            <el-divider />
            <CommitHistory
              :commits="repo.log"
              :has-more="hasMoreLog"
              @load-more="loadMoreLog"
            />
          </el-tab-pane>
          <el-tab-pane label="远程" name="remote">
            <RemotePanel
              :remotes="repo.remotes"
              :credentials="remote.credentials"
              :operating="remote.operating"
              @fetch="handleFetch"
              @pull="handlePull"
              @push="handlePush"
            />
            <el-divider />
            <el-button size="small" @click="mergeVisible = true">合并分支...</el-button>
            <el-button size="small" type="danger" v-if="repo.status?.merge_in_progress" @click="handleMergeAbort">中止合并</el-button>
            <el-divider />
            <el-button size="small" type="danger" @click="resetVisible = true">Reset...</el-button>
          </el-tab-pane>
        </el-tabs>
      </el-aside>

      <el-main class="diff-area">
        <div v-if="diffMultiHint" class="diff-hint">{{ diffMultiHint }}</div>
        <DiffViewer :diff="diffView" :empty-text="diffEmptyText" />
      </el-main>
    </el-container>

    <MergeDialog v-model="mergeVisible" :branches="repo.branches" @merge="handleMerge" />
    <ResetDialog v-model="resetVisible" @reset="handleReset" />
  </div>
</template>

<script setup>
import { computed, onMounted, ref } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { useRoute } from 'vue-router'
import { handleError } from '../api'
import { useRepoStore } from '../stores/repo'
import { useDiffStore } from '../stores/diff'
import { useRemoteStore } from '../stores/remote'
import ChangeFileList from '../components/ChangeFileList.vue'
import CommitEditor from '../components/CommitEditor.vue'
import CommitHistory from '../components/CommitHistory.vue'
import DiffViewer from '../components/DiffViewer.vue'
import BranchSelector from '../components/BranchSelector.vue'
import RemotePanel from '../components/RemotePanel.vue'
import MergeDialog from '../components/MergeDialog.vue'
import ResetDialog from '../components/ResetDialog.vue'
import StashRestorePanel from '../components/StashRestorePanel.vue'

const route = useRoute()
const repo = useRepoStore()
const diffStore = useDiffStore()
const remote = useRemoteStore()

const leftTab = ref('changes')
const mergeVisible = ref(false)
const resetVisible = ref(false)
const selectedFiles = ref([])
const selectedStaged = ref([])
const selectedUnstaged = ref([])
const selectedUntracked = ref([])
const logPage = ref(1)
const hasMoreLog = ref(true)

const hasChanges = computed(() => {
  const s = repo.status
  return s ? s.staged.length + s.unstaged.length + s.untracked.length + s.conflicted.length > 0 : false
})

const statusLabel = computed(() => {
  if (!repo.status) return '加载中...'
  if (repo.status.conflicted.length) return '有冲突'
  if (repo.status.clean) return '干净'
  return '有变更'
})

const statusTagType = computed(() => {
  if (!repo.status) return 'info'
  if (repo.status.conflicted.length) return 'danger'
  if (repo.status.clean) return 'success'
  return 'warning'
})

const canCommit = computed(() => {
  if (repo.status?.merge_in_progress) return false
  return (repo.status?.staged?.length || 0) > 0
})

const diffView = computed(() => {
  // F-02: 未跟踪文件无 diff，交给 DiffViewer 显示"新文件"空态
  if (diffStore.mode === 'untracked') return null
  if (diffStore.mode === 'staged') return diffStore.staged
  return diffStore.unstaged
})

// F-02: Diff 空态文案——区分"无选择"、"多选提示"、"未跟踪文件"
const diffEmptyText = computed(() => {
  if (diffStore.mode === 'untracked') return '新文件（未跟踪），尚未纳入版本控制'
  if (selectedFiles.value.length > 1) return `已选 ${selectedFiles.value.length} 个文件，Diff 仅支持单文件查看`
  return '选择一个变更文件查看 Diff'
})

// F-02: 多选时在 Diff 区域顶部显示提示条
const diffMultiHint = computed(() => {
  if (selectedFiles.value.length > 1) {
    return `已选 ${selectedFiles.value.length} 个文件，Diff 仅支持单文件查看，当前展示最后选中的文件`
  }
  return ''
})

onMounted(async () => {
  await repo.loadAll(route.params.id)
  await remote.loadCredentials()
  await repo.loadLog(1, 50)
})

async function refresh() {
  // force=true 绕过后端 2s 状态缓存，确保外部文件修改（编辑器/IDE/命令行）立即可见。
  // 先只刷新 status（DOM 变更列表立即更新），再在后台刷新其余数据（分支/log/远程等），
  // 这样 A14 端到端刷新性能只受 git status 耗时影响，不被 log/stash/remotes 拖慢。
  const p = repo.refreshStatus(true)
  await p
  void repo.loadAll(route.params.id, true).catch(() => {})
}

async function openFile(path, mode) {
  if (mode === 'untracked') {
    // F-02: 未跟踪文件无 diff，显示"新文件（未跟踪）"提示，不调用 diff API
    diffStore.setUntracked(path)
    return
  }
  if (mode === 'staged') {
    await diffStore.loadStaged(repo.id, path)
  } else {
    await diffStore.loadUnstaged(repo.id, path)
  }
}

function onSelection(sel) {
  selectedStaged.value = sel.staged || []
  selectedUnstaged.value = sel.unstaged || []
  selectedUntracked.value = sel.untracked || []
  selectedFiles.value = [...selectedStaged.value, ...selectedUnstaged.value, ...selectedUntracked.value]
}

// A40: 只要选中了已暂存文件，回滚操作即被禁用（提示"请先取消暂存"）。
const hasSelectedStaged = computed(() => selectedStaged.value.length > 0)

async function stageSelected() {
  try {
    await repo.stage(selectedFiles.value)
    ElMessage.success('暂存成功')
  } catch (e) {
    ElMessage.error(handleError(e, '暂存失败'))
  }
}

async function unstageSelected() {
  try {
    await repo.unstage(selectedFiles.value)
    ElMessage.success('取消暂存成功')
  } catch (e) {
    ElMessage.error(handleError(e, '取消暂存失败'))
  }
}

async function stageAll() {
  const files = [...(repo.status?.unstaged || []), ...(repo.status?.untracked || [])].map((f) => f.path)
  try {
    await repo.stage(files)
    ElMessage.success('全部暂存成功')
  } catch (e) {
    ElMessage.error(handleError(e, '暂存失败'))
  }
}

async function unstageAll() {
  const files = (repo.status?.staged || []).map((f) => f.path)
  try {
    await repo.unstage(files)
    ElMessage.success('全部取消暂存成功')
  } catch (e) {
    ElMessage.error(handleError(e, '取消暂存失败'))
  }
}

async function discardSelected() {
  // A40: 已暂存文件必须"请先取消暂存"，不参与回滚。
  if (selectedStaged.value.length > 0) {
    ElMessage.warning('已暂存文件请先取消暂存')
    return
  }
  const targets = [...selectedUnstaged.value, ...selectedUntracked.value]
  if (targets.length === 0) {
    ElMessage.warning('没有可回滚的文件（未暂存/未跟踪）')
    return
  }
  try {
    const hasUntracked = selectedUntracked.value.length > 0
    if (hasUntracked) {
      // A41: 未跟踪文件回滚属于删除操作，需要强确认。
      // B-1: 混合选择时，将已修改文件一并写入强确认文案，避免其在同一确认下被静默回滚。
      const message = selectedUnstaged.value.length > 0
        ? `将删除未跟踪文件：${selectedUntracked.value.join(', ')}\n并将以下已修改文件回滚到 HEAD：${selectedUnstaged.value.join(', ')}\n此操作不可恢复！`
        : `将删除未跟踪文件 ${selectedUntracked.value.join(', ')}，此操作不可恢复！`
      await ElMessageBox.confirm(
        message,
        '警告',
        { type: 'warning', confirmButtonText: '删除文件', cancelButtonText: '取消' }
      )
    }
    const confirm = hasUntracked // 已通过强确认对话框（删除文件）
    if (selectedUnstaged.value.length > 0 && !hasUntracked) {
      await ElMessageBox.confirm(
        `确定要回滚以下文件？\n${selectedUnstaged.value.join('\n')}`,
        '回滚变更',
        { type: 'warning', confirmButtonText: '回滚', cancelButtonText: '取消' }
      )
    }
    await repo.discard(targets, confirm)
    ElMessage.success('回滚成功')
  } catch (e) {
    if (e !== 'cancel' && e !== 'close') {
      ElMessage.error(handleError(e, '回滚失败'))
    }
  }
}

async function handleCommit({ message, description }) {
  try {
    await repo.commitChanges(message, description)
    ElMessage.success('提交成功')
  } catch (e) {
    ElMessage.error(handleError(e, '提交失败'))
  }
}

async function handleCheckout({ branch, strategy }) {
  try {
    const result = await repo.checkout(branch, strategy)
    if (result.final_state === 'kept_stashed') {
      ElMessage.warning('切换成功，但变更恢复产生冲突，已保留在 stash 中，可通过 Stash 面板恢复')
    } else {
      ElMessage.success(`已切换到 ${branch}`)
    }
  } catch (e) {
    ElMessage.error(handleError(e, '切换失败'))
  }
}

async function handleCreateBranch({ name, checkout }) {
  try {
    await repo.createBranchAndCheckout(name)
    ElMessage.success(`已创建分支 ${name}`)
  } catch (e) {
    ElMessage.error(handleError(e, '创建分支失败'))
  }
}

async function loadMoreLog() {
  logPage.value += 1
  const entries = await repo.loadLog(logPage.value, 50, true)
  hasMoreLog.value = entries.length === 50
}

async function handleFetch({ remote: name }) {
  try {
    await remote.fetchRemote(repo.id, name)
    ElMessage.success('Fetch 完成')
  } catch (e) {
    ElMessage.error(handleError(e, 'Fetch 失败'))
  }
}

async function handlePull({ remote: name, strategy }) {
  try {
    await remote.pull(repo.id, name, 'HEAD', strategy)
    await repo.loadAll(repo.id)
    ElMessage.success('Pull 完成')
  } catch (e) {
    ElMessage.error(handleError(e, 'Pull 失败'))
  }
}

async function handlePush({ remote: name, force, force_with_lease }) {
  try {
    await remote.push(repo.id, name, repo.current, force, force_with_lease)
    ElMessage.success('Push 完成')
  } catch (e) {
    ElMessage.error(handleError(e, 'Push 失败'))
  }
}

async function handleMerge({ branch, mode }) {
  try {
    await repo.merge(branch, mode)
    mergeVisible.value = false // F-03: 合并成功后才关闭对话框（emit 是同步的，不能 await）
    ElMessage.success('合并成功')
  } catch (e) {
    const msg = handleError(e, '合并失败')
    if (msg.includes('冲突')) {
      ElMessageBox.confirm('合并产生冲突，是否中止合并？', '合并冲突', {
        confirmButtonText: '中止合并',
        cancelButtonText: '保留冲突状态',
        type: 'warning',
      }).then(async () => {
        await repo.mergeAbort()
        ElMessage.success('已中止合并')
      }).catch(() => {})
    } else {
      ElMessage.error(msg)
    }
  }
}

async function handleMergeAbort() {
  try {
    await repo.mergeAbort()
    ElMessage.success('已中止合并')
  } catch (e) {
    ElMessage.error(handleError(e, '中止合并失败'))
  }
}

async function handleReset({ mode, ref }) {
  try {
    await ElMessageBox.confirm(
      `确认执行 git reset --${mode} ${ref}？\n这是破坏性操作，会移动当前分支指针。`,
      'Reset 确认',
      { type: 'warning', confirmButtonText: '确认 Reset', cancelButtonText: '取消' }
    )
    await repo.reset(mode, ref)
    resetVisible.value = false
    ElMessage.success(`Reset --${mode} 成功`)
  } catch (e) {
    if (e === 'cancel' || e === 'close') return
    ElMessage.error(handleError(e, 'Reset 失败'))
  }
}

async function handleApplyStash({ stashId, drop }) {
  try {
    await repo.applyStash(stashId, drop)
    ElMessage.success('Stash 应用成功')
  } catch (e) {
    ElMessage.error(handleError(e, '应用 Stash 失败'))
  }
}

async function handleDropStash({ stashId }) {
  try {
    await repo.dropStash(stashId)
    ElMessage.success('Stash 已删除')
  } catch (e) {
    ElMessage.error(handleError(e, '删除 Stash 失败'))
  }
}
</script>

<style scoped>
.repo-view { height: 100%; display: flex; flex-direction: column; }
.topbar { display: flex; justify-content: space-between; align-items: center; border-bottom: 1px solid #e4e7ed; padding: 0 12px; }
.topbar .left { display: flex; align-items: center; gap: 8px; }
.topbar .right { display: flex; align-items: center; gap: 8px; }
.repo-name { font-weight: 600; }
.body { flex: 1; overflow: hidden; }
.sidebar { border-right: 1px solid #e4e7ed; display: flex; flex-direction: column; }
.sidebar .ops { padding: 8px; display: flex; gap: 4px; flex-wrap: wrap; }
.diff-area { overflow: hidden; padding: 0; }
.diff-hint { padding: 6px 12px; font-size: 12px; color: #e6a23c; background: #fdf6ec; border-bottom: 1px solid #faecd8; }
</style>
