use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderValue, Method};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use rust_embed::RustEmbed;
use tower_http::cors::CorsLayer;
use tower_http::limit::RequestBodyLimitLayer;

mod api;
mod error;
mod fsutil;
mod git;
mod locks;
mod model;
mod state;
use crate::state::AppState;

/// Embedded frontend static assets (built by the Vue project).
#[derive(RustEmbed)]
#[folder = "../frontend/dist/"]
struct Assets;

pub(crate) const CSRF_TOKEN_HEADER: &str = "x-heimdall-csrf";
const API_PREFIX: &str = "/api";

/// Maximum request body size (1 MiB) for all write endpoints.
const MAX_BODY_SIZE: usize = 1024 * 1024;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    // The app binds to localhost only, accepts no external connections.
    let state = AppState::new();

    let cors = CorsLayer::new()
        .allow_origin([
            "http://localhost"
                .parse::<HeaderValue>()
                .expect("static localhost origin must be a valid HeaderValue"),
            "http://127.0.0.1"
                .parse::<HeaderValue>()
                .expect("static 127.0.0.1 origin must be a valid HeaderValue"),
        ])
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE])
        .allow_headers([axum::http::HeaderName::from_static(CSRF_TOKEN_HEADER)]);

    let app = Router::new()
        .nest(API_PREFIX, api::router())
        .fallback(get(static_handler))
        .layer(cors)
        .layer(DefaultBodyLimit::max(MAX_BODY_SIZE))
        .layer(RequestBodyLimitLayer::new(MAX_BODY_SIZE))
        .with_state(state);

    // Use a random free port so a second instance does not collide;
    // honor HEIMDALL_PORT env for deterministic testing.
    let port: u16 = std::env::var("HEIMDALL_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let listener = match tokio::net::TcpListener::bind(("localhost", port)).await {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            eprintln!("Heimdall: 端口 {port} 已被占用，请释放该端口或设置 HEIMDALL_PORT 环境变量指定其他端口。");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("Heimdall: 绑定 localhost:{port} 失败: {e}");
            std::process::exit(1);
        }
    };
    let addr = listener
        .local_addr()
        .expect("bound listener must have a local address");
    // Always use "localhost" (not the 127.0.0.1 that local_addr() returns)
    // when opening the browser: corporate HTTP proxies intercept 127.0.0.1
    // requests but bypass localhost. See experience_proxy_loopback.md.
    let browser_url = format!("http://localhost:{}", addr.port());
    println!("Heimdall listening on http://{addr} (browser: {browser_url})");

    // Best-effort: open the user's default browser.
    // Skip when HEIMDALL_PORT is set (test/CI mode) to avoid spawning
    // browsers repeatedly during automated test runs.
    if std::env::var("HEIMDALL_PORT").is_err() {
        open_browser(&browser_url);
    }

    if let Err(e) = axum::serve(listener, app).await {
        eprintln!("Heimdall: 服务器运行失败: {e}");
        std::process::exit(1);
    }
}

/// Serve embedded frontend assets; the index page gets the CSRF token injected.
async fn static_handler(
    State(state): State<Arc<AppState>>,
    uri: axum::http::Uri,
) -> impl IntoResponse {
    let path = uri.path().trim_start_matches('/');
    let asset_path = if path.is_empty() { "index.html" } else { path };
    match Assets::get(asset_path) {
        Some(file) => {
            let mime = mime_for(asset_path);
            let bytes = if asset_path == "index.html" {
                let content = std::str::from_utf8(&file.data).unwrap_or("");
                content
                    .replace(
                        "<head>",
                        &format!(
                            "<head>\n<meta name=\"heimdall-csrf\" content=\"{}\">",
                            state.csrf_token
                        ),
                    )
                    .into_bytes()
            } else {
                file.data.to_vec()
            };
            let headers = [(
                axum::http::header::CONTENT_TYPE,
                mime.parse::<HeaderValue>()
                    .unwrap_or(HeaderValue::from_static("application/octet-stream")),
            )];
            (headers, bytes)
        }
        None => (
            [(
                axum::http::header::CONTENT_TYPE,
                HeaderValue::from_static("text/html"),
            )],
            "<html><body><h1>Heimdall</h1><p>Frontend assets not built. \
             Run <code>npm run build</code> in the frontend directory.</p></body></html>"
                .to_string()
                .into_bytes(),
        ),
    }
}

fn mime_for(path: &str) -> &'static str {
    if path.ends_with(".js") {
        "application/javascript"
    } else if path.ends_with(".css") {
        "text/css"
    } else if path.ends_with(".html") {
        "text/html"
    } else if path.ends_with(".svg") {
        "image/svg+xml"
    } else if path.ends_with(".png") {
        "image/png"
    } else if path.ends_with(".woff2") {
        "font/woff2"
    } else if path.ends_with(".map") {
        "application/json"
    } else {
        "application/octet-stream"
    }
}

fn open_browser(url: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

/// Sanitize a filesystem path provided by the client: reject traversal and
/// canonicalize via dunce (UNC-safe on Windows).
pub(crate) fn sanitize_path(input: &str) -> Result<PathBuf, error::AppError> {
    if input.is_empty() {
        return Err(error::AppError::invalid_path("路径为空"));
    }
    let p = Path::new(input);
    if p.components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(error::AppError::invalid_path("路径包含 .. 遍历"));
    }
    Ok(p.to_path_buf())
}

/// Ensure a path stays inside a project root (path traversal protection).
pub(crate) fn ensure_within(root: &Path, candidate: &Path) -> Result<(), error::AppError> {
    let canon_root =
        dunce::canonicalize(root).map_err(|_| error::AppError::invalid_path("项目路径无法解析"))?;
    let canon_candidate =
        dunce::canonicalize(candidate).map_err(|_| error::AppError::not_found("文件不存在"))?;
    if !canon_candidate.starts_with(&canon_root) {
        return Err(error::AppError::invalid_path("路径超出项目目录"));
    }
    Ok(())
}

/// Guard the Host header: only localhost:<port> or 127.0.0.1:<port> allowed.
pub(crate) fn check_host(headers: &axum::http::HeaderMap) -> Result<(), error::AppError> {
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let host_ok = host.starts_with("localhost:") || host.starts_with("127.0.0.1:");
    if host_ok {
        Ok(())
    } else {
        Err(error::AppError::forbidden("非法 Host 头"))
    }
}
