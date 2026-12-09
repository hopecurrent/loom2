//! The HTTP adapter: a loom's manifest, record polling, and record submission.
//!
//! Implements the wire requirements in `LOOM-http-manifest`,
//! `LOOM-http-poll`, and `LOOM-http-submit`. Records live in this process's
//! memory; this adapter owns no database.

use std::{
    sync::{Arc, LazyLock, LockResult, Mutex, MutexGuard},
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
use loom_core::{Envelope, LoomManifest, Stateful, Transition, WalkResult, walk};
use loom_engine::serve::{self, Reply};
use serde::Deserialize;

use crate::failure::StoreError;

/// The time now, in Unix milliseconds: what a submit hands its gate's guards.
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

/// The records this process holds, in production order.
///
/// Every envelope offered to a store is walked against the table passed to
/// [`Records::submit`] before it is stored, so the table's guard decides what
/// is accepted. A [`Store`] also carries the table it was built over, which is
/// the table [`router`] walks; [`store`] builds one over a table that allows
/// every envelope, and a loom with a table of its own uses [`store_with`].
#[derive(Clone)]
pub struct Store {
    table: &'static [Transition<EnvelopeView, ()>],
    records: Arc<Mutex<Vec<Envelope>>>,
}

impl Store {
    /// The stored envelopes, locked.
    ///
    /// The lock is public because a caller may seed or read the vector
    /// directly; an envelope that arrives over the wire goes through
    /// [`Records::submit`], and so through the table.
    pub fn lock(&self) -> LockResult<MutexGuard<'_, Vec<Envelope>>> {
        self.records.lock()
    }
}

/// An envelope as `walk()` sees it.
///
/// An envelope carries no state of its own and `walk()` matches rows on state.
/// An envelope's type is the axis a table names, so this view reports the type
/// as its state, and [`Store::submit`] passes the same type as the event. A
/// row can name the type in `from`, in `event`, or in both; `"*"` on either
/// side matches every type.
pub struct EnvelopeView(pub Envelope);

impl Stateful for EnvelopeView {
    fn state(&self) -> &str {
        &self.0.envelope_type
    }

    fn set_state(&mut self, new_state: String) {
        self.0.envelope_type = new_state;
    }
}

/// The table a plain [`store`] uses: one catch-all row with no guard.
///
/// A store built this way gates nothing, which is what a caller holding no
/// loom table needs; a loom passes its own table to [`store_with`] or
/// [`router_with`].
static ALLOW_ALL: LazyLock<Vec<Transition<EnvelopeView>>> = LazyLock::new(|| {
    vec![Transition {
        from: "*".to_string(),
        event: "*".to_string(),
        guard: None,
        to: Some("stored".to_string()),
        effects: Vec::new(),
    }]
});

/// The table that allows every envelope, for a loom whose gate is not a
/// table walked here: the engine's `step` replies to each arrival itself.
pub(crate) fn ungated() -> &'static [Transition<EnvelopeView, ()>] {
    &ALLOW_ALL
}

/// An empty in-memory record store that gates nothing.
#[must_use]
pub fn store() -> Store {
    store_with(&ALLOW_ALL)
}

/// An empty in-memory record store whose `table` decides what it accepts.
#[must_use]
pub fn store_with(table: &'static [Transition<EnvelopeView, ()>]) -> Store {
    Store {
        table,
        records: Arc::new(Mutex::new(Vec::new())),
    }
}

/// The record surface the HTTP adapter reads and writes.
///
/// A plain [`Store`] is one implementation. A loom that derives envelopes from
/// typed domain records implements this trait over its own state.
pub trait Records: Send + Sync {
    /// Envelopes of `record_type` produced strictly after `since`.
    ///
    /// A store that cannot be read replies with a [`StoreError`], so a caller
    /// can tell "nothing new" from "could not look".
    fn poll(&self, record_type: &str, since: u64) -> Result<Vec<Envelope>, StoreError>;

    /// The records of `record_type` the loom holds, each as it stands now.
    /// A store of envelopes alone holds no record in a state, and that is
    /// what a plain [`Store`] returns.
    fn held(&self, _record_type: &str) -> Result<Vec<Envelope>, StoreError> {
        Ok(Vec::new())
    }

