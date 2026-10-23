<!--
  Copyright (c) 2026 Heimdall Project.
  All rights reserved.
  编辑器 Tab 容器——显示已打开文件的 Tab 列表，支持切换/关闭/关闭其他。
-->
<template>
  <div class="editor-tab-bar">
    <div class="tabs-scroll" @wheel="onWheel">
      <div
        v-for="tab in tabs"
        :key="tab.path"
        class="editor-tab"
        :class="{ active: tab.path === activeTab }"
        :title="tab.path"
        @click="$emit('activate', tab.path)"
        @mouseup="onTabMouseUp(tab, $event)"
        @contextmenu.prevent="onTabContextMenu(tab, $event)"
      >
        <span class="tab-icon">
          <el-icon><Document /></el-icon>
        </span>
        <span class="tab-name">{{ tab.name }}</span>
        <span v-if="tab.dirty" class="dirty-dot" />
        <span v-else class="close-btn" @click.stop="$emit('close', tab.path)">
          <el-icon><Close /></el-icon>
        </span>
      </div>
    </div>
    <div class="tab-actions">
      <el-dropdown trigger="click" size="small" @command="onAction">
        <el-button size="small" text>
          <el-icon><MoreFilled /></el-icon>
        </el-button>
        <template #dropdown>
          <el-dropdown-menu>
            <el-dropdown-item command="close-others">关闭其他 Tab</el-dropdown-item>
            <el-dropdown-item command="close-all">关闭全部 Tab</el-dropdown-item>
            <el-dropdown-item divided command="split-horizontal">水平分屏</el-dropdown-item>
            <el-dropdown-item command="split-vertical">垂直分屏</el-dropdown-item>
            <el-dropdown-item divided command="split-none">取消分屏</el-dropdown-item>
          </el-dropdown-menu>
        </template>
      </el-dropdown>
    </div>
  </div>
</template>

<script setup>
/**
 * EditorTabBar props/emits：
 * - tabs: Tab 列表（editor store openTabs）
 * - activeTab: 激活 Tab 路径
 * - emits: activate(path), close(path), close-others(path), close-all,
 *          split(mode)
 */
import { Document, Close, MoreFilled } from '@element-plus/icons-vue'

const props = defineProps({
  tabs: { type: Array, default: () => [] },
  activeTab: { type: String, default: null },
})

const emit = defineEmits([
  'activate', 'close', 'close-others', 'close-all', 'split',
])

/** 水平滚动 Tab 栏（滚轮横向滚动） */
function onWheel(e) {
  const el = e.currentTarget
  if (el.scrollWidth > el.clientWidth) {
    el.scrollLeft += e.deltaY
    e.preventDefault()
  }
}

/** 中键关闭 Tab */
function onTabMouseUp(tab, e) {
  if (e.button === 1) {
    emit('close', tab.path)
  }
}

/** 右键关闭当前 Tab（完整菜单在按钮下拉中） */
function onTabContextMenu(tab) {
  emit('close', tab.path)
}

/** 下拉动作分发 */
function onAction(cmd) {
  if (cmd === 'close-others') emit('close-others', props.activeTab)
  else if (cmd === 'close-all') emit('close-all')
  else if (cmd === 'split-horizontal') emit('split', 'horizontal')
  else if (cmd === 'split-vertical') emit('split', 'vertical')
  else if (cmd === 'split-none') emit('split', null)
}
</script>

<style scoped>
.editor-tab-bar {
  display: flex;
  align-items: center;
  height: 36px;
  background: #2d2d2d;
  border-bottom: 1px solid #3c3c3c;
  user-select: none;
}

.tabs-scroll {
  display: flex;
  flex: 1;
  overflow-x: auto;
  overflow-y: hidden;
  scrollbar-width: thin;
}

.editor-tab {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 0 10px;
  height: 36px;
  min-width: 120px;
  max-width: 220px;
  border-right: 1px solid #3c3c3c;
  color: #969696;
  font-size: 13px;
  cursor: pointer;
  white-space: nowrap;
  overflow: hidden;
}

.editor-tab.active {
  background: #1e1e1e;
  color: #fff;
  border-top: 2px solid #4a90d9;
}

.tab-name {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
}

.tab-icon {
  display: flex;
  align-items: center;
  color: #808080;
}

.dirty-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: #4a90d9;
  flex-shrink: 0;
}

.close-btn {
  display: flex;
  align-items: center;
  color: #808080;
  border-radius: 3px;
  flex-shrink: 0;
}

.close-btn:hover {
  color: #fff;
  background: #4a4a4a;
}

.tab-actions {
  padding: 0 4px;
  flex-shrink: 0;
}
</style>
