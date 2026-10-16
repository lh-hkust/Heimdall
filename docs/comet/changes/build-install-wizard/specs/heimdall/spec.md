# Heimdall（海姆达尔）完整目标规格

## 概述

Heimdall 是一个极低内存占用的 Web 架构可视化 Git 管理工具。它从 JetBrains IDE 内置 Git 管理功能（参考 `DetachHead/rebased` 项目）中汲取灵感，以 Rust 后端 + Vue 3 前端 + Git CLI 的技术栈，在浏览器中提供完整的 Git 管理体验。

## 架构

### 技术栈

| 层 | 技术 | 说明 |
|----|------|------|
| 后端 | Rust | 极低内存（<50MB，基线 <10MB），单线程 Tokio（`#[tokio::main(flavor = "current_thread")]`），`opt-level="z"`, `panic="abort"` |
| HTTP 框架 | Axum | 0.7+，Tower 中间件生态 |
| 静态资源内嵌 | rust-embed | 前端构建产物嵌入二进制，单文件分发 |
| 路径处理 | dunce | 处理 Windows UNC 路径 |
| 前端 | Vue 3 + Element Plus | Composition API，按需引入（unplugin-auto-import） |
| 状态管理 | Pinia | 4 个 Store（project / repo / diff / ui） |
| 路由 | vue-router | `/`, `/repo/:id`, `/settings` |
| HTTP 客户端 | axios | 封装 API 请求层，统一错误拦截和重试 |
| Diff 组件 | Phase 1 自研 / Phase 2 monaco-editor | 基于 diff (npm) 库 |
| Git 交互 | Git CLI | 通过 `tokio::process::Command` 进程调用，参数数组模式（禁止 shell 字符串拼接） |
| 部署 | 桌面应用内嵌 Web 服务器 | 绑定 127.0.0.1，单可执行文件，启动后自动打开浏览器 |

### 系统架构

```
┌─────────────────────────────────────────────┐
│                  浏览器                       │
│  ┌───────────────────────────────────────┐   │
│  │        Vue 3 + Element Plus           │   │
│  │  ┌──────────┐  ┌──────────┐          │   │
│  │  │ Git 管理  │  │ Diff 视图 │          │   │
│  │  │ 主界面   │  │  组件    │          │   │
│  │  └──────────┘  └──────────┘          │   │
│  │  ┌──────────┐  ┌──────────┐          │   │
│  │  │ 路径选择  │  │ 项目管理  │          │   │
│  │  │ Modal    │  │ 面板     │          │   │
│  │  └──────────┘  └──────────┘          │   │
│  │  ┌──────────┐                        │   │
│  │  │ API 请求 │  axios 封装             │   │
│  │  │ 层       │  错误拦截 + 重试        │   │
│  │  └──────────┘                        │   │
│  └───────────────────────────────────────┘   │
│                      │ REST API (JSON)       │
└──────────────────────┼──────────────────────┘
                       │
┌──────────────────────┼──────────────────────┐
│              Rust 后端进程                    │
│  ┌──────────┐  ┌──────────┐  ┌──────────┐  │
│  │ HTTP     │  │ Git 命令  │  │ 项目数据  │  │
│  │ 服务器   │  │ 执行器   │  │ 管理器    │  │
│  │ (Axum)   │  │ (CLI)   │  │ (JSON)   │  │
│  └──────────┘  └──────────┘  └──────────┘  │
│  ┌──────────┐  ┌──────────┐                │
│  │ 读写锁   │  │ 静态资源  │                │
│  │ 管理器   │  │ 服务     │                │
│  │ (tokio   │  └──────────┘                │
│  │  RwLock) │                              │
│  └──────────┘                              │
│                      │                       │
│              ┌───────────────┐               │
│              │  git 进程      │               │
│              │  (系统安装)    │               │
│              └───────────────┘               │
└──────────────────────────────────────────────┘
```

### API 设计

#### 项目 ID 定义

- **{id}** = 项目路径的 SHA-256 哈希前 32 字符 hex（如 `a1b2c3d4e5f6...`）
- `projects` 和 `repos` 端点共用同一 id
- 同一路径始终映射到同一 id（跨平台路径规范化后计算）
- 路径规范化使用 `dunce::canonicalize` 处理 Windows UNC 路径后再计算哈希

#### 项目管理

| 端点 | 方法 | 说明 |
|------|------|------|
| `/api/projects` | GET | 获取最近项目列表 |
| `/api/projects` | POST | 打开项目（传入路径，返回 id + 仓库信息） |
| `/api/projects/{id}` | GET | 获取项目详情 |
| `/api/projects/{id}` | DELETE | 关闭项目 |
| `/api/projects/{id}/view-state` | GET | 获取视图状态 |
| `/api/projects/{id}/view-state` | PUT | 保存视图状态 |

#### 文件系统

| 端点 | 方法 | 说明 |
|------|------|------|
| `/api/fs/browse` | GET | 浏览目录（返回子目录列表） |
| `/api/fs/drives` | GET | 获取驱动器列表（Windows） |
| `/api/fs/canonical` | GET | 规范化路径 |

#### Git 操作

| 端点 | 方法 | 说明 |
|------|------|------|
| `/api/repos/{id}/status` | GET | 获取仓库状态（变更文件列表） |
| `/api/repos/{id}/branches` | GET | 获取分支列表 |
| `/api/repos/{id}/branches/current` | GET | 获取当前分支 |
| `/api/repos/{id}/branches/checkout` | POST | 切换分支（含智能 stash，事务性设计） |
| `/api/repos/{id}/branches` | POST | 创建新分支 |
| `/api/repos/{id}/branches/{name}` | DELETE | 删除分支（Phase 2） |
| `/api/repos/{id}/stage` | POST | 暂存文件（支持批量，body: `{ "files": ["a.txt", "b.rs"] }`） |
| `/api/repos/{id}/unstage` | POST | 取消暂存（支持批量，body: `{ "files": ["a.txt", "b.rs"] }`） |
| `/api/repos/{id}/commit` | POST | 提交（body: `{ "message": "...", "description": "..." }`） |
| `/api/repos/{id}/diff` | GET | 获取文件 Diff（unstaged vs HEAD，`?path=<path>`） |
| `/api/repos/{id}/diff/staged` | GET | 获取已暂存 Diff（staged vs HEAD，`?path=<path>`） |
| `/api/repos/{id}/discard` | POST | 丢弃工作区变更（body: `{ "files": ["a.txt"] }`，仅作用于未暂存文件；已暂存文件需先取消暂存；未跟踪文件需强确认后删除） |
| `/api/repos/{id}/log` | GET | 提交历史（`git log --pretty=format:%h %an %ar %s`，支持分页 `?page=1&per_page=50`） |
| `/api/repos/{id}/head` | GET | HEAD 信息（当前 commit hash、分支名、是否 detached、是否 merge/rebase in-progress） |
| `/api/repos/{id}/file` | GET | 获取文件内容（`?path=<path>&ref=<ref>`，ref 默认 HEAD） |
| `/api/repos/{id}/remotes` | GET | 远程仓库列表 |
| `/api/repos/{id}/fetch` | POST | fetch 远程（body: `{ "remote": "origin" }`） |
| `/api/repos/{id}/pull` | POST | pull 远程（body: `{ "remote": "origin", "branch": "main", "strategy": "merge"\|"rebase"\|"ff_only" }`，strategy 默认遵循仓库 `pull.rebase` 配置） |
| `/api/repos/{id}/push` | POST | push 到远程（body: `{ "remote": "origin", "branch": "main", "force": false, "force_with_lease": false }`；无 upstream 时自动追加 `-u`；force 与 force_with_lease 互斥校验） |
| `/api/repos/{id}/merge` | POST | 合并分支（body: `{ "branch": "feature", "mode": "ff"\|"no_ff"\|"ff_only" }`，默认 `no_ff`） |
| `/api/repos/{id}/merge/abort` | POST | 中止合并（`git merge --abort`，Phase 1 逃生路径） |
| `/api/repos/{id}/reset` | POST | reset 操作（body: `{ "mode": "soft"|"mixed", "ref": "HEAD~1" }`） |
| `/api/repos/{id}/init` | POST | 初始化 Git 仓库（body: `{ "path": "..." }`） |
| `/api/repos/{id}/stash` | GET | 获取 stash 列表（Phase 1 恢复子集） |
| `/api/repos/{id}/stash` | POST | 创建 stash（body: `{ "message": "...", "include_untracked": true }`，供智能 checkout 内部使用） |
| `/api/repos/{id}/stash/{stash_id}` | POST | 应用 stash（body: `{ "drop": false }`，Phase 1 恢复子集；stash_id 用序号 int 而非 `stash@{n}` 文本） |
| `/api/repos/{id}/stash/{stash_id}` | DELETE | 删除 stash（Phase 1 恢复子集） |
| `/api/repos/clone` | POST | 克隆远程仓库（body: `{ "url": "...", "path": "..." }`；目标路径已存在时拒绝并返回 409） |
| `/api/git/credentials` | GET | 检测 Git 凭证配置（返回 SSH key 状态、credential helper 状态；警告制不阻断） |

#### 智能 Checkout 事务性设计

**API**：`POST /api/repos/{id}/branches/checkout`

