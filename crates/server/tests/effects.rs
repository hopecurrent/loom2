//! What a loom produces on entering a state.
//!
//! **`LOOM-effects`.** A step performs nothing: what a record produces on
//! entering a state is returned by the step and appended to the store
//! (decision 0013). These tests step the dev and ci looms, built from their
//! definitions with the dev loom's payloads, at times the test chooses, and
//! read what each step produced. The last test serves a produced envelope
//! from a loom and polls it back over real HTTP.

use std::error::Error;
use std::time::Duration;

use loom_core::{Envelope, Stateful};
use loom_engine::{Engine, MemoryStore, Stepped};
use loom_server::construct::{Loom, LoomParts};
use loom_server::domains::ci::{self, Candidate};
use loom_server::domains::dev::{self, WorkItem};
use loom_server::effects::Lease;
use loom_server::http;
use loom_server::upstream::HttpUpstream;
use serde_json::{Value, json};
use tokio::net::TcpListener;

type TestResult = Result<(), Box<dyn Error>>;

const DEV: &str = "dev-loom::effects-test";
const CI: &str = "ci-loom::effects-test";

/// How long the leases in this file last, in milliseconds.
const LEASE_MS: u64 = 30 * 60_000;
const LEASE: Duration = Duration::from_millis(LEASE_MS);

type Dev = Engine<Value, MemoryStore<Value>>;

/// A queued record of the dev loom, with the fields a work item has and the
/// ones a work-result adds, so that it passes the finish gate.
fn work_item(id: &str) -> Value {
    item_in(id, "queued")
}

/// The same record in `state`.
fn item_in(id: &str, state: &str) -> Value {
    json!({
        "id": format!("item-{id}"),
        "state": state,
        "kind": "fix",
        "red_tests": [],
        "allowed_paths": [],
        "green_tests": [],
        "changed_files": [],
    })
}

/// The dev loom with leases of [`LEASE`], holding each of `items` under its
/// ID from the time 0.
fn dev_holding(items: Vec<(&str, Value)>) -> Result<Dev, String> {
    let mut parts: LoomParts<Value> = dev::definition(LEASE)
        .parts()
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.id = DEV.to_string();
    parts.manifest.endpoint = "http://dev.test".to_string();
    let loom = Loom::new(parts).map_err(|errors| format!("{errors:?}"))?;

    let mut store = MemoryStore::new();
    for (id, item) in items {
        store.insert(id, item, 0);
    }
    Ok(Engine::new(loom, store))
}

/// The dev loom holding one queued work item, under the ID `wi-1`.
fn one_queued() -> Result<Dev, String> {
    dev_holding(vec![("wi-1", work_item("wi-1"))])
}

/// One step of `dev` at `now`, with nothing arriving.
fn step(dev: &mut Dev, now: u64) -> Result<Stepped, Box<dyn Error>> {
    Ok(dev.step(&[], now)?)
}

fn state_of(dev: &Dev, id: &str) -> Option<String> {
    dev.store()
        .get(id)
        .map(|held| held.record().state().to_string())
}

/// **`LOOM-effects`** / **`LOOM-envelope-fields`.** A record that becomes
/// the candidate produces one `candidate` envelope, produced by this loom,
/// with the record's envelope in `dependsOn`.
#[test]
fn looms_effects_dev_loom_produces_one_candidate_depending_on_the_work_item() -> TestResult {
    let mut dev = dev_holding(vec![("wi-1", item_in("wi-1", "returned"))])?;

    let produced = step(&mut dev, 1_000)?.produced;

    assert_eq!(state_of(&dev, "wi-1").as_deref(), Some("candidate"));
    assert_eq!(produced.len(), 1);
    let envelope = &produced[0];
    assert_eq!(envelope.id, "wi-1::candidate::0");
    assert_eq!(envelope.envelope_type, "candidate");
    assert_eq!(envelope.schema_version, 1);
    assert_eq!(envelope.produced_by, DEV);
    assert_eq!(envelope.produced_at, 1_000);
    assert_eq!(envelope.depends_on, ["wi-1"]);
    let candidate: Candidate = serde_json::from_value(envelope.record.clone())?;
    assert_eq!(candidate.id, "item-wi-1");
    assert_eq!(candidate.state, "queued");
    assert!(candidate.checks_green());

    // What was produced is handed over once, and kept in the store.
    assert!(step(&mut dev, 1_001)?.produced.is_empty());
    assert_eq!(dev.store().produced(), produced);

    Ok(())
}

