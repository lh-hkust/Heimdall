<template>
  <div class="conflict-viewer">
    <MainAreaHeader
      :path="conflict?.path"
      mode="conflict"
      :count="resolvedCountText"
      :closable="false"
    >
      <template #actions>
        <el-button size="small" @click="applyAll('ours')">全部保留 ours</el-button>
        <el-button size="small" @click="applyAll('theirs')">全部保留 theirs</el-button>
        <el-button size="small" type="primary" :disabled="!allResolved" @click="save">保存并标记解决</el-button>
        <el-button size="small" @click="discardLocal">放弃</el-button>
      </template>
    </MainAreaHeader>

    <div v-if="!conflict" class="empty">
      <el-empty description="无冲突文件，或冲突已解决" />
    </div>
    <div v-else-if="conflict.binary" class="empty">
      <el-empty description="二进制冲突文件，请手动选择接受一方" />
      <div class="binary-actions">
        <el-button type="primary" @click="resolveBinary('ours')">接受当前分支版本</el-button>
        <el-button @click="resolveBinary('theirs')">接受对方版本</el-button>
      </div>
    </div>
    <div v-else class="merge-body">
      <!-- Block-level aligned view: each block shows ours/base/theirs for the same line range -->
      <div v-if="blocks.length" class="block-list">
        <div
          v-for="(block, idx) in blocks"
          :key="idx"
          class="block-row"
          :class="{ conflict: block.type === 'conflict', resolved: isResolved(idx) }"
        >
          <div class="block-header">
            <span class="block-type" :class="block.type">
              {{ block.type === 'conflict' ? '冲突块' : '一致块' }}
            </span>
            <span class="block-range">
              ours {{ block.ours_start }}-{{ block.ours_end }} · theirs {{ block.theirs_start }}-{{ block.theirs_end }}
            </span>
            <span v-if="block.type === 'conflict'" class="block-actions">
              <el-button
                size="small"
                :class="{ active: choice[idx] === 'ours' }"
                @click="chooseBlock(idx, 'ours')"
              >采纳 ours</el-button>
              <el-button
                size="small"
                :class="{ active: choice[idx] === 'theirs' }"
                @click="chooseBlock(idx, 'theirs')"
              >采纳 theirs</el-button>
              <el-button
                size="small"
                :class="{ active: choice[idx] === 'manual' }"
                @click="toggleManual(idx)"
              >手动合并</el-button>
            </span>
            <span v-if="isResolved(idx)" class="resolved-mark">✓ 已解决</span>
          </div>
          <div v-if="block.type === 'conflict'" class="block-three-cols">
            <div class="col" :class="{ dim: block.ours.length === 0 }">
              <div class="col-title">ours{{ rebaseNote }}</div>
              <pre class="col-content">{{ block.ours.join('\n') || '（已删除）' }}</pre>
            </div>
            <div class="col base-col" v-show="baseVisible">
              <div class="col-title">base</div>
              <pre class="col-content">{{ block.base.join('\n') || '（不存在）' }}</pre>
            </div>
            <div class="col" :class="{ dim: block.theirs.length === 0 }">
              <div class="col-title">theirs</div>
              <pre class="col-content">{{ block.theirs.join('\n') || '（已删除）' }}</pre>
            </div>
          </div>
          <div v-else class="block-context-row">
            <span v-if="contextSideNote(block)" class="context-side-note">{{ contextSideNote(block) }}</span>
            <span class="line-content">{{ contextContent(block).join('\n') }}</span>
          </div>
          <div v-if="block.type === 'conflict' && choice[idx] === 'manual'" class="manual-edit-row">
            <el-input
              :model-value="manualEdits[idx] || ''"
              type="textarea"
              :rows="3"
              size="small"
              placeholder="输入手动合并内容"
              @input="(val) => onManualInput(idx, val)"
            />
          </div>
        </div>
        <div class="resolved-summary">
          已解决 {{ resolvedCount }} / {{ conflictCount }} 个冲突块
        </div>
      </div>
      <div v-if="blocks.length" class="result-area">
        <div class="result-title">合并结果预览</div>
        <pre class="result-content">{{ mergedPreview }}</pre>
      </div>
      <div v-else class="legacy-columns">
        <!-- Fallback: no blocks (binary or read failure) — show raw three columns -->
        <div class="columns">
          <div class="col" :class="{ dim: isDeleted('ours') }">
            <div class="col-title">ours{{ rebaseNote }}</div>
            <pre class="col-content">{{ conflict.ours ?? '（已删除）' }}</pre>
          </div>
          <div class="col base-col" v-show="baseVisible">
            <div class="col-title">base</div>
            <pre class="col-content">{{ conflict.base ?? '（不存在）' }}</pre>
          </div>
          <div class="col" :class="{ dim: isDeleted('theirs') }">
            <div class="col-title">theirs</div>
            <pre class="col-content">{{ conflict.theirs ?? '（已删除）' }}</pre>
          </div>
        </div>
        <div class="base-toggle">
          <el-button size="small" text @click="baseVisible = !baseVisible">
            {{ baseVisible ? '◀ 收起 base 栏' : '▶ 展开 base 栏' }}
          </el-button>
        </div>
        <div class="result-area">
          <div class="result-title">合并结果</div>
          <pre class="result-content">{{ legacyMergedContent }}</pre>
          <div v-if="conflict.kind.includes('rebase')" class="rebase-note">
            <el-alert type="info" :closable="false" title="当前处于 rebase 场景，ours = 被变基分支，theirs = 上游" />
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup>
import { computed, ref } from 'vue'
import { ElMessage } from 'element-plus'
import MainAreaHeader from './MainAreaHeader.vue'