**请求体**：
```json
{
  "branch": "feature-branch",
  "strategy": "smart" | "force" | "none",
  "on_conflict": "abort" | "keep_stashed"
}
```

**响应**：
```json
{
  "success": true,
  "branch": "feature-branch",
  "had_changes": true,
  "stash_id": "stash@{0}",
  "stash_created": true,
  "unstash_success": true,
  "conflicts": []
}
```

**事务流程**（参考 rebased `GitCheckoutOperation`，带边界处理的显式状态机）：

1. 获取仓库写锁（先 Semaphore permit 再写锁）
2. 前置校验：`git rev-parse --verify` 目标分支存在（不存在返回 404 `BRANCH_NOT_FOUND`）；merge/rebase 进行中拒绝 checkout
3. 检查工作区是否有未提交变更；记录 `git rev-parse -q --verify refs/stash` 作为 stash 基线
4. 如果有未提交变更且 strategy=smart：
   a. 空仓库（无 HEAD）时跳过 stash（`git stash` 在 unborn 分支必然失败），仅对未跟踪文件直接 checkout
   b. `git stash push -u`（含未跟踪文件），stash 后再次校验"确实新建了 stash"（对比基线）才允许后续 pop
   c. `git checkout <target-branch>`
   d. `git stash pop --index`（保留暂存/未暂存语义；pop 冲突时不会 drop stash，数据安全）
   e. 如果 pop 产生冲突：
      - on_conflict=abort：`git checkout -f <original-branch>`（丢弃冲突标记）→ `git stash pop` 恢复原状态；若仍失败，返回 stash_id 绝不 drop
      - on_conflict=keep_stashed：保持 stash 不 pop，返回 conflicts 列表和 stash_id（Phase 1 通过 Stash 恢复子集入口恢复）
5. 如果没有未提交变更，直接 `git checkout <target-branch>`
6. 释放写锁，返回结果（含 `final_state: restored | kept_stashed | rolled_back` 字段）

**失败回滚**：
- stash 创建后 checkout 失败：先清冲突标记再 `git stash pop` 恢复工作区
- checkout 成功但 unstash 失败：返回 stash_id 供用户通过 Stash 恢复子集处理，绝不 drop

#### 错误处理

统一错误 JSON 格式：

```json
{
  "error": {
    "code": "NOT_A_GIT_REPO",
    "message": "路径 D:\example 不是 Git 仓库"
  }
}
```

HTTP 状态码映射：

| 状态码 | 含义 | 场景 |
|--------|------|------|
| 400 | 请求参数错误 | 路径不合法、提交消息为空、文件列表为空 |
| 404 | 资源不存在 | 项目 id 不存在、文件不存在、分支不存在 |
| 409 | 冲突 | index.lock 被持有（活跃锁）、分支已存在、merge 进行中 |
| 422 | 语义错误 | 非 Git 目录、空仓库无提交、detached HEAD 不允许操作 |
| 500 | 内部错误 | Git 命令执行失败、IO 错误 |
| 504 | 超时 | 写操作超时 |

错误 code 枚举：

| code | 说明 |
|------|------|
| `INVALID_PATH` | 路径不合法或包含 `..` 遍历 |
| `NOT_A_GIT_REPO` | 路径不是 Git 仓库 |
| `EMPTY_REPO` | 仓库无提交 |
| `BRANCH_NOT_FOUND` | 分支不存在 |
| `BRANCH_EXISTS` | 分支已存在 |
| `INDEX_LOCKED` | `.git/index.lock` 被持有（外部进程活跃）或 Heimdall 锁文件冲突 |
| `MERGE_IN_PROGRESS` | merge 进行中 |
| `DETACHED_HEAD` | 当前处于 detached HEAD |
| `WORKSPACE_DIRTY` | 工作区有未提交变更，操作要求干净工作区（如 strategy=none 的 checkout） |
| `CONFLICT` | 合并/stash pop 产生冲突 |
| `NO_REMOTE` | 未配置远程仓库 |
| `NO_CREDENTIALS` | 未检测到 Git 凭证配置（警告制，不阻断） |
| `PUSH_REJECTED` | push 被远程拒绝（non-fast-forward） |
| `GIT_TIMEOUT` | Git 命令执行超时 |
| `GIT_ERROR` | Git 命令执行失败（含认证失败） |
| `INTERNAL_ERROR` | 内部错误 |

### index.lock 策略

1. **进程内锁**：`tokio::sync::RwLock` 按仓库 id 维度管理，写操作获取写锁，读操作获取读锁；获取顺序固定为"先取 Semaphore permit，再取 repo 锁"避免死锁
2. **`.git/index.lock` 作为探测对象**：写操作前检查其存在性与 mtime（`std::fs::metadata`）
   - 文件存在且 mtime < 120s：外部 git 进程活跃，返回 409 `INDEX_LOCKED`（或短时等待重试）
   - 文件存在且 mtime ≥ 120s：stale lock，**不主动删除**（120s 阈值对大型 merge/rebase 并不安全，删除活跃锁会破坏正在执行的 git 进程），向用户提示并返回 409
   - **绝不主动创建或删除 git 自己的 index.lock**（git 所有写命令自身会以 O_CREAT|O_EXCL 创建该文件，预占会导致自锁）
3. **进程间互斥锁**：Heimdall 自身使用独立锁文件 `~/.heimdall/locks/{repo-id}.lock`（git 永不触碰），继续用 `OpenOptions::create_new(true)` + stale 检测 + **有界重试循环**（两实例同时判 stale 并删除时，失败方必须重试而非报错），锁文件内写入 PID/时间戳便于人工排查
4. **兜底**：把 git 自身报出的 `index.lock exists` 错误统一映射为 409 `INDEX_LOCKED`，这是对外部 IDE/CLI 并发的最后防线
5. **写操作超时**：简单操作（commit/checkout/stage）15s，复杂操作（fetch/push/pull/clone）120s；等锁超时直接返回 504；命令执行超时则 `child.kill()` + 等待退出 + 清理 Heimdall 自己的锁文件，再返回 504
6. **锁清理**：写操作完成后（无论成功失败）删除 Heimdall 自己的锁文件并释放进程内锁

## 功能规格

## Scenario: 打开项目（有变更）
Given 用户已启动 Heimdall 且浏览器已打开主界面且待打开仓库包含一个未跟踪文件
When 用户点击"打开项目"并在路径选择 Modal 中选择该 Git 仓库路径
Then 主界面显示该仓库的变更文件列表且该未跟踪文件显示在未跟踪分组中且当前分支名显示在顶部分支选择器中且仓库状态标签显示为"有变更"

## Scenario: 打开项目（干净）
Given 用户已启动 Heimdall 且浏览器已打开主界面且待打开仓库工作区干净
When 用户点击"打开项目"并在路径选择 Modal 中选择该 Git 仓库路径
Then 主界面变更文件列表为空且当前分支名显示在顶部分支选择器中且仓库状态标签显示为"干净"

## Scenario: 切换分支（无冲突）
Given 仓库有未提交的工作区变更且存在目标分支
When 用户在分支列表中选择目标分支并选择"智能切换"
Then 系统自动 stash 变更并切换到目标分支且自动 unstash 变更且变更列表重新加载且当前分支名更新为目标分支名且分支列表中目标分支高亮且工作区变更文件保留在变更列表中

## Scenario: 切换分支（有冲突）
Given 仓库有未提交的工作区变更且目标分支与当前分支有冲突文件
When 用户选择"智能切换"且 unstash 时产生冲突
Then 显示冲突提示对话框列出冲突文件名且工作区保持切换后的分支状态且冲突文件在变更列表中标记为"冲突"状态且冲突文件以红色图标标识

## Scenario: 提交变更（全文件）
Given 仓库有已修改但未暂存的文件
When 用户选择文件并点击"暂存"并输入提交消息并点击"提交"
Then 创建新的 Git 提交且暂存区清空且已提交文件不再显示在变更列表中且提交历史列表新增一条记录且提交消息显示在历史列表中

## Scenario: 查看 Diff
Given 仓库有已修改的文件
When 用户点击变更文件名
Then 显示并排 Diff 视图左侧显示 HEAD 版本内容右侧显示工作区版本内容且新增行绿色背景且删除行红色背景且左侧显示 HEAD 行号右侧显示工作区行号

## Scenario: 文件回滚
Given 仓库有已修改但未暂存的文件
When 用户选择文件并点击"回滚变更"
Then 显示确认对话框列出文件名且确认后文件内容恢复到 HEAD 版本且变更列表中该文件消失且工作区文件内容与 HEAD 一致

## Scenario: 打开非 Git 目录
Given 用户选择了一个不包含 .git 的目录
When 路径选择 Modal 确认
Then 显示"该目录不是 Git 仓库"提示并提供"初始化 Git 仓库"按钮和"重新选择"按钮且点击"初始化"后执行 git init 并进入仓库主界面

## Scenario: 空仓库
Given 仓库已 git init 但无任何提交
When 用户打开该仓库
Then 显示"空仓库"状态标签且变更列表显示所有文件为未跟踪状态且分支列表为空且提交按钮禁用且提交历史列表为空