    /// Ingest one envelope, walking `table` first.
    ///
    /// The table is the loom's gate, passed on every submit so no
    /// implementation can store without walking one. An error stores nothing
    /// and returns [`SubmitError::Gate`] carrying the guard's message. A
    /// duplicate ID is idempotent.
    fn submit(
        &self,
        table: &[Transition<EnvelopeView, ()>],
        envelope: Envelope,
    ) -> Result<(), SubmitError>;

    /// A notification arrived, with `body`: something upstream may be new
    /// ([`loom_engine::serve`]). What polls no upstream does nothing, and
    /// that is what a plain [`Store`] does.
    fn notified(&self, _body: &[u8]) {}
}

impl Records for Store {
    fn poll(&self, record_type: &str, since: u64) -> Result<Vec<Envelope>, StoreError> {
        let records = self.lock().map_err(|_| StoreError::Poisoned)?;

        Ok(records
            .iter()
            .filter(|envelope| {
                envelope.envelope_type == record_type && envelope.produced_at > since
            })
            .cloned()
            .collect())
    }

    fn submit(
        &self,
        table: &[Transition<EnvelopeView, ()>],
        envelope: Envelope,
    ) -> Result<(), SubmitError> {
        let view = EnvelopeView(envelope);

        match walk(table, &view, &view.0.envelope_type, &(), unix_ms()) {
            WalkResult::Allowed { .. } => {}
            WalkResult::Error { reason } => return Err(SubmitError::Gate { message: reason }),
        }

        let Ok(mut records) = self.lock() else {
            return Ok(());
        };

        if !records.iter().any(|existing| existing.id == view.0.id) {
            records.push(view.0);
        }

        Ok(())
    }
}

/// Build the router for a loom with `manifest`, reading and writing `records`.
///
/// The store carries the table it was built over, and that is the table every
/// submit through this router walks.
pub fn router(manifest: LoomManifest, records: Store) -> Router {
    let table = records.table;
    router_with(manifest, records, table)
}

