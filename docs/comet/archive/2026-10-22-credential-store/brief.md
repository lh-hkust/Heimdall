# 目标

为 Heimdall 实现凭证存储基础设施（T0: 3.1.5），参考 Rebased 项目的凭证存储三层分工规格，提供 OS keychain 集成、Git HTTPS 凭证存储和 SSH key 密码缓存能力，使 push/pull/fetch/clone 操作在遇到认证需求时能自动获取和持久化凭证，无需用户手动配置 git credential helper。支持同平台多账号（如 github.com 个人+公司）和多 Git 平台（github/gitee/gitlab 等）的凭证隔离。

# 范围

## 来源覆盖

### 来源 1：Rebased 实施计划 §3.1.5 凭证存储

- 来源定位：`<local-workspace>\知识管理\ai-coding\rebased-web\analysis\implementation-plan.md` §3.1.5
- 读取状态：complete
- 保留语义：可执行需求来源
- Spec 位置：specs/heimdall/spec.md → `## Requirement: credential-store 凭证存储（T0: 3.1.5）`
- 验收 ID：A1-A12
- 覆盖状态：covered
- 理由：定义了凭证存储的三项子任务（OS keychain 集成、Git HTTPS 凭证存储、SSH key 密码缓存）

### 来源 2：Rebased runtime-exec 分析报告 §5 凭证存储规格

- 来源定位：`<local-workspace>\知识管理\ai-coding\rebased-web\analysis\runtime-exec\README.md` §5（第 358-391 行）
- 读取状态：complete
- 保留语义：可执行需求来源
- Spec 位置：specs/heimdall/spec.md → `## Requirement: credential-store 凭证存储（T0: 3.1.5）`
- 验收 ID：A1-A12
- 覆盖状态：covered
- 理由：定义了三层分工（API/Impl/UI）、Git 凭证存储场景、与 OS keychain 的集成矩阵

### 来源 3：Rebased runtime-exec 分析报告 §3.4 外部进程认证助手

- 来源定位：`<local-workspace>\知识管理\ai-coding\rebased-web\analysis\runtime-exec\README.md` §3.4（第 229-252 行）
- 读取状态：complete
- 保留语义：可执行需求来源
- Spec 位置：specs/heimdall/spec.md → `## Requirement: credential-store 凭证存储（T0: 3.1.5）` → GIT_ASKPASS 机制
- 验收 ID：A3, A4, A9, A10
- 覆盖状态：covered
- 理由：定义了 GIT_ASKPASS/SSH_ASKPASS 回调脚本机制

### 来源 4：Rebased 原版 GitHttpGuiAuthenticator 源码

- 来源定位：`D:\OpenSource\DetachHead\rebased\plugins\git4idea\backend\src\commands\GitHttpGuiAuthenticator.java`（makeKey 方法，第 572-583 行）
- 读取状态：complete
- 保留语义：可执行需求来源
- Spec 位置：specs/heimdall/spec.md → `## Requirement: credential-store 凭证存储（T0: 3.1.5）` → 凭证索引方案
- 验收 ID：A9, A10
- 覆盖状态：covered
- 理由：Rebased 原版凭证索引 key 为 `scheme://login@host`，支持同 host 多账号

### 来源 5：现有 MVP 代码

- 来源定位：`backend/src/api.rs`（credentials 函数）、`backend/src/git.rs`（GIT_TERMINAL_PROMPT=0 + BatchMode=yes）、`backend/src/model.rs`（CredentialStatus 结构体）
- 读取状态：complete
- 保留语义：背景
- 覆盖状态：background
- 理由：现有 MVP 仅做凭证配置检测（只读），不存储/检索凭证

### 来源 6：并行 subagent 审查报告

- 来源定位：技术可行性审查 + 边界与多账号场景审查（2026-10-22 并行 subagent）
- 读取状态：complete
- 保留语义：可执行需求来源
- Spec 位置：specs/heimdall/spec.md → `## Requirement: credential-store 凭证存储（T0: 3.1.5）` → 关键决策修正
- 验收 ID：A1-A12（多账号/取消/超时/过期等新增项）
- 覆盖状态：covered
- 理由：审查发现 4 个 P0 阻塞问题（cmdkey 无法读密码、HTTP 回调阻塞单线程、BatchMode 冲突、端口传递缺失）和多账号/多平台边界缺陷，驱动关键决策修正

## 范围详情

### 1. OS keychain 集成

