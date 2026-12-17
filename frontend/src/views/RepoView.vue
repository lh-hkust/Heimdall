<template>
  <div class="repo-view" v-loading="repo.loading">
    <el-header class="topbar">
      <div class="left">
        <el-button text data-testid="repo-back" @click="leaveRepo">{{ t('repo.back') }}</el-button>
        <span class="repo-name">{{ repo.status?.branch || repo.id }}</span>
        <el-tag :type="statusTagType" size="small">{{ statusLabel }}</el-tag>
        <el-tag
          v-if="opInProgress"
          :type="opTagType"
          size="small"
          class="op-tag"
          data-testid="repo-op-tag"
        >
          {{ t('repo.opInProgress', { label: opLabel }) }}
        </el-tag>
      </div>
      <div class="right">
        <el-tooltip :disabled="!opInProgress" :content="t('repo.opInProgressHint')" placement="bottom">
          <span style="display: inline-block;">
            <BranchSelector
              :branches="repo.branches"
              :current-branch="repo.current"
              :has-changes="hasChanges"
              :disabled="!!opInProgress"
              @checkout="handleCheckout"
              @create="handleCreateBranch"
              @rename-branch="handleRenameBranch"
              @delete-branch="deleteBranchVisible = true"
              @manage="branchManagerVisible = true"
            />
          </span>
        </el-tooltip>
        <el-dropdown trigger="click" size="small" @command="onRepoMgmt">
          <el-button size="small" data-testid="repo-manage">
            {{ t('repo.repoManage') }}
          </el-button>
          <template #dropdown>
            <el-dropdown-menu>
              <el-dropdown-item command="worktree" data-testid="repo-manage-worktree">Worktree</el-dropdown-item>
              <el-dropdown-item command="submodule" data-testid="repo-manage-submodule">{{ t('repo.submodule') }}</el-dropdown-item>
              <el-dropdown-item command="update" data-testid="repo-manage-update">{{ t('r3.updateLabel') }}</el-dropdown-item>
              <el-dropdown-item command="history" data-testid="repo-manage-history">{{ t('r3.historyLabel') }}</el-dropdown-item>
            </el-dropdown-menu>
          </template>
        </el-dropdown>
        <el-tooltip :disabled="!opInProgress" :content="t('repo.opInProgressHint')" placement="bottom">
          <span style="display: inline-block;">
            <el-button size="small" text data-testid="repo-stash-open" :disabled="!!opInProgress" @click="stashVisible = true">
              <el-icon><Coin /></el-icon>&nbsp;{{ t('repo.stashCount', { count: repo.stash.length }) }}
            </el-button>
          </span>
        </el-tooltip>
        <el-button size="small" text data-testid="repo-tags-open" @click="tagVisible = true">
          <el-icon><PriceTag /></el-icon>&nbsp;{{ t('repo.tagsCount', { count: repo.tags.length }) }}
        </el-button>
        <el-button size="small" data-testid="repo-refresh" @click="refresh">
          <el-icon><Refresh /></el-icon>&nbsp;{{ t('repo.refresh') }}
        </el-button>
      </div>
    </el-header>

    <el-alert
      v-if="showNonGitBanner"
      data-testid="repo-non-git-banner"
      :title="t('repo.nonGit.title')"
      type="warning"
      show-icon
      :closable="false"
      class="non-git-banner"
    >
      <template #default>
        <span>{{ t('repo.nonGit.description') }}</span>
        <el-button
          size="small"
          type="primary"
          data-testid="repo-init"
          :loading="initLoading"
          style="margin-left: 12px;"
          @click="initCurrentProject"
        >
          {{ t('repo.nonGit.init') }}
        </el-button>
      </template>
    </el-alert>

    <el-container v-if="!showNonGitBanner" class="body">
      <el-aside width="300px" class="sidebar">
        <el-tabs v-model="leftTab" @tab-click="onLeftTabChange">
          <el-tab-pane :label="t('repo.changes')" name="changes" data-testid="repo-tab-changes">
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
              :stats="repo.fileStats || {}"
              @open-file="openFile"
              @open-editor="openInEditor"
              @selection="onSelection"
              @stage-all="stageAll"
              @unstage-all="unstageAll"
              @ignore="handleIgnoreFile"
              @check-ignore="openGitignoreCheck"
            />
            <div class="ops">
              <el-button size="small" data-testid="repo-stage-selected" :disabled="!selectedFiles.length" @click="stageSelected">{{ t('repo.stageSelected') }}</el-button>
              <el-button size="small" data-testid="repo-unstage-selected" :disabled="!selectedFiles.length" @click="unstageSelected">{{ t('repo.unstageSelected') }}</el-button>
              <el-tooltip :disabled="!hasSelectedStaged" :content="t('repo.stagedHint')" placement="top">
                <span style="display: inline-block;">
                  <el-button
                    size="small"
                    type="danger"
                    data-testid="repo-discard-selected"
                    :disabled="!selectedFiles.length || hasSelectedStaged"
                    @click="discardSelected"
                  >{{ t('repo.discardSelected') }}</el-button>
                </span>
              </el-tooltip>
              <el-button size="small" text data-testid="repo-gitignore-open" @click="gitignoreVisible = true">
                .gitignore
              </el-button>
            </div>
          </el-tab-pane>
          <el-tab-pane :label="t('repo.commit')" name="commits" data-testid="repo-tab-commits">
            <CommitEditor
              :staged-count="repo.status?.staged?.length || 0"
              :can-commit="canCommit"
              :merge-in-progress="repo.status?.merge_in_progress"
              :detached="repo.head?.detached"
              :signing-config="signingConfig"
              @commit="handleCommit"
            />
            <CommitHooksPanel
              :hooks="commitHooks"
              :skipped="commitHooksSkipped"
              :signed="commitSigned"
              :original-message="commitOriginalMessage"
              :final-message="commitFinalMessage"
            />
            <el-divider />
            <div class="history-head">
              <span>{{ t('repo.commits.history') }}</span>
              <el-button
                size="small"
                text
                data-testid="repo-rebase-open"
                :disabled="repo.head?.detached || !!opInProgress"
                @click="rebaseVisible = true"
              >
                <el-icon><EditPen /></el-icon>&nbsp;{{ t('repo.commits.rebaseInteractive') }}
              </el-button>
              <el-button size="small" text data-testid="repo-log-graph" @click="showGraph">
                <el-icon><MapLocation /></el-icon>&nbsp;{{ t('repo.commits.logGraph') }}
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
          <el-tab-pane :label="t('repo.remote')" name="remote" data-testid="repo-tab-remote">
            <RemotePanel
              ref="remotePanelRef"
              :remotes="repo.remotes"
              :operating="remote.operating"
              :project-id="repo.id"
              :repo-name="repo.name"
              @fetch="handleFetch"
              @pull="handlePull"
              @push="handlePush"
              @manage="remoteManageVisible = true"
              @add-account="githubLoginVisible = true"
            />
            <el-divider />
            <el-tooltip :disabled="!opInProgress" :content="t('repo.opInProgressHint')" placement="top">
              <span style="display: inline-block;">
                <el-button size="small" data-testid="repo-merge-open" :disabled="!!opInProgress" @click="mergeVisible = true">{{ t('repo.remotePanel.merge') }}</el-button>
              </span>
            </el-tooltip>
            <el-button size="small" type="danger" v-if="opInProgress === 'merge'" data-testid="repo-merge-abort" @click="handleOpAbort">{{ t('repo.merge.abortMerge') }}</el-button>
            <el-divider />
            <el-tooltip :disabled="!opInProgress" :content="t('repo.opInProgressHint')" placement="top">
              <span style="display: inline-block;">
                <el-button size="small" type="danger" data-testid="repo-reset-open" :disabled="!!opInProgress" @click="resetVisible = true">Reset...</el-button>
              </span>
            </el-tooltip>
          </el-tab-pane>
          <el-tab-pane :label="t('repo.search')" name="search" data-testid="repo-tab-search">
            <div class="search-panel">
              <el-input
                v-model="searchQuery"
                data-testid="repo-search-input"
                :placeholder="t('repo.searchPanel.placeholder')"
                size="small"
                clearable
                :maxlength="256"
                @input="onSearchInput"
                @clear="searchResults = []"
              >
                <template #prepend>
                  <el-select v-model="searchMode" style="width: 90px">
                    <el-option :label="t('repo.searchPanel.modeFilename')" value="filename" data-testid="repo-search-mode-filename" />
                    <el-option :label="t('repo.searchPanel.modeContent')" value="content" data-testid="repo-search-mode-content" />
                  </el-select>
                </template>
              </el-input>
              <div v-if="searchLoading" class="search-loading">
                <el-icon class="is-loading"><Loading /></el-icon>&nbsp;{{ t('repo.searchPanel.searching') }}
              </div>
              <div v-else-if="searchResults.length === 0 && searchQuery" class="search-empty" data-testid="repo-search-no-match">
                {{ t('repo.searchPanel.noMatch') }}
              </div>
              <div v-else class="search-results" data-testid="repo-search-results">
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
            @save-content="handleConflictSaveContent"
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
          <div v-else class="graph-empty" data-testid="repo-graph-empty">{{ t('repo.graph.opening') }}</div>
        </template>
        <template v-else-if="mainView === 'editor'">
          <!-- 3.3.4-a VcsLog 框架：EditorArea 是 openTabs 的唯一渲染入口（D21 决策） -->
          <EditorArea
            :project-id="repo.id"
            @empty="mainView = 'diff'"
            @open-commit-diff="handleAnnotateCommitDiff"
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
                <el-option :label="t('repo.diff.highlightByLine')" value="by_line" />
                <el-option :label="t('repo.diff.highlightByWord')" value="by_word" />
                <el-option :label="t('repo.diff.highlightByChar')" value="by_char" />
                <el-option :label="t('repo.diff.highlightNone')" value="none" />
              </el-select>
              <el-button
                v-if="diffStore.mode === 'unstaged'"
                size="small"
                data-testid="repo-line-stage"
                :disabled="!selectedLines.length || !lineOpsEnabled"
                @click="doLineStage('stage')"
              >
{{ t('repo.diff.stageLineSelected') }}
</el-button>
              <el-button
                v-if="diffStore.mode === 'staged'"
                size="small"
                data-testid="repo-line-unstage"
                :disabled="!selectedLines.length || !lineOpsEnabled"
                @click="doLineStage('unstage')"
              >
{{ t('repo.diff.unstageLineSelected') }}
</el-button>
              <el-button
                v-if="diffStore.mode === 'unstaged'"
                size="small"
                type="danger"
                data-testid="repo-line-revert"
                :disabled="!selectedLines.length || !lineOpsEnabled"
                @click="doLineStage('revert')"
              >
{{ t('repo.diff.revertLineSelected') }}
</el-button>
            </template>
          </MainAreaHeader>
          <div v-if="diffMultiHint" class="diff-hint" data-testid="repo-diff-multi-hint">{{ diffMultiHint }}</div>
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
          <el-alert
            v-if="submoduleChange"
            type="warning"
            show-icon
            :closable="false"
            class="submodule-diff-banner"
            data-testid="submodule-diff-banner"
            :title="t('repo.submoduleDiff.summary', { path: submoduleChange.path, old: submoduleChange.old, new: submoduleChange.new })"
          >
            <template #default>
              <el-button size="small" data-testid="submodule-diff-open" @click="openSubmoduleDiff">
                {{ t('repo.submoduleDiff.open') }}
              </el-button>
            </template>
          </el-alert>
          <div v-else-if="hugeFile" class="huge-diff" data-testid="huge-diff-panel">
            <el-alert
              type="warning"
              show-icon
              :closable="false"
              :title="t('repo.hugeDiff.title')"
              :description="t('repo.hugeDiff.description', { path: hugeFile.path })"
            />
            <div class="huge-diff-summary" data-testid="huge-diff-summary">
              <span>{{ t('repo.hugeDiff.lines', { add: hugeFile.stats?.additions || 0, del: hugeFile.stats?.deletions || 0 }) }}</span>
              <span>{{ t('repo.hugeDiff.size', { size: formatBytes(hugeFile.stats?.size || 0) }) }}</span>
            </div>
            <el-button
              v-if="!hugeFile.diff"
              size="small"
              type="primary"
              data-testid="huge-diff-load"
              :loading="hugeFile.loading"
              @click="loadHugeChanges"
            >
{{ t('repo.hugeDiff.showChanges') }}
</el-button>
            <SimpleDiffViewer
              v-if="hugeFile.diff"
              :diff="hugeFile.diff"
              :empty-text="t('repo.hugeDiff.empty')"
              :selectable="false"
              :highlight="diffHighlight"
              :collapse-threshold="0"
            />
          </div>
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
    <SubmoduleDiffDialog
      v-model="submoduleDiffVisible"
      :repo-id="repo.id"
      :path="submoduleChangePath"
    />
    <!-- D-20261216-01：远程管理对话框懒挂载（v-if 同 ref，对齐 ModalCommitDialog 先例） -->
    <RemoteManageDialog v-if="remoteManageVisible" v-model="remoteManageVisible" />
    <!-- M-2（D-20261216-04）：GitHub 登录对话框懒挂载——「+ 添加新账号」专用
         路由目标（@add-account）。GithubLoginDialog 已随 GithubPanel 静态图进入
         index chunk（App.vue 工具窗注册），此处懒引用复用同一模块，不新增 chunk。 -->
    <GithubLoginDialog
      v-if="githubLoginVisible"
      v-model="githubLoginVisible"
      @done="onGithubLoginDone"
    />
    <GitignoreDialog v-model="gitignoreVisible" :initial-paths="gitignoreInitialPaths" />
    <AuthDialog
      v-model="authVisible"
      :challenge="authChallenge"
      :submitting="authSubmitting"
      @submit="handleAuthSubmit"
    />
    <PushPreviewDialog
      v-model="pushPreviewVisible"
      :preview="pushPreviewData"
      :branch="pushPreviewBranch"
      :pushing="pushing"
      @confirm="handlePushPreviewConfirm"
    />
    <BranchManagerDialog
      v-model="branchManagerVisible"
      @changed="refresh"
      @compare="handleCompareBranch"
      @open-tags="tagVisible = true"
    />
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
      @clear="handleClearStash"
    />
    <TagDialog
      v-model="tagVisible"
      :tags="repo.tags"
      :branches="repo.branches"
      :has-remote="(repo.remotes || []).length > 0"
      @create="handleCreateTag"
      @push="handlePushTag"
      @delete="handleDeleteTag"
      @delete-remote="handleDeleteRemoteTag"
    />
    <FileHistoryDialog
      v-model="historyVisible"
      :entries="historyEntries"
      :path="historyPath"
      @open-diff="handleHistoryDiff"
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
import { computed, defineAsyncComponent, onMounted, onUnmounted, ref, watch } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { Coin, EditPen, MapLocation, PriceTag, Refresh, Loading } from '@element-plus/icons-vue'
import {
  reportError, getViewState, putViewState, getProject, initRepo,
  searchFilename, searchContent, fileHistory, updateProject,
  getSigningConfig, pushPreview, storeHttpCredential, storeSshPassphrase,
  vfsFile, diffUnstaged, diffStaged,
} from '../api'
// N2-06 迁移：错误「归一化但不提示」的场景（先判断再决定提示方式）直接用 error.js 原语，
// 避免继续依赖 deprecated 的 handleError 兼容层。
import { normalizeError, isCancelled } from '../api/error.js'
import { t } from '../i18n/index.js'
import { useRepoStore } from '../stores/repo'
import { useDiffStore } from '../stores/diff'
import { useRemoteStore } from '../stores/remote'
// 3.3.4-a VcsLog 框架：editor store 为 openTabs/activeTab 的唯一数据源（D5/D21 决策）
import { useEditorStore } from '../stores/editor'
// 3.3.4-a VcsLog 框架：vcsLog store 为 Log Tab 的唯一数据源（D13 决策，避免双路径）
import { useVcsLogStore } from '../stores/vcsLog'
import { subscribeProjectEvents } from '../stores/events'
import ChangeFileList from '../components/ChangeFileList.vue'
import CommitEditor from '../components/CommitEditor.vue'
import CommitHistory from '../components/CommitHistory.vue'
// 3.3.3：双栏 Diff Viewer（替代旧 DiffViewer，新增 word 级高亮 + 折叠 + 同步滚动）
import SimpleDiffViewer from '../components/diff/SimpleDiffViewer.vue'
import DiffChainNavigator from '../components/diff/DiffChainNavigator.vue'
import BranchSelector from '../components/BranchSelector.vue'
// D-20261216-01（bundle 超预算）：RemotePanel 按需加载——对齐 TrainerPanel /
// ModalCommitDialog 先例。远程工具栏位于仓库视图的「远程」Tab，非应用首屏路径；
// 拆出独立 chunk 后，多账户的 AccountPicker / BindGuideToast（其内部再按需拆分）
// 不再计入首屏 bundle。ref 侧调用均为 ?. 空安全，chunk 未就绪时静默跳过。
const RemotePanel = defineAsyncComponent(
  () => import('../components/RemotePanel.vue'),
)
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
import BranchManagerDialog from '../components/BranchManagerDialog.vue'
import OperationBanner from '../components/OperationBanner.vue'
import RebaseDialog from '../components/RebaseDialog.vue'
import WorktreeDialog from '../components/WorktreeDialog.vue'
import SubmoduleDialog from '../components/SubmoduleDialog.vue'
// D-20261216-01（bundle 超预算）：远程管理对话框按需 chunk——与 RemotePanel
// 同属远程 Tab 的交互触发组件（「管理远程」按钮打开），非首屏路径。
const RemoteManageDialog = defineAsyncComponent(
  () => import('../components/RemoteManageDialog.vue'),
)
// M-2（D-20261216-04）：GitHub 登录对话框按需挂载——账号选择器「+ 添加新账号」
// 路由至此。模块已由 GithubPanel 静态图（App.vue 工具窗注册）打进 index chunk，
// 懒引用复用同一模块图，零新增 chunk。
const GithubLoginDialog = defineAsyncComponent(
  () => import('../components/github/GithubLoginDialog.vue'),
)
import GitignoreDialog from '../components/GitignoreDialog.vue'
import CommitHooksPanel from '../components/CommitHooksPanel.vue'
import AuthDialog from '../components/AuthDialog.vue'
import PushPreviewDialog from '../components/PushPreviewDialog.vue'
import SubmoduleDiffDialog from '../components/SubmoduleDiffDialog.vue'
import CommitDetailDrawer from '../components/CommitDetailDrawer.vue'
import FileHistoryDialog from '../components/FileHistoryDialog.vue'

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
const historyVisible = ref(false)
const historyEntries = ref([])
const historyPath = ref('')
const tagVisible = ref(false)
const deleteBranchVisible = ref(false)
// Phase 3 dialogs / state.
const rebaseVisible = ref(false)
const worktreeVisible = ref(false)
const submoduleVisible = ref(false)
const remoteManageVisible = ref(false)
const remotePanelRef = ref(null)
// M-2（D-20261216-04）：GitHub 登录对话框可见性（「+ 添加新账号」专用路由）
const githubLoginVisible = ref(false)

