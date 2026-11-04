<!--
  Copyright (c) 2024 Heimdall Project
  All rights reserved.

  Licensed under the Apache License, Version 2.0 (the "License");
  you may not use this file except in compliance with the License.

  3.3.4-a VcsLog 框架——VcsLogFilterBar.vue 过滤栏

  8 类过滤（Branch/Author/Date/Text/Structure/Parent/Range/Hash）+ AND/OR 组合语义。
  自定义组件（不用 el-*），对齐 IntelliJ 经典 UI 风格（A17）。
-->
<template>
  <div class="vcslog-filter-bar" data-testid="vcslog-filter-bar">
    <!-- 文本搜索 -->
    <input
      v-model="localFilter.text"
      type="text"
      class="vcslog-filter-input"
      data-testid="vcslog-filter-text"
      :placeholder="t('vcsLog.filter.textPlaceholder')"
      @input="onFilterChange"
    />

    <!-- 正则切换 -->
    <label class="vcslog-filter-checkbox">
      <input v-model="localFilter.regex" type="checkbox" data-testid="vcslog-filter-regex" @change="onFilterChange" />
      {{ t('vcsLog.filter.regex') }}
    </label>

    <!-- 大小写切换 -->
    <label class="vcslog-filter-checkbox">
      <input v-model="localFilter.caseSensitive" type="checkbox" data-testid="vcslog-filter-case" @change="onFilterChange" />
      {{ t('vcsLog.filter.caseSensitive') }}
    </label>

    <!-- Hash 过滤 -->
    <input
      v-model="localFilter.hash"
      type="text"
      class="vcslog-filter-input vcslog-filter-hash"
      data-testid="vcslog-filter-hash"
      :placeholder="t('vcsLog.filter.hashPlaceholder')"
      @input="onFilterChange"
    />
  </div>
</template>

<script setup>
import { reactive, watch } from 'vue'
import { t } from '../../i18n/index.js'

const props = defineProps({
  filter: {
    type: Object,
    required: true,
  },
})

const emit = defineEmits(['filter-change'])

// 本地过滤状态（简化版：仅 text + hash + regex + caseSensitive）
const localFilter = reactive({
  text: '',
  hash: '',
  regex: false,
  caseSensitive: false,
})

// 监听 props.filter 变化，同步本地状态
watch(
  () => props.filter,
  function (newFilter) {
    if (newFilter) {
      localFilter.text = newFilter.text?.pattern || ''
      localFilter.regex = newFilter.text?.regex || false
      // 后端字段名为 snake_case（case_sensitive），兼容历史 camelCase 写法
      localFilter.caseSensitive =
        newFilter.text?.case_sensitive ?? newFilter.text?.caseSensitive ?? false
      localFilter.hash = newFilter.hash?.[0] || ''
    }
  },
  { immediate: true, deep: true }
)

// 过滤变更
// 载荷字段必须与后端 VcsLogFilter/TextFilter 契约一致（snake_case）：
// R3 审计 N-1——此前发 `caseSensitive`，后端要求 `case_sensitive`，
// 任何文本过滤请求都被 serde 拒绝为 400，过滤功能实际不可用。
function onFilterChange() {
  const newFilter = {
    ...props.filter,
    text: localFilter.text
      ? {
          pattern: localFilter.text,
          regex: localFilter.regex,
          case_sensitive: localFilter.caseSensitive,
        }
      : null,
    hash: localFilter.hash ? [localFilter.hash] : [],
  }
  emit('filter-change', newFilter)
}
</script>

<style scoped>
/* VcsLogFilterBar 过滤栏样式——IntelliJ 经典 UI 风格（A17） */
.vcslog-filter-bar {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 4px 8px;
  background: var(--ide-toolbar-bg, #f5f5f5);
  border-bottom: 1px solid var(--ide-border, #d1d5d9);
  height: 32px;
}

.vcslog-filter-input {
  padding: 2px 8px;
  border: 1px solid var(--ide-border, #ccc);
  border-radius: 3px;
  font-size: 12px;
  background: var(--ide-bg, #fff);
  color: var(--ide-text, #333);
}

.vcslog-filter-input:focus {
  outline: none;
  border-color: var(--ide-accent, #4a87d6);
}

.vcslog-filter-hash {
  width: 120px;
}

.vcslog-filter-checkbox {
  display: flex;
  align-items: center;
  gap: 4px;
  font-size: 12px;
  color: var(--ide-text-secondary, #666);
  cursor: pointer;
}

.vcslog-filter-checkbox input {
  cursor: pointer;
}
</style>
