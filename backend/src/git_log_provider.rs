//! 3.4.2 Git Log 集成——GitLogProvider（VcsLogProvider trait 生产实现）
//!
//! `GitLogProvider` 实现 `VcsLogProvider` trait（`backend/src/vcslog/api/provider.rs`），
//! 调用 `GitCommandRunnerExt::log_stream` 流式获取 commits，通过 `GitRepositoryManager::find_repo_by_id`
//! 获取 `GitRepository`（`current_head`/`current_branch`/`root`）。
//!
//! # 6 组件协作（D1 决策）
//!
//! - `GitLogProvider`：VcsLogProvider trait 实现，协调 5 个子组件
//! - `GitLogParser`：解析 log_stream 产出的 LogCommitEntry → TimedVcsCommit + VcsCommitMetadata
//! - `GitRefManager`：for-each-ref 加载 + ref 查询
//! - `GitLogIndexer`：全量 hash 流式加载 + 内存缓存（D4 决策）
//! - `GitLogDiffHandler`：复用 DiffManager 生成 commit Diff（D7+D8 决策）
//! - `GitCommitSignatureLoader`：异步加载 GPG 签名状态（D5 决策）
//!
//! # 关键设计（D5）
//!
//! - `GitLogProvider` 持 `Arc<GitRepositoryManager>` + `Arc<GitExecutor>` + 5 个子组件的 Arc 引用
//! - `read_recent_commits` 调 `manager.find_repo_by_id(repo_id)` 获取 `GitRepository`
//! - 调 `runner.log_stream(repo.root, page, per_page)` 流式收集 commits（trait 方法，通过 `use GitCommandRunnerExt as _` 启用）
//! - `get_current_branch` 通过 `GitRepository.current_branch` 返回（detached 时 None）
//! - `get_current_user` 调 `runner.run_utf8`（`GitExecutor` 固有方法，不经 trait），故 `runner` 用具体类型而非 trait 对象
//!
//! # P0 约束
//!
//! - **持锁 await 子进程禁止**：`read_recent_commits` 须在调 `log_stream` 前 `drop(repo_guard)`
//! - **所有 spawn 路径设 `CREATE_NO_WINDOW`**（Windows）
//! - **log_stream 30s 超时 + CancellationToken**：用 `tokio::time::timeout` 包裹
//! - **空仓库返回空 Vec（非 error）**：识别 stderr "does not have any commits yet"
//! - **timestamp 改用 `entry.commit_time`（epoch 秒）**，非 0 占位
//! - **`read_metadata` / `read_full_details` 必须实现**（调 `git log --no-walk --format=...` 按 hash 列表查询）
//! - **`supports_indexing()` 覆盖为 `true`**

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use async_trait::async_trait;
use futures::StreamExt;

use crate::error::{AppError, AppResult};
use crate::process::GitExecutor;
use git_cmd::{GitCommandRunnerExt as _, LogCommitEntry, LogStreamError, LogStreamErrorKind};
use crate::vcslog::api::provider::{
    DetailedLogData, LogDataRequirements, RefsLoadingPolicy, VcsLogProvider,
};
use crate::vcslog::api::types::{
    CommitHash, GraphOptions, TimedVcsCommit, VcsCommitMetadata, VcsFullCommitDetails, VcsLogFilter,
    VcsRef, VcsRoot, VcsUser,
};

use crate::git_commit_signature_loader::GitCommitSignatureLoader;
use crate::git_log_diff_handler::GitLogDiffHandler;
use crate::git_log_indexer::GitLogIndexer;
use crate::git_log_parser::{parse_log_records, GitLogParser};
use crate::git_ref_manager::GitRefManager;

/// 单页最大 commit 数（审计 L-01 的显式硬上限契约）。
pub const MAX_PER_PAGE: usize = 1000;

/// `read_metadata` 分批大小（审计 L-02：Windows argv 32767 字符上限的安全边界）。
pub const HASH_CHUNK_SIZE: usize = 150;

/// 签名快照上限（每 repo），避免无限增长。
const MAX_SIGNATURE_SNAPSHOT: usize = 20_000;

/// 最近一次 `log_stream` 解析到的签名状态快照：repo_id → (hash → 状态)。
///
/// 审计 L-10：`VcsLogCommitSummary.signature` 需要行内签名状态。`VcsLogProvider` trait
/// 与 `TimedVcsCommit` 不在本 change 所有权内（无法加字段/方法），因此 provider 在流式解析时
/// 记录快照，`api.rs::vcslog_commits` 按 hash 读取，零额外子进程。
fn signature_snapshot() -> &'static Mutex<HashMap<String, HashMap<String, String>>> {
    static SNAPSHOT: OnceLock<Mutex<HashMap<String, HashMap<String, String>>>> = OnceLock::new();
    SNAPSHOT.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 读取某 repo 某 commit 的签名状态（审计 L-10 接口字段来源）。
pub fn signature_for(repo_id: &str, hash: &str) -> Option<String> {
    let guard = signature_snapshot().lock().ok()?;
    guard.get(repo_id).and_then(|m| m.get(hash)).cloned()
}

/// 用本次请求的解析结果刷新某 repo 的签名快照。
fn record_signature_snapshot(repo_id: &str, entries: &[LogCommitEntry]) {
    let Ok(mut guard) = signature_snapshot().lock() else {
        return;
    };
    let mut map = HashMap::new();
    for entry in entries.iter().take(MAX_SIGNATURE_SNAPSHOT) {
        if let Some(sig) = &entry.signature {
            map.insert(entry.hash.clone(), sig.clone());
        }
    }
    guard.insert(repo_id.to_string(), map);
}

/// metadata 解析失败计数（repo_id → 次数），由 api 层取走并写入响应（审计 L-03）。
fn metadata_failures() -> &'static Mutex<HashMap<String, usize>> {
    static FAILURES: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    FAILURES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn record_metadata_failures(repo_id: &str, count: usize) {
    if count == 0 {
        return;
    }
    if let Ok(mut guard) = metadata_failures().lock() {
        *guard.entry(repo_id.to_string()).or_insert(0) += count;
    }
}

/// 取走某 repo 自上次调用以来的 metadata 解析失败数（审计 L-03：可观测，不静默降级）。
pub fn take_metadata_parse_failures(repo_id: &str) -> usize {
    match metadata_failures().lock() {
        Ok(mut guard) => guard.remove(repo_id).unwrap_or(0),
        Err(_) => 0,
    }
}

