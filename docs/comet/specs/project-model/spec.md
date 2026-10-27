# 项目模型（Project Model）完整目标规格

## 概述

项目模型是 Heimdall 的平台核心基础设施（T0: 3.1.2），对齐 Rebased 项目模型规格（`platform-core/README.md` §3 + §2.3 + `implementation-plan.md` §3.1.2）。它定义项目实体（Project）、模块（Module）、内容根（ContentRoot）、文件归属查询（ProjectFileIndex 等价）与项目打开流程，替换 MVP 版扁平 `ProjectInfo` 的局限，为后续阶段（VFS、Git 仓库模型、UI 项目树）提供稳固的项目模型数据结构与 API 基座。

Heimdall 仅支持 Git，故裁剪 IntelliJ 的多 VCS、多模块、扩展点/服务容器、WorkspaceModel/RhizomeDB 复杂度，保留 Project/Module/ContentRoot 核心抽象与文件归属判定能力。

## 架构

### 模块分层

```
backend/src/
├── project/                      # 新增：项目模型模块
│   ├── mod.rs                    # 模块导出
│   ├── model.rs                  # ModuleInfo / ContentRootInfo 数据结构（单模型，不引入 Project 领域层）
│   ├── file_index.rs             # ProjectFileIndex 等价（文件归属查询，纯函数 + #[cfg(test)] 单元测试）
│   └── tree.rs                   # 文件树构建（结构化文件树 + 轻量 git status 解析 + status cache 复用）
├── model.rs                      # 修改：ProjectInfo 扩展 default_module: Option<ModuleInfo> 字段
├── api.rs                        # 修改：新增 GET /projects/:id/tree，open_project 允许非 Git 目录，get_project 实时检测 is_git_repo
├── state.rs                      # 不变（最近项目列表机制保留）
└── fsutil.rs                     # 不变（project_id 算法不变）
```

### 数据模型关系（单模型）

```
ProjectInfo（API 序列化 + 内部模型，不引入独立 Project 领域层）
  ├── id: String                    # = fsutil::project_id（向后兼容，location_hash 等价）
  ├── path: String                  # 项目根目录（canonical）
  ├── name: String                  # 项目名（目录名）
  ├── branch: Option<String>        # 当前分支（非 Git 目录为 None）
  ├── clean: bool                   # 工作区是否干净（非 Git 目录为 true，表示无 Git 工作区状态）
  ├── is_git_repo: bool             # 是否 Git 仓库
  ├── last_opened: u64              # 最后打开时间戳
  ├── config_dir: Option<PathBuf>    # 配置目录占位（默认 None，3.2.4 配置中心化时填充）
  ├── git_repository_root: Option<String>  # Git 仓库根占位（3.3.1 GitRepository 时填充；Git 项目=Some(path)，非 Git=None）
  └── default_module: Option<ModuleInfo>  # 默认单模块（#[serde(default)] 向后兼容）
        ├── name: String            # 默认与项目同名
        └── content_roots: Vec<ContentRootInfo>
              └── ContentRootInfo
                    ├── path: String              # 内容根路径（默认 = 项目根路径）
                    └── excluded_folders: Vec<String>  # 排除目录（默认 [.git]）
```

### 与现有 ProjectInfo 的关系

直接扩展 `ProjectInfo`（model.rs）新增 `default_module: Option<ModuleInfo>`、`config_dir: Option<PathBuf>` 与 `git_repository_root: Option<String>` 字段（均 `#[serde(default)]` 向后兼容）。不引入独立的 `Project` 内部领域模型层——Heimdall 是低资源消耗单二进制本地 Git 客户端，双模型分离（Project 领域模型 vs ProjectInfo API 模型）带来的收益不抵成本。`ModuleInfo` / `ContentRootInfo` 数据结构定义在 `project/model.rs`。

## Requirement: Project Entity

项目实体（Project）是顶级容器，对齐 Rebased `com.intellij.openapi.project.Project` 接口（`platform-core/README.md` §3.1）。

### Scenario: 打开 Git 仓库目录作为项目

