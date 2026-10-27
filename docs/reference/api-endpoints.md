# Heimdall API Reference

> **审计 P1-2（01-Audit）：从 `backend/src/api.rs` 提取所有 REST 路由作为 Reference。**
> 路由源单一源是 `backend/src/api.rs`；本文档为人类与外部集成者提供的参考。代码变更后须同步本文档（见 `CONTRIBUTING.md` 「文档更新触发清单」）。

## Base URL

```
http://localhost:<port>/api
```

- `port` 默认 2652，可通过 `HEIMDALL_PORT` 环境变量或 `config.toml` 的 `port` 字段覆盖
- 仅绑定本机回环地址（`127.0.0.1` / `::1`），不对外暴露
- 所有写端点须带 `X-Heimdall-CSRF` 请求头（启动时随机生成，注入到 index.html 的 `<meta>` 中）

## 资源域分组

### Projects（项目管理）

| Method | Path | 用途 |
| --- | --- | --- |
| GET | `/projects` | 列出所有已注册项目 |
| POST | `/projects` | 打开（注册）项目，body 含 path |
| GET | `/projects/:id` | 获取项目详情 |
| DELETE | `/projects/:id` | 关闭（注销）项目 |
| GET | `/projects/:id/tree` | 获取项目文件树 |

### Filesystem（文件系统）

| Method | Path | 用途 |
| --- | --- | --- |
| GET | `/fs/browse` | 浏览目录内容 |
| GET | `/fs/drives` | 列出系统盘符（Windows A:~Z:；非 Windows 返回 `/`） |
| GET | `/fs/canonical` | 路径规范化（`dunce::canonicalize` UNC-safe） |

### Repos（Git 仓库操作）

#### 状态与 Diff

| Method | Path | 用途 |
| --- | --- | --- |
| GET | `/repos/:id/status` | 仓库状态（变更/暂存/未跟踪/冲突） |
| GET | `/repos/:id/diff` | 未暂存 diff |
| GET | `/repos/:id/diff/staged` | 已暂存 diff |
| POST | `/repos/:id/diff/lines` | 行级暂存（`git apply --cached --unidiff-zero`） |
| GET | `/repos/:id/discard` | 丢弃变更（按状态定义语义） |
| GET | `/repos/:id/file` | 文件内容（带行号） |
| GET | `/repos/:id/file/raw` | 文件原始内容 |
| GET | `/repos/:id/gitignore` | 列出 .gitignore 条目 |
| POST | `/repos/:id/gitignore/add` | 新增 .gitignore 条目 |

#### 提交与暂存

| Method | Path | 用途 |
| --- | --- | --- |
| POST | `/repos/:id/stage` | 暂存文件 |
| POST | `/repos/:id/unstage` | 取消暂存 |
| POST | `/repos/:id/commit` | 提交 |
| POST | `/repos/:id/discard` | 丢弃变更 |
| POST | `/repos/:id/init` | 在非 Git 目录 `git init` |

#### 分支与提交历史

| Method | Path | 用途 |
| --- | --- | --- |
| GET | `/repos/:id/branches/current` | 当前分支 |
| POST | `/repos/:id/branches/checkout` | 切换分支（智能切换：stash → checkout → unstash） |
| POST | `/repos/:id/branches/delete` | 删除分支 |
| GET | `/repos/:id/log` | 提交历史（分页游标） |
| GET | `/repos/:id/head` | HEAD 提交信息（含 `op_in_progress` 字段） |
| GET | `/repos/:id/graph` | 分支拓扑图（SVG 节点+边） |
| GET | `/repos/:id/blame` | 行级 blame（`-L` 分段读取大文件） |

#### 远程操作

| Method | Path | 用途 |
| --- | --- | --- |
| GET | `/repos/:id/remotes` | 列出远程 |
| POST | `/repos/:id/remotes` | 添加远程 |
| POST | `/repos/:id/fetch` | fetch |
| POST | `/repos/:id/pull` | pull（merge / rebase / ff-only 策略） |
| POST | `/repos/:id/push` | push |
| POST | `/repos/clone` | 克隆远程仓库（file:// 离线可测） |

#### Merge / Rebase / Cherry-pick / Revert

