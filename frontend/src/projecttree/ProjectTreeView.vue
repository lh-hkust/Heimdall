<template>
  <div class="project-tree" @contextmenu.prevent="onContextMenu">
    <!-- 面包屑/路径栏 -->
    <div class="pt-pathbar">
      <span class="pt-root-label">{{ projectName || 'Project' }}</span>
    </div>

    <!-- 树形视图（虚拟列表：占位 div 撑开总高度，visibleNodes 用 translateY 定位） -->
    <div class="pt-tree-container" ref="containerRef">
      <template v-if="visibleNodes.length">
        <!-- 总高度占位——撑开滚动条，让虚拟列表生效 -->
        <div class="pt-virtual-spacer" :style="{ height: containerHeight }"></div>
        <!-- 可视区域节点——绝对定位 + translateY 偏移到对应滚动位置 -->
        <div
          class="pt-virtual-viewport"
          :style="{ transform: 'translateY(' + viewportOffset + 'px)' }"
        >
          <div
            v-for="node in visibleNodes"
            :key="node.path"
            class="pt-node"
            :class="{ selected: selectedPath === node.path, dir: node.is_dir }"
            :style="{ paddingLeft: node.depth * 16 + 8 + 'px' }"
            @click="onNodeClick(node)"
            @contextmenu.prevent.stop="onNodeContextMenu($event, node)"
          >
            <span class="pt-arrow" v-if="node.is_dir">
              <ExpandIcon v-if="!expanded[node.path]" :size="12" />
              <CollapseIcon v-else :size="12" />
            </span>
            <span class="pt-arrow" v-else></span>
            <span class="pt-icon">
              <FolderIcon v-if="node.is_dir" :size="16" />
              <FileIcon v-else :size="16" />
            </span>
            <span class="pt-name" :class="gitStatusClass(node.git_status)">{{ node.name }}</span>
          </div>
        </div>
      </template>
      <div v-else class="pt-loading">加载中...</div>
    </div>

    <!-- 上下文菜单 -->
    <div
      v-if="ctxMenu.visible"
      class="pt-ctx-menu"
      :style="{ left: ctxMenu.x + 'px', top: ctxMenu.y + 'px' }"
    >
      <div class="pt-ctx-item" @click="onCtxAction('new-file')">新建文件</div>
      <div class="pt-ctx-item" @click="onCtxAction('new-dir')">新建目录</div>
      <div class="pt-ctx-sep"></div>
      <div class="pt-ctx-item" @click="onCtxAction('delete')">删除</div>
      <div class="pt-ctx-item" @click="onCtxAction('rename')">重命名</div>
      <div class="pt-ctx-sep"></div>
      <div class="pt-ctx-item" @click="onCtxAction('copy-path')">复制路径</div>
    </div>
  </div>
</template>

<script setup>
import { computed, inject, onMounted, onUnmounted, reactive, ref, watch } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { FolderIcon, FileIcon, ExpandIcon, CollapseIcon } from '../icons'
import { getProjectTree } from '../api'

const props = defineProps({
  projectId: { type: String, default: '' },
  projectName: { type: String, default: '' },
})
const emit = defineEmits(['select-file', 'delete-file', 'rename-file', 'create-file'])

// inject 项目树刷新键——App.vue 文件操作（delete/rename/create）成功后会递增此值，
// 触发项目树 refresh() 以反映最新文件系统状态
const projectTreeRefreshKey = inject('project-tree-refresh-key', ref(0))

const containerRef = ref(null)
const rootEntries = ref([])
const expanded = reactive({})
const childrenCache = reactive({})
const selectedPath = ref(null)
const loading = ref(false)
const scrollTop = ref(0)
const itemHeight = 22
const maxVisible = 200

const ctxMenu = reactive({ visible: false, x: 0, y: 0, node: null })

// 扁平化树为可见节点列表
const flatNodes = computed(() => {
  const result = []
  function addEntries(entries, depth) {
    for (const entry of entries) {
      result.push({ ...entry, depth })
      if (entry.is_dir && expanded[entry.path] && childrenCache[entry.path]) {
        addEntries(childrenCache[entry.path], depth + 1)
      }
    }
  }
  addEntries(rootEntries.value, 0)
  return result
})

