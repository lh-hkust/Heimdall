<template>
  <div class="ide-statusbar">
    <div class="ide-status-left">
      <span v-if="projectName" class="ide-status-item">{{ projectName }}</span>
      <span v-if="branch" class="ide-status-item ide-status-branch">
        <GitBranchIcon :size="12" /> {{ branch }}
      </span>
      <span v-if="gitStatus" class="ide-status-item" :class="statusClass">{{ gitStatus }}</span>
    </div>
    <div class="ide-status-right">
      <span class="ide-status-item">UTF-8</span>
      <span class="ide-status-item">LF</span>
    </div>
  </div>
</template>

<script setup>
import { computed } from 'vue'
import { GitBranchIcon } from '../icons'

const props = defineProps({
  projectName: { type: String, default: '' },
  branch: { type: String, default: '' },
  gitStatus: { type: String, default: '' },
})

const statusClass = computed(() => {
  if (!props.gitStatus) return ''
  if (props.gitStatus.includes('冲突')) return 'ide-status-conflict'
  if (props.gitStatus.includes('变更')) return 'ide-status-modified'
  return 'ide-status-clean'
})
</script>

<style scoped>
.ide-statusbar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  height: var(--ide-statusbar-height);
  background: var(--ide-bg-statusbar);
  border-top: 1px solid var(--ide-border);
  padding: 0 8px;
  font-size: var(--ide-font-size-statusbar);
  color: var(--ide-fg-statusbar);
  user-select: none;
}

.ide-status-left,
.ide-status-right {
  display: flex;
  align-items: center;
  gap: 12px;
}

.ide-status-item {
  display: flex;
  align-items: center;
  gap: 4px;
  white-space: nowrap;
}

.ide-status-branch {
  color: var(--ide-fg-link);
}

.ide-status-clean {
  color: var(--ide-git-added);
}

.ide-status-modified {
  color: var(--ide-git-modified);
}

.ide-status-conflict {
  color: var(--ide-git-conflict);
}
</style>
