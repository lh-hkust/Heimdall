# Outcome

为 Heimdall 建立项目模型基础设施（T0: 3.1.2），对齐 Rebased 项目模型规格：项目实体（Project）、内容根（ContentRoot）、模块图（单 Module 中间层）、项目打开流程、文件树构建。替换 MVP 版扁平 `ProjectInfo` 的局限，为后续阶段（VFS、Git 仓库模型、UI 项目树）提供稳固的项目模型数据结构与 API 基座。

# Scope

## Source coverage

来源文档目录：`<local-workspace>\知识管理\ai-coding\rebased-web\analysis\`

### 来源单元 1：`implementation-plan.md` §3.1.2 项目模型
- 定位：`implementation-plan.md` 第 155-163 行，§3.1.2
- 读取状态：complete
- 保留语义：阶段 0 基础设施子任务，依赖 3.1.1（已由 config-bootstrap 交付）
- 可执行内容：
  - 项目实体（对应 `platform/project/shared`、`platform/projectModel-api`）
  - 项目打开流程（对应 `platform-core/README.md` 第 2.3 节）
  - 内容根、文件树构建
  - 模块图（可简化为单模块，因 Git 客户端通常无多模块项目）
- Spec 位置：`specs/project-model/spec.md` §Project Entity、§Project Open Flow、§Content Root、§File Tree、§Module Graph
- 验收 ID：A1、A2、A3、A4、A5
- 覆盖状态：covered

### 来源单元 2：`platform-core/README.md` §3 项目模型规格
- 定位：`platform-core/README.md` 第 344-420 行，§3
- 读取状态：complete
- 保留语义：Project/Module/Workspace 概念、项目根/内容根/源根、项目打开后文件树构建
- 可执行内容：
  - §3.1 Project/Module/Workspace 概念（Project 顶级容器、Module 子单位、Workspace 实体模型）
  - §3.2 项目根目录/内容根/源根（ContentEntry、ContentFolder、ProjectFileIndex 文件归属查询）
  - §3.5 项目打开后的文件树构建（LocalFileSystem 枚举、ProjectFileIndex 判定归属、排除规则）
- Spec 位置：`specs/project-model/spec.md` §Project Entity、§Module、§Content Root、§File Tree、§File Index
- 验收 ID：A1、A2、A3、A4、A6
- 覆盖状态：covered

### 来源单元 3：`platform-core/README.md` §2.3 项目打开流程
- 定位：`platform-core/README.md` 第 269-340 行，§2.3
- 读取状态：complete
- 保留语义：Rebased 核心场景是把本地目录作为项目打开
- 可执行内容：
  - 入口：命令行/GUI/Welcome Screen 汇聚到 openOrImport
  - PlatformProjectOpenProcessor.doOpenProject：目录直接 openProject，否则向上查找 .idea 祖先，否则用 file.parent 作为 baseDir
  - ProjectManagerImpl.openProjectAsyncImpl：checkChildProcess、getProjectToClose、checkTrustedState、doOpenAsync
  - initProject：registerNewProjectId、ProjectEntitiesStorage.createEntity、触发 InitProjectActivity、runPostOpenActivities
  - 后置：ProjectActivity（VCS 启动、文件树构建）
- Spec 位置：`specs/project-model/spec.md` §Project Open Flow
- 验收 ID：A2
- 覆盖状态：covered

### 来源单元 4：`implementation-plan.md` §7.2 项目模型接口
- 定位：`implementation-plan.md` 第 592-606 行，§7.2
- 读取状态：complete
- 保留语义：项目模型接口契约示意（供并行开发参考）
- 可执行内容：
  - `trait Project { root_path, content_roots, git_repositories }`
  - `trait GitRepository { root, current_branch, state, remote }`
- Spec 位置：`specs/project-model/spec.md` §Project Entity、§Content Root
- 验收 ID：A1、A3
- 覆盖状态：covered（注：GitRepository 属于 3.3.1 范围，本次仅保留 Project.git_repository_root 占位）

### 背景单元（不要求验收 ID）
- `platform-core/README.md` §3.3 .idea 目录读写、§3.4 项目配置存储机制：属 3.2.4 配置中心化范围，本次不实现，仅在 Project 模型中预留 `config_dir` 字段占位。覆盖状态：background。
- `platform-core/README.md` §4 文件系统与索引：VFS 属 3.1.3 范围、文件索引属 3.2.3 范围，本次文件树直接用 std::fs 遍历，不引入 VFS 抽象。覆盖状态：background。
- `platform-core/low-resource-customization.md`：配置中心化与索引禁用机制，属 3.2.4/3.2.3 范围。覆盖状态：background。

## 本次交付范围

1. **项目实体（Project）**：顶级容器，含 base_path、name、location_hash、default_module、is_git_repo、config_dir
2. **模块（Module）**：项目下子单位，含 name、content_roots；默认单模块，为后续多模块留扩展点
3. **内容根（ContentRoot）**：模块下的内容根目录，含 path、excluded_folders
4. **文件归属查询（ProjectFileIndex 等价）**：判定文件是否在内容根内、是否被排除
5. **项目打开流程（OpenProjectTask 等价）**：打开任意目录作为项目，标注 is_git_repo；项目实体注册与最近项目列表更新
6. **文件树构建**：`GET /projects/:id/tree` 结构化文件树 API，含 git 状态标注（staged/unstaged/untracked/conflicted），尊重排除规则
7. **向后兼容**：保持现有 `POST /projects {path}` / `GET /projects/:id` / `DELETE /projects/:id` / `GET /projects` API 契约兼容（id 生成算法不变），扩展返回字段

# Non-goals

- **不实现 VFS 抽象**（3.1.3 范围）：文件树直接用 std::fs 遍历
- **不实现文件索引**（3.2.3 范围）：文件搜索退化为直接遍历
- **不实现配置中心化**（3.2.4 范围）：Project.config_dir 仅占位，不实现 NestedProjectStorePathManager
- **不实现 GitRepository 抽象**（3.3.1 范围）：Project 仅保留 `is_git_repo` 标注与 git_repository_root 占位
- **不实现多模块**：本次仅单默认模块，Module 结构为未来扩展预留
- **不实现源根（SourceRoot）分类**：ContentRoot 不区分 source/test/resource，全部作为内容根
- **不实现 UI 项目树组件**（3.2.1 范围）：仅交付文件树 API 数据，UI 改造留后续阶段
- **不实现 .idea 目录读写**：项目级配置仍用现有 `~/.heimdall/projects.json` 与 view-state 机制

# Acceptance examples

- **A1**：打开一个 Git 仓库目录作为项目，返回的 Project 实体包含 base_path、name、location_hash、default_module（含 content_roots）、is_git_repo=true。
- **A1**：打开一个 Git 仓库目录作为项目，返回的 ProjectInfo 包含 base_path、name、id（location_hash）、default_module（含 content_roots）、is_git_repo=true、config_dir=null；结构上对齐 Rebased Module/ContentEntry 抽象（Module 含 name 默认与项目同名、content_roots 数组；ContentRoot.path 等于项目根目录，excluded_folders 默认包含 `.git`）。（合并原 A1/A3/A7：Project.default_module 结构完整与字段值断言）
- **A2**：打开一个非 Git 普通目录作为项目，返回的 ProjectInfo is_git_repo=false，不报错；同时更新最近项目列表；前端在 POST 成功返回后基于 `project.is_git_repo===false` 显示 init Git 仓库确认弹窗（修正：现有前端基于 POST 报错触发，本次需改为基于 is_git_repo 字段判断）。
- **A3**：非 Git 目录打开后，前端路由 `/repo/:id` 时，`/repos/:id/*` 系列 Git 依赖接口（status/branches/log/head/stash/remotes）返回 422 NOT_A_GIT_REPO；前端 RepoView 基于 `is_git_repo===false` 显示"非 Git 目录"提示与 init 按钮（UI 降级），而非全空界面。
- **A4**：`GET /projects/:id/tree?path=.` 返回结构化文件树，每个文件节点含 name、path、is_dir、git_status（staged/unstaged/untracked/conflicted/clean/untracked-dir，非 Git 项目统一为 clean）；.git 目录不出现在树中；空目录返回 entries:[]。
- **A5**：ProjectFileIndex 等价查询：给定项目内一个文件路径，能判定它是否在内容根内（is_in_content）、是否被排除（is_excluded）；.git 目录下的文件 is_excluded=true。**由后端 `#[test]` 单元测试覆盖**（`backend/src/project/file_index.rs` 内嵌 `#[cfg(test)] mod tests`），E2E 不直接观察。
- **A6**：现有 E2E 测试套件（依赖 `POST /projects {path}` 返回 id、`GET /projects`、`GET /projects/:id`、`DELETE /projects/:id`）全部通过，API 契约向后兼容（id 生成算法不变，原有字段不删除）；`e2e-smoke.mjs` 中非 Git 目录弹窗场景同步更新为基于 is_git_repo 判断。
- **A7**：`GET /projects/:id/tree?path=src` 返回 src 目录下单层子项，parent 字段等于项目根路径；不递归返回孙子目录（lazy expansion）。
- **A8**：`cargo build --release` 与 `cargo test`（backend，含 file_index 单元测试）通过；`npm run build`（frontend）通过；现有 `run-verification.sh` 全量验证通过（含新增 project-model-test.mjs）。
- **A9**：路径穿越防护：`GET /projects/:id/tree?path=../outside` 返回 400，错误信息提示路径超出项目内容根（安全关键项）。
- **A10**：不存在的子路径：`GET /projects/:id/tree?path=nonexistent` 返回 404，错误信息提示路径不存在。
- **A11**：打开项目后，项目根目录下不创建 `.idea` 目录（不依赖 .idea）。
- **A12**：get_project 重新检测 is_git_repo：非 Git 目录后续被 `git init` 后，`GET /projects/:id` 返回的 is_git_repo 更新为 true（不依赖缓存过期）。

# Constraints and invariants

- **向后兼容不变量**：`fsutil::project_id`（路径 SHA-256 前 32 hex）算法不变；`POST /projects {path}` 返回的 `id` 字段含义与算法不变；现有 `ProjectInfo` 字段（id/path/name/branch/clean/is_git_repo/last_opened）不删除，仅扩展。
- **端口与测试不变量**：测试端口固定 `HEIMDALL_PORT=2652`；单实例后端；E2E 套件单次有超时、失败即停。
- **低资源消耗**：文件树 API 不引入全量索引，按需遍历单层目录（lazy expansion）；不常驻后台扫描线程。
- **跨平台路径**：使用 `std::path::Path` 与 `dunce::canonicalize`（UNC-safe），不硬编码分隔符。
- **排除规则**：默认排除 `.git`；文件树 API 与 ProjectFileIndex 共用同一排除逻辑。
- **Git 状态标注来源**：新增轻量 `git status --porcelain=v1 -z` 解析（仅 XY + path → 状态映射），**不复用 `status_with_branch`**（后者含 binary 检测/分支解析/op_in_progress 检测，对文件树是冗余开销）；文件树 git_status 复用 `state.locks` 的 status cache（与 repo_status 共享 2s TTL + singleflight + dirty flag），大仓库不每次独立跑 git status。
- **路径穿越防护**：文件树 API 的 path 参数复用现有 `sanitize_path`（拒绝 `..` 组件）+ `ensure_within`（canonicalize + starts_with 检查），不依赖单独的 canonicalize 后比较（避免 TOCTOU 风险）。
- **非 Git 目录行为链**：非 Git 目录打开后，`/repos/:id/*` 系列 Git 依赖接口返回 422 NOT_A_GIT_REPO（现有行为不变）；前端 RepoView 基于 `is_git_repo===false` UI 降级。
- **get_project 实时检测**：`GET /projects/:id` 每次重新检测 is_git_repo（`.git` exists 检查，开销极低），不依赖 projects.json 缓存。
- **.gitignore 不感知（已知限制）**：本次 excluded_folders 仅默认含 `.git`，不感知 `.gitignore`；node_modules/target/dist 等会出现在文件树中，后续阶段补充。
- **Rust 编程规范**：遵循项目现有代码风格（中文注释、模块化、AppError 错误体系、原子写）。
- **提交规范**：Conventional Commits，subject 中文；不直接提交到 main；squash 合并。
- **工作区隔离**：开发在 `.worktrees/project-model` worktree 中进行，主工作区（feature/nio-fs 等）不受干扰。

# Decisions

- **D1 文件树交付深度**：新增 `GET /projects/:id/tree` 结构化文件树 API，返回带 git 状态标注的文件树。现有 `/fs/browse`（纯目录浏览）保留。理由：完整对齐 3.1.2「文件树构建」规格，为后续 UI 项目树提供数据源。
- **D2 非 Git 目录打开行为**：允许打开任意目录作为项目，`is_git_repo` 标注是否 Git 仓库。理由：对齐 Rebased PlatformProjectOpenProcessor 可对任意目录创建模块的能力。**修正**（四维审视发现）：现有前端 `ProjectList.vue` 的 init 弹窗基于 POST 返回错误触发，改为允许打开后 POST 不再报错，弹窗静默失效。本次需前端最小改动：`handleOpen` 在 POST 成功返回后基于 `project.is_git_repo===false` 显示 init 确认弹窗（从 catch 块移到 then 块，约 10 行）；`RepoView.vue` 基于 `is_git_repo===false` 显示"非 Git 目录"提示与 init 按钮（UI 降级）。
- **D3 模块图简化形态**：显式单 Module 中间层。Project 下挂一个默认 Module，Module 含 `content_roots: [ContentRoot]`。理由：结构对齐 Rebased Module/ContentEntry 抽象，为后续多模块/多内容根留扩展点，而非把 content_roots 直接挂在 Project 上。
- **D4 文件树 lazy expansion**：`GET /projects/:id/tree?path=.` 默认返回单层目录（根的直接子项），子目录通过 `?path=<subdir>` 按需展开。理由：低资源消耗目标，避免大仓库一次性遍历。
- **D5 Git 状态标注范围与实现**：文件树节点的 git_status 仅标注直接文件的状态；目录节点标注 `untracked-dir`（含未跟踪文件）或 `clean`。理由：与 porcelain v1 输出对齐，避免递归查询目录内所有文件状态的性能开销。**修正**（可行性审视发现）：不直接复用 `status_with_branch`（含 binary 检测/分支解析/op_in_progress 冗余），新增轻量 `git status --porcelain=v1 -z` 解析（仅 XY + path → 状态映射）；文件树 git_status 复用 `state.locks` 的 status cache（与 repo_status 共享 2s TTL + singleflight + dirty flag），大仓库不每次独立跑 git status。
- **D6 ProjectFileIndex 实现方式**：作为纯函数模块（`project::file_index`），不引入服务容器/依赖注入。理由：Heimdall 仅支持 Git，裁剪 IntelliJ 扩展点/服务容器复杂度（对齐 implementation-plan §2.3.1 决策）。
- **D7 不引入 WorkspaceModel/RhizomeDB**：MVP 的 `~/.heimdall/projects.json` 最近项目列表机制保留，不引入 Rebased 的 WorkspaceModel 实体存储。理由：低资源消耗，RhizomeDB 属 Rebased 历史包袱，Web 架构下 JSON 文件足够。
- **D8 工作区隔离方式**：使用 worktree 隔离（`.worktrees/project-model`），而非在主工作区切换分支。理由：用户明确要求 worktree 隔离，避免与 feature/nio-fs 等并行会话互相切换分支干扰。
- **D9 单模型裁剪**：不引入 Project 内部领域模型层，直接扩展 `ProjectInfo` 新增 `default_module: Option<ModuleInfo>` 字段（`#[serde(default)]` 向后兼容）。理由（可行性审视建议）：Heimdall 是低资源消耗单二进制本地 Git 客户端，双模型分离（Project 领域模型 vs ProjectInfo API 模型）带来的收益不抵成本（转换样板代码、两套字段命名维护），与 D7 精神一致。config_dir 占位字段直接放在 ProjectInfo 上（`Option<PathBuf>`，默认 None）。
- **D10 文件树条目数上限**：单层遍历设上限 1000 条目，超出时返回 `truncated: true` 截断标志。理由（范围边界审视建议）：低资源消耗目标，避免 node_modules 等超大目录单层 10000+ entry 导致前端渲染卡顿/后端序列化超时。
- **D11 symlink 策略**：文件树遍历跳过 symlink（不跟随，不展开）。理由（范围边界审视建议）：避免 symlink 指向父目录导致无限循环；symlink 在 Git 客户端文件树中无实际价值。
- **D12 权限不足目录处理**：子目录无读取权限时跳过（返回已可读的 entries，不报错）；根目录无权限时返回 403。理由（范围边界审视建议）：部分可读优于整体失败。

# Open questions

（所有用户决策已解决，无阻塞项）

# Verification expectations

- `cargo build --release --manifest-path backend/Cargo.toml` 通过
- `cd backend && cargo test` 通过
- `cd frontend && npm run build` 通过
- 现有 E2E 套件（`run-verification.sh`）全量通过
- 新增项目模型专项 E2E 测试覆盖 A1-A8
