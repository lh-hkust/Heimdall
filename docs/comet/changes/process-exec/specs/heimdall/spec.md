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

## Requirement: line-staging 行级暂存（Phase 2）

在 Diff 视图中按行选择提交范围，通过 `git apply --cached --unidiff-zero` 应用选中 patch；支持行级暂存、行级取消暂存、行级回滚。不使用 `git add -p`（避免交互式管道复杂性）。**patch 由后端生成**：前端只传 `{path, action, ranges}`（含 side 的绝对文件行号范围），后端基于工作区/staged 内容精确生成 unidiff-zero patch，通过 stdin 传入 `git apply`——避免前端渲染行号在部分暂存/外部修改场景错位。

**API**：`POST /api/repos/{id}/diff/lines`（body `{path, action: stage|unstage|revert, ranges: [{side: "left"|"right", from, to}]}`；action=stage 用 `--cached`、unstage 用 `-R --cached`、revert 用 `-R`；写操作走既有锁机制与 CSRF/Host 校验）

**行级操作边界**：
- 二进制/未跟踪/已删除文件禁用行级操作（后端校验 + 前端禁用）
- 支持跨 hunk 选择（一次 patch 应用多个 hunk）
- 部分暂存状态：行级回滚先对已暂存部分 `-R --cached`、再对未暂存部分 `-R`（两步重算）
- 上下文行（context）可被拖选穿过但不进入 payload（payload 只收 `+`/`-` 行）

**前端交互**：
- 行级选择手势：点击选单行、按住拖拽连选、Shift+点击范围扩展、Ctrl/⌘+点击追加/多段选择
- 工具栏（MainAreaHeader）："暂存选中行"（unstaged 模式）、"取消暂存选中行"（staged 模式）、"回滚选中行"（unstaged 模式，danger）；未跟踪/二进制/已删除文件三键全禁用 + tooltip
- 部分暂存 hunk 头部渲染"已暂存"蓝 chip（无独立三侧组件，hunk 级降级标注）
- 操作后刷新链：调 POST /diff/lines → 刷新状态 → 重载当前文件 diff → 清空选择

### Scenario: 行级暂存选中行
Given 仓库有已修改但未暂存的文件且该文件含多个变更块
When 用户在 Diff 视图中选择某一变更块的行并点击"暂存选中行"
Then 后端执行 `git apply --cached --unidiff-zero` 应用该 patch 且所选行移入已暂存区且未暂存 Diff 中该块消失且所选行在暂存 Diff 中显示

### Scenario: 行级取消暂存
Given 仓库有已暂存的行变更
When 用户在暂存 Diff 视图中选择行并点击"取消暂存选中行"
Then 后端执行反向 patch（`git apply -R --cached`）且所选行移回未暂存区且工作区内容不变

### Scenario: 行级回滚
Given 仓库有已修改但未暂存的文件且该文件含多个变更块
When 用户在 Diff 视图中选择某一变更块的行并点击"回滚选中行"
Then 所选行恢复到 HEAD 版本内容且该行变更从 Diff 消失且工作区其余行不变

### Scenario: 行级暂存——跨 hunk 选择
Given 文件含 3 个变更 hunk 且第 1、3 hunk 被选中（Ctrl+点击多段选择）
When 用户点击"暂存选中行"
Then 一次 `git apply --cached --unidiff-zero` 应用且第 1、3 hunk 移入暂存区且第 2 hunk 保留未暂存

### Scenario: 行级操作——二进制文件禁用
Given 仓库有变更的二进制文件
When 用户打开其 Diff 并尝试行级操作
Then 行级操作按钮禁用且后端拒绝返回 400 且文件无变化

### Scenario: 行级暂存——部分暂存
Given 文件某 hunk 的部分行已暂存
When 用户在未暂存 Diff 选择该 hunk 的其余行并暂存
Then 已暂存区新增所选行且未暂存区保留未选行且工作区内容不变且该 hunk 头部显示"已暂存"蓝 chip

### Scenario: 行级回滚——部分暂存状态
Given 文件某 hunk 的部分行已暂存且其余未暂存
When 用户选中该 hunk 的未暂存行并点击"回滚选中行"
Then 后端先对已暂存部分 `-R --cached` 再对未暂存部分 `-R`（两步重算）且所选行恢复到 HEAD 内容且已暂存部分不受影响

### Scenario: 行级操作——未跟踪文件禁用
Given 仓库有未跟踪文件
When 用户打开其 Diff 并尝试行级操作
Then 行级操作按钮禁用且提示"新文件尚未纳入版本控制"

## Requirement: conflict-resolution 三路冲突解决（Phase 2）

三栏 Web Diff/Merge 组件：加载 base/ours/theirs 三版本，支持逐块接受 ours/theirs/手动合并，冲突解决后标记完成。并入 rebase abort/continue（否则 pull --rebase 冲突死锁）。

**API**：
- `GET /api/repos/{id}/conflict?path={path}` — 获取冲突文件的三版本内容（base/ours/theirs，`git show :1:/:2:/:3:`；merge 场景 ours=当前分支、theirs=被合并分支；rebase 场景反转；path 用 query 参数以支持子目录路径）
- `POST /api/repos/{id}/conflict/resolve?path={path}` — 将解决结果写入工作区并 `git add <path>` 标记冲突解决（写操作 15s 超时；body 为块级选择序列或完整内容，文件 >1MB 时禁止手动合并模式；rebase 场景下 choices 的 ours/theirs 语义随显示反转：ours→stage 3、theirs→stage 2）
- `POST /api/repos/{id}/rebase/abort` — 中止 rebase（`git rebase --abort`，rebase 冲突逃生路径）
- `POST /api/repos/{id}/rebase/continue` — 冲突全部解决后继续 rebase（`git rebase --continue`，GIT_EDITOR=true 跳过编辑器）

**流程**（参考 rebased `GitMergeHandler`/`GitConflictResolver`）：
1. 冲突产生后，冲突文件在变更列表"冲突"分组中显示（可点击）
2. 用户点击冲突文件打开合并视图
3. 冲突块高亮显示，用户可逐块选择"保留 ours / 保留 theirs / 手动合并"
4. 保存后：后端将合并结果写回工作区文件并执行 `git add <path>` 标记该文件冲突已解决
5. 全部冲突文件解决后，仓库状态不再显示 Merge in progress

**ours/theirs 语义**：
- merge 场景：ours = 当前分支、theirs = 被合并分支
- rebase 场景：ours = 被变基分支、theirs = 上游分支（反转，与 rebased 行为一致）

**conflicted 类型矩阵**（porcelain 判定）：
- UU（both modified）：三栏视图可用，支持逐块合并
- DU（deleted by us）：ours 为空，显示"已删除"占位，用户可选"接受删除/接受 theirs"
- UD（deleted by them）：theirs 为空，用户可选"接受 ours/接受删除"
- DD（both deleted）：无可合并内容，直接"保留删除"
- AA（both added）：base 为空，仅显示 ours/theirs，逐块合并可用
- rename 类冲突（RU/DR 等）：三栏视图不适用，禁用行级合并，仅提供"接受 ours/theirs"

**前端交互**：
- 视图布局：两栏源（ours | theirs）+ 可折叠中间 base 栏（默认折叠）+ 底部通栏合并结果区；非冲突区域自动取 ours
- 块头内联按钮：[保留 ours] [保留 theirs] [手动合并]；已解决块绿色对勾 + 选中侧名；工具栏"已解决 2/3 个冲突块"计数
- 保存 = 写回工作区 + `git add` 标记解决（落盘即生效）；放弃 = 不调 resolve（工作区不动）
- 类型矩阵 UI：DU→ours 栏"已删除"占位 + [接受删除][接受 theirs]；AA→隐藏 base 栏；rename→整文件降级两按钮
- 入口：ChangeFileList 冲突分组行可点击 → 右主区切到 ConflictViewer；"变更"tab 顶部横幅：merge 显示"中止合并"、rebase 显示"中止变基"、全部解决后 rebase 显示"继续变基"

### Scenario: 三路冲突解决——加载三版本
Given 仓库 merge 产生冲突文件且存在冲突块
When 用户打开该冲突文件的合并视图
Then 显示 base/ours/theirs 三个版本内容且冲突块以高亮形式显示且用户可逐块选择"保留 ours/保留 theirs/手动合并"

### Scenario: 三路冲突解决——解决后标记
Given 仓库 merge 产生冲突文件
When 用户对每个冲突块选择接受 ours 或 theirs 并保存
Then 后端执行 `git add <file>` 标记冲突解决且冲突文件从冲突列表消失且仓库状态不再显示 Merge in progress（全部冲突解决后）

### Scenario: 三路冲突——deleted by us 类型
Given merge 冲突文件类型为 DU（ours 删除、theirs 修改）
When 用户打开三栏视图
Then base/theirs 显示内容且 ours 显示"已删除"占位且用户可选"接受删除/接受 theirs"

### Scenario: 三路冲突——both added 类型
Given 双方都新增同一路径文件（AA）
When 用户打开三栏视图
Then base 为空且仅显示 ours/theirs 且逐块合并可用

### Scenario: 三路冲突——rebase 场景反转
Given 仓库正在 rebase 且产生冲突
When 用户打开三栏视图
Then 左栏为被变基分支版本且右栏为上游版本（与 merge 场景方向相反）

### Scenario: rebase 中止
Given 仓库 rebase 冲突中
When 用户点击"中止变基"（变更 tab 顶部横幅）
Then 执行 `git rebase --abort` 且仓库恢复到 rebase 前状态且工作区变更保留

### Scenario: 三路冲突——部分解决与继续
Given 3 个冲突文件且解决其中 2 个
When 检查状态
Then 已解决文件从冲突列表消失且未解决文件仍在且"Merge in progress"保留；全部解决后可 commit/continue

## Requirement: log-graph Git 日志图（Phase 2）

提交历史可视化：分支拓扑图 + 提交列表。**父子边以 `%P` 字段为权威数据，graph 前缀仅作分支可视化辅助**；分页用游标式续传保证跨页边连续性。

**API**：`GET /api/repos/{id}/graph?page=1&per_page=100` — 返回提交图节点/边数据

**数据来源**：`git log --graph --date-order --pretty=format:%H%x09%P%x09%an%x09%ar%x09%s` 解析：
- 每行输出为一条提交记录，含 commit hash、父提交 hash 列表、作者、相对时间、消息
- `%P` 父提交字段为父子边权威数据；`--graph` 前缀字符（`*` 节点、`|` 主干线、`\\`/`/` 分叉线）仅作列位/调色辅助
- 跨页未加载的父提交画"向下续伸的虚线 + 省略标记"，下一页到达后重连

**前端渲染**：
- 布局：每行 = 左侧图列（约 160px，SVG 绘制节点与边）+ 右侧提交信息列（hash7/消息/作者/相对时间）
- 当前分支提交高亮：左侧 3px 主色条 + "当前"小 chip；分支头以彩色 chip 标注分支名（每分支稳定色）
- 节点点击 → 提交详情只读抽屉（完整 hash/作者/日期/完整消息/父提交列表）
- 滚动加载：IntersectionObserver 触底续传游标
- 线性历史退化：只渲染单一主干线，无多余列位；merge 提交双入边清晰分叉

### Scenario: Git 日志图
Given 仓库有跨分支的提交历史（含分叉与合并）
When 用户打开日志图视图
Then 显示提交节点与分支拓扑连线且每个节点显示提交 hash/消息/作者/时间且当前分支的提交高亮且分叉与合并关系可辨识

### Scenario: 日志图——分页边连续性
Given 仓库有 120 个提交且含跨页的分叉
When 滚动加载第 2 页
Then 第 1 页末尾分支的边在第 2 页延续不断裂且无重复/缺失提交

### Scenario: 日志图——线性历史退化
Given 仓库只有线性历史（无分叉）
When 打开日志图
Then 显示单一主干线且无错误且提交顺序正确

### Scenario: 日志图——merge commit 双父边
Given 仓库有 merge commit
When 打开日志图
Then merge 节点显示两条入边（双亲）且分叉/合并关系可辨识

## Requirement: stash-management Stash 管理完整 UI（Phase 2）

完整 UI：stash/unstash/drop + 查看。在 Phase 1 最小恢复子集（list/create/apply/drop API 已实现）基础上补齐完整 UI。

**功能**：
- Stash 面板（顶栏按钮 → 独立对话框）：输入消息 + "暂存变更"按钮（`git stash push -m <message>`，可选包含未跟踪文件）
- Stash 列表：每条记录显示消息、相对时间、文件数/来源分支；操作按钮"应用"/"应用并删除"/"查看"/"删除"（删除 danger）
- 查看：行展开（el-collapse）显示 `git stash show` 的 stat 列表，点击文件行内联渲染 unified diff（`<pre>`）
- 应用冲突时显示引导对话框：CONFLICT 语义 + "冲突文件已标记，请手动编辑解决后删除该 stash"（明确不接入三路解决器）

**API**（Phase 1 已实现，Phase 2 补充前端入口 + 查看）：
- `GET /api/repos/{id}/stash`
- `POST /api/repos/{id}/stash` — body `{ "message": "...", "include_untracked": true }`
- `POST /api/repos/{id}/stash/{stash_id}` — body `{ "drop": false }`
- `DELETE /api/repos/{id}/stash/{stash_id}`
- `GET /api/repos/{id}/stash/{stash_id}/show` — 查看 stash 内容（stat + diff）

**前端交互**：
- 工作区干净时"暂存变更"按钮禁用 + "无变更可暂存"提示
- 序号重排：drop 后整表重拉（行 key 用后端返回的 index，不缓存旧索引）

### Scenario: Stash 管理——完整 UI
Given 仓库有未提交变更
When 用户在 Stash 面板输入消息并点击"暂存变更"
Then 后端执行 `git stash push -m <message>` 且工作区变干净且 Stash 列表新增一条记录且可对记录执行"应用"/"应用并删除"/"删除"

### Scenario: Stash——无变更时创建
Given 工作区干净
When 用户点击"暂存变更"
Then 提示"无变更可暂存"且不创建 stash 且列表不变