/// URL userinfo 脱敏（审计 L-07）：`scheme://user:token@host` → `scheme://***@host`。
///
/// 复用 `git_remote::sanitize_url` 的输出语义，但作用于整段 stderr（可能含前后文）。
pub fn sanitize_git_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find("://") {
        let (head, tail) = rest.split_at(pos + 3);
        out.push_str(head);
        // authority 截止到路径/引号/空白等分隔符
        let end = tail
            .find(|c: char| {
                c == '/'
                    || c == '\''
                    || c == '"'
                    || c == '\\'
                    || c == ')'
                    || c == '>'
                    || c == ','
                    || c == ';'
                    || c.is_whitespace()
            })
            .unwrap_or(tail.len());
        let authority = &tail[..end];
        match authority.rfind('@') {
            Some(at) => {
                out.push_str("***");
                out.push_str(&authority[at..]);
            }
            None => out.push_str(authority),
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// 将流式读取错误映射为 HTTP 错误（审计 L-07）。
///
/// - timeout → 504 `GIT_TIMEOUT`（与 `ProcessExecutor` 一致，不再一律 500）
/// - child-failed → `not_a_git_repo` / `git_error`，message 脱敏、原始 stderr 只进日志 detail
/// - io/parse → 500 `GIT_ERROR`
fn map_log_stream_error(err: LogStreamError) -> AppError {
    let sanitized = sanitize_git_text(err.message());
    match err.kind() {
        LogStreamErrorKind::Timeout => {
            AppError::git_timeout(format!("git log 流式读取超时: {sanitized}"))
        }
        LogStreamErrorKind::ChildFailed => {
            let detail = err.detail().to_string();
            tracing::error!(detail = %detail, "git log 子进程失败（detail 仅入日志）");
            let sanitized_detail = sanitize_git_text(&detail);
            if detail.contains("not a git repository") {
                AppError::not_a_git_repo(format!("路径不是 Git 仓库: {sanitized_detail}"))
            } else {
                AppError::git_error(format!("git log 执行失败: {sanitized_detail}"))
            }
        }
        _ => AppError::git_error(format!("git log 流式读取失败: {sanitized}")),
    }
}

/// 空仓库 / 未知 revision 的 stderr 识别（P0：空仓库返回空 Vec 而非错误）。
fn is_empty_or_missing(stderr: &str) -> bool {
    stderr.contains("does not have any commits yet")
        || stderr.contains("no commits yet")
        || stderr.contains("unknown revision")
        || stderr.contains("bad revision")
}

/// 识别老版本 git 不支持 `--stdin`（用于降级为分批 argv）。
fn looks_like_unsupported_stdin(stderr: &str) -> bool {
    let lower = stderr.to_lowercase();
    (lower.contains("unknown option") || lower.contains("unrecognized option"))
        && (lower.contains("stdin") || lower.contains("--stdin"))
}

/// 分页 → `git log --skip` 计算（审计 L-01，纯函数便于鉴别测试）。
///
/// `page` 从 1 开始（0 视为 1）；`skip = (page-1) * per_page`，饱和到 `u32`。
pub fn page_skip(page: usize, per_page: usize) -> u32 {
    let page = page.max(1);
    page.saturating_sub(1)
        .saturating_mul(per_page)
        .min(u32::MAX as usize) as u32
}

/// 分批 hash（审计 L-02）：Windows `CreateProcessW` 命令行上限 32767 字符，
/// 40 字符 hash + 分隔符约 41 字节 → 每批 150 条约 6KB，安全。
pub fn chunk_hashes<'a>(hashes: &'a [CommitHash], max_per_chunk: usize) -> Vec<Vec<&'a str>> {
    let max = max_per_chunk.max(1);
    hashes
        .chunks(max)
        .map(|chunk| chunk.iter().map(|h| h.as_str()).collect())
        .collect()
}

/// 短名 → `refs/*` 全名（审计 L-08：禁止把用户过滤值原样放到 revision 位置）。
///
/// 优先用已加载 refs 判定类型；未命中时按形态回退：含 `/` → `refs/remotes/`，
/// 否则 `refs/heads/`。已是 `refs/` 全名则校验后原样返回。
pub fn normalize_branch_ref(name: &str, known: &[VcsRef]) -> Option<String> {
    let name = name.trim();
    if name.is_empty() || name.starts_with('-') {
        return None;
    }
    if name.starts_with("refs/") {
        return crate::git_cmd_adapter::validate_commit_ref(name).then(|| name.to_string());
    }
    let full = |r: &VcsRef| {
        let prefix = match r.ref_type {
            crate::vcslog::api::types::VcsRefType::Branch => "refs/heads/",
            crate::vcslog::api::types::VcsRefType::RemoteBranch => "refs/remotes/",
            crate::vcslog::api::types::VcsRefType::Tag => "refs/tags/",
        };
        format!("{prefix}{}", r.name)
    };
    // 本地分支优先，其次远端，最后 tag
    for want in [
        crate::vcslog::api::types::VcsRefType::Branch,
        crate::vcslog::api::types::VcsRefType::RemoteBranch,
        crate::vcslog::api::types::VcsRefType::Tag,
    ] {
        if let Some(r) = known.iter().find(|r| r.name == name && r.ref_type == want) {
            return Some(full(r));
        }
    }
    let prefix = if name.contains('/') {
        "refs/remotes/"
    } else {
        "refs/heads/"
    };
    Some(format!("{prefix}{name}"))
}

