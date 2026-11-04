<template>
  <div
    v-if="visible"
    class="ide-ctx-menu"
    :style="{ left: x + 'px', top: y + 'px' }"
    role="menu"
    @click.stop
    @contextmenu.prevent
  >
    <template v-for="(item, idx) in items" :key="idx">
      <div v-if="item.separator" class="ide-ctx-separator" role="separator"></div>
      <div
        v-else
        class="ide-ctx-item"
        :class="{ 'ide-ctx-item-disabled': item.disabled, 'ide-ctx-item-checked': item.checked }"
        role="menuitem"
        :aria-disabled="!!item.disabled"
        :title="item.disabled ? item.reason || '' : item.title"
        @click.stop="onSelect(item)"
      >
        <span class="ide-ctx-check">{{ item.checked ? '✓' : '' }}</span>
        <span class="ide-ctx-title">{{ item.title }}</span>
      </div>
    </template>
  </div>
</template>

<script setup>
/**
 * IDE 通用右键菜单（工具窗口 stripe / 标题栏 / 状态栏共用）。
 *
 * R3 审计 P1「工具窗口无右键菜单」修复的展示层：菜单项由调用方（layout 组件）
 * 按领域组装，本组件只负责定位、勾选态、禁用态与关闭时机。
 */
import { onMounted, onUnmounted, ref } from 'vue'

defineProps({
  visible: { type: Boolean, default: false },
  x: { type: Number, default: 0 },
  y: { type: Number, default: 0 },
  items: { type: Array, default: () => [] },
})
const emit = defineEmits(['select', 'close'])

const menuRef = ref(null)

function onSelect(item) {
  if (item.disabled) return
  emit('select', item)
}

function onDocClick() {
  emit('close')
}

function onKeydown(e) {
  if (e.key === 'Escape') emit('close')
}

onMounted(() => {
  document.addEventListener('click', onDocClick)
  document.addEventListener('contextmenu', onDocClick)
  document.addEventListener('keydown', onKeydown)
})
onUnmounted(() => {
  document.removeEventListener('click', onDocClick)
  document.removeEventListener('contextmenu', onDocClick)
  document.removeEventListener('keydown', onKeydown)
})
</script>

<style scoped>
.ide-ctx-menu {
  position: fixed;
  z-index: 3000;
  min-width: 200px;
  background: var(--ide-bg-menu);
  border: 1px solid var(--ide-border);
  box-shadow: var(--ide-shadow-menu);
  padding: 4px 0;
  font-size: var(--ide-font-size);
  color: var(--ide-fg-menu);
  user-select: none;
}

.ide-ctx-item {
  display: flex;
  align-items: center;
  padding: 4px 12px 4px 8px;
  cursor: pointer;
  white-space: nowrap;
}

.ide-ctx-item:hover {
  background: var(--ide-bg-menu-hover);
}

.ide-ctx-item-checked .ide-ctx-title {
  font-weight: 600;
}

.ide-ctx-item-disabled {
  opacity: 0.45;
  cursor: default;
}

.ide-ctx-check {
  width: 14px;
  flex: 0 0 14px;
  color: var(--ide-accent);
  font-size: 11px;
  text-align: center;
}

.ide-ctx-separator {
  height: 1px;
  background: var(--ide-border-light);
  margin: 4px 0;
}
</style>