/// Build the router for a loom with `manifest`, backed by any [`Records`] and
/// gating every submit through `table`.
pub fn router_with<S>(
    manifest: LoomManifest,
    records: S,
    table: &'static [Transition<EnvelopeView, ()>],
) -> Router
where
    S: Records + 'static,
{
    let state = AppState {
        manifest: Arc::new(manifest),
        records: Arc::new(records),
        table,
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
    table: &'static [Transition<EnvelopeView, ()>],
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
    sent(Reply::polled(state.records.poll(&record_type, query.since)))
}

/// `GET /held/:type` — return the records of `record_type` this loom holds,
/// each with its state and the time it entered that state.
async fn held(State(state): State<AppState>, Path(record_type): Path<String>) -> Response {
    sent(Reply::polled(state.records.held(&record_type)))
}

/// `POST /notify` — an upstream says it has something new. The result is the
/// same whatever the body says and whoever sent it: [`NOTIFIED`], and no body.
async fn notified(State(state): State<AppState>, body: Bytes) -> StatusCode {
    state.records.notified(&body);
    StatusCode::from_u16(NOTIFIED).unwrap_or(StatusCode::NO_CONTENT)
}

/// The reply as axum sends it: its status, and its body as JSON.
fn sent(reply: Reply) -> Response {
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
async fn submit(State(state): State<AppState>, Json(envelope): Json<Envelope>) -> Response {
    let id = envelope.id.clone();
    let result = serve::shape(&envelope).and_then(|()| state.records.submit(state.table, envelope));
    sent(Reply::submitted(&id, &result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_core::{Guard, Input, Times};
    use std::error::Error;
    use std::io;

    type TestResult = Result<(), Box<dyn Error>>;

    fn sample_manifest() -> LoomManifest {
        LoomManifest {
            name: "dev-loom".into(),
            id: "dev-loom::test".into(),
            consumes: vec!["work-item".into()],
            produces: vec!["candidate".into()],
            gate: "tests green, allowed paths only".into(),
            endpoint: "http://127.0.0.1:3001".into(),
        }
    }

    fn sample_envelope(id: &str, record_type: &str, produced_at: u64) -> Envelope {
        Envelope {
            input: None,
            id: id.into(),
            envelope_type: record_type.into(),
            schema_version: 1,
            produced_by: "dev-loom::test".into(),
            produced_at,
            depends_on: Vec::new(),
            record: serde_json::json!({"id": id}),
        }
    }

    /// A table that admits every envelope.
    fn pass(
        _view: &EnvelopeView,
        _input: Option<Input<'_>>,
        _params: &(),
        _at: Times,
    ) -> Option<String> {
        None
    }

    /// A table that errors on every envelope.
    fn error(
        _view: &EnvelopeView,
        _input: Option<Input<'_>>,
        _params: &(),
        _at: Times,
    ) -> Option<String> {
        Some("tests are red".to_string())
    }

    /// A one-row, catch-all table whose guard is `guard`.
    fn sample_table(guard: Guard<EnvelopeView>) -> &'static [Transition<EnvelopeView, ()>] {
        Box::leak(
            vec![Transition {
                from: "*".to_string(),
                event: "*".to_string(),
                guard: Some(guard),
                to: Some("stored".to_string()),
                effects: Vec::new(),
            }]
            .into_boxed_slice(),
        )
    }

    /// A table whose only row names a state and event no envelope has.
    fn no_matching_row() -> &'static [Transition<EnvelopeView, ()>] {
        Box::leak(
            vec![Transition {
                from: "queued".to_string(),
                event: "claim".to_string(),
                guard: None,
                to: Some("leased".to_string()),
                effects: Vec::new(),
            }]
            .into_boxed_slice(),
        )
    }

    fn push(records: &Store, envelope: Envelope) -> io::Result<()> {
        records
            .lock()
            .map_err(|_| io::Error::other("record store poisoned"))?
            .push(envelope);
        Ok(())
    }

    /// A real server bound to an ephemeral localhost port.
    ///
    /// Dropping it aborts the serve task, so a test never leaves a listener
    /// behind for the next test on the same runtime.
    struct Server {
        base: String,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    /// Bind `127.0.0.1:0`, learn the assigned port, and serve `router` there.
    async fn start(manifest: LoomManifest, records: Store) -> Result<Server, Box<dyn Error>> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let address = listener.local_addr()?;
        let app = router(manifest, records);

        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        Ok(Server {
            base: format!("http://{address}"),
            task,
        })
    }

    // -----------------------------------------------------------------------
    // **`LOOM-manifest`** / **`LOOM-http-manifest`.** `GET
    // /.well-known/loom.json` returns the manifest with name, id, consumes,
    // produces, gate, and endpoint.
    // -----------------------------------------------------------------------

    #[tokio::test]
    async fn loom_http_manifest_returns_200_with_every_manifest_field() -> TestResult {
        let expected = sample_manifest();
        let server = start(expected.clone(), store()).await?;

        let response = reqwest::Client::new()
            .get(format!("{}{MANIFEST_PATH}", server.base))
            .send()
            .await?;

        assert_eq!(response.status().as_u16(), 200);

        let manifest: LoomManifest = serde_json::from_str(&response.text().await?)?;
        assert_eq!(manifest.name, expected.name);
        assert_eq!(manifest.id, expected.id);
        assert_eq!(manifest.consumes, expected.consumes);
        assert_eq!(manifest.produces, expected.produces);
        assert_eq!(manifest.gate, expected.gate);
        assert_eq!(manifest.endpoint, expected.endpoint);
        Ok(())
    }

    // -----------------------------------------------------------------------
    // **`LOOM-envelope-poll`** / **`LOOM-http-poll`.** `GET
    // /records/:type?since=<ts>` returns envelopes of that type produced
    // strictly after the timestamp.
    // -----------------------------------------------------------------------

    #[tokio::test]
    async fn loom_http_poll_returns_only_envelopes_produced_after_since() -> TestResult {
        let records = store();
        push(&records, sample_envelope("old", "candidate", 100))?;
        push(&records, sample_envelope("new", "candidate", 200))?;
        push(&records, sample_envelope("other-type", "finding", 300))?;

        let server = start(sample_manifest(), records).await?;
        let response = reqwest::Client::new()
            .get(format!("{}{RECORDS_PATH}/candidate?since=100", server.base))
            .send()
            .await?;

        assert_eq!(response.status().as_u16(), 200);

        let envelopes: Vec<Envelope> = serde_json::from_str(&response.text().await?)?;
        assert_eq!(envelopes.len(), 1);
        assert_eq!(envelopes[0].id, "new");
        assert!(envelopes[0].produced_at > 100);
        Ok(())
    }

    /// Poison `records`: a thread takes the lock and unwinds while holding it.
    fn poison(records: &Store) {
        let held = records.clone();
        let _ = std::thread::spawn(move || {
            let _guard = held.lock();
            std::panic::resume_unwind(Box::new("poisoning the record store"));
        })
        .join();
    }

    /// **`LOOM-http-poll`** (with **`LOOM-failure-kinds`**). A store whose
    /// lock is poisoned says so: `poll` returns `StoreError::Poisoned`, not an
    /// empty list that would read as "nothing new".
    #[test]
    fn looms_http_poll_poisoned_store_is_a_store_error() -> TestResult {
        let records = store();
        push(&records, sample_envelope("held", "candidate", 100))?;
        poison(&records);

        assert!(matches!(
            records.poll("candidate", 0),
            Err(StoreError::Poisoned)
        ));
        Ok(())
    }

    /// **`LOOM-http-poll`** (with **`LOOM-failure-kinds`**). The poll handler
    /// replies to a poisoned store with 500 and the JSON error body a refused
    /// submit gets.
    #[tokio::test]
    async fn looms_http_poll_poisoned_store_replies_500() -> TestResult {
        let records = store();
        poison(&records);

        let server = start(sample_manifest(), records).await?;
        let response = reqwest::Client::new()
            .get(format!("{}{RECORDS_PATH}/candidate", server.base))
            .send()
            .await?;

        assert_eq!(response.status().as_u16(), 500);

        let body: serde_json::Value = serde_json::from_str(&response.text().await?)?;
        assert_eq!(
            body.get("error").and_then(|error| error.as_str()),
            Some("record store poisoned")
        );
        Ok(())
    }

    // -----------------------------------------------------------------------
    // **`LOOM-http-submit`.** `POST /records` ingests an envelope, replies
    // 201 with its ID, and keeps only one copy of a duplicate ID.
    // -----------------------------------------------------------------------

    #[tokio::test]
    async fn loom_http_submit_returns_201_and_duplicate_id_is_idempotent() -> TestResult {
        let server = start(sample_manifest(), store()).await?;
        let client = reqwest::Client::new();
        let envelope = sample_envelope("ev-001", "candidate", 100);
        let body = serde_json::to_vec(&envelope)?;

        for _ in 0..2 {
            let response = client
                .post(format!("{}{RECORDS_PATH}", server.base))
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body.clone())
                .send()
                .await?;

            assert_eq!(response.status().as_u16(), 201);

            let submitted: serde_json::Value = serde_json::from_str(&response.text().await?)?;
            assert_eq!(
                submitted.get("id").and_then(|id| id.as_str()),
                Some("ev-001")
            );
        }

        let response = client
            .get(format!("{}{RECORDS_PATH}/candidate?since=0", server.base))
            .send()
            .await?;
        let envelopes: Vec<Envelope> = serde_json::from_str(&response.text().await?)?;
        assert_eq!(envelopes.len(), 1);
        assert_eq!(envelopes[0].id, "ev-001");
        Ok(())
    }

    // -----------------------------------------------------------------------
    // **`LOOM-http-poll`.** Polling a record type with no stored envelopes
    // returns an empty array, not an error and not 404.
    // -----------------------------------------------------------------------

    #[tokio::test]
    async fn loom_http_poll_unknown_type_returns_empty_array() -> TestResult {
        let records = store();
        push(&records, sample_envelope("known", "candidate", 100))?;

        let server = start(sample_manifest(), records).await?;
        let response = reqwest::Client::new()
            .get(format!("{}{RECORDS_PATH}/unknown-type", server.base))
            .send()
            .await?;

        assert_eq!(response.status().as_u16(), 200);

        let envelopes: Vec<Envelope> = serde_json::from_str(&response.text().await?)?;
        assert!(envelopes.is_empty());
        Ok(())
    }

    /// A store of envelopes alone holds no record in a state: what it
    /// serves at `/records` it does not hold.
    #[tokio::test]
    async fn loom_http_plain_store_holds_nothing() -> TestResult {
        let records = store();
        push(&records, sample_envelope("known", "candidate", 100))?;

        let server = start(sample_manifest(), records).await?;
        let response = reqwest::Client::new()
            .get(format!("{}{HELD_PATH}/candidate", server.base))
            .send()
            .await?;

        assert_eq!(response.status().as_u16(), 200);
        let envelopes: Vec<Envelope> = serde_json::from_str(&response.text().await?)?;
        assert!(envelopes.is_empty());
        Ok(())
    }

    // -----------------------------------------------------------------------
    // **`LOOM-http-submit`.** A shape error replies with 400 and names the field.
    // -----------------------------------------------------------------------

    #[test]
    fn loom_http_submit_shape_error_is_400_and_names_the_field() {
        let error = SubmitError::Shape { field: "id".into() };

        assert_eq!(error.status(), StatusCode::BAD_REQUEST.as_u16());
        assert_eq!(error.to_string(), "invalid id");
    }

    // -----------------------------------------------------------------------
    // **`LOOM-http-submit`.** A gate error replies with 422 and carries the gate's
    // message.
    // -----------------------------------------------------------------------

    #[test]
    fn loom_http_submit_gate_error_is_422_and_carries_the_message() {
        let error = SubmitError::Gate {
            message: "tests are red".into(),
        };

        assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY.as_u16());
        assert_eq!(error.to_string(), "tests are red");
    }

    // -----------------------------------------------------------------------
    // **`LOOM-http-submit`.** A well-formed envelope still reaches the gate: a
    // gate that errors replies with 422 and the gate's message, and nothing is
    // stored.
    // -----------------------------------------------------------------------

    #[tokio::test]
    async fn loom_http_submit_gate_error_replies_422_with_its_message() -> TestResult {
        let records = store_with(sample_table(Box::new(error)));
        let server = start(sample_manifest(), records).await?;

        let response = reqwest::Client::new()
            .post(format!("{}{RECORDS_PATH}", server.base))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(serde_json::to_vec(&sample_envelope(
                "ev-gated",
                "candidate",
                100,
            ))?)
            .send()
            .await?;

        assert_eq!(response.status().as_u16(), 422);

        let body: serde_json::Value = serde_json::from_str(&response.text().await?)?;
        assert_eq!(
            body.get("error").and_then(|error| error.as_str()),
            Some("tests are red")
        );
        Ok(())
    }

    // -----------------------------------------------------------------------
    // **`LOOM-envelope-fields`** / **`LOOM-http-submit`.** A well-formed JSON
    // body whose envelope has an empty field is refused as malformed: 400, and
    // the body names the field. The gate is never asked.
    // -----------------------------------------------------------------------

    /// POST `envelope` and check it is refused as a shape error naming `field`,
    /// with nothing stored.
    async fn assert_shape_refusal(envelope: Envelope, field: &str) -> TestResult {
        let records = store();
        let server = start(sample_manifest(), records.clone()).await?;

        let response = reqwest::Client::new()
            .post(format!("{}{RECORDS_PATH}", server.base))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(serde_json::to_vec(&envelope)?)
            .send()
            .await?;

        assert_eq!(response.status().as_u16(), 400);

        let expected = format!("invalid {field}");
        let body: serde_json::Value = serde_json::from_str(&response.text().await?)?;
        assert_eq!(
            body.get("error").and_then(|error| error.as_str()),
            Some(expected.as_str())
        );

        let stored = records
            .lock()
            .map_err(|_| io::Error::other("record store poisoned"))?
            .len();
        assert_eq!(stored, 0);
        Ok(())
    }

    /// **`LOOM-http-submit`.** An empty `id` is refused, and the body names it.
    #[tokio::test]
    async fn loom_http_submit_empty_id_replies_400_and_names_id() -> TestResult {
        let mut envelope = sample_envelope("ev-empty-id", "candidate", 100);
        envelope.id = String::new();

        assert_shape_refusal(envelope, "id").await
    }

    /// **`LOOM-http-submit`.** An empty `type` is refused, and the body names
    /// it.
    #[tokio::test]
    async fn loom_http_submit_empty_type_replies_400_and_names_type() -> TestResult {
        let mut envelope = sample_envelope("ev-empty-type", "candidate", 100);
        envelope.envelope_type = String::new();

        assert_shape_refusal(envelope, "type").await
    }

    /// **`LOOM-http-submit`.** A `producedAt` of 0 is refused, and the body
    /// names it.
    #[tokio::test]
    async fn loom_http_submit_zero_produced_at_replies_400_and_names_produced_at() -> TestResult {
        let envelope = sample_envelope("ev-zero-time", "candidate", 0);

        assert_shape_refusal(envelope, "producedAt").await
    }

    // -----------------------------------------------------------------------
    // **`LOOM-walk`** / **`LOOM-guard`.** The store's table decides what it
    // accepts: a guard that passes stores the envelope, a guard that errors
    // stores nothing and replies with the guard's message.
    // -----------------------------------------------------------------------

    /// **`LOOM-guard`.** A guard returning `None` stores the envelope, and a
    /// poll returns it.
    #[test]
    fn looms_guard_passed_envelope_is_stored() {
        let table = sample_table(Box::new(pass));
        let records = store_with(table);

        assert!(
            records
                .submit(table, sample_envelope("ev-pass", "candidate", 100))
                .is_ok()
        );

        let stored = records.poll("candidate", 0).unwrap_or_default();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].id, "ev-pass");
    }

    /// **`LOOM-guard`.** A guard returning `Some(reason)` stores nothing and
    /// the submit error carries that reason.
    #[test]
    fn looms_guard_erroring_envelope_is_not_stored() {
        let table = sample_table(Box::new(error));
        let records = store_with(table);

        let error = records
            .submit(table, sample_envelope("ev-fail", "candidate", 100))
            .err();

        assert!(matches!(
            error,
            Some(SubmitError::Gate { ref message }) if message == "tests are red"
        ));
        assert!(matches!(records.poll("candidate", 0), Ok(stored) if stored.is_empty()));
    }

    /// **`LOOM-walk`.** An envelope no row matches is not stored, and the
    /// error says which state and event were looked for.
    #[test]
    fn looms_walk_unmatched_envelope_is_not_stored() {
        let table = no_matching_row();
        let records = store_with(table);

        let reason = records
            .submit(table, sample_envelope("ev-none", "work-item", 100))
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();

        assert!(reason.contains("no transition"), "{reason}");
        assert!(reason.contains("work-item"), "{reason}");
        assert!(matches!(records.poll("work-item", 0), Ok(stored) if stored.is_empty()));
    }

    /// **`LOOM-walk`.** The table passed to a submit is the one it walks, not
    /// the table the store was built over.
    #[test]
    fn looms_walk_submit_walks_the_table_it_is_given() {
        let records = store_with(sample_table(Box::new(pass)));
        let refusing = sample_table(Box::new(error));

        let outcome = records.submit(refusing, sample_envelope("ev-given", "candidate", 100));

        assert!(matches!(
            outcome,
            Err(SubmitError::Gate { ref message }) if message == "tests are red"
        ));
        assert!(matches!(records.poll("candidate", 0), Ok(stored) if stored.is_empty()));
    }

    /// **`LOOM-walk`.** An envelope view reports the envelope's type as its
    /// state, which is the axis a table row matches.
    #[test]
    fn looms_walk_envelope_view_reports_its_type() {
        let mut view = EnvelopeView(sample_envelope("ev-view", "candidate", 100));

        assert_eq!(view.state(), "candidate");
        view.set_state("admission".to_string());
        assert_eq!(view.state(), "admission");
    }

    // -----------------------------------------------------------------------
    // A path the router does not serve replies with 404.
    // -----------------------------------------------------------------------

    #[tokio::test]
    async fn loom_http_unknown_path_returns_404() -> TestResult {
        let server = start(sample_manifest(), store()).await?;
        let response = reqwest::Client::new()
            .get(format!("{}/not-a-loom-path", server.base))
            .send()
            .await?;

        assert_eq!(response.status().as_u16(), 404);
        Ok(())
    }
}