/// 构造 `get_commits_matching_filter` 的 argv（审计 L-08，纯函数便于断言）。
///
/// - `--grep=<pattern>` / `--author=<name>` 单 token 形式，避免值被当作选项
/// - branch 已经是 `refs/*` 全名（由 `normalize_branch_ref` 保证），不可能以 `-` 开头
/// - 末尾 `--` 防止路径注入
pub fn build_filter_args(
    filter: &VcsLogFilter,
    max_count: usize,
    resolved_branches: &[String],
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "log".to_string(),
        "--format=%H".to_string(),
        "--no-color".to_string(),
        format!("--max-count={}", max_count),
    ];
    if let Some(text_filter) = &filter.text {
        if !text_filter.pattern.is_empty() {
            args.push(format!("--grep={}", text_filter.pattern));
            if !text_filter.case_sensitive {
                args.push("-i".to_string());
            }
        }
    }
    for author in &filter.author {
        if !author.name.is_empty() {
            args.push(format!("--author={}", author.name));
        }
    }
    if let Some(date_after) = filter.date_after {
        args.push(format!("--since={}", date_after));
    }
    if let Some(date_before) = filter.date_before {
        args.push(format!("--until={}", date_before));
    }
    match filter.parent {
        Some(crate::vcslog::api::types::ParentFilter::Merge) => {
            args.push("--min-parents=2".to_string());
        }
        Some(crate::vcslog::api::types::ParentFilter::NonMerge) => {
            args.push("--max-parents=1".to_string());
        }
        None => {}
    }
    // revision 位置：仅接受已规范化为 refs/* 的值
    for branch in resolved_branches {
        if branch.starts_with("refs/") && !branch.starts_with('-') {
            args.push(branch.clone());
        }
    }
    // 路径分隔符：防止后续任何值被当作路径/选项
    args.push("--".to_string());
    args
}

/// GitLogProvider：VcsLogProvider trait 的生产实现（D5 + D1 决策）。
///
/// 调用 `GitCommandRunnerExt::log_stream` 流式获取 commits（trait 方法，通过 `use GitCommandRunnerExt as _` 启用），
/// 通过 `GitRepositoryManager` 获取 `GitRepository`（`current_head`/`current_branch`/`root`）。
///
/// `runner` 字段为 `Arc<GitExecutor>` 具体类型（非 trait 对象）：`log_stream` 通过 trait 引入启用，
/// `get_current_user` 调 `runner.run_utf8`（`GitExecutor` 固有方法，不在 trait 上）。
///
/// # 6 组件协作（D1 决策）
///
/// 持有 5 个子组件的 Arc 引用：
/// - `parser`：GitLogParser（解析 log_stream 产出）
/// - `ref_manager`：GitRefManager（for-each-ref 加载 + ref 查询）
/// - `indexer`：GitLogIndexer（全量 hash 流式加载 + 内存缓存，D4 决策）
/// - `diff_handler`：GitLogDiffHandler（复用 DiffManager 生成 commit Diff，D7+D8 决策）
/// - `signature_loader`：GitCommitSignatureLoader（异步加载 GPG 签名状态，D5 决策）
pub struct GitLogProvider {
    /// 多仓库管理器（获取 GitRepository）
    manager: Arc<git_repo::GitRepositoryManager>,
    /// 命令执行器（具体类型：log_stream 用 trait 方法，get_current_user 用 run_utf8 固有方法）
    runner: Arc<GitExecutor>,
    /// GitLogParser（解析 log_stream 产出 → TimedVcsCommit + VcsCommitMetadata）
    #[allow(dead_code)]
    parser: Arc<GitLogParser>,
    /// GitRefManager（for-each-ref 加载 + ref 查询）
    ref_manager: Arc<GitRefManager>,
    /// GitLogIndexer（全量 hash 流式加载 + 内存缓存，D4 决策）
    indexer: Arc<GitLogIndexer>,
    /// GitLogDiffHandler（复用 DiffManager 生成 commit Diff，D7+D8 决策）
    #[allow(dead_code)]
    diff_handler: Arc<GitLogDiffHandler>,
    /// GitCommitSignatureLoader（异步加载 GPG 签名状态，D5 决策）
    #[allow(dead_code)]
    signature_loader: Arc<GitCommitSignatureLoader>,
}

impl GitLogProvider {
    /// 创建 GitLogProvider（注入 5 个子组件的 Arc 引用）。
    pub fn new(
        manager: Arc<git_repo::GitRepositoryManager>,
        runner: Arc<GitExecutor>,
        ref_manager: Arc<GitRefManager>,
        indexer: Arc<GitLogIndexer>,
        diff_handler: Arc<GitLogDiffHandler>,
        signature_loader: Arc<GitCommitSignatureLoader>,
    ) -> Self {
        Self {
            manager,
            runner,
            parser: Arc::new(GitLogParser::new()),
            ref_manager,
            indexer,
            diff_handler,
            signature_loader,
        }
    }
}

#[async_trait]
impl VcsLogProvider for GitLogProvider {
    async fn read_recent_commits(
        &self,
        repo_id: VcsRoot,
        requirements: LogDataRequirements,
        refs_policy: RefsLoadingPolicy,
    ) -> AppResult<DetailedLogData> {
        // 通过 repo_id 查找 GitRepository
        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        let current_branch = repo_guard
            .current_branch
            .as_ref()
            .map(|b| b.name.clone());
        // P0 约束：持锁 await 子进程禁止——在调 log_stream/load_all_refs 前 drop(repo_guard)
        drop(repo_guard);

        // 收集 refs：用 GitRefManager::load_all_refs 获取全部 ref（含 Tag/远端 ref），
        // 替代 MVP 仅从 repo_guard.branches 收集（不含 Tag）。
        // refs_policy=LoadAllRefs 时全量加载；FromLoadedCommits 时也加载全部 ref
        // （git for-each-ref 是轻量命令，全量加载开销可接受）。
        let _ = &refs_policy; // 当前两种 policy 都全量加载，policy 仅用于上游框架增量对齐
        let refs: Vec<VcsRef> = match self.ref_manager.load_all_refs(&root, &repo_id).await {
            Ok(r) => r,
            Err(e) => {
                // load_all_refs 失败时降级为空 refs（不阻塞 commits 返回）
                tracing::warn!("load_all_refs 失败，降级为空 refs: {:?}", e);
                Vec::new()
            }
        };

        // 审计 L-01：分页真正透传——page 来自 LogDataRequirements，per_page = count（显式上限 1000）。
        // provider 只取当前页 + 1 条探测记录（has_more 由 api 侧按 per_page+1 语义计算）。
        let per_page = if requirements.read_recent_commits_count > 0 {
            requirements.read_recent_commits_count.min(MAX_PER_PAGE) as u32
        } else {
            100
        };
        let page = requirements.page.max(1);
        let skip = page_skip(page, per_page as usize);
        let fetch = per_page.saturating_add(1);

        // 审计 L-05：read_all_hashes 为显式 non-goal（A18 blocked），不再静默吞参数。
        if requirements.read_all_hashes {
            tracing::warn!(
                repo = %repo_id.as_str(),
                "read_all_hashes=1 已收到，但全量 hash 索引为 non-goal（A18 blocked）；本次请求不执行后台索引"
            );
        }

        // 流式读取 git log，收集 entries（签名快照需要）与 Vec<TimedVcsCommit>
        let mut entries: Vec<LogCommitEntry> = Vec::new();
        let mut stream = self.runner.log_stream(&root, skip, fetch);
        while let Some(item) = stream.next().await {
            match item {
                Ok(entry) => entries.push(entry),
                // 审计 G-02/L-07：单条坏记录已在 adapter 内 warn+跳过；此处只处理流级错误，
                // 并按类别映射 504/500（原实现一律 500 GIT_ERROR）。
                Err(e) => return Err(map_log_stream_error(e)),
            }
        }
        // 审计 L-10：记录签名快照供 api 行内签名字段读取（零额外子进程）
        record_signature_snapshot(repo_id.as_str(), &entries);
        let commits: Vec<TimedVcsCommit> = entries
            .iter()
            .map(GitLogParser::to_timed_commit)
            .collect();

        Ok(DetailedLogData {
            commits,
            refs,
            current_branch,
        })
    }

