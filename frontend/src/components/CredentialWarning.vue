<template>
  <el-alert
    v-if="!configured"
    title="未检测到 Git 凭证配置"
    type="warning"
    show-icon
    :closable="false"
  >
    <p>push/pull 操作可能失败。请配置 SSH key 或 credential helper。</p>
    <el-link type="primary" href="https://git-scm.com/book/zh/v2/Git-%E5%B7%A5%E5%85%B7-%E5%87%AD%E8%AF%81%E5%AD%98%E5%82%A8" target="_blank">
      查看配置指南
    </el-link>
  </el-alert>
</template>

<script setup>
defineProps({
  configured: { type: Boolean, default: true },
})
</script>
