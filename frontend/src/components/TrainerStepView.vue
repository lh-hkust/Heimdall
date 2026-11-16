<template>
  <div class="trainer-step" data-testid="trainer-step-view">
    <!-- Text 步骤 -->
    <div v-if="step.type === 'Text'" class="trainer-step-text">
      <p>{{ step.text }}</p>
    </div>

    <!-- Highlight 步骤 -->
    <div v-else-if="step.type === 'Highlight'" class="trainer-step-highlight">
      <p>{{ step.text }}</p>
      <div class="trainer-highlight-hint">
        <span class="trainer-hint-icon">🎯</span>
        <span>请操作高亮区域完成此步骤</span>
      </div>
      <div class="trainer-highlight-target">
        目标: <code>{{ step.target }}</code>
        <span :class="['trainer-highlight-style', step.style]">{{ step.style }}</span>
      </div>
    </div>

    <!-- GotIt 气泡步骤 -->
    <div v-else-if="step.type === 'GotIt'" class="trainer-step-gotit">
      <p>{{ step.text }}</p>
      <div class="trainer-gotit-bubble" :class="['pos-' + step.position]">
        <span class="trainer-gotit-icon">💡</span>
        <span class="trainer-gotit-text">提示</span>
      </div>
      <div class="trainer-gotit-target">
        目标: <code>{{ step.target }}</code>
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
defineProps({
  step: {
    type: Object,
    required: true,
  },
  stepIndex: {
    type: Number,
    default: 0,
  },
})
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

.trainer-gotit-bubble {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 6px 12px;
  background: var(--el-color-primary-light-9);
  border: 1px solid var(--el-color-primary-light-7);
  border-radius: 8px;
  font-size: 12px;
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
