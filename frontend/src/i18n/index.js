/**
 * 轻量 i18n 运行时（零新依赖）。
 *
 * 设计目标（02-Audit M-01）：
 * - 建立“文案单一来源”：组件内不再散落硬编码中文，统一走 `t(key, params)`；
 * - 默认 `zh-CN`，当前项目单语言，但保留 `setLocale` 切换入口；
 * - 插值语法 `{name}`，缺失 key 回退到调用方提供的 fallback（默认返回 key），
 *   避免因迁移遗漏导致界面出现空白。
 *
 * 注意：迁移时**不得改动文案措辞**——既有 45 个 E2E 套件用中文文案做选择器。
 */

import zhCN from './zh-CN.js'

/** @type {Record<string, object>} 已注册语言包 */
const catalogs = {
  'zh-CN': zhCN,
}

/** @type {string} 当前语言 */
let locale = 'zh-CN'

/**
 * 按点分路径读取语言包中的文案。
 * @param {object} catalog
 * @param {string} key
 * @returns {string|undefined}
 */
function lookup(catalog, key) {
  if (!catalog || typeof key !== 'string') return undefined
  let node = catalog
  for (const part of key.split('.')) {
    if (node == null || typeof node !== 'object') return undefined
    node = node[part]
  }
  return typeof node === 'string' ? node : undefined
}

/**
 * 取文案并做 `{param}` 插值。
 *
 * @param {string} key 点分 key，如 `errors.network`
 * @param {Record<string, string|number>} [params] 插值参数
 * @param {string} [fallback] key 缺失时的回退文案（默认返回 key 本身）
 * @returns {string}
 */
export function t(key, params = {}, fallback) {
  const template = lookup(catalogs[locale], key) ?? lookup(zhCN, key) ?? fallback ?? key
  if (!params || typeof template !== 'string') return template
  return template.replace(/\{(\w+)\}/g, (match, name) => {
    const value = params[name]
    return value === undefined || value === null ? match : String(value)
  })
}

/**
 * 设置当前语言（语言包未注册时忽略，保持当前语言）。
 * @param {string} next
 * @returns {string} 实际生效的语言
 */
export function setLocale(next) {
  if (typeof next === 'string' && catalogs[next]) locale = next
  return locale
}

/** 返回当前语言。 */
export function currentLocale() {
  return locale
}

/**
 * 注册/覆盖语言包（供未来新增语言或测试注入使用）。
 * @param {string} name
 * @param {object} messages
 */
export function registerMessages(name, messages) {
  if (!name || !messages || typeof messages !== 'object') return
  catalogs[name] = messages
}

/** 判断 key 是否存在。 */
export function hasMessage(key) {
  return lookup(catalogs[locale], key) !== undefined
}

export default { t, setLocale, currentLocale, registerMessages, hasMessage }