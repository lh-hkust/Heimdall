<template>
  <div class="repo-view" v-loading="repo.loading">
    <el-header class="topbar">
      <div class="left">
        <el-button text @click="leaveRepo">← 返回</el-button>
        <span class="repo-name">{{ repo.status?.branch || repo.id }}</span>
        <el-tag :type="statusTagType" size="small">{{ statusLabel }}</el-tag>
        <el-tag
          v-if="opInProgress"
          :type="opTagType"
          size="small"
          class="op-tag"
        >
          操作中：{{ opLabel }}
        </el-tag>
      </div>
      <div class="right">
        <el-tooltip :disabled="!opInProgress" content="Cherry-pick/Revert/Rebase 进行中" placement="bottom">
          <span style="display: inline-block;">
            <BranchSelector
              :branches="repo.branches"
              :current-branch="repo.current"
              :has-changes="hasChanges"
              :disabled="!!opInProgress"
              @checkout="handleCheckout"
              @create="handleCreateBranch"
              @delete-branch="deleteBranchVisible = true"
            />
          </span>
        </el-tooltip>
        <el-dropdown trigger="click" size="small" @command="onRepoMgmt">
          <el-button size="small">
            仓库管理
          </el-button>
          <template #dropdown>
            <el-dropdown-menu>
              <el-dropdown-item command="worktree">Worktree</el-dropdown-item>
              <el-dropdown-item command="submodule">子模块</el-dropdown-item>
            </el-dropdown-menu>
          </template>
        </el-dropdown>
        <el-tooltip :disabled="!opInProgress" content="Cherry-pick/Revert/Rebase 进行中" placement="bottom">
          <span style="display: inline-block;">
            <el-button size="small" text :disabled="!!opInProgress" @click="stashVisible = true">
              <el-icon><Coin /></el-icon>&nbsp;Stash ({{ repo.stash.length }})
            </el-button>
          </span>
        </el-tooltip>
        <el-button size="small" text @click="tagVisible = true">
          <el-icon><PriceTag /></el-icon>&nbsp;Tags ({{ repo.tags.length }})
        </el-button>
        <el-button size="small" @click="refresh">
          <el-icon><Refresh /></el-icon>&nbsp;刷新
        </el-button>
      </div>
    </el-header>

    <el-alert
      v-if="showNonGitBanner"
      title="非 Git 目录"
      type="warning"
      show-icon
      :closable="false"
      class="non-git-banner"
    >
      <template #default>
        <span>当前目录不是 Git 仓库，Git 功能不可用。</span>
        <el-button
          size="small"
          type="primary"
          :loading="initLoading"
          style="margin-left: 12px;"
          @click="initCurrentProject"
        >
          初始化 Git 仓库
        </el-button>
      </template>
    </el-alert>

    <el-container v-if="!showNonGitBanner" class="body">
      <el-aside width="300px" class="sidebar">
        <el-tabs v-model="leftTab">
          <el-tab-pane label="变更" name="changes">
            <OperationBanner
              :op="opInProgress"
              :conflicted-count="(repo.status?.conflicted || []).length"
              :loading="opActionLoading"
              @abort="handleOpAbort"
              @continue="handleOpContinue"
              @skip="handleOpSkip"
            />
            <ChangeFileList
              :staged="repo.status?.staged || []"
              :unstaged="repo.status?.unstaged || []"
              :untracked="repo.status?.untracked || []"
              :conflicted="repo.status?.conflicted || []"
              @open-file="openFile"
              @open-editor="openInEditor"
              @selection="onSelection"
              @stage-all="stageAll"
              @unstage-all="unstageAll"
              @ignore="handleIgnoreFile"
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
              <el-button size="small" text @click="gitignoreVisible = true">
                .gitignore
              </el-button>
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
            <div class="history-head">
              <span>提交历史</span>
              <el-button
                size="small"
                text
                :disabled="repo.head?.detached || !!opInProgress"
                @click="rebaseVisible = true"
              >
                <el-icon><EditPen /></el-icon>&nbsp;交互式 Rebase
              </el-button>
              <el-button size="small" text @click="showGraph">
                <el-icon><MapLocation /></el-icon>&nbsp;日志图
              </el-button>
            </div>
            <CommitHistory
              :commits="repo.log"
              :has-more="hasMoreLog"
              :busy="!!opInProgress"
              @load-more="loadMoreLog"
              @cherry-pick="handleCommitCherryPick"
              @revert="handleCommitRevert"
              @select="handleCommitSelect"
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
              @manage="remoteManageVisible = true"
            />
            <el-divider />
            <el-tooltip :disabled="!opInProgress" content="Cherry-pick/Revert/Rebase 进行中" placement="top">
              <span style="display: inline-block;">
                <el-button size="small" :disabled="!!opInProgress" @click="mergeVisible = true">合并分支...</el-button>
              </span>
            </el-tooltip>
            <el-button size="small" type="danger" v-if="opInProgress === 'merge'" @click="handleOpAbort">中止合并</el-button>
            <el-divider />
            <el-tooltip :disabled="!opInProgress" content="Cherry-pick/Revert/Rebase 进行中" placement="top">
              <span style="display: inline-block;">
                <el-button size="small" type="danger" :disabled="!!opInProgress" @click="resetVisible = true">Reset...</el-button>
              </span>
            </el-tooltip>
          </el-tab-pane>
          <el-tab-pane label="搜索" name="search">
            <div class="search-panel">
              <el-input
                v-model="searchQuery"
                placeholder="搜索文件名..."
                size="small"
                clearable
                :maxlength="256"
                @input="onSearchInput"
                @clear="searchResults = []"
              >
                <template #prepend>
                  <el-select v-model="searchMode" style="width: 90px">
                    <el-option label="文件名" value="filename" />
                    <el-option label="全文" value="content" />
                  </el-select>
                </template>
              </el-input>
              <div v-if="searchLoading" class="search-loading">
                <el-icon class="is-loading"><Loading /></el-icon>&nbsp;搜索中...
              </div>
              <div v-else-if="searchResults.length === 0 && searchQuery" class="search-empty">
                无匹配结果
              </div>
              <div v-else class="search-results">
                <div
                  v-for="(item, idx) in searchResults"
                  :key="idx"
                  class="search-result-item"
                >
                  <span class="result-path">{{ item.path }}</span>
                  <span v-if="item.line" class="result-line">:{{ item.line }}</span>
                  <div v-if="item.snippet" class="result-snippet">{{ item.snippet }}</div>
                </div>
              </div>
            </div>
          </el-tab-pane>
        </el-tabs>
      </el-aside>

      <el-main class="diff-area">
        <template v-if="mainView === 'conflict'">
          <ConflictViewer
            :conflict="repo.conflict"
            @save="handleConflictSave"
            @resolve-binary="handleResolveBinary"
          />
        </template>
        <template v-else-if="mainView === 'graph'">
          <!-- 3.3.4-a VcsLog 框架——切换为新 VcsLogGraphTable（D11/D39 决策） -->
          <!-- 旧 LogGraph.vue 保留 1 release 周期（标记 deprecated），1 release 后删除 -->
          <VcsLogGraphTable
            :log-id="currentLogId"
            :visible-graph="currentVisibleGraph"
            :is-loading="graphLoading"
            :load-error="null"
            @select-commit="handleCommitSelect"
            @load-more="loadMoreGraph"
          />
        </template>
        <template v-else-if="mainView === 'blame'">
          <BlameView
            :path="diffStore.currentPath"
            :lines="repo.blame"
            :has-more="repo.blameHasMore"
            :loading="blameLoading"
            :disabled-reason="blameDisabledReason"
            @load-more="loadMoreBlame"
            @back-diff="mainView = 'diff'"
          />
        </template>
        <template v-else-if="mainView === 'editor'">
          <EditorArea
            :project-id="repo.id"
            @empty="mainView = 'diff'"
          />
        </template>
        <template v-else>
          <MainAreaHeader
            :path="diffStore.currentPath"
            :mode="diffStore.mode"
            :count="selectedLineCount"
            :blameable="blameable"
            :view="mainView"
            @blame="openBlame"
            @close="closeFile"
          >
            <template #actions>
              <el-button
                v-if="diffStore.mode === 'unstaged'"
                size="small"
                :disabled="!selectedLines.length || !lineOpsEnabled"
                @click="doLineStage('stage')"
              >暂存选中行</el-button>
              <el-button
                v-if="diffStore.mode === 'staged'"
                size="small"
                :disabled="!selectedLines.length || !lineOpsEnabled"
                @click="doLineStage('unstage')"
              >取消暂存选中行</el-button>
              <el-button
                v-if="diffStore.mode === 'unstaged'"
                size="small"
                type="danger"
                :disabled="!selectedLines.length || !lineOpsEnabled"
                @click="doLineStage('revert')"
              >回滚选中行</el-button>
            </template>
          </MainAreaHeader>
          <div v-if="diffMultiHint" class="diff-hint">{{ diffMultiHint }}</div>
          <DiffViewer
            :diff="diffView"
            :empty-text="diffEmptyText"
            :selectable="lineOpsEnabled"
            :selected-keys="selectedKeys"
            @select="onLineSelect"
          />
        </template>
      </el-main>
    </el-container>

    <MergeDialog v-model="mergeVisible" :branches="repo.branches" @merge="handleMerge" />
    <ResetDialog v-model="resetVisible" @reset="handleReset" />
    <RebaseDialog v-model="rebaseVisible" @done="afterOp" />
    <WorktreeDialog v-model="worktreeVisible" />
    <SubmoduleDialog v-model="submoduleVisible" />
    <RemoteManageDialog v-model="remoteManageVisible" />
    <GitignoreDialog v-model="gitignoreVisible" />
    <CommitDetailDrawer
      v-model="commitDetailVisible"
      :commit="commitDetailData"
      :busy="!!opInProgress"
      @cherry-pick="handleCommitCherryPick"
      @revert="handleCommitRevert"
    />
    <StashDialog
      v-model="stashVisible"
      :stash="repo.stash"
      :can-stash="hasChanges"
      :repo-id="repo.id"
      @create="handleCreateStash"
      @apply="handleApplyStash"
      @drop="handleDropStash"
    />
    <TagDialog
      v-model="tagVisible"
      :tags="repo.tags"
      :has-remote="(repo.remotes || []).length > 0"
      @create="handleCreateTag"
      @push="handlePushTag"
      @delete="handleDeleteTag"
      @delete-remote="handleDeleteRemoteTag"
    />
    <BranchDeleteDialog
      v-model="deleteBranchVisible"
      :branches="repo.branches"
      @delete="handleDeleteBranch"
      @delete-force="(name) => handleDeleteBranch(name, true)"
    />
  </div>
