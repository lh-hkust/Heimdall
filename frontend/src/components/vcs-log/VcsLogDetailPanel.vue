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
  - Refs 面板循环渲染 VcsLogRefLabel（R2 P1-2 接线），refs 为空时显示空态

  R3 P1-B 整改：移除全部硬编码 mock，改为按 commitHash 调 3 个端点：
  - GET /api/vcslog/:projectId/commit/:hash          → hash/author/committer/时间/message
  - GET /api/vcslog/:projectId/commit/:hash/changes  → 修改文件列表（path/change_type/is_binary）
  - GET /api/vcslog/:projectId/containing-branches/:hash → containing branches
  3.4.2 GitLogProvider 未交付前 Mock Provider 返回空数据 → 显示「无数据」，禁止伪造内容。
-->
<template>
  <div class="vcslog-detail-panel">
    <!-- 无选中 commit 时 -->
    <div v-if="!commitHash" class="vcslog-detail-empty">
      <div class="vcslog-detail-empty-text">选择一个 commit 查看详情</div>
    </div>

    <!-- 有选中 commit 时 -->
    <div v-else class="vcslog-detail-content">
      <!-- 加载状态 -->
      <div v-if="isLoading" class="vcslog-detail-status">加载中...</div>

      <!-- 错误状态（端点不可用 / 网络失败） -->
      <div v-else-if="loadError" class="vcslog-detail-error">
        <div class="vcslog-detail-error-text">{{ loadError }}</div>
        <button class="vcslog-detail-retry" @click="loadDetail">重试</button>
      </div>

      <!-- 无数据状态（3.4.2 GitLogProvider 未交付，Mock Provider 返回空 → 404） -->
      <div v-else-if="isNotFound" class="vcslog-detail-empty-data">
        <div class="vcslog-detail-hash">{{ commitHash }}</div>
        <div class="vcslog-detail-no-data">无数据（VCS Log Provider 未提供该 commit 详情）</div>
      </div>

      <template v-else>
        <!-- Hash 与作者面板 -->
        <div class="vcslog-detail-section">
          <div class="vcslog-detail-hash">{{ detail.id || commitHash }}</div>
          <div v-if="authorLine" class="vcslog-detail-author">{{ authorLine }}</div>
          <div v-else class="vcslog-detail-no-data">作者信息暂无数据</div>
          <div v-if="committerLine" class="vcslog-detail-committer">
            Committer: {{ committerLine }}
          </div>
          <!-- GPG 签名状态（四态，3.4.2 实现前默认 Unknown，对齐 D10 决策） -->
          <div class="vcslog-detail-gpg vcslog-gpg-unknown">签名状态未知</div>
        </div>

        <!-- Commit message 面板 -->
        <div class="vcslog-detail-section">
          <div class="vcslog-detail-label">Commit Message</div>
          <div v-if="messageText" class="vcslog-detail-message">{{ messageText }}</div>
          <div v-else class="vcslog-detail-no-data">无数据</div>
        </div>

        <!-- Refs 面板 -->
        <div class="vcslog-detail-section">
          <div class="vcslog-detail-label">Refs</div>
          <div class="vcslog-detail-refs">
            <VcsLogRefLabel
              v-for="ref in visibleRefs"
              :key="`${ref.ref_type}-${ref.name}`"
              :name="ref.name"
              :ref-type="ref.ref_type || 'Branch'"
            />
            <span v-if="visibleRefs.length === 0" class="vcslog-refs-empty">无 ref</span>
          </div>
        </div>

        <!-- Containing Branches 面板 -->
        <div class="vcslog-detail-section">
          <div class="vcslog-detail-label">Containing Branches</div>
          <div v-if="containingBranches.length > 0" class="vcslog-detail-branches">
            <VcsLogRefLabel
              v-for="branch in containingBranches"
              :key="`cb-${branch.ref_type}-${branch.name}`"
              :name="branch.name"
              :ref-type="branch.ref_type || 'Branch'"
            />
          </div>
          <div v-else class="vcslog-detail-no-data">无数据</div>
        </div>

        <!-- 修改文件列表 -->
        <div class="vcslog-detail-section">
          <div class="vcslog-detail-label">Changes ({{ changes.length }})</div>
          <div v-if="changes.length > 0" class="vcslog-detail-changes">
            <div v-for="change in changes" :key="`${change.change_type}-${change.path}`" class="vcslog-change-item">
              <span class="vcslog-change-type" :class="changeTypeClass(change.change_type)">
                {{ changeTypeChar(change.change_type) }}
              </span>
              <span class="vcslog-change-path">{{ change.path }}</span>
              <span v-if="change.is_binary" class="vcslog-change-binary">二进制</span>
            </div>
          </div>
          <div v-else class="vcslog-detail-no-data">无数据</div>
        </div>

        <!-- Diff 预览（3.3.3 未交付前占位提示，对齐 D19 决策） -->
        <div class="vcslog-detail-section">
          <div class="vcslog-detail-label">Diff Preview</div>
          <div class="vcslog-diff-placeholder">Diff 框架未就绪</div>
        </div>
      </template>
    </div>
  </div>
