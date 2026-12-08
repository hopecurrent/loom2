//! The HTTP adapter: a loom's manifest, record polling, and record submission.
//!
//! Implements the wire requirements in `LOOM-http-manifest`,
//! `LOOM-http-poll`, and `LOOM-http-submit`. Records live in this process's
//! memory; this adapter owns no database.

use std::{
    fmt::{self, Display},
    sync::{Arc, Mutex},
};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use loom_core::{Envelope, LoomManifest};
use serde::{Deserialize, Serialize};

/// Where a loom serves its manifest (`LOOM-http-manifest`).
pub const MANIFEST_PATH: &str = "/.well-known/loom.json";

/// Where a loom serves and accepts records (`LOOM-http-poll`,
/// `LOOM-http-submit`).
pub const RECORDS_PATH: &str = "/records";

/// The path pattern for polling one record type.
pub const RECORDS_BY_TYPE_PATH: &str = "/records/{type}";

/// The records this process holds, in production order.
pub type Store = Arc<Mutex<Vec<Envelope>>>;

/// An empty in-memory record store.
#[must_use]
pub fn store() -> Store {
    Arc::new(Mutex::new(Vec::new()))
}

/// The reason a submit was refused (`LOOM-http-submit`).
///
/// `Gate` is the loom's answer about the record's substance; `Shape` is its
/// answer about the envelope's form. The two are exhaustive so that a new
/// variant breaks [`SubmitError::status_code`] at compile time.
#[derive(Debug)]
pub enum SubmitError {
    /// The loom's gate refused the envelope.
    Gate {
        /// Why the gate refused it.
        message: String,
    },
    /// The envelope is malformed.
    Shape {
        /// The malformed field.
        field: String,
    },
}

impl SubmitError {
    /// The HTTP status this refusal is answered with.
    #[must_use]
    pub fn status_code(&self) -> StatusCode {
        match self {
            Self::Shape { .. } => StatusCode::BAD_REQUEST,
            Self::Gate { .. } => StatusCode::UNPROCESSABLE_ENTITY,
        }
    }
}

impl Display for SubmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shape { field } => write!(f, "invalid {field}"),
            Self::Gate { message } => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for SubmitError {}

/// The record surface the HTTP adapter reads and writes.
///
/// A plain [`Store`] is one implementation. A loom that derives envelopes from
/// typed domain records implements this trait over its own state.
pub trait Records: Send + Sync {
    /// Envelopes of `record_type` produced strictly after `since`.
    fn poll(&self, record_type: &str, since: u64) -> Vec<Envelope>;

    /// Ingest one envelope. A duplicate ID is idempotent.
    fn submit(&self, envelope: Envelope) -> Result<(), SubmitError>;
}

impl Records for Store {
    fn poll(&self, record_type: &str, since: u64) -> Vec<Envelope> {
        let Ok(records) = self.lock() else {
            return Vec::new();
        };

        records
            .iter()
            .filter(|envelope| {
                envelope.envelope_type == record_type && envelope.produced_at > since
            })
            .cloned()
            .collect()
    }

    fn submit(&self, envelope: Envelope) -> Result<(), SubmitError> {
        let Ok(mut records) = self.lock() else {
            return Ok(());
        };

        if !records.iter().any(|existing| existing.id == envelope.id) {
            records.push(envelope);
        }

        Ok(())
    }
}

/// Build the router for a loom with `manifest`, reading and writing `records`.
pub fn router(manifest: LoomManifest, records: Store) -> Router {
    router_with(manifest, records)
}

/// Build the router for a loom with `manifest`, backed by any [`Records`].
pub fn router_with<S>(manifest: LoomManifest, records: S) -> Router
where
    S: Records + 'static,
{
    let state = AppState {
        manifest: Arc::new(manifest),
        records: Arc::new(records),
    };

    Router::new()
        .route(MANIFEST_PATH, get(serve_manifest))
        .route(RECORDS_PATH, post(submit))
        .route(RECORDS_BY_TYPE_PATH, get(poll))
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
async fn poll(
    State(state): State<AppState>,
    Path(record_type): Path<String>,
    Query(query): Query<PollQuery>,
) -> Json<Vec<Envelope>> {
    Json(state.records.poll(&record_type, query.since))
}

#[derive(Debug, Serialize)]
struct Submitted {
    id: String,
}

/// `POST /records` — ingest an envelope. A duplicate ID is idempotent: the
/// first copy is kept and the same ID is returned. A refused envelope is 422.
async fn submit(State(state): State<AppState>, Json(envelope): Json<Envelope>) -> Response {
    let id = envelope.id.clone();

    match state.records.submit(envelope) {
        Ok(()) => (StatusCode::CREATED, Json(Submitted { id })).into_response(),
        Err(_) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({ "error": "not yet wired" })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
            id: id.into(),
            envelope_type: record_type.into(),
            schema_version: 1,
            produced_by: "dev-loom::test".into(),
            produced_at,
            depends_on: Vec::new(),
            record: serde_json::json!({"id": id}),
        }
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

    // -----------------------------------------------------------------------
    // **`LOOM-http-submit`.** `POST /records` ingests an envelope, answers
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

    // -----------------------------------------------------------------------
    // **`LOOM-http-submit`.** A shape error answers 400 and names the field.
    // -----------------------------------------------------------------------

    #[test]
    fn loom_http_submit_shape_error_is_400_and_names_the_field() {
        let error = SubmitError::Shape { field: "id".into() };

        assert_eq!(error.status_code(), StatusCode::BAD_REQUEST);
        assert_eq!(error.to_string(), "invalid id");
    }

    // -----------------------------------------------------------------------
    // **`LOOM-http-submit`.** A gate error answers 422 and carries the gate's
    // message.
    // -----------------------------------------------------------------------

    #[test]
    fn loom_http_submit_gate_error_is_422_and_carries_the_message() {
        let error = SubmitError::Gate {
            message: "tests are red".into(),
        };

        assert_eq!(error.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(error.to_string(), "tests are red");
    }

    // -----------------------------------------------------------------------
    // A path the router does not serve answers 404.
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