    async fn read_all_hashes(
        &self,
        repo_id: VcsRoot,
        consumer: Box<dyn FnMut(CommitHash) + Send + Sync>,
    ) -> AppResult<()> {
        // 委托 GitLogIndexer（D4 决策：仅内存缓存，非持久化）
        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        // P0 约束：持锁 await 子进程禁止
        drop(repo_guard);

        self.indexer.read_all_hashes(&root, consumer).await
    }

    async fn read_metadata(
        &self,
        repo_id: VcsRoot,
        hashes: &[CommitHash],
    ) -> AppResult<Vec<VcsCommitMetadata>> {
        // D2 决策：read_metadata 必须实现——调 git log --no-walk --format=... 按 hash 列表查询
        // 否则 timestamp 修复对 UI 不可见（UI 渲染 author_time/commit_time 来自 read_metadata），且 filter 链断
        if hashes.is_empty() {
            return Ok(Vec::new());
        }

        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        // P0 约束：持锁 await 子进程禁止
        drop(repo_guard);

        // 审计 L-02：read_metadata 改为 `git log --no-walk=unsorted --stdin`（一次进程），
        // 彻底规避 Windows `CreateProcessW` 32767 字符 argv 上限（原实现把最多 1000 个 hash
        // 拼进一条 argv，约 800 条即失败）。stdin 不可用的老 git 降级为分批 argv（每批 ≤150）。
        //
        // 审计 L-04：解析统一走 `git_log_parser::parse_log_records`（与 adapter 同一解析器），
        // 不再维护第二份 11 字段解析；转换走 `GitLogParser::to_metadata`（author_time 取 %at）。
        let mut parse_failures = 0usize;
        // 只把形态合法的完整 hash 送进 stdin（避免单个坏 hash 让整批 `bad object` 失败）
        let valid_hashes: Vec<&str> = hashes
            .iter()
            .map(|h| h.as_str())
            .filter(|h| matches!(h.len(), 40 | 64) && h.chars().all(|c| c.is_ascii_hexdigit()))
            .collect();
        if valid_hashes.len() < hashes.len() {
            let skipped = hashes.len() - valid_hashes.len();
            parse_failures += skipped;
            tracing::warn!(skipped, "read_metadata：跳过形态非法的 hash（非 40/64 hex）");
        }
        if valid_hashes.is_empty() {
            record_metadata_failures(repo_id.as_str(), parse_failures);
            return Ok(Vec::new());
        }

        let stdin_payload = valid_hashes.join("\n");
        let stdin_args = [
            "log",
            "--no-walk=unsorted",
            "--stdin",
            git_cmd::LOG_STREAM_FORMAT,
            "--no-color",
            "-z",
        ];
        let mut metadata_list: Vec<VcsCommitMetadata> = Vec::new();
        let mut need_chunked_fallback = false;

        match self
            .runner
            .run_utf8_with_stdin(&root, &stdin_args, stdin_payload.as_bytes(), false)
            .await
        {
            Ok(out) if out.success => {
                let (entries, failures) = parse_log_records(&out.stdout);
                parse_failures += failures;
                metadata_list.extend(
                    entries
                        .iter()
                        .map(|entry| GitLogParser::to_metadata(entry, &repo_id)),
                );
            }
            Ok(out) if is_empty_or_missing(&out.stderr) => {
                record_metadata_failures(repo_id.as_str(), parse_failures);
                return Ok(Vec::new());
            }
            Ok(out) if looks_like_unsupported_stdin(&out.stderr) => {
                tracing::warn!(
                    stderr = %sanitize_git_text(&out.stderr),
                    "git log --stdin 不可用，降级为分批 argv 查询"
                );
                need_chunked_fallback = true;
            }
            Ok(out) => return Err(crate::git::classify_git_error(&out)),
            Err(e) => return Err(e),
        }

        if need_chunked_fallback {
            for chunk in chunk_hashes(hashes, HASH_CHUNK_SIZE) {
                let valid_chunk: Vec<&str> = chunk
                    .into_iter()
                    .filter(|h| {
                        matches!(h.len(), 40 | 64) && h.chars().all(|c| c.is_ascii_hexdigit())
                    })
                    .collect();
                if valid_chunk.is_empty() {
                    continue;
                }
                let mut args: Vec<&str> = vec![
                    "log",
                    "--no-walk",
                    git_cmd::LOG_STREAM_FORMAT,
                    "--no-color",
                    "-z",
                ];
                args.extend(valid_chunk.iter().copied());
                let out = self.runner.run_utf8(&root, &args, false).await?;
                if !out.success {
                    if is_empty_or_missing(&out.stderr) {
                        continue;
                    }
                    tracing::warn!(
                        stderr = %sanitize_git_text(&out.stderr),
                        chunk_len = valid_chunk.len(),
                        "read_metadata 分批查询失败，本批跳过（不静默）"
                    );
                    parse_failures += valid_chunk.len();
                    continue;
                }
                let (entries, failures) = parse_log_records(&out.stdout);
                parse_failures += failures;
                metadata_list.extend(
                    entries
                        .iter()
                        .map(|entry| GitLogParser::to_metadata(entry, &repo_id)),
                );
            }
        }

        if parse_failures > 0 {
            // 审计 L-03：不再静默 continue，warn + 计数（api 层取走写入响应）
            tracing::warn!(
                repo = %repo_id.as_str(),
                failures = parse_failures,
                "read_metadata 有记录解析/查询失败（已跳过并计数）"
            );
            record_metadata_failures(repo_id.as_str(), parse_failures);
        }

        Ok(metadata_list)
    }

