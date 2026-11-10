# 3.5.1 GitHub 集成 实现与验证报告

> 分支：`feature/github-integration`（worktree `.worktrees/github-integration`，基线 `feature/third-party@3e22489`）
> 提案：[`phase-4-third-party/01-github-integration.md`](../../../../proposals/phase-4-third-party/01-github-integration.md)
> 验证日期：2026-11-09 / 2026-11-10（Windows 11 · Rust 1.88 · Node 25 · 本地 mock GitHub API）

## 0. 审计修复记录（2026-11-10）

> 审查报告：工作区外知识库 `heimdall-project/audit/2026-11-10-github-integration-audit.md`（未入库，路径不入仓以免泄漏本地目录）。
> 22 项问题按依赖分层全部修复；本文件后续验收表已按修复后状态更新。

| ID | 问题 | 修复要点 | 回归证据 |
|---|---|---|---|
| W-04 | 非 GitHub 远程被误识别 | `detect_remote` fallback 仅允许 `github.com`/已登录服务器 | 单测 `detect_rejects_non_github_when_no_server_matches` + E2E「GitLab 远程不被识别」 |
| W-15 | 多账户 git 鉴权无选择 | git 凭证镜像只保留**全局默认账户**（set_default/logout 时重建） | 单测 `git_mirror_only_tracks_default_account` |
| W-17 | 账户不存在返回 400 | `resolve_account`/`check_account`/`set_default` 改 `NotFound` → 404 | E2E「未知账户返回 404」 |
| W-16 | GET 端点强制 CSRF | `GET /accounts/:id/check` 改 `check_host` | E2E「GET check 无 CSRF 也可用」 |
| W-22 | 账户文件版本/损坏 | 版本校验；损坏/未知版本先备份 `*.json.corrupt.<ts>` 再降级 | 单测 `corrupt_file_degrades_to_empty_and_keeps_backup`、`unknown_future_version_is_ignored_and_backed_up` |
| W-07 | 写请求 5xx 重试不幂等 | 仅 GET/HEAD/PUT/DELETE 重试；POST/PATCH 不重试 | 单测 `get_is_retried_once_but_post_is_not` |
| W-03 | 写入后缓存不失效 | 所有写方法成功后 `clear_cache()` | 单测 `write_operations_invalidate_cache` + E2E「创建 PR 后列表立即可见」 |
| W-06 | 限流端点恒 0/0 | `GithubService::rate_limit` 实时查询 `GET /rate_limit`，失败回退快照 | 单测 `rate_limit_is_queried_from_api` + E2E「限流查询确实调用 API」 |
| W-05 | reviewers/labels/assignees 端点误用 | 拆分 `requested_reviewers` / `issues/labels` / `issues/assignees`，失败以 `warnings` 返回 | 单测 `meta_uses_dedicated_endpoints` + E2E「均走专用端点」 |
| W-13 | Share 覆盖已有 origin | 先检查 origin；已存在返回 409 `REMOTE_EXISTS` 且不建仓；**context 返回 `has_origin`，前端据此隐藏必然失败的 Share 入口** | E2E「已有 origin 时分享返回 409 / 未创建仓库」+ `has_origin` 断言 |
| W-14 | 推送预检只认 origin | 按 remote URL 匹配目标仓库；支持 `owner:branch` | 代码审阅 + PR 创建路径回归（`skip_push_check` 之外逻辑保持） |
| W-12 | 详情子请求错误被吞 | 鉴权/权限/限流直接报错；其余降级并返回 `partial_errors` | E2E「详情无可降级错误」；单测覆盖错误分类 |
| W-08 | 线程状态/取消解决 | 详情聚合 `threads`；前端展示已解决/未解决并双向切换 | E2E「详情含 review threads」「按评论 id 解决线程」 |
| W-09 | PR 会话评论未接线 | 详情聚合 `conversation`；抽屉内可发表会话评论 | E2E「详情含会话评论」「发表 PR 会话评论」 |
| W-10 | Issue 无详情/分页 | 新增 `GET /repos/:id/github/issues/:number`；前端详情抽屉 + 加载更多 | E2E「Issue 详情聚合 issue/comments/timeline」 |
| W-11 | Actions schema 无人调用 | 面板新增 Actions Schema 入口与说明对话框 | E2E「Actions schema 返回 glob 与地址」 |
| W-01 | Share Project 入口不可达 | 有账户即显示；非 GitHub 空态内也提供入口 | UI 套件「非 GitHub 项目空态提供分享入口」 |
| W-02 | OAuth 入口不可见 | 从 `store.oauthAvailable` 取可用性；打开对话框时刷新账户 | UI 套件「OAuth 分支渲染出授权按钮」 |
| W-18 | 面板账户初值取旧 context | 先 `loadContext` 再赋值 | 代码审阅（避免跨项目旧值） |
| W-19 | 克隆对话框缺分页/账户/登录/路径 | 加载更多、账户下拉、登录入口、无目录前缀不生成相对路径 | 构建 + UI 回归（面板登录入口复用） |
| W-20 | 文案/表头错用 | 新增 `actions/logoutDone/checkResult/searchIssues` 等 key 并替换 | i18n 守卫 PASS |
| W-21 | 死代码/死端点 | 删除 `has_token`/`branch_head_sha`/6 个未接线只读端点与前端包装；`delete_branch` 接线 | 路由清单 155 条；契约测试 14 项 PASS |

