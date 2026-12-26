//! The dashboard's built files, as they are on disk. The build writes a `.br` and a `.gz` beside
//! each text file and an `.etag` beside every file whose name has no hash.

use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use tower_http::services::{ServeDir, ServeFile};

/// Serves the files in `dir`. A path that names none is one of the app's own, and gets
/// `index.html`; under `/_app` it is a file some other build had, and a 404.
pub fn site<S: Clone + Send + Sync + 'static>(dir: &Path) -> Router<S> {
    let index = ServeFile::new(dir.join("index.html"))
        .precompressed_br()
        .precompressed_gzip();
    let pages = ServeDir::new(dir)
        .precompressed_br()
        .precompressed_gzip()
        .fallback(index);
    let assets = ServeDir::new(dir.join("_app"))
        .precompressed_br()
        .precompressed_gzip();
    let dir: Arc<Path> = dir.into();
    Router::new()
        .nest_service("/_app", assets)
        .fallback_service(pages)
        .layer(middleware::from_fn(move |request, next| {
            caching(Arc::clone(&dir), request, next)
        }))
        .layer(middleware::from_fn(guard))
}

/// Lets a browser keep the hashed files for a year and has it check the others on every load.
/// They are checked against a hash of their content: every file in a nix store has the same
/// modification time, so a validator built from that would call a new page unchanged.
async fn caching(dir: Arc<Path>, mut request: Request, next: Next) -> Response {
    let path = request.uri().path().to_owned();
    if path.starts_with("/_app/immutable/") {
        let mut response = next.run(request).await;
        // a missing one may arrive with the next build, so nobody may keep its absence
        let kept = match response.status().is_success() {
            true => "public, max-age=31536000, immutable",
            false => "no-store",
        };
        let kept = HeaderValue::from_static(kept);
        response.headers_mut().insert(header::CACHE_CONTROL, kept);
        return response;
    }

    let known = request.headers_mut().remove(header::IF_NONE_MATCH);
    request.headers_mut().remove(header::IF_MODIFIED_SINCE);
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.remove(header::LAST_MODIFIED);
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    if !response.status().is_success() {
        return response;
    }
    let encoding = response.headers().get(header::CONTENT_ENCODING);
    let encoding = encoding.and_then(|value| value.to_str().ok());
    let Some(etag) = etag(&dir, &path, encoding) else {
        return response;
    };
    if known.is_some_and(|known| known == etag) {
        response = StatusCode::NOT_MODIFIED.into_response();
        let headers = response.headers_mut();
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    }
    response.headers_mut().insert(header::ETAG, etag);
    response
}

/// The hash the build wrote for what `path` serves in `encoding`.
fn etag(dir: &Path, path: &str, encoding: Option<&str>) -> Option<HeaderValue> {
    let path = path.trim_start_matches('/');
    if path.split('/').any(|part| part.starts_with('.')) {
        return None;
    }
    let mut file = dir.join(path);
    if path.is_empty() || !file.is_file() {
        file = dir.join("index.html");
    }
    let mut hash = file.into_os_string();
    hash.push(match encoding {
        Some("br") => ".br.etag",
        Some("gzip") => ".gz.etag",
        _ => ".etag",
    });
    let hash = std::fs::read_to_string(hash).ok()?;
    HeaderValue::from_str(hash.trim()).ok()
}

/// Everything a page runs, shows and asks comes from the server. Svelte sets styles in the markup.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
    font-src 'self'; img-src 'self' data:; connect-src 'self'; manifest-src 'self'; \
    base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// Holds every page to [`POLICY`].
async fn guard(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}