### Scenario: Stash——应用冲突
Given 某 stash 与工作区冲突
When 用户点击"应用"
Then 显示冲突提示且 stash 保留且冲突文件标记为"冲突"状态且用户可手动解决后 drop

### Scenario: Stash——删除后序号重排
Given 有 3 条 stash
When 删除 stash@{0}
Then 原 stash@{1} 变为列表第一项且 UI 显示正确且后续 apply 操作指向正确的 stash

## Requirement: tag-management Tag 管理（Phase 2）

创建/删除/推送 Tag。轻量 Tag（`git tag <name>`）为主，annotated tag 仅展示区分（`%(objecttype)`）；**远程 Tag 删除为非目标**（归 Phase 3 远程管理）。

**API**：
- `GET /api/repos/{id}/tags` — 获取 Tag 列表（名称、指向提交、类型 chip、推送状态）
- `POST /api/repos/{id}/tags` — 创建 Tag（body `{ "name": "...", "ref": "HEAD" }`，`git tag <name> [ref]`）
- `DELETE /api/repos/{id}/tags/{name}` — 删除本地 Tag（`git tag -d <name>`）
- `POST /api/repos/{id}/tags/{name}/push` — 推送 Tag 到远程（`git push origin <name>`，复杂操作 120s 超时，前端每请求 timeout 覆盖）

**交互**：
- 入口：顶栏"Tags"按钮 → 对话框（与 Stash 按钮并排，仓库级工具）
- 创建：名称 + 起点 ref（默认 HEAD，表单 hint 写明"默认指向当前 HEAD"）；客户端预校验非法字符（空格、`~^:?*[` 等）先于后端拦截；重名由后端 409 TAG_EXISTS 兜底
- 推送：行内"推送"按钮；多远程时先弹远程选择；远程已存在同名 tag 的错误原文展示且本地 tag 保留
- 删除：确认后执行 `git tag -d`；若该 tag 已推送，文案补充"远程 tag 仍存在（远程删除属 Phase 3）"
- 列表刷新：每次操作后重拉

### Scenario: Tag 管理——创建/删除/推送
Given 仓库有提交且配置了远程 origin（本地 bare 仓库）
When 用户创建 Tag、删除 Tag、推送 Tag
Then 创建执行 `git tag <name>` 且删除执行 `git tag -d <name>` 且推送执行 `git push origin <name>` 且 Tag 列表随操作更新

### Scenario: Tag——创建重名
Given 已有 tag v1.0
When 再次创建 v1.0
Then 后端返回 409 TAG_EXISTS 且列表不变

### Scenario: Tag——非法名称
Given 用户输入含空格或 `~^:?*[` 的 tag 名
When 创建
Then 拒绝且返回 400 且不创建

### Scenario: Tag——推送已存在远程 Tag
Given 远程已有同名 tag 且本地新建同名
When 推送
Then 返回明确错误提示且本地 tag 保留且远程不变

## Requirement: blame Blame/Annotate（Phase 2）

行级 blame。`git blame -L <from>,<to> --line-porcelain` 分段读取，大文件滚动增量加载；二进制/未跟踪/空文件禁用（后端校验 + 前端禁用）。

**API**：`GET /api/repos/{id}/blame?path=<path>&from=<from>&to=<to>` — 返回行范围内的提交归属

**数据来源**：`git blame -L <from>,<to> --line-porcelain -- <path>` 解析（每行含 commit hash、作者、时间、行号、内容）

**前端渲染**：
- 入口：MainAreaHeader "Blame"切换按钮（当前 diff 文件的上下文操作），点击后右主区从 Diff 切到 Blame，再点切回
- 布局：左信息栏（约 300px：hash7 按 commit 稳定着色 + 作者缩写 + 相对时间）+ 右代码栏（行号 + 内容），两栏行高对齐（22px），整行虚拟滚动
- 增量加载：IntersectionObserver 触底请求下一段（500 行/段追加），骨架屏显示
- 禁用态：二进制（"二进制文件无法 Blame"）/ 未跟踪 / 空文件 → 按钮禁用 + tooltip
- 错误态（文件被删/404）→ 空态 + "无法读取文件"

### Scenario: Blame/Annotate
Given 仓库有已提交的文件
When 用户打开该文件的 Blame 视图
Then 显示每行代码的提交 hash 缩写/作者/提交时间且行与提交信息对齐且滚动加载更多

### Scenario: Blame——大文件分段加载
Given 5000 行文件
When 打开 Blame 视图并滚动到底部
Then 后端按 `-L` 分段返回且新行追加渲染且滚动期间主线程 Long Task（>50ms）次数不超过 3

### Scenario: Blame——二进制文件禁用
Given 二进制文件
When 打开 Blame
Then 显示"二进制文件无法 Blame"且不调用后端

## Requirement: reset-hard Reset --hard（Phase 2）

在 Phase 1 的 soft/mixed 基础上增加 hard 模式。merge/rebase in-progress 时拒绝或强确认；未跟踪文件不被 `--hard` 清除（git 语义）。

- **API**：`POST /api/repos/{id}/reset` — body `{ "mode": "soft"|"mixed"|"hard", "ref": "HEAD~1" }`；hard 分支 + merge/rebase in-progress 防护 + ref 合法性校验
- **hard 语义**：`git reset --hard <ref>` —— HEAD 移动、暂存区清空、工作区文件恢复为 ref 状态（破坏性操作）
- **前端**：Reset 对话框增加 hard 选项；红色 alert 明确"将移动分支指针并丢弃工作区与暂存区全部已跟踪变更，此操作不可恢复"；checkbox "我已知晓此操作不可恢复" 勾选后才允许点"确认 Reset --hard"（danger）；merge/rebase 进行中 hard 禁用 + tooltip；有未跟踪文件时 info 提示"未跟踪文件不受影响，将保留"；空仓库禁用；ref 输入框下 HEAD~1/2/3 快捷 chip

### Scenario: Reset --hard
Given 仓库最近一次提交为 HEAD 且 HEAD 有父提交且工作区有未提交变更
When 用户选择"Reset --hard"并勾选强确认 checkbox 后确认
Then HEAD 移动到 HEAD~1 且工作区与暂存区全部清除该变更且文件内容恢复为 HEAD~1 状态

### Scenario: Reset --hard——merge 进行中防护
Given 仓库 merge 冲突中
When 执行 Reset --hard
Then 后端拒绝（MERGE_IN_PROGRESS 或要求先 abort）且冲突状态不变

### Scenario: Reset --hard——未跟踪文件保留
Given 工作区有未跟踪文件
When 执行 Reset --hard 并强确认
Then HEAD 移动且已跟踪变更清除且未跟踪文件保留

## Requirement: project-history 项目历史管理（Phase 2）

最近项目列表持久化 + 视图状态还原。Phase 1 已实现最近项目列表持久化（`~/.heimdall/projects.json`）与 view-state API（`GET/PUT /api/projects/{id}/view-state`）；Phase 2 补齐前端视图还原。

**功能**：
- 保存字段：`{ leftTab, diffMode, currentFile, 各分组页码, currentBranch? }`；分支字段还原时校验存在性，不存在则回退默认分支
- 保存时机：离开仓库时一次 PUT（onUnmounted + window.beforeunload 兜底）；保存失败静默（不出错误 toast）
- 还原顺序：先 status 后还原（校验"选中文件是否仍存在"）；文件失效降级空态（404/不在列表 → diff 区空态 + 列表正常，不崩溃）
- 模式还原宽容：优先还原上次 mode，若该 mode 下文件已无变更则自动切到有变更的一侧或显示空态
- 对用户完全透明、无提示（IDE 级预期行为）

### Scenario: 项目历史管理——最近项目与视图还原
Given 用户打开过多个仓库并调整了界面布局/选中状态
When 用户重新打开同一仓库
Then 最近项目列表保留且视图状态（布局/选中）还原到上次离开时的状态

### Scenario: 项目历史——失效状态降级
Given 上次还原状态选中文件 X 且 X 已被提交删除
When 重新打开仓库
Then 不崩溃且 Diff 区域显示空态且列表正常

### Scenario: 项目历史——保存-还原往返
Given 用户设置左 Tab=远程并选中文件 A（unstaged 模式）
When 离开并重新打开同一仓库
Then 左 Tab 还原为远程且 Diff 自动加载 A 的 unstaged Diff（若 A 仍变更）

## Requirement: branch-delete 分支删除（Phase 2）

含未合并分支的确认流程。API 用 `{*name}` 通配段（分支名可含 `/`，如 `feature/foo`）。

**API**：`DELETE /api/repos/{id}/branches/{*name}`

**流程**：
- 校验分支存在（不存在返回 404 BRANCH_NOT_FOUND）
- 校验分支已合并：`git branch --merged <current>` 检查
  - 已合并：`git branch -d <name>`
  - 未合并：返回 409 未合并状态与未合并提交列表，前端显示强确认，确认后 `git branch -D <name>`
- 禁止删除当前分支（返回 400）；禁止删除远程跟踪分支
- 删除后刷新分支列表

**前端交互**：
- 入口：BranchSelector 下拉底部"删除分支..."项 → BranchDeleteDialog
- 对话框：搜索框 + 分支列表；当前分支禁用（"当前" tag + tooltip"不能删除当前分支"）；有 remote 的分支（远程跟踪分支）禁用；未合并分支行显示红色"未合并"chip + 未合并提交数
- 确认流：已合并 → 普通 warning 确认（`git branch -d`）；未合并 → 强确认（红色 alert + "该分支包含 N 个未合并提交（最新：hash 消息），强制删除将丢失这些提交"，确认按钮"强制删除 (git branch -D)"），取消保留
- 含斜杠分支名：前端禁止 split('/')，整名透传

### Scenario: 分支删除——已合并
Given 仓库有已合并到当前分支的 feature 分支
When 用户选择"删除分支"
Then 后端执行 `git branch -d feature` 且分支列表移除该分支

### Scenario: 分支删除——未合并
Given 仓库有未合并的 feature 分支
When 用户选择"删除分支"
Then 显示未合并提示与确认对话框且确认后执行 `git branch -D feature` 且分支列表移除该分支；取消则分支保留

### Scenario: 分支删除——当前分支拒绝
Given 当前分支 feature
When 请求删除 feature
Then 返回 400 且分支保留

### Scenario: 分支删除——含斜杠分支名
Given 分支 `feature/foo`
When 请求删除
Then 路径参数正确解析且已合并则删除成功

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
3. **安装路径选择**：默认 `%LOCALAPPDATA%\Programs\Heimdall`（user 级，免 UAC）；用户可浏览选择；目标目录非空时给出明确提示并阻止继续（对标 rebased `OnDirectoryPageLeave`/`isDirEmpty`/`choose_empty_folder`）
   - **非空判定口径**：目录中除系统隐藏文件（`.DS_Store`、`Thumbs.db`、`desktop.ini`）外无其他文件视为空；含只读文件视为非空
   - 路径含中文/空格/Unicode 可正常安装；超长路径（>260，NSIS MAX_PATH）为已知限制
   - 路径在无写入权限/只读目录时提示「无法写入该目录」并阻止继续；网络盘（UNC）标注为已知限制
   - **磁盘空间检查**：安装前检查目标盘剩余空间（对标 rebased `CheckAvailableDiskSpace`，`kernel32::GetDiskFreeSpaceEx`），不足时提示「磁盘空间不足」并阻止继续
4. **安装选项**：创建开始菜单快捷方式（可选勾选，默认勾选）；创建桌面快捷方式（可选勾选，默认勾选）
5. **正在安装**：进度页，释放安装目录（`heimdall.exe` + 卸载器 `Uninstall.exe` + 图标 + README）
6. **完成页**：可勾选「运行 Heimdall」（默认勾选）

**安装行为**：
- 写系统卸载记录：`HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Heimdall`（或 HKLM 视提权情况），含 `DisplayName`、`UninstallString`、`DisplayVersion`、`Publisher`、`InstallLocation`、`DisplayIcon`（指向 `$INSTDIR\heimdall.exe,0`）
- 注册安装路径记录：`HKCU\Software\Heimdall\Install` → 安装目录
- 支持静默安装：`/S /D=<path>`（NSIS 原生静默 + 目录覆盖参数；**`/D` 必须为命令行最后参数，路径含空格也不加引号**，示例：`heimdall-setup.exe /S /D=C:\Program Files\Heimdall`；rebased 额外的 `/CONFIG=` 静默配置文件机制因 Heimdall 无安装选项配置需求不实现）
- UAC 提权：`RequestExecutionLevel user`，默认路径免 UAC；用户改选 `%ProgramFiles%` 时触发 UAC 提权请求（对标 rebased `UAC_RunElevated`），拒绝提权则回退 `%LOCALAPPDATA%`

**升级安装（检测旧版）**：
- 安装向导启动时读取注册表 `HKCU\Software\Heimdall\Install`（及 HKLM 视提权情况），检测到已安装旧版本时显示提示「检测到已安装版本 <版本>，建议先卸载旧版」并提供「自动卸载旧版后继续」按钮（对标 rebased `uninstallOldVersionDialog` 简化版）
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

## Requirement: operation-state 操作状态判别器（Phase 3 基础能力）

后端在 `GET /repos/:id/head` 与 `GET /repos/:id/status` 响应中提供统一的操作进行中判别字段，供前端冲突横幅渲染正确的操作类型与中止/继续按钮组。**该能力同时修复 Phase 2 遗留的 rebase 冲突横幅误显示"合并冲突"问题**。

**响应字段**（`status` 与 `head` 均增加）：
- `op_in_progress: "merge" | "rebase" | "cherry-pick" | "revert" | null` — 由以下探测组合判定（**顺序即优先级**）：
  1. `.git/rebase-merge/` 或 `.git/rebase-apply/` 目录存在 → `rebase`
  2. `.git/REVERT_HEAD` 存在 → `revert`（**必须先于 CHERRY_PICK_HEAD 判定**：git 中 revert 与 cherry-pick 的 HEAD 文件互斥，但共用 sequencer；先判 REVERT_HEAD 避免 revert 冲突被误判为 cherry-pick）
  3. `.git/CHERRY_PICK_HEAD` 存在 → `cherry-pick`
  4. `.git/MERGE_HEAD` 存在 → `merge`