**额外删除的未接线端点**（原审计 4 项 + 详情重复读）：`GET .../pulls/:n/files`、`GET .../pulls/:n/reviews`、`GET .../pulls/:n/comments`、`GET .../pulls/:n/checks`、`GET .../issues/:n/comments`、`GET .../issues/:n/timeline`；对应前端包装一并删除（详情/Issue 详情已聚合）。

### 0.1 提案剩余项补齐（2026-11-10 第二批）

| 提案项 | 状态 | 实现与证据 |
|---|---|---|
| §3.4 / 5.3.2 assignee/reviewer 过滤 | ✅ | 走 `/search/issues?q=…assignee:… review-requested:…`；E2E「按 assignee/reviewer 过滤」+ 单测 `search_pulls_builds_filter_query` |
| §3.3 创建 PR 变更预览 | ✅ | `GET /repos/:id/github/compare`（base...head）+ 创建对话框「预览变更」；E2E「compare 预览返回变更文件」 |
| §3.5 Pending review 追踪 | ✅ | 详情聚合 `pending_review` + `DELETE /pulls/:n/reviews/:id` 丢弃；E2E「详情含 pending review」「丢弃 pending review」 |
| §3.7 切换 PR 关联远程 | ✅ | `context.remotes/active_remote` + `PUT /repos/:id/github/remote` + 面板远程下拉；E2E 多远程切换 |
| §3.10 GHE 版本检测 | ✅ | GHE `GET /meta` + `GET /github/accounts/:id/meta`；设置页「检查」展示版本；E2E「GHE 版本检测」「github.com 不支持」 |
| §3.5 Reactions | ✅ | GraphQL 聚合 PR/评论 reactionGroups + REST toggle 端点 + 详情/行内评论 UI；E2E toggle/非法类型 + 单测 |
| §3.5 Suggested Change | ✅ | 解析 ```suggestion + 分支/行号/路径守卫 + 原子写回；E2E 真实文件替换断言 |
| §3.6 PR Diff + Review | ✅（面板内） | `GithubPrDiff.vue`：patch 行号渲染、行内评论/回复/解决、Reactions、添加评论；**未嵌入阶段 2 全局 Diff 组件** |
| §3.9 GitHub Actions schema | ⚠️ 部分 | 后端内置 workflow/action schema 子集校验 + 面板「校验 Actions 文件」；未接 schemastore 全量 JSON Schema |
| §3.8 Tasks 平台适配 | ✅ 适配层 | `GET /repos/:id/github/tasks`（Issue→任务实体，过滤 PR）；Tasks 平台本身（提案 5）未建 |
| §3.1 多账户 git 鉴权 | ✅ 选择即生效 | 项目/默认账户选择写入 `github_git_preferred.json`（host→login），askpass 优先按偏好精确取凭证 |
| §3.1 Token 权限提示/Generate | ✅ | 登录对话框 Token 创建链接（带 scopes）；`missing_scopes` 随 check 返回并在设置页提示 |
| §3.1 OAuth PKCE 回环 | ➖ 决策替代 | 使用 GitHub Device Flow（无需 client_secret）；PKCE 回环未实现（见 §5） |
| §3.2 克隆分页/账户 | ✅ | 加载更多 + 账户选择 + 未登录登录入口 |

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
| 5.1.2 | 用户可通过 OAuth 登录（决策后确定是否走中间代理） | ✅（直连 Device Flow） | `auth::tests`；UI 套件「OAuth 分支渲染出授权按钮」（W-02 修复后可见）；**真实浏览器授权联调仍需部署方 OAuth App** |
| 5.1.3 | 支持 GitHub Enterprise | ✅ | `server::tests`（`/api/v3`、`/api/graphql`、仅令牌）；E2E 用同一 API 基址走通全链路 |
| 5.1.4 | 多账户切换 | ✅ | `account::tests`；UI 账户下拉；git 鉴权跟随全局默认账户（W-15） |
| 5.1.5 | 凭据持久化到 OS keychain | ✅ | `KeyringVault`（`heimdall.github` service）+ E2E「账户清单不含令牌明文」 |
| 5.1.6 | Push/Pull 401/403 自动提供 Token | ✅ | 登录时 `mirror_git_credential` 写 `https://login@host`；`github_vault::tests` 断言 key 与 3.1.5 一致 |
| 5.2.1 | 克隆对话框显示 GitHub 标签页 | ✅ | `CloneDialog.vue` GitHub tab（构建通过 + i18n 键） |
| 5.2.2 | 未登录显示登录面板 | ✅ | 克隆对话框未登录时提供「登录 GitHub」入口（W-19）；面板空态提供登录按钮 |
| 5.2.3 | 异步加载用户所有仓库 | ✅ | `GET /api/github/repos` + 克隆对话框「加载更多」（`has_next`）；E2E「仓库列表返回 2 项」 |
| 5.2.4 | 仓库列表支持搜索 | ✅ | `search_repos`（`/search/repositories`）+ 对话框搜索框 |
| 5.2.5 | 选择仓库 → 路径 → Clone 成功 | ✅ | 选择仓库回填 clone URL；clone 复用既有 `/repos/clone`（阶段 3 已验） |
| 5.3.1 | PR 工具窗口可打开 | ✅ | `App.vue` 注册 `github` 底部工具窗口；面板在 GitHub 项目下渲染 |
| 5.3.2 | PR 列表按 state/author/label 筛选 | ✅ | 后端 state/sort/direction/head/base + author/label 过滤；E2E「PR 列表返回 1 项」+ crate 单测 `pr_list_filters_by_author_and_label` |
| 5.3.3 | 创建 PR（标题/描述/reviewers） | ✅ | E2E「创建 PR 返回 number=42」「reviewers/labels/assignees 均走专用端点」（W-05） |
| 5.3.4 | 创建前检查分支已推送 | ✅ | `ensure_branch_pushed`（`refs/remotes/origin/<head>`），未推送返回 409 `PRE_CHECK_FAILED` |
| 5.3.5 | 详情显示元信息/状态检查/时间线 | ✅ | `GET .../pulls/:number` 并行聚合；E2E「PR 详情返回 pull + files 数组」 |
| 5.3.6 | Close/Merge/Rebase Merge/Squash Merge/Reopen | ✅ | E2E「合并 PR 成功」；UI 合并方式下拉 + 关闭/重开按钮 |
| 5.4.1 | Diff 视图显示 review threads | ✅（面板内） | `GithubPrDiff.vue` 渲染 patch 行号 + 线程 + 行内评论；**未嵌入阶段 2 全局 Diff 组件**（见 §5） |
| 5.4.2 | 添加评论、回复评论 | ✅ | 行内评论（新建/回复）+ PR 会话评论（W-09）；E2E 覆盖两类 |
| 5.4.3 | 解决/取消解决线程 | ✅ | 详情聚合 `threads`；UI 双向切换（`toggleThread`）；E2E「按评论 id 解决线程」 |
| 5.4.4 | 应用 Suggested Change | ✅ | 评论 suggestion 块解析 + 分支/行号/路径守卫 + 原子写回；E2E 真实文件替换 |
| 5.4.5 | 提交 Review（三种结论） | ✅ | `create_review`；UI 评审表单 |
| 5.4.6 | Reactions | ✅ | PR/评论 reactionGroups + toggle 端点 + UI；E2E |
| 5.5.1 | 检出 PR 分支 | ✅ | UI「检出分支」复用 `repo.checkout` |
| 5.5.2 | 新 worktree 中打开 PR | ✅ | UI「在新 worktree 中打开」复用 `createWorktree(origin/<head>)`（fork PR 需先 fetch，见 §6） |
| 5.5.3 | 删除已合并远程分支 | ✅ | `POST /repos/:id/github/branches/delete` + 详情按钮；E2E「删除远程分支」 |
| 5.6.1 | API 加载 Issues（分页） | ✅ | E2E「Issue 列表过滤 PR」；UI 支持加载更多 |
| 5.6.2 | 搜索 Issues | ✅ | `search_issues`（`repo:owner/name is:issue <term>`）+ UI 搜索框（placeholder 已修正） |
| 5.6.3 | 接入 Tasks 平台 | ✅ 适配层 | `GET /repos/:id/github/tasks` 输出任务实体（Issue→任务）；Tasks 平台本体（提案 5）未建 |
| 5.7.1 | action.yml / workflows JSON Schema | ⚠️ 部分 | 后端内置 schema 子集校验 + 面板校验编辑器当前文件；**未接 schemastore 全量 JSON Schema** |
| 5.7.2 | PR 详情显示 CI 检查状态 | ✅ | `list_check_runs` + UI 三态标签；E2E「详情含 CI 检查」 |
| 5.8.1 | 分享项目为 GitHub 仓库 | ✅ | 后端（无 origin 建仓 + 写 origin + 推送）+ UI 入口（W-01）；E2E「无 origin 项目分享成功」 |
| 5.8.2 | 选择私有/公开 | ✅ | `private` 参数 + UI 开关 |
| 5.8.3 | 分享后自动推送 | ✅ | `git push -u`；已有 origin 时 409 保护（W-13） |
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
test result: ok. 47 passed; 0 failed    # 单元测试（含 W-03/W-04/W-07/W-15/W-22 回归）
test result: ok. 19 passed; 0 failed    # crates/github/tests/mock_api_test.rs（本地 axum mock）