- 引入 `keyring` crate（跨平台 Rust 绑定，封装 Windows CredRead/CredWrite、macOS Security framework、Linux Secret Service）
- 统一抽象 trait `CredentialStore`，按平台选择后端实现（keyring crate 内部自动选择）
- 凭证条目按 `service`（固定 "heimdall.git"）+ `account`（`scheme://login@host` HTTPS 或 `ssh:key:<sha256(key_path)[..16]>` SSH passphrase）索引
- keyring crate 不可用时（无 D-Bus/keychain 环境），降级到内存缓存（进程生命周期内有效）+ 日志警告

### 2. Git HTTPS 凭证存储

- 实现 GIT_ASKPASS 回调机制：Heimdall 自身二进制作为 `GIT_ASKPASS` 程序，git 遇到 401 时调用 Heimdall 子进程
- ASKPASS 子进程**直接通过 keyring crate 读取 keychain**（不经过 HTTP 回调主服务），命中则输出密码到 stdout，未命中则 exit 1
- git 调用 ASKPASS 时传单参数 prompt 字符串（如 `"Password for 'https://alice@github.com':"`），ASKPASS 子进程解析 prompt 提取 URL+login
- 凭证持久化流程（两阶段，非阻塞）：
  1. git push/fetch 遇到 401 → 调用 ASKPASS → ASKPASS 读 keychain 未命中 → exit 1 → git 失败 → 前端显示认证失败
  2. 前端弹窗收集用户名+密码 → POST 到 `/api/git/credentials/store` → 存入 keychain → 用户重新触发 push/fetch → ASKPASS 读 keychain 命中 → git 成功
- 需要认证的 git 操作（fetch/pull/push/clone/ls-remote）注入 `GIT_ASKPASS=<heimdall exe>` 环境变量
- `GIT_TERMINAL_PROMPT=0` 保持设置（git 检测到 GIT_ASKPASS 设置后仍会调用它）

### 3. SSH key 密码缓存

- SSH passphrase 缓存为"手动输入 + keychain 命中"模式（不依赖 SSH_ASKPASS 回调，因 Windows OpenSSH 兼容性不可靠）
- 用户在前端手动输入 passphrase → 存入 keychain（account=`ssh:key:<sha256(key_path)[..16]>`）
- 后续 `ssh-add` 或 git ssh 操作时，用户可从 keychain 查看已缓存的 passphrase
- `GIT_SSH_COMMAND` 保持 `BatchMode=yes`（禁止 ssh 终端交互），SSH passphrase 缓存作为辅助功能而非自动回调

### 4. 凭证过期/失效处理

- git 操作收到 401 认证失败时，后端识别 stderr 中的 `Authentication failed` 模式
- 前端显示"认证失败，凭证可能已过期"提示，提供"重新输入凭证"入口
- 用户重新输入后覆盖 keychain 中的旧凭证，重新触发操作

### 5. API 扩展

- 保留现有 `GET /api/git/credentials`（凭证配置检测）功能不变，向后兼容
- 新增 `GET /api/git/credentials/stored`：列出已存储的凭证条目（含 service、account，不含密码明文）
- 新增 `POST /api/git/credentials/store`：手动存储凭证（body: `{account, username, password}`，service 固定 "heimdall.git"）
- 新增 `DELETE /api/git/credentials/stored/:account`：删除指定凭证
- 所有新增端点遵循现有 CSRF + Host 校验

### 6. 前端凭证管理 UI

- 在设置页面增加凭证管理面板：列出已存储的凭证条目（host、用户名）、删除条目按钮
- 认证失败时弹窗提示"凭证可能已过期"，提供"重新输入"入口（用户名+密码 HTTPS 或 passphrase SSH），勾选"记住密码"

# 非目标

- 不实现 KeePass 跨平台兜底实现（Heimdall 直接用 OS keychain，无需 KeePass）
- 不实现 GPG 签名密码缓存（超出 3.1.5 范围）
- 不实现 sudo 密码缓存（`SUDO_ASKPASS`，非 Git 场景）
- 不实现远程凭证存储（`ProviderType.REMOTE`，Heimdall 仅本地）
- 不实现凭证主密码加密（OS keychain 本身提供加密，无需额外主密码层）
- 不实现 git credential.helper 配置自动写入（用户自行配置 git credential.helper 仍然可用，Heimdall 不强制覆盖；若检测到已有 credential.helper，凭证管理 UI 中提示用户系统 helper 已生效）
- 不实现 IJent 集成（远程/沙箱环境凭证，超出本地范围）
- 不重构现有 git.rs 的进程执行框架（仅修改环境变量注入策略）
- 不实现 SSH_ASKPASS 自动回调（Windows OpenSSH 兼容性不可靠，SSH passphrase 仅支持手动输入+缓存命中）
- 不实现 ASKPASS 实时弹窗（current_thread 单线程模式下阻塞主服务，改为两阶段流程：ASKPASS 读 keychain 未命中→git 失败→前端弹窗→存 keychain→重试）