- 保留既有 `merge_in_progress`/`rebase_in_progress` 字段（向后兼容），`op_in_progress` 为其超集
- **linked worktree 兼容**：状态探测不能用 `root.join(".git")` 直接拼接（linked worktree 的 `.git` 是文件而非目录），必须用 `git rev-parse --git-path rebase-merge / CHERRY_PICK_HEAD / REVERT_HEAD / MERGE_HEAD / index.lock` 解析真实 gitdir 路径后探测

**CommitEntry 扩展**：
- `parents: Vec<String>` — `git log` 格式化串增加 `%P` 字段（父提交 hash 列表），前端据此判断 merge commit（`parents.len() > 1`）以禁用 Revert

**进行中守卫**：
- `checkout_branch`、`reset --hard` 等既有写操作守卫统一改用 `op_in_progress`（覆盖 cherry-pick/revert 进行中拒绝切换/重置）
- 新增 `is_sequencer_in_progress(root)`：用 `git rev-parse --git-path` 探测 `CHERRY_PICK_HEAD`、`REVERT_HEAD`、`sequencer` 目录任一存在
- **InterProcessLock stale 阈值提高**：从 120s 提高到 240s（必须大于复杂操作超时 120s，否则长操作锁会被第二实例偷走）
- **GitExecutor env 净化**：所有 git 命令 `env_remove("GIT_DIR")/env_remove("GIT_WORK_TREE")/env_remove("GIT_INDEX_FILE")`，避免从仓库目录启动 Heimdall 时继承错误仓库环境
- **写操作冲突后强制刷新**：所有可能产生冲突的写操作（merge/cherry-pick/revert/rebase）在返回 CONFLICT 时后端 `mark_dirty` + 前端立即 `refreshStatus(true)`（绕开 status 2s 缓存），保证横幅即时出现

**前端契约**：
- 抽 `OperationBanner.vue` 统一渲染冲突横幅：按 `op_in_progress` 映射标题（"Merge 冲突"/"变基冲突"/"Cherry-pick 冲突"/"Revert 冲突"）+ `show-icon` + 类型色 + 图标（merge=Share、rebase=RefreshRight、cherry-pick=CopyDocument、revert=RefreshLeft）
- **跨 tab 可见**：cherry-pick/revert/rebase 从"提交"tab 发起，冲突后前端**自动切换到"变更"tab**（或渲染全局级横幅），保证操作发起处与处理处不分离
- 按钮固定 order `[中止(danger text)] [跳过(text，仅 EMPTY_COMMIT 时)] [继续(primary)]`；"继续"以 `op_in_progress === X && !repo.status?.conflicted?.length` 禁用 + tooltip"还有 N 个冲突文件未解决"
- 中止/继续/跳过按钮带 in-flight loading（防双击二次请求）；横幅保留为常驻状态直到 `op_in_progress` 清空
- **写入口进行中置灰**：`op_in_progress` 非空时统一置灰所有会与 sequencer 冲突的入口（commit/checkout/create/delete-branch/Reset/merge/Stash 创建/Cherry-pick/Revert/交互式 Rebase）+ tooltip"Cherry-pick/Revert/Rebase 进行中"（前端置灰而非后端 409 兜底）
- 顶栏状态：`op_in_progress` 非空时显示单一醒目状态条"操作中：X"（合并原有 merge/rebase 两个独立 tag）+ "前往处理"跳转

### Scenario: 操作状态判别——cherry-pick 冲突
Given 仓库 cherry-pick 冲突中
When 前端刷新仓库状态
Then status 响应 `op_in_progress` 为 "cherry-pick" 且前端横幅显示"Cherry-pick 冲突"与中止/继续按钮

### Scenario: 操作状态判别——revert 冲突
Given 仓库 revert 冲突中
When 前端刷新仓库状态
Then status 响应 `op_in_progress` 为 "revert"（不被误判为 cherry-pick）且前端横幅显示"Revert 冲突"与中止/继续按钮

### Scenario: 操作状态判别——rebase 冲突修复 Phase 2 遗留
Given 仓库 rebase 冲突中（Phase 2 场景）
When 前端刷新仓库状态
Then status 响应 `op_in_progress` 为 "rebase" 且前端横幅显示"变基冲突"而非"合并冲突"且提供"中止变基/继续变基"按钮

### Scenario: 提交历史识别 merge commit
Given 仓库提交历史含 merge commit
When 前端加载提交历史
Then 提交行包含 parents 字段且 merge commit 的 parents 长度大于 1 且 Revert 按钮对该提交禁用

### Scenario: 冲突横幅跨 tab 自动可见
Given 用户在"提交"tab 发起 cherry-pick 且产生冲突
When 后端返回 CONFLICT
Then 前端自动切换到"变更"tab 且冲突横幅即时出现（不手动刷新）且顶栏显示"操作中：Cherry-pick"状态条

### Scenario: 进行中写入口置灰
Given 仓库 cherry-pick 冲突中（op_in_progress 为 "cherry-pick"）
When 用户查看提交 tab 与顶栏
Then commit 按钮、checkout/create/delete-branch、Reset 入口、Cherry-pick/Revert 按钮均置灰且 tooltip 提示"Cherry-pick/Revert/Rebase 进行中"

### Scenario: 继续按钮冲突未解决时禁用
Given 仓库 cherry-pick 冲突中且有 2 个冲突文件未解决
When 用户查看冲突横幅
Then "继续"按钮禁用且 tooltip 提示"还有 2 个冲突文件未解决"且解决全部冲突后"继续"按钮变为可用

### Scenario: 写操作冲突后状态即时刷新
Given 仓库 cherry-pick 产生冲突
When 后端返回 CONFLICT
Then 后端 mark_dirty 状态缓存且前端立即 refreshStatus(true) 且冲突横幅即时出现（不等手动刷新）

## Requirement: cherry-pick Cherry-pick（Phase 3）

将选定提交（单个或多个）应用到当前分支。冲突场景复用 Phase 2 三路冲突解决与 `op_in_progress` 状态判别。

**API**（axum 0.7 路由语法 `:id`）：
- `POST /api/repos/:id/cherry-pick` — 执行 cherry-pick（body `{ "commits": ["<hash>", ...] }`；写操作 120s 超时；冲突时返回 CONFLICT）
- `POST /api/repos/:id/cherry-pick/abort` — 中止（`git cherry-pick --abort`，冲突逃生路径；无进行中操作时返回 400）
- `POST /api/repos/:id/cherry-pick/continue` — 冲突解决后继续（`git cherry-pick --continue`，GIT_EDITOR=true 跳过编辑器；无进行中操作时返回 400）
- `POST /api/repos/:id/cherry-pick/skip` — 跳过当前空提交（`git cherry-pick --skip`；无进行中操作时返回 400）

**流程**（参考 rebased `GitCherryPicker`/`CherryPickProcess`）：
1. 前置校验：
   - 每个提交 `git rev-parse --verify <hash>^{commit}`（不存在 → 404）
   - **每个提交 `git rev-list --parents -n 1 <hash>`**：父数 > 1（merge commit）→ 400 CHERRY_PICK_MERGE_COMMIT（`git cherry-pick` 无 `-m` 选项时报错）
   - `git rev-parse --verify HEAD`：无 HEAD（unborn/空仓库）→ 422 EMPTY_REPO
   - `op_in_progress` 非空（merge/rebase/cherry-pick/revert 进行中）→ 409 拒绝
2. 工作区有未提交变更（staged/unstaged/conflicted，不含纯 untracked）时返回 WORKSPACE_DIRTY 提示先提交或 stash
3. 执行 `git cherry-pick <hash>...`（多个提交一次性执行，sequencer 模式；**前端按旧→新顺序传递 commits 数组**，与历史列表渲染方向相反）
4. 失败分类（解析 stderr）：
   - 含 CONFLICT_SIGNALS → 返回 CONFLICT + `mark_dirty`（前端刷新 status 拿 conflicted 列表，复用 Phase 2 冲突解决）
   - stderr 含 "The previous cherry-pick is now empty" / "nothing to commit" → 返回 409 EMPTY_COMMIT 提示可 skip
   - 其他 → GIT_ERROR
5. 全部成功 → 刷新状态与提交历史
6. **多提交中途部分成功**：冲突返回时已应用的早期提交仍存在，响应中提示用户

**前端交互**：
- 入口：提交历史/日志图提交行**右键上下文菜单**（Cherry-pick / Revert / 查看详情，对齐 GitKraken/SourceTree/VS Code 心智）；多提交场景保留复选框多选 + 批量按钮（仅在有选中时出现，避免常驻挤压）；提交行加 `data-hash` 属性供测试定位；`op_in_progress` 非空时禁用
- 批量按钮 tooltip/确认文案注明"将按旧→新顺序依次应用"（与列表渲染方向相反，避免用户困惑）
- 冲突时：变更 tab 顶部横幅按 `op_in_progress` 显示"Cherry-pick 冲突" + 中止/继续按钮（"继续"需 conflicted 为空）；冲突后前端自动切换到"变更"tab
- 空提交时（EMPTY_COMMIT）：对话框提示"该提交为空"，**提供"跳过"（调 skip）/"中止"两个出口，不给纯"取消"**（取消会困在 sequencer 状态）；横幅同步提供"跳过"按钮（skip 出口不独占于对话框）
- **多提交部分成功**：ElMessageBox 明确列出"已应用 <n> 个提交（hash 列表），冲突发生在最后一个"，给出"去解决 / 中止（回滚已应用部分）"两个明确出口
- 多提交序列中 skip 后：`refreshStatus(true)` 重判 `op_in_progress`，若仍为 cherry-pick 且可 skip 则再次弹出
- abort/continue/skip 按钮带 in-flight loading（防双击）

### Scenario: Cherry-pick 单提交
Given 仓库当前分支为 main 且存在另一分支 feature 含一个未合并到 main 的提交 C
When 用户在提交历史中选择提交 C 并点击"Cherry-pick"
Then 后端执行 `git cherry-pick <C>` 且当前分支新增一个内容与 C 相同的提交且提交历史列表新增该提交且变更列表为空

### Scenario: Cherry-pick 冲突
Given 仓库当前分支与待 cherry-pick 提交修改了同一文件的同一区域
When 用户执行 Cherry-pick
Then 后端返回 CONFLICT 且工作区产生冲突文件且冲突文件在变更列表中标记为"冲突"状态且状态 `op_in_progress` 为 "cherry-pick" 且提供"中止"（`git cherry-pick --abort`）与"继续"（`git cherry-pick --continue`）操作

### Scenario: Cherry-pick 中止
Given 仓库 cherry-pick 冲突中
When 用户点击"中止 Cherry-pick"
Then 执行 `git cherry-pick --abort` 且仓库恢复到 cherry-pick 前状态（干净、无冲突标记、无新增提交）且 `op_in_progress` 恢复为 null

### Scenario: Cherry-pick 空提交跳过
Given 仓库待 cherry-pick 的提交相对当前分支为空（变更已被其他提交包含）
When 用户执行 Cherry-pick 并收到 EMPTY_COMMIT 后点击"跳过"
Then 后端执行 `git cherry-pick --skip` 且不创建新提交且 `op_in_progress` 恢复为 null

### Scenario: Cherry-pick merge commit 拒绝
Given 仓库待 cherry-pick 的提交是 merge commit（父提交数 > 1）
When 用户执行 Cherry-pick
Then 后端返回 400 CHERRY_PICK_MERGE_COMMIT 且不执行 cherry-pick 且工作区无变化

### Scenario: Cherry-pick 空仓库拒绝
Given 仓库已 git init 但无任何提交（unborn HEAD）
When 用户执行 Cherry-pick
Then 后端返回 422 EMPTY_REPO 且不执行 cherry-pick

### Scenario: Cherry-pick 多提交顺序
Given 提交历史有 C1（旧）与 C2（新）两个待应用的提交
When 用户勾选 C2 与 C1 并执行 Cherry-pick
Then 后端按旧→新顺序应用（先 C1 后 C2）且当前分支新增两个提交且顺序正确

### Scenario: Cherry-pick 空提交对话框双出口
Given 仓库 cherry-pick 遇到空提交且后端返回 EMPTY_COMMIT
When 用户查看空提交对话框
Then 对话框提示"该提交为空"且 footer 仅含"跳过"与"中止"两个按钮（**无"取消"**）且横幅同步出现"跳过"按钮

### Scenario: Cherry-pick 右键菜单入口
Given 仓库提交历史有多条提交
When 用户右键点击某条提交
Then 弹出上下文菜单且含"Cherry-pick"/"Revert"/"查看详情"项且点击 Cherry-pick 后执行对应操作

### Scenario: Cherry-pick merge commit 前端预禁用
Given 仓库提交历史含 merge commit
When 用户查看该提交行的 Cherry-pick 操作
Then Cherry-pick 按钮对 merge commit 禁用 + tooltip 提示（与 Revert 预禁用一致）

## Requirement: interactive-rebase 交互式 Rebase（Phase 3）

pick/reword/fixup/squash/drop 提交序列编辑。采用 `git rebase -i` + `GIT_SEQUENCE_EDITOR`/`GIT_EDITOR` 脚本注入（env 注入，非 shell 拼接），不使用交互式 stdin 管道。

