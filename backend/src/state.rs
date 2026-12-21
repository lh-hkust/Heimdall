use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::credential::CredentialStoreManager;
use crate::diff::DiffManager;
use crate::git_commit_signature_loader::GitCommitSignatureLoader;
use crate::git_log_diff_handler::GitLogDiffHandler;
use crate::git_log_indexer::GitLogIndexer;
use crate::git_ref_manager::GitRefManager;
use crate::indexing::IndexingService;
use crate::locks::LockRegistry;
use crate::model::ProjectInfo;
use crate::process::GitExecutor;
use crate::vcslog::VcsLogProvider;
use crate::vfs::VirtualFileSystem;

/// Shared application state.
pub struct AppState {
    pub locks: LockRegistry,
    pub csrf_token: String,
    /// 最近项目列表最大长度（从 AppConfig 读取）
    pub max_recent_projects: usize,
    /// Recent projects file: ~/.heimdall/projects.json
    pub projects_path: PathBuf,
    /// 项目列表读改写互斥锁（P2-7 修复）。
    ///
    /// `upsert_recent_project` / `remove_project` 都是「读文件 → 改内存 → 写文件」
    /// 的非原子序列；并发调用时两个任务会同时 `write` 同一个 `.json.tmp` 再
    /// `rename`，后者 rename 时 tmp 已被前者移走 → ENOENT（`os error 2`），
    /// 实测 12 并发 POST /projects 有 4 次 500。用此锁把读改写整体串行化。
    ///
    /// 注：`tokio::sync::Mutex`（非 std）——锁内需跨 `await` 持有。
    pub projects_lock: tokio::sync::Mutex<()>,
    /// 应用生命周期阶段（AtomicU8 编码，供 /api/health 暴露运行时阶段）。
    pub phase: Arc<AtomicU8>,
    /// 虚拟文件系统（T0: 3.1.3）—— 文件元数据缓存 + 变更监听。
    pub vfs: Arc<VirtualFileSystem>,
    /// Git 命令执行器（T0: 3.1.4）—— 持有信号量与 ProcessExecutor。
    pub git_executor: Arc<GitExecutor>,
    /// 凭证存储管理器（T0: 3.1.5）—— OS keychain 集成 + GIT_ASKPASS 回调。
    pub credential_store: Arc<CredentialStoreManager>,
    /// 是否将项目级配置存储到项目根目录的 .idea/（3.2.4 配置中心化）。
    /// 从 AppConfig 初始化，PUT /api/settings/general 时运行时更新（AtomicBool 支持并发读）。
    pub store_project_settings_in_project_root: Arc<AtomicBool>,
    /// 文件索引服务（3.2.3）—— trigram 索引 + 全量扫描 + 增量更新。
    pub indexing_service: Arc<IndexingService>,
    /// Diff 框架管理器（3.3.3）—— Diff 数据模型 / 算法 / 缓存协调。
    pub diff_manager: Arc<DiffManager>,
    /// GitRepository 多仓库管理器（3.3.1 git-repo-model）—— 维护 ProjectId → GitRepository 映射。
    pub git_repo_manager: Arc<git_repo::GitRepositoryManager>,
    /// 3.4.20 分支列表缓存（按 repo_id + refs 版本失效，TTL 1s 兜底）。
    pub branch_cache: Arc<crate::branch_cache::BranchListCache>,
    /// 3.4.19 全局 ignore 路径解析缓存（core.excludesFile，TTL 5s）。
    pub global_ignore_cache: Arc<crate::gitignore_mgr::GlobalIgnoreCache>,
    /// 3.4.12 签名配置缓存（user.signingkey/gpg.format，TTL 5s）。
    pub signing_config_cache: Arc<crate::signing::SigningConfigCache>,
    /// 3.4.17 Revision 内容缓存（内容寻址 LRU 32MB）。
    pub revision_cache: Arc<crate::revision::RevisionContentCache>,
    /// 3.4.18 持久化 Log 索引（后台构建/增量/损坏重建）。
    pub log_index_manager: Arc<crate::log_index::LogIndexManager>,
    /// 3.5.1 GitHub 集成——账户 / 令牌 / REST 客户端门面。
    pub github: Arc<github::GithubService>,
    /// 3.5.2 GitLab 集成——账户 / 令牌 / REST v4 客户端门面。
    pub gitlab: Arc<gitlab::GitlabService>,
    /// ChangeListManager（3.3.2 git-change-track）—— 维护 ProjectId → LocalChangeList 映射。
    pub change_list_manager: Arc<git_changes::ChangeListManager>,
    /// GitStageTracker（3.3.2 git-change-track）—— 项目级 Staging Area 状态跟踪（三方投影）。
    pub git_stage_tracker: Arc<git_changes::GitStageTracker>,
    /// VcsLog 框架 Provider（3.3.4-a）—— 3.4.2 前 MockVcsLogProvider，3.4.2 后 GitLogProvider。
    /// AppState 构造点单点修改（对齐 D25 决策）。
    pub vcslog_provider: Arc<dyn VcsLogProvider>,
    /// VcsLog 数据层（3.3.4-a）—— 两层降级 / LRU 缓存 / 增量对齐。
    /// P0-3b 修复：按 repo_id 分片的 VcsLogDataStore（原为全局单一 VcsLogData，
    /// 多项目并发时 PermanentGraph / refs / current_branch 相互覆盖）。
    pub vcslog_data: Arc<tokio::sync::RwLock<crate::vcslog::VcsLogDataStore>>,
    /// TopCommitsCache（环形缓冲 N=1000）—— 首屏加速 + Memory 阶段过滤数据源。
    pub vcslog_top_commits_cache: Arc<crate::vcslog::TopCommitsCache>,
    /// MiniDetailsGetter（LRU 5000）—— VcsShortCommitDetails 内存缓存。
    pub vcslog_mini_details_getter: Arc<crate::vcslog::MiniDetailsGetter>,
    /// CommitDetailsGetter（LRU 100）—— VcsFullCommitDetails 内存缓存。
    pub vcslog_commit_details_getter: Arc<crate::vcslog::CommitDetailsGetter>,
    /// VcsLogFilterer（两层降级 Memory → VCS）—— 与 TopCommitsCache 共享同一实例。
    pub vcslog_filterer: Arc<crate::vcslog::VcsLogFilterer>,
    /// VcsLogSorter（Kahn 算法 BFS 拓扑序）。
    pub vcslog_sorter: Arc<crate::vcslog::VcsLogSorter>,
    /// VcsLogRefresher（refresh 版本号 + CancellationToken）。
    pub vcslog_refresher: Arc<crate::vcslog::VcsLogRefresher>,
    /// 运行时设置 `vcslog_show_in_editor`（默认 true）—— 内存值，GET/PUT /api/settings/general 读写。
    pub vcslog_show_in_editor: Arc<std::sync::atomic::AtomicBool>,
    /// 3.5.3 Modal Commit：运行时设置 `git_non_modal_commit`（默认 false = 模态）。
    ///
    /// 内存值，GET/PUT /api/settings/general 读写；切换后立即生效（无需重启）。
    /// 单一真值源：前端 `settings` store 是它的本地投影，不做第二份持久化。
    pub git_non_modal_commit: Arc<std::sync::atomic::AtomicBool>,
    /// 60s 定期刷新任务的 JoinHandle（N-7 修复：shutdown 时可取消，避免后台任务悬挂）。
    pub refresh_task: RefreshTaskHandle,
    /// GitDir sink 刷新任务的在跑标志（R4-1：AtomicBool 轻量门闩，替代 D-R3-6 的 std Mutex）。
    ///
    /// VFS notify 的 std::thread 中 swap(true) 非阻塞；tokio 任务结束 store(false)。
    /// 同一项目同时只有 1 个 refresh 任务在跑，其余事件被合并（由 60s 定期刷新兜底）。
    pub git_refresh_inflight: Arc<std::sync::atomic::AtomicBool>,
    /// 3.4.2 Git Log 集成——GitRefManager（for-each-ref 加载 + ref 查询）
    // L4 告警清理：构造期注入 GitLogProvider 后无后续读取（调用面已收敛到
    // provider 内部持有），Log 集成重构时评估移除。
    #[allow(dead_code)]
    pub git_ref_manager: Arc<GitRefManager>,
    /// 3.4.2 Git Log 集成——GitLogIndexer（全量 hash 流式加载 + 内存缓存，D4 决策）
    // L4 告警清理：同上——构造期注入 GitLogProvider 后无后续读取。
    #[allow(dead_code)]
    pub git_log_indexer: Arc<GitLogIndexer>,
    /// 3.4.2 Git Log 集成——GitLogDiffHandler（复用 DiffManager 生成 commit Diff，D7+D8 决策）
    pub git_log_diff_handler: Arc<GitLogDiffHandler>,
    /// 3.4.2 Git Log 集成——GitCommitSignatureLoader（异步加载 GPG 签名状态，D5 决策）
    pub git_commit_signature_loader: Arc<GitCommitSignatureLoader>,
    /// VFS 变更事件广播（审计 R6）——`GET /api/events`（SSE）的唯一数据源。
    ///
    /// 容量 256 的环形缓冲：慢订阅者滞后时返回 `Lagged`，SSE 层发 `lagged` 事件
    /// 让前端全量刷新，而不是阻塞 VFS watcher 线程。
    pub vfs_events: Arc<tokio::sync::broadcast::Sender<crate::vfs::ChangeEvent>>,
    /// 全局变更序号（每次 VFS 事件 +1）。SSE 负载携带，亦可供轮询方案比对。
    pub change_seq: Arc<AtomicU64>,
}

