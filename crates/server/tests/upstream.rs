//! `HttpUpstream` against looms started in the test, over real HTTP.
//!
//! **`LOOM-weave-no-orchestrator`.** An upstream is found by its manifest: the
//! tests give `HttpUpstream` a URL and nothing else about the loom behind it.
//! Each loom here is the project's own router on port 0, or a stub router where
//! a test must count requests or reply wrongly.

mod support;

use std::error::Error;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::http::StatusCode;
use axum::{Json, Router, routing::get};
use loom_core::{Envelope, LoomManifest};
use loom_engine::failure::FailureKind;
use loom_server::http::{self, MANIFEST_PATH, RECORDS_BY_TYPE_PATH};
use loom_server::upstream::{HttpUpstream, UpstreamError};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

type TestResult = Result<(), Box<dyn Error>>;

const CANDIDATE: &str = "candidate";

/// A queued candidate whose checks have not passed yet.
fn candidate(id: &str) -> Value {
    json!({
        "id": id,
        "state": "queued",
        "merge_ok": false,
        "type_ok": false,
        "lint_ok": false,
    })
}

/// A loom serving on a random localhost port until it is dropped.
struct Loom {
    base: String,
    address: SocketAddr,
    records: support::StandIn,
    server: JoinHandle<()>,
}

impl Drop for Loom {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Loom {
    /// Start a loom whose manifest says it produces `produces`.
    async fn start(produces: &[&str]) -> Result<Self, Box<dyn Error>> {
        Self::start_at(TcpListener::bind(("127.0.0.1", 0)).await?, produces)
    }

    /// Start the same loom on a listener the test already bound.
    fn start_at(listener: TcpListener, produces: &[&str]) -> Result<Self, Box<dyn Error>> {
        let address = listener.local_addr()?;
        let base = format!("http://{address}");
        let records = support::StandIn::new();
        let app = http::router(manifest(&base, produces), records.clone());
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        Ok(Self {
            base,
            address,
            records,
            server,
        })
    }

    /// Put one envelope in the loom's store, as its own effects would.
    fn hold(&self, envelope: Envelope) -> TestResult {
        self.records.hold(envelope);
        Ok(())
    }
}

fn manifest(base: &str, produces: &[&str]) -> LoomManifest {
    LoomManifest {
        name: "dev-loom".to_string(),
        id: "dev-loom::upstream-test".to_string(),
        consumes: vec!["work-item".to_string()],
        produces: produces.iter().map(ToString::to_string).collect(),
        gate: "tests green, allowed paths only".to_string(),
        endpoint: base.to_string(),
    }
}

fn envelope(id: &str, record_type: &str, produced_at: u64) -> Result<Envelope, Box<dyn Error>> {
    Ok(Envelope {
        input: None,
        id: id.to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: "dev-loom::upstream-test".to_string(),
        produced_at,
        depends_on: vec![format!("work-item-of-{id}")],
        record: candidate(id),
    })
}

fn ids(envelopes: &[Envelope<Value>]) -> Vec<&str> {
    envelopes
        .iter()
        .map(|envelope| envelope.id.as_str())
        .collect()
}

/// A URL on localhost that nothing listens on.
async fn closed_port() -> Result<SocketAddr, Box<dyn Error>> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    Ok(listener.local_addr()?)
}

/// A stub loom: it counts manifest requests, and replies to every poll with
/// `status` and a body that is no envelope list.
async fn stub(
    produces: &[&str],
    status: StatusCode,
) -> Result<(String, Arc<AtomicUsize>, JoinHandle<()>), Box<dyn Error>> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let base = format!("http://{}", listener.local_addr()?);
    let manifest = manifest(&base, produces);
    let asked = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&asked);

    let app = Router::new()
        .route(
            MANIFEST_PATH,
            get(move || {
                counter.fetch_add(1, Ordering::SeqCst);
                let manifest = manifest.clone();
                async move { Json(manifest) }
            }),
        )
        .route(
            RECORDS_BY_TYPE_PATH,
            get(move || async move { (status, Json("not envelopes")) }),
        );
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok((base, asked, server))
}

