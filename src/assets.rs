//! Serves the built Svelte app (`web/build`). In debug builds rust-embed reads
//! the files from disk at request time; release builds embed them.

use axum::{
    body::Body,
    http::{StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "web/build/"]
#[allow_missing = true]
struct Assets;

pub async fn serve(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    // Unknown API routes get a JSON-ish 404, not the app shell.
    if path.starts_with("api/") || path.starts_with("auth/") {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    let path = if path.is_empty() { "index.html" } else { path };
    if let Some(resp) = file(path) {
        return resp;
    }
    // Client-side routes (no file extension) get the SPA shell.
    if !path.rsplit('/').next().unwrap_or_default().contains('.') {
        if let Some(resp) = file("index.html") {
            return resp;
        }
        return (
            StatusCode::NOT_FOUND,
            "frontend not built: run `npm run build` in web/",
        )
            .into_response();
    }
    (StatusCode::NOT_FOUND, "not found").into_response()
}

fn file(path: &str) -> Option<Response> {
    let asset = Assets::get(path)?;
    let cache = if path.starts_with("_app/immutable/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    Some(
        Response::builder()
            .header(header::CONTENT_TYPE, asset.metadata.mimetype())
            .header(header::CACHE_CONTROL, cache)
            .body(Body::from(asset.data))
            .expect("valid response"),
    )
}