// M-2：登录完成回调——刷新 RemotePanel 账户/绑定/静默快照，新账户立即可选
function onGithubLoginDone() {
  remotePanelRef.value?.loadAccountInfo()
}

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
// 3.4.19：从 Changes 右键「检查忽略原因」带入的路径；3.4.20：分支管理对话框
const gitignoreInitialPaths = ref([])
const branchManagerVisible = ref(false)
// 3.4.17：子模块 Diff 详情
const submoduleDiffVisible = ref(false)
const submoduleChangePath = ref('')
// 3.4.12：签名配置 / 最近一次提交的 hook 结果
const signingConfig = ref(null)
const commitHooks = ref([])
const commitHooksSkipped = ref(false)
const commitSigned = ref(false)
const commitOriginalMessage = ref('')
const commitFinalMessage = ref('')
// 3.4.13：认证挑战 / Push 预检
const authVisible = ref(false)
const authChallenge = ref(null)
const authSubmitting = ref(false)
const pushPreviewVisible = ref(false)
const pushPreviewData = ref(null)
const pushPreviewBranch = ref('')
const pushing = ref(false)
let pendingAuth = null
let pendingAuthRemote = 'origin'
let pendingPushRemote = 'origin' 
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
  if (!repo.status) return t('repo.status.loading')
  if (repo.status.conflicted.length) return t('repo.status.conflicted')
  if (repo.status.clean) return t('repo.status.clean')
  return t('repo.status.changed')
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
const opLabel = computed(() => OP_LABELS[opInProgress.value] || t('repo.opLabelFallback'))
const opTagType = computed(() => {
  if (opInProgress.value === 'merge' || opInProgress.value === 'rebase') return 'warning'
  return 'danger'
})

