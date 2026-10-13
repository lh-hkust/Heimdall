<template>
  <div class="settings">
    <el-page-header @back="$router.push('/')" content="设置" style="margin-bottom: 20px" />
    <el-card>
      <el-form label-width="140px">
        <el-form-item label="主题">
          <el-switch :model-value="ui.theme === 'dark'" @change="ui.toggleTheme" />
          <span style="margin-left: 8px">{{ ui.theme === 'dark' ? '暗色' : '亮色' }}</span>
        </el-form-item>
        <el-form-item label="后端服务">
          <el-tag type="success">运行中</el-tag>
        </el-form-item>
        <el-form-item label="凭证状态">
          <el-tag v-if="remote.credentials?.configured" type="success">已配置</el-tag>
          <el-tag v-else type="warning">未配置</el-tag>
        </el-form-item>
      </el-form>
    </el-card>
  </div>
</template>

<script setup>
import { onMounted } from 'vue'
import { useUiStore } from '../stores/ui'
import { useRemoteStore } from '../stores/remote'

const ui = useUiStore()
const remote = useRemoteStore()

onMounted(async () => {
  await remote.loadCredentials()
})
</script>

<style scoped>
.settings { max-width: 700px; margin: 24px auto; padding: 0 16px; }
</style>
