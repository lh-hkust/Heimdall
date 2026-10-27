use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::locks::LockRegistry;
use crate::model::ProjectInfo;
use crate::process::GitExecutor;
use crate::credential::CredentialStoreManager;
use crate::vfs::VirtualFileSystem;
use crate::indexing::IndexingService;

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
    /// 是否将项目级配置存储到项目根目录的 .idea/（3.2.4 配置中心化）。
    /// 从 AppConfig 初始化，PUT /api/settings/general 时运行时更新（AtomicBool 支持并发读）。
    pub store_project_settings_in_project_root: Arc<AtomicBool>,
    /// 文件索引服务（3.2.3）—— trigram 索引 + 全量扫描 + 增量更新。
    pub indexing_service: Arc<IndexingService>,
    /// GitRepository 多仓库管理器（3.3.1 git-repo-model）—— 维护 ProjectId → GitRepository 映射。
    pub git_repo_manager: Arc<git_repo::GitRepositoryManager>,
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
        // P0-1 修复：接线 VFS watcher → IndexingService 增量更新（注册 file change sink）
        indexing_service.register_vfs_sink(&vfs);
        // 3.3.1 git-repo-model：GitRepositoryManager 多仓库映射（初始为空，POST /api/projects 时填充）
        let git_repo_manager = Arc::new(git_repo::GitRepositoryManager::new());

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
            store_project_settings_in_project_root: Arc::new(AtomicBool::new(
                config.store_project_settings_in_project_root,
            )),
            indexing_service,
            git_repo_manager,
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

    /// 读取 store_project_settings_in_project_root 设置值。
    pub fn store_project_settings_in_project_root(&self) -> bool {
        self.store_project_settings_in_project_root.load(Ordering::SeqCst)
    }

    /// 更新 store_project_settings_in_project_root 设置值（运行时切换，PUT /api/settings/general 调用）。
    pub fn set_store_project_settings_in_project_root(&self, value: bool) {
        self.store_project_settings_in_project_root.store(value, Ordering::SeqCst);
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

    /// 从最近列表中移除指定项目，返回被移除项目的全局配置子目录路径（供注销清理提示）。
    ///
    /// **仅配置中心化模式（store_project_settings_in_project_root == false）** 返回 `Some(dot_idea)`。
    /// 默认模式下 `dot_idea` 指向 `<project_root>/.idea/`——删除它会破坏用户项目根目录的真实 IDEA 配置，
    /// 必须返回 `None` 让前端不弹清理对话框（P0-2 修复：默认模式误删项目根 .idea）。
    pub async fn remove_project(&self, id: &str) -> crate::error::AppResult<Option<PathBuf>> {
        let mut list = self.read_projects().await;
        let removed = list.iter().find(|p| p.id == id).cloned();
        list.retain(|p| p.id != id);
        self.save_projects(list).await?;
        // 仅配置中心化模式返回非 null——默认模式 dot_idea 指向项目根 .idea，
        // 删除会破坏用户 IDEA 配置，必须返回 None（对齐 spec A6b「仅配置中心化模式下返回非 null」）。
        let store_in_root = self.store_project_settings_in_project_root();
        Ok(removed.and_then(|p| {
            if store_in_root {
                None
            } else {
                p.dot_idea
            }
        }))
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
        let tmp_dir = std::env::temp_dir().join(format!(
            "heimdall-state-test-{}-{}",
            std::process::id(),
            TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&tmp_dir).expect("创建临时目录");
        let projects_path = tmp_dir.join("projects.json");
        let config = AppConfig::default();
        let token = generate_token();
        let vfs = crate::vfs::VirtualFileSystem::new(crate::vfs::DEFAULT_VFS_CACHE_TTL_SECS);
        let indexing_service = crate::indexing::IndexingService::new(config.indexing);
        indexing_service.register_vfs_sink(&vfs);
        Arc::new(AppState {
            locks: crate::locks::LockRegistry::new(),
            csrf_token: token,
            max_recent_projects: config.max_recent_projects,
            projects_path,
            phase: Arc::new(AtomicU8::new(crate::lifecycle::AppPhase::Init.as_u8())),
            vfs,
            git_executor: Arc::new(crate::process::GitExecutor::new()),
            credential_store: Arc::new(crate::credential::CredentialStoreManager::new()),
            store_project_settings_in_project_root: Arc::new(AtomicBool::new(store_in_root)),
            indexing_service,
            git_repo_manager: Arc::new(git_repo::GitRepositoryManager::new()),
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

    /// P0-2 验证：默认模式（store_in_root=true）下 remove_project 返回 None，
    /// 即使 ProjectInfo.dot_idea = Some(root/.idea) 也不返回（避免误删项目根 .idea）。
    #[tokio::test]
    async fn remove_project_default_mode_returns_none() {
        let state = isolated_state(true);
        let p = make_project("p1", Some(PathBuf::from("/tmp/project-p1/.idea")));
        state.upsert_recent_project(p).await.expect("插入项目");
        let orphaned = state.remove_project("p1").await.expect("移除项目");
        assert!(
            orphaned.is_none(),
            "默认模式应返回 None（避免误删项目根 .idea）—— P0-2 修复"
        );
    }

    /// P0-2 验证：配置中心化模式（store_in_root=false）下 remove_project 返回 Some(dot_idea)。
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
            "配置中心化模式应返回 Some(dot_idea) 供清理 —— P0-2 修复"
        );
    }

    /// P0-2 验证：配置中心化模式下 dot_idea = None 仍返回 None（降级场景）。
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
