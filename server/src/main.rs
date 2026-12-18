use std::{collections::BTreeSet, sync::Arc};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Request, State},
    http::{StatusCode, header::AUTHORIZATION},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, put},
};
use tokio::sync::RwLock;
use subtle::ConstantTimeEq;

const DATA_DIR: &str = "data";

type Registry = Arc<RwLock<BTreeSet<String>>>;

#[tokio::main]
async fn main() {
    tokio::fs::create_dir_all(DATA_DIR).await.unwrap();
    let registry: Registry = Arc::new(RwLock::new(load_saved()));

    let token = Arc::new(std::env::var("PIED_TOKEN").expect("set PIED_TOKEN"));
    assert!(token.len() >= 16, "PIED_TOKEN must be at least 16 characters");

    let app = Router::new()
        .route("/api/services", get(list))
        .route(
            "/api/services/{name}",
            put(add).delete(remove).layer(DefaultBodyLimit::max(20 * 1024 * 1024)),
        )
        .route_layer(middleware::from_fn_with_state(token, require_token))
        .route("/health", get(|| async { "ok" }))
        .with_state(registry);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:8000").await.unwrap();
    axum::serve(listener, app).await.unwrap();
}

async fn require_token(State(token): State<Arc<String>>, request: Request, next: Next) -> Response {
    let given = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");

    if bool::from(given.as_bytes().ct_eq(token.as_bytes())) {
        next.run(request).await
    } else {
        StatusCode::UNAUTHORIZED.into_response()
    }
}

fn valid_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn load_saved() -> BTreeSet<String> {
    std::fs::read_dir(DATA_DIR)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let path = e.path();
            if path.extension()? != "wasm" {
                return None;
            }
            let name = path.file_stem()?.to_str()?;
            valid_name(name).then(|| name.to_string())
        })
        .collect()
}

async fn list(State(reg): State<Registry>) -> Json<Vec<String>> {
    Json(reg.read().await.iter().cloned().collect())
}

async fn add(State(reg): State<Registry>, Path(name): Path<String>, body: Bytes) -> StatusCode {
    if !valid_name(&name) || !body.starts_with(b"\0asm") {
        return StatusCode::BAD_REQUEST;
    }
    let mut names = reg.write().await;
    let temp = format!("{DATA_DIR}/{name}.tmp");
    let path = format!("{DATA_DIR}/{name}.wasm");
    if tokio::fs::write(&temp, &body).await.is_err() || tokio::fs::rename(&temp, &path).await.is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR;
    }
    if names.insert(name) { StatusCode::CREATED } else { StatusCode::OK }
}

async fn remove(State(reg): State<Registry>, Path(name): Path<String>) -> StatusCode {
    let mut names = reg.write().await;
    if !names.contains(&name) {
        return StatusCode::NOT_FOUND;
    }
    if tokio::fs::remove_file(format!("{DATA_DIR}/{name}.wasm")).await.is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR;
    }
    names.remove(&name);
    StatusCode::NO_CONTENT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_good_names() {
        assert!(valid_name("hello"));
        assert!(valid_name("my-app-2"));
        assert!(valid_name(&"a".repeat(32)));
    }

    #[test]
    fn rejects_bad_names() {
        assert!(!valid_name(""));
        assert!(!valid_name("Hello"));
        assert!(!valid_name("has space"));
        assert!(!valid_name("../x"));
        assert!(!valid_name("a/b"));
        assert!(!valid_name(&"a".repeat(33)));
    }
}