# Git Hooks 文档化（githooks/）

> **审计 P2-4（01-Audit）：文档化 `githooks/pre-commit` 与 `githooks/commit-msg` 的黑名单内容与维护方式。**
> Hook 源单一源是 `githooks/pre-commit` 与 `githooks/commit-msg`；本文档为贡献者提供黑名单内容与维护流程参考。

## 激活方式

```bash
git config core.hooksPath githooks
```

不执行此命令则本地钩子不运行（仅 CI commitlint job 兜底远程校验）。

## pre-commit

### 1. 版本一致性检查

比对 `backend/Cargo.toml` 与 `frontend/package.json` 的 `version` 字段，不一致时拒绝提交。

### 2. 失效归档路径黑名单

禁止引用已归档的 `docs/comet/changes/<change>/` 路径（应改为 `docs/comet/archive/<date>-<change>/`）。

**当前黑名单**（11 项，完整列表见 `githooks/pre-commit` 的 `STALE_PATHS` 数组）：

- 早期 Phase 1/2/3 change（rebased-web-git-tool / heimdall-phase2 / heimdall-phase3）
- build-install-wizard / config-bootstrap / credential-store / project-model
- centralize-config / editor-framework / ui-framework / file-indexing

### 3. 内部路径泄漏黑名单

禁止入库开发者本地 Windows 绝对路径（暴露个人标识与内部目录结构）。

**当前规则**（正则匹配，见 `githooks/pre-commit` 的 `LEAK_REGEX`）：

- 任意 `<盘符>:\<目录>` 形式的开发者本地绝对路径
- 规则按正则匹配，不再枚举具体目录名

发现泄漏时替换为相对引用或泛化表述（如「本地知识库」「内部参考项目」「公开 GitHub 链接」）。

### 豁免清单

为避免检测脚本中的黑名单字符串自匹配，以下文件跳过检查：

- `githooks/`（自身）
- `commitlint.config.js`
- `docs/comet/archive/`（归档历史陈述）
- `docs/openspec/changes/archive/`（归档历史陈述）
- `docs/audits/`（审计归档历史陈述）
- `CHANGELOG.md`（历史记录）
- `CONTRIBUTING.md`（说明性引用，黑名单表行允许）

### 维护流程

1. **新增归档**：归档新 change 后，将 `docs/comet/changes/<name>` 加入 STALE_PATHS 数组
2. **新增内部路径**：发现新的开发者本地路径前缀时，加入 LEAK_PATTERNS 数组
3. **CI 复现**：`.github/workflows/ci.yml` build-dist job 末尾的「Verify no stale archive paths referenced」步骤复现失效归档路径检查，防止 `--no-verify` 绕过

## commit-msg

### Conventional Commits 校验

通过 `commitlint`（`@commitlint` npm 包）校验提交消息格式。

**格式**：`<type>(<scope>): <subject>`

**Type 白名单**（10 种）：

```
feat / fix / test / docs / refactor / chore / style / perf / build / ci
```

### 兜底策略

- 本机 `frontend/node_modules` 未安装 `@commitlint` 时跳过本地校验
- CI `commitlint-github-action` 兜底远程校验

### 维护流程

1. **新增 type**：在 `commitlint.config.js` 的 `type-enum` 数组 + `CONTRIBUTING.md` type 表 + `githooks/commit-msg` echo 提示三处同步
2. **scope 调整**：scope 不强制白名单，参考 `git log --oneline` 中已用 scope（建议模块名优先）

## CI 复现

CI（`.github/workflows/ci.yml`）复现本地 hook 检查，防止 `--no-verify` 绕过：

| 检查项 | CI 步骤 | 阻断 |
| --- | --- | --- |
| commit 格式 | `commitlint` job | ✅ |
| 失效归档路径 | build-dist job "Verify no stale archive paths referenced" | ✅ |
| 内部路径泄漏 | （待补 CI 步骤，pre-commit hook 已覆盖本地） | ⚠️ |

## 相关

- `CONTRIBUTING.md` 「提交前检查项清单」
- `AGENTS.md` 「do-not-commit 清单」
- `docs/verification-principles.md` 「CI 真实运行」原则
