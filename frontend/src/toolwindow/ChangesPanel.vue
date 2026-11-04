<template>
  <div class="changes-panel" data-test="changes-toolwindow">
    <OperationBanner
      :op="opInProgress"
      :conflicted-count="conflicted.length"
      :loading="opLoading"
      @abort="handleOpAbort"
      @continue="handleOpContinue"
      @skip="handleOpSkip"
    />

    <ChangeFileList
      :staged="staged"
      :unstaged="unstaged"
      :untracked="untracked"
      :conflicted="conflicted"
      @open-file="openFile"
      @open-editor="openInEditor"
      @selection="onSelection"
      @stage-all="stageAll"
      @unstage-all="unstageAll"
    />

    <div class="cp-ops">
      <el-button size="small" :disabled="!selected.length" @click="stageSelected">暂存选中</el-button>
      <el-button size="small" :disabled="!selected.length" @click="unstageSelected">取消暂存</el-button>
      <el-button size="small" text @click="refresh">刷新</el-button>
    </div>

    <el-divider class="cp-divider" />

    <CommitEditor
      :staged-count="staged.length"
      :can-commit="canCommit"
      :merge-in-progress="opInProgress === 'merge'"
      :detached="head?.detached"
      @commit="handleCommit"
    />
  </div>
</template>

<script setup>
/**
 * `changes` 工具窗口的真实内容（R3 审计 P1：此前注册时没有 component，
 * 点开左栏只剩标题 "Changes"、项目树消失）。
 *
 * 复用既有 `ChangeFileList` + `CommitEditor` + `OperationBanner`（**只读导入**，
 * 不修改 components/ 下的任何文件），数据源统一走 repo store，因此与编辑器区的
 * RepoView 变更面板是同一份数据（不产生第二套变更语义）。
 */
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { useRepoStore } from '../stores/repo'
import { useEditorStore } from '../stores/editor'
import { handleError } from '../api'
import ChangeFileList from '../components/ChangeFileList.vue'
import CommitEditor from '../components/CommitEditor.vue'
import OperationBanner from '../components/OperationBanner.vue'

const props = defineProps({
  projectId: { type: String, default: '' },
  // IdeToolWindowPane 会统一透传 projectName，这里接收但不需要
  projectName: { type: String, default: '' },
})

const repo = useRepoStore()
const editorStore = useEditorStore()

const selected = ref([])
const opLoading = ref(false)

const staged = computed(() => repo.status?.staged || [])
const unstaged = computed(() => repo.status?.unstaged || [])
const untracked = computed(() => repo.status?.untracked || [])
const conflicted = computed(() => repo.status?.conflicted || [])
const opInProgress = computed(() => repo.status?.op_in_progress || null)
const head = computed(() => repo.head)
const canCommit = computed(() => staged.value.length > 0 && !opInProgress.value)

async function load() {
  const id = props.projectId || repo.id
  if (!id) return
  try {
    if (repo.id !== id) {
      await repo.loadAll(id)
      return
    }
    // 工具窗每次激活都强制刷新（force 绕过后端 2s 状态缓存）。
    // 不在已加载时提前 return：否则展示的是项目打开时的陈旧快照——
    // 审计 R6 / F2-07「变更不自动刷新」会让用户以为 Changes 面板坏了。
    await repo.refreshStatus(true)
  } catch (e) {
    ElMessage.error(handleError(e, '加载变更失败'))
  }
}

async function refresh() {
  if (!repo.id) return
  try {
    await repo.refreshStatus()
  } catch (e) {
    ElMessage.error(handleError(e, '刷新失败'))
  }
}

function onSelection(sel) {
  selected.value = [...(sel.staged || []), ...(sel.unstaged || []), ...(sel.untracked || [])]
}

function openFile(path) {
  // 双击/勾选：在编辑器打开文件（与 RepoView 行为一致，不在工具窗口内嵌 Diff）
  openInEditor(path)
}

async function openInEditor(path) {
  const id = props.projectId || repo.id
  if (!id || !path) return
  await editorStore.openFile(id, path)
}

async function stageSelected() {
  if (!selected.value.length) return
  try {
    await repo.stage(selected.value)
    ElMessage.success(`已暂存 ${selected.value.length} 个文件`)
    selected.value = []
  } catch (e) {
    ElMessage.error(handleError(e, '暂存失败'))
  }
}

async function unstageSelected() {
  if (!selected.value.length) return
  try {
    await repo.unstage(selected.value)
    ElMessage.success(`已取消暂存 ${selected.value.length} 个文件`)
    selected.value = []
  } catch (e) {
    ElMessage.error(handleError(e, '取消暂存失败'))
  }
}

