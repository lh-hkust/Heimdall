<template>
  <div v-if="visible" class="settings-dialog-overlay" @click.self="onClose">
    <div ref="dialogEl" class="settings-dialog" role="dialog" aria-modal="true" tabindex="-1" @keydown.esc.stop.prevent="onClose">
      <div class="settings-header">
        <span class="settings-title">{{ t('settings.title') }}</span>
        <div class="settings-search">
          <SearchIcon :size="14" />
          <input
            v-model="searchQuery"
            class="settings-search-input"
            :placeholder="t('settings.searchPlaceholder')"
          />
        </div>
        <button class="settings-close" @click="onClose">
          <CloseIcon :size="16" />
        </button>
      </div>

      <div class="settings-body">
        <div class="settings-tree">
          <div
            v-for="group in filteredTree"
            :key="group.id"
            class="settings-group"
          >
            <div
              class="settings-group-title"
              :class="{ active: selectedId === group.id }"
              @click="selectGroup(group.id)"
            >
              {{ group.title }}
            </div>
            <div
              v-for="page in group.pages"
              :key="page.id"
              v-show="!searchQuery || matchesSearch(page)"
              class="settings-page"
              :class="{ active: selectedId === page.id }"
              @click="selectPage(page.id)"
            >
              {{ page.title }}
              <span v-if="page.rebased" class="settings-rebased-badge">Rebased</span>
            </div>
          </div>
        </div>

        <div class="settings-content">
          <!-- SystemSettings 常驻挂载（v-show 切换），保证 Apply/OK 时能提交其状态 -->
          <template v-if="currentPage">
            <component :is="currentPage.component" v-if="currentPage.id !== 'system'" />
            <SystemSettings v-show="currentPage.id === 'system'" ref="systemPageRef" />
          </template>
          <div v-else class="settings-empty">{{ t('settings.empty') }}</div>
        </div>
      </div>

      <div class="settings-footer">
        <button class="settings-btn" @click="onClose">{{ t('settings.cancel') }}</button>
        <button class="settings-btn settings-btn-ok" @click="onApply">{{ t('settings.apply') }}</button>
        <button class="settings-btn settings-btn-ok" @click="onOk">{{ t('settings.ok') }}</button>
      </div>
    </div>
  </div>
</template>

<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { SearchIcon, CloseIcon } from '../icons'
import { useSettingsStore } from '../stores/settings'
import { useThemeStore } from '../stores/theme'
import { updateGeneralSettings } from '../api'
import { t } from '../i18n/index.js'
import AppearanceSettings from './pages/AppearanceSettings.vue'
import EditorSettings from './pages/EditorSettings.vue'
import VersionControlSettings from './pages/VersionControlSettings.vue'
import SystemSettings from './pages/SystemSettings.vue'
import IndexingSettings from './pages/IndexingSettings.vue'
import CredentialsSettings from './pages/CredentialsSettings.vue'
import GithubSettings from './pages/GithubSettings.vue'
import GitlabSettings from './pages/GitlabSettings.vue'

const settings = useSettingsStore()
const themeStore = useThemeStore()

const props = defineProps({
  visible: { type: Boolean, default: false },
})
const emit = defineEmits(['update:visible', 'apply', 'ok'])

const searchQuery = ref('')
const selectedId = ref('appearance')

// 审计 R2-07：自绘 overlay 无 Esc / 焦点管理——用户只能点遮罩或关闭按钮。
const dialogEl = ref(null)

function onDocKeydown(e) {
  if (!props.visible) return
  if (e.key === 'Escape') {
    e.preventDefault()
    onClose()
  }
}

onMounted(() => document.addEventListener('keydown', onDocKeydown))
onBeforeUnmount(() => document.removeEventListener('keydown', onDocKeydown))

// 打开对话框时保存 settings 快照——Cancel 时可回滚到打开前的状态
// Apply/OK 已 persist 落盘，无需 restore
watch(
  () => props.visible,
  (val) => {
    if (val) {
      settings.snapshot()
      // 打开后把焦点移入对话框，Esc/键盘操作才可达
      nextTick(() => dialogEl.value?.focus?.())
      // R3 P1-A：首次打开时从后端拉取通用设置（vcslog_show_in_editor → showLogInEditor）。
      // 失败静默降级到 localStorage（loadFromBackend 内部已 catch），不阻塞 UI。
      settings.initFromBackend()
    }
  },
  { immediate: true }
)