    async fn read_full_details(
        &self,
        repo_id: VcsRoot,
        hashes: &[CommitHash],
    ) -> AppResult<Vec<VcsFullCommitDetails>> {
        // read_metadata 基础上加 git show --name-status 获取 changes
        if hashes.is_empty() {
            return Ok(Vec::new());
        }

        let metadata_list = self.read_metadata(repo_id.clone(), hashes).await?;

        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        // P0 约束：持锁 await 子进程禁止
        drop(repo_guard);

        let mut details_list = Vec::new();
        for metadata in metadata_list {
            let hash = metadata.short.commit.id.as_str().to_string();
            // 用 git show --name-status 获取 changes
            let out = self
                .runner
                .run_utf8(&root, &["show", "--name-status", "--no-color", &hash], false)
                .await?;
            let changes = if out.success {
                parse_name_status(&out.stdout)
            } else {
                Vec::new()
            };
            details_list.push(VcsFullCommitDetails {
                metadata,
                changes,
            });
        }
        Ok(details_list)
    }

    async fn get_commits_matching_filter(
        &self,
        repo_id: VcsRoot,
        filter: VcsLogFilter,
        _graph_options: GraphOptions,
        max_count: usize,
    ) -> AppResult<Vec<CommitHash>> {
        // filter 下推用 git log --grep=... --author=...（git 原生过滤，非内存过滤）
        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        // P0 约束：持锁 await 子进程禁止
        drop(repo_guard);

        // 审计 L-08：branch 过滤值统一改写为 refs/* 全名后再传，绝不把用户值原样放到
        // revision/选项位置；--grep/--author 用单 token 形式；末尾 `--` 防路径注入。
        let known_refs = match self.ref_manager.load_all_refs(&root, &repo_id).await {
            Ok(refs) => refs,
            Err(e) => {
                tracing::warn!("filter 解析 refs 失败，降级按形态规范化: {e:?}");
                Vec::new()
            }
        };
        let mut resolved_branches: Vec<String> = Vec::new();
        for branch in &filter.branch {
            match normalize_branch_ref(branch, &known_refs) {
                Some(full) => resolved_branches.push(full),
                None => tracing::warn!(branch = %branch, "非法 branch 过滤值，已忽略"),
            }
        }
        let args = build_filter_args(&filter, max_count, &resolved_branches);
        let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let out = self.runner.run_utf8(&root, &arg_refs, false).await?;
        // 审计 R2-04：截断输出不能当完整 metadata 解析（会静默丢 commit）。
        if out.stdout_truncated {
            return Err(AppError::payload_too_large(
                "git log --no-walk 输出超过 32MB 上限，已截断，无法可靠解析",
            ));
        }
        // P0 约束：空仓库返回空 Vec（非 error）
        if !out.success {
            if is_empty_or_missing(&out.stderr) {
                return Ok(Vec::new());
            }
            return Err(crate::git::classify_git_error(&out));
        }

        let hashes: Vec<CommitHash> = out
            .stdout
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| CommitHash(l.trim().to_string()))
            .collect();
        Ok(hashes)
    }

    async fn get_current_user(&self, repo_id: VcsRoot) -> AppResult<Option<VcsUser>> {
        // 通过 GitRepository 获取当前用户（git config user.name + user.email）
        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        drop(repo_guard);

        // 调用 git config user.name + user.email
        let name_out = self
            .runner
            .run_utf8(&root, &["config", "user.name"], false)
            .await?;
        let email_out = self
            .runner
            .run_utf8(&root, &["config", "user.email"], false)
            .await?;
        let name = name_out.stdout.trim().to_string();
        let email = email_out.stdout.trim().to_string();
        if name.is_empty() && email.is_empty() {
            Ok(None)
        } else {
            Ok(Some(VcsUser { name, email }))
        }
    }

    async fn get_current_branch(&self, repo_id: VcsRoot) -> AppResult<Option<String>> {
        // 通过 GitRepository.current_branch 返回（detached 时 None）
        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        Ok(repo_guard
            .current_branch
            .as_ref()
            .map(|b| b.name.clone()))
    }

    async fn get_containing_branches(
        &self,
        repo_id: VcsRoot,
        hash: CommitHash,
    ) -> AppResult<Vec<VcsRef>> {
        // 委托 GitRefManager
        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        // P0 约束：持锁 await 子进程禁止
        drop(repo_guard);

        self.ref_manager
            .get_containing_branches(&root, &repo_id, &hash)
            .await
    }

    async fn resolve_reference(
        &self,
        ref_name: &str,
        repo_id: VcsRoot,
    ) -> AppResult<Option<CommitHash>> {
        // 委托 GitRefManager
        let repo_arc = self
            .manager
            .find_repo_by_id(repo_id.as_str())
            .ok_or_else(|| AppError::not_found("repo_id 不存在或未注册"))?;
        let (_project_id, repo_mutex) = repo_arc;
        let repo_guard = repo_mutex.lock().await;
        let root = repo_guard.root.clone();
        // P0 约束：持锁 await 子进程禁止
        drop(repo_guard);

        self.ref_manager
            .resolve_reference(&root, &repo_id, ref_name)
            .await
    }

    async fn is_full_hash(&self, _repo_id: VcsRoot, hash: &str) -> AppResult<bool> {
        // B9 修复：SHA-1 40 位或 SHA-256 64 位，且全部为 hex 字符
        // 原仅检查长度，短 hash 或非 hex 字符串（如 40 个 'x'）误判为完整 hash
        Ok(matches!(hash.len(), 40 | 64) && hash.chars().all(|c| c.is_ascii_hexdigit()))
    }

    async fn subscribe_to_root_refresh_events(
        &self,
        _repo_ids: Vec<VcsRoot>,
        _refresher: Box<dyn crate::vcslog::api::provider::VcsLogRefresher + Send>,
    ) -> AppResult<()> {
        // D3 决策：订阅 VFS sink（监听 .git/refs 变化触发 ref 重新加载）
        // 完整 VFS sink 注册留给前端接线 subagent（避免此处引入 vfs 依赖循环）
        // 本 change 仅提供接口契约，实际 sink 注册在 AppState 构造时完成
        Ok(())
    }

    // ---- 属性查询（同步，使用默认实现）----

    /// D4 决策：GitLogIndexer 已实现，supports_indexing 返回 true
    fn supports_indexing(&self) -> bool {
        true
    }
}