/// 60s 定期刷新任务的句柄槽位（N-7：shutdown 钩子 abort）。
pub type RefreshTaskHandle = Arc<std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>>;

/// Recent projects persistence (Phase 1 minimal: last N paths).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectsFile {
    pub projects: Vec<ProjectInfo>,
}

/// 安装 VFS → 事件总线 sink（审计 R6：变更事件唯一出口）。
///
/// 全局 sink（`pk=None`），所有项目事件都投递；`WatcherKind::Events` 与 Indexing
/// sink 共存，且同样跳过排除目录（`target/`、`node_modules/` 不产生 UI 事件）。
/// 返回 `(broadcast sender, 全局序号)` 供 `AppState` 持有与 SSE 端点订阅。
pub fn install_vfs_event_bus(
    vfs: &Arc<VirtualFileSystem>,
) -> (
    Arc<tokio::sync::broadcast::Sender<crate::vfs::ChangeEvent>>,
    Arc<AtomicU64>,
) {
    // 容量 256：SSE 慢客户端滞后时返回 Lagged（前端全量刷新），不阻塞 watcher。
    let (tx, _rx) = tokio::sync::broadcast::channel(256);
    let tx = Arc::new(tx);
    let seq = Arc::new(AtomicU64::new(0));
    let tx_sink = tx.clone();
    let seq_sink = seq.clone();
    let sink: crate::vfs::FileChangeSink = Arc::new(
        move |pk: &str, path: &std::path::Path, kind: crate::vfs::VfsEventKind| {
            publish_change(&tx_sink, &seq_sink, pk, path, kind);
        },
    );
    if let Err(e) = vfs.register_sink(None, crate::vfs::WatcherKind::Events, sink) {
        eprintln!("Heimdall: 注册 VFS 事件总线 sink 失败: {e:?}");
    }
    (tx, seq)
}

/// 发布一条 VFS 变更事件：序号先自增再写入事件体。
///
/// 无订阅者时 `send` 返回 `Err`（正常：前端未连 SSE），忽略即可——**不得**
/// 因无订阅者而阻塞或丢弃序号自增（seq 同时是轮询降级方案的契约）。
pub fn publish_change(
    tx: &Arc<tokio::sync::broadcast::Sender<crate::vfs::ChangeEvent>>,
    seq: &Arc<AtomicU64>,
    project_key: &str,
    path: &std::path::Path,
    kind: crate::vfs::VfsEventKind,
) {
    let next = seq.fetch_add(1, Ordering::SeqCst) + 1;
    let event = crate::vfs::ChangeEvent {
        seq: next,
        project_key: project_key.to_string(),
        kind: kind.as_str(),
        path: path.to_string_lossy().replace('\\', "/"),
    };
    let _ = tx.send(event);
}

