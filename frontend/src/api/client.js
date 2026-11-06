import axios from 'axios'
import { ElMessage } from 'element-plus'

import { normalizeError, isCancelled } from './error.js'
import { t } from '../i18n/index.js'

// Read startup token injected by the backend into the page meta tag.
function csrfToken() {
  const meta = document.querySelector('meta[name="heimdall-csrf"]')
  return meta ? meta.getAttribute('content') : '1'
}

const client = axios.create({
  baseURL: '/api',
  timeout: 15000,
})

// Request interceptor: add the CSRF header on all requests.
client.interceptors.request.use((config) => {
  config.headers['X-Heimdall-CSRF'] = csrfToken()
  return config
})

/**
 * 把归一化后的错误挂到原始 error 上。
 *
 * double toast 修复（02-Audit M-05）：**请求层不再 toast**，由调用方统一经
 * `handleError` / `reportError` 提示一次。采用“调用层单点”的原因（grep 现状）：
 * - 全仓 100+ 处调用点已有 `catch { ElMessage.error(handleError(...)) }`；
 * - 其中 `App.vue`、`projecttree/ProjectTreeView.vue` 不在本次文件所有权内，
 *   无法改成“请求层单点 + 调用层不提示”，若请求层保留 toast 将无法消除这两处
 *   double toast；
 * - 调用层单点可保证所有既有路径恰好提示一次，且文案经 `normalizeError` 归一化。
 *
 * `config.silent === true` 供调用方自行接管提示（本次未使用，保留扩展点）。
 */
function attachNormalized(error) {
  if (!error || typeof error !== 'object') return normalizeError(error)
  if (!error.heimdall) error.heimdall = normalizeError(error)
  return error.heimdall
}

// Response interceptor: unified error handling.
client.interceptors.response.use(
  (response) => response.data,
  (error) => {
    const status = error.response?.status
    // 仅对 5xx 服务器错误或网络错误（无 response）重试一次；4xx 不重试。
    const isRetryable = !error.response || (status >= 500 && status < 600)
    if (
      error.config &&
      error.config.method === 'get' &&
      !error.config._retried &&
      isRetryable
    ) {
      error.config._retried = true
      return new Promise((resolve) => setTimeout(resolve, 500)).then(() => client.request(error.config))
    }
    attachNormalized(error)
    // R4 P0-3：后端重启会轮换 CSRF（或旧 token 失效）——不把 403 当权限错误，
    // 自动刷新一次页面以取得新 meta token（sessionStorage 防循环）。
    const errMsg = String(error.response?.data?.error?.message || '')
    if (
      status === 403
      && /csrf/i.test(errMsg)
      && typeof window !== 'undefined'
      && !window.sessionStorage.getItem('heimdall.csrf.reload')
    ) {
      window.sessionStorage.setItem('heimdall.csrf.reload', '1')
      setTimeout(() => window.location.reload(), 50)
    }
    if (!error.response && typeof window !== 'undefined') {
      window.dispatchEvent(new CustomEvent('heimdall:backend-offline'))
    }
    return Promise.reject(error)
  }
)

/**
 * 调用方统一“提示 + 取文案”入口（`ElMessage.error(handleError(...))` 的替代）。
 *
 * 语义：
 * - 每个错误对象只提示一次（`__heimdallNotified` 防重复）；
 * - 用户取消（Element Plus `'cancel' | 'close'`）→ 返回 null，不提示；
 * - 返回归一化后的用户可见文案，便于调用方继续用于对话框/详情。
 *
 * @param {any} e
 * @param {string} [fallback] 已迁移为 `t()` 的兜底文案
 * @returns {string|null} 用户可见文案
 */
export function reportError(e, fallback) {
  if (isCancelled(e)) return null
  const normalized = e && typeof e === 'object' ? e.heimdall || normalizeError(e, fallback) : normalizeError(e, fallback)
  if (e && typeof e === 'object') {
    e.heimdall = normalized
    if (!e.__heimdallNotified) {
      ElMessage.error(normalized.action ? `${normalized.message}
${normalized.action}` : normalized.message)
      e.__heimdallNotified = true
    }
  } else {
    ElMessage.error(normalized.message)
  }
  return normalized.message
}

/**
 * 兼容旧调用：只取归一化文案，**不 toast**（弹窗由请求层/`reportError` 负责）。
 * 新代码请直接用 `reportError`。
 *
 * @deprecated 使用 `reportError(e, fallback)`。
 */
export function handleError(e, fallback) {
  if (isCancelled(e)) return null
  if (e && typeof e === 'object' && e.heimdall) {
    return e.heimdall.action ? `${e.heimdall.message}
${e.heimdall.action}` : e.heimdall.message
  }
  const normalized = normalizeError(e, fallback)
  return normalized.action ? `${normalized.message}
${normalized.action}` : normalized.message
}

/** 网络错误统一文案（供离线状态条等非请求场景复用）。 */
export const NETWORK_ERROR_MESSAGE = t('errors.network')

// E2E 测试钩子（仅 VITE_E2E=1 的测试构建注入；生产构建不暴露内部引用）。
// 用于 audit-i18n-fix-test.mjs 真实触发一次请求错误并断言“只 toast 一次”。
if (import.meta.env?.VITE_E2E === '1' && typeof window !== 'undefined') {
  window.__heimdallApi = { client, reportError, handleError, normalizeError }
}

export default client