<template>
  <div class="trainer-step" data-testid="trainer-step-view">
    <!-- Text 步骤 -->
    <div v-if="step.type === 'Text'" class="trainer-step-text">
      <p>{{ step.text }}</p>
    </div>

    <!-- Highlight 步骤（W-02 修复：实际查询 DOM 并应用高亮覆盖层） -->
    <div v-else-if="step.type === 'Highlight'" class="trainer-step-highlight">
      <p>{{ step.text }}</p>
      <div class="trainer-highlight-hint">
        <span class="trainer-hint-icon">🎯</span>
        <span>请操作高亮区域完成此步骤</span>
      </div>
      <div class="trainer-highlight-target">
        目标: <code>{{ step.target }}</code>
        <span :class="['trainer-highlight-style', step.style]">{{ step.style }}</span>
        <span v-if="!highlightFound" class="trainer-highlight-not-found">
          （未找到目标元素，请先打开相关面板）
        </span>
      </div>
    </div>

    <!-- GotIt 气泡步骤（W-03 修复：位置 class 有对应 CSS 规则） -->
    <div v-else-if="step.type === 'GotIt'" class="trainer-step-gotit">
      <p>{{ step.text }}</p>
      <div class="trainer-gotit-bubble" :class="['pos-' + step.position]">
        <span class="trainer-gotit-icon">💡</span>
        <span class="trainer-gotit-text">提示</span>
      </div>
      <div class="trainer-gotit-target">
        目标: <code>{{ step.target }}</code>
        <span class="trainer-gotit-position-hint">{{ positionLabel }}</span>
      </div>
    </div>

    <!-- Action 步骤 -->
    <div v-else-if="step.type === 'Action'" class="trainer-step-action">
      <p>{{ step.text }}</p>
      <div class="trainer-action-hint">
        <span class="trainer-hint-icon">⚡</span>
        <span>请完成上方操作后点击「下一步」</span>
      </div>
      <div v-if="step.target" class="trainer-action-target">
        目标: <code>{{ step.target }}</code>
      </div>
    </div>

    <!-- Complete 步骤 -->
    <div v-else-if="step.type === 'Complete'" class="trainer-step-complete">
      <div class="trainer-complete-icon">🎉</div>
      <p class="trainer-complete-text">{{ step.text }}</p>
    </div>

    <!-- 未知步骤类型 -->
    <div v-else class="trainer-step-unknown">
      <p>{{ step.text || '未知步骤' }}</p>
    </div>
  </div>
</template>

<script setup>
/**
 * W-02 修复：Highlight 步骤实际查询 DOM 并应用高亮覆盖层。
 *
 * 对齐提案 §3.2 步骤 4 — `triggerAndBorderHighlight()` / `triggerAndFullHighlight()`。
 * 修复前：target 只显示为 <code> 文本，从不查询 DOM。
 * 修复后：Highlight 步骤挂载时，通过 document.querySelector(step.target) 查找目标元素，
 * 应用 `data-trainer-highlight` 属性 + border/full 样式类；卸载时移除。
 * 原则：高亮是运行时副作用，由 onMounted/onBeforeUnmount 管理生命周期。
 */
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'

const props = defineProps({
  step: {
    type: Object,
    required: true,
  },
  stepIndex: {
    type: Number,
    default: 0,
  },
})

const highlightFound = ref(false)
let highlightedElement = null

// W-03 修复：气球位置 label
const positionLabel = computed(() => {
  const map = { left: '左侧', right: '右侧', top: '上方', bottom: '下方' }
  return map[props.step?.position] || ''
})

function applyHighlight() {
  removeHighlight()
  if (props.step?.type !== 'Highlight') return
  const el = document.querySelector(props.step.target)
  if (!el) {
    highlightFound.value = false
    return
  }
  highlightFound.value = true
  el.setAttribute('data-trainer-highlight', props.step.style || 'border')
  // 确保 z-index 生效
  el.style.position = el.style.position || 'relative'
  highlightedElement = el
}

function removeHighlight() {
  if (highlightedElement) {
    highlightedElement.removeAttribute('data-trainer-highlight')
    highlightedElement = null
  }
  highlightFound.value = false
}

