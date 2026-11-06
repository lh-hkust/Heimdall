/**
 * 前端错误归一化（纯函数，无 DOM/Element Plus 依赖，可在 Node 单测中直接导入）。
 *
 * 02-Audit M-02/M-04/M-05：
 * - 后端返回 `{ error: { code, message, detail? } }`，旧 `client.js` 只取 message，
 *   稳定错误码被完全丢弃；
 * - git stderr 原文（多行英文 + 本地绝对路径）直通 UI；
 * - 拦截器 toast 一次 + 调用方 toast 一次 → double toast。
 *
 * 本模块统一产出 `{ code, message, detail, kind, status }`：
 * - `code`：后端稳定错误码；无响应时为 `NETWORK_ERROR`，非结构化响应为 `HTTP_<status>`；
 * - `message`：用户可见文案（按 code 走 i18n 目录，未知 code 回退后端 message；脱敏）；
 * - `detail`：排障细节（保留路径，凭证脱敏），供日志/详情展开，不进入 toast；
 * - `kind`：交互分类（network/auth/conflict/not_found/validation/git/server/unknown）。
 */
import { t } from '../i18n/index.js'

/** 按 code 前缀/枚举映射交互类别。 */
const CODE_KINDS = {
  NETWORK_ERROR: 'network',
  NETWORK_RESET: 'network',
  GIT_TIMEOUT: 'network',
  AUTHENTICATION_FAILED: 'auth',
  FORBIDDEN: 'auth',
  CONFLICT: 'conflict',
  MERGE_IN_PROGRESS: 'conflict',
  BRANCH_EXISTS: 'conflict',
  TAG_EXISTS: 'conflict',
  INDEX_LOCKED: 'conflict',
  WORKSPACE_DIRTY: 'conflict',
  PUSH_REJECTED: 'conflict',
  EMPTY_COMMIT: 'conflict',
  BRANCH_UNMERGED: 'conflict',
  WORKTREE_LOCKED: 'conflict',
  NOT_FOUND: 'not_found',
  BRANCH_NOT_FOUND: 'not_found',
  NO_REMOTE: 'not_found',
  EMPTY_REPO: 'not_found',
  INVALID_PATH: 'validation',
  BAD_REQUEST: 'validation',
  TAG_INVALID: 'validation',
  BRANCH_IN_USE: 'validation',
  DETACHED_HEAD: 'validation',
  PAYLOAD_TOO_LARGE: 'validation',
  GIT_ERROR: 'git',
  SIGNAL_TERMINATED: 'git',
  REPO_CORRUPT: 'git',
  DISK_FULL: 'git',
  PERMISSION_DENIED: 'git',
  INTERNAL_ERROR: 'server',
}

/**
 * 用户可见文案脱敏：绝对路径截断为 `<path>`，URL userinfo 置为 `***`。
 * 与后端 `error.rs::present_user_message` 的兜底规则保持一致。
 * @param {string} text
 * @returns {string}
 */
export function sanitizeUserMessage(text) {
  if (typeof text !== 'string' || !text) return ''
  return redactAbsolutePaths(redactUrlCredentials(text)).trim()
}

