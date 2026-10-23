import { defineStore } from 'pinia'

/**
 * 工具窗口管理 Store
 *
 * 管理三栏 stripe（左/右/下）的工具窗口注册、显示/隐藏状态。
 * 对齐 Rebased ToolWindowManager 的用户可见行为。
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
    }
  },
  getters: {
    leftWindows: (state) => state.registered.filter((w) => w.side === 'left').sort((a, b) => a.order - b.order),
    rightWindows: (state) => state.registered.filter((w) => w.side === 'right').sort((a, b) => a.order - b.order),
    bottomWindows: (state) => state.registered.filter((w) => w.side === 'bottom').sort((a, b) => a.order - b.order),
    activeLeftWindow: (state) => state.registered.find((w) => w.id === state.activeLeft) || null,
    activeRightWindow: (state) => state.registered.find((w) => w.id === state.activeRight) || null,
    activeBottomWindow: (state) => state.registered.find((w) => w.id === state.activeBottom) || null,
  },
  actions: {
    register(window) {
      const exists = this.registered.find((w) => w.id === window.id)
      if (exists) {
        Object.assign(exists, window)
      } else {
        this.registered.push(window)
      }
    },
    unregister(id) {
      this.registered = this.registered.filter((w) => w.id !== id)
      if (this.activeLeft === id) this.activeLeft = null
      if (this.activeRight === id) this.activeRight = null
      if (this.activeBottom === id) this.activeBottom = null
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
        })
      }, 500)
    },
  },
})
