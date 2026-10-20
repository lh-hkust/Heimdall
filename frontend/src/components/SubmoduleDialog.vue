<template>
  <el-dialog
    :model-value="modelValue"
    title="子模块管理"
    width="560px"
    @update:model-value="$emit('update:modelValue', $event)"
  >
    <!-- Add form -->
    <el-form label-width="90px" size="small">
      <el-form-item label="仓库 URL">
        <el-input v-model="newUrl" placeholder="如 file:///D:/sub.git" />
        <div v-if="newUrl && newUrl.includes('ext::')" class="url-warn">该协议不被允许</div>
      </el-form-item>
      <el-form-item label="子模块路径">
        <el-input v-model="newPath" placeholder="相对路径，如 libs/mylib（不允许 ../ 与 / 开头）" />
      </el-form-item>
      <el-form-item>
        <el-button type="primary" :loading="adding" @click="doAdd">添加子模块</el-button>
        <el-button :loading="updating" @click="doUpdate">更新全部（含未初始化）</el-button>
      </el-form-item>
    </el-form>

    <el-divider />

    <!-- Submodule list -->
    <div v-if="!submodules.length" class="sm-empty">
      <el-empty description="仓库未配置子模块" :image-size="40" />
    </div>
    <div v-else class="sm-list">
      <div v-for="sm in submodules" :key="sm.path" class="submodule-item">
        <div class="sm-main-row">
          <span class="sm-path">{{ sm.path }}</span>
          <el-tag :type="statusType(sm.status)" size="small">{{ statusLabel(sm.status) }}</el-tag>
        </div>
        <div class="sm-sub-row">
          <span class="sm-url" :title="sm.url">{{ sm.url || '—' }}</span>
          <span class="sm-head">{{ sm.head ? sm.head.slice(0, 7) : '' }}</span>
        </div>
      </div>
    </div>

    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">关闭</el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { ref, watch } from 'vue'
import { storeToRefs } from 'pinia'
import { ElMessage } from 'element-plus'
import { useRepoStore } from '../stores/repo'

const props = defineProps({ modelValue: Boolean })
const emit = defineEmits(['update:modelValue'])

const repo = useRepoStore()
const { submodules } = storeToRefs(repo)
const newUrl = ref('')
const newPath = ref('')
const adding = ref(false)
const updating = ref(false)

function statusLabel(s) {
  return { normal: '正常', uninitialized: '未初始化', 'out-of-date': '检出不同提交', conflict: '冲突' }[s] || s
}
function statusType(s) {
  return { normal: 'success', uninitialized: 'info', 'out-of-date': 'warning', conflict: 'danger' }[s] || 'info'
}

async function doAdd() {
  if (!newUrl.value || !newPath.value) {
    ElMessage.warning('请填写 URL 与路径')
    return
  }
  if (newPath.value.includes('..') || newPath.value.startsWith('/')) {
    ElMessage.warning('路径需为仓库内相对路径，不允许 ../ 与 / 开头')
    return
  }
  adding.value = true
  try {
    await repo.doAddSubmodule(newUrl.value, newPath.value)
    ElMessage.success('子模块添加成功')
    newUrl.value = ''
    newPath.value = ''
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '添加失败')
  } finally {
    adding.value = false
  }
}

async function doUpdate() {
  updating.value = true
  try {
    await repo.doUpdateSubmodules()
    ElMessage.success('子模块更新完成')
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '更新失败')
  } finally {
    updating.value = false
  }
}

watch(() => props.modelValue, (v) => {
  if (v) repo.loadSubmodules()
})
</script>

<style scoped>
.sm-empty { padding: 8px 0; }
.sm-list { max-height: 40vh; overflow: auto; border: 1px solid var(--el-border-color-lighter); border-radius: 4px; }
.submodule-item { padding: 8px; border-bottom: 1px solid var(--el-border-color-lighter); }
.submodule-item:last-child { border-bottom: none; }
.sm-main-row { display: flex; align-items: center; gap: 8px; }
.sm-path { font-family: monospace; font-size: 13px; flex: 1; }
.sm-sub-row {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 4px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.sm-url { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.sm-head { font-family: monospace; }
.url-warn { color: var(--el-color-danger); font-size: 12px; }
</style>