## Scenario: 路径包含中文和空格
Given 仓库路径包含中文字符或空格
When 用户打开该仓库并执行状态查询和提交和分支切换操作
Then 状态查询返回正确文件列表且提交成功创建 commit 且分支切换后 HEAD 指向目标分支且无乱码或路径解析错误

## Scenario: 二进制文件 Diff
Given 仓库有一个二进制文件被修改
When 用户点击该文件查看 Diff
Then 显示"二进制文件，无法显示 Diff"提示且不尝试渲染文件内容且文件列表中该文件标记为"二进制"图标

## Scenario: 暂存后外部修改
Given 用户已暂存文件 A 且外部编辑器修改了文件 A 的工作区版本
When 用户刷新仓库状态
Then 文件 A 同时出现在已暂存列表和未暂存列表中且已暂存 Diff 显示暂存版本与 HEAD 的差异且未暂存 Diff 显示工作区版本与暂存版本的差异

## Scenario: 内存占用
Given Heimdall 后端进程已启动且未打开任何项目（按约束 #1 的测量口径：Linux 取 /proc/<pid>/status 的 VmRSS，Windows 取 Private Working Set，macOS 取 footprint）
When 采集基线 RSS 后打开一个中型仓库（小于 10k 文件，SSD 存储）并执行状态查询和 Diff 操作
Then 基线 RSS 小于 10MB（Windows/macOS 放宽至 ≤12MB）且操作后后端进程 RSS 小于 50MB（不含浏览器内存与 git 子进程）

## Scenario: 状态刷新性能
Given 中型仓库（小于 10k 文件，SSD 存储）
When 执行仓库状态刷新（端到端口径：用户点击"刷新"到变更列表 DOM 更新完成，Playwright 计时）
Then 端到端刷新时间小于 500ms

## Scenario: 跨平台运行
Given Windows 10/11（windows-latest）、Linux（ubuntu-latest）、macOS 12+（macos-latest）三个 CI runner
When 在各平台上启动 Heimdall 并打开仓库并执行状态查询和提交和分支切换操作
Then 状态查询返回正确分支名和文件列表且提交操作创建新 commit 且分支切换后 HEAD 指向目标分支且路径格式正确处理（`git rev-parse --show-toplevel` 与 UI 显示路径经 dunce::canonicalize 后一致）

## Scenario: fetch 操作
Given 仓库已配置远程 origin 且 origin 指向本地 bare 仓库（file:// 协议，可离线自动化）
When 用户点击"Fetch"按钮
Then 后端执行 git fetch origin 且远程分支列表更新且界面显示"Fetch 完成"提示且无工作区文件变更

## Scenario: pull 操作（无冲突）
Given 仓库已配置远程 origin（本地 bare 仓库）且本地分支落后于远程分支且无本地未提交变更
When 用户点击"Pull"按钮
Then 后端执行 git pull origin 且本地分支更新到远程最新提交且提交历史列表新增远程提交记录且变更列表保持为空

## Scenario: push 操作
Given 仓库已配置远程 origin（本地 bare 仓库）且本地分支有未推送的提交
When 用户点击"Push"按钮
Then 后端执行 git push origin 且推送成功后界面显示"Push 完成"提示且提交历史中本地与远程分支位置标记一致

## Scenario: push 被拒绝（non-fast-forward）
Given 本地 bare 仓库被 clone 成 A、B 两份且 B 先提交并 push 且 A 再提交
When A 中用户点击"Push"按钮
Then 后端执行 git push origin 失败（non-fast-forward）且界面显示"推送被拒绝，远程有新提交"提示且建议先 pull 且本地提交不受影响

## Scenario: pull 操作（产生冲突）
Given 仓库已配置远程 origin（本地 bare 仓库）且本地分支有未推送提交且远程分支有本地没有的提交且本地与远程修改了同一文件且无未提交变更
When 用户点击"Pull"按钮
Then 后端执行 git pull origin 且合并冲突产生且界面显示冲突提示且冲突文件在变更列表中标记为"冲突"状态且本地未推送提交仍存在且状态标签显示"Merge in progress"

## Scenario: fetch 失败（远程不可达）
Given 仓库已配置远程 origin 且该远程地址无效或不可达
When 用户点击"Fetch"按钮
Then 后端执行 git fetch origin 失败且界面显示"Fetch 失败"错误提示且远程分支列表保持不变且工作区文件无变更且后续状态查询正常

## Scenario: reset --soft
Given 仓库最近一次提交为 HEAD 且 HEAD 有父提交
When 用户选择"Reset --soft"并确认
Then HEAD 移动到 HEAD~1 且暂存区保留原 HEAD 的变更内容且工作区文件不变且变更列表中暂存区显示这些变更

## Scenario: reset --mixed
Given 仓库最近一次提交为 HEAD 且 HEAD 有父提交
When 用户选择"Reset --mixed"并确认
Then HEAD 移动到 HEAD~1 且暂存区清空且工作区文件内容不变且变更列表中这些变更显示为未暂存状态

## Scenario: 提交历史查看
Given 仓库有多个提交
When 用户打开提交历史面板
Then 显示提交列表按时间倒序排列且每条记录显示 commit hash 前 7 位和提交消息首行和作者名和相对时间且支持滚动加载更多

## Scenario: 基本 Merge（--no-ff 合并提交）
Given 当前在 feature 分支且有未合并到 main 的提交且 main 分支无新提交
When 用户切换到 main 并选择"合并 feature 分支"（默认 --no-ff）
Then 后端执行 git merge feature --no-ff 且合并成功且提交历史新增一条 merge commit 且变更列表为空且分支列表中 feature 分支仍在

## Scenario: 基本 Merge（fast-forward）
Given 当前在 feature 分支且有未合并到 main 的提交且 main 分支无新提交
When 用户切换到 main 并选择"合并 feature 分支"且选择 fast-forward 模式
Then 后端执行 git merge feature --ff-only 且合并成功且 main 分支 HEAD 更新为 feature 分支的提交且提交历史新增 feature 分支的提交记录且无 merge commit 且变更列表为空

## Scenario: Merge 中止（merge --abort）
Given 仓库正在进行 merge 且存在冲突文件且用户决定放弃本次合并
When 用户点击"中止合并"按钮
Then 后端执行 git merge --abort 且仓库恢复到 merge 前状态且"Merge in progress"状态标签消失且冲突文件从变更列表消失且本地分支与提交不受影响

## Scenario: Clone 远程仓库
Given 用户输入远程仓库 URL（本地 bare 仓库 file:// 协议）和本地目标路径
When 用户点击"Clone"按钮
Then 后端执行 git clone 且克隆完成后自动打开该仓库且界面显示仓库状态和变更文件列表且项目添加到最近项目列表

## Scenario: Clone 目标路径已存在
Given 用户输入的本地目标路径已存在且包含文件
When 用户点击"Clone"按钮
Then 后端不执行 git clone 且界面显示"目标路径已存在，请选择其他路径"提示且最近项目列表无新增项目

## Scenario: 凭证检测——已配置
Given 用户已配置 SSH key（如 ~/.ssh/id_ed25519）或已配置 credential helper
When 用户执行 push 操作
Then 不显示凭证警告且后端不拦截且 push 正常执行

## Scenario: 凭证检测——未配置
Given 用户尝试执行 push 或 pull 操作且后端检测到未配置 SSH key 且未配置 credential helper 且 SSH agent 无加载 key
When 用户点击"Push"按钮
Then 界面显示"未检测到 Git 凭证配置"警告提示且提供"查看配置指南"链接且 push 操作继续执行（警告制不阻断）且若 git 认证失败则显示"认证失败"错误提示且本地仓库状态无变化

## Scenario: Diff 渲染性能
Given 仓库有一个 5000 行的源文件被修改且产生约 500 行变更
When 用户点击该文件查看 Diff（前端用 performance.mark 在渲染起点埋点）
Then Diff 视图在 200ms 内完成渲染且并排视图正确显示所有变更行且以固定速度连续滚动 5 秒期间浏览器主线程 Long Task（>50ms）次数不超过 3 次

## Scenario: 大型仓库性能边界
Given 仓库有 50000 个文件（夹具由测试脚本批量创建后单次提交）且工作区有 500 个变更文件
When 用户打开该仓库并执行状态查询
Then 状态查询在 3 秒内完成（该上限为大型仓库专用，不受约束 #9 放宽条款影响）且变更文件列表分页显示前 100 个且滚动期间主线程 Long Task（>50ms）次数不超过 3 次且后端进程 RSS 增量不超过 30MB（打开前后各采样一次对比）

## Scenario: detached HEAD 状态
Given 仓库当前处于 detached HEAD 状态（如 checkout 到特定 commit）
When 用户打开仓库主界面并尝试提交
Then 分支选择器显示"HEAD detached at <commit-hash-7>"且分支列表中无分支高亮且提交按钮被禁用且若强行提交后端返回 422/DETACHED_HEAD 且不创建提交

## Scenario: merge 进行中状态
Given 仓库正在进行 merge 且存在冲突文件
When 用户打开仓库主界面
Then 状态标签显示"Merge in progress"且变更列表中冲突文件标记为"冲突"状态且提交按钮禁用且显示"解决冲突后继续 merge"提示

