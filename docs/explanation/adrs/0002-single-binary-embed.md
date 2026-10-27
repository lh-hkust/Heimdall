# ADR-0002：选择 rust-embed 内嵌前端而非独立静态文件

## 状态

Accepted（2026-10-12 项目初始化时确定）

## 上下文

Heimdall 定位为「单文件分发（Single Binary）」——一个 `.exe` 文件即完整应用。前端构建产物（Vue 3 + Element Plus）可有两种分发方式：

1. **内嵌**：`rust-embed` crate 在编译时把 `frontend/dist/` 嵌入到二进制
2. **外置**：二进制 + 静态文件目录（如 `heimdall.exe + assets/`）

## 决策

选择 `rust-embed` 内嵌：

```rust
#[derive(RustEmbed)]
#[folder = "../frontend/dist/"]
struct Assets;
```

## 理由

1. **单文件分发原则**：用户解压即用，不需要额外静态文件目录
2. **简化安装/卸载**：NSIS 安装/卸载只需处理一个 .exe 文件，无需清理 assets/
3. **简化升级**：升级只需替换一个 .exe，旧版本资源自动随卸载清理
4. **避免相对路径问题**：外置静态文件依赖工作目录或绝对路径，桌面应用启动位置不定时易出问题

## 后果

### 正面

- 真正单文件分发，安装/卸载/升级体验流畅
- 静态资源与二进制版本严格一致（同一次编译产物）
- 无运行时文件路径依赖

### 负面

- **二进制体积增大**：前端 dist（gzip 后约 1-2MB）嵌入二进制，实测 5.47MB
- **rust-embed 增量缓存坑**：`cargo build --release` 增量编译可能跳过嵌入（0.51s 跳过 vs 58s 全量），须 `touch src/main.rs` 强制重编译（用户记忆 `experience_rust-embed-incremental-cache-stale-frontend.md`）
- **worktree 缺 dist 编译失败**：worktree 干净 checkout 缺 `frontend/dist/`（被 gitignore），rust-embed 编译失败；须用主仓库（含 dist）实证（用户记忆 `experience_worktree-frontend-dist-rust-embed-use-main-repo.md`）

### 风险缓解

- `scripts/build-dist.sh` + `scripts/build-dist.ps1` 在 `cargo build --release` 前 `touch src/main.rs`（审计 P1-4 已修复）
- worktree 开发时用主仓库编译验证（worktree 仅用于源码编辑）
- 二进制体积上限断言：`scripts/run-verification.sh:38` `BIN_SIZE_LIMIT_BYTES = 8MB`，超限 CI 失败

## 相关 ADR

- ADR-0003：选择 NSIS 而非 MSI 作为 Windows 安装器
