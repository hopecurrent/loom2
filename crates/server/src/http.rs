//! The HTTP adapter: a loom's manifest and its records, served over HTTP.
//!
//! Implements the wire requirements in `LOOM-http-manifest`,
//! `LOOM-http-poll`, and `LOOM-http-submit`. The records are read and written
//! through [`Records`], which the host in `weave.rs` implements; this adapter
//! keeps no records of its own.

use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use loom_core::{Envelope, LoomManifest};
use loom_engine::serve::{self, Reply};
use serde::Deserialize;

use loom_engine::failure::StoreError;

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

pub use loom_engine::serve::{
    HELD_PATH, MANIFEST_PATH, NOTIFIED, NOTIFY_PATH, RECORDS_PATH, SubmitError,
};

/// The path pattern for polling one record type.
pub const RECORDS_BY_TYPE_PATH: &str = "/records/{type}";

/// The path pattern for the records of one type a loom holds.
pub const HELD_BY_TYPE_PATH: &str = "/held/{type}";

/// The record surface the HTTP adapter reads and writes.
///
/// The host implements it over its loom's engine, so what is polled, held and
/// submitted here is the loom's own state.
pub trait Records: Send + Sync {
    /// Envelopes of `record_type` produced strictly after `since`.
    ///
    /// A store that cannot be read replies with a [`StoreError`], so a caller
    /// can tell "nothing new" from "could not look".
    fn poll(&self, record_type: &str, since: u64) -> Result<Vec<Envelope>, StoreError>;

    /// The records of `record_type` the loom holds, each as it stands now.
    /// What holds no record in a state returns none, which is the default.
    fn held(&self, _record_type: &str) -> Result<Vec<Envelope>, StoreError> {
        Ok(Vec::new())
    }

    /// Ingest one envelope, sent to `state` when its sender named one
    /// (`LOOM-side-channel`). A duplicate ID is idempotent.
    fn submit(&self, envelope: Envelope, state: Option<&str>) -> Result<(), SubmitError>;

    /// A notification arrived, with `body`: something upstream may be new
    /// ([`loom_engine::serve`]). What polls no upstream does nothing, which
    /// is the default.
    fn notified(&self, _body: &[u8]) {}
}

/// Build the router for a loom with `manifest`, backed by any [`Records`].
pub fn router<S: Records + 'static>(manifest: LoomManifest, records: S) -> Router {
    let state = AppState {
        manifest: Arc::new(manifest),
        records: Arc::new(records),
    };

    Router::new()
        .route(MANIFEST_PATH, get(serve_manifest))
        .route(RECORDS_PATH, post(submit))
        .route(RECORDS_BY_TYPE_PATH, get(poll))
        .route(HELD_BY_TYPE_PATH, get(held))
        .route(NOTIFY_PATH, post(notified))
        .with_state(state)
}

#[derive(Clone)]
struct AppState {
    manifest: Arc<LoomManifest>,
    records: Arc<dyn Records>,
}

/// `GET /.well-known/loom.json` — return this loom's manifest.
async fn serve_manifest(State(state): State<AppState>) -> Json<LoomManifest> {
    Json((*state.manifest).clone())
}

#[derive(Debug, Deserialize)]
struct PollQuery {
    /// Exclusive lower bound on `producedAt`, in unix milliseconds.
    #[serde(default)]
    since: u64,
}

/// `GET /records/:type?since=<ts>` — return envelopes of `record_type`
/// produced strictly after `since`.
///
/// A store that cannot be read is replied to with a 500 and the same JSON error
/// body a refused submit gets: the failure is this loom's, not the caller's.
async fn poll(
    State(state): State<AppState>,
    Path(record_type): Path<String>,
    Query(query): Query<PollQuery>,
) -> Response {
    to_response(Reply::polled(state.records.poll(&record_type, query.since)))
}

/// **`LOOM-http-held`.** `GET /held/:type` — return the records of `record_type` this loom holds,
/// each with its state and the time it entered that state.
async fn held(State(state): State<AppState>, Path(record_type): Path<String>) -> Response {
    to_response(Reply::polled(state.records.held(&record_type)))
}

/// `POST /notify` — an upstream says it has something new. The result is the
/// same whatever the body says and whoever sent it: [`NOTIFIED`], and no body.
async fn notified(State(state): State<AppState>, body: Bytes) -> StatusCode {
    state.records.notified(&body);
    StatusCode::from_u16(NOTIFIED).unwrap_or(StatusCode::NO_CONTENT)
}

/// The reply as axum sends it: its status, and its body as JSON.
fn to_response(reply: Reply) -> Response {
    let status = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, Json(reply.body)).into_response()
}

/// `POST /records` — ingest an envelope. A duplicate ID is idempotent: the
/// first copy is kept and the same ID is returned. A refused envelope is
/// replied with the status its [`SubmitError`] names — 400 for a shape error,
/// 422 for a gate error — and a body carrying the error's message.
///
/// An envelope with no `id`, no `type`, or a `producedAt` of 0 never reaches
/// the records; it is refused as a shape error before the gate is asked.
///
/// **`LOOM-side-channel`.** `POST /records?state=<state>` sends the record
/// to that state, percent-decoded; with no `state` it goes to the start. A
/// state the loom does not have is a gate error. Of a `state` given twice,
/// the last is read, as the Worker reads it.
async fn submit(
    State(state): State<AppState>,
    Query(query): Query<Vec<(String, String)>>,
    Json(envelope): Json<Envelope>,
) -> Response {
    let id = envelope.id.clone();
    let sent_to = query
        .into_iter()
        .filter(|(key, _)| key == "state")
        .map(|(_, value)| value)
        .next_back();
    let result =
        serve::shape(&envelope).and_then(|()| state.records.submit(envelope, sent_to.as_deref()));
    to_response(Reply::submitted(&id, &result))
}