## Scenario: 并发请求处理
Given 用户快速连续点击"刷新状态"按钮 5 次
When 后端收到 5 个并发状态查询请求
Then 后端通过读锁并行处理且只执行一次实际 git status 命令且返回缓存结果给所有请求且界面只刷新一次

## Scenario: 批量暂存
Given 仓库有 10 个已修改但未暂存的文件
When 用户全选这 10 个文件并点击"暂存"
Then 后端执行一次 git add 命令包含所有 10 个文件路径且暂存成功后所有 10 个文件移入暂存区列表且未暂存列表清空

## Scenario: 提交消息为空
Given 仓库有已暂存但未提交的文件
When 用户在提交消息输入框留空并点击"提交"
Then 提交被拒绝且后端返回 HTTP 400 且不创建 Git 提交且暂存区保持不变且界面显示"提交消息不能为空"提示

## Scenario: 取消暂存
Given 仓库有已暂存但未提交的文件
When 用户选择该文件并点击"取消暂存"
Then 后端执行 git reset -- <file> 且该文件移入未暂存列表且暂存区列表移除该文件且工作区文件内容不变

## Scenario: 回滚已暂存文件（禁用语义）
Given 仓库有已暂存但未提交的文件
When 用户对已暂存文件尝试"回滚变更"
Then "回滚变更"操作被禁用且界面提示"请先取消暂存"且文件内容保持不变

## Scenario: 回滚未跟踪文件（强确认）
Given 仓库有未跟踪文件
When 用户选择该文件并点击"回滚变更"
Then 显示强确认对话框（提示该操作将删除文件）且确认后文件被删除且变更列表中该文件消失

## Scenario: push 无远程
Given 仓库未配置任何远程（git remote 列表为空）
When 用户点击"Push"按钮
Then 界面显示"未配置远程仓库"提示且后端返回 NO_REMOTE 错误且不执行 push 且工作区无变更

## Scenario: 切换不存在的分支
Given 仓库分支列表不包含分支 "no-such-branch"
When 用户请求切换到 "no-such-branch"
Then 后端返回"分支不存在"错误（HTTP 404 / BRANCH_NOT_FOUND）且界面显示错误提示且当前分支保持不变且工作区无变更

## Scenario: 创建分支并切换
Given 仓库当前在 main 分支且工作区干净
When 用户输入新分支名 "feature-x" 并勾选"创建后切换"
Then 后端执行 git checkout -b feature-x 且当前分支变为 feature-x 且分支列表新增 feature-x 且后续提交记录在 feature-x 分支上

## Scenario: reset 无提交时
Given 仓库已 git init 但无任何提交且工作区有未跟踪文件
When 用户尝试执行 Reset --soft 或 Reset --mixed
Then Reset 操作被禁用且后端返回"仓库无提交"错误（HTTP 422 / EMPTY_REPO）且不执行 reset 且工作区无变更

## Scenario: Diff 不存在的路径
Given 仓库已打开且变更文件列表已加载
When 用户请求查看一个仓库中不存在的路径的 Diff
Then 后端返回"文件不存在"错误（HTTP 404）且界面显示错误提示且 Diff 视图不渲染且应用不崩溃

## Scenario: 分支名含特殊字符
Given 仓库存在分支名包含空格、#、中文等特殊字符的本地分支
When 用户在分支列表中选择该分支并执行"智能切换"
Then 切换成功且当前分支名完整正确显示且 HEAD 指向该分支且后续状态查询与提交操作正常

## Scenario: 非 UTF-8 文件名
Given 仓库存在文件名使用非 UTF-8 编码（如 Windows GBK 或 Latin-1）的文件且有该文件的变更
When 用户打开仓库并执行状态查询和 Diff 和提交
Then 状态查询返回该文件名且应用不崩溃且 Diff 视图可打开或显示"无法渲染"提示且提交成功

### 1. 项目选择

#### 路径选择 Modal

**交互设计**（参考 RepoHarbor FolderPickerModal，重新设计为 Vue + Element Plus 版本）：

- **主方案**：后端目录浏览 API（`/api/fs/browse`）驱动的自定义 Modal（跨平台兼容）
  - 驱动器选择器（Windows）/ 根目录（Linux/macOS）
  - 面包屑导航（显示当前路径层级）
  - 目录列表（仅显示文件夹）
  - 搜索过滤
  - 最近路径快捷选择
  - 路径手动输入框
  - 确认/取消按钮
- **增强方案**：浏览器原生 `showDirectoryPicker()` API（仅 Chromium 环境），不支持时自动降级到主方案

#### 项目打开流程

1. 用户点击"打开项目"
2. 显示路径选择 Modal
3. 用户选择一个目录路径
4. 后端验证路径是否为 Git 仓库（检查 `.git` 目录）
5. 如果不是 Git 仓库，提示用户是否初始化
6. 如果是 Git 仓库，加载仓库信息（当前分支、状态、远程等）
7. 保存到最近项目列表
8. 进入主界面

### 2. 仓库状态显示

#### 变更文件列表

- **数据来源**：`git status --porcelain=v1`（或 `--porcelain=v2`）
- **文件分类**：
  - 已修改（Modified）— 工作区已修改但未暂存
  - 已暂存（Staged）— 已暂存但未提交
  - 未跟踪（Untracked）— 新文件未被 Git 跟踪
  - 已删除（Deleted）— 已删除
  - 已重命名（Renamed）— 已重命名
  - 冲突（Conflicted）— 合并/rebase 冲突
- **显示方式**：树形列表，按状态分组
- **文件状态标识**：颜色 + 图标 + 文字标签
- **刷新方式**：用户手动刷新 + Git 写操作完成后自动刷新（Phase 1 不做文件系统实时监听）
- **分页显示**：变更文件超过 100 个时分页，每页 100 个
- **状态解析**：统一 `git -c core.quotepath=false status --porcelain=v1 -M`（非 ASCII 路径原始 UTF-8；-M 启用重命名检测）

#### 暂存区面板

- 左侧：未暂存变更列表
- 右侧：已暂存变更列表
- 支持拖拽暂存/取消暂存
- 支持全文件暂存和批量暂存
- 支持行级暂存（Phase 2）

### 3. 提交操作

#### 全文件提交

1. 用户选择文件（单个或多个，支持全选批量暂存）
2. 点击"暂存"按钮，后端执行 `git add <file1> <file2> ...`（单次调用批量暂存）
3. 在提交消息输入框中输入提交消息
4. 可选：填写详细描述（多行）
5. 点击"提交"按钮
6. 后端执行 `git commit -m "<message>"`
7. 提交后清空暂存区，刷新变更列表

#### 行级暂存（Phase 2）

**核心流程**（参考 rebased `GitStageLineStatusTracker`）：

1. 用户在 Diff 视图中查看文件变更
2. 在并排 Diff 视图中，选择特定行范围
3. 点击"暂存选中行"按钮
4. 后端执行 `git apply --cached --unidiff-zero` 应用选中的 patch
   - **不使用 `git add -p`**：避免交互式管道复杂性，更适合程序化控制
   - 前端构建 unidiff 格式 patch，后端通过 stdin 传入 `git apply`
5. Diff 视图更新，显示暂存/未暂存状态
6. 可对选中行执行：暂存、取消暂存、回滚

**Diff 视图行级操作**：

- 行选择：鼠标点击选择单行，拖拽选择多行
- 行状态标识：
  - 绿色背景：新增行（仅在工作区）
  - 红色背景：删除行（仅在 HEAD）
  - 蓝色背景：已暂存的变更行
  - 黄色背景：选中行
- 操作按钮：暂存选中行、取消暂存选中行、回滚选中行

#### 提交消息

- 支持单行标题和多行描述
- 支持 fixup/squash 前缀补全（Phase 3）
- 支持 Co-authored-by 等尾注
- 提交历史消息复用（从最近提交中选择）

### 4. 分支操作

#### 分支列表

- **本地分支**：当前分支高亮，其他分支列表
- **远程分支**：远程跟踪分支列表
- **分支搜索**：按名称过滤
- **分支信息**：最后提交日期、提交者、提交消息

#### 分支切换（智能 checkout）

**API**：`POST /api/repos/{id}/branches/checkout`

**请求体**：
```json
{
  "branch": "feature-branch",
  "strategy": "smart" | "force" | "none",
  "on_conflict": "abort" | "keep_stashed"
}
```

**响应**：
```json
{
  "success": true,
  "branch": "feature-branch",
  "had_changes": true,
  "stash_id": "stash@{0}",
  "stash_created": true,
  "unstash_success": true,
  "conflicts": []
}
```

**流程**（参考 rebased `GitCheckoutOperation`，带边界处理的显式状态机）：

1. 用户选择目标分支（先 `git rev-parse --verify` 校验存在；merge/rebase 进行中拒绝切换）
2. 检查工作区是否有未提交变更；记录 `git rev-parse -q --verify refs/stash` 作为 stash 基线
3. 如果有未提交变更：
   - 显示智能操作对话框：
     - **智能切换**（推荐）：stash → checkout → unstash
     - **强制切换**：`git checkout --force`
     - **取消**
