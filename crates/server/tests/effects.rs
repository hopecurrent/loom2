//! The effects the tables name: envelopes written, and the lease stamped.
//!
//! **`LOOM-effects`.** The `EnvelopeWriter` tests do what one loop pass does
//! to an adapter: apply the row's effect to a copy of the record that is
//! entering a state, keep the copy, and take what was written. The
//! `DevEffects` tests run real passes of `engine::run_once`. The last test
//! serves a produced envelope from a loom and polls it back over real HTTP.

use std::error::Error;

use loom_core::{Envelope, Stateful, Transition, WalkResult};
use loom_server::domains::ci::Candidate;
use loom_server::domains::dev::{DEV_TABLE, WorkItem};
use loom_server::effects::{DevEffects, EnvelopeWriter, STAMP_LEASE, WRITE_CANDIDATE, WRITE_ITEM};
use loom_server::engine::{
    EffectAdapter, EffectError, RecordSet, Upstream, UpstreamError, run_once,
};
use loom_server::failure::{DefaultPolicy, FailureKind};
use loom_server::http;
use loom_server::upstream::HttpUpstream;
use serde_json::Value;
use tokio::net::TcpListener;

type TestResult = Result<(), Box<dyn Error>>;

const DEV: &str = "dev-loom::effects-test";
const CI: &str = "ci-loom::effects-test";

/// How long the leases in this file last, in milliseconds.
const LEASE_MS: u64 = 60_000;

fn work_item(id: &str) -> WorkItem {
    WorkItem::new(format!("item-{id}"), "fix", Vec::new(), Vec::new())
}

/// What the loop does to one record on an allowed row: the effect on a copy
/// that still carries the old state, and the copy kept, in its new state,
/// only once the effect has answered `Ok`.
async fn enter<R, A>(
    adapter: &mut A,
    effect: &str,
    id: &str,
    record: &mut R,
    to: &str,
    now: u64,
) -> Result<(), EffectError>
where
    R: Stateful + Clone,
    A: EffectAdapter<R, ()>,
{
    let mut entered = record.clone();
    adapter
        .apply(effect, id, &mut entered, to, &(), now)
        .await?;
    entered.set_state(to.to_string());
    *record = entered;
    Ok(())
}

fn failing_payload(_item: &WorkItem) -> Result<Value, serde_json::Error> {
    serde_json::from_str("not json")
}

/// No upstream is polled here; this only names the type of an empty list.
struct NoUpstream;

impl Upstream<WorkItem> for NoUpstream {
    async fn poll(&self, _since: u64) -> Result<Vec<Envelope<WorkItem>>, UpstreamError> {
        Ok(Vec::new())
    }
}

/// A set holding one queued work item with no lease, under the ID `wi-1`.
fn one_queued() -> RecordSet<WorkItem> {
    let mut records = RecordSet::new();
    records.ingest(Envelope {
        id: "wi-1".to_string(),
        envelope_type: "work-item".to_string(),
        schema_version: 1,
        produced_by: "inbox".to_string(),
        produced_at: 10,
        depends_on: Vec::new(),
        record: work_item("wi-1"),
    });
    records
}

/// One real pass over `table` at `now`, with the dev loom's effects.
async fn pass(
    table: &[Transition<WorkItem>],
    records: &mut RecordSet<WorkItem>,
    effects: &mut DevEffects,
    now: u64,
) -> Vec<WalkResult> {
    let upstreams: [NoUpstream; 0] = [];
    run_once(
        table,
        records,
        &upstreams,
        effects,
        &mut DefaultPolicy,
        &(),
        now,
    )
    .await
}

/// **`LOOM-effects`** / **`LOOM-envelope-fields`.** `write_item` on a work
/// item entering `candidate` writes one `candidate` envelope inside `apply`,
/// produced by this loom, with the work item's envelope in `dependsOn`.
#[tokio::test]
async fn looms_effects_write_item_writes_one_candidate_depending_on_the_work_item() -> TestResult {
    let mut item = work_item("wi-1");
    let mut writer = EnvelopeWriter::dev(DEV);

    enter(
        &mut writer,
        WRITE_ITEM,
        "wi-1",
        &mut item,
        "candidate",
        1_000,
    )
    .await?;
    let produced = writer.take();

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

    // What was written is handed over once.
    assert!(writer.take().is_empty());

    Ok(())
}

/// **`LOOM-effects`.** An effect name the adapter does not declare is an
/// `EffectError` naming the effect and the record, of the local kind, and
/// nothing is written for it.
#[tokio::test]
async fn looms_effects_undeclared_effect_is_an_effect_error() -> TestResult {
    let mut item = work_item("wi-1");
    let mut writer = EnvelopeWriter::dev(DEV);

    let applied = enter(&mut writer, "send_mail", "wi-1", &mut item, "candidate", 1).await;

    let Err(error) = applied else {
        return Err("an undeclared effect was applied".into());
    };
    assert_eq!(error.kind(), FailureKind::Local);
    assert!(
        matches!(&error, EffectError::Failed { effect, record, .. }
            if effect == "send_mail" && record == "wi-1"),
        "{error}"
    );
    assert_eq!(item.state(), "queued");
    // The dev writer does not declare the ci loom's effect either.
    let applied = enter(
        &mut writer,
        WRITE_CANDIDATE,
        "wi-1",
        &mut item,
        "candidate",
        1,
    )
    .await;
    assert!(applied.is_err());
    assert!(writer.take().is_empty());

    Ok(())
}

