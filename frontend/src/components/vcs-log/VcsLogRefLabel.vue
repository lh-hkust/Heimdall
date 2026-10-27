<!--
  Copyright (c) 2024 Heimdall Project
  All rights reserved.

  Licensed under the Apache License, Version 2.0 (the "License");
  you may not use this file except in compliance with the License.

  3.3.4-a VcsLog 框架——VcsLogRefLabel.vue Ref 标签

  自定义圆角矩形 + 背景色 + 边框（不用 el-tag），对齐 IntelliJ 经典 UI 风格（A17）。
  Branch/Tag/RemoteBranch 不同颜色。
-->
<template>
  <span class="vcslog-ref-label" :class="refTypeClass">{{ displayName }}</span>
</template>

<script setup>
import { computed } from 'vue'

const props = defineProps({
  name: { type: String, required: true },
  refType: { type: String, default: 'Branch' }, // Branch/Tag/RemoteBranch
})

const refTypeClass = computed(() => `vcslog-ref-${props.refType.toLowerCase()}`)

const displayName = computed(() => {
  // RemoteBranch 显示 origin/ 前缀
  if (props.refType === 'RemoteBranch' && !props.name.startsWith('origin/')) {
    return `origin/${props.name}`
  }
  return props.name
})
</script>

<style scoped>
.vcslog-ref-label {
  display: inline-block;
  padding: 1px 6px;
  border-radius: 3px;
  font-size: 11px;
  border: 1px solid;
  margin-right: 4px;
}

.vcslog-ref-branch {
  background: var(--ide-vcs-branch-bg, #e6f3ff);
  color: var(--ide-vcs-branch-text, #4a87d6);
  border-color: var(--ide-vcs-branch-border, #4a87d6);
}

.vcslog-ref-tag {
  background: var(--ide-vcs-tag-bg, #fff3e0);
  color: var(--ide-vcs-tag-text, #d6a04a);
  border-color: var(--ide-vcs-tag-border, #d6a04a);
}

.vcslog-ref-remotebranch {
  background: var(--ide-vcs-remote-bg, #f3e5f5);
  color: var(--ide-vcs-remote-text, #8e24aa);
  border-color: var(--ide-vcs-remote-border, #8e24aa);
}
</style>
