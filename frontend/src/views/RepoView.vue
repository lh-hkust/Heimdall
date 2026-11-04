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
        <el-tabs v-model="leftTab" @tab-click="onLeftTabChange">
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
          <!-- 3.3.4-a VcsLog 框架：统一走 vcsLog store（避免双路径，对齐 D13）。
               graph 视图直接挂载 VcsLogPanel——它是唯一的数据加载者（onMounted 拉取
               commits/refs 并写入 store）。此前只渲染 VcsLogGraphTable 且无加载者，
               导致图表恒空（R3 P0-3a）。旧 LogGraph.vue 已于 R4 删除（P1-N/P2-1）。 -->
          <VcsLogPanel
            v-if="graphLogId"
            :log-id="graphLogId"
            :log-project-id="repo.id"
            :log-filter="graphLogFilter"
          />
          <div v-else class="graph-empty">正在打开日志图...</div>
        </template>
        <template v-else-if="mainView === 'editor'">
          <!-- 3.3.4-a VcsLog 框架：EditorArea 是 openTabs 的唯一渲染入口（D21 决策） -->
          <EditorArea
            :project-id="repo.id"
            @empty="mainView = 'diff'"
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
        <template v-else>
          <MainAreaHeader
            :path="diffStore.currentPath"
            :mode="headerMode"
            :count="selectedLineCount"
            :blameable="blameable"
            :view="mainView"
            @blame="openBlame"
            @close="closeFile"
          >
            <template #actions>
              <!-- P2-E：高亮策略切换（HighlightPolicy） -->
              <el-select
                v-model="diffHighlight"
                size="small"
                style="width: 108px"
                data-test="highlight-select"
                @change="reloadDiffWithHighlight"
              >
                <el-option label="整行高亮" value="by_line" />
                <el-option label="词级高亮" value="by_word" />
                <el-option label="字符高亮" value="by_char" />
                <el-option label="不高亮" value="none" />
              </el-select>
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
          <!-- A15：多文件 DiffRequestChain 浏览（上一/下一文件切换 + A19 懒加载预取） -->
          <DiffChainNavigator
            v-if="diffStore.mode === 'chain'"
            :key="diffStore.chainToken"
            :files="diffStore.chainFiles"
            :diffs="diffStore.chainDiffs"
            :failed="diffStore.chainFailed"
            :loaded="diffStore.chainLoaded"
            :initial-index="diffStore.chainIndex"
            @navigate="onChainNavigate"
            @load-more="onChainLoadMore"
          >
            <template #default="{ diff }">
              <SimpleDiffViewer
                :diff="diff"
                :empty-text="chainEmptyText"
                :selectable="false"
                :selected-keys="selectedKeys"
                :highlight="diffHighlight"
                :collapse-threshold="6"
                @select="onLineSelect"
              />
            </template>
          </DiffChainNavigator>
          <!-- 3.3.3：双栏 Diff Viewer（纯 DOM 虚拟滚动 + word 级高亮 + 折叠未变更 + 同步滚动） -->
          <SimpleDiffViewer
            v-else
            :diff="diffView"
            :empty-text="diffEmptyText"
            :selectable="lineOpsEnabled"
            :selected-keys="selectedKeys"
            :highlight="diffHighlight"
            :collapse-threshold="6"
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
// 3.3.4-a VcsLog 框架：editor store 为 openTabs/activeTab 的唯一数据源（D5/D21 决策）
import { useEditorStore } from '../stores/editor'
// 3.3.4-a VcsLog 框架：vcsLog store 为 Log Tab 的唯一数据源（D13 决策，避免双路径）
import { useVcsLogStore } from '../stores/vcsLog'
import ChangeFileList from '../components/ChangeFileList.vue'
import CommitEditor from '../components/CommitEditor.vue'
import CommitHistory from '../components/CommitHistory.vue'
// 3.3.3：双栏 Diff Viewer（替代旧 DiffViewer，新增 word 级高亮 + 折叠 + 同步滚动）
import SimpleDiffViewer from '../components/diff/SimpleDiffViewer.vue'
import DiffChainNavigator from '../components/diff/DiffChainNavigator.vue'
import BranchSelector from '../components/BranchSelector.vue'
import RemotePanel from '../components/RemotePanel.vue'
import MergeDialog from '../components/MergeDialog.vue'
import ResetDialog from '../components/ResetDialog.vue'
import MainAreaHeader from '../components/MainAreaHeader.vue'
import ConflictViewer from '../components/ConflictViewer.vue'
// 3.3.4-a VcsLog 框架——旧 LogGraph.vue 已删除（R4 P1-N/P2-1：此前文档
// 声称已删但文件仍入库 226 行，且零模板/JS 消费方）。graph 视图改由 VcsLogPanel 承载。
import VcsLogPanel from '../components/vcs-log/VcsLogPanel.vue'
// 3.3.4-a VcsLog 框架——EditorArea 为 openTabs 的渲染入口（D21 决策）
import EditorArea from '../components/editor/EditorArea.vue'
import BlameView from '../components/BlameView.vue'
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
const emit = defineEmits(['leave-repo', 'open-settings', 'select-file'])

