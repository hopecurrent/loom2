//! The HTTP adapter: a loom's manifest and its records, served over HTTP.
//!
//! Implements the wire requirements in `LOOM-http-manifest`,
//! `LOOM-http-held`, and `LOOM-http-submit`, and says at `GET /health` that
//! the loom is running and what it is (decision 0025). `GET /records/{id}`
//! serves the record held under that ID with its log (decision 0025, point
//! 7). Nothing produced is served: a path under `/records` that is not a
//! record's ID is 404 (`LOOM-no-produce`). The records are read and written
//! through [`Records`], which the host in `weave.rs` implements; this adapter
//! keeps no records of its own.

use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    Json, Router,
    extract::{Path, Query, Request, State},
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{AUTHORIZATION, CONTENT_TYPE},
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::Value;
use stoe_core::LoomManifest;
use stoe_engine::host::{CHALLENGE, Token, allows};
use stoe_engine::serve::{self, AsItStands, HEALTH_PATH, HEALTH_TYPE, Reply, WeaveId, WithLog};

use stoe_engine::failure::StoreError;

/// The time now, in Unix milliseconds.
///
/// A clock set before 1970 reads as zero, and one past the range of `u64`
/// as its largest value.
pub(crate) fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

pub use stoe_engine::serve::{HELD_PATH, MANIFEST_PATH, RECORDS_PATH, SubmitError};

/// The record surface the HTTP adapter reads and writes.
///
/// The host implements it over its loom's engine, so what is held and
/// submitted here is the loom's own state.
pub trait Records: Send + Sync {
    /// Every record the loom holds, each as it stands now. What holds no
    /// record in a state returns none, which is the default.
    fn held(&self) -> Result<Vec<AsItStands>, StoreError> {
        Ok(Vec::new())
    }

    /// The record held under `id`, with its log (decision 0025, point 7):
    /// none when nothing is held under it, which is the default.
    fn record(&self, id: &str) -> Result<Option<WithLog>, StoreError> {
        let _ = id;
        Ok(None)
    }

    /// Ingest one record, sent to `state` when its sender named one
    /// (`LOOM-side-channel`), and reply with the ID the store handed out
    /// for it. `key` is the post's `Idempotency-Key`, when it has one
    /// (`LOOM-arrival`).
    fn submit(
        &self,
        record: Value,
        key: Option<String>,
        state: Option<&str>,
    ) -> Result<String, SubmitError>;
}

/// Build the router for a loom with `manifest`, backed by any [`Records`],
/// that says at `GET /health` it runs `weave`.
pub fn router<S: Records + 'static>(manifest: LoomManifest, records: S, weave: WeaveId) -> Router {
    let state = AppState {
        manifest: Arc::new(manifest),
        records: Arc::new(records),
        weave: Arc::new(weave),
    };

    Router::new()
        .route(MANIFEST_PATH, get(serve_manifest))
        .route(HEALTH_PATH, get(health))
        .route(RECORDS_PATH, post(submit))
        .route(HELD_PATH, get(held))
        .route(&format!("{RECORDS_PATH}/{{id}}"), get(record))
        .with_state(state)
}

/// **Decision 0025, point 9.** `router`, guarded by `token`: every request
/// but `GET /health` must carry `Authorization: Bearer <token>`, and one
/// that does not is answered 401 with `WWW-Authenticate: Bearer` before
/// anything else is done. A path no route serves is guarded too. With no
/// token, `router` as it is.
pub fn guarded(router: Router, token: Option<Token>) -> Router {
    let Some(token) = token else {
        return router;
    };
    let token = Arc::new(token);
    router.layer(middleware::from_fn(move |request: Request, next: Next| {
        let token = Arc::clone(&token);
        async move {
            let authorization = request
                .headers()
                .get(AUTHORIZATION)
                .and_then(|value| value.to_str().ok());
            let method = request.method().as_str();
            if allows(Some(&token), method, request.uri().path(), authorization) {
                next.run(request).await
            } else {
                (StatusCode::UNAUTHORIZED, [CHALLENGE]).into_response()
            }
        }
    }))
}

#[derive(Clone)]
struct AppState {
    manifest: Arc<LoomManifest>,
    records: Arc<dyn Records>,
    weave: Arc<WeaveId>,
}

/// `GET /health` — 200, as `application/health+json`: the loom is running,
/// its build, the weavecode version, and the weave it runs (decision 0025).
/// It is served with or without the token ([`guarded`]).
async fn health(State(state): State<AppState>) -> Response {
    let reply = Reply::health(&state.weave);
    let mut response = to_response(reply);
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(HEALTH_TYPE));
    response
}

/// `GET /.well-known/loom.json` — return this loom's manifest.
async fn serve_manifest(State(state): State<AppState>) -> Json<LoomManifest> {
    Json((*state.manifest).clone())
}

/// **`LOOM-http-held`.** `GET /held` — return every record this loom
/// holds, each with its ID, its state and the time it entered that state.
async fn held(State(state): State<AppState>) -> Response {
    to_response(Reply::held(state.records.held()))
}

/// **Decision 0025, point 7.** `GET /records/{id}` — the record held under
/// `id`, with its log: `{"id", "state", "since", "log", "record"}`. 404, in
/// words, when nothing is held under it, a record let go included.
async fn record(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    to_response(Reply::record(&id, state.records.record(&id)))
}

/// The reply as axum sends it: its status, and its body as JSON.
fn to_response(reply: Reply) -> Response {
    let status = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, Json(reply.body)).into_response()
}

/// `POST /records` — ingest the record that is the body, and reply with
/// the ID the store handed out for it. A refused record is replied with
/// the status its [`SubmitError`] names — 400 for a shape error, 422 for a
/// gate error — and a body carrying the error's message.
///
/// A body that is not a JSON object, or an `Idempotency-Key` that is not a
/// Structured Field String, never reaches the records: it is refused as a
/// shape error, in words, before the gate is asked.
///
/// **`LOOM-side-channel`.** `POST /records?state=<state>` sends the record
/// to that state, percent-decoded; with no `state` it goes to the start. A
/// state the loom does not have is a gate error. Of a `state` given twice,
/// the last is read, as the Worker reads it.
async fn submit(
    State(state): State<AppState>,
    Query(query): Query<Vec<(String, String)>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let sent_to = query
        .into_iter()
        .filter(|(key, _)| key == "state")
        .map(|(_, value)| value)
        .next_back();
    let key = headers
        .get(serve::IDEMPOTENCY_KEY)
        .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned());
    let result = serve::posted(body).and_then(|record| {
        let key = serve::idempotency_key(key.as_deref())?;
        state.records.submit(record, key, sent_to.as_deref())
    });
    to_response(Reply::submitted(&result))
}
