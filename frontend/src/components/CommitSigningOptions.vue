<!--
  Copyright (c) 2026 Heimdall Project.
  SPDX-License-Identifier: MIT
-->
<template>
  <!--
    3.5.3 审查 M-01：签名选项（开关 + 本次覆盖 key + 当前配置提示）的唯一实现。
    CommitEditor（工具窗/编辑器区）与 ModalCommitDialog 共用，避免两套签名 UI 漂移。
    `display: contents` 让本组件不产生额外盒模型，子元素直接参与父级 flex 布局
    （与抽取前 CommitEditor 的视觉完全一致）。
  -->
  <div class="commit-signing-options">
    <el-checkbox
      :model-value="sign"
      size="small"
      :disabled="disabled"
      :data-testid="testId"
      @change="(val) => emit('update:sign', !!val)"
    >
      {{ signLabel }}
    </el-checkbox>
    <div v-if="sign" class="signing-box">
      <el-input
        :model-value="signingKey"
        size="small"
        clearable
        :data-testid="keyTestId"
        placeholder="可选：本次提交覆盖 user.signingkey（不修改配置）"
        @update:model-value="(val) => emit('update:signingKey', val)"
      />
      <div class="signing-hint" :data-testid="hintTestId">
        <template v-if="signingConfig && !signingConfig.configured">
          <el-tag size="small" type="warning">未配置签名</el-tag>
          <span class="signing-text">
            git config user.signingkey &lt;key&gt;
            <template v-if="signingFormat === 'ssh'">；SSH 签名还需 git config gpg.format ssh</template>
          </span>
        </template>
        <template v-else-if="signingConfig">
          <el-tag size="small" type="success">{{ signingFormat }}</el-tag>
          <span class="signing-text">{{ signingConfig.key || '（使用默认 key）' }}</span>
        </template>
        <!-- 配置尚未读取到（加载中/接口失败）：给出可预期说明，避免输入框无上下文 -->
        <template v-else>
          <el-tag size="small" type="info">签名配置未知</el-tag>
          <span class="signing-text">提交时由后端校验 user.signingkey / gpg.format</span>
        </template>
      </div>
    </div>
  </div>
</template>

<script setup>
import { computed } from 'vue'

const props = defineProps({
  sign: { type: Boolean, default: false },
  signingKey: { type: String, default: '' },
  /** `GET /repos/:id/signing-config` 的快照：{ configured, format, key, config_hint } */
  signingConfig: { type: Object, default: null },
  disabled: { type: Boolean, default: false },
  /** 测试 id 可按调用方区分（同一页面可能同时存在多个提交编辑器/模态框）。 */
  testId: { type: String, default: 'commit-sign' },
  keyTestId: { type: String, default: 'commit-signing-key' },
  hintTestId: { type: String, default: 'commit-signing-hint' },
})
const emit = defineEmits(['update:sign', 'update:signingKey'])

const signingFormat = computed(() => props.signingConfig?.format || 'openpgp')
const signLabel = computed(() => (
  signingFormat.value === 'ssh' ? 'SSH 签名（-S）' : 'GPG 签名（-S）'
))
</script>

<style scoped>
.commit-signing-options {
  display: contents;
}

.signing-box {
  margin-top: 6px;
}

.signing-hint {
  margin-top: 4px;
  display: flex;
  gap: 6px;
  align-items: center;
}

.signing-text {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  word-break: break-all;
}
</style>