const settingsTree = [
  {
    id: 'appearance',
    title: t('settings.groups.appearance'),
    pages: [
      { id: 'appearance', title: t('settings.pages.appearance'), component: AppearanceSettings,
        keywords: ['theme', '主题', '外观', 'dark', '亮色', 'darcula', 'github', 'appearance'] },
    ],
  },
  {
    id: 'editor',
    title: t('settings.groups.editor'),
    pages: [
      { id: 'editor', title: t('settings.pages.editorGeneral'), component: EditorSettings,
        keywords: ['font', 'font size', '字号', '字体', 'line numbers', '行号', 'soft wrap', '软换行', 'editor', '编辑器'] },
    ],
  },
  {
    id: 'vcs',
    title: t('settings.groups.vcs'),
    pages: [
      { id: 'vcs', title: t('settings.pages.vcs'), component: VersionControlSettings, rebased: true,
        // 3.5.3 审查 M-05：新增「模态提交」开关后必须参与搜索（modal / 模态 / commit dialog），
        // 否则用户按设置搜索找不到该开关（功能存在但不可发现）。
        keywords: ['vcs', 'git', 'log', '日志', 'show log', 'auto-fetch', 'fetch', 'commit', '提交',
          'max', 'length', '长度', 'version control', 'modal', 'modal commit', '模态', '提交对话框', 'commit dialog'] },
    ],
  },
  {
    id: 'system',
    title: t('settings.groups.system'),
    pages: [
      { id: 'system', title: t('settings.pages.projectStorage'), component: SystemSettings, rebased: true,
        keywords: ['system', '系统', 'config', '配置', 'storage', '存储', '项目根', 'idea', 'project storage'] },
      // F3-03 / F3-06：把不可达路由页（views/Settings.vue）的索引开关与凭证管理
      // 接入可达的 SettingsDialog，复用既有 store/API。
      { id: 'indexing', title: t('settings.pages.indexing'), component: IndexingSettings,
        keywords: ['index', 'indexing', '索引', '文件索引', '搜索', 'file'] },
      { id: 'credentials', title: t('settings.pages.credentials'), component: CredentialsSettings,
        keywords: ['credential', 'credentials', '凭证', '密码', 'password', 'token', '账号', '认证', 'auth'] },
      // 3.5.1 GitHub 集成：账户登录/默认账户/登出
      { id: 'github', title: t('settings.pages.github'), component: GithubSettings,
        keywords: ['github', 'gh', 'account', '账户', 'token', '令牌', 'oauth', 'enterprise', 'ghe'] },
      // 3.5.2 GitLab 集成：账户登录/默认账户/登出
      { id: 'gitlab', title: t('settings.pages.gitlab'), component: GitlabSettings,
        keywords: ['gitlab', 'gl', 'account', '账户', 'token', '令牌', 'oauth', 'merge request', 'mr', 'ci'] },
    ],
  },
]

const filteredTree = computed(() => {
  if (!searchQuery.value) return settingsTree
  return settingsTree
    .map((group) => ({
      ...group,
      pages: group.pages.filter((p) => matchesSearch(p)),
    }))
    .filter((g) => g.pages.length > 0)
})

const currentPage = computed(() => {
  for (const group of settingsTree) {
    const page = group.pages.find((p) => p.id === selectedId.value)
    if (page) return page
  }
  return null
})

function matchesSearch(page) {
  const q = searchQuery.value.trim().toLowerCase()
  if (!q) return true
  // 审计 R2-05：原实现只匹配页面标题（搜 font/index/凭证 都搜不到）。
  // 现在匹配标题 + 页面关键词（含中英文别名），关键词与页面设置项一一对应。
  const haystack = [page.title, ...(page.keywords || [])].join(' ').toLowerCase()
  return haystack.includes(q)
}

function selectGroup(id) {
  selectedId.value = id
}

function selectPage(id) {
  selectedId.value = id
}

// SystemSettings 页签的组件引用——Apply/OK 时调用其 commit 提交后端
const systemPageRef = ref(null)

function onClose() {
  // Cancel：恢复到打开对话框时的快照，丢弃用户已修改但未 Apply 的设置项
  settings.restore()
  // 后端型设置项（SystemSettings）同样回滚到打开时的值
  systemPageRef.value?.restore()
  emit('update:visible', false)
}

/**
 * 提交配置中心化设置项（3.2.4）。
 *
 * 该字段仅由后端管理（无 localStorage 副本），因此必须 await 并明确反馈：
 * 失败时提示错误，值确有变化时提示"需重新加载"。与下方 syncToBackend 的
 * "本地优先、后端异步增强"策略不同，此处后端就是唯一真相。
 */
async function saveSystemSettings() {
  const result = await systemPageRef.value?.commit(updateGeneralSettings)
  if (!result) return
  if (!result.ok) {
    ElMessage.error(t('settings.updateFailed'))
    return
  }
  if (result.changed) {
    ElMessage({
      type: 'info',
      message: t('settings.reloadRequired'),
      customClass: 'el-message--info',
    })
  }
}

/**
 * 将设置同步到后端（PUT /api/settings/general）。
 *
 * R3 P1-A：localStorage 先落盘（离线可用），后端同步为异步增强——
 * 失败时提示用户但绝不阻止对话框关闭/继续操作。
 *
 * 调用链：settings.saveToBackend() → api.updateGeneralSettings({
 *   vcslog_show_in_editor: showLogInEditor, indexing }) → PUT /api/settings/general。
 * 字段映射在 store 层完成，本组件无需感知后端字段名。
 */
