//! **`LOOM-entry`.** An arriving record is placed in its entry state, chosen
//! by the upstream that sent it and its type. What its sender wrote as its
//! state is not read. A record that comes back is merged over the one held.
//!
//! These tests place envelopes on the dev loom's definition, directly with
//! `RecordSet::placement` and `RecordSet::place` where the state a record is
//! placed in has to be seen, and through real passes of `engine::run_once`
//! where what the pass then does with it is the point: a pass places what
//! arrived and tries it in the same pass.

use std::error::Error;

use loom_core::{Envelope, Stateful, WalkResult};
use loom_server::construct::{EntryState, LoomParts};
use loom_server::domains::ci::Candidate;
use loom_server::domains::dev::{self, WorkItem};
use loom_server::effects::DevEffects;
use loom_server::engine::{Defined, Placement, RecordSet, Upstream, UpstreamError, run_once};
use loom_server::failure::{DefaultPolicy, FailureKind};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// How long the leases in this file last, in milliseconds.
const LEASE_MS: u64 = 60_000;

/// An upstream that hands over a fixed batch, under a name or under none.
struct Sends {
    name: Option<&'static str>,
    envelopes: Vec<Envelope>,
}

impl Upstream<Value> for Sends {
    async fn poll(&self, since: u64) -> Result<Vec<Envelope>, UpstreamError> {
        Ok(self
            .envelopes
            .iter()
            .filter(|envelope| envelope.produced_at > since)
            .cloned()
            .collect())
    }

    fn name(&self) -> Option<String> {
        self.name.map(str::to_string)
    }
}

fn envelope(
    id: &str,
    record_type: &str,
    produced_by: &str,
    produced_at: u64,
    depends_on: &[&str],
    record: Value,
) -> Envelope {
    Envelope {
        id: id.to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: produced_by.to_string(),
        produced_at,
        depends_on: depends_on.iter().map(|id| (*id).to_string()).collect(),
        record,
    }
}

/// The dev definition's parts.
fn dev_parts() -> Result<LoomParts<WorkItem>, String> {
    dev::definition()
        .parts()
        .map_err(|errors| format!("{errors:?}"))
}

/// A set holding the work item `wi-1` in `state`. Its red test and its
/// allowed path are the loom's: no runner sends them.
fn holding(state: &str) -> RecordSet<WorkItem> {
    let mut item = WorkItem::new(
        "wi-1",
        "fix",
        vec!["login".to_string()],
        vec!["src/".to_string()],
    );
    item.state = state.to_string();
    item.fence = u64::MAX;
    let mut records = RecordSet::new();
    records.insert("wi-1".to_string(), item, 0);
    records
}

/// What the runner sends back about `wi-1`: the tests that went green and
/// the files it changed, and a state of its own, which no loom reads.
fn work_result(produced_at: u64) -> Envelope {
    envelope(
        "wi-1::result",
        "work-result",
        "runner::host-7",
        produced_at,
        &["wi-1"],
        json!({
            "state": "done",
            "green_tests": ["login"],
            "changed_files": ["src/login.rs"],
        }),
    )
}

/// What the ci loom sends about the candidate of `wi-1`: an envelope of
/// `record_type` that depends on the candidate's envelope, not on the work
/// item's, and carries the candidate.
fn ci_answer(record_type: &str, produced_at: u64) -> Result<Envelope, serde_json::Error> {
    let mut candidate = Candidate::new("wi-1");
    candidate.state = record_type.to_string();
    Ok(envelope(
        &format!("wi-1::candidate::{record_type}"),
        record_type,
        "ci::http://127.0.0.1:3001",
        produced_at,
        &["wi-1::candidate"],
        serde_json::to_value(candidate)?,
    ))
}

/// One real pass over the dev definition at `now`.
async fn pass(
    parts: &LoomParts<WorkItem>,
    records: &mut RecordSet<WorkItem>,
    upstreams: &[Sends],
    effects: &mut DevEffects,
    now: u64,
) -> Vec<WalkResult> {
    run_once(
        &parts.defined(),
        records,
        upstreams,
        effects,
        &mut DefaultPolicy,
        &(),
        now,
    )
    .await
}

fn state_of(records: &RecordSet<WorkItem>) -> Option<&str> {
    records.get("wi-1").map(Stateful::state)
}

