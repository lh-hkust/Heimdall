<template>
  <div class="git-workspace">
    <div class="gw-left">
      <div class="gw-left-section gw-tree-section">
        <ProjectTreeView
          :project-id="projectId"
          :project-name="projectName"
          @select-file="onSelectFile"
        />
      </div>
      <div class="gw-left-section gw-changes-section">
        <div class="gw-section-header">
          <span>Changes</span>
          <el-tag v-if="changesCount" size="small" type="warning">{{ changesCount }}</el-tag>
        </div>
        <div class="gw-changes-content">
          <div v-if="stagedFiles.length" class="gw-change-group">
            <div class="gw-change-group-title">已暂存 ({{ stagedFiles.length }})</div>
            <div
              v-for="f in stagedFiles"
              :key="f.path"
              class="gw-change-file"
              @click="openFile(f.path, 'staged')"
            >
              <span class="gw-change-status staged">M</span>
              <span class="gw-change-path">{{ f.path }}</span>
            </div>
          </div>
          <div v-if="unstagedFiles.length" class="gw-change-group">
            <div class="gw-change-group-title">已修改 ({{ unstagedFiles.length }})</div>
            <div
              v-for="f in unstagedFiles"
              :key="f.path"
              class="gw-change-file"
              @click="openFile(f.path, 'unstaged')"
            >
              <span class="gw-change-status modified">M</span>
              <span class="gw-change-path">{{ f.path }}</span>
            </div>
          </div>
          <div v-if="untrackedFiles.length" class="gw-change-group">
            <div class="gw-change-group-title">未跟踪 ({{ untrackedFiles.length }})</div>
            <div
              v-for="f in untrackedFiles"
              :key="f.path"
              class="gw-change-file"
              @click="openFile(f.path, 'untracked')"
            >
              <span class="gw-change-status untracked">?</span>
              <span class="gw-change-path">{{ f.path }}</span>
            </div>
          </div>
          <div v-if="!changesCount" class="gw-empty">无变更</div>
        </div>
        <div class="gw-commit-area">
          <input
            v-model="commitMessage"
            class="gw-commit-input"
            placeholder="提交信息"
            @keyup.enter="handleCommit"
          />
          <button
            class="gw-commit-btn"
            :disabled="!canCommit"
            @click="handleCommit"
          >提交</button>
        </div>
      </div>
    </div>
    <div class="gw-center">
      <div v-if="!isGitRepo" class="gw-non-git">
        <el-alert title="非 Git 目录" type="warning" show-icon :closable="false">
          <span>当前目录不是 Git 仓库，Git 功能不可用。</span>
          <el-button size="small" type="primary" :loading="initLoading" style="margin-left: 12px;" @click="initCurrentProject">初始化 Git 仓库</el-button>
        </el-alert>
      </div>
      <EditorArea v-else :project-id="projectId" />
    </div>
    <div class="gw-right">
      <div class="gw-section-header">
        <span>提交历史</span>
      </div>
      <div v-if="repo.log.length" class="gw-commit-list">
        <div v-for="commit in repo.log" :key="commit.hash" class="gw-commit-item">
          <span class="gw-commit-hash">{{ commit.hash?.substring(0, 7) }}</span>
          <span class="gw-commit-msg">{{ commit.message }}</span>
        </div>
      </div>
      <div v-else class="gw-empty">无提交历史</div>
      <div class="gw-section-header">
        <span>分支</span>
      </div>
      <div class="gw-branch-info">
        <span class="gw-branch-current">{{ repo.current || '—' }}</span>
      </div>
    </div>
  </div>
</template>

