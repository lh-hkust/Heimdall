<template>
  <div
    class="welcome-tab"
    @dragover.prevent="onDragOver"
    @dragleave.prevent="onDragLeave"
    @drop.prevent="onDrop"
    :class="{ 'drag-active': dragActive }"
  >
    <div class="welcome-container">
      <!-- 左侧：最近项目列表 -->
      <div class="welcome-left">
        <div class="welcome-section-title">{{ t('welcome.recentTitle') }}</div>
        <div v-if="projects.length" class="recent-projects">
          <div
            v-for="project in projects"
            :key="project.id"
            class="recent-project-item"
            @click="$emit('open-recent', project)"
          >
            <FolderIcon :size="16" />
            <div class="recent-project-info">
              <div class="recent-project-name">{{ project.name }}</div>
              <div class="recent-project-path">{{ project.path }}</div>
            </div>
            <GitBranchIcon v-if="project.branch" :size="12" />
            <span v-if="project.branch" class="recent-project-branch">{{ project.branch }}</span>
          </div>
        </div>
        <div v-else class="welcome-empty">{{ t('welcome.noRecent') }}</div>
      </div>

      <!-- 右侧：品牌 + 入口 + 切换器 -->
      <div class="welcome-right">
        <div class="welcome-brand">
          <HeimdallIcon :size="64" />
          <h1 class="welcome-product-name">Heimdall</h1>
          <p class="welcome-motto">{{ t('welcome.motto') }}</p>
        </div>

        <div class="welcome-actions">
          <button class="welcome-btn" @click="$emit('open-project')">
            <OpenProjectIcon :size="16" />
            <span>{{ t('welcome.openProject') }}</span>
          </button>
          <button class="welcome-btn" @click="$emit('clone-repo')">
            <CloneIcon :size="16" />
            <span>{{ t('welcome.cloneRepo') }}</span>
          </button>
        </div>

        <div class="welcome-switchers">
          <div class="welcome-switcher">
            <label>{{ t('welcome.themeLabel') }}</label>
            <select v-model="themeModel" @change="onThemeChange">
              <option v-for="themeName in theme.themes" :key="themeName" :value="themeName">
                {{ themeLabel(themeName) }}
              </option>
            </select>
          </div>
          <div class="welcome-switcher">
            <label>{{ t('welcome.startupLabel') }}</label>
            <select v-model="startupMode">
              <option value="welcome">{{ t('welcome.startupWelcome') }}</option>
              <option value="reopen">{{ t('welcome.startupReopen') }}</option>
            </select>
          </div>
        </div>

        <div v-if="dragActive" class="welcome-drop-hint">
          {{ t('welcome.dragHint') }}
        </div>
      </div>
    </div>
  </div>
</template>