Given 一个本地 Git 仓库目录 `/home/user/my-repo`
When 调用 `POST /api/projects` body `{ "path": "/home/user/my-repo" }`
Then 返回 200，body 为 `ProjectInfo` JSON，其中：
- `id` 等于 `fsutil::project_id(canonical_path)`（SHA-256 前 32 hex，向后兼容）
- `path` 等于 canonical 后的绝对路径
- `name` 等于目录名（`my-repo`）
- `is_git_repo` 等于 `true`
- `default_module.name` 等于 `my-repo`
- `default_module.content_roots` 包含至少一个 ContentRoot，其 `path` 等于项目根路径
- `default_module.content_roots[0].excluded_folders` 包含 `.git`

### Scenario: 打开非 Git 普通目录作为项目

Given 一个非 Git 普通目录 `/home/user/plain-dir`
When 调用 `POST /api/projects` body `{ "path": "/home/user/plain-dir" }`
Then 返回 200，body 为 `ProjectInfo` JSON，其中：
- `id` 等于 `fsutil::project_id(canonical_path)`
- `is_git_repo` 等于 `false`
- `default_module.content_roots` 仍包含项目根路径
- `branch` 等于 `null`，`clean` 等于 `true`（非 Git 目录的默认值）
- 不报错，同时更新最近项目列表

### Scenario: Project 实体字段完整

When 从 `open_project` 构造 `Project` 实体
Then `Project` 包含以下字段：
- `base_path`：canonical 绝对路径
- `name`：目录名（`file_name()`）
- `location_hash`：等于 `fsutil::project_id(&base_path)`
- `is_git_repo`：是否含 `.git` 目录或 `.git` 文件
- `config_dir`：`None`（本次占位，3.2.4 填充）
- `default_module`：默认 `Module`

### Scenario: get_project 实时检测 is_git_repo

Given 一个非 Git 目录已打开为项目，`projects.json` 中缓存 `is_git_repo=false`
When 该目录后续被 `git init` 初始化为 Git 仓库
And 调用 `GET /api/projects/<id>`
Then 返回的 `is_git_repo` 等于 `true`（每次重新检测 `.git` 存在，不依赖 projects.json 缓存过期）

### Scenario: ProjectInfo 单模型（不引入 Project 领域模型层）

When 检查项目模型数据结构
Then 直接扩展 `ProjectInfo` 新增 `default_module: Option<ModuleInfo>` 字段（`#[serde(default)]` 向后兼容），不引入独立的 `Project` 内部领域模型层。`ProjectInfo` 同时作为 API 序列化结构与内部模型。`config_dir` 占位字段直接放在 `ProjectInfo` 上（`Option<PathBuf>`，默认 None）。

### Scenario: 不创建 .idea 目录

When 打开任意目录作为项目
Then 项目根目录下不创建 `.idea` 目录；项目级配置仍用 `~/.heimdall/projects.json` 机制（本次不实现配置中心化）

## Requirement: Module

模块（Module）是项目下的子单位，对齐 Rebased `com.intellij.openapi.module.Module`（`platform-core/README.md` §3.1）。本次仅单默认模块，为后续多模块留扩展点。

### Scenario: 默认模块构造

When 为项目构造默认 Module
Then Module 包含：
- `name`：等于项目 `name`（目录名）
- `content_roots`：包含一个默认 ContentRoot，其 `path` 等于项目 `base_path`

### Scenario: Module 结构对齐 Rebased Module/ContentEntry

When 检查 Module 数据结构
Then `Module` 持有 `content_roots: Vec<ContentRoot>`，结构上对齐 Rebased 的 `ModuleRootModel.getContentEntries()` 抽象，而非把 content_roots 直接挂在 Project 上。

## Requirement: Content Root

内容根（ContentRoot）对齐 Rebased `com.intellij.openapi.roots.ContentEntry` / `ContentFolder`（`platform-core/README.md` §3.2）。

### Scenario: 默认内容根

When 构造默认 ContentRoot
Then ContentRoot 包含：
- `path`：等于项目 `base_path`
- `excluded_folders`：包含 `.git`（默认排除 `.git` 目录）

