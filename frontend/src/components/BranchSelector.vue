<template>
  <div class="branch-selector">
    <el-dropdown trigger="click" @command="handleCommand">
      <el-button :disabled="disabled">
        {{ currentBranch || '选择分支' }} <el-icon><ArrowDown /></el-icon>
      </el-button>
      <template #dropdown>
        <el-dropdown-menu>
          <!-- 3.4.4: fuzzy filter (subsequence) + local/remote grouping -->
          <el-dropdown-item :disabled="true">
            <el-input
              v-model="filter"
              size="small"
              placeholder="搜索分支（支持简写，如 frt）"
              @click.stop
              @keydown.stop
            />
          </el-dropdown-item>
          <el-dropdown-item v-for="b in filteredBranches" :key="b.name" :command="b.name" :disabled="b.current">
            <span>{{ b.name }}</span>
            <el-tag v-if="b.current" size="small" type="success" style="margin-left: 8px">当前</el-tag>
            <el-tag v-else-if="b.kind === 'remote'" size="small" type="info" style="margin-left: 8px">远程</el-tag>
          </el-dropdown-item>
          <el-dropdown-item divided command="__create__"><el-icon><Plus /></el-icon> 新建分支...</el-dropdown-item>
          <el-dropdown-item command="__rename__">重命名当前分支...</el-dropdown-item>
          <el-dropdown-item command="__delete__"><el-icon><Delete /></el-icon> 删除分支...</el-dropdown-item>
          <el-dropdown-item divided command="__manage__" data-testid="branch-manager-open">
            <el-icon><Menu /></el-icon> 管理分支...
          </el-dropdown-item>
        </el-dropdown-menu>
      </template>
    </el-dropdown>

    <!-- Smart checkout dialog: stash → checkout → unstash -->
    <el-dialog v-model="checkoutDialog" title="切换分支" width="440px">
      <p>切换到 <b>{{ targetBranch }}</b>。工作区有未提交变更：</p>
      <el-radio-group v-model="checkoutStrategy">
        <el-radio value="smart">智能切换（暂存变更 → 切换 → 恢复）</el-radio>
        <el-radio value="force">强制切换（丢弃工作区变更）</el-radio>
      </el-radio-group>
      <template #footer>
        <el-button @click="checkoutDialog = false">取消</el-button>
        <el-button type="primary" :loading="switching" @click="doCheckout">确认切换</el-button>
      </template>
    </el-dialog>

    <el-dialog v-model="createDialog" title="新建分支" width="440px">
      <el-form>
        <el-form-item label="分支名" required>
          <el-input v-model="newBranchName" placeholder="feature/my-branch" />
        </el-form-item>
        <el-form-item label="起点">
          <el-input v-model="startPoint" placeholder="HEAD / 分支 / commit（可选）" />
        </el-form-item>
        <el-form-item label="创建后切换">
          <el-switch v-model="createAndCheckout" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="createDialog = false">取消</el-button>
        <el-button type="primary" :loading="creating" @click="doCreate">创建</el-button>
      </template>
    </el-dialog>
    <el-dialog v-model="renameDialog" title="重命名分支" width="420px">
      <el-form>
        <el-form-item label="新名称" required>
          <el-input v-model="renameTo" placeholder="new-branch-name" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="renameDialog = false">取消</el-button>
        <el-button type="primary" :loading="renaming" @click="doRename">重命名</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<script setup>
import { computed, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { Menu } from '@element-plus/icons-vue'

const props = defineProps({
  branches: { type: Array, default: () => [] },
  currentBranch: { type: String, default: '' },
  hasChanges: { type: Boolean, default: false },
  disabled: { type: Boolean, default: false },
})
const emit = defineEmits(['checkout', 'create', 'delete-branch', 'manage', 'rename-branch'])

const checkoutDialog = ref(false)
const targetBranch = ref('')
const checkoutStrategy = ref('smart')
const switching = ref(false)
const createDialog = ref(false)
const newBranchName = ref('')
const startPoint = ref('')
const createAndCheckout = ref(true)
const creating = ref(false)
const filter = ref('')
const renameDialog = ref(false)
const renameTo = ref('')
const renaming = ref(false)

/** 3.4.4: subsequence fuzzy match (frt -> feature/refactor-tool). */
function fuzzyMatch(name, query) {
  if (!query) return true
  let i = 0
  const q = query.toLowerCase()
  const n = name.toLowerCase()
  for (let j = 0; j < n.length && i < q.length; j++) {
    if (n[j] === q[i]) i++
  }
  return i === q.length
}
const filteredBranches = computed(() =>
  (props.branches || []).filter((b) => fuzzyMatch(b.name, filter.value.trim())),
)

function handleCommand(cmd) {
  if (props.disabled) return
  if (cmd === '__create__') {
    createDialog.value = true
    return
  }
  if (cmd === '__delete__') {
    emit('delete-branch')
    return
  }
  if (cmd === '__manage__') {
    emit('manage')
    return
  }
  if (cmd === '__rename__') {
    renameTo.value = props.currentBranch
    renameDialog.value = true
    return
  }
  targetBranch.value = cmd
  if (props.hasChanges) {
    checkoutDialog.value = true
  } else {
    emit('checkout', { branch: cmd, strategy: 'none' })
  }
}

async function doCheckout() {
  switching.value = true
  try {
    await emit('checkout', { branch: targetBranch.value, strategy: checkoutStrategy.value })
    checkoutDialog.value = false
  } finally {
    switching.value = false
  }
}

async function doCreate() {
  if (!newBranchName.value.trim()) {
    ElMessage.warning('请输入分支名')
    return
  }
  creating.value = true
  try {
    await emit('create', {
      name: newBranchName.value.trim(),
      checkout: createAndCheckout.value,
      start_point: startPoint.value.trim() || null,
    })
    createDialog.value = false
    newBranchName.value = ''
    startPoint.value = ''
  } finally {
    creating.value = false
  }
}

async function doRename() {
  const next = renameTo.value.trim()
  if (!next) {
    ElMessage.warning('请输入新分支名')
    return
  }
  renaming.value = true
  try {
    await emit('rename-branch', { old: props.currentBranch, new: next })
    renameDialog.value = false
  } finally {
    renaming.value = false
  }
}
</script>
