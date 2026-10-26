<template>
  <div class="ide-menubar">
    <div
      v-for="menu in menus"
      :key="menu.label"
      class="ide-menu-item"
      :class="{ active: openMenu === menu.label }"
      @click="toggleMenu(menu.label)"
      @mouseenter="onMouseEnter(menu.label)"
    >
      {{ menu.label }}
      <div v-if="openMenu === menu.label" class="ide-menu-dropdown">
        <template v-for="item in menu.items" :key="item.label">
          <div v-if="item.label === '---'" class="ide-menu-separator"></div>
          <div
            v-else
            class="ide-menu-action"
            @click="onAction(item.action)"
          >
            <span>{{ item.label }}</span>
            <span v-if="item.shortcut" class="ide-menu-shortcut">{{ item.shortcut }}</span>
          </div>
        </template>
      </div>
    </div>
  </div>
</template>

<script setup>
import { onMounted, onUnmounted, ref } from 'vue'

const props = defineProps({
  menus: { type: Array, default: () => [] },
})
const emit = defineEmits(['action'])

const openMenu = ref(null)

function toggleMenu(label) {
  openMenu.value = openMenu.value === label ? null : label
}

function onMouseEnter(label) {
  if (openMenu.value !== null) {
    openMenu.value = label
  }
}

function onAction(action) {
  openMenu.value = null
  if (action) emit('action', action)
}

function onDocClick(e) {
  const el = e.target.closest('.ide-menubar')
  if (!el) openMenu.value = null
}

onMounted(() => document.addEventListener('click', onDocClick))
onUnmounted(() => document.removeEventListener('click', onDocClick))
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
  min-width: 200px;
  background: var(--ide-bg-menu);
  border: 1px solid var(--ide-border);
  box-shadow: var(--ide-shadow-menu);
  z-index: 1000;
  padding: 4px 0;
}

.ide-menu-action {
  display: flex;
  justify-content: space-between;
  align-items: center;
  padding: 4px 16px;
  cursor: pointer;
  color: var(--ide-fg-menu);
  font-size: var(--ide-font-size);
}

.ide-menu-action:hover {
  background: var(--ide-bg-menu-hover);
}

.ide-menu-shortcut {
  color: var(--ide-fg-secondary);
  margin-left: 24px;
  font-size: var(--ide-font-size-small);
}

.ide-menu-separator {
  height: 1px;
  background: var(--ide-border-light);
  margin: 4px 0;
}
</style>