/** URL userinfo 脱敏（https://user:token@host → https://***@host）。 */
export function redactUrlCredentials(text) {
  if (typeof text !== 'string') return ''
  return text.replace(/:\/\/([^/?#\s'"]+)@/g, '://***@')
}

/** 绝对路径脱敏（Windows 盘符 / UNC / 常见 POSIX 前缀）。 */
export function redactAbsolutePaths(text) {
  if (typeof text !== 'string') return ''
  let out = text
  // Windows 盘符：C:\Users\... 或 C:/Users/...
  out = out.replace(
    /(^|[\s'"([{=,;，。：（])([A-Za-z]:[\\/][^\s'")\]}>,;，。：）]*)/g,
    (m, prefix) => `${prefix}<path>`,
  )
  // UNC：\\server\share\...
  out = out.replace(
    /(^|[\s'"([{=,;，。：（])(\\\\[^\s'")\]}>,;，。：）]+)/g,
    (m, prefix) => `${prefix}<path>`,
  )
  // 常见 POSIX 绝对路径前缀
  out = out.replace(
    /(^|[\s'"([{=,;，。：（])(\/(?:home|Users|root|tmp|var|opt|mnt|private)\/[^\s'")\]}>,;，。：）]*)/g,
    (m, prefix) => `${prefix}<path>`,
  )
  return out
}

/** 从 axios error 中提取后端错误体。 */
function extractPayload(e) {
  const payload = e?.response?.data?.error
  if (payload && typeof payload === 'object') return payload
  return null
}

/**
 * 归一化任意 error（axios error / Error / 字符串）。
 *
 * @param {any} e
 * @param {string} [fallback] 无结构化信息时的回退文案（调用方已迁移为 t() 结果）
 * @returns {{code: string, message: string, detail: string, kind: string, status: number|undefined, raw: any}}
 */
export function normalizeError(e, fallback) {
  const payload = extractPayload(e)
  const status = e?.response?.status
  const hasResponse = !!e?.response
  const code = payload?.code
    ? String(payload.code)
    : hasResponse
      ? `HTTP_${status}`
      : 'NETWORK_ERROR'

  const backendMessage = typeof payload?.message === 'string' ? payload.message : ''
  const rawDetail = typeof payload?.detail === 'string' ? payload.detail : ''
  // detail 保留路径供排障，但凭证绝不进入（前端也不展示凭证）。
  let detail = redactUrlCredentials(rawDetail || (typeof e?.message === 'string' ? e.message : ''))

  let message
  // ① 已知 code → 消息目录；② 未知 code → 后端 message（脱敏）；③ 无结构化体 → 兜底。
  const catalogKey = `errors.codes.${code}`
  if (payload && messageExists(catalogKey)) {
    message = t(catalogKey)
  } else if (backendMessage) {
    const sanitized = sanitizeUserMessage(backendMessage)
    // 未知 code / 旧后端：若 message 仍是 git stderr 直通，按同一分类规则兜底，
    // 避免英文 fatal 原文进入 UI（02-Audit M-04）。
    const classified = classifyRawGitMessage(sanitized)
    message = classified || sanitized
    if (classified && !detail) detail = redactUrlCredentials(backendMessage)
  } else if (!hasResponse) {
    message = t('errors.network')
  } else if (fallback) {
    message = fallback
  } else {
    message = t('errors.requestFailed', { status })
  }

  return {
    code,
    message: message || t('errors.unknown'),
    // R5 U7：后端给出的下一步动作（无则 null）。
    action: typeof payload?.action === 'string' ? payload.action : null,
    detail,
    // 3.4.12/3.4.13：结构化附加字段（认证 challenge / hook 结果）
    challenge: payload?.challenge || null,
    hooks: Array.isArray(payload?.hooks) ? payload.hooks : null,
    exitCode: payload?.exit_code ?? null,
    hook: payload?.hook || null,
    kind: classifyKind(code, status, hasResponse),
    status,
    raw: e,
  }
}

function messageExists(key) {
  // 与 i18n.t 的缺失回退语义配合：t 在缺失时返回 key 本身。
  return t(key, {}, '') !== ''
}

/**
 * 未知 code / 旧后端兜底：识别 message 中的 git stderr 直通并归类为稳定中文摘要。
 * 非 stderr 文案返回 null（保持原文，不改变既有中文措辞）。
 * @param {string} message
 * @returns {string|null}
 */
function classifyRawGitMessage(message) {
  if (typeof message !== 'string') return null
  const lower = message.toLowerCase()
  // 仅识别 git stderr 特征（fatal:/error:，或 git 命令前缀 + 失败）；避免把
  // 应用层中文摘要（如「读取 .gitignore 失败: ...」）误判为 git stderr。
  const looksRaw =
    lower.includes('fatal:') ||
    lower.includes('error:') ||
    (lower.includes('git ') && (lower.includes('失败:') || lower.includes('失败：')))
  if (!looksRaw) return null
  if (
    lower.includes('authentication failed') ||
    lower.includes('could not read username') ||
    lower.includes('permission denied (publickey)')
  ) {
    return t('errors.codes.AUTHENTICATION_FAILED')
  }
  if (lower.includes('not a git repository') || lower.includes('does not appear to be a git repository')) {
    return t('errors.codes.NOT_A_GIT_REPO')
  }
  if (
    lower.includes('could not read from remote repository') ||
    lower.includes('connection reset') ||
    lower.includes('failed to connect') ||
    lower.includes('could not resolve host') ||
    lower.includes('rpc failed') ||
    lower.includes('network is unreachable') ||
    lower.includes('ssl')
  ) {
    return t('errors.codes.NETWORK_RESET')
  }
  if (lower.includes('no space left') || lower.includes('disk full')) return t('errors.codes.DISK_FULL')
  if (lower.includes('permission denied')) return t('errors.codes.PERMISSION_DENIED')
  if (lower.includes('pathspec') && lower.includes('did not match')) return t('errors.gitPathNotMatched')
  return t('errors.codes.GIT_ERROR')
}

function classifyKind(code, status, hasResponse) {
  if (!hasResponse) return 'network'
  if (CODE_KINDS[code]) return CODE_KINDS[code]
  if (typeof status === 'number' && status >= 500) return 'server'
  if (typeof status === 'number' && status === 401) return 'auth'
  if (typeof status === 'number' && status === 403) return 'auth'
  if (typeof status === 'number' && status === 404) return 'not_found'
  if (typeof status === 'number' && status === 409) return 'conflict'
  return 'unknown'
}

/**
 * 是否为 Element Plus MessageBox 的“用户取消”拒因。
 * @param {any} e
 */
export function isCancelled(e) {
  return e === 'cancel' || e === 'close'
}