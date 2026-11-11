<template>
  <el-dialog
    :model-value="visible"
    :title="t('gitlab.createMrTitle')"
    width="600px"
    @update:model-value="$emit('update:visible', $event)"
  >
    <el-form label-width="100px" @submit.prevent="submit" data-testid="gitlab-create-mr-form">
      <el-form-item :label="t('gitlab.sourceBranch')">
        <el-select v-model="form.source_branch" filterable :placeholder="t('gitlab.selectBranch')" data-testid="gitlab-mr-source-branch">
          <el-option v-for="b in branches" :key="b.name" :label="b.name" :value="b.name" />
        </el-select>
      </el-form-item>
      <el-form-item :label="t('gitlab.targetBranch')">
        <el-select v-model="form.target_branch" filterable :placeholder="t('gitlab.selectBranch')" data-testid="gitlab-mr-target-branch">
          <el-option v-for="b in branches" :key="b.name" :label="b.name" :value="b.name" />
        </el-select>
      </el-form-item>
      <el-form-item :label="t('gitlab.mrTitle')">
        <el-input v-model="form.title" :placeholder="t('gitlab.mrTitlePlaceholder')" data-testid="gitlab-mr-title" />
      </el-form-item>
      <el-form-item :label="t('gitlab.mrDescription')">
        <el-input v-model="form.description" type="textarea" :rows="4" data-testid="gitlab-mr-description" />
      </el-form-item>
      <el-form-item :label="t('gitlab.mrLabels')">
        <el-input v-model="labelsInput" :placeholder="t('gitlab.mrLabelsPlaceholder')" data-testid="gitlab-mr-labels" />
      </el-form-item>
      <el-form-item :label="t('gitlab.mrAssignees')">
        <el-input v-model="assigneeInput" :placeholder="t('gitlab.mrAssigneesPlaceholder')" data-testid="gitlab-mr-assignees" />
      </el-form-item>
      <el-form-item :label="t('gitlab.mrReviewers')">
        <el-input v-model="reviewerInput" :placeholder="t('gitlab.mrReviewersPlaceholder')" data-testid="gitlab-mr-reviewers" />
      </el-form-item>
      <el-form-item :label="t('gitlab.mrMilestone')">
        <el-input v-model="milestoneInput" :placeholder="t('gitlab.mrMilestonePlaceholder')" data-testid="gitlab-mr-milestone" />
      </el-form-item>
      <el-form-item :label="t('gitlab.mrDraft')">
        <el-switch v-model="form.draft" data-testid="gitlab-mr-draft" />
      </el-form-item>
      <el-form-item>
        <el-button type="primary" :loading="loading" @click="submit" data-testid="gitlab-mr-submit">
          {{ t('gitlab.create') }}
        </el-button>
      </el-form-item>
    </el-form>
    <el-alert v-if="error" :title="error" type="error" :closable="false" show-icon />
  </el-dialog>
</template>

<script setup>
import { ref, reactive, watch } from 'vue'
import { t } from '../../i18n/index.js'
import { useGitlabStore } from '../../stores/gitlab'
import { gitlabBranches } from '../../api'

const props = defineProps({
  visible: Boolean,
  projectId: { type: String, required: true },
})
const emit = defineEmits(['update:visible', 'created'])

const store = useGitlabStore()

const branches = ref([])
const labelsInput = ref('')
const assigneeInput = ref('')
const reviewerInput = ref('')
const milestoneInput = ref('')
const loading = ref(false)
const error = ref('')
const form = reactive({
  source_branch: '',
  target_branch: '',
  title: '',
  description: '',
  draft: false,
})

async function loadBranches() {
  try {
    const data = await gitlabBranches(props.projectId, { page: 1, perPage: 100 })
    branches.value = data.items || []
    if (branches.value.length > 0 && !form.target_branch) {
      const def = branches.value.find((b) => b.default)
      form.target_branch = def ? def.name : branches.value[0].name
    }
  } catch (err) {
    error.value = err?.message || String(err)
  }
}

async function submit() {
  error.value = ''
  if (!form.title.trim()) {
    error.value = t('gitlab.titleRequired')
    return
  }
  if (!form.source_branch || !form.target_branch) {
    error.value = t('gitlab.branchRequired')
    return
  }
  loading.value = true
  try {
    const labels = labelsInput.value
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean)
    const assigneeIds = assigneeInput.value
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean)
      .map((s) => parseInt(s))
      .filter((n) => !isNaN(n))
    const reviewerIds = reviewerInput.value
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean)
      .map((s) => parseInt(s))
      .filter((n) => !isNaN(n))
    const milestoneId = milestoneInput.value
      ? parseInt(milestoneInput.value) || undefined
      : undefined
    const result = await store.createMr(props.projectId, {
      title: form.title.trim(),
      source_branch: form.source_branch,
      target_branch: form.target_branch,
      description: form.description || undefined,
      labels,
      assignee_ids: assigneeIds,
      reviewer_ids: reviewerIds,
      milestone_id: milestoneId,
      draft: form.draft,
    })
    emit('created', result)
  } catch (err) {
    error.value = err?.message || String(err)
  } finally {
    loading.value = false
  }
}

watch(
  () => props.visible,
  (v) => {
    if (v) {
      loadBranches()
    }
  },
)
</script>