// 优先使用 prop 传入的 projectId，回退到路由参数（兼容旧路由模式）
const projectId = computed(() => props.projectId || '')
const repo = useRepoStore()
const diffStore = useDiffStore()
const remote = useRemoteStore()
const editorStore = useEditorStore()
const vcsLogStore = useVcsLogStore()

// 非 Git 项目降级状态（T0: 3.1.2）：基于 is_git_repo 显示提示 + init 按钮
const isNonGitProject = ref(false)
const projectPath = ref('')
const initLoading = ref(false)

const showNonGitBanner = computed(() => isNonGitProject.value === true)

const leftTab = ref('changes')
// 异步 restoreViewState 可能在用户已切换 Tab 后返回——记录用户是否已主动切换，
// 避免恢复逻辑把用户刚选的 Tab 又改回上次会话值（e2e-smoke A16 竞态根因）。
let leftTabTouched = false
function onLeftTabChange() {
  leftTabTouched = true
}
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
      searchResults.value = (res.results || []).map((r) => ({ path: r.path, line: null, snippet: null }))
    } else {
      const res = await searchContent(projectId.value, q)
      searchResults.value = res.results || []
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
// 「日志图」按钮触发的 activeTab 变化不切编辑器视图（否则 graph 视图会被立即覆盖）
let keepGraphView = false
// 3.3.4-a VcsLog 框架：editor store activeTab 变化时自动切换到编辑器视图
// （Alt+G / 项目树点击文件 / openVcsLogTab 均通过 openTabs + activeTab 驱动，对齐 D21 决策）
// flush: 'sync' 使 showGraph 内的抑制标记在同一调用栈内生效
watch(() => editorStore.activeTab, (tabPath) => {
  const tab = editorStore.openTabs.find((t) => t.path === tabPath)
  // vcsLog store 约定：activeLogId 由 editor store 同步（vcsLog.js:48），
  // 供 mainView='graph' 分支读取同一份 Log 数据（对齐 D13，单一数据路径）
  if (tab && tab.tabType === 'vcs-log') vcsLogStore.setActiveLogTab(tab.logId)
  if (keepGraphView) {
    keepGraphView = false
    return
  }
  if (tabPath) mainView.value = 'editor'
}, { flush: 'sync' })
const selectedLineKeys = ref([])
const selectedLineAnchor = ref(null)
// 3.3.4-a VcsLog 框架（R2 P0-7）：双路径简化版已删除，统一走 editor store openVcsLogTab
// graph 视图挂载 VcsLogPanel 所需的 logId/filter。
// 只取本仓库的 vcs-log Tab（不回退 activeLogId）——否则可能把其他仓库的
// Log Tab 传给本仓库的 Panel，导致 projectKey 与 logProjectId 不一致。
// showGraph() 会同步创建/激活本仓库 Tab，computed 随之更新并渲染 Panel。
const graphLogId = computed(() => {
  const tab = editorStore.openTabs.find(
    (t) => t.tabType === 'vcs-log' && t.logProjectId === repo.id,
  )
  return tab ? tab.logId : null
})
const graphLogFilter = computed(() => {
  const tab = editorStore.openTabs.find(
    (t) => t.tabType === 'vcs-log' && t.logId === graphLogId.value && t.logProjectId === repo.id,
  )
  return tab ? tab.logFilter : null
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
  // A15: 链式浏览态下返回当前索引对应的 diff（懒加载未完成时为 null，走空态）
  if (diffStore.mode === 'chain') return diffStore.chainDiffs[diffStore.chainIndex] || null
  // F-02: 未跟踪文件无 diff，交给 DiffViewer 显示"新文件"空态
  if (diffStore.mode === 'untracked') return null
  if (diffStore.mode === 'staged') return diffStore.staged
  return diffStore.unstaged
})

// 3.3.3：HighlightPolicy 切换（by_line / by_word / by_char / none）
const diffHighlight = ref('by_word')

// A15: chain 态下展示当前文件的实际模式（未暂存/已暂存/提交），避免 header 显示 "chain"
const headerMode = computed(() => {
  if (diffStore.mode === 'chain') {
    return diffStore.chainFiles[diffStore.chainIndex]?.mode || diffStore.chainMode
  }
  return diffStore.mode
})

// F-02: Diff 空态文案——区分"无选择"、"未跟踪文件"
const diffEmptyText = computed(() => {
  if (diffStore.mode === 'untracked') return '新文件（未跟踪），尚未纳入版本控制'
  return '选择一个变更文件查看 Diff'
})

// A15/A19: 链式浏览空态——区分"懒加载中"与"加载失败"
// （已加载但无变更的文件由 SimpleDiffViewer 自身的 no-change 空态呈现）
const chainEmptyText = computed(() => {
  const idx = diffStore.chainIndex
  if (diffStore.chainFailed[idx]) return '该文件 Diff 加载失败（不影响浏览其他文件）'
  if (diffStore.chainLoaded[idx]) return '该文件无变更内容'
  return '正在加载该文件 Diff...'
})

// A15: 多选时提示已切换为链式浏览（单文件仍走原有单文件 Diff 路径）
const diffMultiHint = computed(() => {
  const chainLen = diffStore.chainFiles.length
  if (diffStore.mode !== 'chain' || chainLen <= 1) return ''
  const total = new Set(selectedFiles.value).size
  const extra = total - chainLen
  const suffix = extra > 0 ? `（未跟踪文件 ${extra} 个不在链中）` : ''
  return `已选 ${total} 个文件，正在以链式模式浏览（可切换上一/下一文件）${suffix}`
})

// ---- Phase 2: line staging support ----

// 当前实际展示的 diff（单文件模式取 staged/unstaged，链式模式取当前索引）
const activeDiff = computed(() => {
  if (diffStore.mode === 'chain') return diffStore.chainDiffs[diffStore.chainIndex] || null
  return diffStore.mode === 'staged' ? diffStore.staged : diffStore.unstaged
})

// Line ops are enabled only for a tracked, non-binary file in a diffable mode.
const lineOpsEnabled = computed(() => {
  if (!diffStore.currentPath) return false
  const mode = diffStore.mode
  // A15: 链式浏览为只读，不支持行级暂存（避免误操作链中其他文件）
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
  if (activeDiff.value?.binary) return '二进制文件无法 Blame'
  return ''
})

// Convert selected row keys to line ranges (side + absolute line numbers).
const selectedLines = computed(() => {
  const diff = activeDiff.value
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
  const diff = activeDiff.value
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
    // Reload the diff for the current mode（3.3.3：传入 HighlightPolicy）
    if (diffStore.mode === 'staged') {
      await diffStore.loadStaged(repo.id, diffStore.currentPath, diffHighlight.value)
    } else {
      await diffStore.loadUnstaged(repo.id, diffStore.currentPath, diffHighlight.value)
    }
  } catch (e) {
    ElMessage.error(handleError(e, '行级操作失败'))
  }
}

// ---- Phase 2: conflict resolution ----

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
  // A15：勾选文件时 ChangeFileList 的 open-file 同步触发、selection 要等一个
  // nextTick 才到达。这里让位一个宏任务（在 nextTick 之后执行），确保多选场景
  // 先建好链、再决定是否加载单文件，避免"先加载单文件又被链覆盖"的重复请求。
  await new Promise(function (resolve) { setTimeout(resolve, 0) })
  if (diffStore.mode === 'chain') {
    const idx = diffStore.chainFiles.findIndex((f) => f.path === path)
    if (idx >= 0) {
      diffStore.setChainIndex(idx)
      await diffStore.ensureChainDiff(idx)
      return
    }
    // 链外的文件（如未跟踪文件）不打断当前链式浏览。
    return
  }
  // 单文件（含多选退化为单选的场景）：退出链式浏览，保持原有单文件行为不变。
  diffStore.exitChain()
  await loadSingleDiff({ path, mode })
}