**API**（axum 0.7 路由语法 `:id`）：
- `GET /api/repos/:id/rebase/todo?upstream=<ref>` — 获取待变基提交列表（**只读预演**：`git rev-list --reverse --topo-order --no-merges <upstream>..HEAD --pretty=format:%H%x09%s`，不执行真 rebase，不改变仓库状态；`upstream` 不存在/无法解析 → 404 BRANCH_NOT_FOUND）
- `POST /api/repos/:id/rebase` — 发起交互式 rebase（body `{ "upstream": "<ref>", "entries": [{ "action": "pick"|"reword"|"fixup"|"squash"|"drop", "hash": "<hash>", "message": "<new message for reword>" }] }`；写操作 120s 超时）
- `POST /api/repos/:id/rebase/abort` — 中止（复用 Phase 2 `git rebase --abort`）
- `POST /api/repos/:id/rebase/continue` — 冲突解决后继续（`git rebase --continue`；若本次 rebase 携带未消费的 reword/squash 消息队列，注入 `GIT_EDITOR` 消费队列，否则 `GIT_EDITOR=true`）

**流程**：
1. 前端请求 `GET /rebase/todo?upstream=<ref>` 获取提交列表（只读，`git rev-list --reverse` 生成，与真实 rebase 的 todo 顺序一致）
2. 用户在对话框中对每项选择 pick/reword/fixup/squash/drop（reword 需输入新消息；支持上下移动调整顺序；**前端对首行禁用 squash/fixup 选项**）
3. 后端校验 entries：
   - hash 集合与 `rev-list <upstream>..HEAD` 严格一一对应（允许显式 drop 行）；缺漏/多余 → 400
   - 首项不得为 squash/fixup → 400
   - **每个 squash/fixup 的前驱必须是 pick/reword**（不允许 squash 前是 drop；允许连续 squash）→ 400
   - 至少保留一个非 drop 项 → 400
   - `upstream` 不能是 HEAD 自身 → 400
   - 发起前探测 `op_in_progress` 非空 → 409 拒绝
   - **无共同祖先**（`git merge-base <upstream> HEAD` 失败）→ 提示"将重放全部历史"强确认后执行（响应带 `rewrite_all_history: true` 标记，前端强确认）
4. 后端生成 todo 内容（`action <hash> <subject>` 逐行）写入临时文件，构造 GIT_SEQUENCE_EDITOR 脚本（以 git 传入的 todo 文件路径为 `$1`，把预生成 todo 复制到 `$1`，退出码 0）
5. reword/squash 消息按顺序写入消息队列文件（**NUL 分隔或长度前缀，非按行**——reword 输入可能含多行消息），构造 GIT_EDITOR 脚本（读取并弹出队首消息写入 `$1`）；队列文件落盘 `.git/rebase-merge/heimdall-msgq`（与 rebase 状态绑定，跨进程重启不丢失）
6. **Windows 脚本规范**：脚本统一 LF 行尾 `.sh`（git for Windows 用自带 sh，.bat/.cmd 不可行）；env 值用 `sh 'C:/path/to/script.sh'`（单引号包裹完整路径，路径含空格安全；路径含 `'` 时用 `'\''` 转义）
7. 执行 `GIT_SEQUENCE_EDITOR=<seq_script> GIT_EDITOR=<edit_script> git rebase -i <upstream>`（env 注入）
8. 冲突 → 返回 CONFLICT + `mark_dirty` + 复用 Phase 2 三路冲突解决与 rebase abort/continue
9. **continue 的编辑器注入**：不能复用 Phase 2 的 `-c core.editor=true`（core.editor 优先级高于 GIT_EDITOR env，会压掉消息队列注入）——改用 `-c sequence.editor=true` + `GIT_EDITOR` env 注入消息队列脚本；无消息队列时 `GIT_EDITOR=true`
10. 成功 → 刷新分支/日志/状态；清理临时脚本与消息队列文件

**前端交互**：
- 入口：提交 tab history-head（与"日志图"按钮并列，带图标区分）→ "交互式 Rebase..." → RebaseDialog；`repo.head?.detached` 时入口禁用 + tooltip
- **RebaseDialog 布局**（对齐 StashDialog/TagDialog 自绘列表范式，不引入 el-table）：对话框 `width="620px"`；todo 列表容器 `max-height: 50vh; overflow: auto`；每行 `[el-select(action, 96px)] [hash7(mono)] [消息(flex:1, ellipsis)] [↑↓ 按钮]`，`padding 6px 0` + `border-bottom`；**列表顶部常驻标签"自上而下 = 最早 → 最新"**（顺序方向明示，避免用户从"新在上"的历史进入时误判）
- **reword 行内展开**：点击 reword 行 → 行下方展开 `el-input type="textarea" :rows="2"`（浅色底 + 圆角，对齐 StashDialog 行展开范式）；squash 消息自动拼接显示为灰色小字副行
- **首行禁用 squash/fixup 选项**（git rebase -i 语义，与后端校验一致）
- todo 列表三态（加载中/加载失败/空 todo）；加载失败显示错误并禁用确认按钮；默认起始 ref `@{upstream}`，无上游时回退探测 `main`/`master`，且提供可编辑输入框
- 破坏性重写前 ElMessageBox 强确认（对齐 ResetDialog 模式）；无共同祖先时追加"将重放全部历史"强确认（两级确认文案需差异明确）
- 冲突横幅：按 `op_in_progress` 显示"变基冲突" + 中止/继续按钮
- 对话框 loading 协议：120s 操作需真实异步 loading（父组件 await 期间通过 prop 置 loading，防重复提交）

### Scenario: 交互式 Rebase 基本
Given 当前分支从 main~1 切出且 main 前进了一个提交（存在分叉）
When 用户选择"交互式 Rebase"并选择起点 main 且保持全部 pick
Then 显示提交列表且用户可对每个提交选择 pick/reword/fixup/squash/drop 且确认后按序执行且分支提交被重放到 main 新基线之上

### Scenario: 交互式 Rebase——reword
Given 当前分支有 3 个提交
When 用户对中间提交选择 reword 并输入新消息
Then 该提交消息更新为输入的新消息且其他提交不变且提交总数不变

### Scenario: 交互式 Rebase——squash
Given 当前分支有 3 个提交
When 用户对最后两个提交选择 squash
Then 这两个提交合并为一个提交且提交总数减少 1 且合并后消息包含被 squash 提交的消息

### Scenario: 交互式 Rebase——drop
Given 当前分支有 3 个提交
When 用户对中间提交选择 drop
Then 该提交从历史中移除且其变更不再出现在该分支且其他提交不变

### Scenario: 交互式 Rebase——冲突处理
Given 交互式 Rebase 过程中产生冲突
When 用户解决冲突后点击"继续 Rebase"
Then 执行 `git rebase --continue` 且 rebase 继续完成且分支历史按所选操作重写

### Scenario: 交互式 Rebase——非法 entries 拒绝
Given 前端提交的 entries 缺少原始 todo 中的某个 hash 或首项为 squash
When 用户确认发起 Rebase
Then 后端返回 400 拒绝且分支历史不变且不产生 rebase 状态

### Scenario: 交互式 Rebase——上游不存在
Given 用户输入的 upstream 引用不存在
When 前端请求 todo 列表或发起 Rebase
Then 后端返回 404 BRANCH_NOT_FOUND 且分支历史不变

### Scenario: 交互式 Rebase——squash 前驱为 drop 拒绝
Given 用户将某提交设为 drop 且其后一个提交设为 squash
When 用户确认发起 Rebase
Then 后端返回 400 提示 squash 前驱必须为 pick/reword 且分支历史不变

### Scenario: 交互式 Rebase——todo 列表自绘行
Given 用户打开 RebaseDialog 且待变基提交为 4 个
When 对话框加载完成
Then todo 列表显示 4 行且每行含 action 选择器/hash/消息/上下移动按钮且列表顶部显示"自上而下 = 最早 → 最新"标签

### Scenario: 交互式 Rebase——首行禁用 squash/fixup
Given 用户打开 RebaseDialog
When 用户查看首行 action 选择器
Then 首行的 squash 与 fixup 选项不可选（禁用）且其余行可选

### Scenario: 交互式 Rebase——reword 行内展开
Given 用户对某提交选择 reword
When 用户点击该行
Then 行下方展开 textarea 输入框且输入新消息后确认

### Scenario: 交互式 Rebase——上游不存在加载失败态
Given 用户输入不存在的 upstream 引用
When RebaseDialog 请求 todo 列表
Then 对话框显示错误提示且确认按钮禁用

## Requirement: worktree Worktree 支持（Phase 3）

创建/删除/列出 worktree，含锁定。主工作区 + linked worktree 统一展示。**worktree path 一律走 body/query 参数**（避免 matchit wildcard 中间段 panic 与 Windows 路径编码问题）。

**API**（axum 0.7 路由语法 `:id`；path 用 body/query 传）：
- `GET /api/repos/:id/worktrees` — 列出全部 worktree（`git worktree list --porcelain` 解析：path/HEAD/branch/detached/locked/prunable）
- `POST /api/repos/:id/worktrees` — 创建 worktree（body `{ "path": "...", "ref": "<ref or new branch>", "new_branch": true, "branch_name": "..." }`；`git worktree add [-b <branch_name>] <path> <ref>`；120s 超时）
- `DELETE /api/repos/:id/worktrees?path=<path>` — 删除 worktree（默认 `git worktree remove <path>`；body `{ "force": true }` 时追加 `--force`）
- `POST /api/repos/:id/worktrees/lock` — 锁定（body `{ "path": "..." }`；`git worktree lock <path>`）
- `POST /api/repos/:id/worktrees/unlock` — 解锁（body `{ "path": "..." }`；`git worktree unlock <path>`）

**流程**（参考 rebased `GitWorkingTreesService`）：
1. 列表：`git worktree list --porcelain` 解析；**按行前缀匹配**（`path `、`branch `、`HEAD `、`locked`、`prunable`），path 取行首标记后整段剩余（含空格路径安全）；`branch` 行剥 `refs/heads/` 前缀；主工作区判定按 `dunce::canonicalize(path) == dunce::canonicalize(repo_root)`（Windows 下双方规范化后比较，避免正/反斜杠与大小写差异），标记 `main`，其余 `linked`；locked/prunable 状态展示
2. 创建：校验 path 非空、绝对路径、不存在或为空目录、不在任一已存在 worktree 内、非主工作区路径；`new_branch: true` 时 `branch_name` 必填；`git worktree add [-b <branch_name>] <path> <ref>`；分支已在其他 worktree 检出时 stderr 匹配 → BRANCH_IN_USE（前端确认后带 `--force` 重试，body 需带上相同参数）
3. 删除：
   - 禁止删除主工作区（返回 400）
   - 前置在 linked worktree 目录 `git status --porcelain` 判 dirty（有未提交变更 → WORKSPACE_DIRTY，拒绝）
   - 干净则 `git worktree remove <path>`；`force: true` 时追加 `--force`
   - stderr 含 "locked" → 409 WORKTREE_LOCKED（提示先解锁或强制删除）；含 "Permission denied"/"unable to remove" → 409 可重试错误（提示关闭占用程序）
4. 锁定/解锁：`git worktree lock/unlock <path>`

**前端交互**：
- 入口：顶栏"仓库管理"下拉（与 Submodule 收敛）→ WorktreeDialog（列表 + 创建表单 + 删除/锁定/解锁行操作）
- **路径输入**：文本输入 + 轻量浏览选择目录（**不复用"打开项目"FolderPickerModal**——语义冲突：worktree 要求路径不存在或为空，而 FolderPicker 校验 Git 仓库并返回已存在项目路径）；选分支后**自动填充建议路径** `<仓库父目录>/<分支名>`（用户可改）
- **列表两行布局**：主行 = 路径(mono, flex:1, ellipsis + tooltip 全文) + 操作按钮组；副行 = [分支 tag（或 detached warning tag）] [HEAD hash7(mono, secondary)] [锁定 Lock 图标]，字号 12px 灰色；主工作区加 `el-tag type="primary"`"主"标识 + 行背景 `--el-fill-color-light`；**主工作区行删除/锁定按钮禁用 + tooltip"主工作区不可删除"**
- 删除操作：普通 warning 确认；force 路径（dirty 或 locked）强确认（"该 worktree 有未提交变更/已锁定，强制删除将丢失变更"）+ checkbox（对齐 ResetDialog 强确认模式）
- dirty 删除返回 WORKSPACE_DIRTY 后：弹强确认 → 带 `force:true` 重试（镜像 branch-delete 未合并模式）
- 创建表单：`el-form label-width="90px"`；"从现有分支创建 / 创建新分支"两态用 el-radio 切换（比 checkbox 更清晰）；`new_branch` 时 `branch_name` 必填联动校验；path 前置校验（非空 + 绝对路径 + 不等于 repo root）；错误后表单保留

### Scenario: Worktree 创建
Given 仓库存在分支 feature
When 用户打开 Worktree 面板并选择"从 feature 创建新 Worktree"
Then 后端执行 `git worktree add <path> feature` 且 Worktree 列表新增该条目且新目录存在且检出 feature 分支

### Scenario: Worktree 列表
Given 仓库有主工作区与 2 个 linked worktree
When 用户打开 Worktree 面板
Then 显示所有 worktree（主工作区 + linked）且每条显示路径/分支/HEAD 提交且可区分主工作区与 linked

### Scenario: Worktree 列表——路径含空格
Given 仓库有一个 linked worktree 且其路径包含空格
When 用户打开 Worktree 面板
Then 正确显示完整路径（不截断）且主工作区与 linked 区分正确

### Scenario: Worktree 删除
Given 仓库有一个已清理的 linked worktree
When 用户选择删除该 worktree
Then 后端执行 `git worktree remove <path>` 且 Worktree 列表移除该条目且目录被删除

### Scenario: Worktree 删除——有未提交变更拒绝
Given 仓库有一个 linked worktree 且其工作区有未提交变更
When 用户选择删除该 worktree（未勾选强制）
Then 后端返回 WORKSPACE_DIRTY 拒绝删除且 worktree 保留且目录未被删除

### Scenario: Worktree 删除——强制删除
Given 仓库有一个 linked worktree 且其工作区有未提交变更
When 用户勾选"强制删除"并确认
Then 后端执行 `git worktree remove --force <path>` 且 Worktree 列表移除该条目

### Scenario: Worktree 删除——已锁定拒绝
Given 仓库有一个已锁定的 linked worktree
When 用户选择删除该 worktree（未勾选强制）
Then 后端返回 409 WORKTREE_LOCKED 提示先解锁或强制删除且 worktree 保留