// 虚拟列表：仅渲染可视区域 + 缓冲
const visibleNodes = computed(() => {
  const all = flatNodes.value
  if (all.length <= maxVisible) return all
  const start = Math.floor(scrollTop.value / itemHeight) - 20
  const end = start + maxVisible + 40
  return all.slice(Math.max(0, start), Math.min(all.length, end))
})

// 虚拟列表总高度——撑开滚动条
const containerHeight = computed(() => {
  return flatNodes.value.length * itemHeight + 'px'
})

// 可视区域节点在总列表中的偏移量——用于 translateY 定位
// 节点数 ≤ maxVisible 时不偏移（非虚拟模式，节点按常规流布局）
const viewportOffset = computed(() => {
  const all = flatNodes.value
  if (all.length <= maxVisible) return 0
  const start = Math.floor(scrollTop.value / itemHeight) - 20
  return Math.max(0, start) * itemHeight
})

function gitStatusClass(status) {
  if (!status || status === 'clean') return ''
  return 'pt-git-' + status
}

async function loadTree(path = '.') {
  if (!props.projectId) return
  loading.value = true
  try {
    const res = await getProjectTree(props.projectId, path)
    if (path === '.') {
      rootEntries.value = res.entries || []
    } else {
      childrenCache[path] = res.entries || []
    }
  } catch (e) {
    // GET 失败时给用户提示——避免空白树无反馈
    ElMessage.error('加载文件树失败')
  } finally {
    loading.value = false
  }
}

async function onNodeClick(node) {
  if (node.is_dir) {
    if (expanded[node.path]) {
      delete expanded[node.path]
    } else {
      expanded[node.path] = true
      if (!childrenCache[node.path]) {
        await loadTree(node.path)
      }
    }
  } else {
    selectedPath.value = node.path
    emit('select-file', node.path)
  }
}

function onScroll(e) {
  scrollTop.value = e.target.scrollTop
}

function onContextMenu(e) {
  // 空白处右键
  ctxMenu.visible = false
}

function onNodeContextMenu(e, node) {
  ctxMenu.visible = true
  ctxMenu.x = e.clientX
  ctxMenu.y = e.clientY
  ctxMenu.node = node
  selectedPath.value = node.path
}

function closeCtxMenu() {
  ctxMenu.visible = false
}

async function onCtxAction(action) {
  const node = ctxMenu.node
  ctxMenu.visible = false
  if (!node) return

  if (action === 'copy-path') {
    try {
      await navigator.clipboard.writeText(node.path)
      ElMessage.success('路径已复制')
    } catch {
      ElMessage.error('复制失败')
    }
  } else if (action === 'delete') {
    try {
      await ElMessageBox.confirm(`确认删除 ${node.name}？`, '删除', {
        type: 'warning',
        confirmButtonText: '删除',
        cancelButtonText: '取消',
      })
      emit('delete-file', node.path)
    } catch {
      // 取消
    }
  } else if (action === 'rename') {
    try {
      const { value } = await ElMessageBox.prompt('输入新名称', '重命名', {
        inputValue: node.name,
        confirmButtonText: '确定',
        cancelButtonText: '取消',
      })
      if (value && value !== node.name) {
        emit('rename-file', { oldPath: node.path, newName: value })
      }
    } catch {
      // 取消
    }
  } else if (action === 'new-file' || action === 'new-dir') {
    try {
      const { value } = await ElMessageBox.prompt(
        action === 'new-file' ? '输入文件名' : '输入目录名',
        action === 'new-file' ? '新建文件' : '新建目录',
        { confirmButtonText: '确定', cancelButtonText: '取消' }
      )
      if (value) {
        const basePath = node.is_dir ? node.path : node.path.split('/').slice(0, -1).join('/')
        const newPath = basePath ? basePath + '/' + value : value
        emit('create-file', { path: newPath, isDir: action === 'new-dir' })
      }
    } catch {
      // 取消
    }
  }
}

