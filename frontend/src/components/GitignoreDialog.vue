<template>
  <el-dialog
    :model-value="modelValue"
    title="管理 .gitignore"
    width="780px"
    top="7vh"
    class="gitignore-dialog"
    data-testid="gitignore-dialog"
    @update:model-value="$emit('update:modelValue', $event)"
    @opened="onOpened"
  >
    <el-tabs v-model="tab">
      <el-tab-pane label="规则文件" name="rules">
        <div class="gi-toolbar">
          <el-select v-model="target" size="small" style="width: 220px" data-testid="gitignore-target">
            <el-option label="项目根 .gitignore" value="root" />
            <el-option label=".git/info/exclude" value="info-exclude" />
            <el-option label="子目录 .gitignore" value="subdir" />
            <el-option label="全局 ignore（core.excludesFile）" value="global" />
          </el-select>
          <el-input
            v-if="target === 'subdir'"
            v-model="subdir"
            size="small"
            placeholder="src/foo"
            style="width: 160px"
            data-testid="gitignore-subdir"
          />
          <el-button size="small" :loading="loading" @click="loadRules">重新加载</el-button>
          <el-button size="small" type="primary" :loading="saving" data-testid="gitignore-save" @click="saveRules">保存</el-button>
        </div>
        <div v-if="loadedPath" class="gi-path" data-testid="gitignore-path">当前文件：{{ loadedPath }}</div>
        <el-input
          v-model="content"
          type="textarea"
          :rows="12"
          class="gi-editor"
          data-testid="gitignore-editor"
          placeholder="# 每行一条忽略规则"
        />
        <div class="gi-append-row">
          <el-input
            v-model="newRule"
            size="small"
            placeholder="追加规则，如 *.log"
            data-testid="gitignore-new-rule"
            @keyup.enter="doAppend"
          />
          <el-button size="small" :loading="appending" data-testid="gitignore-append" @click="doAppend">追加到当前目标</el-button>
        </div>
        <el-alert
          v-if="trackedHint"
          type="warning"
          :closable="true"
          show-icon
          class="gi-alert"
          data-testid="gitignore-tracked-hint"
          :title="trackedHint.message"
        >
          <template #default>
            <div v-for="p in trackedHint.paths" :key="p" class="gi-hint-path">git rm --cached {{ p }}</div>
          </template>
        </el-alert>
      </el-tab-pane>

      <el-tab-pane label="全局忽略" name="global">
        <el-alert
          type="info"
          :closable="false"
          show-icon
          title="全局 ignore 影响所有仓库；保存前会二次确认。路径来自 core.excludesFile，未配置时使用 git 平台默认路径。"
        />
        <div class="gi-global-head">
          <span class="gi-path" data-testid="gitignore-global-path">路径：{{ globalPath || '（未加载）' }}</span>
          <el-tag size="small" type="info" data-testid="gitignore-global-source">{{ globalSource || 'default' }}</el-tag>
          <el-tag size="small" :type="globalExists ? 'success' : 'info'">{{ globalExists ? '已存在' : '尚未创建' }}</el-tag>
          <el-button size="small" text :loading="loading" @click="loadGlobal">重新加载</el-button>
        </div>
        <el-input
          v-model="globalContent"
          type="textarea"
          :rows="10"
          class="gi-editor"
          data-testid="gitignore-global-editor"
          placeholder="# 全局忽略规则（影响所有仓库）"
        />
        <div class="gi-append-row">
          <el-button size="small" type="primary" :loading="saving" data-testid="gitignore-global-save" @click="saveGlobal">保存全局忽略</el-button>
        </div>
      </el-tab-pane>

      <el-tab-pane label="检查忽略" name="check">
        <div class="gi-check-hint">
          每行一个路径（也可用逗号/空格分隔），批量检查来源文件、行号、规则与未忽略原因。
        </div>
        <el-input
          v-model="checkPaths"
          type="textarea"
          :rows="4"
          data-testid="gitignore-check-paths"
          placeholder="dist/app.js&#10;target/debug/x"
        />
        <div class="gi-append-row">
          <el-button size="small" type="primary" :loading="checking" data-testid="gitignore-check-run" @click="doCheck">检查 ignore</el-button>
          <span v-if="checkElapsed" class="gi-elapsed" data-testid="gitignore-check-elapsed">耗时 {{ checkElapsed }}ms</span>
        </div>
        <el-table
          v-if="checkRows.length"
          :data="pagedCheckRows"
          size="small"
          height="260"
          data-testid="gitignore-check-table"
        >
          <el-table-column prop="path" label="路径" min-width="180" show-overflow-tooltip />
          <el-table-column label="已忽略" width="76">
            <template #default="{ row }">
              <el-tag size="small" :type="row.ignored ? 'danger' : 'success'">{{ row.ignored ? '是' : '否' }}</el-tag>
            </template>
          </el-table-column>
          <el-table-column prop="source" label="来源" min-width="150" show-overflow-tooltip />
          <el-table-column prop="line" label="行号" width="64" />
          <el-table-column prop="pattern" label="规则" min-width="120" show-overflow-tooltip />
          <el-table-column label="跟踪" width="72">
            <template #default="{ row }">
              <el-tag v-if="row.tracked" size="small" type="warning">已跟踪</el-tag>
            </template>
          </el-table-column>
          <el-table-column prop="reason" label="未忽略原因" min-width="200" show-overflow-tooltip />
        </el-table>
        <el-empty v-else-if="checkRan" description="没有检查结果" :image-size="40" />
        <el-pagination
          v-if="checkRows.length > checkPageSize"
          v-model:current-page="checkPage"
          :page-size="checkPageSize"
          :total="checkRows.length"
          layout="prev, pager, next, total"
          small
          class="gi-pagination"
          data-testid="gitignore-check-pagination"
        />
      </el-tab-pane>

      <el-tab-pane label="Store Dir" name="store">
        <el-alert
          type="info"
          :closable="false"
          show-icon
          title="配置中心化模式下，Store Dir（<config_dir>/.idea/<project_key>/）内的 .gitignore 可避免 .idea 配置被误提交。仅当项目未把配置存到项目根时可用。"
        />
        <div class="gi-store-actions">
          <el-button size="small" type="primary" :loading="storeBusy" data-testid="gitignore-store-enable" @click="enableStoreDir">生成 / 修复忽略规则</el-button>
          <el-button size="small" :loading="storeBusy" data-testid="gitignore-store-disable" @click="disableStoreDir">移除生成的规则</el-button>
        </div>
        <el-alert
          v-if="storeResult"
          :type="storeResult.error ? 'error' : storeResult.skipped ? 'warning' : 'success'"
          :closable="false"
          show-icon
          class="gi-alert"
          data-testid="gitignore-store-result"
          :title="storeResult.message"
        >
          <template #default>
            <div v-if="storeResult.path" class="gi-path">路径：{{ storeResult.path }}</div>
            <div v-if="storeResult.rules">规则：{{ storeResult.rules.join(', ') }}</div>
          </template>
        </el-alert>
      </el-tab-pane>
    </el-tabs>

    <template #footer>
      <el-button @click="$emit('update:modelValue', false)">关闭</el-button>
    </template>
  </el-dialog>
