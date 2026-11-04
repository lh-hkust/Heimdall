<template>
  <div ref="barEl" class="ide-menubar" role="menubar" tabindex="-1">
    <div
      v-for="menu in menus"
      :key="menu.label"
      class="ide-menu-item"
      :class="{ active: openMenu === menu.label }"
      role="menuitem"
      tabindex="0"
      aria-haspopup="true"
      :aria-expanded="openMenu === menu.label"
      @click.stop="toggleMenu(menu.label)"
      @keydown.enter.prevent.stop="toggleMenu(menu.label)"
      @keydown.space.prevent.stop="toggleMenu(menu.label)"
      @mouseenter="onMouseEnter(menu.label)"
    >
      {{ menu.label }}
      <div
        v-if="openMenu === menu.label"
        class="ide-menu-dropdown"
        role="menu"
        :data-menu="menu.label"
      >
        <template v-for="item in menu.items" :key="item.key">
          <div v-if="item.type === 'separator'" class="ide-menu-separator" role="separator"></div>
          <div
            v-else
            class="ide-menu-action"
            :class="{
              'ide-menu-action-disabled': item.enabled === false,
              'ide-menu-action-unimplemented': item.implemented === false,
              'ide-menu-action-checked': item.checked,
              'ide-menu-action-focused': focusKey === item.key,
            }"
            role="menuitem"
            :aria-disabled="item.enabled === false"
            :title="item.enabled === false ? item.reason : item.title"
            @click.stop="onItemClick(item)"
            @mouseenter="onItemHover(item)"
          >
            <span class="ide-menu-check" aria-hidden="true">{{ item.checked ? '✓' : '' }}</span>
            <span class="ide-menu-title">{{ item.title }}</span>
            <span v-if="item.shortcut" class="ide-menu-shortcut">{{ item.shortcut }}</span>
            <span v-if="item.hasSubmenu" class="ide-menu-arrow" aria-hidden="true">▸</span>

            <div
              v-if="item.hasSubmenu && openSubmenu === item.key"
              class="ide-menu-dropdown ide-menu-submenu"
              role="menu"
            >
              <template v-for="child in item.children" :key="child.key">
                <div v-if="child.type === 'separator'" class="ide-menu-separator" role="separator"></div>
                <div
                  v-else
                  class="ide-menu-action"
                  :class="{
                    'ide-menu-action-disabled': child.enabled === false,
                    'ide-menu-action-unimplemented': child.implemented === false,
                    'ide-menu-action-checked': child.checked,
                  }"
                  role="menuitem"
                  :aria-disabled="child.enabled === false"
                  :title="child.enabled === false ? child.reason : child.title"
                  @click.stop="onItemClick(child)"
                >
                  <span class="ide-menu-check" aria-hidden="true">{{ child.checked ? '✓' : '' }}</span>
                  <span class="ide-menu-title">{{ child.title }}</span>
                  <span v-if="child.shortcut" class="ide-menu-shortcut">{{ child.shortcut }}</span>
                </div>
              </template>
            </div>
          </div>
        </template>
      </div>
    </div>
  </div>
</template>

<script setup>
/**
 * IDE 菜单栏。
 *
 * R2 审计 P1 修复点：
 * 1. 菜单**不再是硬编码数组**：由 Action 注册表（actions/registry.js）生成，
 *    带子菜单 / 勾选态 / 禁用态 / 快捷键标注。
 * 2. 「点了菜单项菜单不关闭」根因是事件冒泡：子项 `onAction` 先把 `openMenu`
 *    置 `null`，同一事件继续冒泡到父级 `toggleMenu` 又把它设回 label。现在
 *    子项与顶级项点击都 `.stop`，菜单项点击后必定关闭。
 * 3. 未实现动作不再静默：交给 `executeMenuItem()` 统一反馈（禁用原因 / 尚未实现）。
 * 4. 键盘：Esc 关闭、↑↓ 移动、Enter 执行（审计 §1.4 缺口）。
 */
import { nextTick, onMounted, onUnmounted, ref } from 'vue'
import { executeMenuItem } from '../actions/registry'

const props = defineProps({
  menus: { type: Array, default: () => [] },
})

const barEl = ref(null)
const openMenu = ref(null)
const openSubmenu = ref(null)
const focusKey = ref(null)

function closeAll() {
  openMenu.value = null
  openSubmenu.value = null
  focusKey.value = null
}

function toggleMenu(label) {
  if (openMenu.value === label) {
    closeAll()
    return
  }
  openMenu.value = label
  openSubmenu.value = null
  focusKey.value = null
  // 审计 R2-02：焦点进入菜单容器，Esc/↑↓/Enter 才可达（原容器无 tabindex，
  // activeElement 一直是 BODY，键盘处理函数永远收不到事件）。
  nextTick(() => barEl.value?.focus?.())
}

function onMouseEnter(label) {
  if (openMenu.value !== null && openMenu.value !== label) {
    openMenu.value = label
    openSubmenu.value = null
    focusKey.value = null
  }
}

function onItemClick(item) {
  // 父项含子菜单时，点击只负责展开子菜单（hover 已经会展开，这里不能"取反"，
  // 否则鼠标悬停 + 点击会把它重新关掉）
  if (item.hasSubmenu) {
    openSubmenu.value = item.key
    return
  }
  // 先关闭菜单（菜单项点击的统一行为），再执行动作
  closeAll()
  executeMenuItem(item)
}

