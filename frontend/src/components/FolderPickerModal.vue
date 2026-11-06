<template>
  <el-dialog :model-value="modelValue" title="打开项目" width="620px" @update:model-value="$emit('update:modelValue', $event)" @open="init">
    <div class="picker">
      <div class="toolbar">
        <el-select v-if="drives.length > 1" v-model="currentDrive" size="small" style="width: 90px" data-testid="folder-drives" @change="goDrive">
          <el-option v-for="d in drives" :key="d" :label="d" :value="d" />
        </el-select>
        <el-button size="small" @click="goUp"><el-icon><ArrowUp /></el-icon> 上一级</el-button>
        <el-input
          :model-value="currentPath"
          size="small"
          placeholder="当前路径"
          @input="onPathInput"
        />
        <el-button size="small" type="primary" @click="confirmPath">确认</el-button>
      </div>
      <div class="crumbs">
        <el-breadcrumb separator="/">
          <el-breadcrumb-item v-for="(crumb, i) in crumbs" :key="i">
            <a href="#" @click.prevent="goCrumb(i)">{{ crumb.label }}</a>
          </el-breadcrumb-item>
        </el-breadcrumb>
      </div>
      <el-input v-model="filter" size="small" placeholder="搜索目录..." clearable style="margin: 8px 0" />
      <el-alert
        v-if="loadError"
        type="error"
        show-icon
        :closable="false"
        class="picker-error"
        data-testid="folder-picker-error"
        :title="loadError"
      />
      <el-scrollbar height="320px" v-loading="loading">
        <el-table
          :data="filteredEntries"
          size="small"
          highlight-current-row
          data-testid="folder-entries"
          @row-dblclick="enterDir"
        >
          <el-table-column label="名称">
            <template #default="{ row }">
              <span :class="{ 'is-dir': row.is_dir }"><el-icon v-if="row.is_dir"><Folder /></el-icon> {{ row.name }}</span>
            </template>
          </el-table-column>
          <el-table-column label="操作" width="100">
            <template #default="{ row }">
              <el-button v-if="row.is_dir" size="small" @click="enterDir(row)">进入</el-button>
            </template>
          </el-table-column>
        </el-table>
      </el-scrollbar>
      <div class="footer-hint">双击目录进入；确认后检查是否为 Git 仓库</div>
    </div>
  </el-dialog>
</template>

<script setup>
import { computed, onMounted, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { ArrowUp, Folder } from '@element-plus/icons-vue'
import { browseDir, listDrives } from '../api'

const props = defineProps({ modelValue: Boolean })
const emit = defineEmits(['update:modelValue', 'select'])

const currentPath = ref('')
const currentDrive = ref('')
const drives = ref([])
const entries = ref([])
const filter = ref('')
// R4 P0-2：懒挂载（v-if）下 @open 不再触发；必须 onMounted 初始化，并显式暴露加载/错误态。
const loading = ref(false)
const loadError = ref('')
let initialized = false

const crumbs = computed(() => {
  // Build breadcrumb from path (Windows: C:\Users\foo → [C:\, Users, foo])
  const p = currentPath.value.replace(/[\\/]+$/, '')
  const parts = p.split(/[\\/]/)
  const result = []
  let acc = ''
  parts.forEach((part, i) => {
    if (part === '') return
    if (/^[A-Za-z]:$/.test(part)) {
      acc = part + '\\'
      result.push({ label: acc, fullPath: acc })
    } else {
      acc = acc ? acc + '\\' + part : part
      result.push({ label: part, fullPath: acc })
    }
  })
  return result
})

const filteredEntries = computed(() => {
  if (!filter.value) return entries.value
  const f = filter.value.toLowerCase()
  return entries.value.filter((e) => e.name.toLowerCase().includes(f))
})

async function init() {
  if (loading.value) return
  if (initialized && !loadError.value) {
    if (currentPath.value) await load(currentPath.value)
    return
  }
  loading.value = true
  loadError.value = ''
  try {
    drives.value = await listDrives()
    currentDrive.value = drives.value[0] || 'C:/'
    await load(currentDrive.value)
    initialized = true
  } catch (e) {
    loadError.value = e?.heimdall?.message || e?.response?.data?.error?.message || '无法获取驱动器列表'
    ElMessage.error(loadError.value)
  } finally {
    loading.value = false
  }
}

onMounted(init)

async function load(path) {
  try {
    const res = await browseDir(path)
    currentPath.value = res.path
    entries.value = res.entries || []
    loadError.value = ''
  } catch (e) {
    loadError.value = e?.heimdall?.message || e?.response?.data?.error?.message || '无法浏览该目录'
    ElMessage.error(loadError.value)
  }
}

function enterDir(row) {
  load(row.path)
}

function goUp() {
  const parts = currentPath.value.replace(/[\\/]+$/, '').split(/[\\/]/)
  parts.pop()
  if (parts.length === 0) return
  load(parts.join('\\'))
}

function goDrive() {
  load(currentDrive.value)
}

function goCrumb(index) {
  const target = crumbs.value[index]?.fullPath
  if (target) load(target)
}

async function confirmPath() {
  if (!currentPath.value) {
    ElMessage.warning('请先选择路径')
    return
  }
  // Always emit the raw path; the parent decides open/init behavior.
  emit('select', currentPath.value)
  emit('update:modelValue', false)
}

// Element Plus el-input @input emits the new string value (not a DOM event).
// Synchronously track it so confirmPath reads the latest typed path even when
// Playwright fill() triggers an input event that Vue would otherwise flush async.
function onPathInput(value) {
  currentPath.value = value
}
</script>

<style scoped>
.toolbar { display: flex; gap: 8px; align-items: center; margin-bottom: 8px; }
.crumbs { margin-bottom: 4px; }
.footer-hint { color: var(--el-text-color-secondary); font-size: 12px; margin-top: 8px; }
.is-dir { font-weight: 500; }

.picker-error { margin-bottom: 8px; }
</style>
