//! The HTTP adapter: a sto's manifest and its records, served over HTTP.
//!
//! Implements the wire requirements in `STOE-http-manifest`,
//! `STOE-http-held`, and `STOE-http-submit`, and says at `GET /health` that
//! the sto is running and what it is (decision 0025). What a request asks,
//! and how one is refused, is read once for every host, by `stoe-host`'s
//! [`route`] (decision 0035, point 4); what the sto replies is
//! [`serve`]'s. axum here only carries bytes: it hands every request, its
//! token checked ([`guarded`]), to [`route`], and sends back what comes of
//! it. The records are read and written through [`Records`], which the
//! host in `sto.rs` implements; this adapter keeps no records of its own.

use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{
        HeaderName, HeaderValue, StatusCode,
        header::{ALLOW, AUTHORIZATION, CONTENT_TYPE},
        request::Parts,
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use serde_json::Value;
use stoe_core::StoManifest;
use stoe_host::request::{self, Route, route};
use stoe_host::serve::{self, AsItStands, Reply, WeaveId, WithLog};
use stoe_host::threading::{CHALLENGE, Token, allows};

use stoe_engine::failure::StoreError;

/// The most a request's body may be, in bytes: axum's own limit, which the
/// laptop has always held a post to. A post of JSON over it is 413.
const BODY_LIMIT: usize = 2 * 1024 * 1024;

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

pub use stoe_host::serve::{HELD_PATH, MANIFEST_PATH, RECORDS_PATH, SubmitError};

/// The record surface the HTTP adapter reads and writes.
///
/// The host implements it over its sto's engine, so what is held and
/// submitted here is the sto's own state.
pub trait Records: Send + Sync {
    /// Every record the sto holds, each as it stands now. What holds no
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
    /// (`STOE-side-channel`), and reply with the ID the store handed out
    /// for it. `key` is the post's `Idempotency-Key`, when it has one
    /// (`STOE-arrival`).
    fn submit(
        &self,
        record: Value,
        key: Option<String>,
        state: Option<&str>,
    ) -> Result<String, SubmitError>;
}

/// Build the router for a sto with `manifest`, backed by any [`Records`],
/// that says at `GET /health` it runs `weave`. It has no route of its own:
/// every request is [`answer`]ed.
pub fn router<S: Records + 'static>(manifest: StoManifest, records: S, weave: WeaveId) -> Router {
    let state = AppState {
        manifest: Arc::new(manifest),
        records: Arc::new(records),
        weave: Arc::new(weave),
    };

    Router::new().fallback(answer).with_state(state)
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
    manifest: Arc<StoManifest>,
    records: Arc<dyn Records>,
    weave: Arc<WeaveId>,
}

/// Any request: read as [`route`] reads it, and replied to as
/// [`serve`] says.
///
/// **`STOE-http-submit`.** A post is ingested and replied with the ID the
/// store handed out for it, or with the status its [`SubmitError`] names.
/// A body that is not a JSON object, or an `Idempotency-Key` that is not a
/// Structured Field String, never reaches the records: it is refused as a
/// shape error, in words, before the gate is asked.
async fn answer(State(state): State<AppState>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    // The body is read only where `route` reads one, a post of JSON to
    // `/records`: asked with a body that is any JSON, it says whether.
    let routed = match route(&read(&parts, b"{}".to_vec())) {
        Ok(Route::Submit { .. }) => match to_bytes(body, BODY_LIMIT).await {
            Ok(body) => route(&read(&parts, body.to_vec())),
            Err(error) => Err(request::Response::text(
                413,
                format!("Failed to buffer the request body: {error}"),
            )),
        },
        other => other,
    };
    let response = match routed {
        Err(refused) => refused,
        Ok(Route::Manifest) => Reply::manifest(&state.manifest).into(),
        Ok(Route::Health) => request::Response::health(Reply::health(&state.weave)),
        Ok(Route::Held) => Reply::held(state.records.held()).into(),
        Ok(Route::Record { id }) => Reply::record(&id, state.records.record(&id)).into(),
        Ok(Route::Submit {
            body,
            key,
            state: sent_to,
        }) => {
            let result = serve::posted(body).and_then(|record| {
                let key = serve::idempotency_key(key.as_deref())?;
                state.records.submit(record, key, sent_to.as_deref())
            });
            Reply::submitted(&result).into()
        }
    };
    send(response)
}

/// The request as `stoe-host` reads one. A header that is not UTF-8 is
/// read with what is not replaced.
fn read(parts: &Parts, body: Vec<u8>) -> request::Request {
    let header = |name: &str| {
        parts
            .headers
            .get(name)
            .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
    };
    request::Request {
        method: parts.method.as_str().to_string(),
        path: parts.uri.path().to_string(),
        query: parts.uri.query().map(str::to_string),
        content_type: header(CONTENT_TYPE.as_str()),
        authorization: header(AUTHORIZATION.as_str()),
        idempotency_key: header(serve::IDEMPOTENCY_KEY),
        body,
    }
}

/// The response as axum sends it: its status, its headers and its body.
fn send(response: request::Response) -> Response {
    let mut sent = Body::from(response.body).into_response();
    *sent.status_mut() =
        StatusCode::from_u16(response.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let headers = sent.headers_mut();
    let named = [
        (CONTENT_TYPE, response.content_type),
        (ALLOW, response.allow),
        (HeaderName::from_static(CHALLENGE.0), response.challenge),
    ];
    for (name, value) in named {
        if let Some(value) = value {
            headers.insert(name, HeaderValue::from_static(value));
        }
    }
    sent
}
