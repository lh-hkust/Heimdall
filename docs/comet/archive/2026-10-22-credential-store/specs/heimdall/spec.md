## Requirement: credential-store 凭证存储（T0: 3.1.5）

为 Heimdall 建立凭证存储基础设施，提供 OS keychain 集成、Git HTTPS 凭证存储和 SSH key 密码缓存能力，使 push/pull/fetch/clone 操作在遇到认证需求时能自动获取和持久化凭证。支持同平台多账号（如 github.com 个人+公司）和多 Git 平台（github/gitee/gitlab 等）的凭证隔离。

### OS keychain 集成

引入 `keyring` crate（跨平台 Rust 绑定，封装 Windows CredRead/CredWrite、macOS Security framework、Linux Secret Service），统一抽象 `CredentialStore` trait，按平台自动选择后端。

- **CredentialStore trait**：
  - `get(service: &str, account: &str) -> Option<(String, String)>`：从 keychain 读取凭证，返回 `(username, password)`；未命中返回 `None`。
  - `set(service: &str, account: &str, username: &str, password: &str) -> Result<()>`：存储凭证到 keychain。
  - `delete(service: &str, account: &str) -> Result<()>`：删除 keychain 中的凭证。
  - `list(service: &str) -> Vec<CredentialEntry>`：列出 keychain 中指定 service 下的凭证条目（不含密码明文）。
- **CredentialEntry 字段**：`service: String`、`account: String`、`username: Option<String>`（keychain 后端支持时）。
- **平台后端**（keyring crate 自动选择）：
  - Windows：CredRead/CredWrite API（CredMan，DPAPI 加密）。
  - macOS：Security framework（Keychain，用户登录时解密）。
  - Linux：Secret Service（libsecret，D-Bus，GNOME Keyring/KWallet 加密）。
- **降级策略**：keyring crate 不可用时（无 D-Bus/keychain 环境），降级到内存缓存（`HashMap<(String, String), (String, String)>`，进程生命周期内有效，重启丢失）并日志警告。
- **凭证索引方案**：
  - service 固定为 `"heimdall.git"`。
  - HTTPS 凭证 account 格式：`scheme://login@host`（对齐 Rebased 原版 `GitHttpGuiAuthenticator.makeKey(url, login)`），支持同 host 多账号（如 `https://alice@github.com` 和 `https://bob@github.com` 互不覆盖）。
  - SSH passphrase account 格式：`ssh:key:<sha256(key_path)[..16]>`（截断避免 keychain account 名过长）。
- **AppState 集成**：`AppState` 新增 `credential_store: Arc<CredentialStore>`，在 startup 阶段构造。

### GIT_ASKPASS 回调机制

Heimdall 自身二进制作为 `GIT_ASKPASS` 程序，git 遇到 401 时调用 Heimdall 子进程。

- **内部子命令**：复用现有 `_heimdall-seq-editor` 内部子命令模式，新增 `_heimdall-askpass` 子命令。`parse_internal_subcommand()` 新增匹配 `_heimdall-askpass` 分支。
- **ASKPASS 子进程行为**：
  - git 调用 ASKPASS 时传单参数 prompt 字符串（如 `"Username for 'https://github.com':"` 或 `"Password for 'https://alice@github.com':"`）。
  - ASKPASS 子进程解析 prompt 字符串提取 URL + login + 请求类型（username/password）。
  - ASKPASS 子进程**直接通过 keyring crate 读取 keychain**（不经 HTTP 回调主服务），命中则输出凭证到 stdout 并 exit 0；未命中则 exit 1。
  - 子进程设置 `CREATE_NO_WINDOW`（Windows GUI 子系统），不弹控制台窗口。
