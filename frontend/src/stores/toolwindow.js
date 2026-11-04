import { defineStore } from 'pinia'

/**
 * 工具窗口管理 Store
 *
 * 管理三栏 stripe（左/右/下）的工具窗口注册、显示/隐藏状态。
 * 对齐 Rebased ToolWindowManager 的用户可见行为。
 *
 * R3 审计 P1「工具窗口能力缺失」补齐项（本 store 为唯一可见性状态源）：
 * - `moveToSide(id, side)`：右键菜单 / 拖拽到边缘停靠的落点
 *   （Hide / Move Left / Move Right / Move Bottom / Float）
 * - `floatWindow(id)` / `dockWindow()`：浮动窗口（最小可用，不持久化）
 * - `toggleMaximize(side)`：双击工具窗口标题最大化 / 还原该栏
 * - `altOrder`：Alt+1..9 的稳定顺序（注册顺序）
 * - 持久化：激活窗口、展开态、三栏尺寸、最大化栏（localStorage）
 */

const STORAGE_KEY = 'heimdall-toolwindow-state'

function loadState() {
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return null
    return JSON.parse(raw)
  } catch {
    return null
  }
}

function saveState(state) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(state))
  } catch {
    // ignore quota errors
  }
}

// debounce 计时器——resize 时每帧触发 setLeftWidth/setRightWidth/setBottomHeight，
// 直接写 localStorage 会高频 I/O，延迟 500ms 合并写入
let persistTimer = null

const SIDES = ['left', 'right', 'bottom']

function cap(s) {
  return s.charAt(0).toUpperCase() + s.slice(1)
}

