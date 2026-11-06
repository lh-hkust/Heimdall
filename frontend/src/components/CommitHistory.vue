<template>
  <div class="commit-history">
    <!-- Search row -->
    <div class="search-row">
      <el-input
        v-model="query"
        size="small"
        clearable
        :prefix-icon="Search"
        placeholder="搜索提交（消息≥3字符 / hash≥7）"
        :loading="searching"
        class="search-input"
        @input="onSearchInput"
      />
      <el-select v-model="searchType" size="small" style="width: 90px" @change="onSearchInput">
        <el-option label="消息" value="message" />
        <el-option label="作者" value="author" />
        <el-option label="hash" value="hash" />
      </el-select>
    </div>

    <!-- Search result header -->
    <div v-if="searchActive" class="search-header">
      <span class="search-count">搜索结果 ({{ displayList.length }})</span>
      <el-button size="small" text type="primary" @click="clearSearch">清空搜索</el-button>
    </div>

    <!-- Commit rows -->
    <div
      v-for="c in displayList"
      :key="c.hash"
      class="commit-row"
      :data-hash="c.hash"
      @click="$emit('select', c)"
      @contextmenu.prevent="openMenu($event, c)"
    >
      <span class="hash">{{ c.short_hash }}</span>
      <!-- eslint-disable-next-line vue/no-v-html -- highlight() 已做 HTML 转义 -->
      <span class="msg" v-html="highlight(c.message)"></span>
      <span class="meta">{{ c.author }} · {{ c.relative_date }}</span>
      <span v-if="isMerge(c)" class="merge-badge">merge</span>
      <span class="row-actions">
        <el-dropdown trigger="click" size="small" @command="(cmd) => onRowCommand(cmd, c)">
          <el-button size="small" text>⋯</el-button>
          <template #dropdown>
            <el-dropdown-menu>
              <el-dropdown-item :disabled="busy || isMerge(c)" command="cherry-pick">Cherry-pick</el-dropdown-item>
              <el-dropdown-item :disabled="busy || isMerge(c)" command="revert">Revert</el-dropdown-item>
            </el-dropdown-menu>
          </template>
        </el-dropdown>
      </span>
    </div>

    <!-- Context menu -->
    <div
      v-if="menuVisible"
      class="ctx-menu"
      :style="{ left: menuPos.x + 'px', top: menuPos.y + 'px' }"
    >
      <div
        class="ctx-item"
        :class="{ disabled: busy || isMerge(menuCommit) }"
        @click="onRowCommand('cherry-pick', menuCommit)"
      >
Cherry-pick
</div>
      <div
        class="ctx-item"
        :class="{ disabled: busy || isMerge(menuCommit) }"
        @click="onRowCommand('revert', menuCommit)"
      >
        Revert
      </div>
      <div class="ctx-item" @click="onRowCommand('detail', menuCommit)">查看详情</div>
    </div>

    <div v-if="hasMore && !searchActive" class="more">
      <el-button size="small" text @click="$emit('load-more')">加载更多</el-button>
    </div>
    <div v-if="searchActive && searchHasMore" class="more">
      <el-button size="small" text :loading="searching" @click="loadMoreSearch">加载更多</el-button>
    </div>
    <el-empty
      v-if="!displayList.length"
      :description="searchActive ? '无匹配提交' : '暂无提交'"
      :image-size="40"
    />
  </div>
</template>

<script setup>
import { ref, computed, watch, onMounted, onBeforeUnmount } from 'vue'
import { Search } from '@element-plus/icons-vue'
import { ElMessage } from 'element-plus'
import { useRepoStore } from '../stores/repo'

const props = defineProps({
  commits: { type: Array, default: () => [] },
  hasMore: { type: Boolean, default: false },
  busy: { type: Boolean, default: false },
})
const emit = defineEmits(['load-more', 'select', 'cherry-pick', 'revert'])

const repo = useRepoStore()
const query = ref('')
const searchType = ref('message')
const searchActive = ref(false)
const searching = ref(false)
const menuVisible = ref(false)
const menuPos = ref({ x: 0, y: 0 })
const menuCommit = ref(null)

