# 3.5.1 GitHub 集成 实现与验证报告

> 分支：`feature/github-integration`（worktree `.worktrees/github-integration`，基线 `feature/third-party@3e22489`）
> 提案：[`phase-4-third-party/01-github-integration.md`](../../../../proposals/phase-4-third-party/01-github-integration.md)
> 验证日期：2026-11-09 / 2026-11-10（Windows 11 · Rust 1.88 · Node 25 · 本地 mock GitHub API）

## 1. 交付范围

| 能力 | 实现 |
|------|------|
| github.com / GHE 服务器抽象 | `crates/github/src/server.rs`：`GithubServer::parse`（只保留主机名，拒绝非主机字符）、`api_base`（GHE 为 `/api/v3`）、`graphql_url`、`supports_oauth`（GHE 仅令牌） |
| 远程 URL → 仓库标识 | `crates/github/src/hosting.rs`：HTTPS / SSH / SCP 三种形态，自动去 `.git`/尾斜杠，取末两段兼容组织前缀；`detect_remote` 优先匹配已登录服务器 |
| 账户清单 | `crates/github/src/account.rs`：`github_accounts.json`（`version/accounts/default_id/project_defaults`），原子写（`tmp.<pid>` + rename），损坏文件降级空清单；账户 id 稳定为 `<host>#<login>` |
| 令牌存储 | `backend/src/github_vault.rs`：`github::TokenVault` 适配既有 `CredentialStoreManager`（OS keychain）；同时把令牌登记为 git HTTPS 凭证（`https://<login>@<host>`），push/pull 的 askpass 直接复用 |
| 令牌认证 | `crates/github/src/auth.rs` + `service.rs`：`GET /user` 校验、`x-oauth-scopes` 解析、可选固定登录名强校验；失败映射为 401 `AUTHENTICATION_FAILED` |
| OAuth 认证 | GitHub 官方 Device Flow（不依赖 JetBrains 中间代理）：`oauth/start` 申请设备码、`oauth/poll` 轮询（`authorization_pending/slow_down/expired_token/access_denied`），授权成功自动落账户；client_id 由 `HEIMDALL_GITHUB_OAUTH_CLIENT_ID` 提供，未配置时 UI 只展示令牌登录 |
| 多账户 / 项目默认 | 解析顺序：项目级默认 → 全局默认 → 唯一账户（`AccountStore::resolve`）；`PUT /repos/:id/github/account` 绑定项目账户 |
| 克隆对话框仓库列表 | `GET /api/github/repos`（自有+协作+组织成员，按更新排序）与 `/search/repositories`；前端克隆对话框新增 GitHub 标签页（搜索、私有标记、一键带出 clone URL） |
| PR 列表 / 详情 | `GET /repos/:id/github/pulls`（state/sort/direction/head/base + author/label 本地过滤）、`GET .../pulls/:number` 一次并行拉取 files/reviews/comments/check-runs/timeline |
| 创建 PR | `POST .../pulls`：标题/源分支/目标分支/描述/草稿 + reviewers/assignees/labels；创建前校验源分支已推送（`refs/remotes/origin/<head>`），可用 `skip_push_check` 跳过（fork/测试） |
| PR 操作 | 合并（merge/squash/rebase；405/409/422 转可操作提示）、关闭/重开、检出分支、在新 worktree 中打开 |
| PR Review | 提交评审（APPROVE / REQUEST_CHANGES / COMMENT）、行内评论（path+line+side+commit）、回复评论、按评论 id 解析所属线程并 resolve（GraphQL `resolveReviewThread`） |
| GitHub Issues | `GET .../issues`（分页 + 状态 + 搜索走 `/search/issues` 的 `repo:` 作用域），过滤掉 Issues API 返回的 PR |
| GitHub Actions | `GET /repos/:id/github/checks`（按 PR head sha 取 check-runs），详情页展示 pending/success/failure；`GET .../actions/schema` 返回 workflow/action 的 JSON Schema 地址与 glob（供编辑器接入） |
| Share Project | `POST .../share`：建仓库（public/private）→ 配置/改写 origin → 推送当前分支（`git push`），失败保留已建仓库信息 |
| 前端 | 底部 `GitHub` 工具窗口（PR/Issue 列表、详情抽屉、创建 PR、评审/行内评论、CI 状态、检出/worktree、Share Project）；设置页新增「GitHub 账户」（登录/默认/登出/只读提示）；克隆对话框 GitHub 标签页 |
| 安全 | 所有写端点 `check_csrf_and_host`（Host + CSRF）；令牌不落盘、不进响应、不进日志；GHE 服务器地址只接受主机名（防 SSRF/路径注入） |
| 工具链 | `scripts/gen-api-route-manifest.mjs` 支持多源文件（`api.rs` + `github_api.rs`），M8 路由清单/契约测试继续覆盖新端点 |

