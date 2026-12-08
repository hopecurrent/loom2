//! What a loom writes on entering a state.
//!
//! **`LOOM-effects`.** The `EnvelopeWriter` tests do what one loop pass does
//! to an adapter: ask it for the envelope a record produces in the state it
//! has entered, and take what was written. The tests of the dev loom run
//! real passes of `engine::run_once` over the dev definition with the dev
//! writer, at times the test chooses. The last test serves a produced
//! envelope from a loom and polls it back over real HTTP.

use std::error::Error;
use std::time::Duration;

use loom_core::{Envelope, Stateful, Transition, WalkResult};
use loom_server::construct::LoomParts;
use loom_server::domains::ci::Candidate;
use loom_server::domains::dev::{self, WorkItem};
use loom_server::effects::{EnvelopeWriter, Lease};
use loom_server::engine::{
    Defined, EffectAdapter, EffectError, RecordSet, Upstream, UpstreamError, run_once,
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
const LEASE: Duration = Duration::from_millis(LEASE_MS);

/// The dev loom's writer, with leases of [`LEASE`].
fn dev_writer() -> EnvelopeWriter<WorkItem> {
    EnvelopeWriter::dev(DEV, LEASE)
}

fn work_item(id: &str) -> WorkItem {
    WorkItem::new(format!("item-{id}"), "fix", Vec::new(), Vec::new())
}

/// A work item in `state`.
fn item_in(id: &str, state: &str) -> WorkItem {
    let mut item = work_item(id);
    item.state = state.to_string();
    item
}

/// What the loop does when `record`, held under `id`, has entered a state
/// that produces `record_type`: ask the adapter for the envelope.
async fn write<R, A>(
    adapter: &mut A,
    record_type: &str,
    id: &str,
    record: &R,
    now: u64,
) -> Result<String, EffectError>
where
    A: EffectAdapter<R, ()>,
{
    adapter.produce(record_type, id, record, &(), now).await
}

/// The parts of the dev definition with leases of [`LEASE`].
fn dev_parts() -> Result<LoomParts<WorkItem>, String> {
    dev::definition(LEASE)
        .parts()
        .map_err(|errors| format!("{errors:?}"))
}

fn failing_payload(_item: &WorkItem, _entered_at: u64) -> Result<Value, serde_json::Error> {
    serde_json::from_str("not json")
}

/// No upstream is polled here; this only names the type of an empty list.
struct NoUpstream;

impl Upstream<Value> for NoUpstream {
    async fn poll(&self, _since: u64) -> Result<Vec<Envelope>, UpstreamError> {
        Ok(Vec::new())
    }
}

/// A set holding one queued work item, under the ID `wi-1`.
fn one_queued() -> RecordSet<WorkItem> {
    let mut records = RecordSet::new();
    records.insert("wi-1".to_string(), work_item("wi-1"), 0);
    records
}

/// One real pass over `loom` at `now`, with `effects` as its adapter.
async fn pass<A: EffectAdapter<WorkItem, ()>>(
    loom: &Defined<'_, WorkItem>,
    records: &mut RecordSet<WorkItem>,
    effects: &mut A,
    now: u64,
) -> Vec<WalkResult> {
    let upstreams: [NoUpstream; 0] = [];
    run_once(
        loom,
        records,
        &upstreams,
        effects,
        &mut DefaultPolicy,
        &(),
        now,
    )
    .await
}

/// **`LOOM-effects`** / **`LOOM-envelope-fields`.** The dev writer, asked
/// for the `candidate` of a work item, writes one `candidate` envelope,
/// produced by this loom, with the work item's envelope in `dependsOn`, and
/// answers with its ID.
#[tokio::test]
async fn looms_effects_dev_writer_writes_one_candidate_depending_on_the_work_item() -> TestResult {
    let item = item_in("wi-1", "candidate");
    let mut writer = dev_writer();

    let id = write(&mut writer, "candidate", "wi-1", &item, 1_000).await?;
    let produced = writer.take();

    assert_eq!(id, "wi-1::candidate");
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

/// **`LOOM-effects`.** A writer declares no effect: an effect named to it is
/// an `EffectError` naming the effect and the record, of the local kind. A
/// record type it was given no payload for is one too, naming the type. In
/// neither case is anything written.
#[tokio::test]
async fn looms_effects_what_the_writer_does_not_know_is_an_effect_error() -> TestResult {
    let mut item = work_item("wi-1");
    let mut writer = dev_writer();

    let applied = EffectAdapter::<WorkItem, ()>::apply(
        &mut writer,
        "send_mail",
        "wi-1",
        &mut item,
        "candidate",
        &(),
        1,
    )
    .await;
    let Err(error) = applied else {
        return Err("an undeclared effect was applied".into());
    };
    assert_eq!(error.kind(), FailureKind::Local);
    assert!(
        matches!(&error, EffectError::Failed { effect, record, .. }
            if effect == "send_mail" && record == "wi-1"),
        "{error}"
    );

    // The dev writer does not write what the ci loom produces.
    let written = write(&mut writer, "admission", "wi-1", &item, 1).await;
    let Err(error) = written else {
        return Err("a record type with no payload was written".into());
    };
    assert_eq!(error.kind(), FailureKind::Local);
    assert_eq!(
        error.to_string(),
        "record \"wi-1\" did not produce its \"admission\": the adapter writes no such record type"
    );
    assert!(writer.take().is_empty());

    Ok(())
}

/// **`LOOM-effects`.** The dev definition names no effect for what it
/// writes, and the pass writes it all the same: a work item taken from
/// `queued` to `running` writes one `lease` envelope, on entering `leased`
/// and not on entering `running`, and one that goes from `returned` to
/// `candidate` writes one `candidate` envelope, because the definition
/// produces a `candidate` on entering `candidate`.
#[tokio::test]
async fn looms_effects_a_pass_writes_what_the_definition_produces_on_entering() -> TestResult {
    let parts = dev_parts()?;
    let mut records = one_queued();
    let mut effects = dev_writer();

    for now in [1_000, 1_001] {
        pass(&parts.defined(), &mut records, &mut effects, now).await;
    }
    assert_eq!(records.get("wi-1").map(Stateful::state), Some("running"));
    let leases = effects.take();
    assert_eq!(leases.len(), 1);
    assert_eq!(
        (leases[0].id.as_str(), leases[0].produced_at),
        ("wi-1::lease", 1_000)
    );

    assert!(records.insert("wi-2".to_string(), item_in("wi-2", "returned"), 0));
    let results = pass(&parts.defined(), &mut records, &mut effects, 1_002).await;

    // No effect is named on the row that was taken.
    assert_eq!(
        results,
        [WalkResult::Allowed {
            new_state: "candidate".to_string(),
            effects: Vec::new(),
        }]
    );
    let produced = effects.take();
    assert_eq!(produced.len(), 1);
    assert_eq!(produced[0].id, "wi-2::candidate");
    assert_eq!(produced[0].envelope_type, "candidate");
    assert_eq!(produced[0].depends_on, ["wi-2"]);
    assert_eq!(produced[0].produced_at, 1_002);

    Ok(())
}

/// **`LOOM-effects`.** The ci writer writes an `admission` or a `rejection`,
/// each depending on the candidate's envelope and carrying the candidate as
/// it stands in the state it has entered.
#[tokio::test]
async fn looms_effects_ci_writer_writes_an_admission_or_a_rejection() -> TestResult {
    let mut green = Candidate::new("c-green");
    green.state = "admitted".to_string();
    let mut red = Candidate::new("c-red");
    red.state = "rejected".to_string();
    let mut writer = EnvelopeWriter::ci(CI);

    write(&mut writer, "admission", "green", &green, 1_000).await?;
    write(&mut writer, "rejection", "red", &red, 1_000).await?;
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
    let mut writer = dev_writer();

    for (id, now) in [("a", 5_000), ("b", 5_000), ("c", 1_000)] {
        write(&mut writer, "candidate", id, &work_item(id), now).await?;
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
/// from the adapter itself, so the pass does not move the record, and
/// nothing is written.
#[tokio::test]
async fn looms_effects_payload_that_cannot_be_built_is_an_effect_error() -> TestResult {
    let item = work_item("wi-1");
    let mut writer = EnvelopeWriter::new(DEV).payload("candidate", failing_payload);

    let written = write(&mut writer, "candidate", "wi-1", &item, 1_000).await;

    assert!(
        matches!(&written, Err(EffectError::NotProduced { record_type, record, .. })
            if record_type == "candidate" && record == "wi-1"),
        "{written:?}"
    );
    assert!(writer.take().is_empty());

    Ok(())
}

/// **`LOOM-effects`** / **`LOOM-construct`.** Claiming a work item names no
/// effect and changes nothing in it but its state: the lease is not a field
/// of the work item. The time it was claimed is the time it entered
/// `leased`, which the record set keeps.
#[tokio::test]
async fn looms_effects_claim_names_no_effect_and_stamps_nothing_on_the_work_item() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let mut records = one_queued();
    let mut effects = dev_writer();
    let parts = dev_parts()?;

    let results = pass(&parts.defined(), &mut records, &mut effects, T).await;

    assert_eq!(
        results,
        [WalkResult::Allowed {
            new_state: "leased".to_string(),
            effects: Vec::new(),
        }]
    );
    assert_eq!(records.get("wi-1"), Some(&item_in("wi-1", "leased")));
    assert_eq!(records.entered_at("wi-1"), Some(T));

    Ok(())
}

/// **`LOOM-effects`.** Claiming a work item writes one `lease` envelope
/// whose `dependsOn` names the work item. It carries what a runner needs:
/// the item's ID, repository, base commit, brief path, allowed paths and
/// red tests, and when the lease runs out, which is the time the item
/// entered `leased` plus the lease length.
#[tokio::test]
async fn looms_effects_claim_writes_one_lease_that_depends_on_the_work_item() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let parts = dev_parts()?;
    let mut item = WorkItem::new(
        "wi-1",
        "fix",
        vec!["login".to_string()],
        vec!["src/".to_string()],
    );
    item.repository = Some("example/widgets".to_string());
    item.base = Some("7414ee1".to_string());
    item.brief_path = Some("design/work/15.7.md".to_string());
    let mut records = RecordSet::new();
    records.insert("wi-1".to_string(), item, 0);
    let mut effects = dev_writer();

    pass(&parts.defined(), &mut records, &mut effects, T).await;

    let written = effects.take();
    assert_eq!(written.len(), 1);
    let envelope = &written[0];
    assert_eq!(envelope.id, "wi-1::lease");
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

/// **`LOOM-effects`** / **`LOOM-loop`.** A work item leased for the lease
/// length is lost, reclaimed and claimed again, and the second claim writes
/// a second `lease`: the same envelope ID, produced later, with an expiry
/// counted from the second claim.
#[tokio::test]
async fn looms_effects_reclaim_and_claim_again_writes_a_second_lease_that_ends_later() -> TestResult
{
    const T: u64 = 1_700_000_000_000;
    let parts = dev_parts()?;
    let mut records = one_queued();
    let mut effects = dev_writer();

    pass(&parts.defined(), &mut records, &mut effects, T).await;
    let first = effects.take();
    assert_eq!(first.len(), 1);

    // No pass runs until the lease has run out: lost, back in the queue,
    // claimed again.
    let later = T + LEASE_MS;
    let mut states = Vec::new();
    for now in [later, later + 1, later + 2] {
        pass(&parts.defined(), &mut records, &mut effects, now).await;
        states.push(records.get("wi-1").map(|item| item.state.clone()));
    }
    assert_eq!(
        states,
        ["lost", "queued", "leased"].map(|state| Some(state.to_string()))
    );

    let second = effects.take();
    assert_eq!(second.len(), 1, "{second:?}");
    assert_eq!(second[0].id, first[0].id);
    assert_eq!(second[0].depends_on, ["wi-1"]);
    assert!(second[0].produced_at > first[0].produced_at);
    let expiry = |envelope: &Envelope| -> Result<u64, serde_json::Error> {
        Ok(serde_json::from_value::<Lease>(envelope.record.clone())?.lease_expiry)
    };
    assert_eq!(expiry(&first[0])?, T + LEASE_MS);
    assert_eq!(expiry(&second[0])?, later + 2 + LEASE_MS);

    Ok(())
}

/// An adapter whose `mark` effect writes on the record, and which refuses
/// every other effect.
struct Marks;

impl EffectAdapter<WorkItem, ()> for Marks {
    async fn apply(
        &mut self,
        effect: &str,
        record_id: &str,
        record: &mut WorkItem,
        _entering: &str,
        _params: &(),
        _now: u64,
    ) -> Result<(), EffectError> {
        if effect == "mark" {
            record.branch = Some("marked".to_string());
            return Ok(());
        }
        Err(EffectError::Failed {
            effect: effect.to_string(),
            record: record_id.to_string(),
            cause: "the adapter refused".to_string(),
        })
    }

    async fn produce(
        &mut self,
        record_type: &str,
        record_id: &str,
        _record: &WorkItem,
        _params: &(),
        _now: u64,
    ) -> Result<String, EffectError> {
        Ok(format!("{record_id}::{record_type}"))
    }
}

/// **`LOOM-effects`.** When the second of a row's two effects fails, the
/// record is as it was: still `queued`, entered when it was, and unmarked,
/// though the first effect had marked the copy the pass was working on.
#[tokio::test]
async fn looms_effects_failed_second_effect_leaves_what_the_first_set_unset() -> TestResult {
    let table = [Transition::<WorkItem> {
        from: "queued".to_string(),
        event: "claim".to_string(),
        guard: None,
        to: Some("leased".to_string()),
        effects: vec!["mark".to_string(), "page_owner".to_string()],
    }];
    let mut records = one_queued();
    let before = records.get("wi-1").cloned();

    let results = pass(
        &Defined::new(&table, "queued"),
        &mut records,
        &mut Marks,
        5_000,
    )
    .await;

    assert!(
        matches!(results.as_slice(), [WalkResult::Error { reason }] if reason.contains("page_owner")),
        "{results:?}"
    );
    assert_eq!(records.get("wi-1").cloned(), before);
    let item = records.get("wi-1").ok_or("the work item is gone")?;
    assert_eq!((item.state(), item.branch.as_deref()), ("queued", None));
    assert_eq!(records.entered_at("wi-1"), Some(0));

    // With only the effect that marks, the move is kept and so is the mark.
    let marking = [Transition::<WorkItem> {
        from: "queued".to_string(),
        event: "claim".to_string(),
        guard: None,
        to: Some("leased".to_string()),
        effects: vec!["mark".to_string()],
    }];
    pass(
        &Defined::new(&marking, "queued"),
        &mut records,
        &mut Marks,
        6_000,
    )
    .await;
    let item = records.get("wi-1").ok_or("the work item is gone")?;
    assert_eq!(
        (item.state(), item.branch.as_deref()),
        ("leased", Some("marked"))
    );

    Ok(())
}

/// **`LOOM-envelope-fields`** / **`LOOM-http-poll`.** The envelope the dev
/// writer produces is one the ci loom can consume: served by a loom and polled
/// back over real HTTP, it reads as a candidate envelope with every field.
#[tokio::test]
async fn looms_envelope_written_candidate_is_polled_over_http() -> TestResult {
    let item = item_in("wi-1", "candidate");
    let mut writer = dev_writer();
    write(&mut writer, "candidate", "wi-1", &item, 1_000).await?;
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