</template>

<script setup>
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { Coin, EditPen, MapLocation, PriceTag, Refresh, Loading } from '@element-plus/icons-vue'
import { handleError, getViewState, putViewState, getProject, initRepo, searchFilename, searchContent } from '../api'
import { useRepoStore } from '../stores/repo'
import { useDiffStore } from '../stores/diff'
import { useRemoteStore } from '../stores/remote'
import { useProjectStore } from '../stores/project'
import ChangeFileList from '../components/ChangeFileList.vue'
import CommitEditor from '../components/CommitEditor.vue'
import CommitHistory from '../components/CommitHistory.vue'
import DiffViewer from '../components/DiffViewer.vue'
import BranchSelector from '../components/BranchSelector.vue'
import RemotePanel from '../components/RemotePanel.vue'
import MergeDialog from '../components/MergeDialog.vue'
import ResetDialog from '../components/ResetDialog.vue'
import MainAreaHeader from '../components/MainAreaHeader.vue'
import ConflictViewer from '../components/ConflictViewer.vue'
import LogGraph from '../components/LogGraph.vue'
// 3.3.4-a VcsLog 框架——新 VcsLogGraphTable 替代旧 LogGraph（D11/D39 决策）
import VcsLogGraphTable from '../components/vcs-log/VcsLogGraphTable.vue'
import BlameView from '../components/BlameView.vue'
import EditorArea from '../components/editor/EditorArea.vue'
import { useEditorStore } from '../stores/editor'
import StashDialog from '../components/StashDialog.vue'
import TagDialog from '../components/TagDialog.vue'
import BranchDeleteDialog from '../components/BranchDeleteDialog.vue'
import OperationBanner from '../components/OperationBanner.vue'
import RebaseDialog from '../components/RebaseDialog.vue'
import WorktreeDialog from '../components/WorktreeDialog.vue'
import SubmoduleDialog from '../components/SubmoduleDialog.vue'
import RemoteManageDialog from '../components/RemoteManageDialog.vue'
import GitignoreDialog from '../components/GitignoreDialog.vue'
import CommitDetailDrawer from '../components/CommitDetailDrawer.vue'

