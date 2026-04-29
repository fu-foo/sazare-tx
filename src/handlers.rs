use crate::cache::Cache;
use crate::normalize::cache_key;
use crate::proxy::Upstream;
use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use serde_json::json;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub cache: Cache,
    pub upstream: Upstream,
    pub ttl_default: u64,
    pub ttl_failure: u64,
    pub stale_when_origin_down: bool,
}

/// Stats / introspection endpoint.
pub async fn stats(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let stats: serde_json::Map<String, serde_json::Value> = state
        .cache
        .stats()
        .into_iter()
        .map(|(k, v)| (k, json!(v)))
        .collect();
    Json(json!({ "service": "sazare-tx", "stats": stats }))
}

/// Catch-all: serve from cache or forward to origin and cache the response.
///
/// Cache key is derived from method + path + sorted query + canonicalized
/// JSON body (see `normalize::cache_key`). Origin URL is constructed by
/// appending path+query to each configured origin in turn.
pub async fn proxy(
    State(state): State<Arc<AppState>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let path = uri.path().to_string();
    let query = uri.query().map(|q| q.to_string());
    let path_with_query = match &query {
        Some(q) => format!("{}?{}", path, q),
        None => path.clone(),
    };

    let content_type = headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let key = cache_key(method.as_str(), &path, query.as_deref(), body.as_ref());

    // Try fresh cache first
    let now = crate::cache::now_secs();
    if let Ok(Some(entry)) = state.cache.get(&key)
        && entry.is_fresh(now)
    {
        state.cache.bump("hit_fresh");
        return cached_response(&entry);
    }

    // Forward to origin
    let result = state
        .upstream
        .forward(
            method.as_str(),
            &path_with_query,
            content_type.as_deref(),
            body.to_vec(),
        )
        .await;

    match result {
        Ok(resp) => {
            // Cache successful and 4xx responses (semantic answers).
            // 5xx are not cached (transient origin issue).
            let cacheable = resp.status < 500;
            if cacheable {
                let ttl = if resp.status >= 200 && resp.status < 300 {
                    state.ttl_default
                } else {
                    state.ttl_failure
                };
                let _ = state
                    .cache
                    .put(&key, resp.status, &resp.content_type, &resp.body, ttl);
            }
            state.cache.bump("forwarded");
            build_response(resp.status, &resp.content_type, resp.body)
        }
        Err(_) => {
            // Origin unreachable — return stale cache if we have one.
            if state.stale_when_origin_down
                && let Ok(Some(entry)) = state.cache.get(&key)
            {
                state.cache.bump("hit_stale");
                return cached_response(&entry);
            }
            state.cache.bump("origin_failed");
            (
                StatusCode::BAD_GATEWAY,
                Json(json!({
                    "resourceType": "OperationOutcome",
                    "issue": [{
                        "severity": "error",
                        "code": "transient",
                        "diagnostics": "All upstream terminology origins failed"
                    }]
                })),
            )
                .into_response()
        }
    }
}

fn cached_response(entry: &crate::cache::Entry) -> Response {
    build_response(entry.status, &entry.content_type, entry.body.clone())
}

fn build_response(status: u16, content_type: &str, body: Vec<u8>) -> Response {
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut resp = Response::new(body.into());
    *resp.status_mut() = status;
    resp.headers_mut().insert(
        "content-type",
        HeaderValue::from_str(content_type)
            .unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    resp.headers_mut()
        .insert("x-sazare-tx", HeaderValue::from_static("hit"));
    resp
}
