<template>
  <div class="ide-editor-surface" data-test="ide-editor-surface">
    <EditorArea
      v-if="projectId && hasTabs"
      :project-id="projectId"
    />
    <div v-else class="ide-editor-empty-state">
      <div class="ies-title">没有打开的文件</div>
      <div class="ies-hint">
        在左侧 Project 工具窗口双击文件打开；
        <span class="ies-kbd">Alt+G</span> 新建日志 Tab；
        <span class="ies-kbd">视图 → 使用原生编辑器</span>（取消勾选可切回旧版单页）。
      </div>
    </div>
  </div>
</template>

<script setup>
/**
 * IDE 原生编辑器视图（R4「两套 UI 并存」收敛路径的组件化第一步）。
 *
 * 与 GitWorkspace（内嵌 RepoView 单页，自带顶栏/侧栏/四个 Tab）不同，本组件
 * 只负责编辑器 Tab 区（EditorArea），提交/变更走 `changes` 工具窗口，
 * 因此不会与 IDE 外壳出现"两套顶栏"。
 *
 * 目前由「视图 → 使用原生编辑器」在两种模式间切换（勾选=原生，取消=旧版单页）；默认仍是兼容视图以保证既有
 * E2E（对 `.repo-view`/`.topbar` 的断言）不变红，默认切换的后续动作见验收报告。
 */
import { computed } from 'vue'
import { useEditorStore } from '../stores/editor'
import EditorArea from '../components/editor/EditorArea.vue'

const props = defineProps({
  projectId: { type: String, required: true },
})

const editorStore = useEditorStore()
const hasTabs = computed(() => editorStore.openTabs.length > 0)
</script>

<style scoped>
.ide-editor-surface {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  background: var(--ide-bg-editor);
  color: var(--ide-fg);
}

.ide-editor-empty-state {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  color: var(--ide-fg-secondary);
  font-size: var(--ide-font-size-small);
  text-align: center;
  padding: 16px;
}

.ies-title {
  font-size: 14px;
  color: var(--ide-fg);
}

.ies-hint {
  max-width: 480px;
  line-height: 1.7;
}

.ies-kbd {
  padding: 0 4px;
  border: 1px solid var(--ide-border);
  border-radius: 2px;
  background: var(--ide-bg-toolbar);
  font-size: 11px;
}
</style>