onMounted(() => {
  // 延迟一帧确保 DOM 已渲染（el-drawer 动画期间）
  requestAnimationFrame(applyHighlight)
})

onBeforeUnmount(() => {
  removeHighlight()
})

// 步骤变化时重新应用高亮
watch(
  () => props.step,
  () => {
    requestAnimationFrame(applyHighlight)
  },
  { deep: true },
)
</script>

<style scoped>
.trainer-step {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.trainer-step-text p {
  margin: 0;
  line-height: 1.6;
  font-size: 13px;
}

.trainer-step-highlight p,
.trainer-step-gotit p,
.trainer-step-action p {
  margin: 0 0 8px;
  line-height: 1.6;
  font-size: 13px;
}

.trainer-highlight-hint,
.trainer-action-hint {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px 12px;
  background: var(--el-fill-color-light);
  border-radius: 4px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}

.trainer-hint-icon {
  font-size: 14px;
}

.trainer-highlight-target,
.trainer-gotit-target,
.trainer-action-target {
  font-size: 11px;
  color: var(--el-text-color-placeholder);
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.trainer-highlight-target code,
.trainer-gotit-target code,
.trainer-action-target code {
  background: var(--el-fill-color);
  padding: 1px 4px;
  border-radius: 2px;
  font-size: 11px;
}

.trainer-highlight-style {
  padding: 1px 6px;
  border-radius: 3px;
  font-size: 10px;
  text-transform: uppercase;
}

.trainer-highlight-style.border {
  background: var(--el-color-warning-light-9);
  color: var(--el-color-warning);
}

.trainer-highlight-style.full {
  background: var(--el-color-info-light-9);
  color: var(--el-color-info);
}

.trainer-highlight-not-found {
  color: var(--el-color-danger);
  font-size: 11px;
}

.trainer-gotit-position-hint {
  color: var(--el-text-color-placeholder);
  font-size: 10px;
}

/* W-03 修复：气球位置 CSS 规则（修复前 .pos-* 是死 class） */
.trainer-gotit-bubble {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 6px 12px;
  background: var(--el-color-primary-light-9);
  border: 1px solid var(--el-color-primary-light-7);
  border-radius: 8px;
  font-size: 12px;
  position: relative;
  transition: margin 0.2s ease;
}

.trainer-gotit-bubble.pos-left {
  margin-left: 0;
  margin-right: auto;
  border-bottom-left-radius: 2px;
}

.trainer-gotit-bubble.pos-right {
  margin-left: auto;
  margin-right: 0;
  border-bottom-right-radius: 2px;
}

.trainer-gotit-bubble.pos-top {
  margin: 0 auto 8px;
  border-top-left-radius: 2px;
  border-top-right-radius: 2px;
}

.trainer-gotit-bubble.pos-bottom {
  margin: 8px auto 0;
  border-bottom-left-radius: 2px;
  border-bottom-right-radius: 2px;
}

.trainer-gotit-icon {
  font-size: 14px;
}

.trainer-gotit-text {
  color: var(--el-color-primary);
  font-weight: 500;
}

.trainer-step-complete {
  text-align: center;
  padding: 24px 0;
}

.trainer-complete-icon {
  font-size: 48px;
  margin-bottom: 12px;
}

.trainer-complete-text {
  font-size: 14px;
  font-weight: 500;
  line-height: 1.6;
  margin: 0;
}
</style>

<!-- W-02 修复：全局高亮样式（data-attribute 选择器，需要 :deep 或全局样式） -->
<style>
/* data-trainer-highlight 高亮覆盖层（全局样式，因为目标元素不在组件作用域内） */
[data-trainer-highlight='border'] {
  outline: 2px solid var(--el-color-primary) !important;
  outline-offset: 2px;
  box-shadow: 0 0 0 4px rgba(64, 158, 255, 0.15) !important;
  z-index: 9998;
}

[data-trainer-highlight='full'] {
  outline: 2px solid var(--el-color-primary) !important;
  outline-offset: -2px;
  box-shadow: 0 0 0 9999px rgba(0, 0, 0, 0.3) !important;
  z-index: 9999;
  position: relative !important;
}
</style>
