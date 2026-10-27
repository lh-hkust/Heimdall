use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::locks::LockRegistry;
use crate::model::ProjectInfo;
use crate::process::GitExecutor;
use crate::credential::CredentialStoreManager;
use crate::vfs::VirtualFileSystem;
use crate::indexing::IndexingService;
use crate::diff::DiffManager;
use crate::vcslog::VcsLogProvider;

/// Shared application state.
pub struct AppState {
    pub locks: LockRegistry,
    pub csrf_token: String,
    /// 最近项目列表最大长度（从 AppConfig 读取）
    pub max_recent_projects: usize,
    /// Recent projects file: ~/.heimdall/projects.json
    pub projects_path: PathBuf,
    /// 应用生命周期阶段（AtomicU8 编码，供 /api/health 暴露运行时阶段）。
    pub phase: Arc<AtomicU8>,
    /// 虚拟文件系统（T0: 3.1.3）—— 文件元数据缓存 + 变更监听。
    pub vfs: Arc<VirtualFileSystem>,
    /// Git 命令执行器（T0: 3.1.4）—— 持有信号量与 ProcessExecutor。
    pub git_executor: Arc<GitExecutor>,
    /// 凭证存储管理器（T0: 3.1.5）—— OS keychain 集成 + GIT_ASKPASS 回调。
    pub credential_store: Arc<CredentialStoreManager>,
    /// 文件索引服务（3.2.3）—— trigram 索引 + 全量扫描 + 增量更新。
    pub indexing_service: Arc<IndexingService>,
    /// Diff 框架管理器（3.3.3）—— Diff 数据模型 / 算法 / 缓存协调。
    pub diff_manager: Arc<DiffManager>,
    /// GitRepository 多仓库管理器（3.3.1 git-repo-model）—— 维护 ProjectId → GitRepository 映射。
    pub git_repo_manager: Arc<git_repo::GitRepositoryManager>,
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
    /// 60s 定期刷新任务的 JoinHandle（N-7 修复：shutdown 时可取消，避免后台任务悬挂）。
    pub refresh_task: RefreshTaskHandle,
    /// VFS GitDir sink 刷新任务的在跑项目集合（D-R3-6 修复：同一项目同时只跑 1 个 refresh）。
    pub git_refresh_inflight: GitRefreshInflight,
}

/// 60s 定期刷新任务的句柄槽位（N-7：shutdown 钩子 abort）。
pub type RefreshTaskHandle = Arc<std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>>;

/// GitDir sink 刷新任务的按项目节流槽位（D-R3-6：事件合并）。
#[derive(Default)]
pub struct GitRefreshSlots {
    /// 当前有刷新任务在跑的项目
    inflight: HashSet<String>,
    /// 在跑期间又收到事件的项目（完成后补跑一次，避免事件被吞掉后状态滞后）
    pending: HashSet<String>,
}

/// 同一项目在跑的 GitDir sink 刷新任务槽位句柄（D-R3-6：事件合并节流）。
pub type GitRefreshInflight = Arc<std::sync::Mutex<GitRefreshSlots>>;

/// GitDir sink 刷新任务的合并节流守卫（D-R3-6）。
///
/// 构造时把 project_id 放入 inflight 集合，Drop 时移除——即使任务 panic
/// 或被 abort，也不会让该项目的后续事件被永久跳过。
pub struct GitRefreshGuard {
    project_id: String,
    inflight: GitRefreshInflight,
}

impl GitRefreshGuard {
    /// 尝试占用某项目的刷新名额（D-R3-6）。
    ///
    /// - 返回 `Some(guard)`：本项目当前无任务在跑，调用方可以执行 refresh
    /// - 返回 `None`：已有任务在跑；本次事件被合并，同时登记 pending 让在跑任务
    ///   完成后再补跑一次（保证合并窗口内到达的事件不会丢）
    pub fn try_acquire(inflight: &GitRefreshInflight, project_id: &str) -> Option<Self> {
        let mut slots = inflight.lock().unwrap_or_else(|e| e.into_inner());
        if !slots.inflight.insert(project_id.to_string()) {
            slots.pending.insert(project_id.to_string());
            return None;
        }
        Some(Self {
            project_id: project_id.to_string(),
            inflight: inflight.clone(),
        })
    }

    /// 本次刷新是否还有被合并的事件需要补跑一次（D-R3-6）。
    ///
    /// 在 guard 存活期间（任务仍在跑）调用；有 pending 时取出并返回 true，
    /// 调用方应再执行一次 refresh 以覆盖合并窗口内到达的事件。
    pub fn take_pending(&self) -> bool {
        let mut slots = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
        slots.pending.remove(&self.project_id)
    }
}