/// **`LOOM-weave-no-orchestrator`** / **`LOOM-envelope-poll`.** Given only a
/// URL, the upstream reads the loom's manifest and polls the envelopes of the
/// type it consumes, with every envelope field intact.
#[tokio::test]
async fn looms_weave_http_upstream_polls_a_running_loom() -> TestResult {
    let loom = Loom::start(&[CANDIDATE]).await?;
    loom.hold(envelope("cand-1", CANDIDATE, 100)?)?;
    loom.hold(envelope("cand-2", CANDIDATE, 200)?)?;
    loom.hold(envelope("finding-1", "finding", 300)?)?;

    let upstream = HttpUpstream::new(format!("{}/", loom.base), [CANDIDATE]);
    let envelopes: Vec<Envelope<Value>> = upstream.poll(0).await?;

    assert_eq!(upstream.endpoint(), loom.base);
    assert_eq!(ids(&envelopes), ["cand-1", "cand-2"]);
    let first = &envelopes[0];
    assert_eq!(first.envelope_type, CANDIDATE);
    assert_eq!(first.schema_version, 1);
    assert_eq!(first.produced_by, "dev-loom::upstream-test");
    assert_eq!(first.produced_at, 100);
    assert_eq!(first.depends_on, ["work-item-of-cand-1"]);
    assert_eq!(first.record, candidate("cand-1"));

    Ok(())
}

/// **`LOOM-envelope-poll`.** A poll replies only with envelopes produced
/// strictly after the cursor it is given.
#[tokio::test]
async fn looms_envelope_http_upstream_polls_from_the_cursor() -> TestResult {
    let loom = Loom::start(&[CANDIDATE]).await?;
    loom.hold(envelope("cand-1", CANDIDATE, 100)?)?;
    loom.hold(envelope("cand-2", CANDIDATE, 200)?)?;
    let upstream = HttpUpstream::new(loom.base.clone(), [CANDIDATE]);

    let after_first: Vec<Envelope<Value>> = upstream.poll(100).await?;
    let after_last: Vec<Envelope<Value>> = upstream.poll(200).await?;

    assert_eq!(ids(&after_first), ["cand-2"]);
    assert!(after_last.is_empty());

    Ok(())
}

/// **`LOOM-weave-no-orchestrator`.** The manifest decides what is polled: a
/// loom that does not say it produces a type is not asked for it, even when it
/// holds such an envelope.
#[tokio::test]
async fn looms_weave_http_upstream_asks_only_for_what_the_manifest_produces() -> TestResult {
    let loom = Loom::start(&["finding"]).await?;
    loom.hold(envelope("cand-1", CANDIDATE, 100)?)?;
    let upstream = HttpUpstream::new(loom.base.clone(), [CANDIDATE]);

    let envelopes: Vec<Envelope<Value>> = upstream.poll(0).await?;

    assert!(envelopes.is_empty());

    Ok(())
}

/// **`LOOM-weave-no-orchestrator`.** The manifest is read once: later polls
/// ask only for records.
#[tokio::test]
async fn looms_weave_http_upstream_reads_the_manifest_once() -> TestResult {
    let (base, asked, server) = stub(&["finding"], StatusCode::OK).await?;
    let upstream = HttpUpstream::new(base, [CANDIDATE]);

    for _ in 0..3 {
        let envelopes: Vec<Envelope<Value>> = upstream.poll(0).await?;
        assert!(envelopes.is_empty());
    }
    server.abort();

    assert_eq!(asked.load(Ordering::SeqCst), 1);

    Ok(())
}