function onRepoMgmt(cmd) {
  if (cmd === 'worktree') worktreeVisible.value = true
  else if (cmd === 'submodule') submoduleVisible.value = true
  else if (cmd === 'gitignore') gitignoreVisible.value = true
  else if (cmd === 'update') handleUpdateProject()
  else if (cmd === 'history') openFileHistory()
}

/** 3.4.6: Update Project — pull every registered repo of this project. */
async function handleUpdateProject() {
  try {
    const res = await updateProject(repo.id)
    const failed = res?.failed || 0
    if (failed > 0) {
      ElMessage.warning(t('r3.updatePartial', { count: failed }))
    } else {
      ElMessage.success(t('r3.updateDoneAll'))
    }
    await repo.loadAll(repo.id)
    if (repo.graph?.length) await repo.loadGraph(1, 100)
  } catch (e) {
    reportError(e, t('r3.updateError'))
  }
}

/** 3.4.9: open file history for the current editor file. */
async function openFileHistory() {
  const path = editorStore.activeTab?.path
  if (!path) {
    ElMessage.info(t('r3.noOpenFile'))
    return
  }
  historyPath.value = path
  try {
    historyEntries.value = await fileHistory(repo.id, path, true, 100)
    historyVisible.value = true
  } catch (e) {
    reportError(e, t('r3.historyError'))
  }
}