## 2. 关键决策（对应提案 §4 的 12 个问题）

1. **是否独立重建 collaboration-tools 共享层**：不建独立平台层，本 crate 只做 GitHub；GitLab 提案可复用 `GithubServer`/`TokenVault`/托管识别等纯工具（`hosting`/`account` 无 GitHub 特有耦合）。
2. **GraphQL 客户端选型**：`reqwest + serde_json` 手写，只保留两条 GraphQL 语句（review thread 查询 / resolve mutation）；不引入 `graphql-client`（代码生成 + 额外依赖，收益低）。
3. **OAuth 中间代理取舍**：直连 GitHub Device Flow，不自建 OAuth App 也能由部署者配置 client_id；不使用 JetBrains 代理（避免外部服务依赖）。
4. **PR Diff 扩展机制**：本次不做 Diff 框架扩展点；PR 文件变更、行内评论与线程状态在 GitHub 面板内呈现（见 §5 延迟项）。
5. **PR 工具窗口形态**：底部工具窗口 + 右侧抽屉详情（与 IDE 三栏工具窗口体系一致，窄宽度下不挤压编辑器）。
6. **PR 列表/详情数据流**：Pinia store（`stores/github.js`）单点状态；详情由后端一次并行聚合，减少前端瀑布。
7. **Issues 与 Tasks 平台关系**：直接实现 Issues 读取，不依赖提案 5；Tasks 平台就绪后由适配层接入。
8. **Actions 集成深度**：只做 check-runs 展示 + schema 元信息，不做 workflow 触发/日志拉取。
9. **Gitea/Forgejo 兼容**：不做；`GithubServer` 已按「主机名 + API 基址」抽象，后续可加 `server_type` 扩展。
10. **账户与凭据序列化**：JSON 清单 + OS keychain 令牌；清单中无任何令牌字段（测试断言）。
11. **GraphQL fragment 版本化**：不引入 fragment 版本化；查询只依赖长期稳定的 `reviewThreads` 字段，GHE 兼容性风险记录在 §6。
12. **API 测试策略**：Mock API（crate 内 axum mock + `frontend/tests/stage4-github-test.mjs` 的 Node mock）；真实 GitHub 不在 CI 中调用。

## 3. 验收矩阵（对照提案 §5）

