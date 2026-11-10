<template>
  <el-dialog
    :model-value="visible"
    :title="t('gitlab.shareProjectTitle')"
    width="500px"
    @update:model-value="$emit('update:visible', $event)"
  >
    <el-form label-width="100px" @submit.prevent="submit" data-testid="gitlab-share-form">
      <el-form-item :label="t('gitlab.repoName')">
        <el-input v-model="form.name" :placeholder="t('gitlab.repoNamePlaceholder')" data-testid="gitlab-share-name" />
      </el-form-item>
      <el-form-item :label="t('gitlab.visibility')">
        <el-radio-group v-model="form.visibility" data-testid="gitlab-share-visibility">
          <el-radio value="private">Private</el-radio>
          <el-radio value="internal">Internal</el-radio>
          <el-radio value="public">Public</el-radio>
        </el-radio-group>
      </el-form-item>
      <el-form-item :label="t('gitlab.description')">
        <el-input v-model="form.description" type="textarea" :rows="3" data-testid="gitlab-share-description" />
      </el-form-item>
      <el-form-item :label="t('gitlab.autoPush')">
        <el-switch v-model="form.push" data-testid="gitlab-share-push" />
      </el-form-item>
      <el-form-item>
        <el-button type="primary" :loading="loading" @click="submit" data-testid="gitlab-share-submit">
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
import { gitlabShareProject } from '../../api'

const props = defineProps({
  visible: Boolean,
  projectId: { type: String, required: true },
})
const emit = defineEmits(['update:visible', 'shared'])

const loading = ref(false)
const error = ref('')
const form = reactive({
  name: '',
  visibility: 'private',
  description: '',
  push: true,
})

async function submit() {
  error.value = ''
  if (!form.name.trim()) {
    error.value = t('gitlab.repoNameRequired')
    return
  }
  loading.value = true
  try {
    const result = await gitlabShareProject(props.projectId, {
      name: form.name.trim(),
      visibility: form.visibility,
      description: form.description || undefined,
      push: form.push,
    })
    emit('shared', result)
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
      form.name = ''
      form.visibility = 'private'
      form.description = ''
      form.push = true
      error.value = ''
    }
  },
)
</script>