/** 3.4.9: double-click history entry -> commit diff. */
async function handleHistoryDiff(entry) {
  if (!entry?.hash) return
  commitDetailData.value = {
    hash: entry.hash,
    shortHash: entry.short_hash,
    author: entry.author,
    date: entry.date,
    message: entry.message,
    parents: [],
  }
  commitDetailVisible.value = true
}

/** 3.4.x：Git 菜单动作入口（App 转发）。 */
function onRepoAction(e) {
  const action = e?.detail?.action
  if (!action) return
  if (action === 'push') {
    if (!(repo.remotes || []).length) { ElMessage.warning(t('r3.noRemote')); return }
    handlePush({ remote: repo.remotes[0]?.name || 'origin' })
  } else if (action === 'pull') {
    if (!(repo.remotes || []).length) { ElMessage.warning(t('r3.noRemote')); return }
    handlePull({ remote: repo.remotes[0]?.name || 'origin' })
  } else if (action === 'stash') {
    stashVisible.value = true
  } else if (action === 'merge') {
    mergeVisible.value = true
  } else if (action === 'rebase') {
    rebaseVisible.value = true
  } else if (action === 'update') {
    handleUpdateProject()
  } else if (action === 'branches') {
    branchManagerVisible.value = true
  }
}

async function handleOpAbort() {
  try {
    await ElMessageBox.confirm(
      t('r3.abortConfirm', { op: opInProgress.value || '' }),
      t('r3.abortTitle'),
      { type: 'warning', confirmButtonText: t('r3.abortBtn'), cancelButtonText: t('common.cancel') },
    )
  } catch {
    return
  }
  opActionLoading.value = true
  try {
    const op = opInProgress.value
    if (op === 'cherry-pick') { await repo.doCherryPickAbort(); ElMessage.success(t('repo.ops.abortedCherryPick')) }
    else if (op === 'revert') { await repo.doRevertAbort(); ElMessage.success(t('repo.ops.abortedRevert')) }
    else if (op === 'rebase') { await repo.rebaseAbort(); ElMessage.success(t('repo.rebase.aborted')) }
    else if (op === 'merge') { await repo.mergeAbort(); ElMessage.success(t('repo.merge.aborted')) }
    await repo.refreshStatus(true)
  } catch (e) {
    reportError(e, t('repo.ops.abortFailed'))
  } finally {
    opActionLoading.value = false
  }
}

async function handleOpContinue() {
  opActionLoading.value = true
  try {
    const op = opInProgress.value
    if (op === 'cherry-pick') { await repo.doCherryPickContinue(); ElMessage.success(t('repo.ops.continuedCherryPick')) }
    else if (op === 'revert') { await repo.doRevertContinue(); ElMessage.success(t('repo.ops.continuedRevert')) }
    else if (op === 'rebase') { await repo.rebaseContinue(); ElMessage.success(t('repo.ops.continuedRebase')) }
    else if (op === 'merge') { await repo.mergeContinue(); ElMessage.success(t('r3.mergeDone')) }
    await repo.refreshStatus(true)
  } catch (e) {
    const code = e?.response?.data?.error?.code
    if (code === 'EMPTY_COMMIT') {
      ElMessageBox.confirm(t('repo.emptyCommit.confirm'), t('repo.emptyCommit.title'), {
        type: 'warning',
        confirmButtonText: t('repo.emptyCommit.skip'),
        cancelButtonText: t('common.cancel'),
      }).then(async () => {
        await handleOpSkip()
      }).catch(() => {})
      return
    }
    reportError(e, t('repo.ops.continueFailed'))
  } finally {
    opActionLoading.value = false
  }
}

async function handleOpSkip() {
  // 3.4.15：Skip 前展示将跳过的 commit（rebase -> REBASE_HEAD 等）。
  let detail = ''
  try {
    const preview = await repo.loadSkipPreview()
    if (preview?.commit?.hash) {
      detail = `${preview.commit.hash.slice(0, 7)} ${preview.commit.subject || ''}`.trim()
    }
  } catch { /* 读取失败不阻塞，但会在确认框标注未知 */ }
  try {
    await ElMessageBox.confirm(
      t('repo.skip.confirm', { detail: detail || t('repo.skip.unknown') }),
      t('repo.skip.title', { op: opInProgress.value || '' }),
      { type: 'warning', confirmButtonText: t('repo.skip.confirmBtn'), cancelButtonText: t('common.cancel') },
    )
  } catch { return }
  opActionLoading.value = true
  try {
    const op = opInProgress.value
    if (op === 'cherry-pick') { await repo.doCherryPickSkip(); ElMessage.success(t('repo.ops.skipped')) }
    else if (op === 'revert') { await repo.doRevertSkip(); ElMessage.success(t('repo.ops.skipped')) }
    else if (op === 'rebase') { await repo.rebaseSkip(); ElMessage.success(t('repo.skip.done')) }
    await repo.refreshStatus(true)
  } catch (e) {
    reportError(e, t('repo.ops.skipFailed'))
  } finally {
    opActionLoading.value = false
  }
}


async function afterOp() {
  await repo.refreshStatus(true)
}

async function handleCommitCherryPick(commit) {
  if (opInProgress.value) { ElMessage.warning(t('repo.ops.otherInProgress')); return }
  try {
    await repo.doCherryPick([commit.hash])
    ElMessage.success(t('repo.cherryPick.done'))
  } catch (e) {
    const code = e?.response?.data?.error?.code
    if (code === 'CONFLICT') {
      ElMessageBox.alert(t('repo.cherryPick.conflict'), t('repo.conflictTitle'), { type: 'warning' })
      leftTab.value = 'changes'
      await repo.refreshStatus(true)
    } else if (code === 'EMPTY_COMMIT') {
      ElMessageBox.confirm(t('repo.emptyCommit.confirmCommit'), t('repo.emptyCommit.title'), {
        type: 'warning',
        confirmButtonText: t('repo.emptyCommit.skip'),
        cancelButtonText: t('repo.emptyCommit.abort'),
      }).then(async () => {
        await handleOpSkip()
      }).catch(async () => {
        await handleOpAbort()
      })
    } else {
      reportError(e, t('repo.cherryPick.failed'))
    }
  }
}

async function handleCommitRevert(commit) {
  if (opInProgress.value) { ElMessage.warning(t('repo.ops.otherInProgress')); return }
  try {
    await repo.doRevert([commit.hash])
    ElMessage.success(t('repo.revert.done'))
  } catch (e) {
    const code = e?.response?.data?.error?.code
    if (code === 'CONFLICT') {
      ElMessageBox.alert(t('repo.revert.conflict'), t('repo.conflictTitle'), { type: 'warning' })
      leftTab.value = 'changes'
      await repo.refreshStatus(true)
    } else if (code === 'EMPTY_COMMIT') {
      ElMessageBox.confirm(t('repo.emptyCommit.confirmCommit'), t('repo.emptyCommit.title'), {
        type: 'warning',
        confirmButtonText: t('repo.emptyCommit.skip'),
        cancelButtonText: t('repo.emptyCommit.abort'),
      }).then(async () => {
        await handleOpSkip()
      }).catch(async () => {
        await handleOpAbort()
      })
    } else {
      reportError(e, t('repo.revert.failed'))
    }
  }
}

/** 3.4.16：点击 Annotate Gutter → 打开对应 commit 详情/Diff。 */
function handleAnnotateCommitDiff(payload) {
  if (!payload?.hash) return
  commitDetailData.value = {
    hash: payload.hash,
    shortHash: payload.shortHash,
    short_hash: payload.shortHash,
    author: payload.author,
    relativeDate: payload.relativeDate,
    relative_date: payload.relativeDate,
    message: payload.message,
    parents: [],
  }
  commitDetailVisible.value = true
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
    ElMessage.success(t('repo.gitignore.added', { path: filePath }))
  } catch (e) {
    reportError(e, t('repo.gitignore.addFailed'))
  }
}

