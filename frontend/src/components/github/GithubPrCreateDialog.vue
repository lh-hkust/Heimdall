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
    <el-alert
      v-if="previewError"
      type="error"
      :closable="false"
      :title="previewError"
      style="margin-bottom: 8px"
    />
    <div v-if="preview" class="gh-preview" data-testid="github-create-preview">
      <p class="gh-preview-summary">
        {{ t('github.compareSummary', { ahead: preview.ahead_by, behind: preview.behind_by, commits: preview.total_commits }) }}
      </p>
      <div v-if="!preview.files?.length" class="gh-empty">{{ t('github.filesEmpty') }}</div>
      <ul v-else class="gh-preview-files">
        <li v-for="file in preview.files" :key="file.filename">
          <span class="gh-file-name">{{ file.filename }}</span>
          <span class="gh-add">+{{ file.additions }}</span>
          <span class="gh-del">-{{ file.deletions }}</span>
        </li>
      </ul>
    </div>
    <template #footer>
      <el-button @click="emit('update:modelValue', false)">{{ t('common.cancel') }}</el-button>
      <el-button :loading="previewLoading" data-testid="github-create-preview-button" @click="previewChanges">
        {{ t('github.previewChanges') }}
      </el-button>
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
const previewLoading = ref(false)
const preview = ref(null)
const previewError = ref('')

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

/** 创建前变更预览（compare base...head）。 */
async function previewChanges() {
  if (!head.value || !base.value) {
    ElMessage.warning(t('github.branchRequired'))
    return
  }
  previewLoading.value = true
  previewError.value = ''
  try {
    preview.value = await store.compareBranches(props.projectId, base.value, head.value)
  } catch (e) {
    preview.value = null
    previewError.value = handleError(e, t('github.previewFailed'))
  } finally {
    previewLoading.value = false
  }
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

<style scoped>
.gh-preview {
  border-top: 1px solid var(--el-border-color-lighter);
  padding-top: 8px;
  font-size: 12px;
}
.gh-preview-summary {
  color: var(--el-text-color-secondary);
  margin: 0 0 6px;
}
.gh-preview-files {
  list-style: none;
  margin: 0;
  padding: 0;
  max-height: 180px;
  overflow: auto;
}
.gh-preview-files li {
  display: flex;
  gap: 8px;
}
.gh-file-name {
  flex: 1;
  font-family: monospace;
}
.gh-add {
  color: #2da44e;
}
.gh-del {
  color: #cf222e;
}
.gh-empty {
  color: var(--el-text-color-secondary);
}
</style>