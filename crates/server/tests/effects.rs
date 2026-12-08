//! `EnvelopeWriter`: the effects the tables name, written as envelopes.
//!
//! **`LOOM-effects`.** Each test does what one loop pass does to an adapter:
//! it applies the row's effect, commits the record's new state, and then asks
//! the writer for what the pass produced. The last test serves a produced
//! envelope from a loom and polls it back over real HTTP.

use std::error::Error;

use loom_core::{Envelope, Stateful};
use loom_server::domains::ci::Candidate;
use loom_server::domains::dev::WorkItem;
use loom_server::effects::{EnvelopeWriter, WRITE_CANDIDATE, WRITE_ITEM};
use loom_server::engine::{EffectAdapter, EffectError, RecordSet, Upstream};
use loom_server::failure::FailureKind;
use loom_server::http;
use loom_server::upstream::HttpUpstream;
use serde_json::Value;
use tokio::net::TcpListener;

type TestResult = Result<(), Box<dyn Error>>;

const DEV: &str = "dev-loom::effects-test";
const CI: &str = "ci-loom::effects-test";

/// The envelope a record arrives in: its ID is the record set's key.
fn arriving<R>(id: &str, record_type: &str, record: R) -> Envelope<R> {
    Envelope {
        id: id.to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: "inbox".to_string(),
        produced_at: 10,
        depends_on: Vec::new(),
        record,
    }
}

fn work_items(ids: &[&str]) -> RecordSet<WorkItem> {
    let mut records = RecordSet::new();
    for id in ids {
        let item = WorkItem::new(format!("item-{id}"), "fix", Vec::new(), Vec::new());
        records.ingest(arriving(id, "work-item", item));
    }
    records
}

fn candidates(ids: &[&str]) -> RecordSet<Candidate> {
    let mut records = RecordSet::new();
    for id in ids {
        records.ingest(arriving(id, "candidate", Candidate::new(format!("c-{id}"))));
    }
    records
}

/// What the loop does to one record on an allowed row: the effect first, and
/// the new state only once the effect has answered `Ok`.
async fn pass<R: Stateful>(
    writer: &mut EnvelopeWriter<R>,
    records: &mut RecordSet<R>,
    effect: &str,
    id: &str,
    to: &str,
) -> Result<(), EffectError> {
    writer.apply(effect, id, &()).await?;
    if let Some(record) = records.get_mut(id) {
        record.set_state(to.to_string());
    }
    Ok(())
}

fn failing_payload(_item: &WorkItem) -> Result<Value, serde_json::Error> {
    serde_json::from_str("not json")
}

/// **`LOOM-effects`** / **`LOOM-envelope-fields`.** `write_item` on a work
/// item that reached `candidate` writes one `candidate` envelope, produced by
/// this loom, with the work item's envelope in `dependsOn`.
#[tokio::test]
async fn looms_effects_write_item_writes_one_candidate_depending_on_the_work_item() -> TestResult {
    let mut records = work_items(&["wi-1"]);
    let mut writer = EnvelopeWriter::dev(DEV);

    pass(&mut writer, &mut records, WRITE_ITEM, "wi-1", "candidate").await?;
    let produced = writer.write(&records, 1_000)?;

    assert_eq!(produced.len(), 1);
    let envelope = &produced[0];
    assert_eq!(envelope.id, "wi-1::candidate");
    assert_eq!(envelope.envelope_type, "candidate");
    assert_eq!(envelope.schema_version, 1);
    assert_eq!(envelope.produced_by, DEV);
    assert_eq!(envelope.produced_at, 1_000);
    assert_eq!(envelope.depends_on, ["wi-1"]);
    let candidate: Candidate = serde_json::from_value(envelope.record.clone())?;
    assert_eq!(candidate.id, "item-wi-1");
    assert_eq!(candidate.state, "queued");
    assert!(candidate.checks_green());

    // The effect was applied once, so it is written once.
    assert!(writer.write(&records, 2_000)?.is_empty());

    Ok(())
}

/// **`LOOM-effects`.** An effect name the adapter does not declare is an
/// `EffectError` naming the effect and the record, of the local kind, and
/// nothing is written for it.
#[tokio::test]
async fn looms_effects_undeclared_effect_is_an_effect_error() -> TestResult {
    let mut records = work_items(&["wi-1"]);
    let mut writer = EnvelopeWriter::dev(DEV);

    let applied = pass(&mut writer, &mut records, "send_mail", "wi-1", "candidate").await;

    let Err(error) = applied else {
        return Err("an undeclared effect was applied".into());
    };
    assert_eq!(error.kind(), FailureKind::Local);
    assert!(
        matches!(&error, EffectError::Failed { effect, record, .. }
            if effect == "send_mail" && record == "wi-1"),
        "{error}"
    );
    // The dev writer does not declare the ci loom's effect either.
    assert!(writer.apply(WRITE_CANDIDATE, "wi-1", &()).await.is_err());
    assert!(writer.write(&records, 1_000)?.is_empty());

    Ok(())
}

/// **`LOOM-effects`.** `write_item` is on every row of the dev table, and the
/// dev loom produces only on entering `candidate`: a work item that moved to
/// any other state writes nothing.
#[tokio::test]
async fn looms_effects_write_item_writes_nothing_before_candidate() -> TestResult {
    let mut records = work_items(&["wi-1"]);
    let mut writer = EnvelopeWriter::dev(DEV);

    for state in ["leased", "running"] {
        pass(&mut writer, &mut records, WRITE_ITEM, "wi-1", state).await?;
        assert!(writer.write(&records, 1_000)?.is_empty(), "{state}");
    }

    Ok(())
}