export const useToolWindowStore = defineStore('toolwindow', {
  state: () => {
    const saved = loadState()
    return {
      // 已注册的工具窗口：{ id, title, icon, side, component, order, badge }
      registered: [],
      // 各栏当前激活的工具窗口 id（null = 该栏收起）
      activeLeft: saved?.activeLeft || 'project-view',
      activeRight: saved?.activeRight || null,
      activeBottom: saved?.activeBottom || null,
      // 各栏是否展开
      leftExpanded: saved?.leftExpanded ?? true,
      rightExpanded: saved?.rightExpanded ?? false,
      bottomExpanded: saved?.bottomExpanded ?? false,
      // 各栏宽度/高度（px）
      leftWidth: saved?.leftWidth || 280,
      rightWidth: saved?.rightWidth || 280,
      bottomHeight: saved?.bottomHeight || 200,
      // 双击标题最大化的栏（null = 无）
      maximizedSide: saved?.maximizedSide || null,
      // 浮动窗口：{ id, side(原栏), x, y, width, height } | null
      // 审计 R2-10：浮动与每个窗口的 side 现在持久化（见 persist / restoreLayout）。
      floating: saved?.floating || null,
      // 每个工具窗口最后所在的栏：{ [windowId]: 'left'|'right'|'bottom' }
      savedSides: saved?.sides || {},
    }
  },
  getters: {
    leftWindows: (state) => state.registered.filter((w) => w.side === 'left').sort((a, b) => a.order - b.order),
    rightWindows: (state) => state.registered.filter((w) => w.side === 'right').sort((a, b) => a.order - b.order),
    bottomWindows: (state) => state.registered.filter((w) => w.side === 'bottom').sort((a, b) => a.order - b.order),
    activeLeftWindow: (state) => state.registered.find((w) => w.id === state.activeLeft) || null,
    activeRightWindow: (state) => state.registered.find((w) => w.id === state.activeRight) || null,
    activeBottomWindow: (state) => state.registered.find((w) => w.id === state.activeBottom) || null,
    windowById: (state) => (id) => state.registered.find((w) => w.id === id) || null,
    /** Alt+1..9 顺序：按注册顺序稳定排列（与 stripe 视觉顺序一致） */
    altOrder: (state) => [...state.registered].sort((a, b) => a.order - b.order),
    /** 某栏是否展开（浮动中的窗口不改变所属栏展开态） */
    isSideExpanded: (state) => (side) => {
      if (side === 'left') return state.leftExpanded
      if (side === 'right') return state.rightExpanded
      return state.bottomExpanded
    },
    /** 某栏是否处于最大化状态 */
    isSideMaximized: (state) => (side) => state.maximizedSide === side,
  },
  actions: {
    register(window) {
      // 审计 R2-10：注册时应用上次持久化的侧栏（默认 side 仅用于首次）。
      const persistedSide = this.savedSides[window.id]
      const win = { ...window }
      if (persistedSide && SIDES.includes(persistedSide)) win.side = persistedSide
      const exists = this.registered.find((w) => w.id === win.id)
      if (exists) {
        Object.assign(exists, win)
      } else {
        this.registered.push(win)
      }
      this.savedSides[win.id] = win.side
    },
    /**
     * 项目打开后调用（App 注册完全部工具窗口之后）：
     * 应用持久化的 side，并恢复浮动窗口（若该窗口仍注册）。
     */
    restoreLayout() {
      for (const win of this.registered) {
        const persistedSide = this.savedSides[win.id]
        if (persistedSide && SIDES.includes(persistedSide)) win.side = persistedSide
      }
      const f = this.floating
      if (f && !this.registered.some((w) => w.id === f.id)) {
        this.floating = null
      }
      this.persist()
    },
    unregister(id) {
      this.registered = this.registered.filter((w) => w.id !== id)
      if (this.activeLeft === id) this.activeLeft = null
      if (this.activeRight === id) this.activeRight = null
      if (this.activeBottom === id) this.activeBottom = null
      if (this.floating?.id === id) this.floating = null
    },
    toggle(id) {
      const win = this.registered.find((w) => w.id === id)
      if (!win) return
      if (win.side === 'left') {
        if (this.activeLeft === id && this.leftExpanded) {
          this.leftExpanded = false
        } else {
          this.activeLeft = id
          this.leftExpanded = true
        }
      } else if (win.side === 'right') {
        if (this.activeRight === id && this.rightExpanded) {
          this.rightExpanded = false
        } else {
          this.activeRight = id
          this.rightExpanded = true
        }
      } else if (win.side === 'bottom') {
        if (this.activeBottom === id && this.bottomExpanded) {
          this.bottomExpanded = false
        } else {
          this.activeBottom = id
          this.bottomExpanded = true
        }
      }
      this.persist()
    },
    activate(id) {
      const win = this.registered.find((w) => w.id === id)
      if (!win) return
      if (win.side === 'left') { this.activeLeft = id; this.leftExpanded = true }
      else if (win.side === 'right') { this.activeRight = id; this.rightExpanded = true }
      else if (win.side === 'bottom') { this.activeBottom = id; this.bottomExpanded = true }
      this.persist()
    },
    hide(id) {
      const win = this.registered.find((w) => w.id === id)
      if (!win) return
      if (win.side === 'left' && this.activeLeft === id) this.leftExpanded = false
      else if (win.side === 'right' && this.activeRight === id) this.rightExpanded = false
      else if (win.side === 'bottom' && this.activeBottom === id) this.bottomExpanded = false
      this.persist()
    },
    /**
     * 把工具窗口移动到另一栏（右键菜单 Move Left/Right/Bottom、拖拽到边缘停靠）。
     * 浮动中的窗口移动前先落回停靠态。
     */
    moveToSide(id, side) {
      if (!SIDES.includes(side)) return
      const win = this.registered.find((w) => w.id === id)
      if (!win) return
      if (this.floating?.id === id) this.floating = null
      win.side = side
      this.savedSides[id] = side
      // 从旧栏清除激活态（避免旧栏仍显示一个已移动走的窗口）
      for (const s of SIDES) {
        if (s !== side && this[`active${cap(s)}`] === id) this[`${s}Expanded`] = false
      }
      this.activate(id)
      this.persist()
    },
    /** 浮动工具窗口（最小可用：固定初始位置 + 标题栏可拖动，关闭时回到原栏）。 */
    floatWindow(id) {
      const win = this.registered.find((w) => w.id === id)
      if (!win) return
      this.floating = {
        id,
        side: win.side,
        x: Math.max(40, Math.round(window.innerWidth / 2 - 220)),
        y: Math.max(60, Math.round(window.innerHeight / 2 - 160)),
        width: 440,
        height: 320,
      }
      this.persist()
    },
    /** 浮动窗口落回停靠（回到浮动前的栏）。 */
    dockWindow() {
      const f = this.floating
      if (!f) return
      this.floating = null
      const win = this.registered.find((w) => w.id === f.id)
      if (win) {
        win.side = f.side || 'left'
        this.savedSides[win.id] = win.side
      }
      this.activate(f.id)
    },
    moveFloating(x, y) {
      if (!this.floating) return
      this.floating.x = Math.max(0, x)
      this.floating.y = Math.max(0, y)
      this.persist()
    },
    /** 双击工具窗口标题：最大化该栏 / 还原。 */
    toggleMaximize(side) {
      if (!SIDES.includes(side)) return
      this.maximizedSide = this.maximizedSide === side ? null : side
      if (this.maximizedSide === side) this[`${side}Expanded`] = true
      this.persist()
    },
    clearMaximize() {
      this.maximizedSide = null
      this.persist()
    },
    setLeftWidth(w) { this.leftWidth = w; this.persist() },
    setRightWidth(w) { this.rightWidth = w; this.persist() },
    setBottomHeight(h) { this.bottomHeight = h; this.persist() },
    persist() {
      // debounce 500ms——resize 拖拽时每帧触发 setLeftWidth/setRightWidth/setBottomHeight，
      // 直接写 localStorage 会高频 I/O，延迟合并为单次写入
      if (persistTimer) clearTimeout(persistTimer)
      persistTimer = setTimeout(() => {
        saveState({
          activeLeft: this.activeLeft,
          activeRight: this.activeRight,
          activeBottom: this.activeBottom,
          leftExpanded: this.leftExpanded,
          rightExpanded: this.rightExpanded,
          bottomExpanded: this.bottomExpanded,
          leftWidth: this.leftWidth,
          rightWidth: this.rightWidth,
          bottomHeight: this.bottomHeight,
          maximizedSide: this.maximizedSide,
          // 审计 R2-10：每个窗口的 side 与浮动窗口持久化
          sides: this.savedSides,
          floating: this.floating ? { ...this.floating } : null,
        })
      }, 500)
    },
  },
})