<script setup>
import { computed, onMounted, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { useRepoStore } from '../stores/repo'
import { useEditorStore } from '../stores/editor'
import { getProject, initRepo, handleError } from '../api'
import ProjectTreeView from '../projecttree/ProjectTreeView.vue'
import EditorArea from '../components/editor/EditorArea.vue'

const props = defineProps({
  projectId: { type: String, required: true },
  isGitRepo: { type: Boolean, default: true },
})
const emit = defineEmits(['select-file'])

const repo = useRepoStore()
const editorStore = useEditorStore()
const isNonGit = ref(false)
const projectPath = ref('')
const initLoading = ref(false)
const commitMessage = ref('')

const changesCount = computed(() => {
  const s = repo.status
  return s ? s.staged.length + s.unstaged.length + s.untracked.length + s.conflicted.length : 0
})

const stagedFiles = computed(() => repo.status?.staged || [])
const unstagedFiles = computed(() => repo.status?.unstaged || [])
const untrackedFiles = computed(() => repo.status?.untracked || [])

const canCommit = computed(() => {
  return stagedFiles.value.length > 0 && commitMessage.value.trim()
})

function onSelectFile(path) {
  emit('select-file', path)
  // 项目树双击文件 → 在编辑器中打开（编辑器框架 3.2.2）
  openInEditor(path)
}

/** 在编辑器中打开文件 */
async function openInEditor(path) {
  try {
    await editorStore.openFile(props.projectId, path)
    document.title = `${path.split('/').pop()} — Heimdall`
  } catch (e) {
    ElMessage.error(handleError(e, '打开文件失败'))
  }
}

/** 变更列表点击文件 → 在编辑器中打开（GitWorkspace 中央区域为 EditorArea，无 diff 视图） */
function openFile(path, _mode) {
  openInEditor(path)
}

async function handleCommit() {
  if (!canCommit.value) return
  try {
    await repo.commitChanges(commitMessage.value, '')
    commitMessage.value = ''
    ElMessage.success('提交成功')
  } catch (e) {
    ElMessage.error(handleError(e, '提交失败'))
  }
}

async function initCurrentProject() {
  initLoading.value = true
  try {
    await initRepo(projectPath.value)
    ElMessage.success('Git 仓库初始化完成')
    await repo.loadAll(props.projectId)
  } catch (e) {
    ElMessage.error(handleError(e, '初始化失败'))
  } finally {
    initLoading.value = false
  }
}

onMounted(async () => {
  try {
    const project = await getProject(props.projectId)
    isNonGit.value = project.is_git_repo === false
    projectPath.value = project.path || ''
  } catch {
    isNonGit.value = false
  }
  if (!isNonGit.value) {
    try {
      await repo.loadAll(props.projectId)
      await repo.loadLog(1, 50)
    } catch {
      // silent
    }
  }
})
</script>

<style scoped>
.git-workspace {
  display: flex;
  height: 100%;
  background: var(--ide-bg-editor);
  overflow: hidden;
}

.gw-left {
  display: flex;
  flex-direction: column;
  width: 300px;
  border-right: 1px solid var(--ide-border);
  overflow: hidden;
}

.gw-left-section {
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

.gw-tree-section {
  flex: 1;
  min-height: 200px;
}

.gw-changes-section {
  height: 300px;
  border-top: 1px solid var(--ide-border-light);
}

.gw-section-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 4px 8px;
  font-size: var(--ide-font-size-small);
  font-weight: 600;
  color: var(--ide-fg);
  background: var(--ide-bg-toolbar);
  border-bottom: 1px solid var(--ide-border-light);
}

.gw-changes-content {
  flex: 1;
  overflow: auto;
  padding: 4px 0;
}

.gw-change-group {
  margin-bottom: 4px;
}

.gw-change-group-title {
  padding: 2px 8px;
  font-size: var(--ide-font-size-small);
  color: var(--ide-fg-secondary);
  font-weight: 500;
}

.gw-change-file {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 2px 8px;
  cursor: pointer;
  font-size: var(--ide-font-size-small);
}

.gw-change-file:hover {
  background: var(--ide-bg-tree-hover);
}

.gw-change-status {
  width: 14px;
  text-align: center;
  font-weight: bold;
  font-size: 11px;
}

.gw-change-status.staged {
  color: var(--ide-git-added);
}

.gw-change-status.modified {
  color: var(--ide-git-modified);
}

.gw-change-status.untracked {
  color: var(--ide-git-untracked);
}

.gw-change-path {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.gw-commit-area {
  display: flex;
  gap: 4px;
  padding: 4px 8px;
  border-top: 1px solid var(--ide-border-light);
  background: var(--ide-bg-toolbar);
}

.gw-commit-input {
  flex: 1;
  padding: 2px 6px;
  border: 1px solid var(--ide-border);
  background: var(--ide-bg-input);
  color: var(--ide-fg);
  font-size: var(--ide-font-size-small);
  outline: none;
}

.gw-commit-btn {
  padding: 2px 12px;
  border: 1px solid var(--ide-accent);
  background: var(--ide-accent);
  color: #fff;
  cursor: pointer;
  font-size: var(--ide-font-size-small);
  border-radius: 2px;
}

.gw-commit-btn:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

.gw-center {
  flex: 1;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

.gw-editor-empty {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  color: var(--ide-fg-editor-empty);
}

.gw-non-git {
  padding: 16px;
}

.gw-right {
  display: flex;
  flex-direction: column;
  width: 260px;
  border-left: 1px solid var(--ide-border);
  overflow: hidden;
}

.gw-commit-list {
  flex: 1;
  overflow: auto;
}

.gw-commit-item {
  display: flex;
  gap: 8px;
  padding: 4px 8px;
  font-size: var(--ide-font-size-small);
  border-bottom: 1px solid var(--ide-border-light);
  cursor: pointer;
}

.gw-commit-item:hover {
  background: var(--ide-bg-tree-hover);
}

.gw-commit-hash {
  color: var(--ide-fg-link);
  font-family: monospace;
  flex-shrink: 0;
}

.gw-commit-msg {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.gw-branch-info {
  padding: 4px 8px;
  font-size: var(--ide-font-size-small);
}

.gw-branch-current {
  color: var(--ide-fg-link);
}

.gw-empty {
  padding: 16px 8px;
  text-align: center;
  color: var(--ide-fg-secondary);
  font-size: var(--ide-font-size-small);
}
</style>