impl AppState {
    /// 构造 AppState（从 AppConfig 读取 max_recent_projects）。
    pub fn new_with_config(config: &crate::config::AppConfig) -> Arc<Self> {
        let token = load_or_create_csrf_token(&crate::config::AppConfig::config_dir());
        // V-1 修复（R5 / R4 审计 §2.4）：projects.json 路径**随 config_dir() 走**，
        // 尊重 `HEIMDALL_CONFIG_PATH` 环境变量——既有的 `config_dir()` 已正确处理
        // （`config/mod.rs:159`），但 R4 之前 state.rs 硬编码 `~/.heimdall/projects.json`，
        // 导致多个 heimdall 实例（不同端口 / 不同 worktree / 桌面 + 测试）共享同一文件，
        // `save_projects` 的 `tmp + rename` 在跨进程并发时互抢 → ENOENT 500。
        //
        // 改为随 config_dir() 后，测试实例用 `HEIMDALL_CONFIG_PATH` 隔离时
        // projects.json 也隔离；生产桌面仍用 `~/.heimdall/projects.json`。
        // 审计 R7 后：路径统一走 `AppConfig::projects_path()`（HeimdallDirs 单点派生）。
        let heimdall_dir = crate::config::AppConfig::config_dir();
        if let Err(e) = std::fs::create_dir_all(&heimdall_dir) {
            eprintln!("Heimdall: 创建配置目录 {heimdall_dir:?} 失败: {e}");
        }
        let vfs = VirtualFileSystem::new(crate::vfs::DEFAULT_VFS_CACHE_TTL_SECS);
        let locks = LockRegistry::new();
        let git_executor = Arc::new(GitExecutor::new());
        let credential_store = Arc::new(CredentialStoreManager::new());
        let indexing_service = IndexingService::new(config.indexing);
        // 3.3.3 Diff 框架：DiffManager 接受 git_executor 共享
        let diff_manager = Arc::new(DiffManager::new(git_executor.clone()));
        // P0-1 修复：接线 VFS watcher → IndexingService 增量更新（注册 file change sink）
        indexing_service.register_vfs_sink(&vfs);
        // 审计 R6：VFS 变更 → 事件总线（SSE `/api/events` + `change_seq`）。
        // 独立 WatcherKind::Events 与 Indexing sink 共存（不被 (pk,kind) 去重顶掉）。
        let (vfs_events, change_seq) = install_vfs_event_bus(&vfs);
        // 3.3.1 git-repo-model：GitRepositoryManager 多仓库映射（初始为空，POST /api/projects 时填充）
        let git_repo_manager = Arc::new(git_repo::GitRepositoryManager::new());
        // 3.4.20：分支列表缓存（1000 分支 for-each-ref 结果复用）
        let branch_cache = Arc::new(crate::branch_cache::BranchListCache::new());
        // 3.4.19：全局 ignore 路径缓存（避免每次 git config 子进程）
        let global_ignore_cache = Arc::new(crate::gitignore_mgr::GlobalIgnoreCache::new());
        let signing_config_cache = Arc::new(crate::signing::SigningConfigCache::new());
        let revision_cache = Arc::new(crate::revision::RevisionContentCache::new());
        let log_index_manager = Arc::new(crate::log_index::LogIndexManager::with_config_dir());
        // 3.5.1 GitHub 集成：账户清单落 config_dir（尊重 HEIMDALL_CONFIG_PATH），
        // 令牌只进 keychain（KeyringVault）；OAuth client_id 由部署方通过环境变量提供。
        let github_vault: Arc<dyn github::TokenVault> = Arc::new(
            crate::github_vault::KeyringVault::new(credential_store.clone()),
        );
        // 测试/自建反代可覆盖 REST 基址；仅 `HEIMDALL_TEST=1` 时生效，
        // 防止生产环境被环境变量劫持令牌（见 verification.md 的安全说明）。
        let github_api_base = if std::env::var("HEIMDALL_TEST").ok().as_deref() == Some("1") {
            std::env::var("HEIMDALL_GITHUB_API_BASE").ok()
        } else {
            None
        };
        let github = Arc::new(github::GithubService::with_api_base(
            heimdall_dir.join("github_accounts.json"),
            github_vault,
            std::env::var("HEIMDALL_GITHUB_OAUTH_CLIENT_ID").ok(),
            github_api_base,
        ));
        // 3.5.2 GitLab 集成：账户清单落 config_dir（尊重 HEIMDALL_CONFIG_PATH），
        // 令牌只进 keychain（KeyringVault）；OAuth client_id 由部署方通过环境变量提供。
        let gitlab_vault: Arc<dyn gitlab::TokenVault> = Arc::new(
            crate::gitlab_vault::KeyringVault::new(credential_store.clone()),
        );
        let gitlab_api_base = if std::env::var("HEIMDALL_TEST").ok().as_deref() == Some("1") {
            std::env::var("HEIMDALL_GITLAB_API_BASE").ok()
        } else {
            None
        };
        let gitlab_oauth_redirect = std::env::var("HEIMDALL_GITLAB_OAUTH_REDIRECT_URI")
            .ok()
            .filter(|uri| !uri.trim().is_empty());
        let gitlab = Arc::new(gitlab::GitlabService::with_api_base(
            heimdall_dir.join("gitlab_accounts.json"),
            gitlab_vault,
            std::env::var("HEIMDALL_GITLAB_OAUTH_CLIENT_ID").ok(),
            gitlab_oauth_redirect,
            gitlab_api_base,
        ));
        // 3.3.2 git-change-track：ChangeListManager + GitStageTracker（初始为空，POST /api/projects 时填充）
        let change_list_manager = Arc::new(git_changes::ChangeListManager::new());
        let git_stage_tracker = Arc::new(git_changes::GitStageTracker::new());
        // 3.3.4-a VcsLog 数据层：TopCommitsCache 单实例共享给 Filterer（P0-2 修复：
        // 数据层注入 AppState，6 个端点不再直接绕过数据层调 provider）。
        // 提前构造，供 GitLogIndexer + VcsLogFilterer 共享同一实例。
        let vcslog_top_commits_cache = Arc::new(crate::vcslog::TopCommitsCache::new());
        // 3.4.2 git4idea-cmd-framework：注入 GitLogProvider（替换 MockVcsLogProvider，D5 决策）。
        // GitLogProvider 实现 VcsLogProvider trait，调用 log_stream 流式读取 git log，
        // 通过 GitRepositoryManager::find_repo_by_id 获取 GitRepository（current_head/current_branch）。
        // 3.4.2 Git Log 集成：注入 5 个子组件（GitLogParser/GitRefManager/GitLogIndexer/GitLogDiffHandler/GitCommitSignatureLoader）
        let git_ref_manager = Arc::new(crate::git_ref_manager::GitRefManager::new(
            git_executor.clone(),
        ));
        let git_log_indexer = Arc::new(crate::git_log_indexer::GitLogIndexer::new(
            git_executor.clone(),
            vcslog_top_commits_cache.clone(),
        ));
        let git_log_diff_handler = Arc::new(crate::git_log_diff_handler::GitLogDiffHandler::new(
            diff_manager.clone(),
            git_executor.clone(),
        ));
        let git_commit_signature_loader = Arc::new(
            crate::git_commit_signature_loader::GitCommitSignatureLoader::new(git_executor.clone()),
        );
        let vcslog_provider: Arc<dyn VcsLogProvider> =
            Arc::new(crate::git_log_provider::GitLogProvider::new(
                git_repo_manager.clone(),
                git_executor.clone(),
                git_ref_manager.clone(),
                git_log_indexer.clone(),
            ));
        let vcslog_filterer = Arc::new(crate::vcslog::VcsLogFilterer::new_shared(
            vcslog_top_commits_cache.clone(),
        ));
        let vcslog_data = Arc::new(tokio::sync::RwLock::new(
            crate::vcslog::VcsLogDataStore::new(),
        ));
        let vcslog_mini_details_getter = Arc::new(crate::vcslog::MiniDetailsGetter::new());
        let vcslog_commit_details_getter = Arc::new(crate::vcslog::CommitDetailsGetter::new());
        let vcslog_sorter = Arc::new(crate::vcslog::VcsLogSorter::new());
        let vcslog_refresher = Arc::new(crate::vcslog::VcsLogRefresher::new());

        // P0-1 修复（D8 + A4.5）：启动定期主动刷新任务（每 60s 兜底 VFS notify 事件丢失）
        //
        // 兜底场景：VFS notify 可能因 OS 资源限制 / notify crate 内部错误 / 时序竞态导致
        // `.git/` 变化事件丢失。定期刷新所有 GitRepository 状态作为兜底，确保前端
        // GET /api/repositories/:id/* 不停留在旧 state。
        //
        // tokio::spawn 在 current_thread flavor 下要求 Future: Send——GitRepositoryManager +
        // GitExecutor 都是 Send + Sync（Arc<dyn GitCommandRunner> 满足 Send + Sync）。
        //
        // # N-7 修复（R3 P3）
        //
        // 1. `MissedTickBehavior::Skip`：默认 `Burst` 在一次 tick 延迟后会把错过的 tick
        //    全部"补发"（连续多次 refresh_all_repos 堆积），Skip 直接跳到下一个周期。
        // 2. 保存 JoinHandle 到 `refresh_task`，shutdown 钩子 abort() 取消任务（避免
        //    进程退出时后台任务持有 executor/manager 悬挂；测试模式下尤其重要）。
        //
        // `refresh_all_repos` 内部仍为串行（每 repo 持 tokio Mutex + 最多 6 个子进程）。
        // 60s 周期 + Skip 已避免堆积，且并发刷新会放大 git 子进程数量（内存敏感项目
        // 的低内存定位），故不引入 futures::buffer_unordered 依赖。
        let manager_for_task = git_repo_manager.clone();
        let executor_for_task = git_executor.clone();
        let refresh_task: RefreshTaskHandle = Arc::new(std::sync::Mutex::new(None));
        let refresh_task_slot = refresh_task.clone();
        let handle = tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
            // N-7：错过的 tick 直接跳过，不在同一时刻集中补发（避免 Burst 堆积）
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            interval.tick().await; // 跳过首次立即触发（启动时刻已 refresh_state）
            loop {
                interval.tick().await;
                manager_for_task
                    .refresh_all_repos(executor_for_task.as_ref())
                    .await;
            }
        });
        if let Ok(mut slot) = refresh_task_slot.lock() {
            *slot = Some(handle);
        }

        Arc::new(Self {
            locks,
            csrf_token: token,
            max_recent_projects: config.max_recent_projects,
            projects_path: crate::config::AppConfig::projects_path(),
            projects_lock: tokio::sync::Mutex::new(()),
            phase: Arc::new(AtomicU8::new(crate::lifecycle::AppPhase::Init.as_u8())),
            vfs,
            git_executor,
            credential_store,
            store_project_settings_in_project_root: Arc::new(AtomicBool::new(
                config.store_project_settings_in_project_root,
            )),
            indexing_service,
            diff_manager,
            git_repo_manager,
            branch_cache,
            global_ignore_cache,
            signing_config_cache,
            revision_cache,
            log_index_manager,
            github,
            gitlab,
            change_list_manager,
            git_stage_tracker,
            vcslog_provider,
            vcslog_data,
            vcslog_top_commits_cache,
            vcslog_mini_details_getter,
            vcslog_commit_details_getter,
            vcslog_filterer,
            vcslog_sorter,
            vcslog_refresher,
            // P0-4 修复：读取持久化配置（原用 DEFAULT_VCSLOG_SHOW_IN_EDITOR 常量，
            // 用户 PUT 写 config.toml=false 后重启仍返回 true）。
            vcslog_show_in_editor: Arc::new(std::sync::atomic::AtomicBool::new(
                config.vcslog_show_in_editor,
            )),
            // 3.5.3 Modal Commit：读取持久化配置（默认 false = 模态）。
            git_non_modal_commit: Arc::new(std::sync::atomic::AtomicBool::new(
                config.git_non_modal_commit,
            )),
            refresh_task,
            // R4-1：AtomicBool 轻量门闩（替代 D-R3-6 的 std Mutex，避免跨线程死锁）
            git_refresh_inflight: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            // 3.4.2 Git Log 集成：5 个子组件
            git_ref_manager,
            git_log_indexer,
            git_log_diff_handler,
            git_commit_signature_loader,
            // 审计 R6：VFS 事件总线（SSE 出口）与全局变更序号
            vfs_events,
            change_seq,
        })
    }

    /// 取消 60s 定期刷新任务（shutdown 钩子调用，N-7）。
    ///
    /// 幂等：重复调用安全（句柄取出后即刻 abort）。任务可能正在 `refresh_all_repos`
    /// 中 await git 子进程，abort 会立即丢弃该 Future（子进程由 GitExecutor 侧回收）。
    pub fn cancel_refresh_task(&self) {
        let handle = self
            .refresh_task
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(h) = handle {
            h.abort();
        }
    }

    /// 设置当前生命周期阶段。
    pub fn set_phase(&self, phase: crate::lifecycle::AppPhase) {
        self.phase.store(phase.as_u8(), Ordering::SeqCst);
    }

    /// 读取当前生命周期阶段。
    pub fn phase(&self) -> crate::lifecycle::AppPhase {
        crate::lifecycle::AppPhase::from_u8(self.phase.load(Ordering::SeqCst))
    }

    /// 读取 `store_project_settings_in_project_root` 设置值。
    pub fn store_project_settings_in_project_root(&self) -> bool {
        self.store_project_settings_in_project_root
            .load(Ordering::SeqCst)
    }

    /// 更新 `store_project_settings_in_project_root` 设置值（运行时切换，PUT /api/settings/general 调用）。
    pub fn set_store_project_settings_in_project_root(&self, value: bool) {
        self.store_project_settings_in_project_root
            .store(value, Ordering::SeqCst);
    }

    /// 3.5.3 读取 `git_non_modal_commit`（false = 模态提交）。
    pub fn git_non_modal_commit(&self) -> bool {
        self.git_non_modal_commit.load(Ordering::SeqCst)
    }

    /// 3.5.3 更新 `git_non_modal_commit`（运行时切换，立即生效，无需重启）。
    pub fn set_git_non_modal_commit(&self, value: bool) {
        self.git_non_modal_commit.store(value, Ordering::SeqCst);
    }

    pub async fn read_projects(&self) -> Vec<ProjectInfo> {
        tokio::fs::read_to_string(&self.projects_path)
            .await
            .ok()
            .and_then(|s| serde_json::from_str::<ProjectsFile>(&s).ok())
            .map(|f| f.projects)
            .unwrap_or_default()
    }

    pub async fn save_projects(&self, projects: Vec<ProjectInfo>) -> crate::error::AppResult<()> {
        let file = ProjectsFile { projects };
        let data = serde_json::to_string_pretty(&file)
            .map_err(|e| crate::error::AppError::internal(format!("序列化项目列表失败: {e}")))?;
        // Atomic write: temp file + rename.
        //
        // V-1 修复（R5 / R4 审计 §2.4）：tmp 名带 PID 后缀（`projects.json.tmp.<pid>`），
        // 与 `projects_path` 随 `config_dir()` 走（尊重 `HEIMDALL_CONFIG_PATH`）形成双保险——
        // 即便两个 heimdall 实例共享同一目录（如生产桌面 + 测试未设 HEIMDALL_CONFIG_PATH），
        // 不同 PID 的 tmp 名不互抢，`rename` 各自的 tmp → projects.json 串行落地。
        // （`projects_lock` 仅进程内有效，跨进程无锁；PID 后缀是真正的跨进程隔离手段。）
        let tmp = self
            .projects_path
            .with_extension(format!("json.tmp.{}", std::process::id()));
        tokio::fs::write(&tmp, data)
            .await
            .map_err(|e| crate::error::AppError::internal(format!("写入项目列表失败: {e}")))?;
        tokio::fs::rename(&tmp, &self.projects_path)
            .await
            .map_err(|e| crate::error::AppError::internal(format!("更新项目列表失败: {e}")))?;
        Ok(())
    }

    /// Upsert a project into the recent list (most-recent first, capped).
    ///
    /// P2-7 修复：读改写整体持 `projects_lock`——并发调用时若不加锁，两个任务
    /// 会同时写同一个 `.json.tmp` 再 rename，后者 rename 时 tmp 已被前一个任务
    /// 移走 → ENOENT（实测 12 并发 POST /projects 有 4 次 500）。
    pub async fn upsert_recent_project(&self, project: ProjectInfo) -> crate::error::AppResult<()> {
        let _guard = self.projects_lock.lock().await;
        let mut list = self.read_projects().await;
        list.retain(|p| p.id != project.id);
        list.insert(0, project);
        list.truncate(self.max_recent_projects);
        self.save_projects(list).await
    }

    /// 从最近列表中移除指定项目，返回可清理的全局配置子目录。
    ///
    /// 仅配置中心化模式返回非 null——默认模式 dot_idea 指向项目根 .idea，
    /// 删除会破坏用户 IDEA 配置，必须返回 None
    /// （对齐 spec A6b「仅中心化模式下返回非 null」）。
    ///
    /// P2-7：与 upsert 共用 `projects_lock` 串行化读改写。
    /// 关闭项目但不从「最近项目」列表移除（审计 R2-01：关闭 ≠ 从最近列表删除）。
    ///
    /// 运行时资源（watcher/仓库注册/ChangeListManager）由 `close_project` 负责释放；
    /// 本方法只保留 projects.json 条目，供 Welcome 屏「最近项目」再次打开。
    pub async fn remove_project_keep_recent(
        &self,
        id: &str,
    ) -> crate::error::AppResult<Option<PathBuf>> {
        let list = self.read_projects().await;
        let removed = list.into_iter().find(|p| p.id == id);
        let store_in_root = self.store_project_settings_in_project_root();
        Ok(removed.and_then(|p| if store_in_root { None } else { p.dot_idea }))
    }

    pub async fn remove_project(&self, id: &str) -> crate::error::AppResult<Option<PathBuf>> {
        let _guard = self.projects_lock.lock().await;
        let mut list = self.read_projects().await;
        let removed = list.iter().find(|p| p.id == id).cloned();
        list.retain(|p| p.id != id);
        self.save_projects(list).await?;
        let store_in_root = self.store_project_settings_in_project_root();
        Ok(removed.and_then(|p| if store_in_root { None } else { p.dot_idea }))
    }
}

