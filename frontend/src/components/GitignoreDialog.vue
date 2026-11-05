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
      <el-select v-model="target" size="small" style="width: 210px">
        <el-option label="项目根 .gitignore" value="root" />
        <el-option label=".git/info/exclude" value="info-exclude" />
        <el-option label="子目录（下方填写）" value="subdir" />
      </el-select>
      <el-input
        v-if="target === 'subdir'"
        v-model="subdir"
        size="small"
        placeholder="src/foo"
        style="width: 140px"
      />
      <el-button size="small" :loading="appending" @click="doAppend">追加规则</el-button>
    </div>
    <div class="gi-check-row">
      <el-input
        v-model="checkPath"
        size="small"
        placeholder="检查文件是否被忽略，如 dist/app.js"
        @keyup.enter="doCheck"
      />
      <el-button size="small" :loading="checking" @click="doCheck">检查 ignore</el-button>
      <span v-if="checkResult" class="gi-check-result">{{ checkResult }}</span>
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
const target = ref('root')
const subdir = ref('')
const checkPath = ref('')
const checking = ref(false)
const checkResult = ref('')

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
    const addTarget = target.value === 'subdir' ? subdir.value.trim() : target.value
    if (target.value === 'subdir' && !addTarget) {
      ElMessage.warning('请填写子目录')
      appending.value = false
      return
    }
    await repo.doAddGitignoreRules([newRule.value.trim()], addTarget || 'root')
    ElMessage.success('规则已追加')
    newRule.value = ''
    await load()
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '追加失败')
  } finally {
    appending.value = false
  }
}

async function doCheck() {
  const p = checkPath.value.trim()
  if (!p) return
  checking.value = true
  try {
    const { checkIgnore } = await import('../api')
    const rows = await checkIgnore(repo.id, [p])
    const row = rows && rows[0]
    checkResult.value = row?.ignored
      ? `已忽略（${row.source || ''}:${row.line || ''} ${row.pattern || ''}）`
      : '未被忽略'
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '检查失败')
  } finally {
    checking.value = false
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
.gi-check-row {
  display: flex;
  gap: 8px;
  margin-top: 8px;
  align-items: center;
}
.gi-check-result {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
</style>
