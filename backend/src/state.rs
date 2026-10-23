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
    /// 是否启用文件索引（从 AppConfig.indexing 读取，运行时可改）。
    pub indexing_enabled: Arc<std::sync::atomic::AtomicBool>,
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
        let indexing_enabled = Arc::new(std::sync::atomic::AtomicBool::new(config.indexing));
        // P0-1 修复：接线 VFS watcher → IndexingService 增量更新（注册 file change sink）
        indexing_service.register_vfs_sink(&vfs);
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
            indexing_enabled,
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

    /// 从最近列表中移除指定项目，返回被移除项目的 dot_idea 路径（供注销清理提示）。
    pub async fn remove_project(&self, id: &str) -> crate::error::AppResult<Option<PathBuf>> {
        let mut list = self.read_projects().await;
        let removed = list.iter().find(|p| p.id == id).cloned();
        list.retain(|p| p.id != id);
        self.save_projects(list).await?;
        Ok(removed.and_then(|p| p.dot_idea))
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
