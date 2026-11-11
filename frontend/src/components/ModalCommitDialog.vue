<template>
  <el-dialog
    :model-value="modelValue"
    width="860px"
    top="6vh"
    :close-on-click-modal="false"
    :show-close="true"
    class="modal-commit-dialog"
    data-testid="modal-commit-dialog"
    @update:model-value="onVisibleChange"
    @open="onOpen"
  >
    <template #header>
      <div class="mc-header">
        <span class="mc-title">{{ t('modalCommit.title') }}</span>
        <el-tag v-if="repo.current" size="small" type="info" data-testid="modal-commit-branch">
          {{ repo.current }}
        </el-tag>
        <span class="mc-subtitle">{{ t('modalCommit.subtitle', { count: stagedPaths.length }) }}</span>
      </div>
    </template>

    <div class="mc-body" data-testid="modal-commit-body">
      <!-- 左：变更列表（勾选 = 本次提交包含该文件） -->
      <div class="mc-files" data-testid="modal-commit-files">
        <div class="mc-files-head">
          <span>{{ t('modalCommit.files') }}</span>
          <span class="mc-files-actions">
            <el-button size="small" text @click="selectAll(true)">{{ t('modalCommit.selectAll') }}</el-button>
            <el-button size="small" text @click="selectAll(false)">{{ t('modalCommit.selectNone') }}</el-button>
          </span>
        </div>

        <el-alert
          v-if="conflicted.length"
          type="error"
          :closable="false"
          show-icon
          data-testid="modal-commit-conflict"
          :title="t('modalCommit.conflictBlocked')"
        />

        <div v-for="group in groups" :key="group.key" class="mc-group">
          <div class="mc-group-title">
            <span>{{ group.label }} ({{ group.files.length }})</span>
            <el-button
              v-if="group.key === 'staged'"
              size="small"
              text
              :disabled="!group.files.length"
              data-testid="modal-commit-unstage-all"
              @click="setGroup(group.files, false)"
            >
              {{ t('modalCommit.unstageAll') }}
            </el-button>
            <el-button
              v-else-if="group.key !== 'conflicted'"
              size="small"
              text
              :disabled="!group.files.length"
              data-testid="modal-commit-stage-all"
              @click="setGroup(group.files, true)"
            >
              {{ t('modalCommit.stageAll') }}
            </el-button>
          </div>
          <div
            v-for="f in group.files"
            :key="`${group.key}:${f.path}`"
            class="mc-file-row"
            :class="{ selected: isSelected(f.path) }"
            :data-path="f.path"
            @click="toggle(f.path)"
          >
            <el-checkbox
              :model-value="isSelected(f.path)"
              :disabled="group.key === 'conflicted'"
              @click.stop
              @change="(val) => setSelected(f.path, val)"
            />
            <span class="mc-file-path" :title="f.path">{{ f.path }}</span>
            <span v-if="statFor(f)" class="mc-file-stat">+{{ statFor(f).additions }} -{{ statFor(f).deletions }}</span>
          </div>
          <div v-if="!group.files.length" class="mc-empty">{{ t('modalCommit.empty') }}</div>
        </div>
      </div>

      <!-- 右：提交消息 + Commit Options -->
      <div class="mc-form">
        <div class="mc-field">
          <label class="mc-label">
            {{ t('modalCommit.messageLabel') }}
            <el-popover placement="bottom-end" width="340" trigger="click">
              <template #reference>
                <el-button size="small" text data-testid="modal-commit-history-btn">
                  {{ t('modalCommit.history') }}
                </el-button>
              </template>
              <div class="mc-history" data-testid="modal-commit-history">
                <div v-if="!historyItems.length" class="mc-empty">{{ t('modalCommit.historyEmpty') }}</div>
                <div
                  v-for="(item, i) in historyItems"
                  :key="`${item.source}:${i}`"
                  class="mc-history-item"
                  :data-source="item.source"
                  @click="applyHistory(item)"
                >
                  {{ item.message }}
                </div>
              </div>
            </el-popover>
          </label>
          <el-input
            ref="messageRef"
            v-model="message"
            type="textarea"
            :rows="3"
            data-testid="modal-commit-message"
            :placeholder="t('modalCommit.messagePlaceholder')"
            @keydown.ctrl.enter.prevent="submit"
            @keydown.meta.enter.prevent="submit"
          />
        </div>

        <div class="mc-field">
          <label class="mc-label">{{ t('modalCommit.descriptionLabel') }}</label>
          <el-input
            v-model="description"
            type="textarea"
            :rows="2"
            data-testid="modal-commit-description"
            :placeholder="t('modalCommit.descriptionPlaceholder')"
          />
        </div>

        <div class="mc-options" data-testid="modal-commit-options">
          <div class="mc-options-title">{{ t('modalCommit.options') }}</div>
          <el-checkbox v-model="amend" data-testid="modal-commit-amend">
            {{ t('modalCommit.optionAmend') }}
          </el-checkbox>
          <el-checkbox v-model="sign" data-testid="modal-commit-sign">
            {{ t('modalCommit.optionSign') }}
          </el-checkbox>
          <el-checkbox v-model="signoff">{{ t('modalCommit.optionSignoff') }}</el-checkbox>
          <el-checkbox v-model="noVerify">{{ t('modalCommit.optionNoVerify') }}</el-checkbox>
          <el-checkbox v-model="fixup" data-testid="modal-commit-fixup">
            {{ t('modalCommit.optionFixup') }}
          </el-checkbox>
          <el-select v-if="fixup" v-model="fixupTarget" size="small" class="mc-fixup-target" data-testid="modal-commit-fixup-target">
            <el-option :label="t('modalCommit.fixupHead')" value="HEAD" />
            <el-option
              v-for="c in (repo.log || []).slice(0, 30)"
              :key="c.hash"
              :label="`${c.short_hash || c.hash?.slice(0, 7)} ${c.subject || c.message || ''}`"
              :value="c.hash"
            />
          </el-select>
        </div>

        <div class="mc-field">
          <label class="mc-label">{{ t('modalCommit.authorLabel') }}</label>
          <el-input
            v-model="author"
            size="small"
            data-testid="modal-commit-author"
            :placeholder="t('modalCommit.authorPlaceholder')"
            @keydown.ctrl.enter.prevent="submit"
          />
        </div>

        <div class="mc-notes">
          <el-tag v-if="conflicted.length" size="small" type="danger">{{ t('modalCommit.conflictBlocked') }}</el-tag>
          <el-tag v-else-if="repo.head?.detached" size="small" type="warning">{{ t('modalCommit.detachedBlocked') }}</el-tag>
          <el-tag v-else-if="!canSubmit" size="small" type="info">{{ t('modalCommit.noStagedBlocked') }}</el-tag>
          <span class="mc-options-note">{{ t('modalCommit.optionsNote') }}</span>
        </div>
      </div>
    </div>

    <template #footer>
      <div class="mc-footer">
        <el-button data-testid="modal-commit-cancel" @click="close">{{ t('modalCommit.cancel') }}</el-button>
        <el-button
          type="primary"
          :loading="committing"
          :disabled="!canSubmit"
          data-testid="modal-commit-submit"
          @click="submit"
        >
          {{ submitLabel }}
        </el-button>
      </div>
    </template>
  </el-dialog>