/// **`LOOM-effects`.** The dev definition names no effect for what it
/// produces, and the step produces it all the same: a work item taken from
/// `queued` to `leased` produces one `lease` envelope, on entering `leased`
/// and in no step after it, and a record that goes from `returned` to
/// `candidate` produces one `candidate` envelope, because the definition
/// produces a `candidate` on entering `candidate`.
#[test]
fn looms_effects_a_step_produces_what_the_definition_produces_on_entering() -> TestResult {
    let mut dev = dev_holding(vec![
        ("wi-1", work_item("wi-1")),
        ("wi-2", item_in("wi-2", "candidate")),
    ])?;

    let mut leases = Vec::new();
    for now in [1_000, 1_001] {
        leases.extend(step(&mut dev, now)?.produced);
    }
    assert_eq!(state_of(&dev, "wi-1").as_deref(), Some("leased"));
    assert_eq!(leases.len(), 1);
    assert_eq!(
        (leases[0].id.as_str(), leases[0].produced_at),
        ("wi-1::lease::0", 1_000)
    );

    let mut dev = dev_holding(vec![("wi-2", item_in("wi-2", "returned"))])?;
    let produced = step(&mut dev, 1_002)?.produced;

    // No effect is named on the row that was taken: one envelope, the one
    // the definition produces on entering.
    assert_eq!(state_of(&dev, "wi-2").as_deref(), Some("candidate"));
    assert_eq!(produced.len(), 1);
    assert_eq!(produced[0].id, "wi-2::candidate::0");
    assert_eq!(produced[0].envelope_type, "candidate");
    assert_eq!(produced[0].depends_on, ["wi-2"]);
    assert_eq!(produced[0].produced_at, 1_002);

    Ok(())
}

/// **`LOOM-effects`.** The ci loom produces an `admission` or a `rejection`,
/// each depending on the candidate's envelope and carrying the candidate as
/// it stands in the state it has entered.
#[test]
fn looms_effects_ci_loom_produces_an_admission_or_a_rejection() -> TestResult {
    let testing = |id: &str, lint_ok: bool| {
        let mut candidate = Candidate::new(id);
        candidate.state = "testing".to_string();
        candidate.merge_ok = true;
        candidate.type_ok = true;
        candidate.lint_ok = lint_ok;
        candidate
    };
    let mut parts: LoomParts<Candidate> = ci::definition()
        .parts()
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.id = CI.to_string();
    parts.manifest.endpoint = "http://ci.test".to_string();
    let loom = Loom::new(parts).map_err(|errors| format!("{errors:?}"))?;
    let mut store = MemoryStore::new();
    store.insert("green", testing("c-green", true), 0);
    store.insert("red", testing("c-red", false), 0);
    let mut ci = Engine::new(loom, store);

    let produced = ci.step(&[], 1_000)?.produced;

    assert_eq!(produced.len(), 2);
    let (admission, rejection) = (&produced[0], &produced[1]);
    assert_eq!(admission.id, "green::admission::0");
    assert_eq!(admission.envelope_type, "admission");
    assert_eq!(admission.produced_by, CI);
    assert_eq!(admission.depends_on, ["green"]);
    let admitted: Candidate = serde_json::from_value(admission.record.clone())?;
    assert_eq!(
        (admitted.id.as_str(), admitted.state()),
        ("c-green", "admitted")
    );
    assert_eq!(rejection.id, "red::rejection::0");
    assert_eq!(rejection.envelope_type, "rejection");
    assert_eq!(rejection.depends_on, ["red"]);
    let rejected: Candidate = serde_json::from_value(rejection.record.clone())?;
    assert_eq!(
        (rejected.id.as_str(), rejected.state()),
        ("c-red", "rejected")
    );

    Ok(())
}

/// **`LOOM-effects`** / **`LOOM-construct`.** Claiming a work item names no
/// effect and changes nothing in it but its state: the lease is not a field
/// of the work item. The time it was claimed is the time it entered
/// `leased`, which the store keeps.
#[test]
fn looms_effects_claim_names_no_effect_and_stamps_nothing_on_the_work_item() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let mut dev = one_queued()?;

    let produced = step(&mut dev, T)?.produced;

    // The lease, and no envelope for an effect: the row names none.
    assert_eq!(produced.len(), 1);
    assert_eq!(produced[0].envelope_type, "lease");
    let held = dev.store().get("wi-1").ok_or("the work item is gone")?;
    assert_eq!(held.record(), &item_in("wi-1", "leased"));
    assert_eq!(held.entered_at, T);

    Ok(())
}