4. 执行智能切换：
   a. 空仓库（无 HEAD）时跳过 stash（`git stash` 在 unborn 分支必然失败），仅对未跟踪文件直接 checkout
   b. `git stash push -u`（含未跟踪文件），stash 后再次校验"确实新建了 stash"才允许后续 pop
   c. `git checkout <target-branch>`
   d. `git stash pop --index`（pop 冲突时不会 drop stash，数据安全）
   e. 如果 pop 产生冲突：
      - on_conflict=abort：`git checkout -f` 回滚到原分支（丢弃冲突标记），恢复 stash；若仍失败返回 stash_id 绝不 drop
      - on_conflict=keep_stashed：保持 stash 不 pop，返回 conflicts 和 stash_id
5. 如果没有未提交变更，直接 `git checkout <target-branch>`
6. 切换后刷新仓库状态（响应含 `final_state: restored | kept_stashed | rolled_back`）

**失败回滚**：
- stash 创建后 checkout 失败：先清冲突标记再 `git stash pop` 恢复工作区
- checkout 成功但 unstash 失败：返回 stash_id，通过 Stash 恢复子集入口恢复，绝不 drop

#### 创建新分支

- 输入分支名称
- 选择起点（当前 HEAD / 其他分支 / 特定提交）
- 可选：自动切换到新分支
- 执行 `git checkout -b <branch> <start-point>` 或 `git branch <branch> <start-point>`

#### 删除分支

- 检查分支是否已合并
- 未合并时显示未合并提交列表，要求确认
- 已合并：`git branch -d <branch>`
- 强制删除：`git branch -D <branch>`

### 5. Diff 查看器

#### 文件级 Diff

- **并排对比**：左侧 HEAD 版本，右侧工作区版本
- **双模式**：Phase 1 支持两种对比模式——**Unstaged vs HEAD** 与 **Staged vs HEAD**；**Unstaged vs Staged**（工作区 vs 暂存区）为"暂存后外部修改"场景的验收依据；三侧 Diff（HEAD vs Staged vs Local）属 Phase 2
- **行级标识**：
  - 新增行：绿色背景
  - 删除行：红色背景
  - 修改行：黄色背景
- **行号**：显示两侧行号
- **语法高亮**：仅常见语言轻量关键词着色（可选，设置中可关闭），不做 IDE 级语法高亮
- **行级操作**：选择行范围后可暂存/取消暂存/回滚（Phase 2）
- **性能优化**：大文件（>1000 行变更）使用虚拟滚动，仅渲染可见区域；渲染起点用 `performance.mark` 测量

#### 暂存区 Diff

- **Staged vs HEAD**：查看已暂存的变更
- **Unstaged vs Staged**：查看未暂存的变更
- **三侧 Diff**（Phase 2）：HEAD vs Staged vs Local

### 6. 远程操作

#### 凭证检测（警告制）

- **检测时机**：用户首次执行 push/pull/fetch/clone 操作前
- **检测内容**（静态检查仅作快速否定，不作为通过依据）：
  - SSH key 是否存在（`~/.ssh/id_rsa`、`~/.ssh/id_ed25519`，含自定义路径与 `~/.ssh/config` 指定）
  - credential helper 是否配置（`git config --get credential.helper`）
  - SSH agent 是否已加载 key（`ssh-add -L`）
  - 从远端 URL 解析协议与 host，区分 HTTPS/SSH 分支检测
- **检测结果**：
  - 已配置：不显示警告，继续执行操作
  - 未配置：显示"未检测到 Git 凭证配置"**警告提示**（提供"查看配置指南"链接），**不阻断操作**
- **最终判定**：git 认证错误（`GIT_TERMINAL_PROMPT=0` + `GIT_SSH_COMMAND="ssh -o BatchMode=yes -o ConnectTimeout=5"` 下执行失败）映射为 `GIT_ERROR`/认证失败提示，本地仓库状态无变化

#### fetch/pull/push

- **fetch**：`git fetch <remote>`，更新远程跟踪分支
- **pull**：`git pull <remote> <branch>`，支持 `"strategy": "merge"|"rebase"|"ff_only"`（`--rebase` / `--ff-only` 均为单参数），strategy 默认遵循仓库 `pull.rebase` 配置；本地有未提交变更时提示先提交或 stash（返回 `WORKSPACE_DIRTY` 提示）
- **push**：`git push <remote> <branch>`，无 upstream 时自动追加 `-u`
  - 支持 `--force-with-lease` 选项（推荐默认）
  - 支持 `--force` 选项（前端需二次确认；与 force_with_lease 互斥）
- **凭证**：所有命令注入 `GIT_TERMINAL_PROMPT=0` + `GIT_SSH_COMMAND`；检测到凭证未配置时显示警告但不阻断
- **超时**：120s

### 7. 基本 Merge

- **合并分支**：`git merge --no-ff <branch>`（默认创建 merge commit，与 JetBrains 系行为一致），支持 `mode: ff | no_ff | ff_only` 三值
- **非冲突场景**：自动合并成功，创建 merge commit
- **冲突场景**（Phase 1）：显示冲突文件列表 + "Merge in progress" 状态标签 + 提交按钮禁用 + 提供**中止合并**按钮（`git merge --abort`，安全恢复不丢提交）；三路冲突解决组件属 Phase 2

### 8. Clone

- **输入**：远程仓库 URL + 本地目标路径
- **前置校验**：目标路径已存在且包含文件时拒绝（返回 409），提示选择其他路径
- **执行**：`git clone <url> <path>`
- **超时**：120s
- **完成后**：自动打开克隆的仓库，并写入最近项目列表（最小持久化）

### 9. Git 写操作锁机制

**锁策略**（参考 rebased `GitCommand`）：

- **写锁命令**（互斥执行）：
  - commit, checkout, merge, rebase, reset, stash, cherry-pick, revert, fetch, pull, push, clone, merge --abort
- **读锁命令**（可并行执行）：
  - status, log, diff, branch --list, tag --list, show
- **实现**：`tokio::sync::RwLock` 按仓库维度加锁 + `Semaphore` 限制并发 Git 进程数（默认 4）；**获取顺序固定为先 permit 后 repo 锁**，避免环形等待死锁
- **超时**：写操作默认 15s 超时（简单操作），120s（fetch/push/pull/clone），超时后释放锁并返回 504；等锁超时与命令执行超时分别定义
- **index.lock 处理**：见 API 设计 - index.lock 策略（`.git/index.lock` 仅探测，进程间互斥用独立锁文件）
- **CPU 密集操作**：diff/status 输出解析、大 JSON 序列化、`dunce::canonicalize` 等同步操作使用 `tokio::task::spawn_blocking`（current_thread runtime 下 blocking 池可用），禁止阻塞事件循环
- **状态缓存（singleflight）**：per-repo `StatusCache { last: RwLock<Option<(Instant, StatusResult)>>, inflight: RwLock<Option<共享 future>>, dirty: AtomicBool }`；GET status 缓存有效且未 dirty → 直接返回；有在途请求 → 共享同一 future 等待（请求合并）；否则执行一次 git status 并写缓存；**所有写操作统一置 dirty**；前端"刷新"按钮做 ~300ms 去抖

## 非功能约束

### 安全防护

#### 路径遍历防护

- 所有接受路径参数的 API 端点必须校验路径在项目仓库目录内
- 使用 `std::fs::canonicalize` 规范化路径后与仓库根路径比较
- 拒绝包含 `..` 的路径遍历尝试
- 使用 `dunce` crate 处理 Windows UNC 路径（`\\?\C:\...`）

#### Git 命令注入防护

- **禁止** shell 字符串拼接执行 Git 命令（如 `format!("git commit -m {}", message)`）
- **必须**使用 `tokio::process::Command` 参数数组模式（如 `tokio::process::Command::new("git").args(["commit", "-m", message])`）
- 所有用户输入作为独立参数传递，不经过 shell 解析
- **禁止**在 async 上下文中使用 `std::process::Command`（会阻塞 Tokio 运行时）

#### 网络安全

- HTTP 服务器绑定 `127.0.0.1`，不接受外部连接
- 不实现认证机制（仅本地访问）
- CORS 策略仅允许 `http://127.0.0.1:*`

#### CSRF / DNS rebinding 防护

- 写操作 API（POST/PUT/DELETE）校验自定义 Header `X-Heimdall-CSRF: 1`（无会话场景下这是唯一防线，必须强校验）
- 校验 Host 头：仅接受 `127.0.0.1:<port>` 与 `localhost:<port>`，防御 DNS rebinding
- 服务启动时生成随机 token 注入首页 HTML，后续 API 请求需携带该 token（double-submit cookie / 启动 token 模式），防御跨站简单请求
- 前端 axios 封装自动添加上述 Header/token

#### 请求体大小限制

- 请求体最大 1MB（Axum `DefaultBodyLimit` 中间件）
- 超过限制返回 413 Payload Too Large

### 前端架构

#### API 请求层（axios 封装）

- **统一 baseURL**：`http://127.0.0.1:<port>/api`
- **请求拦截器**：自动添加 `X-Heimdall-CSRF: 1` Header
- **响应拦截器**：
  - 2xx：返回 `response.data`
  - 4xx/5xx：解析 `{ "error": { "code": "...", "message": "..." } }`，通过 Element Plus `ElMessage.error()` 显示 `message`
  - 网络错误：显示"无法连接到服务器"提示