async function stageAll() {
  const files = [...unstaged.value, ...untracked.value].map((f) => f.path)
  if (!files.length) {
    ElMessage.info('没有可暂存的变更')
    return
  }
  try {
    await repo.stage(files)
    ElMessage.success(`已暂存 ${files.length} 个文件`)
  } catch (e) {
    ElMessage.error(handleError(e, '暂存失败'))
  }
}

async function unstageAll() {
  const files = staged.value.map((f) => f.path)
  if (!files.length) return
  try {
    await repo.unstage(files)
    ElMessage.success(`已取消暂存 ${files.length} 个文件`)
  } catch (e) {
    ElMessage.error(handleError(e, '取消暂存失败'))
  }
}

async function handleCommit({ message, description }) {
  if (!repo.id) return
  try {
    await repo.commitChanges(message, description)
    ElMessage.success('提交成功')
  } catch (e) {
    ElMessage.error(handleError(e, '提交失败'))
  }
}

async function handleOpAbort() {
  opLoading.value = true
  try {
    const op = opInProgress.value
    if (op === 'merge') await repo.mergeAbort()
    else if (op === 'rebase') await repo.rebaseAbort()
    else ElMessage.warning(`暂不支持中止 ${op} 操作`)
    await refresh()
  } catch (e) {
    ElMessage.error(handleError(e, '中止操作失败'))
  } finally {
    opLoading.value = false
  }
}

async function handleOpContinue() {
  opLoading.value = true
  try {
    const op = opInProgress.value
    if (op === 'rebase') await repo.rebaseContinue()
    else ElMessage.warning(`暂不支持继续 ${op} 操作`)
    await refresh()
  } catch (e) {
    ElMessage.error(handleError(e, '继续操作失败'))
  } finally {
    opLoading.value = false
  }
}

function handleOpSkip() {
  // 跳过当前 patch（仅 rebase 语义）；repo store 暂无 skip 封装，显式提示
  ElMessage.info('跳过当前补丁：请在中止/继续入口中选择，或使用交互式 Rebase')
}

onMounted(() => {
  load()
  startChangeEvents()
})
onUnmounted(stopChangeEvents)
watch(() => props.projectId, load)

// ---- 变更自动刷新（审计 R6 / F4-02）--------------------------------------
// 后端 `GET /api/events`（SSE）在 VFS 检测到改动后推送 `event: change`，
// payload 为 `{ seq, project_key, kind, path }`。面板挂载期间订阅并**去抖**
// 刷新状态；SSE 不可用（代理不支持流式/端点缺失）时回退 5s 轮询。
// 这解决了“保存/外部改动后 Changes 不出现该文件”的最高频反馈。
let changeSource = null
let changeTimer = null
let fallbackTimer = null

function scheduleRefresh() {
  if (changeTimer) clearTimeout(changeTimer)
  // 去抖 400ms：编辑器保存会连续触发 modify/rename 多个事件
  changeTimer = setTimeout(() => {
    changeTimer = null
    refresh().catch(() => { /* 下一轮事件/轮询重试 */ })
  }, 400)
}

function startChangeEvents() {
  if (typeof window === 'undefined' || typeof window.EventSource !== 'function') {
    fallbackTimer = window.setInterval(scheduleRefresh, 5000)
    return
  }
  try {
    const source = new window.EventSource('/api/events')
    source.addEventListener('change', scheduleRefresh)
    source.addEventListener('lagged', scheduleRefresh)
    source.onerror = () => {
      // 关闭后改用轮询（不静默：轮询本身就是降级路径）
      try { source.close() } catch { /* ignore */ }
      if (changeSource === source) changeSource = null
      if (!fallbackTimer) fallbackTimer = window.setInterval(scheduleRefresh, 5000)
    }
    changeSource = source
  } catch {
    fallbackTimer = window.setInterval(scheduleRefresh, 5000)
  }
}

function stopChangeEvents() {
  if (changeTimer) { clearTimeout(changeTimer); changeTimer = null }
  if (fallbackTimer) { clearInterval(fallbackTimer); fallbackTimer = null }
  if (changeSource) {
    try { changeSource.close() } catch { /* ignore */ }
    changeSource = null
  }
}
</script>

<style scoped>
.changes-panel {
  display: flex;
  flex-direction: column;
  overflow: auto;
  height: 100%;
}

.cp-ops {
  display: flex;
  gap: 4px;
  padding: 4px 8px;
  flex-wrap: wrap;
}

.cp-divider {
  margin: 4px 0;
}
</style>