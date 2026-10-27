use axum::http::StatusCode;

/// Unified error type: carries a stable code and an HTTP status mapping.
/// Serialized as `{ "error": { "code": "...", "message": "..." } }`.
#[derive(Debug, Clone)]
pub struct AppError {
    code: &'static str,
    message: String,
    status: StatusCode,
}

impl AppError {
    fn new(code: &'static str, message: impl Into<String>, status: StatusCode) -> Self {
        Self {
            code,
            message: message.into(),
            status,
        }
    }

    pub fn invalid_path(msg: impl Into<String>) -> Self {
        Self::new("INVALID_PATH", msg, StatusCode::BAD_REQUEST)
    }
    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::new("BAD_REQUEST", msg, StatusCode::BAD_REQUEST)
    }
    /// 文件过大——413 Payload Too Large（编辑器读取超限文件时使用，
    /// 与前端 400/413 双状态码兜底兼容）
    pub fn payload_too_large(msg: impl Into<String>) -> Self {
        Self::new("PAYLOAD_TOO_LARGE", msg, StatusCode::PAYLOAD_TOO_LARGE)
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::new("NOT_FOUND", msg, StatusCode::NOT_FOUND)
    }
    pub fn not_a_git_repo(msg: impl Into<String>) -> Self {
        Self::new("NOT_A_GIT_REPO", msg, StatusCode::UNPROCESSABLE_ENTITY)
    }
    pub fn empty_repo(msg: impl Into<String>) -> Self {
        Self::new("EMPTY_REPO", msg, StatusCode::UNPROCESSABLE_ENTITY)
    }
    pub fn branch_not_found(msg: impl Into<String>) -> Self {
        Self::new("BRANCH_NOT_FOUND", msg, StatusCode::NOT_FOUND)
    }
    pub fn branch_exists(msg: impl Into<String>) -> Self {
        Self::new("BRANCH_EXISTS", msg, StatusCode::CONFLICT)
    }
    pub fn tag_exists(msg: impl Into<String>) -> Self {
        Self::new("TAG_EXISTS", msg, StatusCode::CONFLICT)
    }
    pub fn tag_invalid(msg: impl Into<String>) -> Self {
        Self::new("TAG_INVALID", msg, StatusCode::BAD_REQUEST)
    }
    pub fn index_locked(msg: impl Into<String>) -> Self {
        Self::new("INDEX_LOCKED", msg, StatusCode::CONFLICT)
    }
    pub fn merge_in_progress(msg: impl Into<String>) -> Self {
        Self::new("MERGE_IN_PROGRESS", msg, StatusCode::CONFLICT)
    }
    pub fn branch_in_use(msg: impl Into<String>) -> Self {
        Self::new("BRANCH_IN_USE", msg, StatusCode::BAD_REQUEST)
    }
    pub fn branch_unmerged(msg: impl Into<String>) -> Self {
        Self::new("BRANCH_UNMERGED", msg, StatusCode::CONFLICT)
    }
    pub fn detached_head(msg: impl Into<String>) -> Self {
        Self::new("DETACHED_HEAD", msg, StatusCode::UNPROCESSABLE_ENTITY)
    }
    pub fn workspace_dirty(msg: impl Into<String>) -> Self {
        Self::new("WORKSPACE_DIRTY", msg, StatusCode::CONFLICT)
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self::new("CONFLICT", msg, StatusCode::CONFLICT)
    }
    pub fn no_remote(msg: impl Into<String>) -> Self {
        Self::new("NO_REMOTE", msg, StatusCode::NOT_FOUND)
    }
    pub fn push_rejected(msg: impl Into<String>) -> Self {
        Self::new("PUSH_REJECTED", msg, StatusCode::CONFLICT)
    }
    pub fn git_timeout(msg: impl Into<String>) -> Self {
        Self::new("GIT_TIMEOUT", msg, StatusCode::GATEWAY_TIMEOUT)
    }
    pub fn git_error(msg: impl Into<String>) -> Self {
        Self::new("GIT_ERROR", msg, StatusCode::INTERNAL_SERVER_ERROR)
    }
    pub fn internal(msg: impl Into<String>) -> Self {
        Self::new("INTERNAL_ERROR", msg, StatusCode::INTERNAL_SERVER_ERROR)
    }
    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self::new("FORBIDDEN", msg, StatusCode::FORBIDDEN)
    }
    pub fn remote_exists(msg: impl Into<String>) -> Self {
        Self::new("REMOTE_EXISTS", msg, StatusCode::CONFLICT)
    }
    pub fn revert_merge_commit(msg: impl Into<String>) -> Self {
        Self::new("REVERT_MERGE_COMMIT", msg, StatusCode::BAD_REQUEST)
    }
    pub fn root_commit(msg: impl Into<String>) -> Self {
        Self::new("ROOT_COMMIT", msg, StatusCode::BAD_REQUEST)
    }
    pub fn cherry_pick_merge_commit(msg: impl Into<String>) -> Self {
        Self::new("CHERRY_PICK_MERGE_COMMIT", msg, StatusCode::BAD_REQUEST)
    }
    pub fn empty_commit(msg: impl Into<String>) -> Self {
        Self::new("EMPTY_COMMIT", msg, StatusCode::CONFLICT)
    }
    pub fn worktree_locked(msg: impl Into<String>) -> Self {
        Self::new("WORKTREE_LOCKED", msg, StatusCode::CONFLICT)
    }
    /// T0: 3.1.5 凭证存储——认证失败（401/凭证过期）
    pub fn authentication_failed(msg: impl Into<String>) -> Self {
        Self::new("AUTHENTICATION_FAILED", msg, StatusCode::UNAUTHORIZED)
    }

    /// 3.3.4-a VcsLog 框架——PermanentGraph 内存超限（507 Insufficient Storage）。
    /// PermanentGraph 节点数超过 PERMANENT_GRAPH_MAX_NODES 时触发，降级为最近 N 条子图。
    pub fn vcs_log_permanent_graph_overflow(msg: impl Into<String>) -> Self {
        Self::new(
            "VCS_LOG_PERMANENT_GRAPH_OVERFLOW",
            msg,
            StatusCode::INSUFFICIENT_STORAGE,
        )
    }

    /// 3.3.4-a VcsLog 框架——ref 解析失败（404 Not Found）。
    /// resolve_reference 无法解析 ref 名称到 commit hash 时触发。
    pub fn vcs_log_ref_resolution_failed(msg: impl Into<String>) -> Self {
        Self::new(
            "VCS_LOG_REF_RESOLUTION_FAILED",
            msg,
            StatusCode::NOT_FOUND,
        )
    }

    pub fn code(&self) -> &'static str {
        self.code
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    pub fn status(&self) -> StatusCode {
        self.status
    }
}

pub type AppResult<T> = Result<T, AppError>;

impl axum::response::IntoResponse for AppError {
    fn into_response(self) -> axum::response::Response {
        let status = self.status();
        // 审计 P1-4（02-Audit）：错误响应记录 ERROR 级日志，含 code/status/message 便于追溯
        let code = self.code();
        let message = self.message();
        tracing::error!(
            code = %code,
            status = %status.as_u16(),
            message = %message,
            "请求失败"
        );
        let payload = serde_json::json!({
            "error": {
                "code": code,
                "message": message,
            }
        });
        (status, axum::Json(payload)).into_response()
    }
}
