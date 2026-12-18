# AGENTS.md — Heimdall AI Agent 指引

## 项目速览

- **技术栈**：Rust（Axum + tokio `current_thread`）+ Vue 3，单文件分发，仅绑定 localhost。
- **极低内存**：RSS 基线 < 10MB，峰值 < 50MB。新依赖引入前必须评估内存/体积影响。
- **工作流**：Comet Native（`.comet/config.yaml` 勿删改 `schema`）。
- **当前版本**：`0.3.0`（SemVer；发布流程见 [docs/how-to/releasing.md](docs/how-to/releasing.md)）。
- **文档架构**：Diátaxis 四象限，详见 [docs/README.md](docs/README.md)。

## 命令速查

```bash
# 构建
cargo build --release --manifest-path backend/Cargo.toml
cd frontend && npm ci && npm run build

# 发行构建（便携版 + NSIS）
bash scripts/build-dist.sh

# 提交前门禁（退出码非 0 不得提交）
node scripts/agent-preflight.mjs          # 快速（<60s）
node scripts/agent-preflight.mjs --full   # 含 clippy + cargo 告警棘轮

# 全量验证
bash scripts/run-verification.sh
```

> 门禁详情见 [`docs/how-to/delivery-gates.md`](docs/how-to/delivery-gates.md)。

## Worktree 与分支

- **分支命名**：`<type>/<kebab-case-description>`（英文，禁止日期/序号/中文）
- **Worktree 路径**：统一放在 `.worktrees/<name>` 下，命名取分支名去掉 type 前缀
- **合并后必须清理**：`git worktree remove` + 删分支 + 清 `backend/target/`（可达数 GB）
- **完整规范**：见 [`CONTRIBUTING.md`](CONTRIBUTING.md)「分支与 Worktree 规范」

## 提交规范

- 格式：Conventional Commits — `<type>(<scope>): <subject>`
- **语言：英文**（subject 用英文，与工具链兼容）
- 示例：`fix(backend): fix stale cache causing refresh failure`
- **简洁**：subject 一行说明，body 不超 3 行，不含审计编号
- **只在版本发布时打 tag**，禁止非发布场景打自定义标签
- 激活本地钩子：`git config core.hooksPath githooks`
- 完整规范见 [`CONTRIBUTING.md`](CONTRIBUTING.md)「提交规范」

## 端口约定

- 测试端口固定 `HEIMDALL_PORT=2652`（全部 E2E 套件统一）
- 后端二进制：`backend/target/release/heimdall`
- 单跑：`cd frontend && HEIMDALL_PORT=2652 node tests/<file>.mjs`

## do-not-commit

`backend/target/` · `frontend/node_modules/` · `frontend/dist/` · `.worktrees/` · `.cac/` · `*.log` · 内部镜像 URL · 调试残留（`debug*.tmp.mjs`）

> 完整清单见 `.gitignore`；提交前 `git status` 复核。

## 文档索引（Diátaxis）

| 需要什么 | 去哪里找 |
|----------|----------|
| 验证原则与 E2E 通过判据 | [docs/how-to/verification-principles.md](docs/how-to/verification-principles.md) |
| 交付门禁详情 | [docs/how-to/delivery-gates.md](docs/how-to/delivery-gates.md) |
| 测试编写规范 | [docs/how-to/testing-guidelines.md](docs/how-to/testing-guidelines.md) |
| 同类模式扩散排查 | [docs/how-to/same-pattern-sweep.md](docs/how-to/same-pattern-sweep.md) |
| API 端点 / 配置项 | [docs/reference/](docs/reference/) |
| 设计哲学与 ADR | [docs/explanation/](docs/explanation/) |
| 分支 / Worktree / PR 流程 | [CONTRIBUTING.md](CONTRIBUTING.md) |
| 发布流程 | [docs/how-to/releasing.md](docs/how-to/releasing.md) |

## 本地代理

- 本机代理拦截 `127.0.0.1` 回环访问，一律用 `localhost`（如 `http://localhost:2652`）。
- 浏览器/测试附加 `--no-proxy-server` 避免代理拦截。

<comet-ambient-resume>
<!-- Managed by Comet. Edits inside this block may be replaced by comet init/update. -->
<!-- Contract: comet.resume_probe.v2 -->

## Comet Ambient Resume

In this repository, before starting work that may need code changes or investigation, pass the current user request to the read-only probe when a Comet workflow may already be active: `comet resume-probe . --stdin --json`.

- If the user explicitly invokes any Comet Skill through the host (for example, `@comet`, `/comet`, `@comet-native`, or `/comet-hotfix`), that explicit invocation takes precedence over this resume protocol; do not run the resume probe, and enter the invoked Skill directly.
- If the user explicitly invokes a non-Comet skill or slash command through the host, the task intent is already explicit in that invocation: do not run the resume probe, and execute the invoked skill directly.
- If you are already inside a Comet flow (including while waiting for the user to answer a question you asked in that flow), do not run the resume probe; treat replies such as option picks as continuation of the current change and proceed directly with the chosen option.
- Trust only the returned `workflow`, `skill`, and `entrySource`; project configuration or the no-config compatibility fallback alone selects them. Do not scan or switch to the other workflow.
- If the probe returns `auto_resume`, briefly state the selected active change and enter the permanent entry in `nextCommand`. Do not treat a state command as the resume entry or advance it blindly.
- If the probe returns `ask_user`, ask one short question and wait.
- If the current request did not explicitly invoke a Comet Skill and the probe returns `out_of_scope` or `none`, do not enter the Comet workflow.
- An `out_of_scope` or `none` result only means do not enter the Comet workflow for this new request; it never pauses or exits a Comet flow that is already in progress.
- If configuration or state is invalid and `nextCommand` is absent, stop and report the reason; do not guess another workflow.
- Never attach unrelated work merely because an active change exists. The Native entry inspects uncommitted work; the probe does not attribute it automatically.
</comet-ambient-resume>