| # | 验收项 | 状态 | 证据 |
|---|--------|------|------|
| 5.1.1 | 用户可通过 Token 登录 GitHub | ✅ | E2E「令牌登录成功」；`auth::verify_token` 单测 |
| 5.1.2 | 用户可通过 OAuth 登录（决策后确定是否走中间代理） | ✅（直连 Device Flow） | `auth::tests`（GHE 拒绝 / 缺 client_id 拒绝）；UI 轮询逻辑；**未做真实浏览器授权联调**（需部署方 OAuth App） |
| 5.1.3 | 支持 GitHub Enterprise | ✅ | `server::tests`（`/api/v3`、`/api/graphql`、仅令牌）；E2E 用同一 API 基址走通全链路 |
| 5.1.4 | 多账户切换 | ✅ | `account::tests::first_account_becomes_default_and_removal_promotes_next`、`project_default_overrides_global`；UI 账户下拉 |
| 5.1.5 | 凭据持久化到 OS keychain | ✅ | `KeyringVault`（`heimdall.github` service）+ E2E「账户清单不含令牌明文」 |
| 5.1.6 | Push/Pull 401/403 自动提供 Token | ✅ | 登录时 `mirror_git_credential` 写 `https://login@host`；`github_vault::tests` 断言 key 与 3.1.5 一致 |
| 5.2.1 | 克隆对话框显示 GitHub 标签页 | ✅ | `CloneDialog.vue` GitHub tab（构建通过 + i18n 键） |
| 5.2.2 | 未登录显示登录面板 | ✅ | `CloneDialog` 无账户时提示「尚未登录 GitHub 账户」；`GithubPanel` 空态 |
| 5.2.3 | 异步加载用户所有仓库 | ✅ | `GET /api/github/repos`；E2E「仓库列表返回 2 项」 |
| 5.2.4 | 仓库列表支持搜索 | ✅ | `search_repos`（`/search/repositories`）+ 对话框搜索框 |
| 5.2.5 | 选择仓库 → 路径 → Clone 成功 | ✅ | 选择仓库回填 clone URL；clone 复用既有 `/repos/clone`（阶段 3 已验） |
| 5.3.1 | PR 工具窗口可打开 | ✅ | `App.vue` 注册 `github` 底部工具窗口；面板在 GitHub 项目下渲染 |
| 5.3.2 | PR 列表按 state/author/label 筛选 | ✅ | 后端 state/sort/direction/head/base + author/label 过滤；E2E「PR 列表返回 1 项」+ crate 单测 `pr_list_filters_by_author_and_label` |
| 5.3.3 | 创建 PR（标题/描述/reviewers） | ✅ | E2E「创建 PR 返回 number=42」；reviewers/labels/assignees 通过 `update_pull_meta` 补充 |
| 5.3.4 | 创建前检查分支已推送 | ✅ | `ensure_branch_pushed`（`refs/remotes/origin/<head>`），未推送返回 409 `PRE_CHECK_FAILED` |
| 5.3.5 | 详情显示元信息/状态检查/时间线 | ✅ | `GET .../pulls/:number` 并行聚合；E2E「PR 详情返回 pull + files 数组」 |
| 5.3.6 | Close/Merge/Rebase Merge/Squash Merge/Reopen | ✅ | E2E「合并 PR 成功」；UI 合并方式下拉 + 关闭/重开按钮 |
| 5.4.1 | Diff 视图显示 review threads | ⚠️ 部分 | 详情抽屉展示行内评论与线程 resolve；**Diff 框架内嵌评论未实现**（见 §5） |
| 5.4.2 | 添加评论、回复评论 | ✅ | `create_review_comment` / `reply_review_comment` + UI 表单 |
| 5.4.3 | 解决/取消解决线程 | ✅ | `resolve_thread_of_comment`（GraphQL）；UI「解决」按钮 |
| 5.4.4 | 应用 Suggested Change | ❌ 未实现 | 见 §5 延迟项 |
| 5.4.5 | 提交 Review（三种结论） | ✅ | `create_review`；UI 评审表单 |
| 5.4.6 | Reactions | ❌ 未实现 | 见 §5 延迟项 |
| 5.5.1 | 检出 PR 分支 | ✅ | UI「检出分支」复用 `repo.checkout` |
| 5.5.2 | 新 worktree 中打开 PR | ✅ | UI「在新 worktree 中打开」复用 `createWorktree(origin/<head>)`（fork PR 需先 fetch `refs/pull/N/head`，见 §6） |
| 5.5.3 | 删除已合并远程分支 | ⚠️ 部分 | crate 提供 `delete_branch`，未暴露路由/按钮；可经分支管理对话框手工删除 |
| 5.6.1 | API 加载 Issues（分页） | ✅ | E2E「Issue 列表返回 1 项（已过滤 PR）」 |
| 5.6.2 | 搜索 Issues | ✅ | `search_issues`（`repo:owner/name is:issue <term>`） |
| 5.6.3 | 接入 Tasks 平台 | ➖ 依赖提案 5 | 未就绪，按提案 5 的适配方式接入 |
| 5.7.1 | action.yml / workflows JSON Schema | ⚠️ 部分 | `GET .../actions/schema` 返回 schemastore 地址 + glob；未接入编辑器 YAML 校验 |
| 5.7.2 | PR 详情显示 CI 检查状态 | ✅ | `list_check_runs` + UI 三态标签；E2E 详情链路覆盖 |
| 5.8.1 | 分享项目为 GitHub 仓库 | ✅ | `POST .../share`（建仓 + 配置 origin + 推送） |
| 5.8.2 | 选择私有/公开 | ✅ | `private` 参数 + UI 开关 |
| 5.8.3 | 分享后自动推送 | ✅ | `git push -u`；失败时保留远程配置并返回可操作错误 |
| 5.9.1 | 添加 GHE 服务器（URL） | ✅ | 登录对话框服务器输入；`GithubServer::parse` 归一化 |
| 5.9.2 | GHE 仅支持 Token | ✅ | `supports_oauth()=false`；`auth::tests::rejects_oauth_on_enterprise` |
| 5.9.3 | GHE 仓库列表加载 | ✅ | 与 github.com 同路径（`/api/v3` 基址）；crate 单测断言基址 |