/// **`LOOM-effects`.** `write_candidate` writes an `admission` for a candidate
/// that reached `admitted` and a `rejection` for one that reached `rejected`,
/// each carrying the candidate and depending on its envelope.
#[tokio::test]
async fn looms_effects_write_candidate_writes_an_admission_or_a_rejection() -> TestResult {
    let mut records = candidates(&["green", "red"]);
    let mut writer = EnvelopeWriter::ci(CI);

    pass(
        &mut writer,
        &mut records,
        WRITE_CANDIDATE,
        "green",
        "admitted",
    )
    .await?;
    pass(
        &mut writer,
        &mut records,
        WRITE_CANDIDATE,
        "red",
        "rejected",
    )
    .await?;
    let produced = writer.write(&records, 1_000)?;

    assert_eq!(produced.len(), 2);
    let (admission, rejection) = (&produced[0], &produced[1]);
    assert_eq!(admission.id, "green::admission");
    assert_eq!(admission.envelope_type, "admission");
    assert_eq!(admission.produced_by, CI);
    assert_eq!(admission.depends_on, ["green"]);
    let admitted: Candidate = serde_json::from_value(admission.record.clone())?;
    assert_eq!(
        (admitted.id.as_str(), admitted.state()),
        ("c-green", "admitted")
    );
    assert_eq!(rejection.id, "red::rejection");
    assert_eq!(rejection.envelope_type, "rejection");
    assert_eq!(rejection.depends_on, ["red"]);
    let rejected: Candidate = serde_json::from_value(rejection.record.clone())?;
    assert_eq!(
        (rejected.id.as_str(), rejected.state()),
        ("c-red", "rejected")
    );

    Ok(())
}

/// **`LOOM-envelope-poll`.** `producedAt` is the poll cursor, so it only goes
/// up: across the envelopes of one write, and across writes even when the
/// clock handed in goes back.
#[tokio::test]
async fn looms_envelope_produced_at_only_goes_up() -> TestResult {
    let mut records = work_items(&["a", "b", "c"]);
    let mut writer = EnvelopeWriter::dev(DEV);

    pass(&mut writer, &mut records, WRITE_ITEM, "a", "candidate").await?;
    pass(&mut writer, &mut records, WRITE_ITEM, "b", "candidate").await?;
    let mut stamps: Vec<u64> = writer
        .write(&records, 5_000)?
        .iter()
        .map(|envelope| envelope.produced_at)
        .collect();
    pass(&mut writer, &mut records, WRITE_ITEM, "c", "candidate").await?;
    stamps.extend(
        writer
            .write(&records, 1_000)?
            .iter()
            .map(|envelope| envelope.produced_at),
    );

    assert_eq!(stamps, [5_000, 5_001, 5_002]);

    Ok(())
}

/// **`LOOM-effects`.** The same effect applied twice to one record before a
/// write is one move, and writes one envelope.
#[tokio::test]
async fn looms_effects_effect_applied_twice_is_written_once() -> TestResult {
    let mut records = work_items(&["wi-1"]);
    let mut writer = EnvelopeWriter::dev(DEV);

    pass(&mut writer, &mut records, WRITE_ITEM, "wi-1", "running").await?;
    pass(&mut writer, &mut records, WRITE_ITEM, "wi-1", "candidate").await?;

    assert_eq!(writer.write(&records, 1_000)?.len(), 1);

    Ok(())
}

/// **`LOOM-effects`.** An effect applied to a record the loom does not hold
/// writes nothing.
#[tokio::test]
async fn looms_effects_record_not_held_writes_nothing() -> TestResult {
    let records = work_items(&[]);
    let mut writer = EnvelopeWriter::dev(DEV);

    writer.apply(WRITE_ITEM, "gone", &()).await?;

    assert!(writer.write(&records, 1_000)?.is_empty());

    Ok(())
}

/// **`LOOM-effects`.** A payload that cannot be built is an `EffectError`,
/// and the write is all or nothing: no envelope is returned, and the effects
/// stay noted, so the next write meets them again.
#[tokio::test]
async fn looms_effects_payload_that_cannot_be_built_is_an_effect_error() -> TestResult {
    let mut records = work_items(&["wi-1"]);
    let mut writer =
        EnvelopeWriter::new(DEV).produce(WRITE_ITEM, "candidate", "candidate", failing_payload);

    pass(&mut writer, &mut records, WRITE_ITEM, "wi-1", "candidate").await?;

    for _ in 0..2 {
        let written = writer.write(&records, 1_000);
        assert!(
            matches!(&written, Err(EffectError::Failed { effect, record, .. })
                if effect == WRITE_ITEM && record == "wi-1"),
            "{written:?}"
        );
    }

    Ok(())
}

/// **`LOOM-envelope-fields`** / **`LOOM-http-poll`.** The envelope the dev
/// writer produces is one the ci loom can consume: served by a loom and polled
/// back over real HTTP, it reads as a candidate envelope with every field.
#[tokio::test]
async fn looms_envelope_written_candidate_is_polled_over_http() -> TestResult {
    let mut records = work_items(&["wi-1"]);
    let mut writer = EnvelopeWriter::dev(DEV);
    pass(&mut writer, &mut records, WRITE_ITEM, "wi-1", "candidate").await?;
    let produced = writer.write(&records, 1_000)?;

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
    assert_eq!(envelope.id, "wi-1::candidate");
    assert_eq!(envelope.produced_by, DEV);
    assert_eq!(envelope.produced_at, 1_000);
    assert_eq!(envelope.depends_on, ["wi-1"]);
    assert_eq!(envelope.record.id, "item-wi-1");
    assert!(envelope.record.checks_green());

    Ok(())
}