</template>

<script setup>
/**
 * 3.5.3 Modal Commit —— 模态提交对话框（对齐 Rebased 默认提交流）。
 *
 * 设计要点（决策记录见 docs/comet/changes/2026-11-12-s4-modal-commit/design.md）：
 * - 与 Changes 工具窗口共用同一份数据源（repo store）与同一套提交 API，
 *   UI 独立（上游同样是「共享 checkin handler 链、UI 完全独立」）。
 * - 文件勾选语义 = 本次提交包含哪些文件：提交前对增量做 stage/unstage，
 *   复用既有 `repo.stage` / `repo.unstage`，不新增后端 pathspec 提交路径。
 * - 提交完成 → 关闭对话框 + 显示通知（含 Ctrl+Shift+K 推送提示）。
 */
import { computed, nextTick, ref } from 'vue'
import { ElMessage, ElNotification } from 'element-plus'
import { useRepoStore } from '../stores/repo'
import { useSettingsStore } from '../stores/settings'
import { reportError } from '../api'
import { t } from '../i18n/index.js'
import {
  MAX_HISTORY,
  mergeCommitHistory,
  readCommitHistory,
  recordCommitMessage,
} from '../composables/useCommitMessageHistory'

const props = defineProps({
  modelValue: { type: Boolean, default: false },
  projectId: { type: String, default: '' },
})
const emit = defineEmits(['update:modelValue', 'committed'])

const repo = useRepoStore()
const settings = useSettingsStore()

const message = ref('')
const description = ref('')
const amend = ref(false)
const sign = ref(false)
const signoff = ref(false)
const noVerify = ref(false)
const fixup = ref(false)
const fixupTarget = ref('HEAD')
const author = ref('')
const committing = ref(false)
const selected = ref({})
const localHistory = ref(readCommitHistory())
const messageRef = ref(null)

