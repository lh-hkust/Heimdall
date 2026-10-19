<template>
  <el-dialog
    :model-value="modelValue"
    title="管理远程仓库"
    width="560px"
    @update:model-value="$emit('update:modelValue', $event)"
  >
    <!-- Add form -->
    <el-form label-width="80px" size="small">
      <el-form-item label="名称">
        <el-input v-model="newName" placeholder="如 origin" />
      </el-form-item>
      <el-form-item label="URL">
        <el-input v-model="newUrl" placeholder="https://... 或 git@..." />
      </el-form-item>
      <el-form-item>
        <el-button type="primary" :loading="adding" @click="doAdd">添加远程</el-button>
      </el-form-item>
    </el-form>

    <el-divider />

    <!-- Remote list -->
    <div v-if="!remotes.length" class="rm-empty">
      <el-empty description="未配置远程仓库" :image-size="40" />
    </div>
    <div v-else class="rm-list">
      <div v-for="r in remotes" :key="r.name" class="remote-item">
        <span class="rm-name">{{ r.name }}</span>
        <span class="rm-url" :title="r.url">{{ r.url }}</span>
        <el-dropdown trigger="click" size="small">
          <el-button size="small" text>⋯</el-button>
          <template #dropdown>
            <el-dropdown-menu>
              <el-dropdown-item @click="openRename(r)">重命名</el-dropdown-item>
              <el-dropdown-item @click="openSetUrl(r)">设置 URL</el-dropdown-item>
              <el-dropdown-item divided @click="doDelete(r)">删除</el-dropdown-item>
            </el-dropdown-menu>
          </template>
        </el-dropdown>
      </div>
    </div>

    <!-- Rename dialog -->
    <el-dialog v-model="renameVisible" title="重命名远程" width="400px" append-to-body>
      <el-form label-width="80px" size="small">
        <el-form-item label="新名称">
          <el-input v-model="renameTarget" placeholder="留空表示不修改" />
        </el-form-item>
        <el-form-item label="URL">
          <el-input v-model="renameUrl" placeholder="留空表示不修改" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="renameVisible = false">取消</el-button>
        <el-button type="primary" :loading="renaming" @click="doRename">保存</el-button>
      </template>
    </el-dialog>

    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">关闭</el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { ref, watch } from 'vue'
import { storeToRefs } from 'pinia'
import { ElMessage, ElMessageBox } from 'element-plus'
import { useRepoStore } from '../stores/repo'

const props = defineProps({ modelValue: Boolean })
const emit = defineEmits(['update:modelValue'])

const repo = useRepoStore()
const { remotes } = storeToRefs(repo)
const newName = ref('')
const newUrl = ref('')
const adding = ref(false)
const renaming = ref(false)
const renameVisible = ref(false)
const renameTarget = ref('')
const renameUrl = ref('')
let renameCurrent = ''

function validateName(name) {
  if (!name.trim()) return '名称不能为空'
  if (/\s/.test(name)) return '名称不能包含空白'
  if (name.includes('/')) return '名称不能包含 /'
  if (name.startsWith('-')) return '名称不能以 - 开头'
  return ''
}

async function doAdd() {
  const err = validateName(newName.value)
  if (err) { ElMessage.warning(err); return }
  if (!newUrl.value) { ElMessage.warning('请填写 URL'); return }
  adding.value = true
  try {
    await repo.doAddRemote(newName.value.trim(), newUrl.value.trim())
    ElMessage.success('远程添加成功')
    newName.value = ''
    newUrl.value = ''
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '添加失败')
  } finally {
    adding.value = false
  }
}

function openRename(r) {
  renameCurrent = r.name
  renameTarget.value = ''
  renameUrl.value = ''
  renameVisible.value = true
}

function openSetUrl(r) {
  renameCurrent = r.name
  renameTarget.value = r.name
  renameUrl.value = r.url
  renameVisible.value = true
}

async function doRename() {
  renaming.value = true
  try {
    await repo.doPatchRemote(
      renameCurrent,
      renameTarget.value || null,
      renameUrl.value || null,
    )
    ElMessage.success('已保存')
    renameVisible.value = false
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '保存失败')
  } finally {
    renaming.value = false
  }
}

async function doDelete(r) {
  try {
    await ElMessageBox.confirm(`确认删除远程 ${r.name}？`, '删除远程', {
      type: 'warning',
      confirmButtonText: '删除',
      cancelButtonText: '取消',
    })
    await repo.doRemoveRemote(r.name)
    ElMessage.success('远程已删除')
  } catch (e) {
    if (e === 'cancel' || e === 'close') return
    ElMessage.error(e?.response?.data?.error?.message || '删除失败')
  }
}

watch(() => props.modelValue, (v) => {
  if (v) repo.loadAll(repo.id)
})
</script>

<style scoped>
.rm-empty { padding: 8px 0; }
.rm-list { max-height: 40vh; overflow: auto; border: 1px solid var(--el-border-color-lighter); border-radius: 4px; }
.remote-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px;
  border-bottom: 1px solid var(--el-border-color-lighter);
}
.remote-item:last-child { border-bottom: none; }
.rm-name { font-family: monospace; font-weight: 600; flex-shrink: 0; }
.rm-url { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 12px; color: var(--el-text-color-secondary); }
</style>