/// **`LOOM-weave-cycle`.** An upstream on a closed port is
/// `UpstreamError::Unreachable`, an upstream failure naming the endpoint.
#[tokio::test]
async fn looms_weave_http_upstream_on_a_closed_port_is_unreachable() -> TestResult {
    let endpoint = format!("http://{}", closed_port().await?);
    let upstream = HttpUpstream::new(endpoint.clone(), [CANDIDATE]);

    let polled: Result<Vec<Envelope<Value>>, UpstreamError> = upstream.poll(0).await;

    let Err(error) = polled else {
        return Err("a closed port replied to a poll".into());
    };
    assert_eq!(error.kind(), FailureKind::Upstream);
    assert!(
        matches!(&error, UpstreamError::Unreachable { endpoint: named, cause }
            if *named == endpoint && !cause.is_empty()),
        "{error}"
    );

    Ok(())
}

/// **`LOOM-weave-cycle`.** A loom may start before its upstream. The same
/// `HttpUpstream` that found nobody finds the loom once it is running.
#[tokio::test]
async fn looms_weave_http_upstream_finds_a_loom_that_starts_later() -> TestResult {
    let address = closed_port().await?;
    let upstream = HttpUpstream::new(format!("http://{address}"), [CANDIDATE]);

    let before: Result<Vec<Envelope<Value>>, UpstreamError> = upstream.poll(0).await;
    assert!(matches!(before, Err(UpstreamError::Unreachable { .. })));

    let loom = Loom::start_at(TcpListener::bind(address).await?, &[CANDIDATE])?;
    assert_eq!(loom.address, address);
    loom.hold(envelope("cand-late", CANDIDATE, 100)?)?;
    let after: Vec<Envelope<Value>> = upstream.poll(0).await?;

    assert_eq!(ids(&after), ["cand-late"]);

    Ok(())
}

/// **`LOOM-weave-cycle`.** An upstream that accepts the connection and never
/// replies is `UpstreamError::Timeout`.
#[tokio::test]
async fn looms_weave_http_upstream_that_never_replies_times_out() -> TestResult {
    // Bound and never accepted: the connection opens, and no result comes.
    let silent = TcpListener::bind(("127.0.0.1", 0)).await?;
    let endpoint = format!("http://{}", silent.local_addr()?);
    let upstream =
        HttpUpstream::new(endpoint.clone(), [CANDIDATE]).with_timeout(Duration::from_millis(100));

    let polled: Result<Vec<Envelope<Value>>, UpstreamError> = upstream.poll(0).await;

    let Err(error) = polled else {
        return Err("a silent upstream replied to a poll".into());
    };
    assert_eq!(error.kind(), FailureKind::Upstream);
    assert!(
        matches!(&error, UpstreamError::Timeout { endpoint: named } if *named == endpoint),
        "{error}"
    );

    Ok(())
}

/// **`LOOM-weave-cycle`.** An upstream that replies to a poll with an error
/// status is an `UpstreamError`, not an empty result: the caller must not
/// take "could not ask" for "nothing new".
#[tokio::test]
async fn looms_weave_http_upstream_error_status_is_not_an_empty_poll() -> TestResult {
    let (base, _asked, server) = stub(&[CANDIDATE], StatusCode::INTERNAL_SERVER_ERROR).await?;
    let upstream = HttpUpstream::new(base, [CANDIDATE]);

    let polled: Result<Vec<Envelope<Value>>, UpstreamError> = upstream.poll(0).await;
    server.abort();

    assert!(
        matches!(&polled, Err(UpstreamError::Unreachable { cause, .. }) if cause.contains("500")),
        "{polled:?}"
    );

    Ok(())
}

/// **`LOOM-envelope-fields`.** A poll replied with a body that is no list of
/// envelopes is an `UpstreamError`, not an empty result.
#[tokio::test]
async fn looms_envelope_http_upstream_malformed_body_is_not_an_empty_poll() -> TestResult {
    let (base, _asked, server) = stub(&[CANDIDATE], StatusCode::OK).await?;
    let upstream = HttpUpstream::new(base, [CANDIDATE]);

    let polled: Result<Vec<Envelope<Value>>, UpstreamError> = upstream.poll(0).await;
    server.abort();

    assert!(
        matches!(polled, Err(UpstreamError::Unreachable { .. })),
        "{polled:?}"
    );

    Ok(())
}