- **重试**：GET 请求失败自动重试 1 次（500ms 后）

#### 状态管理（Pinia Store）

| Store | 职责 |
|-------|------|
| `useProjectStore` | 项目列表、当前项目、视图状态、项目打开/关闭 |
| `useRepoStore` | 仓库状态、分支、提交历史、提交/暂存/回滚、reset、merge、stash 恢复 |
| `useDiffStore` | Diff 数据、行选择状态、Diff 模式 |
| `useRemoteStore` | fetch/pull/push、远程列表、凭证检测 |
| `useUiStore` | 面板布局、主题、加载状态 |

#### 路由（vue-router）

| 路径 | 组件 | 说明 |
|------|------|------|
| `/` | `ProjectList` | 项目选择/最近项目列表 |
| `/repo/:id` | `RepoView` | 仓库管理主界面 |
| `/settings` | `Settings` | 设置页面 |

#### 组件清单（Phase 1）

| 组件 | 说明 |
|------|------|
| `FolderPickerModal` | 路径选择 Modal（参考 RepoHarbor） |
| `ChangeFileList` | 变更文件列表（按状态分组，支持分页） |
| `StagedFileList` | 已暂存文件列表（支持批量操作） |
| `DiffViewer` | 并排 Diff 查看器（自研，基于 diff 库，虚拟滚动，staged/unstaged 双模式） |
| `BranchSelector` | 分支列表、创建和切换（含智能 stash 对话框） |
| `CommitEditor` | 提交消息编辑器 |
| `CommitHistory` | 提交历史简要列表（分页加载） |
| `RemotePanel` | 远程操作面板（fetch/pull/push + 策略选择 + force 选项） |
| `MergeDialog` | 合并分支对话框（mode 选择 + 中止合并按钮） |
| `CloneDialog` | 克隆远程仓库对话框 |
| `CredentialWarning` | 凭证未配置警告组件（不阻断） |
| `StashRestorePanel` | Stash 恢复子集入口（查看/应用/删除 stash，智能 checkout 冲突恢复） |

### 内存

- 后端进程 RSS < 50MB（不含浏览器内存与 git 子进程，按约束 #1 口径测量）
- 基线内存（无项目打开时）Linux < 10MB、Windows/macOS ≤ 12MB
- 单项目内存增量 < 20MB
- 大型仓库（>10k 文件）内存增量 < 30MB
- 不使用内存索引（如 rebased 的 GitLogIndexer），改用按需查询

### 性能

- 仓库状态刷新：< 500ms（中型仓库，<10k 文件，SSD 存储）
- Diff 生成：< 200ms（单文件）
- Diff 渲染：< 200ms（5000 行文件，500 行变更）
- 分支切换：< 2s（含 stash/unstash）
- API 响应：< 100ms（不含 Git 命令执行时间）
- 大型仓库状态查询：< 3s（50000 文件）
- Clone 操作：120s 超时

### 跨平台