function refresh() {
  Object.keys(expanded).forEach((k) => delete expanded[k])
  Object.keys(childrenCache).forEach((k) => delete childrenCache[k])
  loadTree('.')
}

watch(() => props.projectId, () => {
  refresh()
})

// 监听 App.vue 的文件操作刷新键——delete/rename/create 成功后触发项目树刷新
watch(projectTreeRefreshKey, (newVal, oldVal) => {
  if (newVal !== oldVal && newVal > 0) {
    refresh()
  }
})

onMounted(() => {
  loadTree('.')
  document.addEventListener('click', closeCtxMenu)
  if (containerRef.value) {
    containerRef.value.addEventListener('scroll', onScroll)
  }
})

onUnmounted(() => {
  document.removeEventListener('click', closeCtxMenu)
  if (containerRef.value) {
    containerRef.value.removeEventListener('scroll', onScroll)
  }
})

defineExpose({ refresh })
</script>

<style scoped>
.project-tree {
  display: flex;
  flex-direction: column;
  height: 100%;
  background: var(--ide-bg-tree);
  overflow: hidden;
}

.pt-pathbar {
  display: flex;
  align-items: center;
  height: 24px;
  padding: 0 8px;
  border-bottom: 1px solid var(--ide-border-light);
  font-size: var(--ide-font-size-small);
  color: var(--ide-fg-secondary);
}

.pt-root-label {
  font-weight: 500;
  color: var(--ide-fg);
}

.pt-tree-container {
  flex: 1;
  overflow: auto;
  position: relative;
}

/* 虚拟列表总高度占位——绝对定位撑开滚动条 */
.pt-virtual-spacer {
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
  pointer-events: none;
}

/* 可视区域节点容器——绝对定位 + translateY 偏移到对应滚动位置 */
.pt-virtual-viewport {
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
  will-change: transform;
}

.pt-node {
  display: flex;
  align-items: center;
  height: 22px;
  cursor: pointer;
  white-space: nowrap;
  font-size: var(--ide-font-size);
  color: var(--ide-fg-tree);
}

.pt-node:hover {
  background: var(--ide-bg-tree-hover);
}

.pt-node.selected {
  background: var(--ide-bg-tree-selected);
  color: var(--ide-fg-tree-selected);
}

.pt-arrow {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 12px;
  margin-right: 2px;
  color: var(--ide-fg-secondary);
}

.pt-node.selected .pt-arrow {
  color: var(--ide-fg-tree-selected);
}

.pt-icon {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 16px;
  margin-right: 4px;
  color: var(--ide-fg-secondary);
  flex-shrink: 0;
}

.pt-node.selected .pt-icon {
  color: var(--ide-fg-tree-selected);
}

.pt-name {
  overflow: hidden;
  text-overflow: ellipsis;
}

.pt-git-staged {
  color: var(--ide-git-added);
}

.pt-git-unstaged {
  color: var(--ide-git-modified);
}

.pt-git-untracked,
.pt-git-untracked-dir {
  color: var(--ide-git-untracked);
}

.pt-git-conflicted {
  color: var(--ide-git-conflict);
  font-weight: 500;
}

.pt-loading {
  padding: 16px;
  text-align: center;
  color: var(--ide-fg-secondary);
  font-size: var(--ide-font-size-small);
}

.pt-ctx-menu {
  position: fixed;
  min-width: 160px;
  background: var(--ide-bg-menu);
  border: 1px solid var(--ide-border);
  box-shadow: var(--ide-shadow-menu);
  z-index: 10000;
  padding: 4px 0;
}

.pt-ctx-item {
  padding: 4px 16px;
  cursor: pointer;
  font-size: var(--ide-font-size);
  color: var(--ide-fg-menu);
}

.pt-ctx-item:hover {
  background: var(--ide-bg-menu-hover);
}

.pt-ctx-sep {
  height: 1px;
  background: var(--ide-border-light);
  margin: 4px 0;
}
</style>
