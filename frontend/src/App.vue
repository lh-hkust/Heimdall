<template>
  <el-config-provider :locale="zhCn">
    <router-view />
  </el-config-provider>
</template>

<script setup>
import { watchEffect } from 'vue'
import zhCn from 'element-plus/es/locale/lang/zh-cn'
import { useUiStore } from './stores/ui'
const ui = useUiStore()
watchEffect(() => {
  document.documentElement.classList.toggle('dark', ui.theme === 'dark')
})
</script>

<style>
* { margin: 0; padding: 0; box-sizing: border-box; }
html, body, #app { height: 100%; font-family: 'Segoe UI', 'Microsoft YaHei', sans-serif; }
</style>