- Windows 10/11
- Linux（主流发行版）
- macOS 12+
- 路径处理：自动识别 Windows（`C:\`）和 Unix（`/`）路径格式
- Git 路径检测：优先使用系统 PATH 中的 git，可配置自定义路径

## 交互差异说明（Web vs 桌面）

| 方面 | 桌面（rebased） | Web（Heimdall） | 说明 |
|------|-----------------|-----------------|------|
| 路径选择 | 原生文件对话框 | 浏览器降级 Modal | 参考 RepoHarbor FolderPickerModal |
| 编辑器 | IntelliJ 编辑器 | 无（Diff 仅查看 + 行级暂存/回滚，不做内容编辑） | 行级暂存通过 Diff 视图操作（Phase 2） |
| 快捷键 | IntelliJ 快捷键 | 浏览器快捷键 | 部分 Ctrl 组合键受限 |
| 多窗口 | 支持多窗口 | 浏览器标签页 | 同一后端实例仅一个活动仓库，多标签页不得并行打开不同仓库 |
| 通知 | IntelliJ 通知 | Web 通知/Toast | Element Plus Notification |
| 右键菜单 | Swing 弹出菜单 | Web 右键菜单 | Element Plus Dropdown |

## 数据存储差异

| 数据 | 桌面（rebased） | Web（Heimdall） | 说明 |
|------|----------------|-----------------|------|
| 项目列表 | IntelliJ 项目模型 | 后端 JSON 文件 | `~/.heimdall/projects.json` |
| 视图状态 | IntelliJ 状态服务 | 后端 JSON 文件 | 按项目路径哈希存储 |
| 用户偏好 | IntelliJ 设置 | 后端 JSON 文件 | `~/.heimdall/settings.json` |
| Git 凭证 | IntelliJ 凭证存储 | OS keychain/credential helper | 通过 git credential helper |

## 交付计划

### Phase 1（MVP）— 12 项功能

1. 项目选择（路径选择 Modal）+ git init
2. 仓库状态显示（变更/暂存/未跟踪文件列表，支持分页）
3. 基本提交（全文件/批量暂存/取消暂存）+ 文件回滚（discard，按状态定义语义）
4. 分支列表、创建和切换（含智能 stash，事务性设计）
5. 基本 Diff 查看器（并排对比，文件级，staged/unstaged 双模式，虚拟滚动）
6. 远程操作（fetch/pull/push，pull 支持 merge/rebase/ff-only 策略，含 force/force-with-lease）
7. Reset（--soft/--mixed）
8. 提交历史查看（git log --pretty=format，分页）
9. 基本 Merge（默认 --no-ff）+ merge --abort 逃生路径
10. Clone（克隆远程仓库，目标路径已存在时拒绝）
11. 最小凭证检测（警告制，不阻断）
12. Stash 最小恢复子集（查看/应用/删除 stash，供智能 checkout 冲突恢复）

### Phase 2 — 9 项功能

13. 行级暂存（`git apply --cached --unidiff-zero`）
14. 三路冲突解决（三栏 Web Diff/Merge 组件）
15. Git 日志图（提交历史可视化）
16. Stash 管理（完整 UI：stash/unstash/drop）
17. Tag 管理（创建/删除/推送）
18. Blame/Annotate（行级 blame）
19. Reset（--hard）
20. 项目历史管理（最近项目列表持久化、视图状态还原）
21. 分支删除（含未合并分支的确认流程）

### Phase 3 — 8 项功能

22. Cherry-pick
23. 交互式 Rebase（pick/reword/fixup/squash/drop）
24. Worktree 支持
25. 子模块支持
26. 远程仓库管理（添加/删除/重命名远程）
27. Revert
28. .gitignore 管理
29. Commit 搜索

## Requirement: build-install-wizard 构建与发行

Heimdall 的 Windows 发行对标 rebased（`D:\OpenSource\DetachHead\rebased`）的「构建、安装向导」规格（**精简版**：借鉴 NSIS MUI2 向导框架，不复制 IntelliJ 专属的文件关联/PATH/右键菜单/旧版本枚举等机制）：**便携版（zip 目录结构包）+ NSIS 安装向导（.exe）**双形态。构建脚本一键产出两种分发产物。发行目标平台为 **Windows**；Linux/macOS 保持直接运行二进制（不做安装器）。

### 构建脚本

- 仓库根提供 `scripts/build-dist.sh`（bash，与项目现有 bash 生态一致；Windows 上经 Git Bash 运行），一键完成：
  1. 校验前后端版本一致（沿用 `run-verification.sh` 的版本校验逻辑，后端 `backend/Cargo.toml` 与前端 `frontend/package.json` 的 `version` 必须相同）；版本号从这两个文件读取，**不依赖 git 仓库存在**（直接下载源码包亦可构建）
  2. 构建前端并内嵌：`npm run build`（产物到 `frontend/dist/`）→ `cargo build --release`（**单次**，rust-embed 在编译时读取 `frontend/dist/` 内嵌；不做冗余的两次 cargo build）
  3. 打包便携版 zip（`release/heimdall-<version>-win-x64.zip`，目录结构包）
  4. 用 NSIS 编译安装器（`release/heimdall-setup-<version>-win-x64.exe`）
  5. 为 zip 与 exe 生成同名 `.sha256` 校验和文件（对标 rebased `upload_ide` 的 checksum 步骤）
- **产物输出目录**：`release/`（仓库根，gitignore，不入库），与 `frontend/dist/`、`backend/target/` 完全隔离
- **NSIS 前置依赖**：构建脚本启动时检测 PATH 中 `makensis`；缺失时输出错误指引「未检测到 NSIS，请从 nsis.sourceforge.io 下载 NSIS 3.x 并加入 PATH」并以非零退出码退出；不自动下载（对标 rebased 的内部制品源外部不可用）
- **前置依赖**：Rust 工具链（`cargo`）、Node.js（`npm`）、bash（Git Bash）
- **失败语义**：构建脚本任一步骤失败（前端构建失败/NSIS 编译失败）时以非零退出码退出并输出明确错误信息，不自动清理已产出文件（便于排查），错误信息中提示残留路径
- **CI 集成**：`.github/workflows/ci.yml` 在 windows runner 上执行 `scripts/build-dist.sh`，将 `release/` 下 zip/exe/sha256 上传为 artifact（不自动创建 GitHub Release）
- **版本号单一源**：`backend/Cargo.toml` 与 `frontend/package.json`（沿用现有约定，`RELEASING.md` 同步更新构建步骤）

### 图标资源

- 本 change 产出一份占位图标 `assets/heimdall.ico`（多尺寸），作为安装器图标、卸载器图标、快捷方式图标、便携版目录图标的统一来源
- NSIS 向导引用：`MUI_ICON`（install ico）、`MUI_UNICON`（uninstall ico）；后续可替换为专业设计

### 发行形态

| 形态 | 文件 | 内容 |
|------|------|------|
| 便携版 | `heimdall-<version>-win-x64.zip` | 目录结构包：`heimdall/` 内含 `heimdall.exe` + `README.txt`（使用与配置说明）+ 图标 + `PORTABLE.txt`（数据位置提示） |
| 安装包 | `heimdall-setup-<version>-win-x64.exe` | NSIS 安装向导，释放安装目录（`heimdall.exe` + `Uninstall.exe` + 图标 + README） |

体积预估：便携版 zip 约 2MB（单 exe ~2.7MB 压缩后），安装器 exe 约 3.5MB（NSIS LZMA 压缩开销），符合 Heimdall「极小分发」定位。

### 便携版（免安装）

- 解压 zip 后得到 `heimdall/` 目录，直接运行 `heimdall.exe` 即可启动本地服务并自动打开浏览器，**无需安装、无注册表写入、无系统目录改动**
- 便携版与安装版共享同一份 `heimdall.exe` 二进制（构建脚本产出单一 exe，两种形态均引用该文件，**不重复构建**），程序数据同样写入 `~/.heimdall/`
- 便携版不提供卸载器；删除目录即完成移除。解压目录含 `PORTABLE.txt`，明示：① 程序数据存于 `~/.heimdall/`；② 完全移除需同时删除解压目录与 `~/.heimdall/`；③ 可用 `scripts/cleanup-portable.sh` 一键清理（删除解压目录 + `~/.heimdall/`）
- 便携版与安装版同时运行时：端口冲突由应用层随机端口兜底、`~/.heimdall/` 跨进程锁由 `locks.rs` 已有机制保证；**不建议同时运行**（数据并发写存在风险，属应用层职责）
- 便携版 zip 解压的覆盖行为由用户解压软件决定，Heimdall 不控制；建议解压到空目录

### 安装向导（NSIS）

**技术栈**：NSIS + MUI2（对标 rebased `build/conf/nsis/idea.nsi` 的向导框架，精简实现）。

**向导页面**：
1. **欢迎页**
2. **语言选择**：简体中文 + English 两种；默认按系统 UI 语言自动选择（`System::Call kernel32::GetUserDefaultUILanguage` 检测，**任一中文变体** `PRIMARYLANGID == LANG_CHINESE_*` → 简体中文，否则 English——含繁体/新加坡中文；日文/韩文/法文等一律 English）；用户在语言下拉框可切换，切换后文案即时切换且**已填路径/已勾选选项状态保留**（NSIS MUI2 默认保留控件状态）
3. **安装路径选择**：默认 `%LOCALAPPDATA%\Programs\Heimdall`（user 级，免 UAC）；用户可浏览选择；目标目录非空时给出明确提示并阻止继续（对标 rebased `OnDirectoryPageLeave`/`isDirEmpty`/`choose_empty_folder`）。**仅支持 user 级安装**（`%ProgramFiles%` 路径不支持，需管理员手动安装；D13 UAC 提权为 Non-goal）
   - **非空判定口径**：目录中除系统隐藏文件（`.DS_Store`、`Thumbs.db`、`desktop.ini`）外无其他文件视为空；含只读文件视为非空
   - 路径含中文/空格/Unicode 可正常安装；超长路径（>260，NSIS MAX_PATH）为已知限制
   - 路径在无写入权限/只读目录时提示「无法写入该目录」并阻止继续；网络盘（UNC）标注为已知限制
   - **磁盘空间检查**：安装前检查目标盘剩余空间（对标 rebased `CheckAvailableDiskSpace`，`kernel32::GetDiskFreeSpaceEx`），不足时提示「磁盘空间不足」并阻止继续
4. **安装选项**：创建开始菜单快捷方式（可选勾选，默认勾选）；创建桌面快捷方式（可选勾选，默认勾选）
5. **正在安装**：进度页，释放安装目录（`heimdall.exe` + 卸载器 `Uninstall.exe` + 图标 + README）
6. **完成页**：可勾选「运行 Heimdall」（默认勾选）

**安装行为**：
- 写系统卸载记录：`HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Heimdall`（仅 HKCU，D13 UAC 提权为 Non-goal），含 `DisplayName`、`UninstallString`、`DisplayVersion`、`Publisher`、`InstallLocation`、`DisplayIcon`（指向 `$INSTDIR\heimdall.exe,0`）
- 注册安装路径记录：`HKCU\Software\Heimdall\InstallDir` → 安装目录
- 支持静默安装：`/S /D=<path>`（NSIS 原生静默 + 目录覆盖参数；**`/D` 必须为命令行最后参数，路径含空格也不加引号**，示例：`heimdall-setup.exe /S /D=C:\Program Files\Heimdall`；rebased 额外的 `/CONFIG=` 静默配置文件机制因 Heimdall 无安装选项配置需求不实现）
- UAC 提权：**Non-goal**（D13）。仅支持 user 级安装（`RequestExecutionLevel user`，默认路径免 UAC）；`%ProgramFiles%` 路径不支持，注册表全部 HKCU 无 HKLM 分支

**升级安装（检测旧版）**：
- 安装向导启动时读取注册表 `HKCU\Software\Heimdall\InstallDir`，检测到已安装旧版本时显示提示「检测到已安装版本 <版本>，建议先卸载旧版」并提供「自动卸载旧版后继续」按钮（对标 rebased `uninstallOldVersionDialog` 简化版）
- 旧版未运行时：用户确认后自动以静默方式卸载旧版（`<旧安装目录>\Uninstall.exe /S`），再继续安装新版
- 旧版运行中：先按「进程处理」规则提示用户关闭，关闭后继续自动卸载
- 升级不影响 `~/.heimdall/` 程序数据（卸载旧版时静默卸载默认保留数据）

**已知限制（不实现）**：
- 安装中断（用户中途取消）不自动回滚：NSIS 生态普遍不做安装事务回滚，已释放文件与注册表记录可能残留，提示用户手动清理残留目录
- 不支持多版本共存与数据隔离：`~/.heimdall/` 为全局共享目录，卸载任一版本勾选删除数据会影响所有版本

**非目标（本次不实现）**：
- 仅 x64（`win-x64` 文件名），不支持 Windows aarch64（留待后续）
- 仅 Windows 上构建，不支持 Linux/macOS 交叉产出 Windows exe
- 不实现代码签名：无证书，SmartScreen 首次运行警告由用户手动越过（影响安装向导首次启动的验收方式）
- 不实现文件关联/右键菜单/PATH 更新（IntelliJ 专属集成，Heimdall Web 工具不适用）
- 不实现 winget/homebrew 发布渠道与自动更新机制
- 静默卸载不提供删除数据参数（需删除数据请使用交互式卸载）

### 安装/卸载时的进程处理

统一策略：**仅提示用户手动关闭，不自动 kill**（Git 写操作如 commit/merge/stash 中被 kill 会丢失数据，数据安全优先）。检测实现用 NSIS 原生 `nsExec::ExecToStack` 调 PowerShell `Get-Process` 按路径匹配（`$_.Path -eq`）判断，不依赖第三方插件。

- **卸载时**：卸载器启动后检测运行进程，检测范围限于安装目录内的 `heimdall.exe`（路径匹配 `$INSTDIR\heimdall.exe`）。检测到运行时显示对话框「Heimdall 正在运行。关闭应用程序并重试，或取消卸载」；用户关闭后重试继续，或取消中止卸载。便携版/被重命名的 heimdall 不在检测范围，不影响安装版卸载。
- **安装时（检测旧版运行）**：升级/覆盖安装场景下，检测到旧版本 Heimdall 运行时提示用户手动关闭（不提供自动结束按钮），关闭后继续；不强制终止以免丢失用户数据。

### 卸载

**卸载器**：`Uninstall.exe`（由安装器写入 `$INSTDIR\`，并在开始菜单生成卸载入口；系统「应用和功能」列表通过注册表记录可见，可从列表触发卸载）。

**卸载流程**：
1. 确认卸载目录正确（校验 `$INSTDIR\heimdall.exe` 存在，否则提示卸载器被移动）
2. **检测并处理运行中的 Heimdall 进程**（见「安装/卸载时的进程处理」）：仅提示用户手动关闭后重试，**不自动 kill**；取消则中止卸载
3. **确认是否删除程序数据**（对标 rebased `un.ConfirmDeleteSettings`/`DeleteSettings.ini`）：
   - 显示卸载选项页：「删除 Heimdall 程序数据（项目列表与设置）」复选框，**默认不勾选**（单次确认，不二次弹窗，对标 rebased）
   - 勾选后删除 `~/.heimdall/` 目录（项目列表、视图状态、设置）；若目录内文件被占用（如便携版正在运行）导致删除失败，提示「部分数据文件被占用，无法删除，请手动关闭相关程序后重试」且**不中断卸载**（注册表/快捷方式/安装目录仍清理），最终提示残留路径
   - 不勾选则保留，提示用户数据位置
   - 若 `~/.heimdall/` 不存在（用户已手动删除/移动），静默跳过数据删除步骤，不报错
4. 删除安装目录（`$INSTDIR` 全部文件 + 卸载器自身）
5. 清理注册表：删除卸载记录（`CurrentVersion\Uninstall\Heimdall`）、安装路径记录（`Software\Heimdall`）、开始菜单/桌面快捷方式
6. 刷新 Shell 图标

**卸载时进程检测策略**：检测范围限于**安装目录内**的 `heimdall.exe`（路径匹配 `$INSTDIR\heimdall.exe`）；便携版/被重命名的 heimdall 不在检测范围，不影响安装版卸载。实现用 NSIS 原生 `nsExec::ExecToStack` 调 PowerShell `Get-Process` 按路径匹配（`$_.Path -eq`）检测，不依赖第三方插件。

**卸载竞态已知限制**：进程检测与文件删除之间存在竞态窗口，用户在此窗口内启动 heimdall 可能导致部分文件删除失败；卸载器遇到删除失败时跳过该文件并提示用户手动删除。

### 静默安装/卸载

- 安装：`heimdall-setup.exe /S /D=<path>`（静默安装到指定路径，默认路径可省略 `/D`；`/D` 为最后参数、路径不加引号）
- 卸载：`Uninstall.exe /S`（静默卸载，数据删除确认默认保留——静默模式下不删除 `~/.heimdall/` 数据；**不提供静默删除数据参数**，需删除数据请使用交互式卸载）

### Scenario: 一键构建便携版与安装包（A1a）

Given 开发机已安装 Rust 工具链、Node.js 与前端依赖，且前后端版本号一致，PATH 中存在 NSIS `makensis`
When 用户运行一键构建脚本（`scripts/build-dist.sh`）
Then 脚本依次完成版本校验、前端构建并内嵌（`npm run build` → `cargo build --release`）、打包，并产出 `release/heimdall-<version>-win-x64.zip`（便携版）与 `release/heimdall-setup-<version>-win-x64.exe`（安装包）两个产物，且产物文件存在、非空

### Scenario: 构建产物版本一致性与校验和（A1b/A1c）

Given 前后端版本一致（如 0.1.0）
When 用户运行构建脚本成功
Then 产物文件名中的 `<version>` 与 `backend/Cargo.toml`/`frontend/package.json` 的 version 字段一致，且每个产物旁生成同名 `.sha256` 校验和文件，校验和内容与产物实际内容匹配（`sha256sum -c` 通过）

### Scenario: 构建脚本失败与 NSIS 缺失（A12）

Given 开发机未安装 NSIS（`makensis` 不在 PATH），或前端构建/NSIS 编译将要失败
When 用户运行构建脚本
Then 脚本检测到 NSIS 缺失时输出「未检测到 NSIS，请从 nsis.sourceforge.io 下载 NSIS 3.x 并加入 PATH」指引并以非零退出码退出；任一步骤失败时以非零退出码退出并输出明确错误信息，且不自动清理已产出文件（错误信息中提示残留路径）

### Scenario: 便携版免安装运行（A2）

Given 用户已解压 `heimdall-<version>-win-x64.zip` 得到 `heimdall/` 目录（含 `heimdall.exe`、`README.txt`、`PORTABLE.txt`、图标）
When 用户直接运行目录内的 `heimdall.exe`
Then Heimdall 本地服务启动并在默认浏览器打开主界面，全程无需安装、无注册表写入，且 `~/.heimdall/` 数据目录正常创建；`PORTABLE.txt` 内容明示数据位置与完全移除方法

### Scenario: 便携版数据清理脚本（D11 验收）

Given 用户已运行过便携版且 `~/.heimdall/` 有数据
When 用户运行 `scripts/cleanup-portable.sh <解压目录>`
Then 脚本删除解压目录与 `~/.heimdall/` 数据，输出完成提示

### Scenario: 安装向导语言自动选择（A3a）

Given 用户在 Windows 上启动安装包，系统 UI 语言为简体中文（任一中文变体）
When 安装向导显示
Then 向导界面默认显示简体中文文案；语言下拉框列出「简体中文 / English」两个选项

Given 系统 UI 语言非中文（如日文/英文）
When 安装向导显示
Then 向导界面默认显示 English 文案

### Scenario: 安装向导语言手动切换（A3b）

Given 安装向导已显示且用户已选择安装路径、勾选安装选项
When 用户在下拉框切换语言（如简体中文 ↔ English）
Then 向导全部文案即时切换为所选语言，且已填写的安装路径与已勾选的安装选项状态保持不变

### Scenario: 安装路径选择与空目录校验（A4/A11）

Given 用户在安装向导的路径选择页
When 用户选择一个已存在且非空的目标目录（含除系统隐藏文件外的文件）并点击「下一步」
Then 向导显示「目标目录不为空，请选择空目录」提示并阻止继续；用户选择空目录（或新建目录）后可以继续安装

Given 用户在路径选择页输入含中文/空格的目标路径（如 `C:\Program Files\海姆达尔\`）
When 用户完成安装
Then 安装成功、快捷方式路径正确、卸载能完整清理

Given 用户选择无写入权限/只读目录，或目标盘剩余空间不足
When 用户点击「下一步」或开始安装
Then 向导提示「无法写入该目录」或「磁盘空间不足」并阻止继续

### Scenario: 安装完成与快捷方式（A5a/A5b）

Given 用户在安装向导完成路径选择、安装选项勾选「创建开始菜单/桌面快捷方式」
When 安装进度完成
Then 安装目录包含 `heimdall.exe` 与 `Uninstall.exe`；开始菜单与桌面生成 Heimdall 快捷方式；系统「应用和功能」列表出现 Heimdall 记录（含卸载入口、DisplayIcon 图标）；完成页「运行 Heimdall」勾选后自动启动

### Scenario: 卸载时检测运行进程（A6a）

Given Heimdall 已安装且正在运行（安装目录内 `heimdall.exe` 进程存在）
When 用户从系统「应用和功能」或开始菜单启动卸载器
Then 卸载器检测到 Heimdall 正在运行，显示「Heimdall 正在运行，请关闭后重试」提示；用户关闭 Heimdall 后重试，卸载继续；若用户不关闭并取消，卸载中止且安装目录与数据保持不变

Given 安装版未运行但便携版 Heimdall 正在运行（从其他路径）
When 用户启动安装版卸载器
Then 卸载器不检测便携版进程（检测范围限于安装目录内），安装版卸载正常继续

### Scenario: 安装时检测旧版运行（A6b）

Given 用户已安装旧版本且旧版本 Heimdall 正在运行
When 用户运行新版本安装包
Then 安装向导检测到旧版本运行，提示「检测到旧版本 Heimdall 正在运行，请关闭后重试」；用户关闭后继续，不自动终止进程

### Scenario: 卸载确认删除程序数据（默认保留）（A7）

Given Heimdall 已安装且 `~/.heimdall/` 存在程序数据（项目列表、设置）
When 用户在卸载向导的确认页看到「删除 Heimdall 程序数据（项目列表与设置）」复选框（默认不勾选）
Then 用户直接点击「卸载」后，`~/.heimdall/` 数据被保留；用户勾选该复选框后点击「卸载」，`~/.heimdall/` 数据被删除

Given `~/.heimdall/` 内文件被占用（如便携版正在运行）
When 用户勾选删除数据并卸载
Then 删除失败时提示「部分数据文件被占用，无法删除，请手动关闭相关程序后重试」，且不中断卸载（注册表/快捷方式/安装目录仍清理）

### Scenario: 卸载清理系统记录（A8a/A8b/A8c）

Given Heimdall 已安装（含注册表卸载记录、快捷方式）
When 用户完成卸载（数据删除选项按任意选择）
Then 安装目录被完整删除；系统「应用和功能」列表的 Heimdall 记录消失；`Software\Heimdall` 注册表键被删除；开始菜单与桌面快捷方式被移除

### Scenario: 升级安装（A9）

Given 用户已安装 v0.1.0（注册表 `Software\Heimdall\Install` 存在）且旧版未运行
When 用户运行 v0.2.0 安装包
Then 安装向导检测到已安装版本并提示「检测到已安装版本 0.1.0，建议先卸载旧版」，提供「自动卸载旧版后继续」按钮；用户确认后旧版被静默卸载（`<旧安装目录>\Uninstall.exe /S`），新版安装继续，且 `~/.heimdall/` 程序数据保留

### Scenario: 静默安装与静默卸载（A10）

Given 用户执行 `heimdall-setup-<version>-win-x64.exe /S /D=C:\Program Files\Heimdall`
When 安装完成
Then 无任何 UI 弹出，安装到指定路径（含空格路径不加引号也能正确解析），安装目录内容与交互安装一致

Given 用户执行 `Uninstall.exe /S`
When 卸载完成
Then 无 UI 弹出，安装目录被删除、注册表记录被清理，且 `~/.heimdall/` 数据被保留（静默卸载默认保留数据）

