use std::sync::OnceLock;
use std::time::Instant;

use axum::{
    http::{header, StatusCode},
    response::{Html, IntoResponse, Json, Response},
    routing::get,
    Router,
};
use serde::Serialize;
use tower_http::services::ServeDir;
use tower_http::trace::TraceLayer;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

static STARTED: OnceLock<Instant> = OnceLock::new();

const LANDING_HTML: &str = include_str!("../templates/landing.html");
const PLACEHOLDER_HTML: &str = include_str!("../templates/placeholder.html");
const PHOTO_PNG: &[u8] = include_bytes!("../assets/landing-photo.png");

#[derive(Serialize)]
struct Health {
    status: &'static str,
    uptime_seconds: u64,
}

async fn landing() -> Html<&'static str> {
    Html(LANDING_HTML)
}

fn placeholder_page(name: &str) -> Response {
    let (title, blurb) = match name {
        "art" => ("Art", "Faraonul — my alter ego for creativity: small poems, songs."),
        "theology" => ("Theology", "Studies and music."),
        "apps" => ("Apps", "Personal software."),
        _ => return (StatusCode::NOT_FOUND, "not found").into_response(),
    };
    Html(PLACEHOLDER_HTML.replace("{{TITLE}}", title).replace("{{BLURB}}", blurb)).into_response()
}

async fn art() -> Response { placeholder_page("art") }
async fn theology() -> Response { placeholder_page("theology") }
async fn apps() -> Response { placeholder_page("apps") }

async fn photo() -> Response {
    ([(header::CONTENT_TYPE, "image/png")], PHOTO_PNG).into_response()
}

async fn healthz() -> Json<Health> {
    Json(Health {
        status: "ok",
        uptime_seconds: STARTED.get().map(|t| t.elapsed().as_secs()).unwrap_or(0),
    })
}

async fn not_found() -> (StatusCode, &'static str) {
    (StatusCode::NOT_FOUND, "not found")
}

/// 301 redirect for legacy URLs: everything that is not a new route
/// (e.g. /about/, /2022/08/28/dotnetday-resources.html, /feed.xml, /assets/...)
/// permanently moved under /work — this is what tells robots/crawlers.
async fn legacy_redirect(uri: axum::http::Uri) -> Response {
    let pq = uri
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or_else(|| uri.path());
    let target = format!("/work{pq}");
    (
        StatusCode::PERMANENT_REDIRECT,
        [(header::LOCATION, target.as_str())],
    )
        .into_response()
}

fn app_with(work_site_dir: &str) -> Router {
    // the existing Jekyll site (built with baseurl=/work) is served under
    // /work; old root URLs redirect there with 301 so robots re-index /work
    let work_files = || ServeDir::new(work_site_dir).not_found_service(get(not_found));
    Router::new()
        .route("/", get(landing))
        .nest_service("/work", work_files())
        .route("/art", get(art))
        .route("/art/", get(art))
        .route("/theology", get(theology))
        .route("/theology/", get(theology))
        .route("/apps", get(apps))
        .route("/apps/", get(apps))
        .route("/assets/landing-photo.png", get(photo))
        .route("/healthz", get(healthz))
        .fallback(legacy_redirect)
        .layer(TraceLayer::new_for_http())
}

fn app() -> Router {
    let dir = std::env::var("WORK_SITE_DIR").unwrap_or_else(|_| "static/work".to_string());
    app_with(&dir)
}