const props = defineProps({
  projectId: { type: String, default: '' },
})
const emit = defineEmits(['leave-repo', 'open-settings'])

// 优先使用 prop 传入的 projectId，回退到路由参数（兼容旧路由模式）
const projectId = computed(() => props.projectId || '')
const repo = useRepoStore()
const diffStore = useDiffStore()
const remote = useRemoteStore()
const editorStore = useEditorStore()
const projectStore = useProjectStore()

// 非 Git 项目降级状态（T0: 3.1.2）：基于 is_git_repo 显示提示 + init 按钮
const isNonGitProject = ref(false)
const projectPath = ref('')
const initLoading = ref(false)

const showNonGitBanner = computed(() => isNonGitProject.value === true)

const leftTab = ref('changes')
const mergeVisible = ref(false)
const resetVisible = ref(false)
const stashVisible = ref(false)
const tagVisible = ref(false)
const deleteBranchVisible = ref(false)
// Phase 3 dialogs / state.
const rebaseVisible = ref(false)
const worktreeVisible = ref(false)
const submoduleVisible = ref(false)
const remoteManageVisible = ref(false)

// 文件搜索状态（3.2.3）
const searchQuery = ref('')
const searchMode = ref('filename')
const searchResults = ref([])
const searchLoading = ref(false)
let searchDebounce = null

function onSearchInput() {
  if (searchDebounce) clearTimeout(searchDebounce)
  if (!searchQuery.value.trim()) {
    searchResults.value = []
    return
  }
  searchDebounce = setTimeout(doSearch, 300)
}

async function doSearch() {
  const q = searchQuery.value.trim()
  if (!q) {
    searchResults.value = []
    return
  }
  searchLoading.value = true
  try {
    if (searchMode.value === 'filename') {
      const res = await searchFilename(projectId.value, q)
      searchResults.value = (res?.results || []).map((r) => ({ path: r.path, line: null, snippet: null }))
    } else {
      const res = await searchContent(projectId.value, q)
      searchResults.value = res?.results || []
    }
  } catch {
    searchResults.value = []
  } finally {
    searchLoading.value = false
  }
}
const gitignoreVisible = ref(false)
const commitDetailVisible = ref(false)
const commitDetailData = ref(null)
const opActionLoading = ref(false)
const selectedFiles = ref([])
const selectedStaged = ref([])
const selectedUnstaged = ref([])
const selectedUntracked = ref([])
const logPage = ref(1)
const hasMoreLog = ref(true)

