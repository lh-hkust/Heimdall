<template>
  <div class="commit-hooks-panel" data-testid="commit-hooks-panel">
    <div class="chp-head">
      <el-tag v-if="signed" size="small" type="success" data-testid="commit-signed">已签名</el-tag>
      <el-tag v-if="skipped" size="small" type="warning" data-testid="commit-hooks-skipped">已跳过 Git Hooks（no_verify）</el-tag>
      <span v-if="messageChanged" class="chp-note" data-testid="commit-message-changed">
        prepare-commit-msg/commit-msg 修改了提交消息
      </span>
    </div>
    <el-collapse v-if="hooks.length">
      <el-collapse-item
        v-for="(h, i) in hooks"
        :key="`${h.hook}-${i}`"
        :name="String(i)"
      >
        <template #title>
          <span class="chp-title">
            {{ h.hook }}
            <el-tag size="small" :type="h.exit_code === 0 ? 'success' : 'danger'">
              exit {{ h.exit_code ?? '—' }}
            </el-tag>
            <el-tag v-if="h.timed_out" size="small" type="danger">超时</el-tag>
            <el-tag v-if="h.stdout_truncated || h.stderr_truncated" size="small" type="info">输出已截断</el-tag>
          </span>
        </template>
        <pre v-if="h.stdout" class="chp-out" data-testid="commit-hook-stdout">{{ h.stdout }}</pre>
        <pre v-if="h.stderr" class="chp-err" data-testid="commit-hook-stderr">{{ h.stderr }}</pre>
        <div v-if="!h.stdout && !h.stderr" class="chp-empty">（无输出）</div>
      </el-collapse-item>
    </el-collapse>
  </div>
</template>

<script setup>
import { computed } from 'vue'

const props = defineProps({
  hooks: { type: Array, default: () => [] },
  skipped: { type: Boolean, default: false },
  signed: { type: Boolean, default: false },
  originalMessage: { type: String, default: '' },
  finalMessage: { type: String, default: '' },
})
const messageChanged = computed(
  () => !!props.finalMessage && !!props.originalMessage && props.finalMessage !== props.originalMessage,
)
</script>

<style scoped>
.commit-hooks-panel { margin-top: 8px; }
.chp-head { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; margin-bottom: 6px; }
.chp-note { font-size: 12px; color: var(--el-text-color-secondary); }
.chp-title { display: inline-flex; gap: 8px; align-items: center; font-family: monospace; }
.chp-out, .chp-err {
  margin: 4px 0;
  padding: 8px;
  max-height: 220px;
  overflow: auto;
  font-size: 12px;
  white-space: pre-wrap;
  word-break: break-all;
  background: var(--el-fill-color-lighter);
  border-radius: 4px;
}
.chp-err { color: var(--el-color-danger); }
.chp-empty { font-size: 12px; color: var(--el-text-color-secondary); }
</style>