### Scenario: 自定义排除目录

When 未来扩展自定义排除目录（本次不实现 UI，仅数据结构支持）
Then `excluded_folders` 是 `Vec<String>`（相对路径模式），可包含多个排除目录。

## Requirement: Project Open Flow

项目打开流程对齐 Rebased `PlatformProjectOpenProcessor.doOpenProject` + `ProjectManagerImpl.openProjectAsyncImpl`（`platform-core/README.md` §2.3）。裁剪 EEL 初始化、childProcess 检查、trustedState 检查、frameAllocator、ProjectEntitiesStorage 等 Rebased 历史包袱。

### Scenario: 项目打开流程（任意目录）

When 调用 `POST /api/projects { path }`
Then 执行以下流程：
1. 校验 Host header（防止 DNS rebinding）
2. `sanitize_path`：路径安全校验
3. `dunce::canonicalize`：canonical 路径解析
4. 判断 `is_git_repo`：检测 `.git` 目录或文件存在
5. 构造 `Project` 实体（base_path、name、location_hash、default_module）
6. 若 `is_git_repo`：调用 `GitExecutor::status_with_branch` 获取 branch/clean；否则 branch=None、clean=true
7. 构造 `ProjectInfo`（向后兼容字段 + default_module 扩展字段）
8. `upsert_recent_project`：更新最近项目列表
9. 返回 `ProjectInfo`

### Scenario: 项目打开不依赖 .idea 目录

When 打开任意目录作为项目
Then 不创建或读取 `.idea` 目录；项目级配置仍用 `~/.heimdall/projects.json` 机制（本次不实现配置中心化）。

## Requirement: File Tree

文件树构建对齐 Rebased「项目打开后的文件树构建」（`platform-core/README.md` §3.5）。裁剪 LocalFileSystem/VFS 抽象，直接用 `std::fs` 遍历；裁剪 ProjectViewPaneService 等视图层（属 3.2.1 UI 范围）。

**git_status 标注实现**：新增轻量 `git status --porcelain=v1 -z` 解析（仅 XY + path → 状态映射），**不复用 `status_with_branch`**（后者含 binary 检测/分支解析/op_in_progress 检测，对文件树是冗余开销）。文件树 git_status 复用 `state.locks` 的 status cache（与 `repo_status` 共享 2s TTL + singleflight + dirty flag），大仓库不每次独立跑 git status。

**路径参数约束**：path 参数必须是相对路径（`.` 分隔）；绝对路径返回 400；空 path 等价于 `path=.`；`..` 组件由 `sanitize_path` 拒绝。

**symlink 策略**：跳过 symlink（不跟随，不展开），避免循环。

**条目数上限**：单层遍历上限 1000 条目，超出返回 `truncated: true` 截断标志。

**.gitignore 不感知（已知限制）**：本次 excluded_folders 仅默认含 `.git`，不感知 `.gitignore`；node_modules/target/dist 等会出现在文件树中，后续阶段补充。

### Scenario: 获取项目根目录文件树（单层）

Given 已打开项目，项目 id 为 `<id>`
When 调用 `GET /api/projects/<id>/tree?path=.`
Then 返回 200，body 为 `{ "path": "<root>", "parent": null, "entries": [...] }`
其中每个 entry 包含：
- `name`：文件/目录名
- `path`：相对项目根的相对路径（`.` 分隔，如 `src/main.rs`）
- `is_dir`：是否目录
- `git_status`：Git 状态标注

### Scenario: Git 状态标注（Git 项目）

Given 已打开的 Git 项目，工作区有：已暂存文件 `a.txt`、未暂存修改 `b.txt`、未跟踪文件 `c.txt`、冲突文件 `d.txt`、干净文件 `README.md`
When 调用 `GET /api/projects/<id>/tree?path=.`
Then 返回的 entries 中：
- `a.txt` 的 `git_status` 等于 `"staged"`
- `b.txt` 的 `git_status` 等于 `"unstaged"`
- `c.txt` 的 `git_status` 等于 `"untracked"`
- `d.txt` 的 `git_status` 等于 `"conflicted"`
- `README.md` 的 `git_status` 等于 `"clean"`
- `.git` 目录不出现在 entries 中

