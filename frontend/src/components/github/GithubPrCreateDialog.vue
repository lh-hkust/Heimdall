<template>
  <el-dialog
    :model-value="modelValue"
    :title="t('github.createPull')"
    width="560px"
    data-testid="github-create-pull-dialog"
    @update:model-value="emit('update:modelValue', $event)"
  >
    <el-form label-width="110px">
      <el-form-item :label="t('github.createTitle')" required>
        <el-input v-model="title" data-testid="github-create-title" />
      </el-form-item>
      <el-form-item :label="t('github.createHead')">
        <el-select v-model="head" filterable style="width: 100%" data-testid="github-create-head">
          <el-option v-for="branch in branches" :key="branch.name" :label="branch.name" :value="branch.name" />
        </el-select>
      </el-form-item>
      <el-form-item :label="t('github.createBase')">
        <el-select v-model="base" filterable style="width: 100%" data-testid="github-create-base">
          <el-option v-for="branch in branches" :key="branch.name" :label="branch.name" :value="branch.name" />
        </el-select>
      </el-form-item>
      <el-form-item :label="t('github.createBody')">
        <el-input v-model="body" type="textarea" :rows="4" />
      </el-form-item>
      <el-form-item :label="t('github.createReviewers')">
        <el-input v-model="reviewers" placeholder="octocat, hubot" />
      </el-form-item>
      <el-form-item :label="t('github.createLabels')">
        <el-input v-model="labels" placeholder="bug, enhancement" />
      </el-form-item>
      <el-form-item :label="t('github.createAssignees')">
        <el-input v-model="assignees" placeholder="octocat" />
      </el-form-item>
      <el-form-item :label="t('github.createDraft')">
        <el-switch v-model="draft" />
      </el-form-item>
    </el-form>
    <template #footer>
      <el-button @click="emit('update:modelValue', false)">{{ t('common.cancel') }}</el-button>
      <el-button type="primary" :loading="saving" data-testid="github-create-submit" @click="submit">
        {{ t('github.createSubmit') }}
      </el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { computed, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { t } from '../../i18n/index.js'
import { handleError } from '../../api'
import { useGithubStore } from '../../stores/github'
import { useRepoStore } from '../../stores/repo'

const props = defineProps({
  modelValue: { type: Boolean, default: false },
  projectId: { type: String, required: true },
  defaultBase: { type: String, default: 'main' },
})
const emit = defineEmits(['update:modelValue', 'done'])

const store = useGithubStore()
const repo = useRepoStore()
const title = ref('')
const head = ref('')
const base = ref('')
const body = ref('')
const reviewers = ref('')
const labels = ref('')
const assignees = ref('')
const draft = ref(false)
const saving = ref(false)

const branches = computed(() => repo.branches || [])

watch(
  () => props.modelValue,
  (visible) => {
    if (!visible) return
    title.value = ''
    body.value = ''
    reviewers.value = ''
    labels.value = ''
    assignees.value = ''
    draft.value = false
    head.value = repo.current || branches.value[0]?.name || ''
    base.value = props.defaultBase || 'main'
  },
)

function splitList(value) {
  return String(value || '')
    .split(',')
    .map((item) => item.trim())
    .filter(Boolean)
}

async function submit() {
  if (!title.value.trim()) {
    ElMessage.warning(t('github.titleRequired'))
    return
  }
  if (!head.value || !base.value) {
    ElMessage.warning(t('github.branchRequired'))
    return
  }
  saving.value = true
  try {
    const pull = await store.createPull(props.projectId, {
      title: title.value.trim(),
      head: head.value,
      base: base.value,
      body: body.value || null,
      draft: draft.value,
      reviewers: splitList(reviewers.value),
      labels: splitList(labels.value),
      assignees: splitList(assignees.value),
    })
    ElMessage.success(t('github.createSuccess', { number: pull.number }))
    emit('done', pull)
    emit('update:modelValue', false)
  } catch (e) {
    ElMessage.error(handleError(e, t('github.createFailed')))
  } finally {
    saving.value = false
  }
}
</script>