#[tokio::main]
async fn main() {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(std::io::stdout),
        )
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "andreiepure_ro=info,tower_http=info".into()),
        )
        .init();

    STARTED.set(Instant::now()).ok();

    let port = std::env::var("PORT").unwrap_or_else(|_| "8080".to_string());
    let addr = format!("0.0.0.0:{port}");
    let listener = tokio::net::TcpListener::bind(&addr).await.unwrap();
    tracing::info!(addr = %addr, "listening");
    axum::serve(listener, app()).await.unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    async fn get(router: Router, path: &str) -> (StatusCode, axum::http::HeaderMap, axum::body::Bytes) {
        let res = router
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, headers, bytes)
    }

    fn test_router_with_work_site() -> (Router, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("work-site-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("about")).unwrap();
        std::fs::write(dir.join("index.html"), "<h1>JEKYLL WORK HOME</h1>").unwrap();
        std::fs::write(dir.join("about").join("index.html"), "<h1>JEKYLL ABOUT</h1>").unwrap();
        (app_with(dir.to_str().unwrap()), dir)
    }

    #[tokio::test]
    async fn landing_serves_all_nodes_and_photo() {
        let (s, _, b) = get(app(), "/").await;
        assert_eq!(s, StatusCode::OK);
        let b = String::from_utf8_lossy(&b);
        for needle in ["/art/", "/theology/", "/apps/", "/work", "landing-photo.png", "Art", "Theology", "Apps", "Work"] {
            assert!(b.contains(needle), "landing missing {needle}");
        }
    }

    #[tokio::test]
    async fn work_serves_jekyll_site() {
        let (router, dir) = test_router_with_work_site();
        let (s, _, b) = get(router, "/work").await;
        assert_eq!(s, StatusCode::OK);
        assert!(String::from_utf8_lossy(&b).contains("JEKYLL WORK HOME"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn work_missing_page_is_404() {
        let (router, dir) = test_router_with_work_site();
        let (s, _, _) = get(router, "/work/nope").await;
        assert_eq!(s, StatusCode::NOT_FOUND);
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn legacy_root_urls_301_to_work_except_landing() {
        let (router, dir) = test_router_with_work_site();
        // legacy URL permanently redirects to its /work counterpart
        let (s, h, _) = get(router.clone(), "/about/").await;
        assert_eq!(s, StatusCode::PERMANENT_REDIRECT);
        assert_eq!(h.get(header::LOCATION).unwrap(), "/work/about/");
        // query string is preserved
        let (s, h, _) = get(router.clone(), "/feed.xml?x=1").await;
        assert_eq!(s, StatusCode::PERMANENT_REDIRECT);
        assert_eq!(h.get(header::LOCATION).unwrap(), "/work/feed.xml?x=1");
        // the page itself is served under /work
        let (s, _, b) = get(router.clone(), "/work/about/").await;
        assert_eq!(s, StatusCode::OK);
        assert!(String::from_utf8_lossy(&b).contains("JEKYLL ABOUT"));
        // the landing page still wins at /
        let (s, _, b) = get(router, "/").await;
        assert_eq!(s, StatusCode::OK);
        assert!(String::from_utf8_lossy(&b).contains("landing-photo.png"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn placeholder_pages_render() {
        for (path, title) in [("/art/", "Art"), ("/theology/", "Theology"), ("/apps/", "Apps")] {
            let (s, _, b) = get(app(), path).await;
            assert_eq!(s, StatusCode::OK, "{path}");
            assert!(String::from_utf8_lossy(&b).contains(title), "{path} missing {title}");
        }
    }

    #[tokio::test]
    async fn photo_served_as_png() {
        let (s, h, b) = get(app(), "/assets/landing-photo.png").await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(h.get(header::CONTENT_TYPE).unwrap(), "image/png");
        assert_eq!(b.len(), PHOTO_PNG.len());
    }

    #[tokio::test]
    async fn healthz_reports_ok() {
        let (s, _, b) = get(app(), "/healthz").await;
        assert_eq!(s, StatusCode::OK);
        let b = String::from_utf8_lossy(&b);
        assert!(b.contains("\"status\":\"ok\""), "healthz body: {b}");
        assert!(b.contains("uptime_seconds"), "healthz body: {b}");
    }

    #[tokio::test]
    async fn unknown_root_route_redirects_then_404s_under_work() {
        let (s, h, _) = get(app(), "/nope").await;
        assert_eq!(s, StatusCode::PERMANENT_REDIRECT);
        assert_eq!(h.get(header::LOCATION).unwrap(), "/work/nope");
        let (router, dir) = test_router_with_work_site();
        let (s, _, _) = get(router, "/work/nope").await;
        assert_eq!(s, StatusCode::NOT_FOUND);
        std::fs::remove_dir_all(dir).ok();
    }
}
