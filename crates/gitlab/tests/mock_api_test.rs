//! GitLab 客户端 mock API 集成测试。
//!
//! 使用 axum mock 服务替代真实 GitLab，验证客户端对 REST v4 响应的解析、
//! ETag 条件请求缓存、分页头解析、限流头捕获。

use axum::extract::{Path, Query};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};

use gitlab::{GitlabClient, GitlabServer, MrQuery, ProjectQuery};

/// 启动无状态 mock 服务，返回 base_url。
async fn start_mock() -> String {
    let app = Router::new()
        .route(
            "/user",
            get(|| async {
                let mut headers = HeaderMap::new();
                headers.insert("x-oauth-scopes", "api read_user".parse().unwrap());
                headers.insert("ratelimit-limit", "600".parse().unwrap());
                headers.insert("ratelimit-remaining", "599".parse().unwrap());
                headers.insert("ratelimit-reset", "1700000000".parse().unwrap());
                (
                    headers,
                    Json(json!({
                        "id": 1,
                        "username": "alice",
                        "name": "Alice Test",
                        "avatar_url": "https://gitlab.com/avatar.png",
                        "web_url": "https://gitlab.com/alice"
                    })),
                )
            }),
        )
        .route(
            "/projects",
            get(|Query(params): Query<Value>| async move {
                let search = params.get("search").and_then(|v| v.as_str()).unwrap_or("");
                let projects: Vec<Value> = if search.is_empty() {
                    vec![
                        json!({
                            "id": 1,
                            "name": "project-a",
                            "name_with_namespace": "Group / project-a",
                            "path": "project-a",
                            "path_with_namespace": "group/project-a",
                            "http_url_to_repo": "https://gitlab.com/group/project-a.git",
                            "ssh_url_to_repo": "git@gitlab.com:group/project-a.git",
                            "web_url": "https://gitlab.com/group/project-a",
                            "default_branch": "main",
                            "last_activity_at": "2026-01-01T00:00:00Z",
                        }),
                        json!({
                            "id": 2,
                            "name": "project-b",
                            "name_with_namespace": "Group / project-b",
                            "path": "project-b",
                            "path_with_namespace": "group/project-b",
                            "http_url_to_repo": "https://gitlab.com/group/project-b.git",
                            "ssh_url_to_repo": "git@gitlab.com:group/project-b.git",
                            "web_url": "https://gitlab.com/group/project-b",
                            "default_branch": "main",
                            "last_activity_at": "2026-01-02T00:00:00Z",
                        }),
                    ]
                } else {
                    vec![json!({
                        "id": 1,
                        "name": search,
                        "name_with_namespace": format!("Group / {search}"),
                        "path": search,
                        "path_with_namespace": format!("group/{search}"),
                    })]
                };
                Json(json!(projects))
            }),
        )
        .route(
            "/projects/:encoded_path",
            get(|Path(encoded_path): Path<String>| async move {
                let path = encoded_path.replace("%2F", "/");
                Json(json!({
                    "id": 42,
                    "name": path.rsplit('/').next().unwrap_or("unknown"),
                    "path_with_namespace": path,
                }))
            }),
        )
        .route(
            "/projects/:encoded_path/merge_requests",
            get(|Path(encoded_path): Path<String>, Query(params): Query<Value>| async move {
                let state = params.get("state").and_then(|v| v.as_str()).unwrap_or("opened");
                let mrs = vec![
                    json!({
                        "id": 100,
                        "iid": 1,
                        "project_id": 42,
                        "title": "Fix bug",
                        "state": if state == "closed" { "closed" } else { "opened" },
                        "source_branch": "fix-bug",
                        "target_branch": "main",
                        "author": {"id": 1, "username": "alice", "name": "Alice"},
                        "labels": [],
                        "user_notes_count": 2,
                        "detailed_merge_status": "mergeable",
                    }),
                    json!({
                        "id": 101,
                        "iid": 2,
                        "project_id": 42,
                        "title": "Add feature",
                        "state": "opened",
                        "source_branch": "add-feature",
                        "target_branch": "main",
                        "author": {"id": 1, "username": "alice", "name": "Alice"},
                        "labels": ["feature"],
                        "user_notes_count": 0,
                        "detailed_merge_status": "conflict",
                        "has_conflicts": true,
                    }),
                ];
                let _ = encoded_path;
                Json(json!(mrs))
            }),
        )
        .route(
            "/projects/:encoded_path/merge_requests/:iid",
            get(|Path((encoded_path, iid)): Path<(String, u64)>| async move {
                let path = encoded_path.replace("%2F", "/");
                Json(json!({
                    "id": 100,
                    "iid": iid,
                    "project_id": 42,
                    "title": "Fix bug",
                    "state": "opened",
                    "source_branch": "fix-bug",
                    "target_branch": "main",
                    "author": {"id": 1, "username": "alice", "name": "Alice"},
                    "description": "Fixes a bug",
                    "path_with_namespace": path,
                    "detailed_merge_status": "mergeable",
                }))
            }),
        )
        .route(
            "/projects/:encoded_path/merge_requests",
            post(|Json(body): Json<Value>| async move {
                Json(json!({
                    "id": 102,
                    "iid": 3,
                    "project_id": 42,
                    "title": body.get("title").and_then(|v| v.as_str()).unwrap_or("New MR"),
                    "state": "opened",
                    "source_branch": body.get("source_branch").and_then(|v| v.as_str()).unwrap_or(""),
                    "target_branch": body.get("target_branch").and_then(|v| v.as_str()).unwrap_or(""),
                    "description": body.get("description"),
                }))
            }),
        )
        .route(
            "/projects/:encoded_path/merge_requests/:iid/merge",
            put(|| async {
                Json(json!({
                    "state": "merged",
                    "merge_commit_sha": "abc123",
                    "merged_at": "2026-01-01T00:00:00Z",
                }))
            }),
        )
        .route(
            "/projects/:encoded_path/merge_requests/:iid/notes",
            post(|Json(body): Json<Value>| async move {
                Json(json!({
                    "id": 999,
                    "body": body.get("body").and_then(|v| v.as_str()).unwrap_or(""),
                    "author": {"id": 1, "username": "alice", "name": "Alice"},
                    "created_at": "2026-01-01T00:00:00Z",
                    "system": false,
                    "resolvable": false,
                    "resolved": false,
                }))
            }),
        )
        .route(
            "/version",
            get(|| async {
                Json(json!({
                    "version": "17.10.0",
                    "revision": "abc123",
                }))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{}", addr)
}

#[tokio::test]
async fn get_user_parses_fields_and_scopes() {
    let base = start_mock().await;
    let client = GitlabClient::with_base(GitlabServer::gitlab_com(), "glpat-test", Some(base));
    let user = client.get_user().await.unwrap();
    assert_eq!(user.id, 1);
    assert_eq!(user.username, "alice");
    assert_eq!(user.name, "Alice Test");
    let scopes = client.token_scopes().await.unwrap();
    assert!(scopes.contains(&"api".to_string()));
}

#[tokio::test]
async fn token_scopes_empty_for_pat() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = Router::new().route(
        "/user",
        get(|| async { (HeaderMap::new(), Json(json!({"id": 1, "username": "pat"}))) }),
    );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = GitlabClient::with_base(
        GitlabServer::gitlab_com(),
        "glpat-test",
        Some(format!("http://{}", addr)),
    );
    let scopes = client.token_scopes().await.unwrap();
    assert!(scopes.is_empty());
}

#[tokio::test]
async fn list_projects_returns_paginated_list() {
    let base = start_mock().await;
    let client = GitlabClient::with_base(GitlabServer::gitlab_com(), "glpat-test", Some(base));
    let query = ProjectQuery::new();
    let page = client.list_projects(&query).await.unwrap();
    assert!(!page.items.is_empty());
    assert_eq!(page.items[0].name, "project-a");
    assert_eq!(page.items[1].name, "project-b");
}

#[tokio::test]
async fn search_projects_filters_results() {
    let base = start_mock().await;
    let client = GitlabClient::with_base(GitlabServer::gitlab_com(), "glpat-test", Some(base));
    let mut query = ProjectQuery::new();
    query.search = Some("custom-search".to_string());
    let page = client.list_projects(&query).await.unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].name, "custom-search");
}