### Scenario: Worktree 分支已在其他 worktree 检出
Given 分支 feature 已在其他 worktree 检出
When 用户尝试用 feature 创建新 worktree
Then 后端返回 BRANCH_IN_USE 且不创建且提示用户选择其他分支或使用 --force

### Scenario: Worktree 主工作区操作禁用
Given 仓库 Worktree 列表含主工作区与 linked worktree
When 用户查看主工作区行
Then 主工作区行带"主"标识且删除/锁定按钮禁用 + tooltip"主工作区不可删除"且 linked 行操作按钮可用

### Scenario: Worktree 锁定/解锁流程
Given 仓库有一个 linked worktree
When 用户点击"锁定"再点击"解锁"
Then 锁定后该行显示 Lock 图标/locked 状态且解锁后状态消失

### Scenario: Worktree dirty 删除强确认重试
Given 仓库有一个 linked worktree 且其工作区有未提交变更
When 用户选择删除且后端返回 WORKSPACE_DIRTY
Then 弹出强确认对话框（"有未提交变更，强制删除将丢失"）且用户确认后带 force:true 重试且列表移除该条目

## Requirement: submodule 子模块支持（Phase 3）

子模块列表/更新/添加。对齐 rebased 现状（只读识别 + 更新为核心），添加为增强。

**API**（axum 0.7 路由语法 `:id`）：
- `GET /api/repos/:id/submodules` — 列出子模块（解析 `.gitmodules`：path/url；结合 `git submodule status` 当前提交与初始化状态；无 `.gitmodules` 文件或无 HEAD 时返回空列表，不报错）
- `POST /api/repos/:id/submodules/update` — 更新全部子模块（`git submodule update --init --recursive`；120s 超时）
- `POST /api/repos/:id/submodules` — 添加子模块（body `{ "url": "...", "path": "..." }`；`git submodule add <url> <path>`；**120s 超时**——add 会 clone 网络仓库；URL 需通过协议白名单校验）

**流程**：
1. 列表：
   - **先判断 `.gitmodules` 是否存在**：不存在直接返回空列表（绝大多数普通仓库的默认情况，不可 500）
   - `git config -f .gitmodules --list --null` 解析（NUL 分隔，规避路径含空格/值含 `=`）→ path/url；**`.gitmodules` 格式损坏（"bad config line"）→ 422 + 行号提示**
   - `git submodule status` 前缀映射：`-`=未初始化、`+`=检出不同提交、`U`=冲突、空格=正常；无 HEAD 时返回空列表；status 行解析按"前缀 + sha + 整段剩余为路径"（路径含空格不引号包裹）
2. 更新：`git submodule update --init --recursive`（`--init` 使未初始化子模块也被初始化，符合"更新全部"语义）；子模块 URL 无法访问 → 映射专用错误提示
3. 添加：
   - URL 先过协议白名单校验（复用 `is_allowed_clone_url`，拒绝 `ext::` 等，报 BAD_REQUEST）；**相对 URL（`./`、`../` 前缀）单独放行**（git 官方支持相对 origin 解析的本地工作流）
   - `git submodule add <url> <path>`；path 已存在 → INVALID_PATH

**前端交互**：
- 入口：顶栏"仓库管理"下拉（与 Worktree 收敛）→ SubmoduleDialog（列表 + 更新按钮 + 添加表单）
- **submodule path 是仓库相对路径**（如 `libs/mylib`），**不接 FolderPickerModal**（那是绝对磁盘路径选择器）；用文本输入框 + 相对路径校验（非空、不含 `..`、不以 `/` 开头、不在 .gitmodules 已声明）
- **列表两行布局**：主行 = 路径(mono) + 状态 chip + 操作；副行 = URL（12px 灰字 ellipsis/tooltip）；状态 chip 映射：`未初始化`=info、`检出不同提交`=warning、`冲突`=danger、`正常`=success
- 添加表单 `el-form label-width="90px"`：URL（el-input + `ext::` 协议红色 hint 文字）+ path（文本输入，旁注"相对路径，如 libs/mylib，不允许 ../ 与 / 开头"）；**add 前提示"将克隆远程仓库，可能耗时"**
- 空列表 → el-empty（description="仓库未配置子模块"）+ 更新按钮禁用；add/update 成功后 `loadAll`（含 status + branches）刷新变更列表
- **长操作阶段 loading**：update 显示"正在初始化子模块…"、add 显示"正在克隆 <url>…"（120s 真实 loading，防重复提交）

### Scenario: 子模块列表
Given 仓库配置了子模块（.gitmodules 声明）
When 用户打开子模块面板
Then 显示子模块列表（路径/URL/当前提交）且子模块数量与 .gitmodules 声明一致

### Scenario: 子模块列表——无 .gitmodules
Given 仓库为普通仓库（无 .gitmodules 文件）
When 用户打开子模块面板
Then 返回空列表且不报错且面板显示空态

### Scenario: 子模块更新
Given 仓库有已初始化的子模块且某子模块检出到过期提交
When 用户在子模块面板点击"更新"
Then 后端执行 `git submodule update --init --recursive` 且子模块更新到父仓库记录的提交

### Scenario: 子模块添加
Given 仓库无子模块且存在外部 Git 仓库 URL（file:// 本地 bare 仓库）
When 用户在子模块面板输入 URL 与路径并点击"添加"
Then 后端执行 `git submodule add <url> <path>` 且 .gitmodules 声明新增该子模块且子模块列表新增该条目

## Requirement: remote-management 远程仓库管理（Phase 3）

添加/删除/重命名远程、设置 URL、远程 Tag 删除。Phase 1 已有只读列表（`GET /repos/:id/remotes`），本次补齐 CRUD。

**API**（axum 0.7 路由语法 `:id`/`:name`）：
- `POST /api/repos/:id/remotes` — 添加远程（body `{ "name": "...", "url": "..." }`；`git remote add <name> <url>`；重名 stderr "already exists" → 409 REMOTE_EXISTS；URL 过协议白名单校验）
- `DELETE /api/repos/:id/remotes/:name` — 删除远程（`git remote remove <name>`；不存在 → 404）
- `PATCH /api/repos/:id/remotes/:name` — 重命名/设置 URL（body `{ "new_name": "...", "url": "..." }`；两者都缺 → 400；`git remote rename <old> <new>` + `git remote set-url <new> <url>`；new_name 已存在 → 409 REMOTE_EXISTS；set-url 的 URL 过协议白名单）
- `POST /api/repos/:id/tags/:name/delete-remote` — 远程 Tag 删除（body `{ "remote": "origin" }`；`git push <remote> :refs/tags/<name>`；120s 超时；远程 tag 不存在 stderr "remote ref does not exist" → 404）

**流程**（参考 rebased `GitConfigureRemotesDialog`）：
1. 添加：校验名称合法（**非空、无空格、拒绝 `/`、拒绝 `-` 开头**——`git remote add foo/bar` 后无法通过单段 `:name` 路由管理）；URL 过 `is_allowed_clone_url`；`git remote add <name> <url>`；重名映射 REMOTE_EXISTS
2. 重命名/设置 URL：
   - 名称变了先 `git remote rename <old> <new>`（new 已存在 → REMOTE_EXISTS；old 不存在 → 404），URL 变了再 `git remote set-url <new> <url>`
   - **中间态最小化**：优先 `git remote set-url <old> <url>` 再 rename（rename 是最后一步）；set-url 失败时回滚 rename
3. 删除：确认后 `git remote remove <name>`；**删除后扫描 `git config --get-regexp '^branch\..*\.remote$'`，指向被删远程的分支配置一并清理**（避免 pull 报 "no such remote"）
4. 远程 Tag 删除：`git push <remote> :refs/tags/<name>`；本地 tag 删除沿用 Phase 2 `git tag -d`；**先删远程后删本地**（远程失败则不执行本地删除，避免残留）

**前端交互**：
- 入口：RemotePanel 增加"管理远程"按钮 → RemoteManageDialog（列表 + 添加/删除/重命名/编辑 URL）；远程列表以 `repo.remotes` 为唯一数据源（CRUD 后调 loadAll 刷新；对话框列表只读 props 派生，CRUD await 父级 loadAll 完成后用新 props 重渲染，期间禁用行操作按钮）
- **行操作**：行尾单 `el-dropdown`（MoreFilled 触发）：重命名 / 设置 URL / 删除(danger 分隔)；重命名与设置 URL 各弹小 el-dialog（el-form 单字段），删除用 ElMessageBox 确认；重命名表单明示"留空表示不修改"（PATCH 语义）
- PATCH 中间态：响应声明"重命名成功但 URL 未更新"时对话框**顶部 alert（非仅 toast）**显示提示 + "重试设置 URL"入口
- Tag 对话框删除操作增加"同时删除远程 tag"选项（勾选后调 delete-remote；**无远程配置时该勾选禁用**）
- RemotePanel 无远程时：fetch/pull/push 按钮禁用（el-tooltip 包裹"请先添加远程"）+ 空态文案
- 名称预校验：前端正则（非空、无空白、不含 `/`）；URL 必填 + `ext::` 等协议提示
- **force push 二次强确认**（既有遗留一并修复）：RemotePanel push popover 勾选 `--force` 后需 ElMessageBox 二次确认（对齐 Reset --hard 模式）

### Scenario: 无远程时 fetch/pull/push 禁用
Given 仓库未配置任何远程
When 用户查看 RemotePanel
Then fetch/pull/push 按钮禁用 + tooltip 提示"请先添加远程"且"管理远程"对话框提供添加第一个远程引导

### Scenario: 远程行操作下拉
Given 仓库有远程 origin
When 用户在 RemoteManageDialog 中点击行尾更多按钮
Then 弹出下拉菜单含"重命名"/"设置 URL"/"删除"（删除为 danger 分隔项）

### Scenario: 远程添加
Given 仓库当前无远程或已有远程
When 用户在远程管理对话框输入名称与 URL 并点击"添加"
Then 后端执行 `git remote add <name> <url>` 且远程列表新增该远程

### Scenario: 远程添加——重名
Given 仓库已有远程 origin
When 用户再次添加同名 origin
Then 后端返回 409 REMOTE_EXISTS 且远程列表不变

### Scenario: 远程重命名
Given 仓库有远程 origin
When 用户将 origin 重命名为 upstream
Then 后端执行 `git remote rename origin upstream` 且远程列表更新且引用该远程的跟踪分支更新

### Scenario: 远程删除
Given 仓库有远程 temp
When 用户选择删除该远程
Then 后端执行 `git remote remove temp` 且远程列表移除该远程且指向 temp 的分支配置被清理

### Scenario: 远程 Tag 删除
Given 仓库有已推送到远程的 tag v1.0
When 用户删除该 tag 并勾选"同时删除远程 tag"
Then 后端先执行 `git push origin :refs/tags/v1.0` 成功后再执行本地 `git tag -d v1.0` 且远程不再包含该 tag 且本地 tag 已删除

## Requirement: revert Revert（Phase 3）

反转提交（提交级 `git revert`）。merge commit 与 root commit 禁止直接 Revert。

**API**（axum 0.7 路由语法 `:id`）：
- `POST /api/repos/:id/revert` — 反转提交（body `{ "commits": ["<hash>", ...] }`；`git revert <hash>...`；写操作 15s 超时）
- `POST /api/repos/:id/revert/abort` — 中止（`git revert --abort`；无进行中操作时返回 400）
- `POST /api/repos/:id/revert/continue` — 冲突解决后继续（`git revert --continue`，GIT_EDITOR=true；无进行中操作时返回 400）
- `POST /api/repos/:id/revert/skip` — 跳过当前空 revert（`git revert --skip`；无进行中操作时返回 400）

**流程**（参考 rebased `GitRevertProcess`）：
1. 前置校验（**遍历全部 commits**）：
   - 每个提交 `git rev-parse --verify <hash>^{commit}`（不存在 → 404）
   - 每个提交 `git rev-list --parents -n 1 <hash>`：父数 0（root commit）→ 400 ROOT_COMMIT；父数 > 1（merge commit）→ 400 REVERT_MERGE_COMMIT
   - `op_in_progress` 非空 → 409 拒绝
2. 工作区有未提交变更（staged/unstaged/conflicted）时返回 WORKSPACE_DIRTY
3. 执行 `git revert <hash>...`（**前端按新→旧顺序传递 commits**——`git revert A B` 应按时间倒序逐条反转，正序会冲突）；冲突 → CONFLICT + `mark_dirty` + 复用冲突解决与 abort/continue（`op_in_progress` 显示 "revert"）
4. 空 revert（"The previous revert is now empty"）→ 返回 409 EMPTY_COMMIT + 前端引导 skip
5. 成功 → 新增反转提交（消息 `Revert "<subject>"`）

**前端交互**：
- 入口：提交历史/日志图提交行 → "Revert" 按钮（merge commit 禁用 + tooltip"merge 提交不可直接 Revert"，依据 `parents.len() > 1`）
- 冲突横幅：按 `op_in_progress` 显示"Revert 冲突" + 中止/继续按钮（"继续"需 conflicted 为空）
- 空 revert：对话框提示 + "跳过/中止"两个出口 + 横幅 skip 按钮

### Scenario: Revert 提交
Given 仓库 HEAD 提交 C 修改了文件 A
When 用户选择提交 C 并点击"Revert"
Then 后端执行 `git revert <C>` 且新增一个反转提交且文件 A 恢复到 C 之前的状态

### Scenario: Revert merge commit 拒绝
Given 仓库存在 merge commit
When 用户尝试 Revert 该 merge commit
Then 后端返回 400 REVERT_MERGE_COMMIT 且不创建提交

### Scenario: Revert root commit 拒绝
Given 仓库存在 root commit（无父提交）
When 用户尝试 Revert 该 root commit
Then 后端返回 400 ROOT_COMMIT 且不创建提交