const props = defineProps({
  conflict: Object,
})
const emit = defineEmits(['save', 'resolve-binary'])

const baseVisible = ref(true)
const legacyChoice = ref('ours') // whole-file choice for legacy fallback
const rebaseNote = computed(() => (props.conflict?.kind?.includes('rebase') ? '（被变基分支）' : '（当前分支）'))

// Per-block choice state: choice[idx] = 'ours' | 'theirs' | 'manual' | undefined.
const choice = ref({})
// Manual edit content per block (for manual choice).
const manualEdits = ref({})

const blocks = computed(() => props.conflict?.blocks || [])
const conflictCount = computed(() => blocks.value.filter(b => b.type === 'conflict').length)
const resolvedCount = computed(() => {
  let n = 0
  for (let i = 0; i < blocks.value.length; i++) {
    if (blocks.value[i].type === 'conflict' && choice.value[i] !== undefined) n++
  }
  return n
})
const resolvedCountText = computed(() => {
  if (!props.conflict) return ''
  if (conflictCount.value === 0) return '类型: ' + props.conflict.kind
  return `已解决 ${resolvedCount.value}/${conflictCount.value} 个冲突块`
})
const allResolved = computed(() => conflictCount.value > 0 && resolvedCount.value === conflictCount.value)

function isDeleted(side) {
  const v = side === 'ours' ? props.conflict?.ours : props.conflict?.theirs
  return v == null || v === ''
}
function isResolved(idx) {
  return choice.value[idx] !== undefined
}
function onManualInput(idx, val) {
  manualEdits.value[idx] = val
  choice.value[idx] = 'manual'
}
function toggleManual(idx) {
  if (choice.value[idx] === 'manual') {
    choice.value[idx] = undefined
    delete manualEdits.value[idx]
  } else {
    choice.value[idx] = 'manual'
  }
}
function chooseBlock(idx, side) {
  choice.value[idx] = side
  if (side !== 'manual') {
    delete manualEdits.value[idx]
  }
  ElMessage.success(`块 ${idx + 1} 采纳 ${side === 'ours' ? 'ours' : 'theirs'}`)
}
function applyAll(side) {
  for (let i = 0; i < blocks.value.length; i++) {
    if (blocks.value[i].type === 'conflict') {
      choice.value[i] = side
      delete manualEdits.value[i]
    }
  }
  ElMessage.info(`已对全部冲突块采纳 ${side === 'ours' ? 'ours' : 'theirs'}，点击"保存并标记解决"生效`)
}
const legacyMergedContent = computed(() => {
  if (!props.conflict) return ''
  return legacyChoice.value === 'ours'
    ? (props.conflict.ours ?? '')
    : (props.conflict.theirs ?? '')
})
// P0-A：context 块按 resolution_side 取实际生效侧（不能硬编码 ours，
// 否则「仅 theirs 修改」的内容在预览与实际落盘时都会丢失）。
function contextContent(block) {
  return block?.resolution_side === 'theirs' ? (block.theirs || []) : (block.ours || [])
}
// context 块的单侧修改提示（both / 缺省时不显示）。
function contextSideNote(block) {
  if (block?.type !== 'context') return ''
  if (block.resolution_side === 'theirs') return '仅 theirs 修改'
  if (block.resolution_side === 'ours') return '仅 ours 修改'
  return ''
}
// Blocks 模式下的合并结果预览：context 块按 resolution_side 取生效侧，conflict 块按 choice 取对应侧。
const mergedPreview = computed(() => {
  if (!blocks.value.length) return legacyMergedContent.value
  return blocks.value.map((b, i) => {
    if (b.type === 'context') return contextContent(b).join('\n')
    const c = choice.value[i]
    if (c === 'ours') return b.ours.join('\n')
    if (c === 'theirs') return b.theirs.join('\n')
    if (c === 'manual' && manualEdits.value[i] != null) return manualEdits.value[i]
    return `<<<<<<< ours\n${b.ours.join('\n')}\n=======\n${b.theirs.join('\n')}\n>>>>>>> theirs`
  }).join('\n')
})
function save() {
  const choices = blocks.value
    .map((b, i) => {
      if (b.type !== 'conflict') return null
      const c = choice.value[i]
      if (!c) return null
      return {
        block: i,
        choice: c,
        manual: c === 'manual' ? (manualEdits.value[i] || '') : undefined,
      }
    })
    .filter(Boolean)
  emit('save', { choices, dirty: true })
}
function discardLocal() {
  ElMessage.info('已放弃修改，工作区未变动')
}
function resolveBinary(side) {
  emit('resolve-binary', side)
}
</script>