const staged = computed(() => repo.status?.staged || [])
const unstaged = computed(() => repo.status?.unstaged || [])
const untracked = computed(() => repo.status?.untracked || [])
const conflicted = computed(() => repo.status?.conflicted || [])
const stagedPaths = computed(() => staged.value.map((f) => f.path))

const groups = computed(() => [
  { key: 'staged', label: t('modalCommit.staged'), files: staged.value },
  { key: 'unstaged', label: t('modalCommit.unstaged'), files: unstaged.value },
  { key: 'untracked', label: t('modalCommit.untracked'), files: untracked.value },
  { key: 'conflicted', label: t('modalCommit.conflicted'), files: conflicted.value },
])

const selectedCount = computed(() => {
  const all = [...staged.value, ...unstaged.value, ...untracked.value]
  return all.filter((f) => selected.value[f.path]).length
})

const canSubmit = computed(
  () => selectedCount.value > 0 && !conflicted.value.length && !committing.value,
)

const submitLabel = computed(() => {
  if (fixup.value) return t('modalCommit.commitFixup')
  if (amend.value) return t('modalCommit.commitAmend')
  return selectedCount.value
    ? t('modalCommit.commit', { count: selectedCount.value })
    : t('modalCommit.commitNoStaged')
})

const historyItems = computed(() =>
  mergeCommitHistory(localHistory.value, repo.log || [], MAX_HISTORY),
)

function isSelected(path) {
  return !!selected.value[path]
}

function setSelected(path, value) {
  selected.value = { ...selected.value, [path]: !!value }
}

function toggle(path) {
  if (conflicted.value.some((f) => f.path === path)) return
  setSelected(path, !isSelected(path))
}

function setGroup(files, value) {
  if (conflicted.value.some((f) => files.includes(f))) return
  const next = { ...selected.value }
  for (const f of files) next[f.path] = !!value
  selected.value = next
}

function selectAll(value) {
  const next = {}
  for (const f of [...staged.value, ...unstaged.value, ...untracked.value]) next[f.path] = !!value
  selected.value = next
}

function statFor(file) {
  return repo.fileStats?.[file.path] || null
}

function applyHistory(item) {
  message.value = item.message
}

function onVisibleChange(visible) {
  emit('update:modelValue', visible)
  if (!visible) resetForm()
}

function close() {
  emit('update:modelValue', false)
  resetForm()
}

function resetForm() {
  message.value = ''
  description.value = ''
  amend.value = false
  sign.value = false
  signoff.value = false
  noVerify.value = false
  fixup.value = false
  fixupTarget.value = 'HEAD'
  author.value = ''
  selected.value = {}
}

/** 打开时刷新变更并重置勾选（已暂存文件默认勾选）。 */
async function onOpen() {
  try {
    const id = props.projectId || repo.id
    if (id && repo.id !== id) await repo.loadAll(id)
    else await repo.refreshStatus(true)
  } catch (e) {
    // 请求层已 toast 一次（reportError 去重）；这里不再二次弹窗
    reportError(e, t('repo.commitAction.failed'))
  }
  const next = {}
  for (const f of staged.value) next[f.path] = true
  selected.value = next
  localHistory.value = readCommitHistory()
  await nextTick()
  // 焦点进入提交消息输入框：打开即可直接输入（对齐模态对话框的键盘流）
  const el = messageRef.value?.$el?.querySelector?.('textarea')
  el?.focus?.()
}

/** 客户端作者格式校验（与后端 git::validate_commit_author 同规则，先给可读提示）。 */
function authorValid(value) {
  const v = String(value || '').trim()
  if (!v) return true
  if (v.startsWith('-') || v.length > 256) return false
  // 控制字符（换行/制表等）一律拒绝：它们会破坏 `git commit --author` 的单行语义
  if ([...v].some((c) => c.charCodeAt(0) < 32 || c.charCodeAt(0) === 127)) return false
  const m = v.match(/^(.+?)\s*<([^<>]+)>$/)
  if (!m) return false
  const name = m[1].trim()
  const email = m[2].trim()
  return !!name && email.includes('@') && !email.startsWith('@') && !email.endsWith('@')
}