// Phase 2: main view switching + line selection.
const mainView = ref('diff') // diff | conflict | graph | blame | editor
// 项目树点击文件 → editorStore.openFile 设置 activeTab → watch 自动切换到编辑器视图
// 跨 change 协同：editor-framework 的 EditorArea 渲染在 mainView === 'editor' 时激活
watch(() => editorStore.activeTab, (tab) => {
  if (tab) mainView.value = 'editor'
})
const selectedLineKeys = ref([])
const selectedLineAnchor = ref(null)
const graphLoading = ref(false)
// 3.3.4-a VcsLog 框架——currentLogId/currentVisibleGraph（简化版，从 vcsLog store 读取）
const currentLogId = ref(null)
const currentVisibleGraph = computed(() => null) // 3.4.2 GitLogProvider 实现后填充
// mainView='graph' 时自动创建/激活 VcsLog Tab
watch(mainView, (newView) => {
  if (newView === 'graph' && !currentLogId.value) {
    // 简化版：直接生成 logId，不通过 editor store（避免 VcsLog Tab 与 graph 视图冲突）
    currentLogId.value = crypto.randomUUID()
  }
})
const blameLoading = ref(false)
const savedViewState = ref(null)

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
  if (opInProgress.value) return false
  return (repo.status?.staged?.length || 0) > 0
})

// Phase 3: unified operation-in-progress discriminator.
const opInProgress = computed(() => repo.status?.op_in_progress || repo.head?.op_in_progress || null)
const OP_LABELS = { merge: 'Merge', rebase: 'Rebase', 'cherry-pick': 'Cherry-pick', revert: 'Revert' }
const opLabel = computed(() => OP_LABELS[opInProgress.value] || '操作')
const opTagType = computed(() => {
  if (opInProgress.value === 'merge' || opInProgress.value === 'rebase') return 'warning'
  return 'danger'
})

function onRepoMgmt(cmd) {
  if (cmd === 'worktree') worktreeVisible.value = true
  else if (cmd === 'submodule') submoduleVisible.value = true
  else if (cmd === 'gitignore') gitignoreVisible.value = true
}

async function handleOpAbort() {
  opActionLoading.value = true
  try {
    const op = opInProgress.value
    if (op === 'cherry-pick') { await repo.doCherryPickAbort(); ElMessage.success('已中止 Cherry-pick') }
    else if (op === 'revert') { await repo.doRevertAbort(); ElMessage.success('已中止 Revert') }
    else if (op === 'rebase') { await repo.rebaseAbort(); ElMessage.success('已中止变基') }
    else if (op === 'merge') { await repo.mergeAbort(); ElMessage.success('已中止合并') }
    await repo.refreshStatus(true)
  } catch (e) {
    ElMessage.error(handleError(e, '中止失败'))
  } finally {
    opActionLoading.value = false
  }
}

async function handleOpContinue() {
  opActionLoading.value = true
  try {
    const op = opInProgress.value
    if (op === 'cherry-pick') { await repo.doCherryPickContinue(); ElMessage.success('Cherry-pick 已继续') }
    else if (op === 'revert') { await repo.doRevertContinue(); ElMessage.success('Revert 已继续') }
    else if (op === 'rebase') { await repo.rebaseContinue(); ElMessage.success('变基已继续') }
    await repo.refreshStatus(true)
  } catch (e) {
    const code = e?.response?.data?.error?.code
    if (code === 'EMPTY_COMMIT') {
      ElMessageBox.confirm('操作产生空提交，是否跳过？', '空提交', {
        type: 'warning',
        confirmButtonText: '跳过',
        cancelButtonText: '取消',
      }).then(async () => {
        await handleOpSkip()
      }).catch(() => {})
      return
    }
    ElMessage.error(handleError(e, '继续失败'))
  } finally {
    opActionLoading.value = false
  }
}

async function handleOpSkip() {
  opActionLoading.value = true
  try {
    const op = opInProgress.value
    if (op === 'cherry-pick') { await repo.doCherryPickSkip(); ElMessage.success('已跳过') }
    else if (op === 'revert') { await repo.doRevertSkip(); ElMessage.success('已跳过') }
    await repo.refreshStatus(true)
  } catch (e) {
    ElMessage.error(handleError(e, '跳过失败'))
  } finally {
    opActionLoading.value = false
  }
}

async function afterOp() {
  await repo.refreshStatus(true)
}