### Scenario: Revert 冲突
Given 仓库 Revert 操作产生冲突
When 用户解决冲突后点击"继续 Revert"
Then 执行 `git revert --continue` 且新增反转提交；或点击"中止 Revert"执行 `git revert --abort` 恢复原状

### Scenario: Revert 空提交跳过
Given 仓库待 revert 的提交相对当前分支为空（变更已被其他提交包含）
When 用户执行 Revert 并收到 EMPTY_COMMIT 后点击"跳过"
Then 后端执行 `git revert --skip` 且不创建新提交且 `op_in_progress` 恢复为 null

## Requirement: gitignore .gitignore 管理（Phase 3）

查看/编辑/追加 .gitignore 规则。变更后刷新仓库状态使忽略规则即时生效。

**API**（axum 0.7 路由语法 `:id`）：
- `GET /api/repos/:id/gitignore` — 读取 .gitignore 内容（文件不存在返回空字符串；`?target=info-exclude` 可选读 `.git/info/exclude`）
- `PUT /api/repos/:id/gitignore` — **全量覆盖** .gitignore 内容（body `{ "content": "..." }`；`?target=info-exclude` 可选写 `.git/info/exclude`；写操作 15s 超时）
- `POST /api/repos/:id/gitignore/add` — 追加规则（body `{ "rules": ["*.log", "build/"] }`；追加到文件末尾，处理空文件/尾换行/CRLF；写操作 15s 超时）

**流程**：
1. 读取：`fs::read_to_string(<root>/.gitignore)`（不存在 → 空）
2. 追加：按文件既有行尾风格追加（CRLF 文件追加 CRLF，LF 文件追加 LF；避免混合行尾）；新规则逐条校验**不含换行**（含内嵌 `\n` 拒绝）；空文件直接写规则
3. 写入用**临时文件 + rename 原子替换**（避免崩溃留半截文件）；复用既有锁模板（write_guard + rw_lock + InterProcessLock + mark_dirty）
4. `target` 参数白名单：仅允许字面量 `info-exclude`（其他值 400）；默认路径固定 `<root>/.gitignore`（防 query 参数路径越界）
5. 写入后 `mark_dirty` + 前端 `refreshStatus(true)` 强制刷新（绕过后端 2s 缓存），使匹配规则的未跟踪文件从变更列表消失

**前端交互**：
- 入口：变更 tab ops 行按钮（与暂存/回滚一组，但用分隔线或次级样式区分——该按钮不依赖选中态，避免与选中驱动按钮语义混排）→ GitignoreDialog（文本域全量编辑 + 追加规则输入框）
- **未跟踪文件组每行"忽略"快捷入口**：用户看到一堆 untracked 想忽略某文件时，行内"忽略"按钮自动 append 该文件规则 + `refreshStatus(true)`（最高频直觉操作）
- GitignoreDialog 布局：对话框 `width="640px"`；`el-input type="textarea" :rows="14"`（mono 字体）+ el-divider 分隔 + 追加行（el-input + "追加规则"按钮）
- 保存按钮 await（PUT/POST + `refreshStatus(true)`）完成后再关闭对话框（避免变更列表短暂仍显示被忽略文件）
- 全量覆盖模式：保存前提示"将覆盖现有内容"；追加模式提示"将在文件末尾追加 N 条规则"（确认强度区分）；保存失败时文本域内容保留

### Scenario: .gitignore 未跟踪文件快捷忽略
Given 仓库有未跟踪文件 `a.log`
When 用户在未跟踪分组点击该行的"忽略"按钮
Then 后端追加 `a.log` 规则到 .gitignore 且 `a.log` 从变更列表消失

### Scenario: .gitignore 全量覆盖提示
Given 仓库 .gitignore 已有内容
When 用户编辑后保存（全量覆盖模式）
Then 保存前弹出"将覆盖现有内容"确认提示且确认后写入成功

### Scenario: .gitignore 查看与追加
Given 仓库有 .gitignore 文件或 .git 目录且存在 `a.log` 未跟踪文件
When 用户打开 .gitignore 管理面板并追加规则 `*.log`
Then 规则写入 .gitignore 且 `a.log` 从变更列表消失

### Scenario: .gitignore 不存在时创建
Given 仓库无 .gitignore 文件且存在 `a.log` 未跟踪文件
When 用户追加第一条规则 `*.log`
Then 创建 .gitignore 文件且写入该规则且 `a.log` 从变更列表消失

### Scenario: .gitignore——target 参数越界拒绝
Given 用户请求 `GET /gitignore?target=../../etc/passwd`
When 后端处理该请求
Then 返回 400 拒绝（target 仅允许 info-exclude）且不读取越界路径

## Requirement: commit-search Commit 搜索（Phase 3）

按消息/作者/hash 前缀搜索提交。搜索范围为当前分支全部历史。

**API**（axum 0.7 路由语法 `:id`）：
- `GET /api/repos/:id/search?q=<query>&type=<message|author|hash>&page=1&per_page=50` — 搜索提交（`git log --date-order [--grep=<q>|--author=<q>] --fixed-strings --regexp-ignore-case --skip=<skip> --max-count=<per_page> --pretty=format:%H%x09%P%x09%an%x09%ar%x09%s`；hash 类型用 `git log <q> -1 --pretty=format:%H...`；支持分页，`has_more` 用拉取 per_page+1 判断）

**搜索规则**：
- 空仓库（无 HEAD）：直接返回空列表 + `has_more: false`，不执行 git log（不 500）
- message：`git log --grep=<q> --fixed-strings --regexp-ignore-case`（`--fixed-strings` 避免 `(`、`[` 等被当正则）；模式 ≥3 字符，否则返回 400
- author：`git log --author=<q> --fixed-strings --regexp-ignore-case`；模式 ≥3 字符
- hash：**先校验 `q` 全为 hex 字符（7-40 位）否则 400**（防分支名/tag/HEAD 混入）；`git log <q> -1 --pretty=format:%H...`（≥7 字符前缀匹配，忽略大小写；短 hash 歧义 stderr "is ambiguous" → 404；非 commit 对象 → 404）
- `q` 长度上限 256 + 拒绝控制字符（含换行）
- 结果按时间倒序（`--date-order`），响应含 `has_more` 分页标记
- 按 type 只传对应参数（message/author 不同时传），不用 `--all-match`

**前端交互**：
- 入口：CommitHistory 顶部独立一行 `[el-input(clearable + prefix-icon Search, placeholder="搜索提交（消息≥3字符 / hash≥7）")] [el-select(类型：消息/作者/hash, width 90px)]`（size=small 对齐 sidebar 控件）；放"提交历史"标题行下方
- **按 type 分别设最小长度阈值**（hash 7、message/author 3），不足时禁用搜索/不清空结果/不发请求；hash 类型输入非 hex 时前端即时报错（不必等 3 字符规则）
- **防抖 + 请求竞态**：输入变化时重置 page=1 + `AbortController` 或递增序列号比对丢弃过期响应；`el-input` 请求中加 `loading`（输入框内小 spinner）
- **结果列表**：复用提交行渲染（hash/消息/meta，含右键菜单）+ 命中关键词 `<mark>` 高亮（主色底）；结果态标题行切换为"搜索结果 (N)" + 清空搜索按钮
- 结果分页用"加载更多"按钮（el-button size=small text）+ `has_more`（搜索结果无 total，不复用 PaginationBar）
- 搜索态退出/切换 tab 后恢复普通提交历史（分页游标重置）
- 点击结果 → 主区显示该提交详情（抽共享 CommitDetailDrawer，LogGraph 与搜索共用）
- 空结果 → el-empty "无匹配提交"空态

### Scenario: Commit 搜索——结果高亮
Given 仓库有提交消息含关键词 "fix"
When 用户搜索 "fix" 且结果列表渲染
Then 结果行消息中的 "fix" 以高亮标记（mark/highlight class）显示

### Scenario: Commit 搜索——结果点击打开详情
Given 仓库搜索结果含某提交
When 用户点击该结果行
Then 主区打开 CommitDetailDrawer 且抽屉显示该提交的完整 hash/消息/作者/日期

### Scenario: Commit 搜索——加载更多
Given 仓库有超过 per_page 条匹配提交
When 用户点击"加载更多"按钮
Then 结果列表追加下一页提交且按钮在 has_more 为 false 时消失

### Scenario: Commit 搜索——按消息
Given 仓库有多个提交且部分提交消息含关键词 "fix"
When 用户在搜索框输入 "fix"（≥3 字符）并选择"消息"类型
Then 显示消息包含 "fix" 的提交列表且结果按时间倒序

### Scenario: Commit 搜索——按 hash
Given 仓库有提交 hash 以 abc1234 开头
When 用户输入 "abc1234"（≥7 字符）并选择"hash"类型
Then 显示该提交且高亮

### Scenario: Commit 搜索——按作者
Given 仓库有多个作者的提交
When 用户输入作者名 "Test"（≥3 字符）并选择"作者"类型
Then 显示该作者的提交列表

### Scenario: Commit 搜索——空结果
Given 仓库无匹配关键词的提交
When 用户搜索不存在的关键词
Then 显示"无匹配提交"空态且不报错

### Scenario: Commit 搜索——短关键词拒绝
Given 用户输入 1 个字符
When 用户执行搜索（type=message）
Then 后端返回 400 提示关键词至少 3 字符且不执行 git log

### Scenario: Commit 搜索——空仓库
Given 仓库已 git init 但无任何提交
When 用户执行搜索
Then 返回空列表且 has_more 为 false 且不报错

### Scenario: Commit 搜索——hash 类型非 hex 拒绝
Given 用户输入 "main"（分支名）并选择"hash"类型
When 用户执行搜索
Then 后端返回 400 提示 hash 需为 hex 字符且不执行 git log

## Requirement: config-bootstrap 应用启动框架与全局配置（T0: 3.1.1）

为 Heimdall backend 建立应用启动框架、应用生命周期、全局配置存储与应用标识/品牌的最小骨架，使后续阶段（3.1.2~3.1.5、3.2.x）能在统一的应用上下文与配置加载机制上并行开发。本次为 T0 阶段 3.1.1，仅交付骨架，不实现 Rebased 4 项独有功能（配置中心化路径重定向、索引开关、Git Log 位置开关、TextMate vue bundle），这些属于后续阶段。

**启动框架**：将当前 `main.rs` 的 7 类混合职责（internal subcommand 分发、控制台/单例互斥、AppState 构造、Router 装配、端口解析与绑定、Tray/浏览器启动、Graceful shutdown 接线）拆分为模块化子模块（如 `src/lifecycle/`、`src/config/`、`src/brand/`），保持单 crate 结构（不引入 workspace）。引入显式生命周期阶段抽象：`init → startup → running → shutdown`。
- **init 阶段**：解析命令行参数（internal subcommand、`--no-browser`、`--show-console`）、读取环境变量（`HEIMDALL_PORT`、`HEIMDALL_TEST`、`HEIMDALL_CONFIG_PATH`、`HEIMDALL_SHUTDOWN_FILE`）、加载全局配置（`~/.heimdall/config.toml`）、合并配置优先级（环境变量 > 配置文件 > 默认值）、构造 AppConfig。
- **startup 阶段**：构造 AppState（CSRF token 生成、`~/.heimdall/` 目录创建、projects 路径计算、生命周期阶段状态）、装配 Router（CORS、`/api` 前缀、static handler、body limit）、解析并绑定端口（配置端口：默认 2652、配置文件可覆盖、+1..+48 回退）、Windows 桌面模式下启动单例互斥检查与托盘、启动浏览器自动打开。
- **running 阶段**：`axum::serve` 监听，提供 `/api/health`（返回 200 + phase）、`/api/about`（返回品牌信息）与既有 `/api/*` 路由。
- **shutdown 阶段**：Windows 桌面模式下轮询托盘退出信号（200ms）触发 shutdown；测试模式/非 Windows 下通过 `HEIMDALL_SHUTDOWN_FILE` 标记文件（上升沿：启动时清理既有文件，仅新创建触发；只认普通文件，目录/删除失败记录错误）或 Ctrl+C 触发 shutdown（修复 MVP 测试模式无 shutdown 接入点）；130s 兜底超时强退（对齐 `git.rs::COMPLEX_OP_TIMEOUT=120s` + 10s 余量）；支持注册 shutdown 钩子（按注册顺序执行，panic 隔离——默认 unwind 下 `catch_unwind` 真实有效，单个钩子 panic 不影响后续钩子；**每个钩子在独立线程执行 + 10s 超时上限**（`HOOK_TIMEOUT_SECS`），死循环钩子被强制跳过，不再卡死 130s 强退路径——R3 审查问题 2）。

**应用生命周期**：定义显式的生命周期阶段枚举（`AppPhase::{Init, Startup, Running, Shutdown}`），在 `AppState` 中以 `AtomicU8` 共享阶段状态，`/api/health` 暴露当前阶段（`{"status":"ok","phase":"running"}`）。定义 shutdown 信号传递机制（`oneshot::Sender<()>` 或等价机制），使后续阶段可注册启动后事件（`register_post_startup_hook`）与 shutdown 钩子（`register_shutdown_hook`）。修复测试模式下当前完全无 shutdown 接入点的问题（当前测试模式仅 `server.await` 阻塞到 Ctrl+C）。