async function submit() {
  if (!canSubmit.value || committing.value) return
  if (!amend.value && !fixup.value && !message.value.trim()) {
    ElMessage.warning(t('modalCommit.messageRequired'))
    return
  }
  const limit = Number(settings.maxCommitLength) || 72
  const firstLine = String(message.value || '').split('\n')[0]
  if (!amend.value && !fixup.value && firstLine.length > limit) {
    ElMessage.warning(t('modalCommit.messageTooLong', { limit }))
    return
  }
  if (!authorValid(author.value)) {
    ElMessage.warning(t('modalCommit.authorInvalid'))
    return
  }

  committing.value = true
  try {
    // 1) 按勾选调整暂存区（增量 stage/unstage，复用既有命令路径）
    const toStage = [...staged.value, ...unstaged.value, ...untracked.value]
      .filter((f) => selected.value[f.path] && !stagedPaths.value.includes(f.path))
      .map((f) => f.path)
    const toUnstage = stagedPaths.value.filter((p) => !selected.value[p])
    if (toStage.length) await repo.stage(toStage)
    if (toUnstage.length) await repo.unstage(toUnstage)

    // 2) 执行提交（与工具窗/编辑器区共用同一 API 与选项语义）
    const result = await repo.commitChanges(message.value.trim(), description.value, {
      amend: amend.value,
      sign: sign.value,
      signoff: signoff.value,
      no_verify: noVerify.value,
      fixup: fixup.value ? (fixupTarget.value || 'HEAD') : undefined,
      author: author.value.trim() || undefined,
    })

    localHistory.value = recordCommitMessage(message.value)
    const subject = String(message.value || '').split('\n')[0].trim()
    const hookCount = Array.isArray(result?.hooks) ? result.hooks.length : 0
    ElNotification({
      type: 'success',
      title: t('modalCommit.commitSuccessNoSubject'),
      message: hookCount
        ? `${subject || t('modalCommit.commitSuccessNoSubject')} · Git Hooks: ${hookCount} · Ctrl+Shift+K`
        : `${subject || t('modalCommit.commitSuccessNoSubject')} · Ctrl+Shift+K`,
      duration: 6000,
    })
    emit('committed', { result, subject })
    close()
  } catch (e) {
    // 统一走错误契约：提交失败/HOOK 拒绝/签名失败都由 reportError 归一化并单次提示
    reportError(e, t('repo.commitAction.failed'))
  } finally {
    committing.value = false
  }
}

defineExpose({ submit, onOpen })
</script>

<style scoped>
.mc-header {
  display: flex;
  align-items: center;
  gap: 10px;
}
.mc-title {
  font-size: 15px;
  font-weight: 600;
}
.mc-subtitle {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.mc-body {
  display: grid;
  grid-template-columns: minmax(280px, 1fr) minmax(360px, 1.2fr);
  gap: 16px;
  min-height: 420px;
}
.mc-files {
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 4px;
  padding: 8px;
  overflow: auto;
  max-height: 60vh;
}
.mc-files-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  font-weight: 600;
  font-size: 13px;
  margin-bottom: 6px;
}
.mc-group {
  margin-bottom: 10px;
}
.mc-group-title {
  display: flex;
  justify-content: space-between;
  align-items: center;
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin: 6px 0 2px;
}
.mc-file-row {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 2px 4px;
  border-radius: 3px;
  cursor: pointer;
  font-size: 12px;
}
.mc-file-row:hover {
  background: var(--el-fill-color-light);
}
.mc-file-row.selected {
  background: var(--el-color-primary-light-9);
}
.mc-file-path {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.mc-file-stat {
  color: var(--el-text-color-secondary);
  font-family: monospace;
}
.mc-empty {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  padding: 4px;
}
.mc-form {
  display: flex;
  flex-direction: column;
  gap: 10px;
  overflow: auto;
  max-height: 60vh;
}
.mc-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.mc-label {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 12px;
  font-weight: 600;
  color: var(--el-text-color-regular);
}
.mc-options {
  display: flex;
  flex-wrap: wrap;
  gap: 2px 12px;
  align-items: center;
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 4px;
  padding: 6px 8px;
}
.mc-options-title {
  width: 100%;
  font-size: 12px;
  font-weight: 600;
  color: var(--el-text-color-regular);
  margin-bottom: 2px;
}
.mc-fixup-target {
  width: 240px;
}
.mc-notes {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  margin-top: auto;
}
.mc-options-note {
  font-size: 11px;
  color: var(--el-text-color-secondary);
}
.mc-footer {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}
.mc-history {
  max-height: 240px;
  overflow: auto;
}
.mc-history-item {
  padding: 4px 6px;
  border-radius: 3px;
  font-size: 12px;
  cursor: pointer;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.mc-history-item:hover {
  background: var(--el-fill-color-light);
}
</style>