async function handleCommitCherryPick(commit) {
  if (opInProgress.value) { ElMessage.warning('有其他操作进行中'); return }
  try {
    await repo.doCherryPick([commit.hash])
    ElMessage.success('Cherry-pick 完成')
  } catch (e) {
    const code = e?.response?.data?.error?.code
    if (code === 'CONFLICT') {
      ElMessageBox.alert('Cherry-pick 产生冲突，请在变更面板处理', '冲突', { type: 'warning' })
      leftTab.value = 'changes'
      await repo.refreshStatus(true)
    } else if (code === 'EMPTY_COMMIT') {
      ElMessageBox.confirm('该提交为空，是否跳过？', '空提交', {
        type: 'warning',
        confirmButtonText: '跳过',
        cancelButtonText: '中止',
      }).then(async () => {
        await handleOpSkip()
      }).catch(async () => {
        await handleOpAbort()
      })
    } else {
      ElMessage.error(handleError(e, 'Cherry-pick 失败'))
    }
  }
}

async function handleCommitRevert(commit) {
  if (opInProgress.value) { ElMessage.warning('有其他操作进行中'); return }
  try {
    await repo.doRevert([commit.hash])
    ElMessage.success('Revert 完成')
  } catch (e) {
    const code = e?.response?.data?.error?.code
    if (code === 'CONFLICT') {
      ElMessageBox.alert('Revert 产生冲突，请在变更面板处理', '冲突', { type: 'warning' })
      leftTab.value = 'changes'
      await repo.refreshStatus(true)
    } else if (code === 'EMPTY_COMMIT') {
      ElMessageBox.confirm('该提交为空，是否跳过？', '空提交', {
        type: 'warning',
        confirmButtonText: '跳过',
        cancelButtonText: '中止',
      }).then(async () => {
        await handleOpSkip()
      }).catch(async () => {
        await handleOpAbort()
      })
    } else {
      ElMessage.error(handleError(e, 'Revert 失败'))
    }
  }
}

function handleCommitSelect(commit) {
  // 展示提交详情：用 CommitDetailDrawer 替代 ElMessageBox 降级方案，
  // 支持查看详情 + 直接发起 Cherry-pick/Revert。
  commitDetailData.value = commit
  commitDetailVisible.value = true
}

async function handleIgnoreFile(filePath) {
  try {
    await repo.doAddGitignoreRules([filePath])
    ElMessage.success(`${filePath} 已加入 .gitignore`)
  } catch (e) {
    ElMessage.error(handleError(e, '添加 .gitignore 失败'))
  }
}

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

// ---- Phase 2: line staging support ----

// Line ops are enabled only for a tracked, non-binary file in a diffable mode.
const lineOpsEnabled = computed(() => {
  if (!diffStore.currentPath) return false
  const mode = diffStore.mode
  if (mode !== 'unstaged' && mode !== 'staged') return false
  const diff = mode === 'staged' ? diffStore.staged : diffStore.unstaged
  if (!diff || diff.binary) return false
  // Untracked files have no HEAD baseline.
  const s = repo.status
  const untracked = (s?.untracked || []).some((f) => f.path === diffStore.currentPath)
  if (untracked) return false
  return true
})

const blameable = computed(() => {
  if (!diffStore.currentPath || diffStore.mode === 'untracked') return false
  const s = repo.status
  const untracked = (s?.untracked || []).some((f) => f.path === diffStore.currentPath)
  if (untracked) return false
  return true
})

const blameDisabledReason = computed(() => {
  if (!diffStore.currentPath) return ''
  const s = repo.status
  const untracked = (s?.untracked || []).some((f) => f.path === diffStore.currentPath)
  if (untracked) return '文件尚未提交，无法 Blame'
  const diff = diffStore.mode === 'staged' ? diffStore.staged : diffStore.unstaged
  if (diff?.binary) return '二进制文件无法 Blame'
  return ''
})

// Convert selected row keys to line ranges (side + absolute line numbers).
const selectedLines = computed(() => {
  const diff = diffStore.mode === 'staged' ? diffStore.staged : diffStore.unstaged
  if (!diff) return []
  const out = []
  for (const key of selectedLineKeys.value) {
    // key format: l{li} (left/delete line) or r{ri} (right/add line) or c{li}-{ri}
    if (key.startsWith('l')) {
      const li = parseInt(key.slice(1), 10)
      const line = diff.left_lines[li]
      if (line && line.kind === '-' && line.left_number != null) {
        out.push({ side: 'left', from: line.left_number, to: line.left_number })
      }
    } else if (key.startsWith('r')) {
      const ri = parseInt(key.slice(1), 10)
      const line = diff.right_lines[ri]
      if (line && line.kind === '+' && line.right_number != null) {
        out.push({ side: 'right', from: line.right_number, to: line.right_number })
      }
    }
  }
  return out
})

const selectedLineCount = computed(() => (selectedLineKeys.value.length ? `已选 ${selectedLineKeys.value.length} 行` : ''))
const selectedKeys = computed(() => selectedLineKeys.value)