function onItemHover(item) {
  if (item.hasSubmenu) openSubmenu.value = item.key
  else openSubmenu.value = null
  focusKey.value = item.key
}

/** 当前打开菜单的可见叶子项（用于 ↑↓ 键盘导航）。 */
function visibleItems() {
  const menu = props.menus.find((m) => m.label === openMenu.value)
  if (!menu) return []
  const parent = menu.items.filter((i) => i.type === 'action')
  if (openSubmenu.value) {
    const sub = parent.find((i) => i.key === openSubmenu.value)
    return sub?.children?.filter((i) => i.type === 'action') || []
  }
  return parent
}

function onKeydown(e) {
  if (openMenu.value === null) return
  if (e.key === 'Escape') {
    e.preventDefault()
    closeAll()
    return
  }
  const items = visibleItems()
  if (items.length === 0) return
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault()
    const idx = items.findIndex((i) => i.key === focusKey.value)
    const step = e.key === 'ArrowDown' ? 1 : -1
    const next = idx < 0 ? 0 : (idx + step + items.length) % items.length
    focusKey.value = items[next].key
    return
  }
  if (e.key === 'Enter' || e.key === ' ') {
    const item = items.find((i) => i.key === focusKey.value)
    if (item) {
      e.preventDefault()
      onItemClick(item)
    }
  }
}

/** 输入控件内的按键不归菜单处理（避免劫持编辑器/搜索框）。 */
function isEditableTarget(el) {
  if (!el) return false
  const tag = String(el.tagName || '').toLowerCase()
  return tag === 'input' || tag === 'textarea' || tag === 'select' || el.isContentEditable === true
}

/** 文档级键盘处理：菜单打开时无论是 BODY 还是输入框外都能响应。 */
function onDocKeydown(e) {
  if (openMenu.value === null) return
  if (isEditableTarget(e.target)) return
  if (e.key === 'Escape') {
    e.preventDefault()
    closeAll()
    barEl.value?.focus?.()
    return
  }
  if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
    e.preventDefault()
    const labels = props.menus.map((m) => m.label)
    if (labels.length === 0) return
    const idx = labels.indexOf(openMenu.value)
    const step = e.key === 'ArrowRight' ? 1 : -1
    const next = (idx + step + labels.length) % labels.length
    toggleMenu(labels[next])
    return
  }
  if (e.key === 'ArrowDown' && focusKey.value === null) {
    e.preventDefault()
    const items = visibleItems()
    if (items.length > 0) focusKey.value = items[0].key
    return
  }
  // ↑↓ / Enter / Esc 与容器内逻辑共用同一实现（避免两套键盘状态机漂移）
  onKeydown(e)
}

function onDocClick(e) {
  if (!e.target.closest('.ide-menubar')) closeAll()
}

onMounted(() => {
  document.addEventListener('click', onDocClick)
  document.addEventListener('keydown', onDocKeydown)
})
onUnmounted(() => {
  document.removeEventListener('click', onDocClick)
  document.removeEventListener('keydown', onDocKeydown)
})
</script>

<style scoped>
.ide-menubar {
  display: flex;
  align-items: center;
  height: var(--ide-menubar-height);
  background: var(--ide-bg-toolbar);
  border-bottom: 1px solid var(--ide-border);
  padding: 0 4px;
  font-size: var(--ide-font-size-menubar);
  user-select: none;
}

.ide-menu-item {
  position: relative;
  height: 100%;
  display: flex;
  align-items: center;
  padding: 0 8px;
  cursor: pointer;
  color: var(--ide-fg);
}

.ide-menu-item:hover,
.ide-menu-item.active {
  background: var(--ide-bg-menu-hover);
}

.ide-menu-dropdown {
  position: absolute;
  top: 100%;
  left: 0;
  min-width: 220px;
  background: var(--ide-bg-menu);
  border: 1px solid var(--ide-border);
  box-shadow: var(--ide-shadow-menu);
  z-index: 1000;
  padding: 4px 0;
}

.ide-menu-action {
  position: relative;
  display: flex;
  align-items: center;
  padding: 4px 12px 4px 8px;
  cursor: pointer;
  color: var(--ide-fg-menu);
  font-size: var(--ide-font-size);
  white-space: nowrap;
}

.ide-menu-action:hover,
.ide-menu-action-focused {
  background: var(--ide-bg-menu-hover);
}

.ide-menu-action-checked .ide-menu-title {
  font-weight: 600;
}

.ide-menu-check {
  width: 14px;
  flex: 0 0 14px;
  color: var(--ide-accent);
  font-size: 11px;
  text-align: center;
}

.ide-menu-title {
  flex: 1;
}

.ide-menu-shortcut {
  color: var(--ide-fg-secondary);
  margin-left: 24px;
  font-size: var(--ide-font-size-small);
}

.ide-menu-arrow {
  margin-left: 8px;
  color: var(--ide-fg-secondary);
  font-size: 10px;
}

.ide-menu-submenu {
  position: absolute;
  top: -5px;
  left: 100%;
  min-width: 200px;
}

/* 禁用项：视觉灰显，但保留点击 → 给出"为什么不可用"的提示（不静默） */
.ide-menu-action-disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

/* 未实现项：灰显 + 点击提示「尚未实现」 */
.ide-menu-action-unimplemented .ide-menu-title::after {
  content: ' (尚未实现)';
  color: var(--ide-fg-secondary);
  font-size: 10px;
}

.ide-menu-separator {
  height: 1px;
  background: var(--ide-border-light);
  margin: 4px 0;
}
</style>