/** 3.4.19：从 Changes 未跟踪列表打开「检查忽略原因」，带入路径。 */
function openGitignoreCheck(filePath) {
  gitignoreInitialPaths.value = filePath ? [filePath] : []
  gitignoreVisible.value = true
}

/** 3.4.20：分支对比入口（Diff 集成在 3.4.10 已交付，这里给出可发现提示）。 */
function handleCompareBranch(name) {
  ElMessage.info(t('repo.branch.compareHint', { branch: name }))
}

/** 3.4.17：gitlink 变更检测（diff 文本中的 Subproject commit 行）。 */
const submoduleChange = computed(() => {
  const d = diffView.value
  if (!d) return null
  const pick = (lines, kind) => (lines || []).find(
    (l) => l.kind === kind && String(l.text || '').startsWith('Subproject commit '),
  )
  const minus = pick(d.left_lines, '-')
  const plus = pick(d.right_lines, '+')
  if (!minus && !plus) return null
  const short = (line) => (line ? String(line.text).replace('Subproject commit ', '').trim().slice(0, 12) : t('r3.none'))
  return {
    path: diffStore.currentPath,
    old: short(minus),
    new: short(plus),
    from: minus ? String(minus.text).replace('Subproject commit ', '').trim() : '',
    to: plus ? String(plus.text).replace('Subproject commit ', '').trim() : '',
  }
})

function openSubmoduleDiff() {
  if (!submoduleChange.value) return
  submoduleChangePath.value = submoduleChange.value.path
  submoduleDiffVisible.value = true
}

const diffView = computed(() => {
  // A15: 链式浏览态下返回当前索引对应的 diff（懒加载未完成时为 null，走空态）
  if (diffStore.mode === 'chain') return diffStore.chainDiffs[diffStore.chainIndex] || null
  // R5 U2：未跟踪文件用 VFS 内容构造“全为新增”的只读 Diff
  if (diffStore.mode === 'untracked') return untrackedPreview.value
  if (diffStore.mode === 'staged') return diffStore.staged
  return diffStore.unstaged
})

// 3.3.3：HighlightPolicy 切换（by_line / by_word / by_char / none）
const diffHighlight = ref('by_word')
// R5 U2/U4：未跟踪文件预览 / 超大文件降级
const untrackedPreview = ref(null)
const hugeFile = ref(null)

// A15: chain 态下展示当前文件的实际模式（未暂存/已暂存/提交），避免 header 显示 "chain"
const headerMode = computed(() => {
  if (diffStore.mode === 'chain') {
    return diffStore.chainFiles[diffStore.chainIndex]?.mode || diffStore.chainMode
  }
  return diffStore.mode
})

// F-02: Diff 空态文案——区分"无选择"、"未跟踪文件"
const diffEmptyText = computed(() => {
  if (diffStore.mode === 'untracked') return t('repo.diff.emptyUntracked')
  return t('repo.diff.emptyPick')
})

// A15/A19: 链式浏览空态——区分"懒加载中"与"加载失败"
// （已加载但无变更的文件由 SimpleDiffViewer 自身的 no-change 空态呈现）
const chainEmptyText = computed(() => {
  const idx = diffStore.chainIndex
  if (diffStore.chainFailed[idx]) return t('repo.diff.chainFailed')
  if (diffStore.chainLoaded[idx]) return t('repo.diff.chainNoChange')
  return t('repo.diff.chainLoading')
})