</template>

<script setup>
import { computed, ref, watch } from 'vue'
import { vcslogCommitDetail, vcslogCommitChanges, vcslogContainingBranches } from '../../api'
import VcsLogRefLabel from './VcsLogRefLabel.vue'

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
  /** 当前 commit 的 refs（{ commit_hash, name, ref_type } 列表） */
  refs: {
    type: Array,
    default: () => [],
  },
})

// ---- 真实数据状态（R3 P1-B：全部来自 3 个后端端点，无 mock）----
const detail = ref({})
const changes = ref([])
const containingBranches = ref([])
const isLoading = ref(false)
const loadError = ref(null)
// 404 语义：commit 不存在或 Provider 未提供详情（Mock Provider 生产环境恒空）——
// 这是「无数据」而非「错误」，不展示重试按钮，也不伪造内容。
const isNotFound = ref(false)
// 请求序号：快速切换 commit 时丢弃过期响应，避免旧数据覆盖新选中项
let requestSeq = 0

// 仅展示属于当前 commit 的 refs（refs 传入全量时按 commit_hash 过滤）
const visibleRefs = computed(() => {
  const list = props.refs
  if (!Array.isArray(list)) return []
  if (!props.commitHash) return []
  return list.filter(
    (ref) => ref && (!ref.commit_hash || ref.commit_hash === props.commitHash)
  )
})

// 作者行：name/email + 提交时间（author_time 为 epoch 秒）
const authorLine = computed(() => {
  const author = detail.value?.author
  if (!author || (!author.name && !author.email)) return ''
  const who = author.name || author.email
  const when = formatEpoch(detail.value?.author_time)
  return when ? `${who} · ${when}` : who
})

// Committer 行（与 author 不同时才有独立展示价值，但后端字段齐全时统一展示）
const committerLine = computed(() => {
  const committer = detail.value?.committer
  if (!committer || (!committer.name && !committer.email)) return ''
  const who = committer.name || committer.email
  const when = formatEpoch(detail.value?.commit_time)
  return when ? `${who} · ${when}` : who
})

// Commit message：优先完整 message，回退 subject
const messageText = computed(() => {
  const full = detail.value?.full_message
  if (typeof full === 'string' && full.trim()) return full
  const subject = detail.value?.subject
  if (typeof subject === 'string' && subject.trim()) return subject
  return ''
})

// epoch 秒 → 本地可读时间（后端未提供时返回空串，由 UI 显示「无数据」）
function formatEpoch(seconds) {
  const num = Number(seconds)
  if (!Number.isFinite(num) || num <= 0) return ''
  try {
    return new Date(num * 1000).toLocaleString()
  } catch {
    return ''
  }
}

// change_type 后端为 UPPERCASE 字符串（MODIFIED/ADDED/DELETED/RENAMED）
function changeTypeChar(changeType) {
  const map = { MODIFIED: 'M', ADDED: 'A', DELETED: 'D', RENAMED: 'R' }
  return map[String(changeType || '').toUpperCase()] || '?'
}

function changeTypeClass(changeType) {
  const map = {
    MODIFIED: 'vcslog-change-modified',
    ADDED: 'vcslog-change-added',
    DELETED: 'vcslog-change-deleted',
    RENAMED: 'vcslog-change-renamed',
  }
  return map[String(changeType || '').toUpperCase()] || 'vcslog-change-unknown'
}