**全局配置存储**：引入 `AppConfig` 结构体与配置加载/保存模块：
- 配置文件路径：`~/.heimdall/config.toml`（TOML 格式，新增 `toml` crate 依赖）；可用 `HEIMDALL_CONFIG_PATH` 环境变量覆盖（供集成测试隔离配置目录）。
- 默认值：端口 `2652`、`API_PREFIX="/api"`、`MAX_BODY_SIZE=1024*1024`、`MAX_RECENT_PROJECTS=20`（从 main.rs 顶部与 state.rs 收口到 config 模块）。
- CSRF header 名：静态常量 `x-heimdall-csrf`（**不放入 AppConfig**——CSRF header 名是安全协议的一部分，前后端必须一致；可配置化会导致自定义值下前端硬编码 header 全部 403，R3 审查问题 1）。
- 加载优先级：环境变量 > 配置文件 > 默认值（保持 MVP 现有 `HEIMDALL_PORT` 行为不变）。
- 反序列化策略：`#[serde(deny_unknown_fields, default)]`——未知字段解析报错（拼错字段名可见），缺失字段回退默认值。
- 原子保存：temp 文件 + rename（复用 state.rs 既有原子写模式）。
- 解析失败降级：`config.toml` 解析失败（TOML 语法错误/未知字段）时记录错误到 stderr 并以默认值启动（不退出）。
- IO 错误降级：读取配置文件 IO 错误（权限/目录）时记录错误到 stderr 并以默认值启动（不退出）。
- 文件不存在：使用默认值启动并确保 `~/.heimdall/` 目录存在。
- 无效环境变量：`HEIMDALL_PORT` 无效值记录错误到 stderr（不覆盖端口），main.rs 严格 `exit(1)` 拒绝启动。
- `projects.json` 路径与格式不变（保留 JSON，避免破坏现有最近项目持久化）。
- 预留配置中心化项目键算法接口（`project_key(project_root: &Path) -> String`），严格对齐 Rebased `NestedProjectStorePathManager.toRelativeWithNoDriveLetterSyntax()`——Windows 盘符形态路径（第二个字符为冒号）替换第一个冒号为反斜杠（`replaceFirst(':', '\\')`），非盘符路径（如 Linux 含冒号文件名）不做替换；再去掉开头分隔符，合并连续分隔符（对齐 Java `Paths.get` 规范化），供 3.2.4 阶段实现配置中心化路径重定向使用。

**应用标识与品牌**：引入 `AppInfo` 常量结构（编译期常量），对齐 Rebased 品牌规格的用户可见行为：
- `product_name: &str = "Heimdall"`
- `company: &str = "detachhead"`
- `company_url: &str = "https://github.com/detachhead"`
- `motto: &str = "A git client based on the Intellij platform"`
- `version: &str` 从 Cargo.toml `CARGO_PKG_VERSION` 编译期注入
- `show_splash: bool = false`（不显示启动 splash，对齐 Rebased `useSplash = false`）
- `show_ai_promotion: bool = false`（不显示 AI 推广窗，对齐 Rebased `-Dllm.show.ai.promotion.window.on.start=false`）

应用标识作为品牌信息单一来源，供 `/api/about` 端点、后续关于对话框、窗口标题等使用。

**API**：
- `GET /api/health`：返回 HTTP 200 + JSON `{ "status": "ok", "phase": "<current-phase>" }`（phase 为当前生命周期阶段：init/startup/running/shutdown）。
- `GET /api/about`：返回 JSON `{ "product_name": "Heimdall", "company": "detachhead", "company_url": "https://github.com/detachhead", "motto": "A git client based on the Intellij platform", "version": "<CARGO_PKG_VERSION>" }`。

**保留的 MVP 行为（不变量）**：
- 端口默认 2652、`HEIMDALL_PORT` 环境变量覆盖优先级不变。
- `HEIMDALL_TEST` 与 `--no-browser` 行为不变。
- Windows 单例互斥（2652..=2699 端口探测）行为不变。
- Windows 托盘（独立 OS 线程 + AtomicBool 退出信号）行为不变。
- 最近项目持久化（`~/.heimdall/projects.json`，默认 MAX_RECENT_PROJECTS=20 从 AppConfig 读取，原子写）行为不变。
- CSRF token（32 字符十六进制）行为不变。
- API_PREFIX=/api、MAX_BODY_SIZE 行为不变；CSRF_TOKEN_HEADER 为静态常量 "x-heimdall-csrf"（不可配置，前后端一致）。
- `internal subcommand`（`_heimdall-seq-editor`、`_heimdall-msg-editor`）行为不变。
- Rust 依赖保持 `tokio current_thread` flavor，不引入 `rt-multi-thread`。
- `profile.release` 体积优化配置：`opt-level="z"`, `lto="thin"`, `codegen-units=1`, `strip=true` 保留；**移除 `panic="abort"` 改用默认 unwind**（支持 shutdown 钩子/启动后事件 panic 隔离，N1 修复），release 二进制体积由验证脚本 6MB 断言覆盖。

### Scenario: 应用启动后处于 running 阶段且 /api/health 返回 200
Given 应用以默认配置启动且未设置 HEIMDALL_PORT 环境变量
When 应用完成 startup 阶段进入 running 阶段且监听 2652 端口
Then `GET /api/health` 返回 HTTP 200 且响应 JSON `{"status":"ok","phase":"running"}` 中 phase 为 Running

### Scenario: 托盘退出触发 shutdown 钩子并退出
Given 应用在 Windows 桌面模式运行且已注册 shutdown 钩子
When 用户点击托盘菜单退出
Then shutdown 钩子按注册顺序执行（panic 隔离：默认 unwind 下 catch_unwind 捕获单个钩子 panic，后续钩子仍执行）且应用在 130s 内退出

### Scenario: 测试模式可通过 shutdown 信号触发退出
Given 应用以 HEIMDALL_TEST 模式启动且设置 HEIMDALL_SHUTDOWN_FILE 环境变量指向标记文件
When 外部创建该标记文件
Then 应用触发 graceful shutdown（等待在途请求完成）并执行 shutdown 钩子后退出，不再仅依赖 Ctrl+C

### Scenario: 全局配置文件不存在时使用默认值启动
Given `~/.heimdall/config.toml` 不存在且首次启动
When 应用执行 init 阶段加载配置
Then 应用以默认配置（端口 2652、API_PREFIX=/api、MAX_BODY_SIZE=1MB）启动成功且 `~/.heimdall/` 目录被创建

### Scenario: 全局配置文件存在时按文件值覆盖默认值
Given `~/.heimdall/config.toml` 存在且包含有效 TOML（如自定义端口 3000）
When 应用执行 init 阶段加载配置
Then 应用按文件值加载配置（端口 3000）且文件值缺失的字段使用默认值

### Scenario: 全局配置文件解析失败时降级默认值并记录错误
Given `~/.heimdall/config.toml` 存在但内容为非法 TOML
When 应用执行 init 阶段加载配置
Then 应用记录错误到 stderr 并以默认值启动且不退出

### Scenario: 环境变量优先级高于配置文件
Given `~/.heimdall/config.toml` 设置端口为 3000 且 HEIMDALL_PORT 环境变量设置为 4000
When 应用执行 init 阶段加载配置
Then 应用使用端口 4000（环境变量 > 配置文件 > 默认值）

### Scenario: AppInfo 常量结构包含 Rebased 对齐的品牌字段
Given 应用编译期常量 AppInfo
When 读取 AppInfo 字段
Then product_name 为 "Heimdall"、company 为 "detachhead"、company_url 为 "https://github.com/detachhead"、motto 为 "A git client based on the Intellij platform"、version 与 Cargo.toml CARGO_PKG_VERSION 一致、show_splash 为 false、show_ai_promotion 为 false

### Scenario: /api/about 返回应用标识信息
Given 应用已启动并监听
When 调用 `GET /api/about`
Then 返回 JSON 且 product_name 为 "Heimdall"、company 为 "detachhead"、company_url 为 "https://github.com/detachhead"、motto 为 "A git client based on the Intellij platform"、version 与 Cargo.toml 一致

### Scenario: 配置中心化项目键算法预留接口
Given 配置模块提供 project_key(project_root) 接口
When 对路径 `/home/user/projects/foo`（Linux）调用
Then 返回 "home/user/projects/foo"（去掉开头 `/`）

### Scenario: 配置中心化项目键算法——Windows 路径
Given 配置模块提供 project_key(project_root) 接口
When 对路径 `D:\dev\foo`（Windows）调用
Then 返回 "D\dev\foo"（对齐 Rebased replaceFirst(':', '\\') 替换第一个冒号，合并连续分隔符，再去掉开头分隔符）

### Scenario: MVP 行为——最近项目持久化不变
Given 应用启动且 `~/.heimdall/projects.json` 存在
When 应用读写最近项目列表
Then projects.json 保持 JSON 格式（ProjectsFile 结构）且默认 MAX_RECENT_PROJECTS=20（从 AppConfig.max_recent_projects 读取，config.toml 可覆盖）且原子写（temp + rename）

### Scenario: MVP 行为——单例互斥不变
Given Windows 桌面模式且已有实例运行
When 第二个实例启动
Then 第二个实例探测 2652..=2699 端口范围并打开浏览器访问已有实例后退出

## Requirement: nio-fs 虚拟文件系统（T0: 3.1.3）

为 Heimdall backend 建立虚拟文件系统（VFS）基础设施，使后续阶段（3.1.2 项目模型、3.2.x 编辑器/索引、3.3.x Git 变更跟踪）能在统一文件视图上并行开发。本次为 T0 阶段 3.1.3，仅交付 VFS 核心抽象（VirtualFile/VirtualFileSystem）、文件状态缓存（FileStateCache + TTL）、文件变更监听（notify + 250ms 去抖动）、最小可用 REST API 与生命周期集成；不实现全文索引、文件类型识别、TextMate 高亮（属后续阶段）。

### VFS 抽象

引入 `VirtualFile` 抽象（封装路径、相对路径、元数据），`VirtualFileSystem` 为入口**结构**（持有 `cache: Arc<FileStateCache>`、`watchers: Mutex<HashMap<String, WatcherHandle>>`、`cache_ttl: Duration`——`project_root`/`project_key` 为**方法参数**而非结构体字段，支持单实例多项目共享一个 VFS）。VFS 通过 `crate::config::project_key(project_root)` 算法计算缓存键命名空间（沿用 config-bootstrap 已交付实现，不引入新算法）。

- **VirtualFile 字段**：`absolute_path: PathBuf`、`relative_path: PathBuf`（相对 `project_root`）、`metadata: FileMetadata`。
- **FileMetadata 字段**：`mtime: SystemTime`、`size: u64`、`is_dir: bool`、`is_symlink: bool`、`content_hash: Option<String>`（默认 `None`，本次不计算内容 hash）。
- **VirtualFileSystem 接口**：
  - `find_file(&self, project_root: &Path, relative_path: &Path) -> AppResult<Option<VirtualFile>>`：从缓存或磁盘读取单个文件元数据；不存在返回 `Ok(None)`，不报错。
  - `list(&self, project_root: &Path, dir_relative_path: &Path) -> AppResult<Vec<VirtualFile>>`：列出目录直接子项；按目录在前/文件在后、名称不区分大小写排序；不存在或非目录返回 `Err`。
  - `refresh(&self, project_root: &Path, relative_path: &Path) -> AppResult<()>`：强制刷新单个文件的缓存。
  - `refresh_all(&self, project_root: &Path) -> AppResult<()>`：强制刷新整个项目所有缓存项。
  - `start_watcher(self: &Arc<Self>, project_root: &Path) -> AppResult<()>`：启动 notify 递归监听器（按 `project_key(project_root)` 注册）。
  - `stop_watcher(&self, project_root: &Path) -> AppResult<()>`：停止并清理监听器。
- **AppState 集成**：`AppState` 新增 `vfs: Arc<VirtualFileSystem>`，在 startup 阶段构造（不预加载项目）；shutdown 阶段**并行**停止所有监听器并清空缓存。

### 文件变更监听

基于 `notify = "6"` crate 启动项目根递归监听。监听器在独立 `std::thread::spawn` 中运行 notify 事件循环（避免阻塞 tokio current_thread runtime），通过 `tokio::sync::mpsc::unbounded_channel` 投递事件到 tokio runtime；tokio 任务消费事件做 250ms 去抖动后使对应缓存项失效（标记为「待刷新」，下次 `find_file`/`list` 时重新从磁盘读取）。