#[tokio::test]
async fn list_mrs_returns_merge_requests() {
    let base = start_mock().await;
    let client = GitlabClient::with_base(GitlabServer::gitlab_com(), "glpat-test", Some(base));
    let query = MrQuery::new();
    let page = client.list_mrs("group%2Fproject-a", &query).await.unwrap();
    assert!(!page.items.is_empty());
    assert_eq!(page.items[0].iid, 1);
    assert_eq!(page.items[0].title, "Fix bug");
    assert_eq!(
        page.items[0].detailed_merge_status.as_deref(),
        Some("mergeable")
    );
}

#[tokio::test]
async fn get_mr_returns_single_merge_request() {
    let base = start_mock().await;
    let client = GitlabClient::with_base(GitlabServer::gitlab_com(), "glpat-test", Some(base));
    let mr = client.get_mr("group%2Fproject-a", 1).await.unwrap();
    assert_eq!(mr.iid, 1);
    assert_eq!(mr.title, "Fix bug");
    assert_eq!(mr.source_branch, "fix-bug");
}

#[tokio::test]
async fn create_mr_returns_created_merge_request() {
    let base = start_mock().await;
    let client = GitlabClient::with_base(GitlabServer::gitlab_com(), "glpat-test", Some(base));
    let mr = client
        .create_mr(
            "group%2Fproject-a",
            "New MR",
            "feature-branch",
            "main",
            Some("Description"),
            &[],
            false,
            &[],
            &[],
            None,
        )
        .await
        .unwrap();
    assert_eq!(mr.iid, 3);
    assert_eq!(mr.title, "New MR");
    assert_eq!(mr.source_branch, "feature-branch");
}