let debounceTimer = null
let seq = 0

const displayList = computed(() => {
  return searchActive.value ? repo.searchResults : props.commits
})
const searchHasMore = computed(() => repo.searchHasMore)

function isMerge(c) {
  return c?.parents?.length > 1
}

function minLen() {
  return searchType.value === 'hash' ? 7 : 3
}

function onSearchInput() {
  clearTimeout(debounceTimer)
  const q = query.value.trim()
  const min = minLen()
  if (q.length < min) {
    if (searchActive.value) clearSearch()
    return
  }
  debounceTimer = setTimeout(() => doSearch(1, false), 300)
}

async function doSearch(page, append) {
  searching.value = true
  const mySeq = ++seq
  try {
    await repo.doSearch(query.value.trim(), searchType.value, page, 50, append)
    if (mySeq !== seq) return // stale response
    searchActive.value = true
  } catch (e) {
    if (mySeq !== seq) return
    searchActive.value = true
    const msg = e?.response?.data?.error?.message || e?.message || '搜索失败'
    ElMessage.error(msg)
  } finally {
    if (mySeq === seq) searching.value = false
  }
}

async function loadMoreSearch() {
  await doSearch(repo.searchPage + 1, true)
}

function clearSearch() {
  seq++
  query.value = ''
  searchActive.value = false
  repo.searchResults = []
  repo.searchHasMore = false
}

function openMenu(e, c) {
  menuCommit.value = c
  menuPos.value = { x: e.clientX, y: e.clientY }
  menuVisible.value = true
}

function closeMenu() {
  menuVisible.value = false
}

function onRowCommand(cmd, c) {
  menuVisible.value = false
  // Guard: cherry-pick/revert are disabled for merge commits and while busy.
  if (cmd === 'cherry-pick') {
    if (!props.busy && !isMerge(c)) emit('cherry-pick', c)
  } else if (cmd === 'revert') {
    if (!props.busy && !isMerge(c)) emit('revert', c)
  } else if (cmd === 'detail') {
    emit('select', c)
  }
}

function highlight(text) {
  if (!searchActive.value || !query.value.trim()) return text
  const q = query.value.trim()
  const esc = q.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  return text.replace(new RegExp(`(${esc})`, 'gi'), '<mark>$1</mark>')
}

watch(() => props.commits, () => {
  // When not searching, ensure we show the latest history.
  if (!searchActive.value) repo.searchResults = []
})

onMounted(() => document.addEventListener('click', closeMenu))
onBeforeUnmount(() => {
  document.removeEventListener('click', closeMenu)
  clearTimeout(debounceTimer)
})
</script>

<style scoped>
.search-row { display: flex; gap: 6px; margin-bottom: 8px; }
.search-header { display: flex; align-items: center; justify-content: space-between; margin-bottom: 4px; font-size: 12px; color: var(--el-text-color-secondary); }
.commit-row { display: flex; gap: 8px; padding: 6px 8px; border-bottom: 1px solid var(--el-border-color-lighter); align-items: baseline; position: relative; }
.commit-row:hover { background: var(--el-fill-color-light); }
.hash { font-family: monospace; color: var(--el-color-primary); flex-shrink: 0; }
.msg { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.msg :deep(mark) { background: var(--el-color-primary-light-5); color: inherit; }
.meta { color: var(--el-text-color-secondary); font-size: 12px; flex-shrink: 0; }
.merge-badge { font-size: 10px; color: var(--el-color-warning); border: 1px solid var(--el-color-warning); border-radius: 2px; padding: 0 3px; flex-shrink: 0; }
.row-actions { flex-shrink: 0; }
.more { text-align: center; padding: 4px; }
.ctx-menu {
  position: fixed;
  z-index: 3000;
  background: var(--el-bg-color-overlay);
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 4px;
  box-shadow: var(--el-box-shadow-light);
  padding: 4px 0;
  min-width: 120px;
}
.ctx-item { padding: 6px 12px; font-size: 13px; cursor: pointer; }
.ctx-item:hover { background: var(--el-fill-color-light); }
.ctx-item.disabled { color: var(--el-text-color-disabled); cursor: not-allowed; }
</style>
