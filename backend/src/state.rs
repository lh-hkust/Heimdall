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

        // P0-1 修复（D8 + A4.5）：启动定期主动刷新任务（每 60s 兜底 VFS notify 事件丢失）
        //
        // 兜底场景：VFS notify 可能因 OS 资源限制 / notify crate 内部错误 / 时序竞态导致
        // `.git/` 变化事件丢失。定期刷新所有 GitRepository 状态作为兜底，确保前端
        // GET /api/repositories/:id/* 不停留在旧 state。
        //
        // tokio::spawn 在 current_thread flavor 下要求 Future: Send——GitRepositoryManager +
        // GitExecutor 都是 Send + Sync（Arc<dyn GitCommandRunner> 满足 Send + Sync）。
        let manager_for_task = git_repo_manager.clone();
        let executor_for_task = git_executor.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
            interval.tick().await; // 跳过首次立即触发（启动时刻已 refresh_state）
            loop {
                interval.tick().await;
                manager_for_task
                    .refresh_all_repos(executor_for_task.as_ref())
                    .await;
            }
        });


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
        })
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
    fn isolated_state(_store_in_root: bool) -> Arc<AppState> {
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
        let git_executor = Arc::new(crate::process::GitExecutor::new());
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
}
