/**
 * Action 注册表——菜单 / 快捷键 / 右键菜单的统一动作源。
 *
 * R2 审计 P1「菜单 11 项中 8 项点了没反应」的根因不是少实现了几个功能，而是
 * **没有 Action 机制**：菜单是 `IdeFrame.vue` 里的硬编码数组，分发是三元 `if`，
 * 其余 action 字符串无人接收，点击静默 no-op。于是每加一个功能都要改外壳，
 * 而"菜单项存在"与"动作可执行"之间没有任何契约。
 *
 * 本模块提供最小机制：
 * - `defineActions(defs)`：注册 `{ id, title, shortcut, place, order, enabled,
 *   checked, implemented, run, submenu }`
 * - `buildMainMenu()`：按 `place: ['main-menu:File', ...]` 生成菜单模型
 *   （子菜单、分隔符、勾选态、禁用态、快捷键标注）
 * - `executeMenuItem(item)`：菜单项的唯一执行入口——不再静默：
 *   禁用 → 提示不可用原因；未实现 → 提示「尚未实现」；实现 → 执行并兜错
 * - `runAction(id)`：快捷键 / 其它入口按 id 执行同一动作（单一实现，四处复用）
 *
 * 约束：动作的 `run(ctx)` 只依赖 `setActionContext()` 注入的上下文（由 App.vue
 * 提供），本模块不直接依赖任何 store / 组件，避免循环依赖。
 */
import { ElMessage } from 'element-plus'

const registry = new Map()

/** 动作执行上下文（App.vue 注入；允许分次合并）。 */
let context = {}

export function setActionContext(patch) {
  context = Object.assign({}, context, patch)
}

export function getActionContext() {
  return context
}

function normalize(def) {
  return {
    id: def.id,
    title: def.title || def.id,
    shortcut: def.shortcut || '',
    place: Array.isArray(def.place) ? def.place : def.place ? [def.place] : [],
    menuOrder: def.menuOrder ?? 100,
    order: def.order ?? 100,
    enabled: def.enabled ?? true,
    disabledReason: def.disabledReason || '',
    checked: def.checked ?? false,
    implemented: def.implemented !== false,
    separatorBefore: !!def.separatorBefore,
    run: def.run,
    submenu: def.submenu,
  }
}

export function defineActions(defs) {
  for (const def of defs || []) {
    if (!def || !def.id) continue
    registry.set(def.id, normalize(def))
  }
}

export function getAction(id) {
  return registry.get(id) || null
}

export function allActions() {
  return [...registry.values()]
}

function resolve(value) {
  return typeof value === 'function' ? value(context) : value
}

/**
 * 计算动作的当前状态（菜单勾选/禁用/是否实现）。
 * 返回的状态是**快照**；调用方（菜单 computed）需在响应式作用域内调用，
 * 才能随 store 变化重新计算。
 */
export function actionState(id) {
  const action = registry.get(id)
  if (!action) {
    return { exists: false, enabled: false, checked: false, reason: `动作未注册：${id}`, implemented: false }
  }
  const enabled = resolve(action.enabled) !== false
  const reason = enabled ? '' : resolve(action.disabledReason) || '当前上下文不可用'
  return {
    exists: true,
    enabled,
    checked: !!resolve(action.checked),
    reason,
    implemented: action.implemented,
  }
}

function toMenuItem(action) {
  const state = actionState(action.id)
  const children = action.submenu ? resolve(action.submenu) || [] : null
  return {
    type: 'action',
    key: action.id,
    id: action.id,
    title: action.title,
    shortcut: action.shortcut,
    checked: state.checked,
    enabled: state.enabled,
    reason: state.reason,
    implemented: state.implemented,
    hasSubmenu: !!children,
    children: children ? normalizeChildren(children) : null,
    separatorBefore: action.separatorBefore,
    // 菜单项直接携带执行体：`executeMenuItem` 不再需要回查注册表
    // （此前漏了 run → executeMenuItem ↔ runAction 相互递归导致栈溢出）
    run: action.run,
    action,
  }
}