function onLineSelect({ key, mode, anchor }) {
  if (mode === 'replace') {
    selectedLineKeys.value = [key]
    selectedLineAnchor.value = key
  } else if (mode === 'toggle') {
    if (selectedLineKeys.value.includes(key)) {
      selectedLineKeys.value = selectedLineKeys.value.filter((k) => k !== key)
    } else {
      selectedLineKeys.value = [...selectedLineKeys.value, key]
    }
  } else if (mode === 'range') {
    // Range between anchor and key (in selection order — use row indices).
    selectedLineKeys.value = rangeBetween(anchor || selectedLineAnchor.value, key)
  } else if (mode === 'drag') {
    selectedLineKeys.value = rangeBetween(selectedLineAnchor.value, key)
  }
}

function rangeBetween(a, b) {
  const diff = diffStore.mode === 'staged' ? diffStore.staged : diffStore.unstaged
  if (!diff) return []
  const keys = []
  const allLeft = diff.left_lines.map((_, i) => `l${i}`)
  const allRight = diff.right_lines.map((_, i) => `r${i}`)
  const order = [...allLeft, ...allRight] // approximate order
  const ia = order.indexOf(a)
  const ib = order.indexOf(b)
  if (ia < 0 || ib < 0) return [b]
  const lo = Math.min(ia, ib)
  const hi = Math.max(ia, ib)
  for (let i = lo; i <= hi; i++) {
    const k = order[i]
    if (k.startsWith('l')) {
      const li = parseInt(k.slice(1), 10)
      const line = diff.left_lines[li]
      if (line.kind === '-') keys.push(k)
    } else {
      const ri = parseInt(k.slice(1), 10)
      const line = diff.right_lines[ri]
      if (line.kind === '+') keys.push(k)
    }
  }
  return keys
}

async function doLineStage(action) {
  if (!selectedLines.value.length) {
    ElMessage.warning('请先选择变更行')
    return
  }
  try {
    await repo.stageLines(diffStore.currentPath, action, selectedLines.value)
    ElMessage.success(action === 'stage' ? '行级暂存成功' : action === 'unstage' ? '行级取消暂存成功' : '行级回滚成功')
    selectedLineKeys.value = []
    // Reload the diff for the current mode.
    if (diffStore.mode === 'staged') {
      await diffStore.loadStaged(repo.id, diffStore.currentPath)
    } else {
      await diffStore.loadUnstaged(repo.id, diffStore.currentPath)
    }
  } catch (e) {
    ElMessage.error(handleError(e, '行级操作失败'))
  }
}

// ---- Phase 2: conflict resolution ----

/** 双击文件在编辑器中打开（编辑器框架 3.2.2） */
async function openInEditor(path) {
  mainView.value = 'editor'
  try {
    await editorStore.openFile(repo.id, path)
    document.title = `${path.split('/').pop()} — ${projectStore.current?.name || 'Heimdall'}`
  } catch (e) {
    ElMessage.error(handleError(e, '打开文件失败'))
  }
}

async function openFile(path, mode) {
  if (mode === 'conflict') {
    mainView.value = 'conflict'
    try {
      // Record the conflict file's own path so save/resolve always targets the
      // conflict file, never a previously-opened diff file (P0 fix).
      diffStore.currentPath = path
      await repo.loadConflict(path)
    } catch (e) {
      ElMessage.error(handleError(e, '加载冲突失败'))
    }
    return
  }
  mainView.value = 'diff'
  selectedLineKeys.value = []
  if (mode === 'untracked') {
    diffStore.setUntracked(path)
    return
  }
  if (mode === 'staged') {
    await diffStore.loadStaged(repo.id, path)
  } else {
    await diffStore.loadUnstaged(repo.id, path)
  }
}

async function handleConflictSave(payload) {
  const conflictPath = repo.conflict?.path || diffStore.currentPath
  if (!conflictPath) {
    ElMessage.error('未找到冲突文件路径')
    return
  }
  try {
    // 支持两种 payload：{ choices: [...] }（per-block 行级采纳）或 { choice }（整文件）。
    if (payload && Array.isArray(payload.choices) && payload.choices.length) {
      await repo.resolveConflict(conflictPath, { choices: payload.choices })
    } else if (payload && payload.choice) {
      await repo.resolveConflict(conflictPath, { choices: [{ choice: payload.choice }] })
    } else {
      ElMessage.error('缺少冲突解决选择')
      return
    }
    ElMessage.success('冲突已解决并标记')
    mainView.value = 'diff'
  } catch (e) {
    ElMessage.error(handleError(e, '保存冲突解决失败'))
  }
}

async function handleResolveBinary(side) {
  const conflictPath = repo.conflict?.path || diffStore.currentPath
  if (!conflictPath) {
    ElMessage.error('未找到冲突文件路径')
    return
  }
  try {
    await repo.resolveConflict(conflictPath, { choices: [{ choice: side }] })
    ElMessage.success('冲突已解决')
    mainView.value = 'diff'
  } catch (e) {
    ElMessage.error(handleError(e, '解决失败'))
  }
}

async function handleRebaseAbort() {
  try {
    await repo.rebaseAbort()
    ElMessage.success('已中止变基')
  } catch (e) {
    ElMessage.error(handleError(e, '中止变基失败'))
  }
}

