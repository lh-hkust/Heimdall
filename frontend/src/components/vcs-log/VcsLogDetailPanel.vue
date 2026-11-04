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
  <div class="vcslog-detail-panel" data-testid="vcslog-detail-panel">
    <!-- 无选中 commit 时 -->
    <div v-if="!commitHash" class="vcslog-detail-empty" data-testid="vcslog-detail-empty">
      <div class="vcslog-detail-empty-text">{{ t('vcsLog.detail.emptyPick') }}</div>
    </div>

    <!-- 有选中 commit 时 -->
    <div v-else class="vcslog-detail-content">
      <!-- 加载状态 -->
      <div v-if="isLoading" class="vcslog-detail-status" data-testid="vcslog-detail-loading">{{ t('vcsLog.detail.loading') }}</div>

      <!-- 错误状态（端点不可用 / 网络失败） -->
      <div v-else-if="loadError" class="vcslog-detail-error" data-testid="vcslog-detail-error">
        <div class="vcslog-detail-error-text">{{ loadError }}</div>
        <button class="vcslog-detail-retry" data-testid="vcslog-detail-retry" @click="loadDetail">{{ t('common.retry') }}</button>
      </div>

      <!-- 无数据状态（3.4.2 GitLogProvider 未交付，Mock Provider 返回空 → 404） -->
      <div v-else-if="isNotFound" class="vcslog-detail-empty-data" data-testid="vcslog-detail-no-detail">
        <div class="vcslog-detail-hash">{{ commitHash }}</div>
        <div class="vcslog-detail-no-data">{{ t('vcsLog.detail.noDetail') }}</div>
      </div>

      <template v-else>
        <!-- Hash 与作者面板 -->
        <div class="vcslog-detail-section">
          <div class="vcslog-detail-hash">{{ detail.id || commitHash }}</div>
          <div v-if="authorLine" class="vcslog-detail-author">{{ authorLine }}</div>
          <div v-else class="vcslog-detail-no-data">{{ t('vcsLog.detail.noAuthor') }}</div>
          <div v-if="committerLine" class="vcslog-detail-committer">
            Committer: {{ committerLine }}
          </div>
          <!-- GPG 签名状态（四态，3.4.2 异步加载，对齐 D5+D10 决策） -->
          <div
            v-if="signatureStatus"
            class="vcslog-detail-gpg"
            :class="signatureClass"
          >
            {{ signatureLabel }}
          </div>
          <div v-else-if="signatureLoading" class="vcslog-detail-gpg vcslog-gpg-loading" data-testid="vcslog-gpg-loading">
            {{ t('vcsLog.detail.signatureLoading') }}
          </div>
          <div v-else-if="signatureError" class="vcslog-detail-gpg vcslog-gpg-error" data-testid="vcslog-gpg-error">
            {{ t('vcsLog.detail.signatureFailed') }}
          </div>
        </div>

        <!-- Commit message 面板 -->
        <div class="vcslog-detail-section">
          <div class="vcslog-detail-label">Commit Message</div>
          <div v-if="messageText" class="vcslog-detail-message">{{ messageText }}</div>
          <div v-else class="vcslog-detail-no-data">{{ t('vcsLog.detail.noData') }}</div>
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
            <span v-if="visibleRefs.length === 0" class="vcslog-refs-empty" data-testid="vcslog-refs-empty">{{ t('vcsLog.detail.noRef') }}</span>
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
          <div v-else class="vcslog-detail-no-data">{{ t('vcsLog.detail.noData') }}</div>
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
              <span v-if="change.is_binary" class="vcslog-change-binary">{{ t('vcsLog.detail.binary') }}</span>
            </div>
          </div>
          <div v-else class="vcslog-detail-no-data">{{ t('vcsLog.detail.noData') }}</div>
        </div>

        <!-- Diff Preview（3.4.2 接线 /vcslog/:id/commit/:hash/diff，复用 SimpleDiffViewer） -->
        <div class="vcslog-detail-section">
          <div class="vcslog-detail-label">
            Diff Preview
            <span v-if="diffFiles.length > 0" class="vcslog-diff-count">
              {{ t('vcsLog.detail.filesCount', { count: diffFiles.length }) }}
            </span>
          </div>

          <!-- 加载中 -->
          <div v-if="diffLoading" class="vcslog-diff-placeholder" data-testid="vcslog-diff-loading">
            {{ t('vcsLog.detail.diffLoading') }}
          </div>

          <!-- 加载错误 -->
          <div v-else-if="diffError" class="vcslog-diff-placeholder vcslog-diff-error" data-testid="vcslog-diff-error">
            {{ t('vcsLog.detail.diffFailedLabel', { message: diffError }) }}
          </div>

          <!-- 无数据 -->
          <div v-else-if="diffFiles.length === 0" class="vcslog-diff-placeholder" data-testid="vcslog-diff-empty">
            {{ t('vcsLog.detail.noDiff') }}
          </div>

          <!-- Diff 渲染：文件列表 + 切换查看 -->
          <div v-else class="vcslog-diff-container">
            <div class="vcslog-diff-file-list">
              <div
                v-for="(file, idx) in diffFiles"
                :key="file.path"
                class="vcslog-diff-file-item"
                data-testid="vcslog-diff-file"
                :class="{ active: idx === selectedDiffIndex }"
                @click="selectedDiffIndex = idx"
              >
                <span class="vcslog-diff-file-path">{{ file.path }}</span>
                <span v-if="file.binary" class="vcslog-diff-file-binary">{{ t('vcsLog.detail.binary') }}</span>
              </div>
            </div>
            <div class="vcslog-diff-viewer-wrap">
              <SimpleDiffViewer
                :diff="selectedDiff"
                :empty-text="t('vcsLog.detail.pickFile')"
              />
            </div>
          </div>
        </div>
      </template>
    </div>
  </div>