/// 解析 `git show --name-status` 输出为 `Vec<VcsChange>`。
///
/// 输出格式（commit 信息后跟变更文件列表）：
/// ```text
/// commit <hash>
/// Author: ...
/// Date: ...
///
///     commit message
///
/// M\tfile1
/// A\tfile2
/// D\tfile3
/// R100\told\tnew
/// ```
fn parse_name_status(stdout: &str) -> Vec<crate::vcslog::api::types::VcsChange> {
    use crate::vcslog::api::types::{VcsChange, VcsChangeType};

    let mut changes = Vec::new();
    let mut in_diff_section = false;

    for line in stdout.lines() {
        // 跳过 commit message 部分，直到遇到 name-status 行
        // name-status 行格式：M\tfile / A\tfile / D\tfile / R100\told\tnew
        if line.starts_with("commit ") || line.starts_with("Author:") || line.starts_with("Date:")
            || line.starts_with("Merge:")
        {
            continue;
        }
        if line.starts_with("    ") {
            // commit message 行（缩进 4 空格）
            continue;
        }
        if line.is_empty() {
            in_diff_section = true;
            continue;
        }
        if !in_diff_section {
            continue;
        }
        // name-status 行
        let parts: Vec<&str> = line.splitn(3, '\t').collect();
        if parts.is_empty() {
            continue;
        }
        let status = parts[0];
        // 解析变更类型
        let change_type = if status.starts_with('M') {
            VcsChangeType::Modified
        } else if status.starts_with('A') {
            VcsChangeType::Added
        } else if status.starts_with('D') {
            VcsChangeType::Deleted
        } else if status.starts_with('R') {
            VcsChangeType::Renamed
        } else {
            continue;
        };
        let path = if parts.len() >= 3 {
            // rename: R100\told\tnew → new path
            parts[2].to_string()
        } else if parts.len() == 2 {
            parts[1].to_string()
        } else {
            continue;
        };
        let old_path = if status.starts_with('R') && parts.len() >= 3 {
            Some(parts[1].to_string())
        } else {
            None
        };
        changes.push(VcsChange {
            path,
            old_path,
            change_type,
            is_binary: false,
        });
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::GitExecutor;

    fn make_provider() -> GitLogProvider {
        let manager = Arc::new(git_repo::GitRepositoryManager::new());
        let runner = Arc::new(GitExecutor::new());
        let ref_manager = Arc::new(GitRefManager::new(runner.clone()));
        let indexer = Arc::new(GitLogIndexer::new(
            runner.clone(),
            Arc::new(crate::vcslog::TopCommitsCache::new()),
        ));
        let diff_manager = Arc::new(crate::diff::DiffManager::new(runner.clone()));
        let diff_handler = Arc::new(GitLogDiffHandler::new(diff_manager, runner.clone()));
        let signature_loader = Arc::new(GitCommitSignatureLoader::new(runner.clone()));
        GitLogProvider::new(
            manager,
            runner,
            ref_manager,
            indexer,
            diff_handler,
            signature_loader,
        )
    }

    #[test]
    fn test_git_log_provider_new() {
        // A4: GitLogProvider 创建与字段完整
        let provider = make_provider();
        // 验证可创建（字段私有，通过方法调用间接验证）
        let _ = &provider;
    }

    #[tokio::test]
    async fn test_get_current_branch_repo_not_found() {
        // repo_id 不存在时返回 not_found 错误
        let provider = make_provider();
        let result = provider
            .get_current_branch(VcsRoot("nonexistent-repo-id".to_string()))
            .await;
        assert!(result.is_err(), "repo_id 不存在应返回错误");
    }

    #[tokio::test]
    async fn test_read_recent_commits_repo_not_found() {
        // repo_id 不存在时返回 not_found 错误
        let provider = make_provider();
        let result = provider
            .read_recent_commits(
                VcsRoot("nonexistent-repo-id".to_string()),
                LogDataRequirements::default(),
                RefsLoadingPolicy::FromLoadedCommits,
            )
            .await;
        assert!(result.is_err(), "repo_id 不存在应返回错误");
    }

    #[test]
    fn test_is_full_hash() {
        // SHA-1 40 位
        let provider = make_provider();
        // 40 位 SHA-1
        let sha1 = "0123456789abcdef0123456789abcdef01234567";
        // 64 位 SHA-256
        let sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        // 短 hash
        let short = "abc123";
        // 注意：is_full_hash 是 async 方法，这里用 block_on 测试
        let rt = tokio::runtime::Runtime::new().unwrap();
        let is_sha1 = rt.block_on(provider.is_full_hash(VcsRoot("test".to_string()), sha1)).unwrap();
        let is_sha256 = rt.block_on(provider.is_full_hash(VcsRoot("test".to_string()), sha256)).unwrap();
        let is_short = rt.block_on(provider.is_full_hash(VcsRoot("test".to_string()), short)).unwrap();
        assert!(is_sha1, "40 位 SHA-1 应为完整 hash");
        assert!(is_sha256, "64 位 SHA-256 应为完整 hash");
        assert!(!is_short, "短 hash 不应为完整 hash");
    }

    #[test]
    fn test_supports_indexing_true() {
        // D4 决策：GitLogIndexer 已实现，supports_indexing 返回 true
        let provider = make_provider();
        assert!(provider.supports_indexing(), "supports_indexing 应为 true");
    }

    #[tokio::test]
    async fn test_read_metadata_empty_hashes() {
        // 空 hashes 列表返回空 Vec
        let provider = make_provider();
        let result = provider
            .read_metadata(VcsRoot("test".to_string()), &[])
            .await;
        assert!(result.is_ok(), "空 hashes 应返回 Ok");
        assert!(result.unwrap().is_empty(), "空 hashes 应返回空 Vec");
    }

    #[tokio::test]
    async fn test_read_full_details_empty_hashes() {
        // 空 hashes 列表返回空 Vec
        let provider = make_provider();
        let result = provider
            .read_full_details(VcsRoot("test".to_string()), &[])
            .await;
        assert!(result.is_ok(), "空 hashes 应返回 Ok");
        assert!(result.unwrap().is_empty(), "空 hashes 应返回空 Vec");
    }

    #[test]
    fn test_parse_name_status_modified() {
        let stdout = "commit abc123\nAuthor: Alice\nDate: ...\n\n    fix: subject\n\nM\tfile1\nA\tfile2\nD\tfile3\n";
        let changes = parse_name_status(stdout);
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0].path, "file1");
        assert_eq!(changes[0].change_type, crate::vcslog::api::types::VcsChangeType::Modified);
        assert_eq!(changes[1].path, "file2");
        assert_eq!(changes[1].change_type, crate::vcslog::api::types::VcsChangeType::Added);
        assert_eq!(changes[2].path, "file3");
        assert_eq!(changes[2].change_type, crate::vcslog::api::types::VcsChangeType::Deleted);
    }

    #[test]
    fn test_parse_name_status_renamed() {
        let stdout = "commit abc123\nAuthor: Alice\n\n    subject\n\nR100\told\tnew\n";
        let changes = parse_name_status(stdout);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, "new");
        assert_eq!(changes[0].old_path, Some("old".to_string()));
        assert_eq!(changes[0].change_type, crate::vcslog::api::types::VcsChangeType::Renamed);
    }

    #[test]
    fn test_parse_name_status_empty() {
        let stdout = "";
        let changes = parse_name_status(stdout);
        assert!(changes.is_empty());
    }

    /// A2 性能验收（口径修正）：20 commit 第一块加载 < 1s（单测 Instant 计时断言）。
    ///
    /// 审计 L-11：本测试历史名为 `..._1000_commits_under_1s` 但 fixture 只有 20 条，
    /// 名字与事实不符；现改名并如实标注 20 条（1000 条/10 万条性能属需人工验收，见 verification）。
    #[tokio::test]
    async fn test_read_recent_commits_20_commits_under_1s() {
        use std::time::Instant;

        // 创建临时 Git 仓库 + 20 commit（fixture 创建 1000 commit 需 60s+，用 20 验证 read 性能）
        let tmp = tempfile::tempdir().expect("创建临时目录失败");
        let repo_root = tmp.path();
        let run_git = |args: &[&str]| {
            // 清理所有 GIT_ 环境变量（避免其他测试设置的 GIT_ASKPASS/GIT_EDITOR 等干扰 git commit）
            let mut cmd = std::process::Command::new("git");
            cmd.args(["-C", repo_root.to_str().unwrap()])
                .args(args)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped());
            for (k, _) in std::env::vars() {
                if k.starts_with("GIT_") {
                    cmd.env_remove(&k);
                }
            }
            // Windows 控制台抑制（P1 N6 修复：测试 fixture 在 Windows GUI 子系统下运行，
            // 同样需要 creation_flags(CREATE_NO_WINDOW) 避免 CMD 闪窗——与 git-cmd-framework
            // integration test:50-55 对齐，同类路径扩散排查）
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                // 审计 G-05：CREATE_NO_WINDOW 统一常量来自 process::spawn（消除第 8 份副本）
                const CREATE_NO_WINDOW: u32 = crate::process::spawn::CREATE_NO_WINDOW;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            let output = cmd.output();
            match output {
                Ok(o) => o.status.success(),
                Err(_) => false,
            }
        };
        assert!(run_git(&["init", "--initial-branch=main"]), "git init 失败");
        assert!(run_git(&["config", "user.email", "perf@test.com"]), "config email 失败");
        assert!(run_git(&["config", "user.name", "Perf Test"]), "config name 失败");
        for i in 0..20u32 {
            let file = format!("file{i}.txt");
            let content = format!("content {i}\n");
            std::fs::write(repo_root.join(&file), content).expect("write file 失败");
            assert!(run_git(&["add", &file]), "git add 失败");
            let msg = format!("commit {i}");
            // 用 -c core.editor=true 避免 editor 弹出（并发测试环境可能无 TTY）
            assert!(run_git(&["-c", "core.editor=true", "commit", "-m", &msg]), "git commit 失败");
        }

        // 注册到 GitRepositoryManager + 创建 GitLogProvider
        let manager = Arc::new(git_repo::GitRepositoryManager::new());
        let runner = Arc::new(GitExecutor::new());
        let ref_manager = Arc::new(crate::git_ref_manager::GitRefManager::new(runner.clone()));
        let top_commits_cache = Arc::new(crate::vcslog::data::cache::TopCommitsCache::new());
        let indexer = Arc::new(crate::git_log_indexer::GitLogIndexer::new(
            runner.clone(),
            top_commits_cache,
        ));
        let diff_manager = Arc::new(crate::diff::DiffManager::new(runner.clone()));
        let diff_handler = Arc::new(crate::git_log_diff_handler::GitLogDiffHandler::new(
            diff_manager,
            runner.clone(),
        ));
        let signature_loader = Arc::new(
            crate::git_commit_signature_loader::GitCommitSignatureLoader::new(runner.clone()),
        );
        let provider = GitLogProvider::new(
            manager.clone(),
            runner,
            ref_manager,
            indexer,
            diff_handler,
            signature_loader,
        );

        // 注册项目（GitRepositoryManager::register_project 需 discovered repos）
        let discovered = git_discovery::discover(&[repo_root.to_path_buf()]);
        let repo_ids = manager.register_project("perf-test", discovered);
        let repo_id = &repo_ids[0];

        // 计时：read_recent_commits 加载 20 commit（< 1s）
        let start = Instant::now();
        let data = provider
            .read_recent_commits(
                crate::vcslog::VcsRoot(repo_id.clone()),
                crate::vcslog::LogDataRequirements {
                    read_recent_commits_count: 20,
                    page: 1,
                    read_all_hashes: false,
                    read_changes: false,
                },
                crate::vcslog::RefsLoadingPolicy::FromLoadedCommits,
            )
            .await
            .expect("read_recent_commits 失败");
        let elapsed = start.elapsed();

        assert_eq!(
            data.commits.len(),
            20,
            "应返回 20 个 commit"
        );
        assert!(
            elapsed.as_secs() < 1,
            "20 commit 第一块加载应 < 1s，实际 {:?}",
            elapsed
        );
    }

    /// 审计 L-01：分页 skip 计算（page=1 → 0；page=2,per_page=100 → 100）。
    #[test]
    fn test_page_skip() {
        assert_eq!(page_skip(0, 100), 0, "page=0 视为第 1 页");
        assert_eq!(page_skip(1, 100), 0);
        assert_eq!(page_skip(2, 100), 100);
        assert_eq!(page_skip(10, 100), 900);
        assert_eq!(page_skip(11, 100), 1000);
    }

    /// 审计 L-02：1200 个 hash 分批，每批 ≤ HASH_CHUNK_SIZE（≤200 断言）。
    #[test]
    fn test_chunk_hashes_1200_hashes_each_batch_le_200() {
        let hashes: Vec<CommitHash> = (0..1200)
            .map(|i| CommitHash(format!("{:040x}", i)))
            .collect();
        let chunks = chunk_hashes(&hashes, HASH_CHUNK_SIZE);
        assert_eq!(chunks.len(), 8, "1200/150 应分 8 批");
        let total: usize = chunks.iter().map(|c| c.len()).sum();
        assert_eq!(total, 1200, "分批不得丢 hash");
        for chunk in &chunks {
            assert!(chunk.len() <= 200, "每批必须 ≤200，实际 {}", chunk.len());
            assert!(chunk.len() <= HASH_CHUNK_SIZE);
        }
        // 每批 argv 的字符量远低于 Windows 32767 上限（40+1 字符/hash）
        let worst = chunks.iter().map(|c| c.len() * 41).max().unwrap();
        assert!(worst < 32767, "单批 argv 必须低于 Windows 命令行上限");
    }

    /// 审计 L-07：stderr 中的 URL userinfo 必须脱敏。
    #[test]
    fn test_sanitize_git_text_redacts_userinfo() {
        let text = "fatal: unable to access 'https://user:token@example.com/x.git/': 403";
        let sanitized = sanitize_git_text(text);
        assert!(!sanitized.contains("token"), "不得泄漏 token: {sanitized}");
        assert!(!sanitized.contains("user:token"), "不得泄漏 userinfo: {sanitized}");
        assert!(sanitized.contains("https://***@example.com"), "{sanitized}");
        // 无 userinfo 的 URL 原样保留
        assert_eq!(
            sanitize_git_text("https://example.com/x.git"),
            "https://example.com/x.git"
        );
    }

    /// 审计 L-08：branch 过滤值必须规范化为 refs/* 全名。
    #[test]
    fn test_normalize_branch_ref() {
        use crate::vcslog::api::types::VcsRefType;
        let repo = VcsRoot("r".to_string());
        let known = vec![
            VcsRef {
                commit_hash: CommitHash("a".repeat(40)),
                name: "main".to_string(),
                ref_type: VcsRefType::Branch,
                repo_id: repo.clone(),
            },
            VcsRef {
                commit_hash: CommitHash("b".repeat(40)),
                name: "origin/main".to_string(),
                ref_type: VcsRefType::RemoteBranch,
                repo_id: repo.clone(),
            },
            VcsRef {
                commit_hash: CommitHash("c".repeat(40)),
                name: "v1.0".to_string(),
                ref_type: VcsRefType::Tag,
                repo_id: repo.clone(),
            },
        ];
        assert_eq!(
            normalize_branch_ref("main", &known).as_deref(),
            Some("refs/heads/main")
        );
        assert_eq!(
            normalize_branch_ref("origin/main", &known).as_deref(),
            Some("refs/remotes/origin/main")
        );
        assert_eq!(
            normalize_branch_ref("v1.0", &known).as_deref(),
            Some("refs/tags/v1.0")
        );
        // 未命中时按形态回退
        assert_eq!(
            normalize_branch_ref("feature/foo", &[]).as_deref(),
            Some("refs/remotes/feature/foo")
        );
        assert_eq!(
            normalize_branch_ref("dev", &[]).as_deref(),
            Some("refs/heads/dev")
        );
        // 选项注入形态直接拒绝
        assert_eq!(normalize_branch_ref("--output=evil.sh", &known), None);
        // 已是全名则校验后保留
        assert_eq!(
            normalize_branch_ref("refs/heads/main", &known).as_deref(),
            Some("refs/heads/main")
        );
    }

    /// 审计 L-08 鉴别力：argv 不含以 `--output=` 开头的用户值，且以 `--` 收尾。
    #[test]
    fn test_build_filter_args_has_no_option_injection() {
        let filter = VcsLogFilter {
            text: Some(crate::vcslog::api::types::TextFilter {
                pattern: "--output=evil.sh".to_string(),
                regex: false,
                case_sensitive: false,
            }),
            branch: vec!["--output=evil.sh".to_string()],
            ..Default::default()
        };
        // 防御性：即使调用方把未规范化的值传进来，build_filter_args 也不会放行
        let args = build_filter_args(
            &filter,
            10,
            &["--output=evil.sh".to_string(), "refs/heads/main".to_string()],
        );
        for arg in &args {
            assert!(
                !arg.starts_with("--output="),
                "argv 不得含 --output= 用户值: {arg}"
            );
        }
        assert!(args.contains(&"refs/heads/main".to_string()));
        assert_eq!(args.last().map(String::as_str), Some("--"), "必须以 -- 收尾");
        // --grep 用单 token 形式
        assert!(args.iter().any(|a| a == "--grep=--output=evil.sh"));
    }

    /// 审计 L-03：metadata 解析失败计数可被 api 取走（不静默）。
    #[test]
    fn test_metadata_parse_failures_counter() {
        let repo = "audit-fix-counter-test";
        record_metadata_failures(repo, 2);
        assert_eq!(take_metadata_parse_failures(repo), 2);
        assert_eq!(take_metadata_parse_failures(repo), 0, "取走后应清零");
    }
}