// 加载单文件 diff（沿用原有 unstaged/staged/untracked 三分支语义）。
async function loadSingleDiff({ path, mode }) {
  if (mode === 'untracked') {
    diffStore.setUntracked(path)
    return
  }
  try {
    if (mode === 'staged') {
      await diffStore.loadStaged(repo.id, path, diffHighlight.value)
    } else {
      await diffStore.loadUnstaged(repo.id, path, diffHighlight.value)
    }
  } catch (e) {
    // A25（R3 独立验收）：413 DIFF_TOO_BIG 等错误在此捕获并展示，
    // 避免 unhandled rejection；文案沿用后端 payload.message（含 50000 阈值）。
    ElMessage.error(handleError(e, '加载 Diff 失败'))
    diffStore.setUntracked(path) // 清空视图，避免残留上一个文件内容
  }
}

// A15：多选后构建的链候选（按 ChangeFileList 分组顺序：已暂存 → 已修改）。
// 未跟踪文件无 HEAD 基线、无法生成 diff，故排除在链外；
// 部分暂存的文件会同时出现在两个分组，这里按 path 去重（保留首次出现的模式）。
const selectedChainFiles = computed(() => {
  const seen = new Set()
  const out = []
  for (const item of [
    ...selectedStaged.value.map((p) => ({ path: p, mode: 'staged' })),
    ...selectedUnstaged.value.map((p) => ({ path: p, mode: 'unstaged' })),
  ]) {
    if (seen.has(item.path)) continue
    seen.add(item.path)
    out.push(item)
  }
  return out
})