/// **`LOOM-entry`.** A `work-result` from the runner about a running work
/// item places that work item in `returned`: there is still one record, it
/// carries the result's `green_tests` and `changed_files`, and what the
/// runner did not send — the loom's `red_tests` and `allowed_paths` — is
/// kept. The state the runner wrote is not read.
#[test]
fn looms_entry_work_result_from_the_runner_places_the_work_item_in_returned() -> TestResult {
    let parts = dev_parts()?;
    let mut records = holding("running");
    let result = work_result(2_000);

    let placement = records.placement(&parts.defined(), None, &result)?;
    assert!(
        matches!(&placement, Placement::Held { id, .. } if id == "wi-1"),
        "{placement:?}"
    );
    assert!(records.place(&result, placement, 0));

    assert_eq!(records.len(), 1);
    let item = records.get("wi-1").ok_or("the work item is gone")?;
    assert_eq!(item.state, "returned");
    assert_eq!(item.green_tests, ["login"]);
    assert_eq!(item.changed_files, ["src/login.rs"]);
    assert_eq!(item.red_tests, ["login"]);
    assert_eq!(item.allowed_paths, ["src/"]);
    assert_eq!((item.id.as_str(), item.kind.as_str()), ("wi-1", "fix"));
    // Placing is not polling: the cursor has not moved.
    assert_eq!(records.cursor(), 0);
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-loop`.** One more pass takes the work item the
/// result placed in `returned` through the finish gate: it becomes a
/// `candidate`, and the loom writes the candidate envelope.
#[tokio::test]
async fn looms_entry_one_more_pass_makes_the_returned_work_item_a_candidate() -> TestResult {
    let parts = dev_parts()?;
    let mut records = holding("running");
    let result = work_result(2_000);
    let placement = records.placement(&parts.defined(), None, &result)?;
    records.place(&result, placement, 0);
    let mut effects = DevEffects::new("dev::entry-test", LEASE_MS);

    let results = pass(&parts, &mut records, &[], &mut effects, 3_000).await;

    assert_eq!(
        results,
        [WalkResult::Allowed {
            new_state: "candidate".to_string(),
            effects: Vec::new(),
        }]
    );
    assert_eq!(state_of(&records), Some("candidate"));
    let written = effects.take();
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].id, "wi-1::candidate");
    Ok(())
}

/// **`LOOM-entry`.** The same envelope delivered twice places once: polled
/// twice in one pass and offered again afterwards, it leaves one record,
/// which took one transition, and one candidate written.
#[tokio::test]
async fn looms_entry_same_envelope_twice_places_once_and_moves_once() -> TestResult {
    let parts = dev_parts()?;
    let mut records = holding("running");
    let mut effects = DevEffects::new("dev::entry-test", LEASE_MS);
    let runner = [Sends {
        name: Some("runner"),
        envelopes: vec![work_result(2_000), work_result(2_000)],
    }];

    let mut results = pass(&parts, &mut records, &runner, &mut effects, 3_000).await;
    results.extend(pass(&parts, &mut records, &runner, &mut effects, 3_001).await);

    assert_eq!(records.len(), 1);
    assert_eq!(results.len(), 1, "{results:?}");
    assert_eq!(state_of(&records), Some("candidate"));
    assert_eq!(effects.take().len(), 1);

    // Offered again by hand, past the cursor's reach: it has been seen, and
    // the candidate is not put back in `returned`.
    let again = work_result(2_000);
    let placement = records.placement(&parts.defined(), Some("runner"), &again)?;
    assert_eq!(placement, Placement::Seen);
    assert!(!records.place(&again, placement, 0));
    assert_eq!(state_of(&records), Some("candidate"));
    Ok(())
}

/// **`LOOM-entry`.** A record from an upstream the definition maps nowhere
/// is a new record in the default entry state, whatever state its sender
/// wrote: a work item sent as `done` is placed in `queued`.
#[test]
fn looms_entry_record_from_an_unmapped_upstream_is_placed_in_the_default_state() -> TestResult {
    let parts = dev_parts()?;
    let mut records: RecordSet<WorkItem> = RecordSet::new();
    let mut sent = WorkItem::new("wi-new", "fix", Vec::new(), Vec::new());
    sent.state = "done".to_string();
    let arriving = envelope(
        "wi-new",
        "work-item",
        "inbox::desk",
        1_000,
        &[],
        serde_json::to_value(sent)?,
    );

    let placement = records.placement(&parts.defined(), Some("inbox"), &arriving)?;
    assert!(
        matches!(&placement, Placement::New(item) if item.state == "queued"),
        "{placement:?}"
    );
    records.place(&arriving, placement, 0);

    assert_eq!(records.len(), 1);
    assert_eq!(records.get("wi-new").map(Stateful::state), Some("queued"));
    Ok(())
}

/// **`LOOM-entry`.** A record sent with no state at all is still a record:
/// the loom gives it the only state it will have.
#[test]
fn looms_entry_record_sent_with_no_state_is_placed() -> TestResult {
    let parts = dev_parts()?;
    let records: RecordSet<WorkItem> = RecordSet::new();
    let arriving = envelope(
        "wi-bare",
        "work-item",
        "inbox",
        1_000,
        &[],
        json!({ "id": "wi-bare", "kind": "fix", "red_tests": [], "allowed_paths": [] }),
    );

    let placement = records.placement(&parts.defined(), None, &arriving)?;

    assert!(
        matches!(&placement, Placement::New(item) if item.state == "queued" && item.fence == 0),
        "{placement:?}"
    );
    Ok(())
}

/// **`LOOM-entry`.** The entry state is the one for the upstream and the
/// record type, else the one for the upstream, else the default, whatever
/// order the entries are written in.
#[test]
fn looms_entry_state_is_chosen_by_upstream_and_type_then_upstream_then_default() {
    let entry = |upstream: &str, record_type: Option<&str>, state: &str| EntryState {
        upstream: upstream.to_string(),
        record_type: record_type.map(str::to_string),
        state: state.to_string(),
    };
    let entries = [
        entry("ci", None, "answered"),
        entry("ci", Some("admission"), "admitted"),
        entry("runner", None, "returned"),
    ];
    let table: [loom_core::Transition<WorkItem>; 0] = [];
    let loom = Defined::new(&table, "queued").entering(&entries);

    assert_eq!(loom.entry_state("ci", "admission"), "admitted");
    assert_eq!(loom.entry_state("ci", "rejection"), "answered");
    assert_eq!(loom.entry_state("runner", "work-result"), "returned");
    assert_eq!(loom.entry_state("runner", "admission"), "returned");
    assert_eq!(loom.entry_state("inbox", "admission"), "queued");
}

/// **`LOOM-entry`.** The upstream an envelope was polled from chooses its
/// entry state. Only an envelope handed in with no upstream known is placed
/// by the name in its `producedBy`, read up to the first `::`.
#[test]
fn looms_entry_known_upstream_decides_and_produced_by_only_when_none_is_known() -> TestResult {
    let parts = dev_parts()?;
    let records: RecordSet<WorkItem> = RecordSet::new();
    let item = serde_json::to_value(WorkItem::new("wi-2", "fix", Vec::new(), Vec::new()))?;
    let placed_in = |upstream: Option<&str>, produced_by: &str| {
        let arriving = envelope("wi-2", "work-item", produced_by, 1_000, &[], item.clone());
        records
            .placement(&parts.defined(), upstream, &arriving)
            .map(|placement| match placement {
                Placement::New(item) | Placement::Held { record: item, .. } => item.state,
                Placement::Seen => "seen".to_string(),
            })
    };

    assert_eq!(placed_in(None, "runner")?, "returned");
    assert_eq!(placed_in(None, "runner::host-7")?, "returned");
    assert_eq!(placed_in(None, "runner-up::host-7")?, "queued");
    assert_eq!(placed_in(Some("inbox"), "runner::host-7")?, "queued");
    assert_eq!(placed_in(Some("runner"), "inbox")?, "returned");
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-weave-cycle`.** The ci loom's `admission`
/// depends on the candidate's envelope, which the dev loom wrote for the
/// work item: following `dependsOn` back, the admission is about the work
/// item, and places it in `admitted`. The next pass takes it to `done`.
#[tokio::test]
async fn looms_entry_admission_about_a_candidate_places_the_work_item_in_admitted() -> TestResult {
    let parts = dev_parts()?;
    let mut records = holding("returned");
    if let Some(item) = records.get_mut("wi-1") {
        item.green_tests = vec!["login".to_string()];
    }
    let mut effects = DevEffects::new("dev::entry-test", LEASE_MS);
    // The pass that writes `wi-1::candidate`.
    pass(&parts, &mut records, &[], &mut effects, 3_000).await;
    assert_eq!(state_of(&records), Some("candidate"));

    let admission = ci_answer("admission", 4_000)?;
    assert_eq!(records.about(&admission), Some("wi-1"));
    let placement = records.placement(&parts.defined(), Some("ci"), &admission)?;
    assert!(
        matches!(&placement, Placement::Held { id, record }
            if id == "wi-1" && record.state == "admitted" && record.red_tests == ["login"]),
        "{placement:?}"
    );

    // Polled from the ci loom in a pass: placed, and tried in the same pass.
    let ci = [Sends {
        name: Some("ci"),
        envelopes: vec![admission],
    }];
    let results = pass(&parts, &mut records, &ci, &mut effects, 5_000).await;

    assert_eq!(
        results,
        [WalkResult::Allowed {
            new_state: "done".to_string(),
            effects: Vec::new(),
        }]
    );
    assert_eq!(records.len(), 1);
    assert_eq!(state_of(&records), Some("done"));
    assert_eq!(records.cursor(), 4_000);
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-weave-cycle`.** A `rejection` about the
/// candidate places the work item in `rejected`, and the pass that placed it
/// puts it back in the queue. A second rejection of the same candidate,
/// produced later, is another envelope and is placed again.
#[tokio::test]
async fn looms_entry_rejection_about_a_candidate_sends_the_work_item_back_to_the_queue()
-> TestResult {
    let parts = dev_parts()?;
    let mut records = holding("returned");
    if let Some(item) = records.get_mut("wi-1") {
        item.green_tests = vec!["login".to_string()];
    }
    let mut effects = DevEffects::new("dev::entry-test", LEASE_MS);
    pass(&parts, &mut records, &[], &mut effects, 3_000).await;

    let rejection = ci_answer("rejection", 4_000)?;
    let placement = records.placement(&parts.defined(), Some("ci"), &rejection)?;
    assert!(
        matches!(&placement, Placement::Held { record, .. } if record.state == "rejected"),
        "{placement:?}"
    );

    let ci = [Sends {
        name: Some("ci"),
        envelopes: vec![rejection],
    }];
    let results = pass(&parts, &mut records, &ci, &mut effects, 5_000).await;
    assert_eq!(
        results,
        [WalkResult::Allowed {
            new_state: "queued".to_string(),
            effects: Vec::new(),
        }]
    );
    assert_eq!(state_of(&records), Some("queued"));

    let later = ci_answer("rejection", 9_000)?;
    let placement = records.placement(&parts.defined(), Some("ci"), &later)?;
    assert!(
        matches!(&placement, Placement::Held { record, .. } if record.state == "rejected"),
        "{placement:?}"
    );
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-weave-reverify`.** A record the loom cannot
/// read is not placed: one that is not an object, a new one that is not a
/// work item, and one that would make the held work item unreadable. Each is
/// an input failure naming the envelope. In a pass it is left out, and does
/// not cost the pass the record beside it.
#[tokio::test]
async fn looms_entry_unreadable_record_is_not_placed() -> TestResult {
    let parts = dev_parts()?;
    let mut records = holding("running");
    let not_an_object = envelope("odd-1", "work-item", "inbox", 1_000, &[], json!(7));
    let not_a_work_item = envelope(
        "odd-2",
        "work-item",
        "inbox",
        1_001,
        &[],
        json!({"kind": 7}),
    );
    let spoils_the_held = envelope(
        "odd-3",
        "work-result",
        "runner",
        1_002,
        &["wi-1"],
        json!({ "green_tests": 7 }),
    );

    for unreadable in [&not_an_object, &not_a_work_item, &spoils_the_held] {
        let Err(error) = records.placement(&parts.defined(), None, unreadable) else {
            return Err(format!("{} was read", unreadable.id).into());
        };
        assert_eq!(error.kind(), FailureKind::Input);
        assert_eq!(error.envelope, unreadable.id);
        assert!(
            error.to_string().starts_with(&format!(
                "envelope {:?} carries no record this loom can read: ",
                unreadable.id
            )),
            "{error}"
        );
    }

    let good = envelope(
        "wi-good",
        "work-item",
        "inbox",
        1_003,
        &[],
        serde_json::to_value(WorkItem::new("wi-good", "fix", Vec::new(), Vec::new()))?,
    );
    let inbox = [Sends {
        name: None,
        envelopes: vec![not_an_object, not_a_work_item, spoils_the_held, good],
    }];
    let mut effects = DevEffects::new("dev::entry-test", LEASE_MS);
    pass(&parts, &mut records, &inbox, &mut effects, 2_000).await;

    assert_eq!(records.len(), 2);
    assert_eq!(state_of(&records), Some("running"));
    assert_eq!(records.get("wi-good").map(Stateful::state), Some("leased"));
    assert_eq!(records.cursor(), 1_003);
    Ok(())
}