/**
 * 子菜单项规范化。
 * 子项可以是：{ id } 引用已注册动作，或自描述 { key,title,checked,enabled,reason,run }。
 */
function normalizeChildren(items) {
  return items.map((child) => {
    if (!child) return null
    if (child.type === 'separator') return { type: 'separator', key: `sep-${Math.random().toString(36).slice(2)}` }
    if (child.id && registry.has(child.id) && !child.run && child.title === undefined) {
      return toMenuItem(registry.get(child.id))
    }
    const state = child.id ? actionState(child.id) : null
    return {
      type: 'action',
      key: child.key || child.id || child.title,
      id: child.id || null,
      title: child.title,
      shortcut: child.shortcut || '',
      checked: child.checked ?? state?.checked ?? false,
      enabled: child.enabled ?? state?.enabled ?? true,
      reason: child.reason ?? state?.reason ?? '',
      implemented: child.implemented ?? state?.implemented ?? true,
      hasSubmenu: false,
      children: null,
      run: child.run,
    }
  }).filter(Boolean)
}

/** 按 place 前缀生成顶级菜单模型（`main-menu:File` → File 菜单）。 */
export function buildMainMenu() {
  const groups = new Map()
  for (const action of registry.values()) {
    for (const place of action.place) {
      if (!place.startsWith('main-menu:')) continue
      const label = place.slice('main-menu:'.length)
      if (!groups.has(label)) {
        groups.set(label, { label, order: action.menuOrder, items: [] })
      }
      const group = groups.get(label)
      group.order = Math.min(group.order, action.menuOrder)
      group.items.push(action)
    }
  }
  return [...groups.values()]
    .sort((a, b) => a.order - b.order)
    .map((group) => {
      const items = group.items
        .sort((a, b) => a.order - b.order)
        .map(toMenuItem)
      // 首项前的分隔符无意义，去掉；连续分隔符合并
      const cleaned = []
      for (const item of items) {
        if (item.separatorBefore && cleaned.length > 0 && cleaned[cleaned.length - 1].type !== 'separator') {
          cleaned.push({ type: 'separator', key: `${group.label}-sep-${cleaned.length}` })
        }
        cleaned.push(item)
      }
      return { label: group.label, items: cleaned }
    })
}

function notify(text, type = 'info') {
  ElMessage({ message: text, type, duration: 2400, grouping: true, customClass: 'ide-action-toast' })
}

/**
 * 菜单项唯一执行入口。
 *
 * 处理顺序即审计要求：禁用态给出**原因**，未实现动作给出**「尚未实现」**反馈，
 * 绝不静默；只有真正可执行的动作才执行。
 */
export function executeMenuItem(item) {
  if (!item || item.type === 'separator') return false
  if (item.enabled === false) {
    notify(`${item.title}：${item.reason || '当前不可用'}`, 'warning')
    return false
  }
  if (item.implemented === false) {
    notify(`尚未实现：${item.title}`, 'info')
    return false
  }
  if (typeof item.run === 'function') {
    return safeRun(item.run, item.title)
  }
  if (item.id) return runAction(item.id)
  notify(`尚未实现：${item.title}`, 'info')
  return false
}

function safeRun(fn, title) {
  try {
    const result = fn(context)
    if (result && typeof result.catch === 'function') {
      result.catch((e) => notify(`${title} 执行失败：${e?.message || e}`, 'error'))
    }
    return true
  } catch (e) {
    notify(`${title} 执行失败：${e?.message || e}`, 'error')
    return false
  }
}

/** 按 id 执行动作（快捷键、右键菜单、工具栏共用）。 */
export function runAction(id) {
  const action = registry.get(id)
  if (!action) {
    notify(`动作未注册：${id}`, 'warning')
    return false
  }
  return executeMenuItem(toMenuItem(action))
}

/** 供诊断 / E2E 读取（不触发执行）。 */
export function describeActions() {
  return allActions().map((a) => {
    const state = actionState(a.id)
    return {
      id: a.id,
      title: a.title,
      shortcut: a.shortcut,
      places: a.place,
      enabled: state.enabled,
      checked: state.checked,
      implemented: state.implemented,
    }
  })
}