impl Drop for GitRefreshGuard {
    fn drop(&mut self) {
        let mut slots = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
        slots.inflight.remove(&self.project_id);
        // 释放名额时丢弃残留 pending（本轮任务已结束，后续事件会重新抢占名额）
        slots.pending.remove(&self.project_id);
    }
}

/// Recent projects persistence (Phase 1 minimal: last N paths).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectsFile {
    pub projects: Vec<ProjectInfo>,
}

impl AppState {
    /// 构造 AppState（从 AppConfig 读取 max_recent_projects）。
    pub fn new_with_config(config: &crate::config::AppConfig) -> Arc<Self> {
        let token = generate_token();
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let heimdall_dir = home.join(".heimdall");
        if let Err(e) = std::fs::create_dir_all(&heimdall_dir) {
            eprintln!("Heimdall: 创建配置目录 {:?} 失败: {e}", heimdall_dir);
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
        // 3.3.1 git-repo-model：GitRepositoryManager 多仓库映射（初始为空，POST /api/projects 时填充）
        let git_repo_manager = Arc::new(git_repo::GitRepositoryManager::new());
        // 3.3.4-a VcsLog 框架：注入 MockVcsLogProvider（3.4.2 前用，对齐 D25 决策）。
        // 3.4.2 交付时替换为 GitLogProvider 实例，AppState 构造点单点修改。
        let vcslog_provider: Arc<dyn VcsLogProvider> = Arc::from(crate::vcslog::mock_provider());
        // 3.3.4-a VcsLog 数据层：TopCommitsCache 单实例共享给 Filterer（P0-2 修复：
        // 数据层注入 AppState，6 个端点不再直接绕过数据层调 provider）。
        let vcslog_top_commits_cache = Arc::new(crate::vcslog::TopCommitsCache::new());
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
            projects_path: heimdall_dir.join("projects.json"),
            phase: Arc::new(AtomicU8::new(crate::lifecycle::AppPhase::Init.as_u8())),
            vfs,
            git_executor,
            credential_store,
            indexing_service,
            diff_manager,
            git_repo_manager,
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
            refresh_task,
            git_refresh_inflight: Arc::new(std::sync::Mutex::new(GitRefreshSlots::default())),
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

    /// 尝试获取某项目的 GitDir sink 刷新"在跑"名额（D-R3-6 事件合并）。
    ///
    /// 返回 `Some(guard)` 表示可以执行 refresh；返回 `None` 表示该项目已有任务在跑，
    /// 本次事件应直接跳过（合并到在跑任务的下一次状态读取）。
    /// guard Drop 时自动释放名额。
    pub fn try_begin_git_refresh(
        &self,
        project_id: &str,
    ) -> Option<GitRefreshGuard> {
        GitRefreshGuard::try_acquire(&self.git_refresh_inflight, project_id)
    }

    /// 设置当前生命周期阶段。
    pub fn set_phase(&self, phase: crate::lifecycle::AppPhase) {
        self.phase.store(phase.as_u8(), Ordering::SeqCst);
    }

    /// 读取当前生命周期阶段。
    pub fn phase(&self) -> crate::lifecycle::AppPhase {
        crate::lifecycle::AppPhase::from_u8(self.phase.load(Ordering::SeqCst))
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
        let tmp = self.projects_path.with_extension("json.tmp");
        tokio::fs::write(&tmp, data)
            .await
            .map_err(|e| crate::error::AppError::internal(format!("写入项目列表失败: {e}")))?;
        tokio::fs::rename(&tmp, &self.projects_path)
            .await
            .map_err(|e| crate::error::AppError::internal(format!("更新项目列表失败: {e}")))?;
        Ok(())
    }

    /// Upsert a project into the recent list (most-recent first, capped).
    pub async fn upsert_recent_project(&self, project: ProjectInfo) -> crate::error::AppResult<()> {
        let mut list = self.read_projects().await;
        list.retain(|p| p.id != project.id);
        list.insert(0, project);
        list.truncate(self.max_recent_projects);
        self.save_projects(list).await
    }

    /// 从最近列表中移除指定项目。
    pub async fn remove_project(&self, id: &str) -> crate::error::AppResult<()> {
        let mut list = self.read_projects().await;
        list.retain(|p| p.id != id);
        self.save_projects(list).await
    }
}

fn generate_token() -> String {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    let token: String = (0..32)
        .map(|_| {
            let idx = rng.gen_range(0..16);
            format!("{:x}", idx)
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
    fn isolated_state_with_config(_store_in_root: bool, config: AppConfig) -> Arc<AppState> {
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
            phase: Arc::new(AtomicU8::new(crate::lifecycle::AppPhase::Init.as_u8())),
            vfs,
            git_executor: git_executor.clone(),
            credential_store: Arc::new(crate::credential::CredentialStoreManager::new()),
            indexing_service,
            diff_manager: Arc::new(crate::diff::DiffManager::new(git_executor)),
            git_repo_manager: Arc::new(git_repo::GitRepositoryManager::new()),
            vcslog_provider: Arc::from(crate::vcslog::mock_provider()),
            vcslog_data: Arc::new(tokio::sync::RwLock::new(crate::vcslog::VcsLogDataStore::new())),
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
            // 测试 fixture 不启动 60s 刷新任务（无 tokio runtime 依赖），句柄为空
            refresh_task: Arc::new(std::sync::Mutex::new(None)),
            git_refresh_inflight: Arc::new(std::sync::Mutex::new(GitRefreshSlots::default())),
        })
    }

    static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn make_project(id: &str, dot_idea: Option<PathBuf>) -> ProjectInfo {
        ProjectInfo {
            id: id.to_string(),
            path: format!("/tmp/project-{}", id),
            name: format!("project-{}", id),
            branch: None,
            clean: true,
            is_git_repo: false,
            last_opened: 0,
            dot_idea,
            git_repository_root: None,
            default_module: None,
        }
    }

    /// remove_project 移除已存在项目不报错。
    #[tokio::test]
    async fn remove_project_existing_succeeds() {
        let state = isolated_state(true);
        let p = make_project("p1", Some(PathBuf::from("/tmp/project-p1/.idea")));
        state.upsert_recent_project(p).await.expect("插入项目");
        state.remove_project("p1").await.expect("移除项目");
    }

    /// remove_project 移除不存在的项目不报错。
    #[tokio::test]
    async fn remove_nonexistent_project_succeeds() {
        let state = isolated_state(false);
        state.remove_project("nonexistent").await.expect("移除不存在的项目应不报错");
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
        let mut config = AppConfig::default();
        config.vcslog_show_in_editor = false;
        let state = isolated_state_with_config(true, config);
        assert!(
            !state
                .vcslog_show_in_editor
                .load(std::sync::atomic::Ordering::SeqCst),
            "应从 config.vcslog_show_in_editor=false 初始化（而非默认常量 true）"
        );
    }

    /// D-R3-6：同一项目同时只允许一个 sink 刷新任务（后续事件被合并跳过）；
    /// guard 释放后下一个事件可再次获得名额。
    #[tokio::test]
    async fn git_refresh_merge_throttle_per_project() {
        let state = isolated_state(false);
        let guard = state
            .try_begin_git_refresh("p1")
            .expect("首次应获得刷新名额");
        assert!(
            state.try_begin_git_refresh("p1").is_none(),
            "同一项目已有任务在跑时，后续事件必须被合并跳过"
        );
        // 不同项目互不影响（per-project keying）
        let other = state
            .try_begin_git_refresh("p2")
            .expect("不同项目应独立获得名额");
        drop(other);
        drop(guard);
        assert!(
            state.try_begin_git_refresh("p1").is_some(),
            "guard Drop 后应释放名额，允许下一轮事件触发刷新"
        );
    }

    /// D-R3-6：guard 在 panic 展开时也释放名额（Drop 语义），不会永久阻塞该项目。
    #[tokio::test]
    async fn git_refresh_guard_released_on_panic() {
        let state = isolated_state(false);
        let inflight = state.git_refresh_inflight.clone();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _g = state.try_begin_git_refresh("p1").expect("获得名额");
            panic!("模拟 sink 任务 panic");
        }));
        assert!(result.is_err(), "闭包应 panic");
        let slots = inflight.lock().unwrap();
        assert!(
            slots.inflight.is_empty() && slots.pending.is_empty(),
            "panic 展开时 GitRefreshGuard Drop 应清除 inflight/pending 记录"
        );
        drop(slots);
        assert!(state.try_begin_git_refresh("p1").is_some(), "panic 后名额应可重新获取");
    }

    /// D-R3-6：刷新进行中到达的事件登记为 pending，任务完成前可取出补跑一次，
    /// 不会因为合并窗口而永久丢失状态更新。
    #[tokio::test]
    async fn git_refresh_pending_replayed_after_inflight() {
        let state = isolated_state(false);
        let guard = state.try_begin_git_refresh("p1").expect("首次获得名额");
        assert!(
            state.try_begin_git_refresh("p1").is_none(),
            "在跑期间的事件应被合并（跳过）"
        );
        assert!(guard.take_pending(), "被合并的事件应登记 pending 并可取出补跑");
        assert!(!guard.take_pending(), "pending 只能补跑一次");
        drop(guard);
        assert!(
            state.try_begin_git_refresh("p1").is_some(),
            "guard 释放后名额应可重新获取"
        );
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
}