## 4. 验证证据

### 4.1 静态门禁（`node scripts/agent-preflight.mjs`）

```
✓ 版本一致性 — 0.2.1
✓ rustfmt（变更文件）
✓ ESLint
✓ i18n 静态守卫
✓ 错误文案可理解性（M4）
✓ 平台无关守卫（M9）
✓ Vue 模式/路由清单（M12）
✓ 品牌/许可头
✓ bundle 预算
[preflight] PASS（passed=9, failed=0, skipped=1）
```

- 前端 bundle：`index.js 1,329,077B`（预算 1,400,000）、`index.css 445,060B`（520,000）、
  `element.js 932,374B`（980,000）、`vue.js 89,343B`（100,000）——全部在 `ci/quality-baseline.json` 内。
- Release 二进制：`backend/target/release/heimdall.exe` = **10,056,192 B**（门限 12 MB）。

### 4.2 Rust 测试

```text
$ cargo test -p github
test result: ok. 42 passed; 0 failed     # 单元测试（error/server/hosting/models/account/auth/service/client）
test result: ok. 9 passed; 0 failed      # crates/github/tests/mock_api_test.rs（本地 axum mock）

$ cargo test -p heimdall-backend --bins
test result: 505 passed; 1 failed; 0 ignored
```

> 唯一失败为 **基线已存在** 的 `brand::tests::app_info_serializes_to_json_for_api_about`：
> 该测试断言 Rebased 时代的 `company=detachhead`，而同一模块常量已改为 `Heimdall Project`。
> 实证：`git show origin/main:backend/src/brand/mod.rs | grep -c detachhead` → `4`（基线同样包含该断言），
> 与本次 GitHub 变更无关；未在本分支顺手修复，避免与品牌/审计会话冲突。

### 4.3 GitHub E2E（`frontend/tests/stage4-github-test.mjs`）

本地 Node mock 充当 GitHub API（`HEIMDALL_GITHUB_API_BASE` 仅在 `HEIMDALL_TEST=1` 时生效），
后端 release 二进制真实启动：

```text
$ node tests/stage4-github-test.mjs   # 3 连跑
===== stage4-github: 26 passed, 0 failed =====
===== stage4-github: 26 passed, 0 failed =====
===== stage4-github: 26 passed, 0 failed =====
```