/// **`LOOM-effects`.** Claiming a work item produces one `lease` envelope
/// whose `dependsOn` names the work item. It carries what a runner needs:
/// the item's ID, repository, base commit, brief path, allowed paths and
/// red tests, and when the lease runs out, which is the time the item
/// entered `leased` plus the lease length.
#[test]
fn looms_effects_claim_produces_one_lease_that_depends_on_the_work_item() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let mut item = WorkItem::new(
        "wi-1",
        "fix",
        vec!["login".to_string()],
        vec!["src/".to_string()],
    );
    item.repository = Some("example/widgets".to_string());
    item.base = Some("7414ee1".to_string());
    item.brief_path = Some("design/work/15.7.md".to_string());
    let mut dev = dev_holding(vec![("wi-1", serde_json::to_value(item)?)])?;

    let written = step(&mut dev, T)?.produced;

    assert_eq!(written.len(), 1);
    let envelope = &written[0];
    assert_eq!(envelope.id, "wi-1::lease::0");
    assert_eq!(envelope.envelope_type, "lease");
    assert_eq!(envelope.depends_on, ["wi-1"]);
    assert_eq!(envelope.produced_by, DEV);
    assert_eq!(envelope.produced_at, T);
    let lease: Lease = serde_json::from_value(envelope.record.clone())?;
    assert_eq!(
        lease,
        Lease {
            id: "wi-1".to_string(),
            repository: Some("example/widgets".to_string()),
            base: Some("7414ee1".to_string()),
            brief_path: Some("design/work/15.7.md".to_string()),
            allowed_paths: vec!["src/".to_string()],
            red_tests: vec!["login".to_string()],
            lease_expiry: T + LEASE_MS,
        }
    );

    Ok(())
}

/// **`LOOM-effects`** / **`LOOM-timeout`.** A work item leased for the lease
/// length is queued and claimed again, and the second claim produces a
/// second `lease`: a new record, under an ID of its own, with an expiry
/// counted from the second claim. Its ID carries when the item went back
/// to the queue, which is the stay it left to be leased again.
#[test]
fn looms_effects_reclaim_and_claim_again_produces_a_second_lease_that_ends_later() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let mut dev = one_queued()?;

    let first = step(&mut dev, T)?.produced;
    assert_eq!(first.len(), 1);

    // No step runs until the lease has run out: back in the queue, claimed
    // again.
    let later = T + LEASE_MS;
    let mut states = Vec::new();
    let mut second = Vec::new();
    for now in [later, later + 1] {
        second.extend(step(&mut dev, now)?.produced);
        states.push(state_of(&dev, "wi-1"));
    }
    assert_eq!(
        states,
        ["queued", "leased"].map(|state| Some(state.to_string()))
    );

    assert_eq!(second.len(), 1, "{second:?}");
    assert_eq!(first[0].id, "wi-1::lease::0");
    assert_eq!(second[0].id, format!("wi-1::lease::{later}"));
    assert_eq!(dev.store().produced().len(), 2);
    assert_eq!(second[0].depends_on, ["wi-1"]);
    assert!(second[0].produced_at > first[0].produced_at);
    let expiry = |envelope: &Envelope| -> Result<u64, serde_json::Error> {
        Ok(serde_json::from_value::<Lease>(envelope.record.clone())?.lease_expiry)
    };
    assert_eq!(expiry(&first[0])?, T + LEASE_MS);
    assert_eq!(expiry(&second[0])?, later + 1 + LEASE_MS);

    Ok(())
}

/// **`LOOM-envelope-fields`** / **`LOOM-http-poll`.** The envelope the dev
/// loom produces is one the ci loom can consume: served by a loom and polled
/// back over real HTTP, it reads as a candidate envelope with every field.
#[tokio::test]
async fn looms_envelope_produced_candidate_is_polled_over_http() -> TestResult {
    let mut dev = dev_holding(vec![("wi-1", item_in("wi-1", "returned"))])?;
    let produced = step(&mut dev, 1_000)?.produced;

    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let base = format!("http://{}", listener.local_addr()?);
    let manifest = loom_core::LoomManifest {
        name: "dev-loom".to_string(),
        id: DEV.to_string(),
        consumes: vec!["work-item".to_string()],
        produces: vec!["candidate".to_string()],
        gate: "tests green, allowed paths only".to_string(),
        endpoint: base.clone(),
    };
    let store = http::store();
    store
        .lock()
        .map_err(|_| std::io::Error::other("record store poisoned"))?
        .extend(produced);
    let app = http::router(manifest, store);
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let polled: Vec<Envelope<Candidate>> = HttpUpstream::new(base, ["candidate"]).poll(0).await?;
    server.abort();

    assert_eq!(polled.len(), 1);
    let envelope = &polled[0];
    assert_eq!(envelope.id, "wi-1::candidate::0");
    assert_eq!(envelope.produced_by, DEV);
    assert_eq!(envelope.produced_at, 1_000);
    assert_eq!(envelope.depends_on, ["wi-1"]);
    assert_eq!(envelope.record.id, "item-wi-1");
    assert!(envelope.record.checks_green());

    Ok(())
}
