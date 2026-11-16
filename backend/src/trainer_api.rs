//! Git Features Trainer HTTP 路由（阶段 4 · 3.5.4）。
//!
//! 路由分组：
//! - GET  /trainer/courses           — 所有课程定义列表
//! - GET  /trainer/courses/:id       — 单节课程定义
//! - GET  /trainer/progress          — 所有课程进度
//! - GET  /trainer/progress/:id      — 单节课程进度
//! - PUT  /trainer/progress/:id       — 更新课程进度（设置当前步骤）
//! - POST /trainer/progress/:id/complete — 标记课程完成
//! - POST /trainer/progress/:id/reset — 重置课程进度
//! - POST /trainer/progress/reset-all — 重置所有课程进度
//! - POST /trainer/sample-project     — 在指定路径创建示例项目
//! - GET  /trainer/git-available      — 检查 Git 是否可用
//!
//! 约定（与既有端点一致）：
//! - 写端点必须调用 [`check_csrf_and_host`]（Host + CSRF 双校验）；
//! - 错误统一走 [`AppError`]；
//! - 课程定义是静态数据，直接从 `courses::all_courses()` 返回。

use std::sync::Arc;

use axum::extract::{Path as AxumPath, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::api::check_csrf_and_host;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::trainer::{
    self, courses, progress, sample_project, AllProgress, CourseDefinition, CourseProgressSummary,
};

/// Trainer 路由表（由 `api::router()` merge）。
pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/trainer/courses", get(list_courses))
        .route("/trainer/courses/:id", get(get_course))
        .route("/trainer/progress", get(get_all_progress))
        .route("/trainer/progress/:id", get(get_progress))
        .route("/trainer/progress/:id", put(update_progress))
        .route("/trainer/progress/:id/complete", post(complete_course))
        .route("/trainer/progress/:id/reset", post(reset_course))
        .route("/trainer/progress/reset-all", post(reset_all_progress))
        .route("/trainer/sample-project", post(create_sample_project))
        .route("/trainer/git-available", get(check_git_available))
}

/// GET /api/trainer/courses — 所有课程定义列表。
async fn list_courses(headers: HeaderMap) -> AppResult<Json<Vec<CourseDefinition>>> {
    crate::check_host(&headers)?;
    Ok(Json(courses::all_courses()))
}

/// GET /api/trainer/courses/:id — 单节课程定义。
async fn get_course(
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> AppResult<Json<CourseDefinition>> {
    crate::check_host(&headers)?;
    let course_id = trainer::CourseId::from_str_lossy(&id)
        .ok_or_else(|| AppError::not_found(&format!("课程不存在: {id}")))?;
    Ok(Json(courses::get_course(&course_id)))
}

/// GET /api/trainer/progress — 所有课程进度。
async fn get_all_progress(headers: HeaderMap) -> AppResult<Json<AllProgress>> {
    crate::check_host(&headers)?;
    let courses_progress = progress::get_all_progress().await;
    Ok(Json(AllProgress {
        courses: courses_progress,
    }))
}

/// GET /api/trainer/progress/:id — 单节课程进度。
async fn get_progress(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> AppResult<Json<CourseProgressSummary>> {
    crate::check_host(&headers)?;
    let _ = &state; // 保留 State 参数以匹配路由签名（未来可能用到 git_executor）
    let all = progress::get_all_progress().await;
    all.into_iter()
        .find(|p| p.course_id == id)
        .map(Json)
        .ok_or_else(|| AppError::not_found(&format!("课程进度不存在: {id}")))
}

/// PUT /api/trainer/progress/:id — 更新课程进度。
#[derive(Debug, Deserialize)]
struct UpdateProgressReq {
    step: usize,
}

async fn update_progress(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpdateProgressReq>,
) -> AppResult<Json<serde_json::Value>> {
    check_csrf_and_host(&state, &headers)?;
    progress::update_step(&id, req.step)
        .await
        .map_err(|e| AppError::internal(format!("更新进度失败: {e}")))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// POST /api/trainer/progress/:id/complete — 标记课程完成。
async fn complete_course(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> AppResult<Json<serde_json::Value>> {
    check_csrf_and_host(&state, &headers)?;
    progress::mark_completed(&id)
        .await
        .map_err(|e| AppError::internal(format!("标记完成失败: {e}")))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// POST /api/trainer/progress/:id/reset — 重置课程进度。
async fn reset_course(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> AppResult<Json<serde_json::Value>> {
    check_csrf_and_host(&state, &headers)?;
    progress::reset_progress(&id)
        .await
        .map_err(|e| AppError::internal(format!("重置进度失败: {e}")))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// POST /api/trainer/progress/reset-all — 重置所有课程进度。
async fn reset_all_progress(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Json<serde_json::Value>> {
    check_csrf_and_host(&state, &headers)?;
    progress::reset_all()
        .await
        .map_err(|e| AppError::internal(format!("重置所有进度失败: {e}")))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// POST /api/trainer/sample-project — 在指定路径创建示例项目。
#[derive(Debug, Deserialize)]
struct CreateSampleProjectReq {
    path: String,
}

#[derive(Debug, Serialize)]
struct CreateSampleProjectResponse {
    path: String,
    ok: bool,
}

async fn create_sample_project(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CreateSampleProjectReq>,
) -> AppResult<Json<CreateSampleProjectResponse>> {
    check_csrf_and_host(&state, &headers)?;
    let repo_root = std::path::PathBuf::from(&req.path);
    sample_project::create_sample_repo(&state.git_executor, &repo_root).await?;
    Ok(Json(CreateSampleProjectResponse {
        path: req.path,
        ok: true,
    }))
}

/// GET /api/trainer/git-available — 检查 Git 是否可用。
async fn check_git_available(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Json<serde_json::Value>> {
    crate::check_host(&headers)?;
    let available = sample_project::check_git_available(&state.git_executor).await;
    Ok(Json(serde_json::json!({ "available": available })))
}