</template>

<script setup>
import { computed, ref, watch } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { checkIgnore } from '../api'
import { useRepoStore } from '../stores/repo'

const props = defineProps({
  modelValue: Boolean,
  initialPaths: { type: Array, default: () => [] },
})
const emit = defineEmits(['update:modelValue'])

const repo = useRepoStore()
const tab = ref('rules')
const target = ref('root')
const subdir = ref('')
const content = ref('')
const loadedPath = ref('')
const newRule = ref('')
const loading = ref(false)
const saving = ref(false)
const appending = ref(false)
const trackedHint = ref(null)

const globalPath = ref('')
const globalSource = ref('')
const globalExists = ref(false)
const globalContent = ref('')

const checkPaths = ref('')
const checkRows = ref([])
const checkRan = ref(false)
const checking = ref(false)
const checkPage = ref(1)
const checkPageSize = 50
const checkElapsed = ref(0)
const pagedCheckRows = computed(() =>
  checkRows.value.slice((checkPage.value - 1) * checkPageSize, checkPage.value * checkPageSize),
)

const storeBusy = ref(false)
const storeResult = ref(null)

function targetForApi() {
  if (target.value === 'subdir') return subdir.value.trim()
  if (target.value === 'root') return ''
  return target.value
}

async function loadRules() {
  loading.value = true
  try {
    if (target.value === 'global') {
      const resp = await repo.loadGlobalGitignore()
      content.value = resp.content || ''
      loadedPath.value = resp.path || ''
      globalPath.value = resp.path || ''
      globalSource.value = resp.source || ''
      globalExists.value = !!resp.exists
    } else {
      const resp = await repo.loadGitignore(targetForApi())
      content.value = resp.content || ''
      loadedPath.value = resp.path || resp.target || ''
    }
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '读取 ignore 文件失败')
  } finally {
    loading.value = false
  }
}

async function saveRules() {
  const label = target.value === 'global'
    ? `全局 ignore（${globalPath.value}，影响所有仓库）`
    : loadedPath.value || target.value
  try {
    await ElMessageBox.confirm(`将覆盖 ${label} 的现有内容，确认保存？`, '保存 ignore 文件', {
      type: 'warning',
      confirmButtonText: '保存',
      cancelButtonText: '取消',
    })
  } catch {
    return
  }
  saving.value = true
  try {
    if (target.value === 'global') {
      await repo.saveGlobalGitignore(content.value)
      await loadGlobal()
    } else {
      await repo.doPutGitignore(content.value, targetForApi())
    }
    ElMessage.success('已保存')
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '保存失败')
  } finally {
    saving.value = false
  }
}