# 验收示例

1. **A1：OS keychain 存取凭证**——Given Heimdall 在 Windows 上运行，When 后端调用 `CredentialStore::set("heimdall.git", "https://alice@github.com", "alice", "token123")`，Then 调用 `CredentialStore::get("heimdall.git", "https://alice@github.com")` 返回 `Some(("alice", "token123"))`，且调用 `CredentialStore::delete("heimdall.git", "https://alice@github.com")` 后再 get 返回 `None`。

2. **A2：跨平台 keychain 后端选择**——Given Heimdall 在不同 OS 上运行，When 后端初始化 `CredentialStore`，Then 使用 `keyring` crate 自动选择平台后端（Windows CredRead/CredWrite、macOS Security framework、Linux Secret Service），且 keyring 不可用时降级到内存缓存并日志警告。

3. **A3：HTTPS 首次认证——两阶段流程**——Given 用户 push 到 HTTPS 远程且 keychain 无已存凭证，When git 遇到 401 并调用 `GIT_ASKPASS`，Then ASKPASS 子进程读 keychain 未命中并 exit 1，git push 失败，前端显示"认证失败"提示并提供"输入凭证"入口，用户输入用户名+密码并勾选"记住密码"后凭证存入 keychain，用户重新 push 时 ASKPASS 读 keychain 命中并输出密码到 stdout，git push 成功。

4. **A4：HTTPS 已存凭证命中**——Given 用户之前已存储 HTTPS 凭证（account=`https://alice@github.com`），When 用户再次 push 到同一远程，Then git 回调 ASKPASS 时 ASKPASS 子进程从 keychain 命中凭证并输出密码到 stdout，不弹窗，push 成功。

5. **A5：SSH passphrase 手动输入缓存**——Given 用户有带 passphrase 的 SSH key，When 用户在前端凭证管理面板输入 passphrase 并存储，Then passphrase 存入 keychain（account=`ssh:key:<sha256(key_path)[..16]>`），且凭证管理面板显示该条目。

6. **A6：SSH passphrase 缓存查看**——Given 用户之前已缓存 SSH passphrase，When 用户在凭证管理面板查看该条目，Then 显示条目存在（含 key 路径标识，不显示 passphrase 明文），用户可复制 passphrase 到剪贴板。

7. **A7：凭证管理 API**——Given 用户已存储若干凭证，When 前端调用 `GET /api/git/credentials/stored`，Then 返回已存储凭证条目列表（含 service、account、username，不含密码明文）；When 前端调用 `DELETE /api/git/credentials/stored/:account`，Then 对应凭证从 keychain 删除。

8. **A8：现有凭证检测 API 不变**——Given 现有 `GET /api/git/credentials` 端点，When 前端调用，Then 返回与当前 MVP 相同的 `CredentialStatus` 结构（ssh_keys、ssh_agent、credential_helper、configured），向后兼容。

9. **A9：多账号凭证隔离**——Given keychain 中已存 alice@github.com 和 bob@github.com 的凭证（account 分别为 `https://alice@github.com` 和 `https://bob@github.com`），When 执行 git fetch 到 `https://alice@github.com/alice/repo.git`，Then ASKPASS 回调命中 alice 的凭证，不返回 bob 的凭证；When 执行 git fetch 到 `https://bob@github.com/bob/repo.git`，Then 命中 bob 的凭证。

10. **A10：多 Git 平台凭证隔离**——Given keychain 中分别存有 github.com、gitee.com、gitlab.company.com 三平台凭证，When 分别执行三平台的 git fetch，Then 各平台命中各自凭证，互不干扰，且凭证管理 API 列出三条凭证。

11. **A11：凭证过期更新**——Given keychain 中存有过期 PAT，When git fetch 收到 401 Authentication failed，Then 前端显示"认证失败，凭证可能已过期"提示并提供"重新输入"入口，用户重新输入后旧凭证被覆盖，重新 fetch 成功。

12. **A12：keyring 不可用降级**——Given Heimdall 在无 keychain 环境运行（如无 D-Bus 的 Linux 服务器），When 后端初始化 `CredentialStore`，Then keyring crate 返回错误，降级到内存缓存并日志警告，凭证存储在进程生命周期内有效，重启后丢失。

# 约束与不变量