/// R4 P0-3：CSRF token 与配置目录绑定，进程重启后复用，避免旧页面全部 403。
///
/// 安全权衡：token 仍为 32 位随机数、仅当前用户可读（Unix 0600）；
/// “每进程轮换”并不带来实质安全收益，却让后端重启（正常事件）变成全站写失败。
fn load_or_create_csrf_token(dir: &std::path::Path) -> String {
    let path = dir.join(".csrf-token");
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let token = existing.trim().to_string();
        if token.len() >= 32 && token.chars().all(|c| c.is_ascii_hexdigit()) {
            return token;
        }
    }
    let token = generate_token();
    if std::fs::create_dir_all(dir).is_ok() {
        let tmp = path.with_extension("tmp");
        if std::fs::write(
            &tmp,
            format!(
                "{token}
"
            ),
        )
        .is_ok()
        {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
            }
            let _ = std::fs::rename(&tmp, &path);
        }
    }
    token
}

fn generate_token() -> String {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    let token: String = (0..32)
        .map(|_| {
            let idx = rng.gen_range(0..16);
            format!("{idx:x}")
        })
        .collect();
    token
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::model::ProjectInfo;

    /// 构造一个指向临时 projects.json 的 AppState（隔离测试不污染用户配置）。
    fn isolated_state(store_in_root: bool) -> Arc<AppState> {
        isolated_state_with_config(store_in_root, AppConfig::default())
    }

    /// 用指定 AppConfig 构造隔离 AppState（验证配置启动生效，如 P0-4）。
    /// `store_in_root` 注入配置中心化设置的内存值（3.2.4）。
    fn isolated_state_with_config(store_in_root: bool, config: AppConfig) -> Arc<AppState> {
        let tmp_dir = std::env::temp_dir().join(format!(
            "heimdall-state-test-{}-{}",
            std::process::id(),
            TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&tmp_dir).expect("创建临时目录");
        let projects_path = tmp_dir.join("projects.json");
        let token = generate_token();
        let vfs = crate::vfs::VirtualFileSystem::new(crate::vfs::DEFAULT_VFS_CACHE_TTL_SECS);
        let indexing_service = crate::indexing::IndexingService::new(config.indexing);
        indexing_service.register_vfs_sink(&vfs);
        // 审计 R6：测试 fixture 与生产同构——安装事件总线（SSE 单元/集成测试可用）
        let (vfs_events, change_seq) = install_vfs_event_bus(&vfs);
        let git_executor = Arc::new(crate::process::GitExecutor::new());
        // P0-2：数据层构造点与 new_with_config 保持同步（TopCommitsCache 单实例共享给 Filterer）。
        let vcslog_top_commits_cache = Arc::new(crate::vcslog::TopCommitsCache::new());
        let vcslog_filterer = Arc::new(crate::vcslog::VcsLogFilterer::new_shared(
            vcslog_top_commits_cache.clone(),
        ));
        Arc::new(AppState {
            locks: crate::locks::LockRegistry::new(),
            csrf_token: token,
            max_recent_projects: config.max_recent_projects,
            projects_path,
            projects_lock: tokio::sync::Mutex::new(()),
            phase: Arc::new(AtomicU8::new(crate::lifecycle::AppPhase::Init.as_u8())),
            vfs,
            git_executor: git_executor.clone(),
            credential_store: Arc::new(crate::credential::CredentialStoreManager::new()),
            store_project_settings_in_project_root: Arc::new(AtomicBool::new(store_in_root)),
            indexing_service,
            diff_manager: Arc::new(crate::diff::DiffManager::new(git_executor.clone())),
            git_repo_manager: Arc::new(git_repo::GitRepositoryManager::new()),
            branch_cache: Arc::new(crate::branch_cache::BranchListCache::new()),
            global_ignore_cache: Arc::new(crate::gitignore_mgr::GlobalIgnoreCache::new()),
            signing_config_cache: Arc::new(crate::signing::SigningConfigCache::new()),
            revision_cache: Arc::new(crate::revision::RevisionContentCache::new()),
            log_index_manager: Arc::new(crate::log_index::LogIndexManager::with_config_dir()),
            // 3.5.1 GitHub 集成：测试 fixture 用内存令牌库，避免污染真实 keychain。
            github: Arc::new(github::GithubService::new(
                std::env::temp_dir().join(format!(
                    "heimdall-github-fixture-{}.json",
                    std::process::id()
                )),
                Arc::new(github::account::MemoryVault::default()) as Arc<dyn github::TokenVault>,
                None,
            )),
            // 3.5.2 GitLab 集成：测试 fixture 用内存令牌库，避免污染真实 keychain。
            gitlab: Arc::new(gitlab::GitlabService::new(
                std::env::temp_dir().join(format!(
                    "heimdall-gitlab-fixture-{}.json",
                    std::process::id()
                )),
                Arc::new(gitlab::account::MemoryVault::default()) as Arc<dyn gitlab::TokenVault>,
                None,
            )),
            change_list_manager: Arc::new(git_changes::ChangeListManager::new()),
            git_stage_tracker: Arc::new(git_changes::GitStageTracker::new()),
            // 3.4.2 git4idea-cmd-framework：注入 GitLogProvider（替换 MockVcsLogProvider，D5 决策）
            // 3.4.2 Git Log 集成：注入 5 个子组件
            vcslog_provider: Arc::new(crate::git_log_provider::GitLogProvider::new(
                Arc::new(git_repo::GitRepositoryManager::new()),
                git_executor.clone(),
                Arc::new(crate::git_ref_manager::GitRefManager::new(
                    git_executor.clone(),
                )),
                Arc::new(crate::git_log_indexer::GitLogIndexer::new(
                    git_executor.clone(),
                    vcslog_top_commits_cache.clone(),
                )),
            )),
            vcslog_data: Arc::new(tokio::sync::RwLock::new(
                crate::vcslog::VcsLogDataStore::new(),
            )),
            vcslog_top_commits_cache,
            vcslog_mini_details_getter: Arc::new(crate::vcslog::MiniDetailsGetter::new()),
            vcslog_commit_details_getter: Arc::new(crate::vcslog::CommitDetailsGetter::new()),
            vcslog_filterer,
            vcslog_sorter: Arc::new(crate::vcslog::VcsLogSorter::new()),
            vcslog_refresher: Arc::new(crate::vcslog::VcsLogRefresher::new()),
            // P0-4 修复：与 new_with_config 同步读取配置（而非默认常量）。
            vcslog_show_in_editor: Arc::new(std::sync::atomic::AtomicBool::new(
                config.vcslog_show_in_editor,
            )),
            // 3.5.3 Modal Commit：读取持久化配置（默认 false = 模态）。
            git_non_modal_commit: Arc::new(std::sync::atomic::AtomicBool::new(
                config.git_non_modal_commit,
            )),
            // 测试 fixture 不启动 60s 刷新任务（无 tokio runtime 依赖），句柄为空
            refresh_task: Arc::new(std::sync::Mutex::new(None)),
            // R4-1：与 new_with_config 同步构造 AtomicBool 门闩
            git_refresh_inflight: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            // 3.4.2 Git Log 集成：5 个子组件（测试 fixture 用独立实例）
            git_ref_manager: Arc::new(crate::git_ref_manager::GitRefManager::new(
                git_executor.clone(),
            )),
            git_log_indexer: Arc::new(crate::git_log_indexer::GitLogIndexer::new(
                git_executor.clone(),
                Arc::new(crate::vcslog::TopCommitsCache::new()),
            )),
            git_log_diff_handler: Arc::new(crate::git_log_diff_handler::GitLogDiffHandler::new(
                Arc::new(crate::diff::DiffManager::new(git_executor.clone())),
                git_executor.clone(),
            )),
            git_commit_signature_loader: Arc::new(
                crate::git_commit_signature_loader::GitCommitSignatureLoader::new(
                    git_executor.clone(),
                ),
            ),
            // 审计 R6：事件总线（测试 fixture 与生产同构）
            vfs_events,
            change_seq,
        })
    }

    static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn make_project(id: &str, dot_idea: Option<PathBuf>) -> ProjectInfo {
        ProjectInfo {
            id: id.to_string(),
            path: format!("/tmp/project-{id}"),
            name: format!("project-{id}"),
            branch: None,
            clean: true,
            is_git_repo: false,
            last_opened: 0,
            dot_idea,
            git_repository_root: None,
            default_module: None,
        }
    }

    /// 默认模式（store_in_root=true）下 remove_project 返回 None，
    /// 即使 ProjectInfo.dot_idea = Some(root/.idea) 也不返回（避免误删项目根 .idea）。
    #[tokio::test]
    async fn remove_project_default_mode_returns_none() {
        let state = isolated_state(true);
        let p = make_project("p1", Some(PathBuf::from("/tmp/project-p1/.idea")));
        state.upsert_recent_project(p).await.expect("插入项目");
        let orphaned = state.remove_project("p1").await.expect("移除项目");
        assert!(
            orphaned.is_none(),
            "默认模式应返回 None（避免误删项目根 .idea）"
        );
    }

    /// 配置中心化模式（store_in_root=false）下 remove_project 返回 Some(dot_idea)。
    #[tokio::test]
    async fn remove_project_centralized_mode_returns_dot_idea() {
        let state = isolated_state(false);
        let dot_idea = PathBuf::from("/tmp/heimdall/.idea/project-key");
        let p = make_project("p1", Some(dot_idea.clone()));
        state.upsert_recent_project(p).await.expect("插入项目");
        let orphaned = state.remove_project("p1").await.expect("移除项目");
        assert_eq!(
            orphaned,
            Some(dot_idea),
            "配置中心化模式应返回 Some(dot_idea) 供清理"
        );
    }

    /// 配置中心化模式下 dot_idea = None 仍返回 None（降级场景）。
    #[tokio::test]
    async fn remove_project_centralized_mode_none_dot_idea_returns_none() {
        let state = isolated_state(false);
        let p = make_project("p1", None);
        state.upsert_recent_project(p).await.expect("插入项目");
        let orphaned = state.remove_project("p1").await.expect("移除项目");
        assert!(orphaned.is_none(), "dot_idea = None 时应返回 None");
    }

    /// 移除不存在的项目返回 None 且不报错。
    #[tokio::test]
    async fn remove_nonexistent_project_returns_none() {
        let state = isolated_state(false);
        let orphaned = state.remove_project("nonexistent").await.expect("移除");
        assert!(orphaned.is_none(), "移除不存在的项目应返回 None");
    }

    /// 设置项内存值可读写（运行时切换不重启）。
    #[tokio::test]
    async fn store_project_settings_getter_setter_roundtrip() {
        let state = isolated_state(true);
        assert!(state.store_project_settings_in_project_root());
        state.set_store_project_settings_in_project_root(false);
        assert!(!state.store_project_settings_in_project_root());
        state.set_store_project_settings_in_project_root(true);
        assert!(state.store_project_settings_in_project_root());
    }

    /// P0-2 回归保护：AppState 注入 VcsLog 数据层，且 Filterer 与 AppState 共享
    /// 同一个 TopCommitsCache 实例（否则 API 写入的缓存 Filterer 读不到 → 永远降级 VCS）。
    #[tokio::test]
    async fn vcslog_data_layer_wired_and_cache_shared() {
        let state = isolated_state(true);
        // 数据层初始状态（P0-3b：按 repo 分片的 store 初始为空）
        assert!(state.vcslog_data.read().await.is_empty());
        assert!(state.vcslog_top_commits_cache.is_empty());
        assert!(state.vcslog_mini_details_getter.is_empty());
        assert!(state.vcslog_commit_details_getter.is_empty());
        assert_eq!(state.vcslog_refresher.current_version(), 0);

        // 通过 AppState 的 cache 写入一条 metadata，Filterer 须能命中（证明共享同一实例）
        use crate::vcslog::api::types::{
            CommitHash, TimedVcsCommit, VcsCommitMetadata, VcsRoot, VcsShortCommitDetails, VcsUser,
        };
        let user = VcsUser {
            name: "Alice".to_string(),
            email: "alice@example.com".to_string(),
        };
        state.vcslog_top_commits_cache.add(VcsCommitMetadata {
            short: VcsShortCommitDetails {
                commit: TimedVcsCommit::new(CommitHash("c1".to_string()), vec![], 1000),
                repo_id: VcsRoot("repo".to_string()),
                subject: "subject c1".to_string(),
                author: user.clone(),
                committer: user.clone(),
                author_time: 1000,
                commit_time: 1000,
            },
            full_message: "full message c1".to_string(),
        });
        assert_eq!(state.vcslog_top_commits_cache.len(), 1);

        let result = state
            .vcslog_filterer
            .filter_memory(&crate::vcslog::VcsLogFilter {
                author: vec![user],
                ..Default::default()
            })
            .await;
        assert_eq!(
            result.filter_kind,
            crate::vcslog::FilterKind::Memory,
            "Filterer 应读到 AppState 共享的 TopCommitsCache"
        );
        assert_eq!(result.matching_hashes.len(), 1);

        // 数据层版本号递增（按 repo 分片：update_refs 作用于指定 repo）
        state
            .vcslog_data
            .write()
            .await
            .get_or_create("repo")
            .update_refs(vec![]);
        assert_eq!(
            state.vcslog_data.read().await.get("repo").unwrap().version,
            1
        );
        // 未注册的 repo 不产生数据（隔离性）
        assert!(state.vcslog_data.read().await.get("other-repo").is_none());
    }

    /// P0-3 回归保护：vcslog_show_in_editor 默认 true。
    /// 用 #[tokio::test]：isolated_state 构造 IndexingService 时 tokio::spawn 需要 runtime。
    #[tokio::test]
    async fn vcslog_show_in_editor_default_true() {
        let state = isolated_state(true);
        assert!(
            state
                .vcslog_show_in_editor
                .load(std::sync::atomic::Ordering::SeqCst),
            "默认 vcslog_show_in_editor 应为 true（Rebased 行为）"
        );
    }

    /// P0-4 回归保护：持久化配置 `vcslog_show_in_editor=false` 启动即生效。
    ///
    /// 原实现用 `DEFAULT_VCSLOG_SHOW_IN_EDITOR` 常量初始化，忽略 config 值，
    /// 用户 PUT 写 config.toml=false 后重启仍返回 true。
    #[tokio::test]
    async fn vcslog_show_in_editor_reads_config() {
        let config = AppConfig {
            vcslog_show_in_editor: false,
            ..Default::default()
        };
        let state = isolated_state_with_config(true, config);
        assert!(
            !state
                .vcslog_show_in_editor
                .load(std::sync::atomic::Ordering::SeqCst),
            "应从 config.vcslog_show_in_editor=false 初始化（而非默认常量 true）"
        );
    }

    /// 3.5.3 回归保护：git_non_modal_commit 默认 false（模态提交）。
    #[tokio::test]
    async fn git_non_modal_commit_defaults_to_modal() {
        let state = isolated_state(true);
        assert!(
            !state.git_non_modal_commit(),
            "默认 git_non_modal_commit=false 表示启用模态提交（对齐 Rebased）"
        );
    }

    /// 3.5.3 回归保护：持久化配置 `git_non_modal_commit=true` 启动即生效（无模态）。
    #[tokio::test]
    async fn git_non_modal_commit_reads_config_and_switches_at_runtime() {
        let config = AppConfig {
            git_non_modal_commit: true,
            ..Default::default()
        };
        let state = isolated_state_with_config(true, config);
        assert!(
            state.git_non_modal_commit(),
            "应从 config 初始化（而非默认常量）"
        );
        // 运行时切换立即生效（PUT /settings/general 语义）
        state.set_git_non_modal_commit(false);
        assert!(!state.git_non_modal_commit());
        state.set_git_non_modal_commit(true);
        assert!(state.git_non_modal_commit());
    }

    /// N-7：cancel_refresh_task 幂等——句柄为空时重复调用不 panic。
    #[tokio::test]
    async fn cancel_refresh_task_is_idempotent() {
        let state = isolated_state(false);
        state.cancel_refresh_task();
        state.cancel_refresh_task();
        assert!(
            state.refresh_task.lock().unwrap().is_none(),
            "重复取消后句柄槽位应仍为空"
        );
    }

    /// 审计 R6：变更事件广播——seq 单调递增、路径归一化、无订阅者不 panic。
    #[tokio::test]
    async fn publish_change_increments_seq_and_broadcasts() {
        let (tx, _rx0) = tokio::sync::broadcast::channel(8);
        let tx = Arc::new(tx);
        let seq = Arc::new(AtomicU64::new(0));
        let mut rx = tx.subscribe();

        publish_change(
            &tx,
            &seq,
            "proj-1",
            std::path::Path::new("src\\a.rs"),
            crate::vfs::VfsEventKind::Modify,
        );
        let ev = rx.recv().await.expect("应收到第一条事件");
        assert_eq!(ev.seq, 1, "序号从 1 开始");
        assert_eq!(ev.project_key, "proj-1");
        assert_eq!(ev.kind, "modify");
        assert_eq!(ev.path, "src/a.rs", "路径分隔符应归一化为 /");

        publish_change(
            &tx,
            &seq,
            "proj-1",
            std::path::Path::new("b.txt"),
            crate::vfs::VfsEventKind::Create,
        );
        assert_eq!(rx.recv().await.unwrap().seq, 2, "序号单调递增");
        assert_eq!(seq.load(Ordering::SeqCst), 2);

        // 无订阅者时仍自增序号且不 panic（前端未连 SSE 的正常场景）
        drop(rx);
        publish_change(
            &tx,
            &seq,
            "proj-2",
            std::path::Path::new("c.txt"),
            crate::vfs::VfsEventKind::Remove,
        );
        assert_eq!(seq.load(Ordering::SeqCst), 3);
    }

    /// 审计 R6：AppState 构造后事件总线已接线（fixture 与生产同构）。
    #[tokio::test]
    async fn app_state_exposes_change_event_bus() {
        let state = isolated_state(false);
        assert_eq!(state.change_seq.load(Ordering::SeqCst), 0);
        // 广播通道即使无订阅者也可用（send 返回 Err 属正常）
        let _rx = state.vfs_events.subscribe();
        publish_change(
            &state.vfs_events,
            &state.change_seq,
            "p",
            std::path::Path::new("x"),
            crate::vfs::VfsEventKind::Create,
        );
        assert_eq!(state.change_seq.load(Ordering::SeqCst), 1);
    }
}