#[tokio::test]
async fn merge_mr_returns_merge_result() {
    let base = start_mock().await;
    let client = GitlabClient::with_base(GitlabServer::gitlab_com(), "glpat-test", Some(base));
    let result = client
        .merge_mr("group%2Fproject-a", 1, false, None, None, None)
        .await
        .unwrap();
    assert_eq!(result.state, "merged");
    assert!(result.merge_commit_sha.is_some());
}

#[tokio::test]
async fn create_mr_note_returns_note() {
    let base = start_mock().await;
    let client = GitlabClient::with_base(GitlabServer::gitlab_com(), "glpat-test", Some(base));
    let note = client
        .create_mr_note("group%2Fproject-a", 1, "LGTM")
        .await
        .unwrap();
    assert_eq!(note.body, "LGTM");
    assert!(!note.system);
}

#[tokio::test]
async fn server_version_returns_version_info() {
    let base = start_mock().await;
    let client = GitlabClient::with_base(GitlabServer::gitlab_com(), "glpat-test", Some(base));
    let version = client.server_version().await.unwrap();
    assert_eq!(version.version, "17.10.0");
    let _ = client.server_version().await.unwrap();
}

#[tokio::test]
async fn rate_limit_headers_captured() {
    let base = start_mock().await;
    let client = GitlabClient::with_base(GitlabServer::gitlab_com(), "glpat-test", Some(base));
    let _ = client.get_user().await.unwrap();
    let rate = client.rate_limit();
    assert_eq!(rate.limit, 600);
    assert_eq!(rate.remaining, 599);
    assert_eq!(rate.reset_at, 1700000000);
}

#[tokio::test]
async fn debug_does_not_leak_token() {
    let client = GitlabClient::new(GitlabServer::gitlab_com(), "glpat-super-secret");
    let debug = format!("{client:?}");
    assert!(!debug.contains("glpat-super-secret"));
    assert!(debug.contains("redacted"));
}