- 单线程 Tokio（`current_thread`）——凭证存储操作不得引入多线程，ASKPASS 回调不得阻塞主服务
- ASKPASS 子进程直接读 keychain（不经 HTTP 回调），消除单线程阻塞、端口传递、CSRF 豁免和 token 安全问题
- Windows GUI 子系统：ASKPASS 回调进程必须设置 `CREATE_NO_WINDOW`，不弹控制台窗口
- 安全不变量：密码明文仅在内存中短暂存在，写入 keychain 后立即清零内存；API 响应不返回密码明文；ASKPASS 子进程输出密码到 stdout 后立即 exit
- `GIT_TERMINAL_PROMPT=0` 保持设置（git 检测到 GIT_ASKPASS 设置后仍会调用它）
- `GIT_SSH_COMMAND` 保持 `BatchMode=yes`（禁止 ssh 终端交互），SSH passphrase 缓存为手动输入+查看模式
- 所有新增 API 端点遵循现有 CSRF + Host 校验（ASKPASS 子进程不经 HTTP，无需 CSRF 豁免）
- keyring crate 按平台条件依赖，验证 release 二进制体积增量可接受

# 决策

- **D1：ASKPASS 实现方式**——使用 Heimdall 自身二进制作为 ASKPASS 程序（复用现有 `_heimdall-seq-editor` 内部子命令模式），通过内部子命令 `_heimdall-askpass` 处理回调。子进程直接通过 keyring crate 读取 keychain，不经 HTTP 回调。理由：零外部依赖，与现有 rebase editor 注入模式一致，消除单线程阻塞和端口传递问题。
- **D2：keychain 后端选择**——引入 `keyring` crate（跨平台 Rust 绑定，封装 Windows CredRead/CredWrite、macOS Security framework、Linux Secret Service）。理由：`cmdkey` 命令行工具无法读取已存密码（Windows 安全设计），`keyring` crate 提供统一 API 且支持密码读取，无子进程开销，无命令行解析脆弱性。
- **D3：ASKPASS 通信机制**——ASKPASS 子进程直接通过 keyring crate 读取 keychain（与主服务共享同一 keychain service），不经 HTTP 回调。主服务职责：通过 API 端点收集前端输入的凭证并写入 keychain。理由：消除 HTTP 回调的单线程阻塞（P0）、端口传递缺失（P0）、CSRF 豁免安全漏洞（P1）和 localhost HTTP 明文传输（P1）四重问题。
- **D4：凭证索引方案**——service 固定为 `"heimdall.git"`，HTTPS account 为 `scheme://login@host`（对齐 Rebased 原版 `GitHttpGuiAuthenticator.makeKey(url, login)`），SSH passphrase account 为 `ssh:key:<sha256(key_path)[..16]>`。理由：对齐 Rebased 原版索引方案，支持同 host 多账号（如 alice@github.com 和 bob@github.com 互不覆盖）。
- **D5：不实现 KeePass 兜底**——Heimdall 直接依赖 OS keychain（通过 keyring crate），keyring 不可用时降级到内存缓存并日志警告。理由：Heimdall 目标平台均有原生 keychain，无需 KeePass 复杂性；降级到内存缓存而非崩溃，保证可用性。
- **D6：HTTPS 认证两阶段流程**——首次认证不实时弹窗（避免 current_thread 阻塞），改为：ASKPASS 读 keychain 未命中→git 失败→前端弹窗收集凭证→存 keychain→用户重试→ASKPASS 命中。理由：单线程 Tokio 下实时弹窗等待会阻塞整个主服务，两阶段流程保证主服务不阻塞。
- **D7：SSH passphrase 不依赖 SSH_ASKPASS**——SSH passphrase 缓存为手动输入+查看模式，不依赖 SSH_ASKPASS 自动回调。理由：Windows OpenSSH 对 SSH_ASKPASS 支持不稳定且版本相关，`BatchMode=yes` 与 SSH_ASKPASS 互斥；手动输入+缓存命中模式跨平台一致。
- **D8：凭证过期识别**——git 操作收到 401 时识别 stderr 中 `Authentication failed` 模式，前端提示"凭证可能已过期"并提供重新输入入口，用户重新输入后覆盖旧凭证。理由：Rebased 原版 `GitHttpGuiAuthenticator.forgetPassword()` 在认证失败时删除旧凭证，Heimdall 采用前端提示+手动覆盖的简化方案。

# 待解决问题

（用户已确认修正后的目标、范围、关键决策 D1-D8、验收标准 A1-A12 和非目标，无待解决问题）

# 验证预期

- `cargo test --release`（后端单元测试）：CredentialStore mock 后端 set/get/delete roundtrip + 凭证索引方案（多账号 key 生成）
- `node --check`（前端语法检查）：新增 Vue 组件和 API 函数
- `cargo build --release`（真实编译）：确保 keyring crate 依赖、ASKPASS 子命令和凭证 API 编译通过
- E2E 测试：凭证管理 API CRUD、ASKPASS 读 keychain 命中/未命中流程（mock git 401 场景）