// 多选过程中最近一次点击的文件：链重建时以其为起点，避免跳回第一个文件。
let pendingChainPath = null

// A15：多选变化时进入/退出链式浏览。单选与无选择保持原有单文件行为。
async function syncChainWithSelection() {
  const diffable = selectedChainFiles.value
  const pending = pendingChainPath
  pendingChainPath = null
  if (diffable.length <= 1) {
    if (diffStore.mode !== 'chain') return
    // 退出链式浏览，避免残留链中旧文件的 diff。
    diffStore.exitChain()
    if (diffable.length === 1) {
      // 退化为单个可 diff 文件：显式加载它。
      await loadSingleDiff(diffable[0])
    } else if (selectedFiles.value.length === 1 && selectedUntracked.value.length === 1) {
      // 仅剩一个未跟踪文件：回落到原有"新文件"空态。
      diffStore.setUntracked(selectedUntracked.value[0])
    } else if (selectedFiles.value.length === 0) {
      // 无选择：清空 Diff 区域。
      diffStore.clear()
    }
    return
  }
  if (mainView.value !== 'diff') mainView.value = 'diff'
  selectedLineKeys.value = []
  // 文件序列未变化（如仅 checkbox 状态回传）：只定位到目标文件，不重建链。
  if (diffStore.isChainFor(diffable, diffable[0].mode)) {
    const idx = pending ? diffStore.chainFiles.findIndex((f) => f.path === pending) : -1
    if (idx >= 0) {
      diffStore.setChainIndex(idx)
      void diffStore.ensureChainDiff(idx)
    }
    return
  }
  const start = pending ? diffable.findIndex((f) => f.path === pending) : 0
  try {
    await diffStore.loadChain(repo.id, diffable, diffable[0].mode, diffHighlight.value, start < 0 ? 0 : start)
    // 预取下一个文件（A19），失败不阻塞当前浏览。
    void diffStore.ensureChainDiff(diffStore.chainIndex + 1)
  } catch (e) {
    ElMessage.error(handleError(e, '加载多文件 Diff 失败'))
  }
}

// A15：DiffChainNavigator 的 @navigate —— 同步 store 索引并懒加载目标文件。
function onChainNavigate(idx) {
  diffStore.setChainIndex(idx)
  void diffStore.ensureChainDiff(idx)
}