- **环境变量注入**：需要认证的 git 操作（fetch/pull/push/clone/ls-remote）在 `run_raw`/`run_with_env` 中注入 `GIT_ASKPASS=<heimdall exe path>`。`GIT_TERMINAL_PROMPT=0` 保持设置（git 检测到 GIT_ASKPASS 设置后仍会调用它）。不需要认证的 git 操作（status/log/diff）不注入 ASKPASS 环境变量。
- **GIT_ASKPASS 路径处理**：exe 路径含空格时用引号包裹（`format!("\"{}\"", exe_str)`，与现有 `rebase_interactive` 的 `\"{}\"` 模式一致）。

### HTTPS 凭证两阶段认证流程

首次认证不实时弹窗（避免 current_thread 单线程阻塞），采用两阶段流程：

1. **第一阶段（ASKPASS 读 keychain 未命中）**：git push/fetch 遇到 401 → 调用 ASKPASS → ASKPASS 读 keychain 未命中 → exit 1 → git 失败 → 后端识别 stderr 中 `Authentication failed` 模式 → 前端显示"认证失败，凭证可能已过期"提示并提供"输入凭证"入口。
2. **第二阶段（前端弹窗收集 + 存 keychain + 重试）**：用户在前端弹窗输入用户名+密码并勾选"记住密码" → POST 到 `/api/git/credentials/store` → 后端存入 keychain（account=`scheme://login@host`）→ 用户重新触发 push/fetch → ASKPASS 读 keychain 命中 → 输出密码到 stdout → git 成功。

### SSH key 密码缓存

SSH passphrase 缓存为"手动输入 + keychain 查看"模式（不依赖 SSH_ASKPASS 自动回调，因 Windows OpenSSH 兼容性不可靠）。

- 用户在前端凭证管理面板手动输入 passphrase → POST 到 `/api/git/credentials/store`（account=`ssh:key:<sha256(key_path)[..16]>`）→ 存入 keychain。
- `GIT_SSH_COMMAND` 保持 `BatchMode=yes`（禁止 ssh 终端交互），SSH passphrase 缓存作为辅助功能而非自动回调。
- 凭证管理面板显示已缓存的 SSH passphrase 条目（含 key 路径标识，不显示 passphrase 明文），用户可复制到剪贴板供 `ssh-add` 使用。

### 凭证过期/失效处理

- git 操作收到 401 认证失败时，后端识别 stderr 中的 `Authentication failed` 模式。
- 前端显示"认证失败，凭证可能已过期"提示，提供"重新输入凭证"入口。
- 用户重新输入后覆盖 keychain 中的旧凭证（account 相同则覆盖），重新触发操作。

### REST API 扩展

- `GET /api/git/credentials`（现有，保持不变）：返回 `CredentialStatus`（ssh_keys、ssh_agent、credential_helper、configured），向后兼容。
- `GET /api/git/credentials/stored`（新增）：返回已存储凭证条目列表 `Vec<CredentialEntry>`（含 service、account、username，不含密码明文）。
- `POST /api/git/credentials/store`（新增）：手动存储凭证。Body: `{ account: String, username: String, password: String }`。service 固定 `"heimdall.git"`。需 CSRF + Host 校验。
- `DELETE /api/git/credentials/stored/:account`（新增）：删除指定凭证。需 CSRF + Host 校验。
- 所有新增端点遵循现有 CSRF + Host 校验机制（ASKPASS 子进程不经 HTTP，无需 CSRF 豁免）。

### 前端凭证管理 UI

- 设置页面增加凭证管理面板：
  - 列出已存储的凭证条目（host/标识、用户名），每条有删除按钮。
  - 提供"添加凭证"入口（用户名+密码+确认，HTTPS 场景；或 passphrase，SSH 场景）。
- push/pull 认证失败时弹窗提示"认证失败，凭证可能已过期"，提供"重新输入"入口（用户名+密码 HTTPS 或 passphrase SSH），勾选"记住密码"。

### Scenario: OS keychain 存取凭证 roundtrip
Given Heimdall 在 Windows 上运行且 keyring crate 可用
When 后端调用 `CredentialStore::set("heimdall.git", "https://alice@github.com", "alice", "token123")`
Then 调用 `CredentialStore::get("heimdall.git", "https://alice@github.com")` 返回 `Some(("alice", "token123"))`
And 调用 `CredentialStore::delete("heimdall.git", "https://alice@github.com")` 后再 get 返回 `None`

