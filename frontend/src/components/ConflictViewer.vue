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
        <el-button size="small" type="primary" :disabled="!dirty" @click="save">保存并标记解决</el-button>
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
        <pre class="result-content">{{ mergedContent }}</pre>
        <div v-if="conflict.kind.includes('rebase')" class="rebase-note">
          <el-alert type="info" :closable="false" title="当前处于 rebase 场景，ours = 被变基分支，theirs = 上游" />
        </div>
      </div>
    </div>
  </div>
</template>

<script setup>
import { computed, ref } from 'vue'
import { ElMessage } from 'element-plus'
import MainAreaHeader from './MainAreaHeader.vue'
import { handleError } from '../api'

const props = defineProps({
  conflict: Object,
})
const emit = defineEmits(['save', 'resolve-binary'])

const baseVisible = ref(true)
const choice = ref('ours') // whole-file choice for simplified resolution

const rebaseNote = computed(() => (props.conflict?.kind?.includes('rebase') ? '（被变基分支）' : '（当前分支）'))
const dirty = ref(false)
const resolvedCountText = computed(() => (props.conflict ? `类型: ${props.conflict.kind}` : ''))

function isDeleted(side) {
  const v = side === 'ours' ? props.conflict?.ours : props.conflict?.theirs
  return v == null || v === ''
}

const mergedContent = computed(() => {
  // Simplified: whole-file ours/theirs choice (full three-way merge is complex;
  // automated block-level merge is handled via choices in save()).
  if (!props.conflict) return ''
  return choice.value === 'ours'
    ? (props.conflict.ours ?? '')
    : (props.conflict.theirs ?? '')
})

function applyAll(side) {
  choice.value = side
  dirty.value = true
  ElMessage.info(`已选择全部保留 ${side === 'ours' ? 'ours' : 'theirs'}，点击"保存并标记解决"生效`)
}

function save() {
  emit('save', { choice: choice.value, dirty: dirty.value })
  dirty.value = false
}

function discardLocal() {
  dirty.value = false
  ElMessage.info('已放弃修改，工作区未变动')
}

function resolveBinary(side) {
  emit('resolve-binary', side)
}
</script>

<style scoped>
.conflict-viewer { height: 100%; display: flex; flex-direction: column; }
.empty { height: 100%; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 12px; color: var(--el-text-color-secondary); }
.binary-actions { display: flex; gap: 8px; }
.merge-body { flex: 1; overflow: auto; display: flex; flex-direction: column; padding: 12px; gap: 8px; }
.columns { display: flex; gap: 8px; flex: 1; min-height: 0; }
.col { flex: 1; border: 1px solid var(--el-border-color-lighter); border-radius: 4px; display: flex; flex-direction: column; min-width: 0; }
.col.dim { opacity: 0.5; }
.col-title { padding: 6px 10px; font-weight: 600; background: var(--el-fill-color-light); border-bottom: 1px solid var(--el-border-color-lighter); font-size: 12px; }
.col-content { flex: 1; overflow: auto; margin: 0; padding: 8px; font-family: 'Cascadia Mono', Consolas, monospace; font-size: 12px; white-space: pre; }
.base-toggle { text-align: center; }
.result-area { border: 1px solid var(--el-color-primary); border-radius: 4px; }
.result-title { padding: 6px 10px; font-weight: 600; background: var(--el-color-primary-light-9); font-size: 12px; }
.result-content { margin: 0; padding: 8px; font-family: 'Cascadia Mono', Consolas, monospace; font-size: 12px; white-space: pre; max-height: 200px; overflow: auto; }
.rebase-note { padding: 8px; }
</style>
