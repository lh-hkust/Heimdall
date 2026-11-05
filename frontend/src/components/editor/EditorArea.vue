<!--
  Copyright (c) 2026 Heimdall Project.
  All rights reserved.
  编辑器区域——组合 Tab 容器 + 编辑器面板，支持水平/垂直分屏。
  作为 RepoView mainView:'editor' 的渲染入口。
-->
<template>
  <div class="editor-area">
    <!-- 分屏模式：每个 pane 渲染独立的 TabBar + 当前文件 Pane -->
    <template v-if="store.splitMode">
      <div class="split-pane" :class="store.splitMode">
        <div class="pane-col">
          <EditorTabBar
            :tabs="store.openTabs"
            :active-tab="store.activeTab"
            @activate="store.activateTab"
            @close="store.closeTab"
            @close-others="store.closeOthers"
            @close-all="closeAll"
            @split="store.setSplitMode"
          />
          <EditorPane
            :tab="store.activeTabObj"
            @change="handleChange"
            @save="handleSave"
            @reload="handleReload"
            @close="handleClose"
            @activate="handleActivate"
            @open-commit-diff="$emit('open-commit-diff', $event)"
          />
        </div>
        <div class="pane-col">
          <EditorTabBar
            :tabs="store.openTabs"
            :active-tab="activeTab2"
            @activate="activateTab2"
            @close="store.closeTab"
            @close-others="store.closeOthers"
            @close-all="closeAll"
            @split="store.setSplitMode"
          />
          <EditorPane
            :tab="activeTabObj2"
            @change="handleChange"
            @save="handleSave"
            @reload="handleReload"
            @close="handleClose"
            @activate="handleActivate"
            @open-commit-diff="$emit('open-commit-diff', $event)"
          />
        </div>
      </div>
    </template>

    <!-- 单屏模式 -->
    <template v-else>
      <EditorTabBar
        :tabs="store.openTabs"
        :active-tab="store.activeTab"
        @activate="store.activateTab"
        @close="store.closeTab"
        @close-others="store.closeOthers"
        @close-all="closeAll"
        @split="store.setSplitMode"
      />
      <EditorPane
        :tab="store.activeTabObj"
        @change="handleChange"
        @save="handleSave"
        @reload="handleReload"
        @close="handleClose"
        @activate="handleActivate"
        @open-commit-diff="$emit('open-commit-diff', $event)"
      />
    </template>
  </div>
</template>

<script setup>
/**
 * EditorArea props/emits：
 * - projectId: 项目 ID（打开/保存文件用）
 * - emits: empty（最后一个 Tab 关闭时通知父组件回退视图）
 */
import { onMounted, ref, computed, watch } from 'vue'

import { useEditorStore } from '../../stores/editor'
import EditorTabBar from './EditorTabBar.vue'
import EditorPane from './EditorPane.vue'

const props = defineProps({
  projectId: { type: String, required: true },
})

const emit = defineEmits(['empty', 'open-commit-diff'])

const store = useEditorStore()

// 分屏第二个 pane 的独立激活 Tab（P1-8 修复：分屏两 pane 独立 Tab）
const activeTab2 = ref(null)
const activeTabObj2 = computed(() =>
  store.openTabs.find((t) => t.path === activeTab2.value) || null,
)

/** 第二个 pane 激活 Tab 时同步状态 */
function activateTab2(path) {
  activeTab2.value = path
}

/** 编辑内容变更 → store 更新 dirty 标记 */
function handleChange(path, content) {
  store.updateContent(path, content)
}

/** 保存文件 */
async function handleSave(path) {
  await store.saveFile(props.projectId, path)
}

/** 重新加载文件 */
async function handleReload(path) {
  const tab = store.openTabs.find((t) => t.path === path)
  if (!tab) return
  tab.loading = true
  tab.error = null
  tab.largeFile = false
  await store.openFile(props.projectId, path)
}

/** 关闭 Tab（VcsLog Tab 需走 store.closeTab 以触发 vcsLog 双向同步） */
async function handleClose(path) {
  await store.closeTab(path)
}

/** 激活 Tab（VcsLog Panel 内部 activate 事件） */
function handleActivate(path) {
  store.activateTab(path)
}

/** 关闭全部 Tab */
async function closeAll() {
  const paths = store.openTabs.map((t) => t.path)
  for (const p of paths) {
    // eslint-disable-next-line no-await-in-loop
    await store.closeTab(p)
  }
}

/** 最后一个 Tab 关闭后通知父组件 */
watch(
  () => store.openTabs.length,
  (len) => {
    if (len === 0) emit('empty')
  },
)
</script>

<style scoped>
.editor-area {
  display: flex;
  flex-direction: column;
  height: 100%;
  overflow: hidden;
  background: #1e1e1e;
}

/* 分屏布局 */
.split-pane {
  display: flex;
  flex: 1;
  height: 100%;
  overflow: hidden;
}

.split-pane.horizontal {
  flex-direction: column;
}

.split-pane.vertical {
  flex-direction: row;
}

.pane-col {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-width: 0;
  min-height: 0;
  height: 100%;
  overflow: hidden;
  border-right: 1px solid #3c3c3c;
}

.pane-col:last-child {
  border-right: none;
}

.split-pane.horizontal .pane-col {
  border-right: none;
  border-bottom: 1px solid #3c3c3c;
}

.split-pane.horizontal .pane-col:last-child {
  border-bottom: none;
}
</style>
