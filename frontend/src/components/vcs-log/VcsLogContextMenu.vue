<!--
  Copyright (c) 2024 Heimdall Project
  All rights reserved.

  Licensed under the Apache License, Version 2.0 (the "License");
  you may not use this file except in compliance with the License.

  3.3.4-a VcsLog 框架——VcsLogContextMenu.vue 右键菜单

  自定义绝对定位 div（不用 el-dropdown），对齐 IntelliJ 经典 UI 风格（A17）。
  菜单项启用/禁用条件（对齐 D23 决策）：
  - Cherry-pick/Revert/Reset 在 op_in_progress !== null 时禁用
  - merge commit 禁用 Cherry-pick/Revert（git 会报错）
-->
<template>
  <div v-if="visible" class="vcslog-ctx-menu" data-testid="vcslog-ctx-menu" :style="{ left: x + 'px', top: y + 'px' }">
    <div class="vcslog-ctx-item" data-testid="vcslog-ctx-copy-sha" @click="onAction('copy-sha')">Copy SHA</div>
    <div class="vcslog-ctx-item" data-testid="vcslog-ctx-compare" @click="onAction('compare')">Compare</div>
    <div class="vcslog-ctx-item" data-testid="vcslog-ctx-show-diff" @click="onAction('show-diff')">Show Diff with Local</div>
    <div class="vcslog-ctx-item" data-testid="vcslog-ctx-goto-parent" @click="onAction('goto-parent')">GoTo Parent</div>
    <div class="vcslog-ctx-item" data-testid="vcslog-ctx-goto-child" @click="onAction('goto-child')">GoTo Child</div>
    <div class="vcslog-ctx-item" data-testid="vcslog-ctx-cherry-pick" :class="{ 'vcslog-ctx-disabled': isDisabled('cherry-pick') }" @click="onAction('cherry-pick')">{{ cherryLabel }}</div>
    <div class="vcslog-ctx-item" data-testid="vcslog-ctx-revert" :class="{ 'vcslog-ctx-disabled': isDisabled('revert') }" @click="onAction('revert')">{{ revertLabel }}</div>
    <div class="vcslog-ctx-item" data-testid="vcslog-ctx-reset" :class="{ 'vcslog-ctx-disabled': isDisabled('reset') }" @click="onAction('reset')">Reset</div>
    <div class="vcslog-ctx-item" data-testid="vcslog-ctx-create-branch" @click="onAction('create-branch')">Create Branch From Here</div>
  </div>
</template>

<script setup>
import { computed } from 'vue'
import { t } from '../../i18n/index.js'

const props = defineProps({
  visible: { type: Boolean, default: false },
  x: { type: Number, default: 0 },
  y: { type: Number, default: 0 },
  isMergeCommit: { type: Boolean, default: false },
  opInProgress: { type: Boolean, default: false },
  /** 3.4.14：当前多选数量（>1 时显示批量文案） */
  selectionCount: { type: Number, default: 0 },
})

const emit = defineEmits(['action', 'close'])

const cherryLabel = computed(() =>
  props.selectionCount > 1 ? t('vcsLog.ctx.cherryPickMany', { count: props.selectionCount }) : t('vcsLog.ctx.cherryPick'),
)
const revertLabel = computed(() =>
  props.selectionCount > 1 ? t('vcsLog.ctx.revertMany', { count: props.selectionCount }) : t('vcsLog.ctx.revert'),
)

// 菜单项启用/禁用条件（对齐 D23 决策）
function isDisabled(action) {
  if (action === 'cherry-pick' || action === 'revert') {
    return props.opInProgress || props.isMergeCommit
  }
  if (action === 'reset') {
    return props.opInProgress
  }
  return false
}

function onAction(action) {
  if (isDisabled(action)) return
  emit('action', action)
  emit('close')
}
</script>

<style scoped>
.vcslog-ctx-menu {
  position: fixed;
  z-index: 3000;
  background: var(--ide-bg, #fff);
  border: 1px solid var(--ide-border, #d1d5d9);
  border-radius: 3px;
  box-shadow: 0 2px 8px rgba(0, 0, 0, 0.15);
  padding: 4px 0;
  min-width: 180px;
}

.vcslog-ctx-item {
  padding: 4px 16px;
  font-size: 12px;
  color: var(--ide-text, #333);
  cursor: pointer;
}

.vcslog-ctx-item:hover {
  background: var(--ide-accent-bg, #e6f3ff);
}

.vcslog-ctx-disabled {
  color: var(--ide-text-disabled, #ccc);
  cursor: not-allowed;
}

.vcslog-ctx-disabled:hover {
  background: transparent;
}
</style>