async function handleRebaseContinue() {
  try {
    await repo.rebaseContinue()
    ElMessage.success('变基继续完成')
  } catch (e) {
    ElMessage.error(handleError(e, '继续变基失败'))
  }
}

// ---- Phase 2: log graph ----

function showGraph() {
  mainView.value = 'graph'
  if (!repo.graph.length) loadMoreGraph()
}

async function loadMoreGraph() {
  graphLoading.value = true
  try {
    const page = repo.graph.length ? repo.graphPage + 1 : 1
    await repo.loadGraph(page, 100, repo.graph.length > 0)
  } catch (e) {
    ElMessage.error(handleError(e, '加载日志图失败'))
  } finally {
    graphLoading.value = false
  }
}

// ---- Phase 2: blame ----

async function openBlame() {
  if (!diffStore.currentPath) return
  repo.resetBlame()
  mainView.value = 'blame'
  await loadMoreBlame()
}

async function loadMoreBlame() {
  if (!diffStore.currentPath || blameLoading.value) return
  blameLoading.value = true
  try {
    const from = repo.blameFrom + 1
    const to = from + 499
    const lines = await repo.loadBlame(diffStore.currentPath, from, to)
    // 返回 0 行（如 from/to 超出文件末尾）时终止分页，避免 hasMore 恒真死循环。
    if (!lines.length) {
      repo.blameHasMore = false
    } else {
      repo.blameHasMore = lines.length >= 500
    }
  } catch (e) {
    ElMessage.error(handleError(e, '加载 Blame 失败'))
  } finally {
    blameLoading.value = false
  }
}

// ---- Phase 2: stash/tag/branch delete ----

async function handleCreateStash({ message, include_untracked }) {
  await repo.createStash(message, include_untracked)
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

async function handleCreateTag({ name, ref }) {
  try {
    await repo.createTag(name, ref)
    ElMessage.success(`Tag ${name} 创建成功`)
  } catch (e) {
    ElMessage.error(handleError(e, 'Tag 创建失败'))
  }
}

async function handlePushTag(tag) {
  try {
    await repo.pushTag(tag.name)
    ElMessage.success(`Tag ${tag.name} 推送成功`)
  } catch (e) {
    ElMessage.error(handleError(e, 'Tag 推送失败'))
  }
}

async function handleDeleteTag(tag) {
  try {
    await repo.deleteTag(tag.name)
    ElMessage.success(`Tag ${tag.name} 已删除`)
  } catch (e) {
    ElMessage.error(handleError(e, 'Tag 删除失败'))
  }
}

async function handleDeleteRemoteTag(tag) {
  // Delete remote first, then local: remote failure aborts local deletion
  // (spec: 远程 tag 删除先删远程后删本地).
  try {
    await repo.doDeleteRemoteTag(tag.name, 'origin')
    await repo.deleteTag(tag.name)
    ElMessage.success(`Tag ${tag.name} 本地与远程已删除`)
  } catch (e) {
    ElMessage.error(handleError(e, '远程 Tag 删除失败'))
  }
}

async function handleDeleteBranch(name, force = false) {
  try {
    await repo.deleteBranch(name, force)
    ElMessage.success(`分支 ${name} 已删除`)
  } catch (e) {
    const msg = handleError(e, '删除分支失败')
    if (msg.includes('未合并') && !force) {
      ElMessageBox.confirm(
        `${msg}\n\n强制删除将丢失这些提交，此操作不可恢复！`,
        '强制删除分支',
        { confirmButtonText: '强制删除', cancelButtonText: '取消', type: 'warning' }
      ).then(async () => {
        await repo.deleteBranch(name, true)
        ElMessage.success(`分支 ${name} 已强制删除`)
      }).catch(() => {})
    } else {
      ElMessage.error(msg)
    }
  }
}

function closeFile() {
  diffStore.clear()
  selectedLineKeys.value = []
}

// ---- Phase 2: view-state save/restore ----

function buildViewState() {
  return {
    leftTab: leftTab.value,
    diffMode: diffStore.mode,
    currentFile: diffStore.currentPath,
    graphOpen: mainView.value === 'graph',
  }
}

async function restoreViewState() {
  try {
    const vs = await getViewState(projectId.value)
    savedViewState.value = vs
    if (vs.leftTab) leftTab.value = vs.leftTab
    if (vs.currentFile && vs.diffMode) {
      // Validate the file still exists in the current status lists.
      const s = repo.status
      const exists = s && (s.staged.concat(s.unstaged, s.untracked, s.conflicted)).some((f) => f.path === vs.currentFile)
      if (exists) {
        await openFile(vs.currentFile, vs.diffMode === 'staged' ? 'staged' : vs.diffMode === 'untracked' ? 'untracked' : 'unstaged')
      }
    }
    if (vs.graphOpen) showGraph()
  } catch (e) {
    // Silent restore failure — treat as no saved state.
  }
}

function leaveRepo() {
  saveViewState()
  emit('leave-repo')
}

function saveViewState() {
  try {
    putViewState(projectId.value, buildViewState()).catch(() => {})
  } catch (e) {
    // Silent save failure.
  }
}

async function checkProjectGitState() {
  try {
    const project = await getProject(projectId.value)
    isNonGitProject.value = project.is_git_repo === false
    projectPath.value = project.path || ''
  } catch (e) {
    // Project lookup failure: default to git view.
    isNonGitProject.value = false
  }
}

async function initCurrentProject() {
  initLoading.value = true
  try {
    await initRepo(projectPath.value)
    ElMessage.success('Git 仓库初始化完成')
    isNonGitProject.value = false
    await repo.loadAll(projectId.value)
    await repo.loadLog(1, 50)
  } catch (e) {
    ElMessage.error(handleError(e, '初始化失败'))
  } finally {
    initLoading.value = false
  }
}

onMounted(async () => {
  await checkProjectGitState()
  // 非 Git 项目：跳过 Git 依赖接口加载，显示降级 UI
  if (isNonGitProject.value) return
  await repo.loadAll(projectId.value)
  await remote.loadCredentials()
  await repo.loadLog(1, 50)
  await repo.loadTags()
  await restoreViewState()
})

onUnmounted(() => {
  saveViewState()
})

async function refresh() {
  // 非 Git 项目：刷新时重新检测 git 状态
  if (isNonGitProject.value) {
    await checkProjectGitState()
    if (!isNonGitProject.value) {
      await repo.loadAll(projectId.value)
      await repo.loadLog(1, 50)
    }
    return
  }
  // force=true 绕过后端 2s 状态缓存，确保外部文件修改（编辑器/IDE/命令行）立即可见。
  // 仅调用 loadAll（内部已包含 status 请求）——避免 refreshStatus + loadAll 双请求
  // 模式导致的乱序覆盖与原子性破坏（与 App.vue onRefresh 同一反模式修复）。
  await repo.loadAll(projectId.value, true)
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
    if (handleAuthError(e)) return
    ElMessage.error(handleError(e, 'Fetch 失败'))
  }
}

