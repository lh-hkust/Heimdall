# Heimdall 配置参考

> **审计 P1-3（01-Audit）：从 `backend/src/config/mod.rs` 提取所有配置项作为 Reference。**
> 配置源单一源是 `backend/src/config/mod.rs` 的 `AppConfig` struct；本文档为人类提供的参考。

## 配置文件

### 路径

| 平台 | 路径 |
| --- | --- |
| Windows | `%USERPROFILE%\.heimdall\config.toml` |
| Linux / macOS | `~/.heimdall/config.toml` |

可通过 `HEIMDALL_CONFIG_PATH` 环境变量覆盖（主要用于集成测试隔离）。

### 格式

TOML 格式，`#[serde(deny_unknown_fields, default)]`：拼错字段名时解析报错（不静默忽略用默认值），缺失字段时回退默认值。

```toml
# 端口配置
port = 2652

# API 路由前缀
api_prefix = "/api"

# 最大请求体大小（字节）
max_body_size = 1048576  # 1 MiB

# 最近项目列表最大长度
max_recent_projects = 20

# 是否启用文件索引（trigram 全文索引）
# false：跳过 trigram 全量扫描，但 VFS 初始刷新仍执行
# true：启用全文搜索 + 增量更新
indexing = true
```

### 字段说明

| 字段 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `port` | u16 | `2652` | HTTP 服务监听端口。`port = 0` 绑定 OS 随机端口 |
| `api_prefix` | string | `"/api"` | API 路由前缀 |
| `max_body_size` | usize | `1048576` (1 MiB) | 请求体最大字节数 |
| `max_recent_projects` | usize | `20` | 最近项目列表最大长度 |
| `indexing` | bool | `true` | 是否启用文件索引（trigram 全文搜索） |

## 环境变量

### 启动相关

| 变量 | 用途 | 默认 |
| --- | --- | --- |
| `HEIMDALL_PORT` | HTTP 服务端口（覆盖 config.toml 的 port） | 2652 |
| `HEIMDALL_CONFIG_PATH` | 配置文件路径覆盖（集成测试隔离） | `~/.heimdall/config.toml` |
| `HEIMDALL_TEST` | 测试模式标记（跳过托盘 + 跳过自动打开浏览器） | unset |
| `RUST_LOG` | tracing 日志级别（如 `heimdall=debug`） | `info` |

### 网络 / 代理

| 变量 | 用途 | 默认 |
| --- | --- | --- |
| `NO_PROXY` | 不走代理的主机列表（推荐 `localhost,127.0.0.1`） | unset |
| `no_proxy` | 同上（小写，部分工具读小写） | unset |
| `GIT_CONFIG_NOSYSTEM` | 禁用 git 系统级配置（防 credential.helper 弹窗冲突） | unset |

## CLI 参数

| 参数 | 用途 | 平台 |
| --- | --- | --- |
| `--show-console` | 临时创建控制台窗口查看实时日志（release 桌面模式默认无控制台） | Windows |
| `--no-browser` | 启动时不自动打开浏览器 | 全平台 |

## 配置优先级

从高到低：

1. CLI 参数（`--show-console` / `--no-browser`）
2. 环境变量（`HEIMDALL_PORT` / `HEIMDALL_CONFIG_PATH` / `RUST_LOG`）
3. 配置文件 `~/.heimdall/config.toml`
4. 代码内默认值（`DEFAULT_PORT` / `DEFAULT_API_PREFIX` 等）

## 程序数据目录

`~/.heimdall/`（与 `config.toml` 同目录）：

| 路径 | 用途 |
| --- | --- |
| `config.toml` | 配置文件 |
| `projects.json` | 最近项目列表 |
| `credentials.json` | 凭证索引（不含密码，密码存 keyring） |
| `settings.json` | 用户设置（视图状态等） |
| `logs/` | 日志目录（按天滚动，保留 7 天，待 Phase A 日志框架引入后启用） |

## 单例互斥

- Windows：`Local\HeimdallSingleInstance` named mutex
- 单例探测窗口：`2652..=2699`（48 个端口）
- 端口回退策略：递增探测（保留可预测性），48 个端口全占用才回退 OS 随机端口
- 详见 `docs/explanation/design-principles.md` 「端口递增探测」章节