### Scenario: 跨平台 keychain 后端选择
Given Heimdall 在不同 OS 上运行
When 后端初始化 `CredentialStore`
Then 使用 keyring crate 自动选择平台后端（Windows CredRead/CredWrite、macOS Security framework、Linux Secret Service）
And keyring 不可用时降级到内存缓存并日志警告

### Scenario: HTTPS 首次认证——两阶段流程
Given 用户 push 到 HTTPS 远程且 keychain 无已存凭证
When git 遇到 401 并调用 `GIT_ASKPASS`
Then ASKPASS 子进程读 keychain 未命中并 exit 1
And git push 失败
And 前端显示"认证失败"提示并提供"输入凭证"入口
When 用户输入用户名+密码并勾选"记住密码"后凭证存入 keychain
And 用户重新 push
Then ASKPASS 读 keychain 命中并输出密码到 stdout
And git push 成功

### Scenario: HTTPS 已存凭证命中
Given 用户之前已存储 HTTPS 凭证（account=`https://alice@github.com`）
When 用户再次 push 到同一远程
Then git 回调 ASKPASS 时 ASKPASS 子进程从 keychain 命中凭证并输出密码到 stdout
And 不弹窗
And push 成功

### Scenario: SSH passphrase 手动输入缓存
Given 用户有带 passphrase 的 SSH key
When 用户在前端凭证管理面板输入 passphrase 并存储
Then passphrase 存入 keychain（account=`ssh:key:<sha256(key_path)[..16]>`）
And 凭证管理面板显示该条目

### Scenario: SSH passphrase 缓存查看
Given 用户之前已缓存 SSH passphrase
When 用户在凭证管理面板查看该条目
Then 显示条目存在（含 key 路径标识，不显示 passphrase 明文）
And 用户可复制 passphrase 到剪贴板

### Scenario: 凭证管理 API CRUD
Given 用户已存储若干凭证
When 前端调用 `GET /api/git/credentials/stored`
Then 返回已存储凭证条目列表（含 service、account、username，不含密码明文）
When 前端调用 `DELETE /api/git/credentials/stored/:account`
Then 对应凭证从 keychain 删除

### Scenario: 现有凭证检测 API 向后兼容
Given 现有 `GET /api/git/credentials` 端点
When 前端调用
Then 返回与当前 MVP 相同的 `CredentialStatus` 结构（ssh_keys、ssh_agent、credential_helper、configured）
And 向后兼容

### Scenario: 多账号凭证隔离
Given keychain 中已存 alice@github.com 和 bob@github.com 的凭证（account 分别为 `https://alice@github.com` 和 `https://bob@github.com`）
When 执行 git fetch 到 `https://alice@github.com/alice/repo.git`
Then ASKPASS 回调命中 alice 的凭证，不返回 bob 的凭证
When 执行 git fetch 到 `https://bob@github.com/bob/repo.git`
Then 命中 bob 的凭证

### Scenario: 多 Git 平台凭证隔离
Given keychain 中分别存有 github.com、gitee.com、gitlab.company.com 三平台凭证
When 分别执行三平台的 git fetch
Then 各平台命中各自凭证，互不干扰
And 凭证管理 API 列出三条凭证

### Scenario: 凭证过期更新
Given keychain 中存有过期 PAT
When git fetch 收到 401 Authentication failed
Then 前端显示"认证失败，凭证可能已过期"提示并提供"重新输入"入口
When 用户重新输入后旧凭证被覆盖
Then 重新 fetch 成功

### Scenario: keyring 不可用降级
Given Heimdall 在无 keychain 环境运行（如无 D-Bus 的 Linux 服务器）
When 后端初始化 `CredentialStore`
Then keyring crate 返回错误
And 降级到内存缓存并日志警告
And 凭证存储在进程生命周期内有效，重启后丢失
