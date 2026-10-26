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
