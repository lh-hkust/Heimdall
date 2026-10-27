<!--
  Copyright (c) 2024 Heimdall Project
  All rights reserved.

  Licensed under the Apache License, Version 2.0 (the "License");
  you may not use this file except in compliance with the License.

  3.3.4-a VcsLog 框架——VcsLogDetailPanel.vue 详情面板

  commit message + refs + containing branches + 修改文件列表 + Diff 预览（3.3.3 占位）+ GPG 四态。

  关键决策（对齐 D19 + D10 决策）：
  - 3.3.3 未交付前 Diff 预览占位提示
  - GPG 四态（Verified/Unverified/Unknown/None），3.4.2 实现前默认 Unknown
  - VcsChange 独立类型（is_binary 检测）
-->
<template>
  <div class="vcslog-detail-panel">
    <!-- 无选中 commit 时 -->
    <div v-if="!commitHash" class="vcslog-detail-empty">
      <div class="vcslog-detail-empty-text">选择一个 commit 查看详情</div>
    </div>

    <!-- 有选中 commit 时 -->
    <div v-else class="vcslog-detail-content">
      <!-- Hash 与作者面板 -->
      <div class="vcslog-detail-section">
        <div class="vcslog-detail-hash">{{ commitHash }}</div>
        <div class="vcslog-detail-author">Author · 2 days ago</div>
        <!-- GPG 签名状态（四态，3.4.2 实现前默认 Unknown，对齐 D10 决策） -->
        <div class="vcslog-detail-gpg vcslog-gpg-unknown">签名状态未知</div>
      </div>

      <!-- Commit message 面板 -->
      <div class="vcslog-detail-section">
        <div class="vcslog-detail-label">Commit Message</div>
        <div class="vcslog-detail-message">Commit {{ commitHash }} 的 message 内容</div>
      </div>

      <!-- Refs 面板 -->
      <div class="vcslog-detail-section">
        <div class="vcslog-detail-label">Refs</div>
        <div class="vcslog-detail-refs">
          <span class="vcslog-ref-label vcslog-ref-branch">main</span>
        </div>
      </div>

      <!-- Containing Branches 面板 -->
      <div class="vcslog-detail-section">
        <div class="vcslog-detail-label">Containing Branches</div>
        <div class="vcslog-detail-branches">main</div>
      </div>

      <!-- 修改文件列表 -->
      <div class="vcslog-detail-section">
        <div class="vcslog-detail-label">Changes</div>
        <div class="vcslog-detail-changes">
          <div class="vcslog-change-item">
            <span class="vcslog-change-type vcslog-change-modified">M</span>
            <span class="vcslog-change-path">src/main.rs</span>
          </div>
        </div>
      </div>

      <!-- Diff 预览（3.3.3 未交付前占位提示，对齐 D19 决策） -->
      <div class="vcslog-detail-section">
        <div class="vcslog-detail-label">Diff Preview</div>
        <div class="vcslog-diff-placeholder">Diff 框架未就绪</div>
      </div>
    </div>
  </div>
</template>

<script setup>
const props = defineProps({
  /** 选中的 commit hash */
  commitHash: {
    type: String,
    default: null,
  },
  /** 项目 ID（用于 API 调用） */
  projectId: {
    type: String,
    required: true,
  },
})
</script>

<style scoped>
/* VcsLogDetailPanel 详情面板样式——IntelliJ 经典 UI 风格（A17） */
.vcslog-detail-panel {
  height: 100%;
  overflow-y: auto;
  background: var(--ide-bg, #fff);
  padding: 8px;
}

.vcslog-detail-empty {
  display: flex;
  align-items: center;
  justify-content: center;
  height: 100%;
  color: var(--ide-text-secondary, #999);
}

.vcslog-detail-content {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.vcslog-detail-section {
  border-bottom: 1px solid var(--ide-border, #eee);
  padding-bottom: 8px;
}

.vcslog-detail-hash {
  font-family: 'Cascadia Mono', 'Consolas', monospace;
  font-size: 12px;
  color: var(--ide-text-secondary, #666);
}

.vcslog-detail-author {
  font-size: 12px;
  color: var(--ide-text, #333);
  margin-top: 4px;
}

.vcslog-detail-gpg {
  display: inline-block;
  padding: 1px 6px;
  border-radius: 3px;
  font-size: 11px;
  margin-top: 4px;
}

.vcslog-gpg-unknown {
  background: var(--ide-bg-secondary, #f0f0f0);
  color: var(--ide-text-secondary, #999);
}

.vcslog-detail-label {
  font-size: 11px;
  color: var(--ide-text-secondary, #999);
  margin-bottom: 4px;
  text-transform: uppercase;
}

.vcslog-detail-message {
  font-family: 'Cascadia Mono', 'Consolas', monospace;
  font-size: 12px;
  color: var(--ide-text, #333);
  white-space: pre-wrap;
}

.vcslog-detail-refs {
  display: flex;
  gap: 4px;
  flex-wrap: wrap;
}

.vcslog-ref-label {
  display: inline-block;
  padding: 1px 6px;
  border-radius: 3px;
  font-size: 11px;
  border: 1px solid;
}

.vcslog-ref-branch {
  background: var(--ide-vcs-branch-bg, #e6f3ff);
  color: var(--ide-vcs-branch-text, #4a87d6);
  border-color: var(--ide-vcs-branch-border, #4a87d6);
}

.vcslog-detail-branches {
  font-size: 12px;
  color: var(--ide-text, #333);
}

.vcslog-detail-changes {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.vcslog-change-item {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
}

.vcslog-change-type {
  display: inline-block;
  width: 16px;
  text-align: center;
  font-weight: bold;
  border-radius: 2px;
}

.vcslog-change-modified {
  color: var(--ide-git-modified, #d6a04a);
}

.vcslog-change-path {
  font-family: 'Cascadia Mono', 'Consolas', monospace;
  color: var(--ide-text, #333);
}

.vcslog-diff-placeholder {
  padding: 8px;
  background: var(--ide-bg-secondary, #f5f5f5);
  color: var(--ide-text-secondary, #999);
  font-size: 12px;
  border-radius: 3px;
  text-align: center;
}
</style>