// A19：DiffChainNavigator 的 @load-more —— 后台预加载下一个文件（best-effort）。
function onChainLoadMore(idx) {
  void diffStore.ensureChainDiff(idx)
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

// R3 独立验收 A24：ChangeFileList 的 @dblclick 发出 `open-editor`，
// 此前 RepoView 无监听（孤儿事件）。此处接到编辑器 store，双击打开编辑器 Tab。
function openInEditor(path) {
  if (!path) return
  mainView.value = 'editor'
  editorStore.openFile(repo.id, path)
}

function showGraph() {
  mainView.value = 'graph'
  // 3.3.4-a VcsLog 框架：日志图入口同样经 editor store 打开/激活 VcsLog Tab，
  // 与 Alt+G 走同一数据路径（对齐 D5/D13，避免两套 Log 数据路径）
  const existing = editorStore.openTabs.find(
    (t) => t.tabType === 'vcs-log' && t.logProjectId === repo.id,
  )
  // 仅当 activeTab 将要变化（watcher 会被触发）时才抑制编辑器视图切换
  if (!existing || editorStore.activeTab !== existing.path) {
    keepGraphView = true
  }
  if (existing) {
    editorStore.activateTab(existing.path)
  } else {
    editorStore.openVcsLogTab(repo.id)
  }
  // watcher 为 sync flush，标记已在上面同步消费；此处复位防止泄漏到下一次切换
  keepGraphView = false
  // R3 P2：旧实现会请求 /repos/:id/graph 写入 repo.graph，但模板已无消费方
  // （graph 视图改由 VcsLogPanel 自行拉取 vcslogCommits）→ 白拉取，已整体删除。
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
    // A15: chain 态记录当前文件的实际模式，恢复时按单文件方式打开该文件。
    diffMode: headerMode.value,
    currentFile: diffStore.currentPath,
    graphOpen: mainView.value === 'graph',
  }
}

async function restoreViewState() {
  try {
    const vs = await getViewState(projectId.value)
    savedViewState.value = vs
    if (vs.leftTab && !leftTabTouched) leftTab.value = vs.leftTab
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

// P2-E：切换高亮策略后重新加载当前 diff（后端按 highlight 生成 inner_fragments）
async function reloadDiffWithHighlight() {
  if (!diffStore.currentPath) return
  if (diffStore.mode === 'staged') {
    await diffStore.loadStaged(repo.id, diffStore.currentPath, diffHighlight.value)
  } else if (diffStore.mode === 'unstaged') {
    await diffStore.loadUnstaged(repo.id, diffStore.currentPath, diffHighlight.value)
  } else if (diffStore.mode === 'chain') {
    // 链模式：重建整条链以应用新高亮（缓存 key 含 highlight，不会命中旧数据）
    const paths = diffStore.chainFiles.map((f) => ({ path: f.path, mode: f.mode }))
    if (paths.length) {
      await diffStore.loadChain(
        repo.id, paths, diffStore.chainMode || 'unstaged', diffHighlight.value, diffStore.chainIndex
      )
    }
  }
}

// P2-F：Ctrl+D 打开当前选中文件的 Diff（对齐 Rebased ShowDiffAction 快捷键）
function onGlobalKeydown(e) {
  if ((e.ctrlKey || e.metaKey) && (e.key === 'd' || e.key === 'D')) {
    const target = e.target
    // 输入框内不拦截（避免覆盖浏览器「添加书签」等原生行为以外的编辑操作）
    if (target && /^(INPUT|TEXTAREA)$/.test(target.tagName)) return
    if (!selectedFiles.value.length && !diffStore.currentPath) return
    e.preventDefault()
    const first = selectedFiles.value[0]
    if (first) {
      mainView.value = 'diff'
      openFile(first.path, first.mode || 'unstaged')
    }
  }
}

onMounted(async () => {
  window.addEventListener('keydown', onGlobalKeydown)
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
  window.removeEventListener('keydown', onGlobalKeydown)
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
  // 先只刷新 status（DOM 变更列表立即更新），再在后台刷新其余数据（分支/log/远程等），
  // 这样 A14 端到端刷新性能只受 git status 耗时影响，不被 log/stash/remotes 拖慢。
  const p = repo.refreshStatus(true)
  await p
  void repo.loadAll(projectId.value, true).catch(() => {})
}

function onSelection(sel) {
  const prevPaths = new Set(selectedFiles.value)
  selectedStaged.value = sel.staged || []
  selectedUnstaged.value = sel.unstaged || []
  selectedUntracked.value = sel.untracked || []
  selectedFiles.value = [...selectedStaged.value, ...selectedUnstaged.value, ...selectedUntracked.value]
  // A15：以本次新增选中的文件作为链起点（首次多选时定位到用户刚勾选的文件）；
  // 取消勾选时保留当前浏览位置，避免跳回第一个文件。
  const added = selectedChainFiles.value.find((f) => !prevPaths.has(f.path))
  if (added) {
    pendingChainPath = added.path
  } else if (diffStore.mode === 'chain') {
    pendingChainPath = diffStore.currentPath
  } else {
    pendingChainPath = null
  }
  void syncChainWithSelection()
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
.graph-empty { display: flex; align-items: center; justify-content: center; height: 100%; color: var(--el-text-color-secondary); font-size: 13px; }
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