async function doAppend() {
  const rule = newRule.value.trim()
  if (!rule) return
  const addTarget = targetForApi()
  if (target.value === 'subdir' && !addTarget) {
    ElMessage.warning('请填写子目录')
    return
  }
  appending.value = true
  trackedHint.value = null
  try {
    const result = await repo.doAddGitignoreRules([rule], addTarget || 'root')
    ElMessage.success('规则已追加')
    newRule.value = ''
    if (Array.isArray(result?.tracked) && result.tracked.length) {
      trackedHint.value = result.hint || { message: '以下文件已被跟踪，需 git rm --cached', paths: result.tracked }
    }
    await loadRules()
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '追加失败')
  } finally {
    appending.value = false
  }
}

function parseCheckPaths(raw) {
  return raw
    .split(/[\n,]+|\s{2,}/)
    .map((p) => p.trim())
    .filter(Boolean)
}

async function doCheck() {
  const paths = parseCheckPaths(checkPaths.value)
  if (!paths.length) {
    ElMessage.warning('请输入至少一个路径')
    return
  }
  if (paths.length > 1000) {
    ElMessage.warning('单次最多检查 1000 个路径')
    return
  }
  checking.value = true
  checkRan.value = true
  checkPage.value = 1
  const t0 = performance.now()
  try {
    checkRows.value = await checkIgnore(repo.id, paths)
    checkElapsed.value = Math.round(performance.now() - t0)
  } catch (e) {
    checkRows.value = []
    ElMessage.error(e?.response?.data?.error?.message || '检查失败')
  } finally {
    checking.value = false
  }
}

async function enableStoreDir() {
  storeBusy.value = true
  try {
    const r = await repo.doSetStoreDirGitignore(true)
    storeResult.value = {
      message: r.skipped
        ? r.reason || '无需重复生成（规则已存在或项目根已忽略）'
        : r.created
          ? '已生成 Store Dir ignore'
          : '已补齐缺失规则',
      path: r.path,
      rules: r.ignored,
      skipped: r.skipped,
    }
    ElMessage.success('Store Dir ignore 已就绪')
  } catch (e) {
    const msg = e?.response?.data?.error?.message || '生成失败'
    storeResult.value = { error: true, message: msg }
    ElMessage.error(msg)
  } finally {
    storeBusy.value = false
  }
}

async function disableStoreDir() {
  storeBusy.value = true
  try {
    const r = await repo.doSetStoreDirGitignore(false)
    storeResult.value = {
      message: r.removed ? `已移除生成的规则（${r.removed} 行）` : '未发现生成的规则',
      path: r.path,
    }
    ElMessage.success('已移除 Store Dir 生成的规则')
  } catch (e) {
    const msg = e?.response?.data?.error?.message || '移除失败'
    storeResult.value = { error: true, message: msg }
    ElMessage.error(msg)
  } finally {
    storeBusy.value = false
  }
}

async function loadGlobal() {
  loading.value = true
  try {
    const resp = await repo.loadGlobalGitignore()
    globalPath.value = resp.path || ''
    globalSource.value = resp.source || ''
    globalExists.value = !!resp.exists
    globalContent.value = resp.content || ''
    if (target.value === 'global') {
      content.value = globalContent.value
      loadedPath.value = globalPath.value
    }
  } catch (e) {
    ElMessage.error(e?.response?.data?.error?.message || '读取全局 ignore 失败')
  } finally {
    loading.value = false
  }
}

async function saveGlobal() {
  await saveRules()
}

async function onOpened() {
  if (props.initialPaths?.length) {
    tab.value = 'check'
    checkPaths.value = props.initialPaths.join('\n')
    await doCheck()
  }
  await loadRules()
  if (!globalPath.value) await loadGlobal()
}

watch(() => target.value, () => {
  trackedHint.value = null
  loadRules()
})
watch(() => props.modelValue, (v) => {
  if (v) {
    storeResult.value = null
    trackedHint.value = null
    checkRows.value = []
    checkRan.value = false
  }
})
</script>

<style scoped>
.gi-editor :deep(textarea) {
  font-family: monospace;
  font-size: 13px;
  line-height: 1.5;
}
.gi-toolbar {
  display: flex;
  gap: 8px;
  align-items: center;
  margin-bottom: 8px;
}
.gi-path {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  font-family: monospace;
  word-break: break-all;
  margin-bottom: 6px;
}
.gi-append-row {
  display: flex;
  gap: 8px;
  margin-top: 8px;
  align-items: center;
}
.gi-alert {
  margin-top: 8px;
}
.gi-hint-path {
  font-family: monospace;
  font-size: 12px;
  margin-top: 2px;
}
.gi-global-head {
  display: flex;
  gap: 8px;
  align-items: center;
  margin: 8px 0;
  flex-wrap: wrap;
}
.gi-check-hint {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin-bottom: 8px;
}
.gi-elapsed {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.gi-store-actions {
  display: flex;
  gap: 8px;
  margin: 12px 0;
}
.gi-pagination {
  margin-top: 8px;
}
</style>