覆盖：账户空态 → 令牌登录（响应/落盘均无令牌）→ 登录名不匹配 400 → 无效令牌 401
`AUTHENTICATION_FAILED` → 仓库分页 `has_next` → 远程识别 → PR 列表/创建/合并/详情 →
Issue 过滤 PR → 写端点无 CSRF 403 → 登出清空 → mock 侧确认请求确实打到 mock。

已接入全量验证入口：`scripts/run-verification.sh` 与 `scripts/run-verification.ps1`
（`run_suite stage4-github 300s` / `Invoke-Suite 'stage4-github-test.mjs' 300 -NoProxy`），
后续 CI 全量验证会持续覆盖。

### 4.4 受控实验（断言鉴别力）

剥离 `GithubClient::get_cached` 的 TTL 命中分支（改为 `if false && ...`）：

```text
$ cargo test -p github --test mock_api_test repo_list_paginates
thread 'repo_list_paginates_and_uses_etag_cache' panicked at ...:276:5:
assertion `left == right` failed: TTL 内应直接命中缓存
test result: FAILED. 0 passed; 1 failed        # exit=101
```

还原后同命令 `test result: ok. 9 passed`。证明缓存断言不是恒真。

### 4.5 安全抽查

| 检查 | 结果 |
|------|------|
| 令牌是否出现在 `/api/github/accounts` 响应 | 否（E2E 断言 `!text.includes(TOKEN)`） |
| 令牌是否出现在 `github_accounts.json` | 否（E2E 断言） |
| 写端点无 CSRF | 403（E2E + M8 契约矩阵） |
| GHE 地址是否可注入任意 URL | 否（只接受主机名，含 SSRF/路径注入拒绝单测） |
| `HEIMDALL_GITHUB_API_BASE` 是否可被生产环境劫持 | 否（仅 `HEIMDALL_TEST=1` 生效） |

## 5. 未实现 / 延迟项（明确标注，不计入通过）

1. **PR Review 内嵌 Diff**：行内评论目前在 GitHub 详情抽屉按文件/行展示与回复，
   未接入阶段 2 的 Diff 框架扩展点（该扩展点尚不存在）。
2. **Suggested Change 应用**：未实现把 GitHub suggestion 块写入本地文件。
3. **Reactions**：未实现 emoji reactions 的读取/提交。
4. **Actions JSON Schema 的编辑器校验**：只提供 schema URL 元信息，未接入 YAML 语言服务。
5. **删除已合并远程分支**：crate 有 `delete_branch`，未加路由/UI（可经分支管理对话框手工删除）。
6. **GHE 版本检测 / GraphQL fragment 版本化**：GitHub 不分版本；当前仅两条 GraphQL 语句，
   依赖 `reviewThreads` 长期字段，GHE 老版本若缺该字段，resolve 会返回可操作错误（不崩溃）。
7. **OAuth 真实联调**：需要部署方提供 OAuth App client_id 与真人浏览器授权，属人工验收项。

## 6. 风险与注意事项

1. **fork PR 的 worktree 检出**：`origin/<head.ref>` 在 fork 场景不存在；需先
   `git fetch origin pull/<N>/head:pr-<N>`（阶段 3 的 fetch refspec 能力可支持），当前 UI 报错并提示。
2. **多账户同 host**：git HTTPS 凭证镜像以 `login@host` 为 key，同一 host 多账户时
   后登录者覆盖 askpass 可用的令牌；PR/Issue 操作本身按项目绑定账户，不受影响。
3. **限流**：ETag + 30/120s TTL 降低额度消耗；403/429 会转 429 `RATE_LIMITED` 并携带
   `retry_after_secs`，前端提示等待。
4. **响应体积**：列表只返回前端需要的字段（自定义 DTO），不透传 GitHub 原始 JSON。

## 7. 分支与隔离

- 公共分支 `feature/third-party`（从 `origin/main@3e22489` 创建）。
- 专项分支 `feature/github-integration` 经 worktree `.worktrees/github-integration` 开发，
  未修改主工作区 `main` 与其它会话的 worktree。