<template>
  <el-dialog
    :model-value="modelValue"
    title="管理 .gitignore"
    width="640px"
    @update:model-value="$emit('update:modelValue', $event)"
  >
    <el-input
      v-model="content"
      type="textarea"
      :rows="14"
      class="gi-editor"
      placeholder="# 每行一条忽略规则"
    />
    <el-divider />
    <div class="gi-append-row">
      <el-input
        v-model="newRule"
        size="small"
        placeholder="追加规则，如 *.log"
        @keyup.enter="doAppend"
      />
      <el-button size="small" :loading="appending" @click="doAppend">追加规则</el-button>
    </div>

    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">取消</el-button>
      <el-button type="primary" :loading="saving" @click="doSave">保存</el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { ref, watch } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { useRepoStore } from '../stores/repo'

const props = defineProps({ modelValue: Boolean })
const emit = defineEmits(['update:modelValue'])

const repo = useRepoStore()
const content = ref('')
const newRule = ref('')
const saving = ref(false)
const appending = ref(false)

async function load() {
  try {
    const resp = await repo.loadGitignore()
    content.value = resp.content || ''
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '读取 .gitignore 失败')
  }
}

async function doSave() {
  try {
    await ElMessageBox.confirm('将覆盖 .gitignore 现有内容，确认保存？', '保存 .gitignore', {
      type: 'warning',
      confirmButtonText: '保存',
      cancelButtonText: '取消',
    })
  } catch { return }
  saving.value = true
  try {
    await repo.doPutGitignore(content.value)
    ElMessage.success('已保存')
    emit('update:modelValue', false)
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '保存失败')
  } finally {
    saving.value = false
  }
}

async function doAppend() {
  if (!newRule.value.trim()) return
  appending.value = true
  try {
    await repo.doAddGitignoreRules([newRule.value.trim()])
    ElMessage.success('规则已追加')
    newRule.value = ''
    await load()
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '追加失败')
  } finally {
    appending.value = false
  }
}

watch(() => props.modelValue, (v) => {
  if (v) load()
})
</script>

<style scoped>
.gi-editor :deep(textarea) {
  font-family: monospace;
  font-size: 13px;
  line-height: 1.5;
}
.gi-append-row {
  display: flex;
  gap: 8px;
}
</style>