- **去抖动策略**：250ms coalesce 窗口——同路径多次事件合并为一次缓存失效；窗口外（>300ms 间隔）的多次写入触发多次失效。用 `tokio::time::sleep` + `HashMap<PathBuf, Instant>` 跟踪待触发路径。
- **监听器取消**：每个项目的监听器持有 `JoinHandle<()>` + 共享 `AtomicBool` shutdown flag + `PollWatcher`；shutdown 时置位 flag + drop watcher 唤醒监听线程退出 + `JoinHandle::join` 等待退出（超时上限 5s）；监听器 drop 后不再持有项目目录的文件句柄（Windows 上可删除/重命名目录）。**并行 shutdown**：`shutdown_all` 用 `std::thread::scope` 并行 join 所有监听器——N 个监听器总耗时 ≈ max(5s) 而非 5s×N，不冲突 lifecycle HOOK_TIMEOUT_SECS=10s。
- **事件去抖动**：notify 原始事件（Create/Modify/Remove/Rename）转换为内部 `VfsEvent { path: PathBuf, kind: VfsEventKind }`；250ms 窗口内同 path 的多次事件合并为最后一次的 kind；窗口结束后调用 `cache.invalidate(project_key, path)`（路径经 `normalize_rel` 归一化为 `/`——Windows notify 事件 `\` 与前端 `/` 命中同一缓存键）。

### 文件状态缓存

`FileStateCache` 用 `Mutex<HashMap<(String, PathBuf), FileCacheEntry>>` 实现（`Mutex` 而非 `RwLock`——current_thread runtime 下竞争可忽略，写多读少场景 Mutex 更简单；Mutex poison 用 `unwrap_or_else(|p| p.into_inner())` 恢复而非传播 panic）。缓存键为 `(project_key, normalized_relative_path)`（`normalize_rel` 统一分隔符为 `/`），缓存项为 `FileCacheEntry { metadata: FileMetadata, cached_at: Instant, last_access: Instant }`。

- **TTL**：默认 5 秒（VFS 模块常量 `DEFAULT_VFS_CACHE_TTL_SECS = 5`，不放入 AppConfig——保持配置面最小化）；TTL 内缓存命中直接返回，TTL 外重新从磁盘读取并回填。
- **容量上限**：`DEFAULT_VFS_CACHE_MAX_ENTRIES = 50000`——超过时按 `last_access` LRU 淘汰最旧条目，防止大仓库（Linux kernel 级数万文件）无界增长 OOM。
- **disk_reads 计数**：`FileStateCache` 持有 `AtomicU64 disk_reads`，`find_file`/`list`/`collect_tree` 未命中从磁盘读取时递增——供单元测试区分「缓存命中」与「磁盘读取」（V6 断言加强）。
- **失效模式**：
  - TTL 过期：下次访问时重新读取并回填。
  - 监听器事件触发：立即标记失效（移除缓存项），下次访问时重新读取。
  - `refresh(path)`/`refresh_all()`：强制移除对应缓存项，下次访问时重新读取。

### VFS REST API

新增端点（与既有 `/api/fs/*`、`/api/repos/*` 平级）：
- `GET /api/vfs/:project_id/tree?depth=N`：返回项目根下文件树，`depth` 默认 1（只列直接子项）；响应 JSON `{ "project_id": "<id>", "path": "<root>", "entries": [VirtualFile] }`；对未打开的 `project_id` 返回 404；`depth` 上限 5 防止爆炸；对路径遍历攻击（`?path=../../`）返回 400。
- `GET /api/vfs/:project_id/file?path=<relative>`：返回文件元数据 + 内容（小文件 ≤1MB 直接返回内容，大文件返回 413 提示用 `/raw`）；响应 JSON `{ "path": "<relative>", "metadata": FileMetadata, "content": "<base64 or text>" }`；对未打开的 `project_id` 返回 404；对路径遍历攻击返回 400。
- `POST /api/vfs/:project_id/refresh`：强制刷新整个项目缓存；返回 200 + `{ "refreshed": true }`。

所有 VFS 端点：
- GET 读端点（tree/file）复用 `check_host`（防 DNS rebinding）；POST 写端点（refresh）复用 `check_csrf_and_host`（CSRF + Host——与既有 `/api/repos/*` 写端点一致）。
- 复用 `ensure_within(project_root, candidate)` 路径遍历保护（main.rs 既有工具函数）。
- 复用 `project_id` 查找逻辑（从 `AppState::read_projects` 查找 `ProjectInfo`，复用既有 `project_id` 算法）。

### 生命周期集成

- **startup 阶段**：`AppState::new_with_config` 构造 `VirtualFileSystem::new()`（空缓存，无监听器）；通过 `hooks.register_shutdown_hook` 注册 VFS shutdown 钩子（停止所有监听器 + 清空缓存）。
- **项目打开**：在 `/api/projects` POST 打开项目时，调用 `vfs.start_watcher(project_root, project_key)` 启动监听器（best-effort，失败记录 stderr 不阻塞项目打开）。
- **项目关闭**：在 `/api/projects/:id` DELETE 关闭项目时，调用 `vfs.stop_watcher(project_key)` 停止监听器。
- **shutdown 阶段**：shutdown 钩子执行时停止所有监听器并清空缓存。

**保留的不变量**：
- 端口默认 2652、`HEIMDALL_PORT` 环境变量覆盖优先级不变。
- `HEIMDALL_TEST` 与 `--no-browser` 行为不变。
- Windows 单例互斥（2652..=2699 端口探测）行为不变。
- Windows 托盘（独立 OS 线程 + AtomicBool 退出信号）行为不变。
- 最近项目持久化（`~/.heimdall/projects.json`，默认 MAX_RECENT_PROJECTS=20，原子写）行为不变。
- CSRF token（32 字符十六进制）、CSRF header 名 `x-heimdall-csrf` 不变。
- API_PREFIX=/api、MAX_BODY_SIZE 行为不变。
- `internal subcommand`（`_heimdall-seq-editor`、`_heimdall-msg-editor`）行为不变。
- `tokio current_thread` flavor 不变（notify 在独立 `std::thread` 里跑事件循环）。
- `profile.release` 体积优化配置不变；`notify = "6"` 新增依赖后 release 二进制体积增量 ≤ 500KB。
- 既有 `/api/fs/browse`、`/api/fs/drives`、`/api/fs/canonical` 行为不变（VFS 是叠加层）。

### Scenario: VirtualFile 元数据加载——存在文件
Given 应用启动且已打开一个项目（project_root 指向临时目录，含 `README.md`）
When 调用 `VirtualFileSystem::find_file(project_root, Path::new("README.md"))`
Then 返回 `Ok(Some(VirtualFile))` 且 absolute_path 为 `<project_root>/README.md` 且 relative_path 为 `README.md` 且 metadata.is_dir 为 false 且 metadata.size > 0

### Scenario: VirtualFile 元数据加载——不存在文件
Given 应用启动且已打开一个项目
When 调用 `VirtualFileSystem::find_file(project_root, Path::new("nonexistent.txt"))`
Then 返回 `Ok(None)`（不报错）

### Scenario: VirtualFileSystem list——目录子项
Given 应用启动且已打开一个项目（project_root 含子目录 `src/` 和文件 `README.md`）
When 调用 `VirtualFileSystem::list(project_root, Path::new(""))`（项目根）
Then 返回 `Ok(Vec<VirtualFile>)` 且至少 2 项且 `src/`（is_dir=true）排在 `README.md`（is_dir=false）之前

### Scenario: VirtualFileSystem list——非目录返回错误
Given 应用启动且已打开一个项目（`README.md` 是文件）
When 调用 `VirtualFileSystem::list(project_root, Path::new("README.md"))`
Then 返回 `Err(AppError)`（非目录错误）

### Scenario: 文件变更监听——新文件触发缓存失效
Given 应用启动且已打开一个项目且 VFS 已启动监听器
When 在项目根下创建新文件 `vfs-test-create.txt`
Then 250ms～2s 内 VFS 缓存中该路径的元数据被标记失效或重新加载

### Scenario: 文件变更监听——同路径多次事件去抖动
Given 应用启动且已打开一个项目且 VFS 已启动监听器
When 在 250ms 窗口内对同一文件 `debounce-test.txt` 做 5 次连续 `write`
Then VFS 只触发一次缓存失效（去抖动 coalesce）

### Scenario: 文件变更监听——监听器随项目关闭取消
Given 应用启动且已打开一个项目且 VFS 已启动监听器
When 关闭项目（`DELETE /api/projects/:id`）
Then VFS 停止该项目的监听器且不再持有项目目录的文件句柄（Windows 上可删除/重命名项目根目录而无需先杀进程）

### Scenario: 文件状态缓存——TTL 内命中
Given 应用启动且已打开一个项目且 VFS 缓存 TTL 为 5 秒
When 第一次 `find_file` 从磁盘读取并回填缓存，5 秒内第二次 `find_file` 同一路径
Then 第二次直接返回缓存（不查磁盘，可通过 mtime 一致性验证）

### Scenario: 文件状态缓存——TTL 外失效
Given 应用启动且已打开一个项目且 VFS 缓存 TTL 为 5 秒
When 第一次 `find_file` 回填缓存，5 秒后第三次 `find_file` 同一路径
Then 第三次重新从磁盘读取并回填（可通过修改文件 mtime 验证）

### Scenario: VFS REST API——/api/vfs/:project_id/tree 返回项目文件树
Given 应用启动且已打开一个项目
When 调用 `GET /api/vfs/:project_id/tree`
Then 返回 HTTP 200 且 JSON `entries` 为项目根下直接子项列表且每项包含 name/path/is_dir/size/mtime

### Scenario: VFS REST API——未打开的 project_id 返回 404
Given 应用启动
When 调用 `GET /api/vfs/unknown-id/tree`
Then 返回 HTTP 404

### Scenario: VFS REST API——路径遍历攻击返回 400
Given 应用启动且已打开一个项目
When 调用 `GET /api/vfs/:project_id/file?path=../../etc/passwd`
Then 返回 HTTP 400（路径遍历保护）

### Scenario: VFS REST API——强制刷新缓存
Given 应用启动且已打开一个项目且 VFS 缓存已有部分文件元数据
When 调用 `POST /api/vfs/:project_id/refresh`
Then 返回 HTTP 200 且响应 JSON `{ "refreshed": true }` 且后续 `find_file` 从磁盘重新读取

### Scenario: 生命周期集成——shutdown 钩子停止监听器
Given 应用在 Windows 桌面模式运行且已打开一个项目且 VFS 已启动监听器
When 用户点击托盘菜单退出触发 shutdown
Then shutdown 钩子执行 VFS 清理（停止所有监听器 + 清空缓存）且应用在 130s 内退出

### Scenario: VFS REST API——/api/vfs/:project_id/file 返回文件元数据 + 内容
Given 应用启动且已打开一个项目（含 `README.md`）
When 调用 `GET /api/vfs/:project_id/file?path=README.md`
Then 返回 HTTP 200 且 JSON `path` 为 `README.md` 且 `metadata.is_dir` 为 false 且 `metadata.size > 0` 且 `content` 含文件内容且 `encoding` 为 `text`

### Scenario: VFS REST API——/api/vfs/:project_id/file 对目录路径返回 400
Given 应用启动且已打开一个项目（含子目录 `src/`）
When 调用 `GET /api/vfs/:project_id/file?path=src`
Then 返回 HTTP 400（路径是目录，非文件）

### Scenario: VFS REST API——/api/vfs/:project_id/refresh 强制刷新缓存
Given 应用启动且已打开一个项目且 VFS 缓存已有部分文件元数据
When 调用 `POST /api/vfs/:project_id/refresh`（带 CSRF）
Then 返回 HTTP 200 且响应 JSON `{ "refreshed": true }` 且后续 `find_file` 从磁盘重新读取（对已修改文件读到新值）

### Scenario: 文件状态缓存——refresh(path) 强制失效
Given 应用启动且已打开一个项目且 `README.md` 已在缓存
When 调用 `refresh(project_root, Path::new("README.md"))`
Then `README.md` 缓存项被移除，下次访问重新从磁盘读取

### Scenario: 文件状态缓存——refresh_all() 强制失效整个项目
Given 应用启动且已打开一个项目且多个文件已在缓存
When 调用 `refresh_all(project_root)`
Then 该 project_key 的全部缓存项被移除，下次访问重新从磁盘读取

### Scenario: 文件状态缓存——容量上限 LRU 淘汰
Given VFS 缓存容量上限为 50000 且已接近上限
When 写入新缓存项超过上限
Then 按 `last_access` LRU 淘汰最旧条目，缓存项数不超过上限（防大仓库 OOM）

### Scenario: 文件变更监听——监听器 shutdown 并行不超时
Given 应用在 Windows 桌面模式运行且已打开 N 个项目且每个项目都有监听器
When 用户点击托盘菜单退出触发 shutdown
Then shutdown 钩子并行停止 N 个监听器且总耗时 ≈ max(单监听器 5s) 而非 5s×N（不冲突 lifecycle HOOK_TIMEOUT_SECS=10s，钩子不被强制跳过）

## Requirement: process-exec 进程执行框架（T0: 3.1.4）
为 Heimdall backend 建立模块化的进程执行框架，将现有 MVP 中 git.rs 内联的 tokio::process::Command 调用重构为独立的、可复用的进程执行层。参考 Rebased 项目的进程执行规格，建立通用进程执行器、Git 命令执行器、进程输出解析器框架和事件检测框架，为后续 Git 客户端核心（阶段 3）提供坚实的基础设施。本次为 T0 阶段 3.1.4，仅交付进程执行框架骨架与重构，不实现 IJent、进程提权、进程中介、终端集成等后续阶段功能。

### Scenario: ProcessExecutor 执行 git status 命令并返回输出
Given 一个有效的 Git 仓库路径
And 一个 ProcessExecutor 实例
When 调用 executor.run(repo_root, &["git", "status", "--porcelain=v1"], 15s)
Then 返回 ProcessOutput { stdout, stderr, exit_code: 0, success: true }
And stdout 包含 git status 的 porcelain 格式输出

### Scenario: 命令执行超时后进程被终止
Given 一个 ProcessExecutor 实例
When 调用 executor.run(repo_root, &["git", "log", "--all"], 1ms)
Then 返回 Err(AppError::git_timeout)
And git 子进程已被 kill

### Scenario: GitExecutor 清理继承的 git 环境变量
Given Heimdall 从 git worktree 内启动
When 调用 git_executor.run_utf8(repo_root, &["status"], false)
Then 子进程的 GIT_DIR / GIT_WORK_TREE / GIT_INDEX_FILE 环境变量被清除
And GIT_TERMINAL_PROMPT=0 阻止交互式提示

### Scenario: run_utf8 自动添加 core.quotepath=false 和 core.autocrlf=false
Given 一个 GitExecutor 实例
When 调用 git_executor.run_utf8(repo_root, &["status"], false)
Then 实际执行的命令包含 -c core.quotepath=false -c core.autocrlf=false

### Scenario: GitExecutor 通过信号量限制并发 git 进程数
Given 一个 GitExecutor 实例（semaphore permits = 4）
When 同时发起 6 个 git 命令
Then 最多 4 个 git 进程同时运行
And 其余 2 个等待 permit 释放后执行

### Scenario: EventDetector 从 git stderr 检测合并冲突
Given 一个 ConflictDetector 实例
When git stderr 包含 CONFLICT 信号
Then ConflictDetector::detect_conflict 返回匹配的信号

### Scenario: OutputParser trait 解析 git status porcelain 输出
Given 一个实现了 OutputParser 的 GitStatusParser
When 解析 porcelain v1 格式的 status 输出
Then 返回正确数量的 ChangeEntry

### Scenario: GUI 子系统下 git 子进程不弹出控制台窗口
Given Heimdall 以 windows_subsystem=windows 编译运行
When GitExecutor 在 Windows 上启动 git 子进程
Then 子进程附带 CREATE_NO_WINDOW 标志

### Scenario: 大输出不导致管道死锁
Given 一个 GitExecutor 实例
When git log 输出超过 64KB
Then stdout 和 stderr 被并发读取
And 命令正常完成，不因管道满而 hang 死

### Scenario: 重构后所有现有 Git 操作行为保持不变
Given Heimdall 后端以新进程执行框架重构后
When 执行所有 Git 操作
Then 所有操作的行为与重构前完全一致
And 现有 E2E 测试套件全部通过
