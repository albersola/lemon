use axum::{
    http::{StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "frontend/dist"]
#[allow_missing = true]
struct Frontend;

pub async fn serve(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };

    if let Some(file) = Frontend::get(path) {
        return ([(header::CONTENT_TYPE, file.metadata.mimetype())], file.data).into_response();
    }
    match Frontend::get("index.html") {
        Some(index) if !path.starts_with("assets/") => {
            ([(header::CONTENT_TYPE, "text/html")], index.data).into_response()
        }
        _ => (StatusCode::NOT_FOUND, "frontend not built: run `make build`").into_response(),
    }
}