| Method | Path | 用途 |
| --- | --- | --- |
| POST | `/repos/:id/merge` | merge（默认 `--no-ff`） |
| POST | `/repos/:id/merge/abort` | merge abort |
| GET | `/repos/:id/conflict` | 获取冲突信息（含 `diff3_blocks` 三路对齐） |
| POST | `/repos/:id/conflict/resolve` | 解决冲突（逐块 choices `[{block, choice, manual?}]`） |
| POST | `/repos/:id/rebase` | 交互式 rebase |
| GET | `/repos/:id/rebase/todo` | rebase todo 列表 |
| POST | `/repos/:id/rebase/abort` | rebase abort |
| POST | `/repos/:id/rebase/continue` | rebase continue |
| POST | `/repos/:id/cherry-pick` | cherry-pick |
| POST | `/repos/:id/cherry-pick/abort` | cherry-pick abort |
| POST | `/repos/:id/cherry-pick/continue` | cherry-pick continue |
| POST | `/repos/:id/cherry-pick/skip` | cherry-pick skip |
| POST | `/repos/:id/revert` | revert |
| POST | `/repos/:id/revert/abort` | revert abort |
| POST | `/repos/:id/revert/continue` | revert continue |
| POST | `/repos/:id/revert/skip` | revert skip |

#### Reset

| Method | Path | 用途 |
| --- | --- | --- |
| POST | `/repos/:id/reset` | reset（`--soft` / `--mixed` / `--hard`） |

#### Stash

| Method | Path | 用途 |
| --- | --- | --- |
| GET | `/repos/:id/stash` | 列出 stash |
| POST | `/repos/:id/stash` | 创建 stash |
| GET | `/repos/:id/stash-show/:stash_id` | 查看 stash 内容 |

#### Tags

| Method | Path | 用途 |
| --- | --- | --- |
| GET | `/repos/:id/tags` | 列出 tags |
| POST | `/repos/:id/tags` | 创建 tag（轻量 tag） |
| DELETE | `/repos/:id/tags/:name` | 删除 tag |
| POST | `/repos/:id/tags/:name/push` | 推送 tag 到远程 |
| POST | `/repos/:id/tags/:name/delete-remote` | 删除远程 tag |

#### Worktrees / Submodules

| Method | Path | 用途 |
| --- | --- | --- |
| POST | `/repos/:id/worktrees/lock` | 锁定 worktree |
| POST | `/repos/:id/worktrees/unlock` | 解锁 worktree |
| GET | `/repos/:id/submodules` | 列出子模块 |
| POST | `/repos/:id/submodules` | 添加子模块 |
| POST | `/repos/:id/submodules/update` | 更新子模块 |

#### 搜索与索引

| Method | Path | 用途 |
| --- | --- | --- |
| GET | `/repos/:id/search` | 文件名搜索（trigram 索引） |
| GET | `/search/content` | 全文内容搜索 |
| GET | `/search/filename` | 全局文件名搜索 |
| GET | `/indexing/progress` | 索引进度查询 |

### VFS（虚拟文件系统）

| Method | Path | 用途 |
| --- | --- | --- |
| GET | `/vfs/:project_id/tree` | VFS 文件树 |
| GET | `/vfs/:project_id/file` | VFS 文件内容（带缓存） |
| GET | `/vfs/:project_id/refresh` | 强制刷新 VFS 缓存 |

### Git Credentials（凭证管理）

| Method | Path | 用途 |
| --- | --- | --- |
| GET | `/git/credentials` | 列出已存凭证 |
| POST | `/git/credentials` | 保存凭证 |
| GET | `/git/credentials/store` | 凭证存储状态（keyring / memory） |
| GET | `/git/credentials/stored/:account` | 查询单个凭证元数据（不返回 password） |
| POST | `/git/init` | git init 子命令入口 |

### System / Settings / UI

| Method | Path | 用途 |
| --- | --- | --- |
| GET | `/system` | 系统信息（端口、CSRF token、phase） |
| POST | `/system/shutdown` | 触发 graceful shutdown |
| GET | `/settings` | 获取设置 |
| POST | `/settings` | 保存设置（CSRF 校验） |
| GET | `/ui/window-bounds` | 获取窗口边界 |
| POST | `/ui/window-bounds` | 保存窗口边界 |

## 错误响应

所有错误返回统一 JSON 格式：

```json
{
  "code": "string",
  "status": 404,
  "message": "human-readable message"
}
```

常见错误码：
- `INVALID_PATH` (400)：路径遍历或非法字符
- `FORBIDDEN` (403)：CSRF 校验失败或 Host 头不匹配
- `NOT_FOUND` (404)：资源不存在
- `GIT_ERROR` (500)：Git 命令执行失败
- `GIT_TIMEOUT` (504)：Git 命令超时
- `EMPTY_COMMIT` (409)：空提交（无变更可提交）

## 限制

- 请求体最大 1 MiB（`AppConfig.max_body_size`，可通过 `config.toml` 覆盖）
- Git 命令超时默认 60s（按命令类型可调）
- 并发 Git 进程数受 `Semaphore` 限制，按仓库维度加锁