### Scenario: Git 状态标注（非 Git 项目）

Given 已打开的非 Git 项目
When 调用 `GET /api/projects/<id>/tree?path=.`
Then 所有文件/目录的 `git_status` 等于 `"clean"`

### Scenario: 目录节点的 git_status

Given Git 项目，目录 `src/` 内含未跟踪文件
When 调用 `GET /api/projects/<id>/tree?path=.`
Then `src` 目录节点的 `git_status` 等于 `"untracked-dir"`（表示该目录含未跟踪内容，不递归查询内部所有文件）

Given Git 项目，目录 `docs/` 内所有文件均已提交且无修改
When 调用 `GET /api/projects/<id>/tree?path=.`
Then `docs` 目录节点的 `git_status` 等于 `"clean"`

### Scenario: 子目录展开（lazy expansion）

Given 已打开项目
When 调用 `GET /api/projects/<id>/tree?path=src`
Then 返回 `src` 目录下的直接子项（单层），`parent` 等于项目根路径；不递归返回 `src` 的孙子目录

### Scenario: 排除目录不出现在文件树

Given 项目根下有 `.git` 目录和 `node_modules` 目录（若 excluded_folders 含 node_modules）
When 调用 `GET /api/projects/<id>/tree?path=.`
Then 默认 `.git` 不出现在 entries 中（excluded_folders 默认含 `.git`）

### Scenario: 不存在的子路径

Given 已打开项目
When 调用 `GET /api/projects/<id>/tree?path=nonexistent`
Then 返回 404，错误信息提示路径不存在

### Scenario: 超出内容根的路径

Given 已打开项目，base_path 为 `/home/user/my-repo`
When 调用 `GET /api/projects/<id>/tree?path=../outside`
Then 返回 400，错误信息提示路径超出项目内容根

### Scenario: 路径穿越检测逻辑

When 文件树 API 的 path 参数含 `..` 组件
Then 复用现有 `sanitize_path`（拒绝含 `ParentDir` 组件的路径）+ `ensure_within`（canonicalize + starts_with 检查），不依赖单独的 canonicalize 后比较（避免 TOCTOU 风险）

### Scenario: 绝对路径参数拒绝

Given 已打开项目
When 调用 `GET /api/projects/<id>/tree?path=/etc/passwd`（绝对路径）
Then 返回 400，错误信息提示 path 参数必须是相对路径

### Scenario: 空路径等价于根

Given 已打开项目
When 调用 `GET /api/projects/<id>/tree?path=`（空字符串）
Then 等价于 `path=.`，返回项目根目录文件树

### Scenario: 空目录文件树

Given 已打开项目，项目根下有一个空目录 `empty-dir/`
When 调用 `GET /api/projects/<id>/tree?path=empty-dir`
Then 返回 200，entries 为空数组 `[]`

### Scenario: 条目数上限与截断

Given 已打开项目，某目录下有超过 1000 个直接子项
When 调用 `GET /api/projects/<id>/tree?path=<dir>`
Then 返回前 1000 个 entry，并包含 `truncated: true` 截断标志

### Scenario: symlink 跳过

Given 项目根下有一个 symlink `link -> /etc/passwd`
When 调用 `GET /api/projects/<id>/tree?path=.`
Then `link` 不出现在 entries 中（跳过 symlink，不跟随不展开）

### Scenario: 权限不足子目录跳过

Given 项目根下有子目录 `no-access/`，当前用户无读取权限
When 调用 `GET /api/projects/<id>/tree?path=.`
Then `no-access` 出现在 entries 中（is_dir=true），但其内容不可展开；展开时返回 403

## Requirement: Non-Git Project Frontend Degradation

非 Git 目录打开后的前端行为链。对齐 Rebased `PlatformProjectOpenProcessor` 可对任意目录创建模块的能力，但 Git 客户端在非 Git 目录下需明确 UI 降级。

