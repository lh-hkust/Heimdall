/**
 * Copyright (c) 2026 Heimdall Project.
 * SPDX-License-Identifier: MIT
 */

/**
 * 提交消息历史（3.5.3 Modal Commit 决策 4.2.7）。
 *
 * 决策：不新增后端端点/表结构——提交消息历史是**纯前端**易失性数据：
 *   1. 最近使用过的消息存 localStorage（环形缓冲，上限 20 条，跨会话保留）；
 *   2. 仓库已有提交的 subject 由调用方传入（`repo.log`，真实历史，天然最新）。
 * 两者按「首行去重」合并：本地记录优先（用户刚用过的排在前面）。
 *
 * 为什么不做后端持久化：提交消息属于开发者个人输入痕迹，服务端无需也不应保存；
 * 写入 config.toml 会污染配置中心化语义，单独建文件则引入无收益的 IO 竞态。
 */

const STORAGE_KEY = 'heimdall-commit-messages'
/** 历史上限（与 IntelliJ 提交消息历史量级对齐，避免无限膨胀）。 */
export const MAX_HISTORY = 20

/** 读取本地提交消息历史（最新在前）。损坏/不可用时返回空数组，不抛异常。 */
export function readCommitHistory() {
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return []
    const parsed = JSON.parse(raw)
    if (!Array.isArray(parsed)) return []
    return parsed
      .filter((item) => typeof item === 'string' && item.trim())
      .slice(0, MAX_HISTORY)
  } catch {
    return []
  }
}

/** 记录一条已成功提交的消息（首行作为去重键）。 */
export function recordCommitMessage(message) {
  const text = String(message || '').trim()
  if (!text) return readCommitHistory()
  const key = text.split('\n')[0].trim()
  const next = [text, ...readCommitHistory().filter((m) => m.split('\n')[0].trim() !== key)]
    .slice(0, MAX_HISTORY)
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next))
  } catch {
    // 配额/隐私模式：历史只是锦上添花，失败静默
  }
  return next
}

/**
 * 合并「本地历史」与「仓库最近提交 subject」为可点击的历史列表。
 *
 * @param {string[]} localHistory readCommitHistory() 的结果
 * @param {Array<{subject?: string, message?: string}>} recentCommits repo.log 快照
 * @returns {Array<{ message: string, source: 'local'|'repo' }>}
 */
export function mergeCommitHistory(localHistory, recentCommits, limit = MAX_HISTORY) {
  const merged = []
  const seen = new Set()
  const push = (message, source) => {
    const text = String(message || '').trim()
    if (!text) return
    const key = text.split('\n')[0].trim()
    if (!key || seen.has(key)) return
    seen.add(key)
    merged.push({ message: text, source })
  }
  for (const message of localHistory || []) push(message, 'local')
  for (const commit of recentCommits || []) {
    push(commit?.subject || commit?.message, 'repo')
  }
  return merged.slice(0, limit)
}