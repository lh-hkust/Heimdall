<template>
  <div
    class="ide-stripe"
    :class="['ide-stripe-' + side, { 'ide-stripe-drop-target': dragOver }]"
    :data-side="side"
    @dragover.prevent="onDragOver"
    @dragleave="onDragLeave"
    @drop.prevent="onDrop"
    @contextmenu.prevent="onStripeContextMenu"
  >
    <button
      v-for="win in windows"
      :key="win.id"
      class="ide-stripe-btn"
      :class="{ active: isActive(win.id) }"
      :title="buttonTitle(win)"
      :data-window-id="win.id"
      draggable="true"
      @click="tw.toggle(win.id)"
      @dragstart="onDragStart(win.id, $event)"
      @dragend="onDragEnd"
      @contextmenu.prevent.stop="onButtonContextMenu(win, $event)"
    >
      <component :is="win.icon" :size="16" />
      <span v-if="win.badge" class="ide-stripe-badge">{{ win.badge }}</span>
    </button>

    <!-- 空栏提示（R3 审计：三条空 stripe 像"坏了"，需给出空态引导） -->
    <span v-if="windows.length === 0" class="ide-stripe-empty" :title="emptyHint">
      {{ side === 'bottom' ? '暂无工具窗口（视图 → 工具窗口）' : '·' }}
    </span>

    <IdeContextMenu
      :visible="menu.visible"
      :x="menu.x"
      :y="menu.y"
      :items="menu.items"
      @select="onMenuSelect"
      @close="closeMenu"
    />
  </div>
</template>

<script setup>
/**
 * 工具窗口 stripe（左/右/下）。
 *
 * R3 审计 P1 修复点：
 * - 右键菜单：隐藏 / 移动到左·右·底部 / 浮动 / 显示勾选
 * - 拖拽到边缘停靠：把 stripe 按钮拖到另一条 stripe 即换栏（HTML5 DnD，无重型库）
 * - 空栏提示：不再是无说明的空槽
 * - Alt+1..9 提示写进 title（与 IdeFrame 的全局快捷键一致）
 */
import { computed, reactive, ref } from 'vue'
import { useToolWindowStore } from '../stores/toolwindow'
import IdeContextMenu from './IdeContextMenu.vue'
import { buildToolWindowMenu, buildEmptyStripeMenu } from './toolwindowMenu'

const props = defineProps({
  side: { type: String, required: true },
})

const tw = useToolWindowStore()
// 审计 N2-01：原为 reactive({value:false}) 对象——模板里 `dragOver` 恒真，
// 三栏 drop-target 目标常亮。改成 ref 后模板自动解包为布尔值。
const dragOver = ref(false)
const menu = reactive({ visible: false, x: 0, y: 0, items: [] })

const windows = computed(() => {
  if (props.side === 'left') return tw.leftWindows
  if (props.side === 'right') return tw.rightWindows
  return tw.bottomWindows
})

const emptyHint = computed(() => {
  const label = props.side === 'left' ? '左栏' : props.side === 'right' ? '右栏' : '底栏'
  return `${label}暂无工具窗口。视图 → 工具窗口 可开启；右键查看可用动作。`
})

function isActive(id) {
  if (props.side === 'left') return tw.activeLeft === id && tw.leftExpanded
  if (props.side === 'right') return tw.activeRight === id && tw.rightExpanded
  return tw.activeBottom === id && tw.bottomExpanded
}

function buttonTitle(win) {
  const idx = tw.altOrder.findIndex((w) => w.id === win.id)
  const shortcut = idx >= 0 && idx < 9 ? ` (Alt+${idx + 1})` : ''
  return `${win.title}${shortcut}`
}

// ---- 右键菜单 ----
function openMenu(items, e) {
  menu.items = items
  menu.x = e.clientX
  menu.y = e.clientY
  menu.visible = true
}

function onButtonContextMenu(win, e) {
  openMenu(buildToolWindowMenu(tw, win.id), e)
}

function onStripeContextMenu(e) {
  if (windows.value.length === 0) {
    openMenu(buildEmptyStripeMenu(props.side), e)
  } else {
    // 点击 stripe 空白处：给出该栏首个窗口的菜单，避免"右键没反应"
    openMenu(buildToolWindowMenu(tw, windows.value[0].id), e)
  }
}

function onMenuSelect(item) {
  closeMenu()
  if (typeof item.run === 'function') item.run()
}

function closeMenu() {
  menu.visible = false
}

// ---- 拖拽换栏 ----
const DRAG_MIME = 'application/x-heimdall-toolwindow'

function onDragStart(id, e) {
  e.dataTransfer.effectAllowed = 'move'
  e.dataTransfer.setData(DRAG_MIME, id)
  // 兼容：部分浏览器不允许读取自定义 MIME 时回退到 text/plain
  e.dataTransfer.setData('text/plain', id)
}

function onDragOver() {
  dragOver.value = true
}

function onDragLeave() {
  dragOver.value = false
}

function onDrop(e) {
  dragOver.value = false
  const id = e.dataTransfer.getData(DRAG_MIME) || e.dataTransfer.getData('text/plain')
  if (!id) return
  const win = tw.windowById(id)
  if (!win) return
  if (win.side === props.side) return
  tw.moveToSide(id, props.side)
}

function onDragEnd() {
  dragOver.value = false
}
</script>

<style scoped>
.ide-stripe {
  display: flex;
  align-items: center;
  background: var(--ide-bg-stripe);
  user-select: none;
}

.ide-stripe-left,
.ide-stripe-right {
  flex-direction: column;
  width: var(--ide-stripe-width);
  border-right: 1px solid var(--ide-border);
  padding: 4px 0;
}

.ide-stripe-right {
  border-right: none;
  border-left: 1px solid var(--ide-border);
}

.ide-stripe-bottom {
  flex-direction: row;
  height: var(--ide-stripe-width);
  border-top: 1px solid var(--ide-border);
  padding: 0 4px;
}

/* 拖拽接近时的落点提示 */
.ide-stripe-drop-target {
  background: var(--ide-bg-stripe-active);
  outline: 1px dashed var(--ide-accent);
}

.ide-stripe-btn {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  margin: 1px auto;
  border: none;
  background: transparent;
  color: var(--ide-fg-secondary);
  cursor: pointer;
  border-radius: 2px;
}

.ide-stripe-btn:active {
  cursor: grabbing;
}

.ide-stripe-left .ide-stripe-btn,
.ide-stripe-right .ide-stripe-btn {
  margin: 1px auto;
}

.ide-stripe-bottom .ide-stripe-btn {
  margin: 0 1px;
}

.ide-stripe-btn:hover {
  background: var(--ide-bg-stripe-hover);
  color: var(--ide-fg);
}

.ide-stripe-btn.active {
  background: var(--ide-bg-stripe-active);
  color: var(--ide-fg);
}

.ide-stripe-empty {
  color: var(--ide-fg-secondary);
  font-size: 10px;
  padding: 2px;
  margin: auto;
  text-align: center;
  white-space: nowrap;
  overflow: hidden;
}

.ide-stripe-badge {
  position: absolute;
  top: -2px;
  right: -2px;
  min-width: 14px;
  height: 14px;
  font-size: 10px;
  line-height: 14px;
  text-align: center;
  background: var(--ide-git-modified);
  color: #fff;
  border-radius: 7px;
  padding: 0 3px;
}
</style>