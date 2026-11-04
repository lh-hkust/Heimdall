<template>
  <div class="ide-statusbar">
    <div class="ide-status-left">
      <span
        v-if="projectName"
        class="ide-status-item"
        role="button"
        tabindex="0"
        title="复制项目名"
        @click="$emit('project-click')"
        @keydown.enter.prevent="$emit('project-click')"
        @keydown.space.prevent="$emit('project-click')"
      >{{ projectName }}</span>

      <span
        v-if="branch"
        class="ide-status-item ide-status-branch"
        role="button"
        tabindex="0"
        title="复制当前分支名"
        @click="$emit('branch-click')"
        @keydown.enter.prevent="$emit('branch-click')"
        @keydown.space.prevent="$emit('branch-click')"
      >
        <GitBranchIcon :size="12" /> {{ branch }}
      </span>

      <span
        v-if="gitStatus"
        class="ide-status-item"
        :class="statusClass"
        role="button"
        tabindex="0"
        title="打开变更工具窗口"
        @click="$emit('status-click')"
        @keydown.enter.prevent="$emit('status-click')"
        @keydown.space.prevent="$emit('status-click')"
      >{{ gitStatus }}</span>

      <!-- 仓库状态机（F2-02）：MERGING/REBASING/CHERRY-PICKING/REVERTING/BISECTING/DETACHED -->
      <span
        v-if="opLabel"
        class="ide-status-item ide-status-op"
        role="button"
        tabindex="0"
        :title="`仓库处于 ${opLabel} 状态，点击查看冲突与继续/中止入口`"
        @click="$emit('op-click')"
        @keydown.enter.prevent="$emit('op-click')"
        @keydown.space.prevent="$emit('op-click')"
      >{{ opLabel }}</span>

      <!-- ahead/behind（R2-08）：后端已提供 upstream/ahead/behind；无 upstream 时明确提示 -->
      <span
        v-if="hasRepo"
        class="ide-status-item ide-status-sync"
        role="button"
        tabindex="0"
        :title="syncTitle"
        @click="$emit('sync-click')"
        @keydown.enter.prevent="$emit('sync-click')"
        @keydown.space.prevent="$emit('sync-click')"
      >{{ syncText }}</span>
    </div>

    <div class="ide-status-right">
      <span
        class="ide-status-item"
        role="button"
        tabindex="0"
        :title="cursorKnown ? `光标位置 行 ${cursor.line}，列 ${cursor.col}` : '光标位置（打开文件后显示）'"
        @click="$emit('cursor-click', cursor)"
        @keydown.enter.prevent="$emit('cursor-click', cursor)"
        @keydown.space.prevent="$emit('cursor-click', cursor)"
      >{{ cursorText }}</span>

      <span
        class="ide-status-item"
        role="button"
        tabindex="0"
        :title="`文件编码：${encoding}（点击复制/查看）`"
        @click="$emit('encoding-click')"
        @keydown.enter.prevent="$emit('encoding-click')"
        @keydown.space.prevent="$emit('encoding-click')"
      >{{ encoding }}</span>

      <span
        class="ide-status-item"
        role="button"
        tabindex="0"
        :title="`行尾：${eol}（点击切换）`"
        @click="$emit('eol-click')"
        @keydown.enter.prevent="$emit('eol-click')"
        @keydown.space.prevent="$emit('eol-click')"
      >{{ eol }}</span>
    </div>
  </div>
</template>

<script setup>
/**
 * IDE 状态栏。
 *
 * R2 审计 P2「状态栏 5 个静态 span」修复：全部改为可点击控件——
 * `role="button"` + `tabindex` + hover/cursor + 点击事件（由 App.vue 给出
 * 弹窗/复制等**可见反馈**）。纯文本项不再存在。
 *
 * F2-02：新增仓库状态机（MERGING/REBASING/…）与 ahead/behind 展示位。
 * 后端 `GET /repos/:id/status` 已返回 `op_in_progress`/`merge_in_progress`/
 * `rebase_in_progress`；ahead/behind 后端暂无字段 → 展示位保留并给出明确反馈
 * （`sync-known` 为 false 时点击提示"需要后端接口"），不伪造数据。
 */
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { GitBranchIcon } from '../icons'

const props = defineProps({
  projectName: { type: String, default: '' },
  branch: { type: String, default: '' },
  gitStatus: { type: String, default: '' },
  opState: { type: String, default: '' },
  detached: { type: Boolean, default: false },
  ahead: { type: Number, default: null },
  behind: { type: Number, default: null },
  upstream: { type: String, default: '' },
  eol: { type: String, default: 'LF' },
  encoding: { type: String, default: 'UTF-8' },
})
defineEmits([
  'project-click', 'branch-click', 'status-click', 'op-click',
  'sync-click', 'cursor-click', 'encoding-click', 'eol-click',
])