/// **`LOOM-effects`.** `write_item` is on every row of the dev table, and the
/// dev loom produces only on entering `candidate`: a work item entering any
/// other state writes nothing.
#[tokio::test]
async fn looms_effects_write_item_writes_nothing_before_candidate() -> TestResult {
    let mut item = work_item("wi-1");
    let mut writer = EnvelopeWriter::dev(DEV);

    for state in ["leased", "running"] {
        enter(&mut writer, WRITE_ITEM, "wi-1", &mut item, state, 1_000).await?;
        assert!(writer.take().is_empty(), "{state}");
    }

    Ok(())
}

/// **`LOOM-effects`.** `write_candidate` writes an `admission` for a candidate
/// entering `admitted` and a `rejection` for one entering `rejected`, each
/// depending on the candidate's envelope and carrying the candidate as it
/// stands once it has entered the state.
#[tokio::test]
async fn looms_effects_write_candidate_writes_an_admission_or_a_rejection() -> TestResult {
    let mut green = Candidate::new("c-green");
    let mut red = Candidate::new("c-red");
    let mut writer = EnvelopeWriter::ci(CI);

    enter(
        &mut writer,
        WRITE_CANDIDATE,
        "green",
        &mut green,
        "admitted",
        1_000,
    )
    .await?;
    enter(
        &mut writer,
        WRITE_CANDIDATE,
        "red",
        &mut red,
        "rejected",
        1_000,
    )
    .await?;
    let produced = writer.take();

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
/// up: across the envelopes of one pass, and across passes even when the
/// clock handed in goes back.
#[tokio::test]
async fn looms_envelope_produced_at_only_goes_up() -> TestResult {
    let mut writer = EnvelopeWriter::dev(DEV);

    for (id, now) in [("a", 5_000), ("b", 5_000), ("c", 1_000)] {
        let mut item = work_item(id);
        enter(&mut writer, WRITE_ITEM, id, &mut item, "candidate", now).await?;
    }
    let stamps: Vec<u64> = writer
        .take()
        .iter()
        .map(|envelope| envelope.produced_at)
        .collect();

    assert_eq!(stamps, [5_000, 5_001, 5_002]);

    Ok(())
}

/// **`LOOM-effects`.** A payload that cannot be built is an `EffectError`
/// from `apply` itself, so the pass does not move the record, and nothing is
/// written.
#[tokio::test]
async fn looms_effects_payload_that_cannot_be_built_is_an_effect_error() -> TestResult {
    let mut item = work_item("wi-1");
    let mut writer =
        EnvelopeWriter::new(DEV).produce(WRITE_ITEM, "candidate", "candidate", failing_payload);

    let applied = enter(
        &mut writer,
        WRITE_ITEM,
        "wi-1",
        &mut item,
        "candidate",
        1_000,
    )
    .await;

    assert!(
        matches!(&applied, Err(EffectError::Failed { effect, record, .. })
            if effect == WRITE_ITEM && record == "wi-1"),
        "{applied:?}"
    );
    assert_eq!(item.state(), "queued");
    assert!(writer.take().is_empty());

    Ok(())
}

/// **`LOOM-effects`.** A work item claimed at time T has its `fence` at T
/// plus the lease length: `stamp_lease` on the dev table's `claim` row sets
/// it, and the length is what the loom's effects were built with.
#[tokio::test]
async fn looms_effects_claim_at_t_stamps_the_fence_at_t_plus_the_lease() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let mut records = one_queued();
    let mut effects = DevEffects::new(DEV, LEASE_MS);

    let results = pass(&DEV_TABLE, &mut records, &mut effects, T).await;

    assert_eq!(
        results,
        [WalkResult::Allowed {
            new_state: "leased".to_string(),
            effects: vec![STAMP_LEASE.to_string(), WRITE_ITEM.to_string()],
        }]
    );
    let item = records.get("wi-1").ok_or("the work item is gone")?;
    assert_eq!(item.state(), "leased");
    assert_eq!(item.fence, T + LEASE_MS);
    // Entering `leased` produces nothing.
    assert!(effects.take().is_empty());

    Ok(())
}

/// **`LOOM-effects`.** When the second of a row's two effects fails, the
/// record is as it was: still `queued`, and with no lease, though the first
/// effect had stamped one on the copy the pass was working on.
#[tokio::test]
async fn looms_effects_failed_second_effect_leaves_what_the_first_set_unset() -> TestResult {
    let table = [Transition::<WorkItem> {
        from: "queued".to_string(),
        event: "claim".to_string(),
        guard: None,
        to: Some("leased".to_string()),
        effects: vec![STAMP_LEASE.to_string(), "page_owner".to_string()],
    }];
    let mut records = one_queued();
    let before = records.get("wi-1").cloned();
    let mut effects = DevEffects::new(DEV, LEASE_MS);

    let results = pass(&table, &mut records, &mut effects, 5_000).await;

    assert!(
        matches!(results.as_slice(), [WalkResult::Error { reason }] if reason.contains("page_owner")),
        "{results:?}"
    );
    assert_eq!(records.get("wi-1").cloned(), before);
    let item = records.get("wi-1").ok_or("the work item is gone")?;
    assert_eq!((item.state(), item.fence), ("queued", 0));

    Ok(())
}

/// **`LOOM-envelope-fields`** / **`LOOM-http-poll`.** The envelope the dev
/// writer produces is one the ci loom can consume: served by a loom and polled
/// back over real HTTP, it reads as a candidate envelope with every field.
#[tokio::test]
async fn looms_envelope_written_candidate_is_polled_over_http() -> TestResult {
    let mut item = work_item("wi-1");
    let mut writer = EnvelopeWriter::dev(DEV);
    enter(
        &mut writer,
        WRITE_ITEM,
        "wi-1",
        &mut item,
        "candidate",
        1_000,
    )
    .await?;
    let produced = writer.take();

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