### Scenario: 前端 init 弹窗触发条件变更

Given 前端 `ProjectList.vue` 的 `handleOpen` 函数
When 用户打开一个非 Git 目录，`POST /api/projects` 返回 200 且 `is_git_repo=false`
Then 前端基于 `project.is_git_repo===false` 显示"初始化 Git 仓库"确认弹窗（而非基于 POST 返回错误触发）

### Scenario: 非 Git 目录 RepoView UI 降级

Given 已打开非 Git 项目，前端路由到 `/repo/:id`
When RepoView 组件加载
Then 基于 `is_git_repo===false` 显示"非 Git 目录"提示与"初始化 Git 仓库"按钮；`/repos/:id/*` 系列 Git 依赖接口返回 422 NOT_A_GIT_REPO 时不显示全空界面

### Scenario: Git 依赖接口对非 Git 项目行为

Given 已打开非 Git 项目，项目 id 为 `<id>`
When 调用 `/api/repos/<id>/status`、`/api/repos/<id>/branches`、`/api/repos/<id>/log` 等 Git 依赖接口
Then 返回 422 NOT_A_GIT_REPO（现有行为不变，`resolve_repo_root` 检测 `.git` 不存在）

## Requirement: File Index

文件归属查询（ProjectFileIndex 等价）对齐 Rebased `ProjectFileIndex`（`platform-core/README.md` §3.2），判定文件是否在内容根内、是否被排除。本次实现为纯函数模块，不引入服务容器。

### Scenario: 判定文件在内容根内

Given 项目 base_path 为 `/home/user/my-repo`，ContentRoot.path 为 `/home/user/my-repo`
When 查询 `is_in_content("/home/user/my-repo/src/main.rs")`
Then 返回 `true`

### Scenario: 判定文件在内容根外

Given 项目 base_path 为 `/home/user/my-repo`
When 查询 `is_in_content("/home/user/other/file.txt")`
Then 返回 `false`

### Scenario: 判定文件被排除

Given 项目 ContentRoot.excluded_folders 含 `.git`
When 查询 `is_excluded("/home/user/my-repo/.git/config")`
Then 返回 `true`

### Scenario: 判定文件未被排除

Given 项目 ContentRoot.excluded_folders 含 `.git`
When 查询 `is_excluded("/home/user/my-repo/src/main.rs")`
Then 返回 `false`

## Requirement: API Contract Compatibility

### Scenario: 现有 POST /projects 契约不变

When 调用 `POST /api/projects { path }`
Then 返回的 `ProjectInfo` 仍包含原有字段：`id`、`path`、`name`、`branch`、`clean`、`is_git_repo`、`last_opened`，且 `id` 生成算法不变（`fsutil::project_id`）

### Scenario: 现有 GET /projects 契约不变

When 调用 `GET /api/projects`
Then 返回 `ProjectInfo` 数组，原有字段不变

### Scenario: 现有 GET /projects/:id 契约不变

When 调用 `GET /api/projects/<id>`
Then 返回 `ProjectInfo`，原有字段不变

### Scenario: 现有 DELETE /projects/:id 契约不变

When 调用 `DELETE /api/projects/<id>`
Then 从最近项目列表移除，返回 `{ "closed": true }`

### Scenario: default_module 字段为可选扩展

When 前端不消费 `default_module` 字段
Then 现有前端代码（useProjectStore、ProjectList.vue）行为不变；`default_module` 通过 `#[serde(default)]` 对旧前端透明

## Requirement: Build and Test

### Scenario: Rust 编译通过

When 执行 `cargo build --release --manifest-path backend/Cargo.toml`
Then 编译成功，无错误

### Scenario: Rust 单元测试通过

When 执行 `cd backend && cargo test`
Then 全部测试通过

### Scenario: 前端构建通过

When 执行 `cd frontend && npm run build`
Then 构建成功，无错误

### Scenario: 现有 E2E 套件全量通过

When 执行 `bash scripts/run-verification.sh`
Then 全量验证通过，无回归