// A15: 多选时提示已切换为链式浏览（单文件仍走原有单文件 Diff 路径）
const diffMultiHint = computed(() => {
  const chainLen = diffStore.chainFiles.length
  if (diffStore.mode !== 'chain' || chainLen <= 1) return ''
  const total = new Set(selectedFiles.value).size
  const extra = total - chainLen
  const suffix = extra > 0 ? t('repo.diff.multiHintSuffix', { count: extra }) : ''
  return t('repo.diff.multiHint', { total, suffix })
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
  if (untracked) return t('repo.blame.untracked')
  if (activeDiff.value?.binary) return t('repo.blame.binary')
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

const selectedLineCount = computed(() => (selectedLineKeys.value.length ? t('repo.diff.selectedLines', { count: selectedLineKeys.value.length }) : ''))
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
    ElMessage.warning(t('repo.lineOps.selectFirst'))
    return
  }
  try {
    await repo.stageLines(diffStore.currentPath, action, selectedLines.value)
    ElMessage.success(action === 'stage' ? t('repo.lineOps.staged') : action === 'unstage' ? t('repo.lineOps.unstaged') : t('repo.lineOps.reverted'))
    selectedLineKeys.value = []
    // Reload the diff for the current mode（3.3.3：传入 HighlightPolicy）
    if (diffStore.mode === 'staged') {
      await diffStore.loadStaged(repo.id, diffStore.currentPath, diffHighlight.value)
    } else {
      await diffStore.loadUnstaged(repo.id, diffStore.currentPath, diffHighlight.value)
    }
  } catch (e) {
    reportError(e, t('repo.lineOps.failed'))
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
      reportError(e, t('repo.conflict.loadFailed'))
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
  hugeFile.value = null
  untrackedPreview.value = null
  if (mode === 'untracked') {
    diffStore.setUntracked(path)
    try {
      const resp = await vfsFile(repo.id, path)
      if (resp?.encoding && resp.encoding !== 'text') {
        untrackedPreview.value = { path, binary: true, left_lines: [], right_lines: [] }
        return
      }
      const lines = String(resp?.content || '').split(String.fromCharCode(10))
      untrackedPreview.value = {
        path,
        binary: false,
        left_lines: [],
        right_lines: lines.map((text, i) => ({
          kind: '+', left_number: null, right_number: i + 1, text, inner_fragments: [],
        })),
      }
    } catch (e) {
      reportError(e, t('repo.diff.loadFailed'))
    }
    return
  }
  try {
    if (mode === 'staged') {
      await diffStore.loadStaged(repo.id, path, diffHighlight.value)
    } else {
      await diffStore.loadUnstaged(repo.id, path, diffHighlight.value)
    }
  } catch (e) {
    const err = e?.response?.data?.error || {}
    const msg = String(err.message || '')
    // R5 U4：超大文件 413 不再只弹裸 DIFF_TOO_BIG —— 进入降级视图（摘要 + 仅变更行）。
    if (err.code === 'PAYLOAD_TOO_LARGE' || msg.includes('DIFF_TOO_BIG')) {
      diffStore.setUntracked(path)
      hugeFile.value = {
        path,
        mode,
        stats: repo.fileStats?.[path] || null,
        diff: null,
        loading: false,
        error: msg,
      }
      return
    }
    reportError(e, t('repo.diff.loadFailed'))
    diffStore.setUntracked(path) // 清空视图，避免残留上一个文件内容
  }
}

async function loadHugeChanges() {
  if (!hugeFile.value || hugeFile.value.loading) return
  hugeFile.value.loading = true
  try {
    const d = hugeFile.value.mode === 'staged'
      ? await diffStaged(repo.id, hugeFile.value.path, diffHighlight.value, 'changes-only')
      : await diffUnstaged(repo.id, hugeFile.value.path, diffHighlight.value, 'changes-only')
    hugeFile.value.diff = d
  } catch (e) {
    reportError(e, t('repo.diff.loadFailed'))
  } finally {
    hugeFile.value.loading = false
  }
}

function formatBytes(n) {
  if (!n) return '0 B'
  if (n < 1024) return `${n} B`
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`
  return `${(n / (1024 * 1024)).toFixed(1)} MB`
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
    reportError(e, t('repo.diff.loadChainFailed'))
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
    ElMessage.error(t('repo.conflict.pathMissing'))
    return
  }
  try {
    // 支持两种 payload：{ choices: [...] }（per-block 行级采纳）或 { choice }（整文件）。
    if (payload && Array.isArray(payload.choices) && payload.choices.length) {
      await repo.resolveConflict(conflictPath, { choices: payload.choices })
    } else if (payload && payload.choice) {
      await repo.resolveConflict(conflictPath, { choices: [{ choice: payload.choice }] })
    } else {
      ElMessage.error(t('repo.conflict.choiceMissing'))
      return
    }
    ElMessage.success(t('repo.conflict.resolvedMarked'))
    mainView.value = 'diff'
  } catch (e) {
    reportError(e, t('repo.conflict.saveFailed'))
  }
}

/** 3.4.15：三栏编辑器中栏保存（含冲突标记时保持未解决）。 */
async function handleConflictSaveContent({ content }) {
  const conflictPath = repo.conflict?.path || diffStore.currentPath
  if (!conflictPath) {
    ElMessage.error(t('repo.conflict.pathMissing'))
    return
  }
  try {
    const result = await repo.doSaveConflictContent(conflictPath, content)
    if (result?.markers_remaining) {
      ElMessage.warning(t('repo.conflict.markersRemaining', { count: result.conflicts_left ?? 0 }))
      await repo.loadConflict(conflictPath)
      return
    }
    ElMessage.success(t('repo.conflict.resolvedMarked'))
    await repo.loadAll(repo.id)
    mainView.value = 'diff'
  } catch (e) {
    reportError(e, t('repo.conflict.saveFailed'))
  }
}

async function handleResolveBinary(side) {
  const conflictPath = repo.conflict?.path || diffStore.currentPath
  if (!conflictPath) {
    ElMessage.error(t('repo.conflict.pathMissing'))
    return
  }
  try {
    await repo.resolveConflict(conflictPath, { choices: [{ choice: side }] })
    ElMessage.success(t('repo.conflict.resolved'))
    mainView.value = 'diff'
  } catch (e) {
    reportError(e, t('repo.conflict.resolveFailed'))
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
    reportError(e, t('repo.blame.loadFailed'))
  } finally {
    blameLoading.value = false
  }
}

// ---- Phase 2: stash/tag/branch delete ----

async function handleClearStash() {
  try {
    await repo.clearStash()
    ElMessage.success(t('r3.stashCleared'))
  } catch (e) {
    reportError(e, t('common.deleteFailed'))
  }
}

async function handleCreateStash({ message, include_untracked, keep_index }) {
  await repo.createStash(message, include_untracked, !!keep_index)
}

async function handleApplyStash({ stashId, drop }) {
  try {
    await repo.applyStash(stashId, drop)
    ElMessage.success(t('repo.stash.applied'))
  } catch (e) {
    reportError(e, t('repo.stash.applyFailed'))
  }
}

async function handleDropStash({ stashId }) {
  try {
    await repo.dropStash(stashId)
    ElMessage.success(t('repo.stash.dropped'))
  } catch (e) {
    reportError(e, t('repo.stash.dropFailed'))
  }
}

async function handleCreateTag({ name, ref, annotated, message }) {
  try {
    await repo.createTag(name, ref, annotated, message)
    ElMessage.success(t('repo.tag.created', { name }))
  } catch (e) {
    reportError(e, t('repo.tag.createFailed'))
  }
}

async function handlePushTag(tag) {
  try {
    await repo.pushTag(tag.name)
    ElMessage.success(t('repo.tag.pushed', { name: tag.name }))
  } catch (e) {
    reportError(e, t('repo.tag.pushFailed'))
  }
}

async function handleDeleteTag(tag) {
  try {
    await repo.deleteTag(tag.name)
    ElMessage.success(t('repo.tag.deleted', { name: tag.name }))
  } catch (e) {
    reportError(e, t('repo.tag.deleteFailed'))
  }
}

async function handleDeleteRemoteTag(tag) {
  // Delete remote first, then local: remote failure aborts local deletion
  // (spec: 远程 tag 删除先删远程后删本地).
  try {
    await repo.doDeleteRemoteTag(tag.name, 'origin')
    await repo.deleteTag(tag.name)
    ElMessage.success(t('repo.tag.deletedRemote', { name: tag.name }))
  } catch (e) {
    reportError(e, t('repo.tag.deleteRemoteFailed'))
  }
}

async function handleDeleteBranch(name, force = false) {
  try {
    await repo.deleteBranch(name, force)
    ElMessage.success(t('repo.branch.deleted', { name }))
  } catch (e) {
    // 归一化但不提示：先判断是否「分支未合并」以决定弹强确认还是报错，
    // 保证同一错误只提示一次（N2-06：此处不是「调用方自己 toast」模式）。
    if (isCancelled(e)) return
    const msg = normalizeError(e, t('repo.branch.deleteFailed')).message
    if (msg.includes(t('repo.branch.unmergedMarker')) && !force) {
      ElMessageBox.confirm(
        t('repo.branch.forceDeleteMessage', { msg }),
        t('repo.branch.forceDeleteTitle'),
        { confirmButtonText: t('repo.branch.forceDelete'), cancelButtonText: t('common.cancel'), type: 'warning' }
      ).then(async () => {
        await repo.deleteBranch(name, true)
        ElMessage.success(t('repo.branch.deletedForce', { name }))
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
    ElMessage.success(t('repo.init.completed'))
    isNonGitProject.value = false
    await repo.loadAll(projectId.value)
    await repo.loadLog(1, 50)
  } catch (e) {
    reportError(e, t('repo.init.failed'))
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

let unsubscribeProjectEvents = null
let projectEventTimer = null

onMounted(async () => {
  window.addEventListener('keydown', onGlobalKeydown)
  window.addEventListener('heimdall:repo-action', onRepoAction)
  // R5 U9：兼容视图（RepoView）此前没有 SSE 订阅，外部保存后 Changes 不自动刷新。
  unsubscribeProjectEvents = subscribeProjectEvents(() => {
    // project_key 是仓库路径而非 project id；RepoView 只显示当前项目，保守刷新即可。
    if (projectEventTimer) clearTimeout(projectEventTimer)
    projectEventTimer = setTimeout(() => {
      repo.refreshStatus(true).catch(() => {})
    }, 150)
  })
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
  window.removeEventListener('heimdall:repo-action', onRepoAction)
  if (unsubscribeProjectEvents) unsubscribeProjectEvents()
  if (projectEventTimer) clearTimeout(projectEventTimer)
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
    ElMessage.success(t('repo.stage.success'))
  } catch (e) {
    reportError(e, t('repo.stage.failed'))
  }
}

async function unstageSelected() {
  try {
    await repo.unstage(selectedFiles.value)
    ElMessage.success(t('repo.unstage.success'))
  } catch (e) {
    reportError(e, t('repo.unstage.failed'))
  }
}

async function stageAll() {
  const files = [...(repo.status?.unstaged || []), ...(repo.status?.untracked || [])].map((f) => f.path)
  try {
    await repo.stage(files)
    ElMessage.success(t('repo.stage.allSuccess'))
  } catch (e) {
    reportError(e, t('repo.stage.failed'))
  }
}

async function unstageAll() {
  const files = (repo.status?.staged || []).map((f) => f.path)
  try {
    await repo.unstage(files)
    ElMessage.success(t('repo.unstage.allSuccess'))
  } catch (e) {
    reportError(e, t('repo.unstage.failed'))
  }
}

async function discardSelected() {
  // A40: 已暂存文件必须"请先取消暂存"，不参与回滚。
  if (selectedStaged.value.length > 0) {
    ElMessage.warning(t('repo.stagedHint'))
    return
  }
  const targets = [...selectedUnstaged.value, ...selectedUntracked.value]
  if (targets.length === 0) {
    ElMessage.warning(t('repo.discard.noTargets'))
    return
  }
  try {
    const hasUntracked = selectedUntracked.value.length > 0
    if (hasUntracked) {
      // A41: 未跟踪文件回滚属于删除操作，需要强确认。
      // B-1: 混合选择时，将已修改文件一并写入强确认文案，避免其在同一确认下被静默回滚。
      const message = selectedUnstaged.value.length > 0
        ? t('repo.discard.untrackedMixedMessage', {
            untracked: selectedUntracked.value.join(', '),
            unstaged: selectedUnstaged.value.join(', '),
          })
        : t('repo.discard.untrackedMessage', { untracked: selectedUntracked.value.join(', ') })
      await ElMessageBox.confirm(
        message,
        t('common.warning'),
        { type: 'warning', confirmButtonText: t('repo.discard.deleteFile'), cancelButtonText: t('common.cancel') }
      )
    }
    const confirm = hasUntracked // 已通过强确认对话框（删除文件）
    if (selectedUnstaged.value.length > 0 && !hasUntracked) {
      await ElMessageBox.confirm(
        t('repo.discard.confirmMessage', { files: selectedUnstaged.value.join('\n') }),
        t('repo.discard.confirmTitle'),
        { type: 'warning', confirmButtonText: t('repo.discard.confirm'), cancelButtonText: t('common.cancel') }
      )
    }
    await repo.discard(targets, confirm)
    ElMessage.success(t('repo.discard.success'))
  } catch (e) {
    // reportError 内部已对 cancel/close 返回 null 且不提示（用户取消不弹错误）
    reportError(e, t('repo.discard.failed'))
  }
}

async function handleCommit({ message, description, amend, sign, signoff, no_verify, signing_key, fixup }) {
  commitOriginalMessage.value = message
  commitHooks.value = []
  commitHooksSkipped.value = false
  commitSigned.value = false
  commitFinalMessage.value = ''
  try {
    const result = await repo.commitChanges(message, description, {
      amend: !!amend,
      sign: !!sign,
      signoff: !!signoff,
      no_verify: !!no_verify,
      fixup: fixup || undefined,
      signing_key: signing_key || undefined,
    })
    commitHooks.value = Array.isArray(result?.hooks) ? result.hooks : []
    commitHooksSkipped.value = !!result?.hooks_skipped
    commitSigned.value = !!result?.signed
    commitFinalMessage.value = result?.message || message
    ElMessage.success(t('repo.commitAction.success'))
    if (Array.isArray(result?.warnings) && result.warnings.length) {
      ElMessage.info(result.warnings.join(t('r3.warningSep')))
    }
    // 签名配置可能在本次提交后仍保持；刷新以反映 commit.gpgsign 等变化（缓存 5s）。
    loadSigningConfig()
  } catch (e) {
    const err = normalizeError(e, t('repo.commitAction.failed'))
    if (Array.isArray(err.hooks)) {
      commitHooks.value = err.hooks
      commitHooksSkipped.value = false
      commitSigned.value = false
      commitFinalMessage.value = ''
    }
    if (err.code === 'HOOK_FAILED' || err.code === 'HOOK_TIMEOUT'
        || err.code === 'HOOK_INTERPRETER_MISSING') {
      ElMessageBox.alert(err.detail || err.message, t('repo.hookRejectedTitle'), { type: 'error' })
      return
    }
    if (String(err.code || '').startsWith('SIGNING_')) {
      ElMessageBox.alert(
        `${err.message}

${signingConfig.value?.config_hint || ''}`,
        t('repo.signingFailedTitle'),
        { type: 'error' },
      )
      return
    }
    reportError(e, t('repo.commitAction.failed'))
  }
}

/// 3.4.12：加载签名配置（缓存命中 <5ms；缺失时前端仍可提交，只是 sign 会被后端拒绝）。
async function loadSigningConfig() {
  if (!repo.id) return
  try {
    signingConfig.value = await getSigningConfig(repo.id)
  } catch {
    signingConfig.value = null
  }
}

/// 打开仓库/切换仓库时加载签名配置（repo.id 由 loadAll 异步写入）。
watch(() => repo.id, (v) => {
  if (v) loadSigningConfig()
}, { immediate: true })

/// 3.4.13：识别 AUTHENTICATION_REQUIRED → 弹认证框，并在保存凭证后重试一次。
async function maybeAuthChallenge(e, retry, remoteName) {
  const err = normalizeError(e, '')
  // 多账户鉴权：AUTHENTICATION_FAILED 时弹出账号选择器而非凭证输入框
  if (err.code === 'AUTHENTICATION_FAILED') {
    // N-8：按 login 匹配 RemotePanel 已加载的账户取 id（找不到传空串），
    // 使 AccountPicker 行级「已试过」✕ 徽章（acc.id === triedAccountId）
    // 在 401 重试场景生效。注：autoAccountName / boundAccountName 此前
    // 不在 RemotePanel defineExpose 暴露面内，经暴露代理读取恒 undefined
    // ——名字横幅实际同样从未生效，本轮一并暴露接线。
    const triedAccountName = remotePanelRef.value?.autoAccountName || remotePanelRef.value?.boundAccountName || ''
    const triedAccountId = (remotePanelRef.value?.githubAccounts || [])
      .find(a => a.login === triedAccountName)?.id || ''
    remotePanelRef.value?.onAuthFailure(triedAccountId, triedAccountName)
    return true
  }
  if (err.code === 'AUTHENTICATION_REQUIRED' && err.challenge) {
    authChallenge.value = err.challenge
    pendingAuth = retry
    pendingAuthRemote = remoteName || (repo.remotes[0]?.name || 'origin')
    authVisible.value = true
    return true
  }
  return false
}

async function handleAuthSubmit(payload) {
  authSubmitting.value = true
  try {
    if (payload.kind === 'http-basic') {
      await storeHttpCredential(repo.id, pendingAuthRemote, payload.username, payload.password)
    } else {
      await storeSshPassphrase(
        repo.id,
        payload.key_path || authChallenge.value?.key_path || '',
        payload.passphrase,
      )
    }
    authVisible.value = false
    const retry = pendingAuth
    pendingAuth = null
    authChallenge.value = null
    if (retry) await retry()
  } catch (e) {
    reportError(e, t('repo.auth.saveFailed'))
  } finally {
    authSubmitting.value = false
  }
}

async function handleCheckout({ branch, strategy }) {
  try {
    const result = await repo.checkout(branch, strategy)
    if (result.final_state === 'kept_stashed') {
      ElMessage.warning(t('repo.checkout.keptStashed'))
    } else {
      ElMessage.success(t('repo.checkout.switched', { branch }))
    }
  } catch (e) {
    reportError(e, t('repo.checkout.failed'))
  }
}

async function handleRenameBranch({ old: oldName, new: newName }) {
  try {
    await repo.renameBranch(oldName, newName)
    ElMessage.success(t('r3.renameDone', { name: newName }))
  } catch (e) {
    reportError(e, t('r3.renameError'))
  }
}

async function handleCreateBranch({ name, checkout, start_point }) {
  try {
    if (start_point) {
      const { createBranch } = await import('../api')
      await createBranch(repo.id, name, start_point, !!checkout)
      await repo.loadAll(repo.id)
    } else {
      await repo.createBranchAndCheckout(name)
    }
    ElMessage.success(t('repo.branch.created', { name }))
  } catch (e) {
    reportError(e, t('repo.branch.createFailed'))
  }
}

async function loadMoreLog() {
  logPage.value += 1
  const entries = await repo.loadLog(logPage.value, 50, true)
  hasMoreLog.value = entries.length === 50
}

async function handleFetch({ remote: name, all = false, prune = false, auth_retry = false, _fromAuth = false }) {
  try {
    const result = await remote.fetchRemote(repo.id, name, { all, prune, auth_retry })
    await repo.loadAll(repo.id)
    const count = Array.isArray(result?.fetched) ? result.fetched.length : 0
    ElMessage.success(
      count
        ? t('repo.remotePanel.fetchUpdated', { count })
        : t('repo.remotePanel.fetchDone'),
    )
    remotePanelRef.value?.onOperationSuccess()
  } catch (e) {
    if (!_fromAuth && await maybeAuthChallenge(
      e,
      () => handleFetch({ remote: name, all, prune, auth_retry: true, _fromAuth: true }),
      name,
    )) return
    reportError(e, t('repo.remotePanel.fetchFailed'))
  }
}

async function handlePull({ remote: name, strategy, auth_retry = false, _fromAuth = false }) {
  try {
    await remote.pull(repo.id, name, 'HEAD', strategy, { auth_retry })
    await repo.loadAll(repo.id)
    ElMessage.success(t('repo.remotePanel.pullDone'))
    remotePanelRef.value?.onOperationSuccess()
  } catch (e) {
    if (!_fromAuth && await maybeAuthChallenge(
      e,
      () => handlePull({ remote: name, strategy, auth_retry: true, _fromAuth: true }),
      name,
    )) return
    const err = normalizeError(e, t('repo.remotePanel.pullFailed'))
    if (err.code === 'CONFLICT') {
      leftTab.value = 'changes'
      await repo.refreshStatus(true)
      ElMessage.warning(t('repo.remotePanel.pullConflict'))
      return
    }
    reportError(e, t('repo.remotePanel.pullFailed'))
  }
}

async function handlePush({
  remote: name,
  force = false,
  force_with_lease = false,
  confirm_force = false,
  auth_retry = false,
  skip_preview = false,
  _fromAuth = false,
}) {
  // 3.4.13：禁止裸 --force，只允许 --force-with-lease。
  if (force && !force_with_lease) {
    ElMessage.warning(t('repo.remotePanel.forceLeaseOnly'))
    force_with_lease = true
  }
  const remoteName = name || (repo.remotes[0]?.name || 'origin')
  // 第一次点击 Push：先拉取预检并让用户确认（ahead commits / 大文件 / 受保护分支）。
  if (!skip_preview) {
    try {
      const preview = await pushPreview(repo.id, remoteName, repo.current)
      pushPreviewData.value = preview
      pushPreviewBranch.value = preview?.branch || repo.current
      pendingPushRemote = remoteName
      pushPreviewVisible.value = true
    } catch (e) {
      reportError(e, t('repo.remotePanel.previewFailed'))
    }
    return
  }
  pushing.value = true
  try {
    const result = await remote.push(
      repo.id, remoteName, repo.current, false, !!force_with_lease,
      { auth_retry, confirm_force },
    )
    const msgs = Array.isArray(result?.remote_messages) ? result.remote_messages : []
    ElMessage.success(msgs.length ? t('r3.pushDoneWithMessages', { done: t('repo.remotePanel.pushDone'), messages: msgs.join(t('r3.warningSep')) }) : t('repo.remotePanel.pushDone'))
    remotePanelRef.value?.onOperationSuccess()
  } catch (e) {
    if (!_fromAuth && await maybeAuthChallenge(
      e,
      () => handlePush({
        remote: remoteName, force_with_lease, confirm_force, auth_retry: true,
        skip_preview: true, _fromAuth: true,
      }),
      remoteName,
    )) return
    const err = normalizeError(e, t('repo.remotePanel.pushFailed'))
    if (err.code === 'PUSH_REJECTED') {
      ElMessageBox.confirm(
        t('repo.remotePanel.pushRejectedMessage', { message: err.message }),
        t('repo.remotePanel.pushRejectedTitle'),
        {
          confirmButtonText: t('repo.remotePanel.pullThenRetry'),
          cancelButtonText: t('repo.remotePanel.forceLease'),
          distinguishCancelAndClose: true,
          type: 'warning',
        },
      ).then(async () => {
        await handlePull({ remote: remoteName })
      }).catch(async (action) => {
        if (action === 'cancel') {
          await handlePush({
            remote: remoteName, force_with_lease: true,
            confirm_force: true, skip_preview: true,
          })
        }
      })
      return
    }
    if (err.code === 'CONFIRM_REQUIRED' || err.code === 'FORCE_NOT_ALLOWED') {
      ElMessage.warning(err.message)
      return
    }
    reportError(e, t('repo.remotePanel.pushFailed'))
  } finally {
    pushing.value = false
  }
}

async function handlePushPreviewConfirm({ force_with_lease, confirm_force }) {
  pushPreviewVisible.value = false
  await handlePush({
    remote: pendingPushRemote,
    force_with_lease,
    confirm_force,
    skip_preview: true,
  })
}

async function handleMerge({ branch, mode }) {
  try {
    await repo.merge(branch, mode)
    mergeVisible.value = false // F-03: 合并成功后才关闭对话框（emit 是同步的，不能 await）
    ElMessage.success(t('repo.merge.success'))
  } catch (e) {
    // 归一化但不提示：先判断是否冲突以决定弹「是否中止」还是直接报错
    if (isCancelled(e)) return
    const msg = normalizeError(e, t('repo.merge.failed')).message
    if (msg.includes(t('repo.merge.conflictMarker'))) {
      leftTab.value = 'changes'
      await repo.refreshStatus(true)
      ElMessageBox.confirm(t('repo.merge.conflictMessage'), t('repo.merge.conflictTitle'), {
        confirmButtonText: t('repo.merge.abortMerge'),
        cancelButtonText: t('repo.merge.keepConflict'),
        type: 'warning',
      }).then(async () => {
        await repo.mergeAbort()
        ElMessage.success(t('repo.merge.aborted'))
      }).catch(() => {})
    } else {
      ElMessage.error(msg)
    }
  }
}

async function handleReset({ mode, ref }) {
  try {
    await ElMessageBox.confirm(
      t('repo.reset.confirmMessage', { mode, ref }),
      t('repo.reset.confirmTitle'),
      { type: 'warning', confirmButtonText: t('repo.reset.confirm'), cancelButtonText: t('common.cancel') }
    )
    await repo.reset(mode, ref)
    resetVisible.value = false
    ElMessage.success(t('repo.reset.success', { mode }))
  } catch (e) {
    // reportError 内部对 cancel/close 返回 null 且不提示（用户取消不弹错误）
    reportError(e, t('repo.reset.failed'))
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
.huge-diff { padding: 8px; display: flex; flex-direction: column; gap: 8px; }
.huge-diff-summary { display: flex; gap: 16px; font-size: 12px; color: var(--el-text-color-secondary); }
</style>