const statusClass = computed(() => {
  if (!props.gitStatus) return ''
  if (props.gitStatus.includes('冲突')) return 'ide-status-conflict'
  if (props.gitStatus.includes('变更')) return 'ide-status-modified'
  return 'ide-status-clean'
})

const OP_LABELS = {
  merge: 'MERGING',
  rebase: 'REBASING',
  'cherry-pick': 'CHERRY-PICKING',
  revert: 'REVERTING',
  'cherry_pick': 'CHERRY-PICKING',
}

const hasRepo = computed(() => !!props.branch || !!props.gitStatus)

/** ahead/behind 的悬浮说明（R2-08：无 upstream 时不再声称“后端未提供字段”）。 */
const syncTitle = computed(() => {
  if (props.upstream) {
    const a = props.ahead ?? 0
    const b = props.behind ?? 0
    return `上游 ${props.upstream} · 领先 ${a} / 落后 ${b} 提交`
  }
  if (props.ahead === null && props.behind === null) {
    return '当前分支未设置上游（git branch --set-upstream-to=origin/<branch>）'
  }
  return `领先 ${props.ahead ?? 0} 提交 / 落后 ${props.behind ?? 0} 提交`
})

const opLabel = computed(() => {
  if (props.opState) return OP_LABELS[props.opState] || String(props.opState).toUpperCase()
  if (props.detached) return 'DETACHED'
  return ''
})

const syncKnown = computed(() => typeof props.ahead === 'number' && typeof props.behind === 'number')
const syncText = computed(() => (syncKnown.value ? `↑${props.ahead} ↓${props.behind}` : '↑? ↓?'))

// ---- 光标位置（编辑器内实时更新；由 CodeMirror DOM 的当前选区推算） ----
const cursor = ref({ line: 0, col: 0 })
const cursorKnown = computed(() => cursor.value.line > 0)
const cursorText = computed(() =>
  cursorKnown.value ? `行 ${cursor.value.line}, 列 ${cursor.value.col}` : '光标 —'
)

function updateCursor() {
  const sel = window.getSelection()
  if (!sel || sel.rangeCount === 0) return
  const raw = sel.anchorNode
  const el = raw ? (raw.nodeType === 1 ? raw : raw.parentElement) : null
  const lineEl = el?.closest?.('.cm-line')
  if (!lineEl) return
  const content = lineEl.closest('.cm-content')
  if (!content) return
  const lines = [...content.querySelectorAll('.cm-line')]
  const line = lines.indexOf(lineEl) + 1
  let col = 1
  try {
    const range = sel.getRangeAt(0).cloneRange()
    const pre = document.createRange()
    pre.selectNodeContents(lineEl)
    pre.setEnd(range.startContainer, range.startOffset)
    col = pre.toString().length + 1
  } catch {
    col = 1
  }
  cursor.value = { line: line > 0 ? line : 1, col }
}

onMounted(() => document.addEventListener('selectionchange', updateCursor))
onUnmounted(() => document.removeEventListener('selectionchange', updateCursor))
</script>

<style scoped>
.ide-statusbar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  height: var(--ide-statusbar-height);
  background: var(--ide-bg-statusbar);
  border-top: 1px solid var(--ide-border);
  padding: 0 8px;
  font-size: var(--ide-font-size-statusbar);
  color: var(--ide-fg-statusbar);
  user-select: none;
}

.ide-status-left,
.ide-status-right {
  display: flex;
  align-items: center;
  gap: 12px;
}

.ide-status-item {
  display: flex;
  align-items: center;
  gap: 4px;
  white-space: nowrap;
  padding: 0 3px;
  border-radius: 2px;
  cursor: pointer;
}

.ide-status-item:hover,
.ide-status-item:focus-visible {
  background: var(--ide-bg-stripe-hover);
  color: var(--ide-fg);
  outline: none;
}

.ide-status-branch {
  color: var(--ide-fg-link);
}

.ide-status-clean {
  color: var(--ide-git-added);
}

.ide-status-modified {
  color: var(--ide-git-modified);
}

.ide-status-conflict {
  color: var(--ide-git-conflict);
}

.ide-status-op {
  color: var(--ide-git-conflict);
  font-weight: 600;
}

.ide-status-sync {
  color: var(--ide-fg-secondary);
}
</style>