<script setup>
import { computed, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { useThemeStore } from '../stores/theme'
import { HeimdallIcon, FolderIcon, GitBranchIcon, OpenProjectIcon, CloneIcon } from '../icons'
import { t } from '../i18n/index.js'

defineProps({
  projects: { type: Array, default: () => [] },
})
const emit = defineEmits(['open-project', 'open-recent', 'clone-repo', 'drop-folder'])

const theme = useThemeStore()
const themeModel = ref(theme.theme)
const startupMode = ref('welcome')
const dragActive = ref(false)

function onThemeChange() {
  theme.set(themeModel.value)
}

/** 主题显示名（保持迁移前逐字一致的「经典亮色 / Darcula / GitHub」）。 */
function themeLabel(name) {
  if (name === 'light') return t('welcome.themeLight')
  if (name === 'dark') return t('welcome.themeDark')
  return t('welcome.themeGithub')
}

function onDragOver() {
  dragActive.value = true
}

function onDragLeave() {
  dragActive.value = false
}

function onDrop(e) {
  dragActive.value = false
  const items = e.dataTransfer?.items
  if (items) {
    for (const item of items) {
      if (item.kind === 'file') {
        // 优先用 webkitGetAsEntry 判断是否为文件夹并提取路径
        const entry = item.webkitGetAsEntry?.()
        if (entry && entry.isDirectory) {
          // entry.fullPath 形如 "/path/to/folder"，去掉前导斜杠
          const path = entry.fullPath.replace(/^\/+/, '')
          if (path) {
            emit('drop-folder', path)
            return
          }
        }
        const file = item.getAsFile()
        if (file) {
          // 浏览器安全限制：file.path 通常不可用（仅 Electron/嵌入式环境可能注入）
          // 不用 file.name 作为 fallback——仅文件名无路径，handleOpen(file.name)
          // 会尝试打开无效路径导致失败
          const path = file.path
          if (path) {
            emit('drop-folder', path)
            return
          }
        }
      }
    }
  }
  // 无可用路径时提示用户——浏览器安全限制下拖放打开需要桌面应用模式
  ElMessage.info(t('welcome.dropUnsupported'))
}
</script>

<style scoped>
.welcome-tab {
  display: flex;
  height: 100%;
  background: var(--ide-bg-editor);
  overflow: auto;
}

.welcome-tab.drag-active {
  background: var(--ide-bg-tree-hover);
  outline: 2px dashed var(--ide-accent);
  outline-offset: -8px;
}

.welcome-container {
  display: flex;
  width: 100%;
  max-width: 900px;
  margin: auto;
  padding: 40px;
  gap: 40px;
}

.welcome-left {
  flex: 1;
  display: flex;
  flex-direction: column;
}

.welcome-section-title {
  font-size: var(--ide-font-size);
  font-weight: 600;
  color: var(--ide-fg);
  margin-bottom: 12px;
  padding-bottom: 8px;
  border-bottom: 1px solid var(--ide-border-light);
}

.recent-projects {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.recent-project-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  cursor: pointer;
  border-radius: 2px;
  color: var(--ide-fg);
}

.recent-project-item:hover {
  background: var(--ide-bg-tree-hover);
}

.recent-project-info {
  flex: 1;
  overflow: hidden;
}

.recent-project-name {
  font-size: var(--ide-font-size);
  font-weight: 500;
}

.recent-project-path {
  font-size: var(--ide-font-size-small);
  color: var(--ide-fg-secondary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.recent-project-branch {
  font-size: var(--ide-font-size-small);
  color: var(--ide-fg-link);
}

.welcome-empty {
  color: var(--ide-fg-secondary);
  font-size: var(--ide-font-size);
  padding: 16px 0;
}

.welcome-right {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 24px;
}

.welcome-brand {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  color: var(--ide-fg);
}

.welcome-product-name {
  font-size: 28px;
  font-weight: 300;
  margin: 0;
}

.welcome-motto {
  font-size: var(--ide-font-size);
  color: var(--ide-fg-secondary);
  margin: 0;
}

.welcome-actions {
  display: flex;
  flex-direction: column;
  gap: 8px;
  width: 220px;
}

.welcome-btn {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 16px;
  border: 1px solid var(--ide-border);
  background: var(--ide-bg-panel);
  color: var(--ide-fg);
  cursor: pointer;
  font-size: var(--ide-font-size);
  border-radius: 2px;
}

.welcome-btn:hover {
  background: var(--ide-bg-tree-hover);
}

.welcome-switchers {
  display: flex;
  flex-direction: column;
  gap: 8px;
  width: 220px;
}

.welcome-switcher {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: var(--ide-font-size-small);
  color: var(--ide-fg-secondary);
}

.welcome-switcher select {
  padding: 2px 8px;
  border: 1px solid var(--ide-border);
  background: var(--ide-bg-input);
  color: var(--ide-fg);
  font-size: var(--ide-font-size-small);
}

.welcome-drop-hint {
  padding: 12px 24px;
  background: var(--ide-bg-stripe-active);
  color: var(--ide-fg);
  border-radius: 4px;
  font-size: var(--ide-font-size);
}
</style>
