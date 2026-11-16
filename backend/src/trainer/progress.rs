//! 课程进度持久化 — 持久化到 `<config_dir>/trainer-progress.json`。
//!
//! 对齐 Rebased 课程进度持久化到应用级配置的行为。
//! 架构决策：使用 config_dir（尊重 HEIMDALL_CONFIG_PATH 隔离），
//! JSON 格式 + 原子保存（temp 文件 + rename）。

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tokio::fs;

use super::courses;

/// 课程进度持久化数据。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TrainerProgressStore {
    /// 课程 ID → 进度。
    #[serde(flatten)]
    pub courses: HashMap<String, CourseProgress>,
}

/// 单节课程的进度。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CourseProgress {
    /// 是否已完成。
    pub completed: bool,
    /// 当前步骤索引（从 0 开始）。
    pub current_step: usize,
    /// 总步骤数（课程定义时的快照）。
    pub total_steps: usize,
}

impl CourseProgress {
    pub fn new(total_steps: usize) -> Self {
        Self {
            completed: false,
            current_step: 0,
            total_steps,
        }
    }
}

/// 进度文件路径。
fn progress_path() -> PathBuf {
    crate::config::AppConfig::config_dir().join("trainer-progress.json")
}

/// 加载进度（文件不存在时返回空 store）。
pub async fn load() -> TrainerProgressStore {
    let path = progress_path();
    match fs::read_to_string(&path).await {
        Ok(content) => serde_json::from_str(&content).unwrap_or_default(),
        Err(_) => TrainerProgressStore::default(),
    }
}

/// 原子保存进度（temp + rename）。
pub async fn save(store: &TrainerProgressStore) -> Result<(), String> {
    let path = progress_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .await
            .map_err(|e| e.to_string())?;
    }
    let content = serde_json::to_string_pretty(store).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, content).await.map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).await.map_err(|e| e.to_string())?;
    Ok(())
}

/// 获取所有课程的进度摘要。
pub async fn get_all_progress() -> Vec<super::CourseProgressSummary> {
    let store = load().await;
    let courses = super::courses::all_courses();
    courses
        .iter()
        .map(|course| {
            let progress = store
                .courses
                .get(&course.id)
                .cloned()
                .unwrap_or_else(|| CourseProgress::new(course.steps.len()));
            super::CourseProgressSummary {
                course_id: course.id.clone(),
                completed: progress.completed,
                current_step: progress.current_step,
                total_steps: progress.total_steps,
            }
        })
        .collect()
}

/// 更新课程进度（设置当前步骤）。
pub async fn update_step(course_id: &str, step: usize) -> Result<(), String> {
    let mut store = load().await;
    let course = super::CourseId::from_str_lossy(course_id);
    let total = match &course {
        Some(id) => super::courses::get_course(id).steps.len(),
        None => return Err(format!("未知课程 ID: {course_id}")),
    };
    let progress = store
        .courses
        .entry(course_id.to_string())
        .or_insert_with(|| CourseProgress::new(total));
    progress.current_step = step.min(total);
    progress.total_steps = total;
    if progress.current_step >= total.saturating_sub(1) {
        progress.completed = true;
    }
    save(&store).await
}

/// 标记课程完成。
pub async fn mark_completed(course_id: &str) -> Result<(), String> {
    let mut store = load().await;
    let course = super::CourseId::from_str_lossy(course_id);
    let total = match &course {
        Some(id) => super::courses::get_course(id).steps.len(),
        None => return Err(format!("未知课程 ID: {course_id}")),
    };
    let progress = store
        .courses
        .entry(course_id.to_string())
        .or_insert_with(|| CourseProgress::new(total));
    progress.completed = true;
    progress.current_step = total.saturating_sub(1);
    progress.total_steps = total;
    save(&store).await
}

/// 重置课程进度。
pub async fn reset_progress(course_id: &str) -> Result<(), String> {
    let mut store = load().await;
    let course = super::CourseId::from_str_lossy(course_id);
    let total = match &course {
        Some(id) => super::courses::get_course(id).steps.len(),
        None => return Err(format!("未知课程 ID: {course_id}")),
    };
    store
        .courses
        .insert(course_id.to_string(), CourseProgress::new(total));
    save(&store).await
}

/// 重置所有课程进度。
pub async fn reset_all() -> Result<(), String> {
    let store = TrainerProgressStore::default();
    save(&store).await
}