async function handlePull({ remote: name, strategy }) {
  try {
    await remote.pull(repo.id, name, 'HEAD', strategy)
    await repo.loadAll(repo.id)
    ElMessage.success('Pull 完成')
  } catch (e) {
    if (handleAuthError(e)) return
    ElMessage.error(handleError(e, 'Pull 失败'))
  }
}

async function handlePush({ remote: name, force, force_with_lease }) {
  try {
    await remote.push(repo.id, name, repo.current, force, force_with_lease)
    ElMessage.success('Push 完成')
  } catch (e) {
    if (handleAuthError(e)) return
    ElMessage.error(handleError(e, 'Push 失败'))
  }
}

// T0: 3.1.5 凭证存储——认证失败检测（A11）
function handleAuthError(e) {
  const msg = handleError(e, '')
  if (msg.includes('认证失败') || msg.includes('凭证可能已过期') || msg.includes('AUTHENTICATION_FAILED')) {
    ElMessageBox.confirm(
      '认证失败，凭证可能已过期或未配置。是否前往凭证管理重新输入？',
      '认证失败',
      { confirmButtonText: '前往设置', cancelButtonText: '取消', type: 'warning' },
    ).then(() => {
      emit('open-settings')
    }).catch(() => {})
    return true
  }
  return false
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

</script>

<style scoped>
.repo-view { height: 100%; display: flex; flex-direction: column; }
.topbar { display: flex; justify-content: space-between; align-items: center; border-bottom: 1px solid var(--el-border-color-lighter); padding: 0 12px; }
.topbar .left { display: flex; align-items: center; gap: 8px; }
.topbar .right { display: flex; align-items: center; gap: 8px; }
.repo-name { font-weight: 600; }
.body { flex: 1; overflow: hidden; }
.sidebar { border-right: 1px solid var(--el-border-color-lighter); display: flex; flex-direction: column; }
.sidebar .ops { padding: 8px; display: flex; gap: 4px; flex-wrap: wrap; }
.diff-area { overflow: hidden; padding: 0; }
.diff-hint { padding: 6px 12px; font-size: 12px; color: var(--el-color-warning); background: var(--el-color-warning-light-9); border-bottom: 1px solid var(--el-color-warning-light-8); }
.search-panel { padding: 8px; display: flex; flex-direction: column; gap: 8px; }
.search-loading { padding: 8px; color: var(--el-text-color-secondary); font-size: 12px; }
.search-empty { padding: 8px; color: var(--el-text-color-secondary); font-size: 12px; }
.search-results { overflow-y: auto; }
.search-result-item { padding: 4px 8px; border-bottom: 1px solid var(--el-border-color-lighter); cursor: pointer; }
.search-result-item:hover { background: var(--el-fill-color-light); }
.result-path { font-size: 13px; color: var(--el-text-color-primary); }
.result-line { font-size: 12px; color: var(--el-color-primary); }
.result-snippet { font-size: 12px; color: var(--el-text-color-secondary); margin-top: 2px; }
</style>