</template>

<script setup>
import { computed, ref, watch } from 'vue'
import { t } from '../../i18n/index.js'
import {
  vcslogCommitDetail,
  vcslogCommitChanges,
  vcslogContainingBranches,
  vcslogCommitSignature,
  vcslogCommitDiff,
} from '../../api'
import VcsLogRefLabel from './VcsLogRefLabel.vue'
import SimpleDiffViewer from '../diff/SimpleDiffViewer.vue'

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

// 3.4.2 Git Log 集成：签名状态（D5 决策，异步加载，不阻塞 commit 详情）
const signatureStatus = ref(null) // "Verified"|"Unverified"|"Unknown"|"None"|null
const signatureLoading = ref(false)
const signatureError = ref(null)

// 3.4.2 Git Log 集成：commit Diff（D8 决策，异步加载，复用 /vcslog/:id/commit/:hash/diff）
const diffFiles = ref([])
const diffLoading = ref(false)
const diffError = ref(null)
const selectedDiffIndex = ref(0)

// 请求序号：快速切换 commit 时丢弃过期响应，避免旧数据覆盖新选中项
let requestSeq = 0
// 签名 + Diff 独立序号（与详情解耦，避免互相覆盖序号导致竞态）
let signatureSeq = 0
let diffSeq = 0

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

// 3.4.2 GPG 签名四态展示（Verified=绿/Unverified=红/Unknown=灰/None=不显示）
// None 状态视为无签名，不展示徽章（对齐 D10 决策）
const signatureLabel = computed(() => {
  const s = signatureStatus.value
  if (!s) return ''
  const map = {
    Verified: t('vcsLog.detail.signature.Verified'),
    Unverified: t('vcsLog.detail.signature.Unverified'),
    Unknown: t('vcsLog.detail.signature.Unknown'),
    None: '',
  }
  return map[s] || ''
})
const signatureClass = computed(() => {
  const s = signatureStatus.value
  if (!s) return ''
  const map = {
    Verified: 'vcslog-gpg-verified',
    Unverified: 'vcslog-gpg-unverified',
    Unknown: 'vcslog-gpg-unknown',
    None: 'vcslog-gpg-none',
  }
  return map[s] || 'vcslog-gpg-unknown'
})

// 当前选中的 Diff 文件（切换文件列表时更新）
const selectedDiff = computed(() => diffFiles.value[selectedDiffIndex.value] || null)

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
 *
 * 3.4.2：详情加载成功后异步触发 signature + diff 加载（不阻塞面板）。
 */
async function loadDetail() {
  const hash = props.commitHash
  if (!hash || !props.projectId) {
    detail.value = {}
    changes.value = []
    containingBranches.value = []
    loadError.value = null
    // 同步清空签名 + Diff 状态，避免切换到无选中时残留旧数据
    resetSignatureState()
    resetDiffState()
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
    resetSignatureState()
    resetDiffState()
    const status = detailRes.reason?.response?.status
    if (status === 404) {
      // 404 = 无数据（Mock Provider 生产环境返回空 → not_found），非错误
      isNotFound.value = true
    } else {
      loadError.value = detailRes.reason?.message || t('vcsLog.detail.loadFailed')
    }
    isLoading.value = false
    return
  }

  containingBranches.value =
    branchesRes.status === 'fulfilled' ? toArray(unwrap(branchesRes.value)) : []

  isLoading.value = false

  // 3.4.2：详情加载成功后异步触发签名 + Diff 加载（不阻塞面板主信息渲染）
  loadSignature()
  loadDiff()
}