async function syncToBackend() {
  try {
    await settings.saveToBackend()
  } catch {
    // 离线/后端不可用：仅提示，不阻塞（本地设置已生效）
    ElMessage.warning(t('settings.syncFailed'))
  }
}

async function onApply() {
  // 持久化设置项到 localStorage（键 heimdall-settings）
  settings.persist()
  // 统一应用主题——AppearanceSettings 编辑期间只改 settings.theme，不即时生效；
  // 在 Apply/OK 时同步到 theme store（更新 localStorage + documentElement.dataset.theme）
  themeStore.set(settings.theme)
  // 提交后端型设置项（配置中心化），失败时保留对话框状态供用户重试
  await saveSystemSettings()
  // Apply 后更新快照基准——后续 Cancel 不再回滚到 Apply 前的状态
  settings.snapshot()
  // 异步同步到后端（失败不阻塞，见 syncToBackend）
  syncToBackend()
  ElMessage.success(t('settings.applied'))
  emit('apply')
}

async function onOk() {
  // OK 同样持久化设置项
  settings.persist()
  // 统一应用主题（同 onApply）
  themeStore.set(settings.theme)
  // 提交后端型设置项（配置中心化）
  await saveSystemSettings()
  // OK 后清空快照——已落盘，关闭对话框无需 restore
  settings.restore()
  // 异步同步到后端（失败不阻塞关闭，见 syncToBackend）
  syncToBackend()
  emit('ok')
  emit('update:visible', false)
}
</script>

<style scoped>
.settings-dialog-overlay {
  position: fixed;
  top: 0;
  left: 0;
  right: 0;
  bottom: 0;
  background: rgba(0, 0, 0, 0.3);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 10000;
}

.settings-dialog {
  width: 700px;
  height: 500px;
  background: var(--ide-bg-panel);
  border: 1px solid var(--ide-border);
  box-shadow: var(--ide-shadow-dialog);
  display: flex;
  flex-direction: column;
  border-radius: 2px;
}

.settings-header {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--ide-border-light);
}

.settings-title {
  font-size: var(--ide-font-size);
  font-weight: 500;
  color: var(--ide-fg);
}

.settings-search {
  flex: 1;
  display: flex;
  align-items: center;
  gap: 4px;
  background: var(--ide-bg-input);
  border: 1px solid var(--ide-border);
  padding: 2px 8px;
  border-radius: 2px;
  color: var(--ide-fg-secondary);
}

.settings-search-input {
  flex: 1;
  border: none;
  outline: none;
  background: transparent;
  color: var(--ide-fg);
  font-size: var(--ide-font-size-small);
}

.settings-close {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  border: none;
  background: transparent;
  color: var(--ide-fg-secondary);
  cursor: pointer;
  border-radius: 2px;
}

.settings-close:hover {
  background: var(--ide-bg-stripe-hover);
  color: var(--ide-fg);
}

.settings-body {
  flex: 1;
  display: flex;
  overflow: hidden;
}

.settings-tree {
  width: 220px;
  border-right: 1px solid var(--ide-border-light);
  overflow: auto;
  padding: 4px 0;
}

.settings-group-title {
  padding: 4px 16px;
  font-size: var(--ide-font-size-small);
  font-weight: 600;
  color: var(--ide-fg);
  cursor: pointer;
}

.settings-group-title:hover {
  background: var(--ide-bg-tree-hover);
}

.settings-group-title.active {
  background: var(--ide-bg-tree-selected);
  color: var(--ide-fg-tree-selected);
}

.settings-page {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 3px 16px 3px 28px;
  font-size: var(--ide-font-size-small);
  color: var(--ide-fg-secondary);
  cursor: pointer;
}

.settings-page:hover {
  background: var(--ide-bg-tree-hover);
}

.settings-page.active {
  background: var(--ide-bg-tree-selected);
  color: var(--ide-fg-tree-selected);
}

.settings-rebased-badge {
  font-size: 10px;
  background: var(--ide-fg-secondary);
  color: var(--ide-bg-panel);
  padding: 1px 4px;
  border-radius: 2px;
}

.settings-content {
  flex: 1;
  padding: 16px;
  overflow: auto;
}

.settings-empty {
  color: var(--ide-fg-secondary);
  font-size: var(--ide-font-size);
  text-align: center;
  padding-top: 40px;
}

.settings-footer {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  padding: 8px 12px;
  border-top: 1px solid var(--ide-border-light);
}

.settings-btn {
  padding: 4px 16px;
  border: 1px solid var(--ide-border);
  background: var(--ide-bg-panel);
  color: var(--ide-fg);
  cursor: pointer;
  font-size: var(--ide-font-size-small);
  border-radius: 2px;
}

.settings-btn:hover {
  background: var(--ide-bg-stripe-hover);
}

.settings-btn-ok {
  background: var(--ide-accent);
  color: #fff;
  border-color: var(--ide-accent);
}

.settings-btn-ok:hover {
  opacity: 0.9;
  background: var(--ide-accent);
}
</style>
