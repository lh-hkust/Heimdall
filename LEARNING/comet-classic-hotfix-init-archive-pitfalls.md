# Comet Classic hotfix 初始化与归档的 5 类坑

## 异常场景

在 Heimdall 项目首次使用 `/comet-hotfix`（Classic workflow）执行 audit-sweep change，遇到 5 类异常：

### 1. `comet init --workflow classic` 破坏 Native 配置

`comet init --scope project --workflow classic --platform claude-code --yes` 会修改 `.comet/config.yaml`：
- `default_workflow: native` → `classic`
- 从 `workflows` 移除 `native`（只留 classic）

这破坏了项目已有的 Native workflow（其他 change 都用 Native）。修复：`git checkout .comet/config.yaml` 还原。

**教训**：`comet init --workflow classic` 是全量初始化，会改写既有 workflow 配置。双 workflow 项目应手动添加 classic 配置或还原 init 的副作用，不能让 init 覆盖既有 default_workflow。

### 2. worktree 缺 frontend/dist + npm 安装失败

- worktree 干净 checkout 缺 `frontend/dist`（被 gitignore）→ rust-embed `Assets::get` 编译失败 E0599。修复：从主仓库复制 `dist`。
- `npm ci` 失败：`package-lock.json` 中 `chokidar/node_modules/fsevents` 条目缺 `version` 字段（"Invalid Version: " 空版本错误）。
- `npm install --no-package-lock` 后 `npm run build` 失败：缺 `@rollup/rollup-win32-x64-msvc`（npm optional deps bug #4828）。
- 最终修复：直接从主仓库复制完整 `node_modules` + `dist`。

**教训**：worktree 中做前端构建时，优先复制主仓库已有的 `node_modules` + `dist`，不要重新 npm install（本项目 package-lock 的 fsevents 条目损坏 + 代理环境下载不稳定）。

### 3. openspec validate 要求 `.openspec.yaml` 含 schema + skip_specs

无 delta spec 的 change（纯修复）validate 报错：
```
Change must have at least one delta. ... set "skip_specs: true"
```
且 `.openspec.yaml` 只有 `skip_specs: true` 不够——报错 `schema: Invalid input: expected string, received undefined`。

**修复**：`.openspec.yaml` 必须同时含：
```yaml
schema: spec-driven
skip_specs: true
```

### 4. change 语言默认 `en` 与项目 `zh-CN` 不匹配

`comet state init` 创建的 `.comet.yaml` 中 `language: en`，但项目 `.comet/config.yaml` 的 `classic.language: zh-CN`。guard 检查报：
```
proposal.md matches configured language: FAIL (Chinese-dominant)
```

**修复**：`comet state set <change-name> language zh-CN`（项目 config 是 zh-CN，change 需同步）。

### 5. squash merge 带回分支历史中已删除的旧文件

`feature/audit-sweep` 分支从 `feature/platform-core` 分出，但祖先链包含早期提交（`fdf03d3` editor-framework）中跟踪的 `builder-handoff.json` / `dispatch-verifier.json`（Comet Native 运行时产物，已在 main 的 squash 重建中被删除）。`git merge --squash feature/audit-sweep` 到 main 时，这两个文件以 `A`（new file）出现。

**修复**：`git restore --staged` + `git rm --cached` + `rm -f` 清理，不进归档提交。

**教训**：squash merge 比较 tree 而非提交，分支历史中已删除的旧文件可能被意外带回。merge 后必须 `git status --short` 核对，识别并剔除不应入库的运行时产物（如 builder-handoff.json / dispatch-verifier.json / verifier-response.json 等 Comet 会话文件）。

## 关键信号

- Classic workflow 首次使用时报 language 不匹配 / skip_specs 缺失
- `comet init --workflow classic` 后 `.comet/config.yaml` 的 default_workflow 变了
- squash merge 后出现 `A builder-handoff.json` 等意外文件
- worktree 中 rust-embed 编译失败（缺 dist）或 npm 安装异常

## 解决步骤

1. 还原 `comet init` 对 `.comet/config.yaml` 的破坏（git checkout）
2. worktree 构建前：`cp -r 主仓库/frontend/dist frontend/dist` + `cp -r 主仓库/frontend/node_modules frontend/node_modules`
3. 无 delta 的 change 创建 `.openspec.yaml`（schema: spec-driven + skip_specs: true）
4. `comet state set <name> language zh-CN`（若项目 config 是 zh-CN）
5. merge 后 `git status --short` 核对，清理被 squash 带回的 Comet 运行时产物

## 适用边界

- 适用于 Comet Classic / hotfix 工作流首次在双 workflow（native + classic）项目中启用
- 适用于 worktree 隔离的 Rust+Vue 项目（rust-embed + node_modules）
- `comet init` 的 config 破坏只发生在 init 显式传 `--workflow classic` 时
- builder-handoff.json 清理仅针对非入库的 Comet 会话产物——若项目刻意跟踪则保留
