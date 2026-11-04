<template>
  <el-dialog :model-value="modelValue" title="克隆远程仓库" width="520px" @update:model-value="$emit('update:modelValue', $event)">
    <el-form label-width="90px">
      <el-form-item label="仓库 URL" required>
        <el-input v-model="url" placeholder="https://github.com/user/repo.git 或 file:///..." />
      </el-form-item>
      <el-form-item label="目标路径" required>
        <el-input v-model="path" placeholder="D:/projects/my-repo" />
      </el-form-item>
    </el-form>
    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">取消</el-button>
      <el-button type="primary" :loading="cloning" @click="doClone">克隆</el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { ref } from 'vue'
import { ElMessage } from 'element-plus'
import { cloneRepo, reportError } from '../api'
import { t } from '../i18n/index.js'
import { useProjectStore } from '../stores/project'

const props = defineProps({ modelValue: Boolean })
const emit = defineEmits(['update:modelValue', 'done'])

const url = ref('')
const path = ref('')
const cloning = ref(false)
const projectStore = useProjectStore()

async function doClone() {
  if (!url.value || !path.value) {
    ElMessage.warning('请填写 URL 和目标路径')
    return
  }
  cloning.value = true
  try {
    const result = await cloneRepo(url.value, path.value)
    ElMessage.success('克隆完成')
    await projectStore.loadProjects()
    const project = await projectStore.open(path.value)
    emit('update:modelValue', false)
    emit('done', project)
  } catch (e) {
    reportError(e, t('repo.clone.failed'))
  } finally {
    cloning.value = false
  }
}
</script>