// 解包响应（拦截器已解包 response.data，此处兼容未解包场景）
function unwrap(res) {
  return res?.data ?? res
}

/**
 * 加载当前 commit 的详情 / 变更列表 / containing branches。
 *
 * 三个端点独立请求（Promise.allSettled），任一失败不影响其余数据展示；
 * 详情端点失败视为整体失败（commit 不存在时其余端点必然为空）。
 */
async function loadDetail() {
  const hash = props.commitHash
  if (!hash || !props.projectId) {
    detail.value = {}
    changes.value = []
    containingBranches.value = []
    loadError.value = null
    return
  }

  const seq = ++requestSeq
  isLoading.value = true
  loadError.value = null
  isNotFound.value = false

  const [detailRes, changesRes, branchesRes] = await Promise.allSettled([
    vcslogCommitDetail(props.projectId, hash),
    vcslogCommitChanges(props.projectId, hash),
    vcslogContainingBranches(props.projectId, hash),
  ])

  // 过期响应丢弃（用户已切换到其他 commit）
  if (seq !== requestSeq) return

  if (detailRes.status === 'fulfilled') {
    const data = unwrap(detailRes.value)
    detail.value = data && typeof data === 'object' ? data : {}
    // 详情端点已含 changes，changes 端点失败时可回退复用
    const detailChanges = Array.isArray(detail.value.changes) ? detail.value.changes : []
    changes.value =
      changesRes.status === 'fulfilled'
        ? toArray(unwrap(changesRes.value))
        : detailChanges
  } else {
    // commit 不存在 / Provider 未提供详情：清空数据，不伪造内容
    detail.value = {}
    changes.value = []
    containingBranches.value = []
    const status = detailRes.reason?.response?.status
    if (status === 404) {
      // 404 = 无数据（Mock Provider 生产环境返回空 → not_found），非错误
      isNotFound.value = true
    } else {
      loadError.value = detailRes.reason?.message || '加载 commit 详情失败'
    }
    isLoading.value = false
    return
  }

  containingBranches.value =
    branchesRes.status === 'fulfilled' ? toArray(unwrap(branchesRes.value)) : []

  isLoading.value = false
}

function toArray(value) {
  return Array.isArray(value) ? value : []
}

// 选中 commit 变化时重新加载（immediate 覆盖首次挂载）
watch(
  () => [props.projectId, props.commitHash],
  function () {
    loadDetail()
  },
  { immediate: true }
)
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

.vcslog-detail-status {
  color: var(--ide-text-secondary, #999);
  font-size: 12px;
  padding: 8px 0;
}

.vcslog-detail-error {
  color: var(--ide-error, #d33);
  font-size: 12px;
  padding: 8px 0;
}

.vcslog-detail-error-text {
  margin-bottom: 8px;
}

.vcslog-detail-empty-data {
  padding: 8px 0;
}

.vcslog-detail-retry {
  padding: 2px 10px;
  background: var(--ide-accent, #4a87d6);
  color: #fff;
  border: none;
  border-radius: 3px;
  cursor: pointer;
  font-size: 12px;
}

.vcslog-detail-retry:hover {
  opacity: 0.9;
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

.vcslog-detail-committer {
  font-size: 12px;
  color: var(--ide-text-secondary, #999);
  margin-top: 2px;
}

.vcslog-detail-no-data {
  font-size: 12px;
  color: var(--ide-text-secondary, #999);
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

/* Ref 标签样式由 VcsLogRefLabel 组件自身维护，此处仅保留空态样式 */
.vcslog-refs-empty {
  color: var(--ide-text-secondary, #999);
  font-size: 12px;
}

.vcslog-detail-branches {
  display: flex;
  gap: 4px;
  flex-wrap: wrap;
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

.vcslog-change-added {
  color: var(--ide-git-added, #2ca05a);
}

.vcslog-change-deleted {
  color: var(--ide-git-deleted, #d63b3b);
}

.vcslog-change-renamed {
  color: var(--ide-git-modified, #2a7fff);
}

.vcslog-change-unknown {
  color: var(--ide-text-secondary, #999);
}

.vcslog-change-path {
  font-family: 'Cascadia Mono', 'Consolas', monospace;
  color: var(--ide-text, #333);
}

.vcslog-change-binary {
  color: var(--ide-text-secondary, #999);
  font-size: 11px;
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