$ cargo test -p heimdall-backend --bins github_actions
test result: ok. 7 passed; 0 failed     # workflow/action schema 子集校验

$ cargo test -p heimdall-backend --bins github
test result: ok. 3 passed; 0 failed     # github_api 错误映射单测
```

> 全量 `cargo test -p heimdall-backend --bins` 仍有 **基线已存在** 的
> `brand::tests::app_info_serializes_to_json_for_api_about` 失败（断言 Rebased 时代
> `company=detachhead`，与同模块常量不一致；`git show origin/main:...` 实证基线同样存在），
> 与本次变更无关，未在本分支顺手修复。

### 4.3 GitHub E2E（`frontend/tests/stage4-github-test.mjs`）

本地 Node mock 充当 GitHub API（`HEIMDALL_GITHUB_API_BASE` 仅在 `HEIMDALL_TEST=1` 时生效），
后端 release 二进制真实启动：

```text
$ node tests/stage4-github-test.mjs   # 3 连跑
===== stage4-github: 75 passed, 0 failed =====
===== stage4-github: 75 passed, 0 failed =====
===== stage4-github: 75 passed, 0 failed =====
```

覆盖：账户空态 → 令牌登录（响应/落盘均无令牌）→ 登录名不匹配 400 → 无效令牌 401 →
仓库分页 → **GitLab 远程不被识别（W-04）** → 限流实时查询（W-06）→ GET check 无 CSRF（W-16）→
未知账户 404（W-17）→ PR 列表/创建（专用元信息端点 W-05）→ **写后列表立即可见（W-03）** →
详情 threads/conversation/checks（W-08/W-09/W-12）→ 线程 resolve → 会话评论 → Issue 过滤/详情（W-10）→
合并 → 删除远程分支（W-21）→ Actions schema（W-11）→ Share 成功/已有 origin 409（W-13）→
CSRF 403 → 登出 → 令牌泄漏扫描。

### 4.3.1 GitHub UI 接线回归（`frontend/tests/github-ui-wiring-test.mjs`）

```text
$ node tests/github-ui-wiring-test.mjs   # 3 连跑
===== github-ui-wiring: 10 passed, 0 failed =====
===== github-ui-wiring: 10 passed, 0 failed =====
===== github-ui-wiring: 10 passed, 0 failed =====
```

覆盖：深链打开项目 → GitHub 底部工具窗口注册/渲染 → 未登录登录入口 → **OAuth 分支可见（W-02）** →
API 登录后**非 GitHub 项目空态出现分享入口并可打开对话框（W-01）**。

### 4.3.2 API 契约（M8）

```text
$ node tests/api-contract-test.mjs
===== api-contract: 14 passed, 0 failed =====
# 写路由 CSRF 矩阵 91 个端点；前端 89 个写端点全部在路由清单中
```

已接入全量验证入口：`scripts/run-verification.sh` 与 `scripts/run-verification.ps1`
（`run_suite stage4-github 300s` / `Invoke-Suite 'stage4-github-test.mjs' 300 -NoProxy`），
后续 CI 全量验证会持续覆盖。

### 4.4 受控实验（断言鉴别力）

**实验 1：写后缓存失效（W-03）**——剥离 `create_pull` 成功后的 `clear_cache()`：

```text
$ cargo test -p github --test mock_api_test write_operations_invalidate_cache
thread 'write_operations_invalidate_cache' panicked:
assertion `left == right` failed: 创建 PR 后列表必须立即包含新 PR
test result: FAILED. 0 passed; 1 failed        # exit=101
```

还原后同命令 `test result: ok. 13 passed`。

**实验 2：非 GitHub 远程识别（W-04）**——移除 `detect_remote` fallback 的 host 限制：

```text
$ cargo test -p github --lib hosting::tests::detect_rejects_non_github_when_no_server_matches
thread '...' panicked: assertion failed: detect_remote(["https://gitlab.com/acme/app.git"], &servers).is_none()
test result: FAILED. 0 passed; 1 failed        # exit=101
```

还原后 `cargo test -p github`：47 passed。两次实验证明关键断言不是恒真。

（历史实验：TTL/ETag 缓存分支剥离后 `TTL 内应直接命中缓存` 变红，见 2026-11-09 记录。）

### 4.5 安全抽查

| 检查 | 结果 |
|------|------|
| 令牌是否出现在 `/api/github/accounts` 响应 | 否（E2E 断言 `!text.includes(TOKEN)`） |
| 令牌是否出现在 `github_accounts.json` | 否（E2E 断言） |
| 写端点无 CSRF | 403（E2E + M8 契约矩阵） |
| GHE 地址是否可注入任意 URL | 否（只接受主机名，含 SSRF/路径注入拒绝单测） |
| `HEIMDALL_GITHUB_API_BASE` 是否可被生产环境劫持 | 否（仅 `HEIMDALL_TEST=1` 生效） |

## 5. 未实现 / 延迟项（明确标注，不计入通过）

1. **阶段 2 全局 Diff 组件的 PR 扩展点**：PR Diff + review threads 已在 GitHub 面板内
   完整实现（`GithubPrDiff.vue`），但未嵌入 `SimpleDiffViewer` 等全局 Diff 组件。
2. **Actions 全量 JSON Schema**：当前为后端内置 workflow/action schema 子集校验
   （YAML 语法、必填键、job/step/runs 约束）；未接 schemastore 全量 schema 与 YAML 语言服务。
3. **Tasks 平台本体**：已提供 Issue→任务适配端点（`/github/tasks`），Tasks 平台
   （提案 5）尚未建设，平台侧接入留待提案 5。
4. **OAuth PKCE 回环**：采用 GitHub Device Flow（等价安全目标、无需 client_secret）；
   PKCE + 本地回调未实现。
5. **GHE 独立克隆扩展**：通过克隆对话框的账户选择器覆盖（同一对话框列出 GHE 仓库），
   未提供按服务器分组的独立标签页。
6. **fork PR 语义**：worktree/删除分支基于 `origin/<head>`，fork PR 需先 fetch
   `refs/pull/N/head`；Suggested Change 要求本地分支等于 PR head 分支。
7. **真实网络联调**：GitHub.com/GHE/OAuth 全流程仍以本地 mock 验证，未做真实账号
   与真人 OAuth 授权验收（需部署方 App 与网络）。

## 6. 风险与注意事项

1. **fork PR 的 worktree 检出**：`origin/<head.ref>` 在 fork 场景不存在；需先
   `git fetch origin pull/<N>/head:pr-<N>`（阶段 3 的 fetch refspec 能力可支持），当前 UI 报错并提示。
2. **多账户同 host**：登录/切换默认账户/项目绑定账户会写入 `host→login` 偏好，
   askpass 优先按偏好精确取凭证；同一 host 只镜像默认账户的 git 凭证，避免取错。
3. **限流**：ETag + 30/120s TTL 降低额度消耗；写操作后主动清空缓存（W-03）；
   403/429 会转 429 `RATE_LIMITED` 并携带 `retry_after_secs`，前端提示等待。
4. **响应体积**：列表只返回前端需要的字段（自定义 DTO），不透传 GitHub 原始 JSON。
5. **Share Project 的 origin 保护**：已有 origin 时返回 409（不静默覆盖，W-13）；
   需要分享到新仓库时先移除/重命名 origin。
6. **Suggested Change 的本地一致性**：应用前要求当前分支等于 PR head 分支，否则提示先检出；
   应用后不会自动刷新已打开的编辑器内容，需重新打开文件查看。

## 7. 分支与隔离

- 公共分支 `feature/third-party`（从 `origin/main@3e22489` 创建）。
- 专项分支 `feature/github-integration` 经 worktree `.worktrees/github-integration` 开发，
  未修改主工作区 `main` 与其它会话的 worktree。