<style scoped>
.conflict-viewer { height: 100%; display: flex; flex-direction: column; }
.empty { height: 100%; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 12px; color: var(--ide-diff-text-secondary); }
.binary-actions { display: flex; gap: 8px; }
.merge-body { flex: 1; overflow: auto; display: flex; flex-direction: column; padding: 12px; gap: 8px; }
.block-list { display: flex; flex-direction: column; gap: 4px; }
.block-row { border: 1px solid var(--ide-diff-border); border-radius: 4px; padding: 8px; background: var(--ide-diff-context-bg); }
.block-row.conflict { border-color: var(--ide-diff-selected-border); background: var(--ide-diff-selected-bg); }
.block-row.resolved { border-color: var(--ide-git-added); background: var(--ide-diff-add-bg); }
.block-header { display: flex; justify-content: space-between; align-items: center; gap: 8px; font-size: 12px; margin-bottom: 4px; flex-wrap: wrap; }
.block-type { font-weight: 600; color: var(--ide-diff-text-secondary); }
.block-range { color: var(--ide-diff-text-secondary); font-family: monospace; flex: 1; }
.block-actions { display: inline-flex; gap: 4px; }
.block-actions .el-button.active { background: var(--ide-diff-selected-bg); }
.resolved-mark { color: var(--ide-git-added); font-weight: 600; }
.block-three-cols { display: flex; gap: 8px; }
.block-context-row { padding: 4px 8px; font-family: 'Cascadia Mono', Consolas, monospace; font-size: 12px; white-space: pre; color: var(--ide-diff-text); }
.context-side-note { display: inline-block; margin-right: 8px; padding: 0 4px; border-radius: 2px; font-size: 11px; font-family: inherit; color: var(--ide-diff-selected-border); background: var(--ide-diff-selected-bg); white-space: nowrap; }
.col { flex: 1; border: 1px solid var(--ide-diff-border); border-radius: 4px; display: flex; flex-direction: column; min-width: 0; }
.col.dim { opacity: 0.5; }
.col-title { padding: 6px 10px; font-weight: 600; background: var(--ide-diff-collapsed-bg); border-bottom: 1px solid var(--ide-diff-border); font-size: 12px; }
.col-content { flex: 1; overflow: auto; margin: 0; padding: 8px; font-family: 'Cascadia Mono', Consolas, monospace; font-size: 12px; white-space: pre; }
.base-toggle { text-align: center; }
.result-area { border: 1px solid var(--ide-accent); border-radius: 4px; }
.result-title { padding: 6px 10px; font-weight: 600; background: var(--ide-diff-collapsed-bg); font-size: 12px; }
.result-content { margin: 0; padding: 8px; font-family: 'Cascadia Mono', Consolas, monospace; font-size: 12px; white-space: pre; max-height: 200px; overflow: auto; }
.rebase-note { padding: 8px; }
.manual-edit-row { padding: 4px 8px; }
.resolved-summary { padding: 4px 8px; font-size: 12px; color: var(--ide-diff-text-secondary); text-align: right; }
.legacy-columns { display: flex; flex-direction: column; gap: 8px; flex: 1; min-height: 0; }
.legacy-columns .columns { display: flex; gap: 8px; flex: 1; min-height: 0; }
</style>