/**
 * 3.4.2 加载 commit GPG 签名状态（D5 决策，异步，不阻塞面板）。
 *
 * 切换 commit 时通过 signatureSeq 丢弃过期响应，避免旧数据覆盖新选中项。
 * 加载失败时显示友好提示（非崩溃），错误状态 5s 后自动清除。
 */
async function loadSignature() {
  const hash = props.commitHash
  if (!hash || !props.projectId) {
    resetSignatureState()
    return
  }
  const seq = ++signatureSeq
  signatureLoading.value = true
  signatureError.value = null
  signatureStatus.value = null
  try {
    const res = await vcslogCommitSignature(props.projectId, hash)
    if (seq !== signatureSeq) return // 过期响应丢弃
    const data = unwrap(res) || {}
    signatureStatus.value = data.status || 'Unknown'
  } catch (err) {
    if (seq !== signatureSeq) return
    signatureError.value = err?.message || t('vcsLog.detail.signatureFailed')
  } finally {
    if (seq === signatureSeq) signatureLoading.value = false
  }
}

/**
 * 3.4.2 加载 commit 完整 Diff（D8 决策，复用 /vcslog/:id/commit/:hash/diff）。
 *
 * 切换 commit 时通过 diffSeq 丢弃过期响应，避免旧数据覆盖新选中项。
 * 加载失败时显示友好提示（非崩溃）。
 */
async function loadDiff() {
  const hash = props.commitHash
  if (!hash || !props.projectId) {
    resetDiffState()
    return
  }
  const seq = ++diffSeq
  diffLoading.value = true
  diffError.value = null
  diffFiles.value = []
  selectedDiffIndex.value = 0
  try {
    const res = await vcslogCommitDiff(props.projectId, hash)
    if (seq !== diffSeq) return // 过期响应丢弃
    const data = unwrap(res)
    diffFiles.value = Array.isArray(data) ? data : []
    selectedDiffIndex.value = 0
  } catch (err) {
    if (seq !== diffSeq) return
    diffError.value = err?.message || t('vcsLog.detail.diffFailed')
  } finally {
    if (seq === diffSeq) diffLoading.value = false
  }
}

function resetSignatureState() {
  signatureStatus.value = null
  signatureLoading.value = false
  signatureError.value = null
}

function resetDiffState() {
  diffFiles.value = []
  diffLoading.value = false
  diffError.value = null
  selectedDiffIndex.value = 0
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

/* 3.4.2 GPG 签名四态（D5+D10 决策） */
.vcslog-gpg-verified {
  background: #e6f7ec;
  color: #2ca05a;
}

.vcslog-gpg-unverified {
  background: #fdecea;
  color: #d63b3b;
}

.vcslog-gpg-loading,
.vcslog-gpg-error {
  background: var(--ide-bg-secondary, #f0f0f0);
  color: var(--ide-text-secondary, #999);
}

.vcslog-gpg-none {
  display: none;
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

/* 3.4.2 Diff 容器（文件列表 + viewer） */
.vcslog-diff-count {
  color: var(--ide-text-secondary, #999);
  font-weight: normal;
  margin-left: 4px;
}

.vcslog-diff-container {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.vcslog-diff-file-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  max-height: 160px;
  overflow-y: auto;
  border: 1px solid var(--ide-border, #eee);
  border-radius: 3px;
  padding: 4px;
}

.vcslog-diff-file-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 3px 6px;
  font-size: 12px;
  cursor: pointer;
  border-radius: 2px;
}

.vcslog-diff-file-item:hover {
  background: var(--ide-bg-secondary, #f5f5f5);
}

.vcslog-diff-file-item.active {
  background: var(--ide-accent-soft, #e6f0ff);
  color: var(--ide-accent, #4a87d6);
}

.vcslog-diff-file-path {
  font-family: 'Cascadia Mono', 'Consolas', monospace;
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.vcslog-diff-file-binary {
  color: var(--ide-text-secondary, #999);
  font-size: 11px;
}

.vcslog-diff-viewer-wrap {
  height: 400px;
  border: 1px solid var(--ide-border, #eee);
  border-radius: 3px;
  overflow: hidden;
}

.vcslog-diff-error {
  color: var(--ide-error, #d33);
}
</style>