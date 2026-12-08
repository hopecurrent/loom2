//! **`LOOM-entry`.** An arriving record is placed in its entry state, chosen
//! by the upstream that sent it and its type. What its sender wrote as its
//! state is not read. A record that comes back is merged over the one held.
//!
//! These tests place envelopes on the dev loom's definition, directly with
//! `loom_engine::place` where the state a record is placed in has to be
//! seen, and through `Engine::step` where what the step then does with it is
//! the point: a step places what arrived and tries it in the same step.

use std::error::Error;

use loom_core::Envelope;
use loom_engine::{
    Answer, Arrival, Engine, Held, MemoryStore, Placement, Store, place, step_record,
};
use loom_server::construct::{EntryState, Loom, LoomParts};
use loom_server::domains::ci::Candidate;
use loom_server::domains::dev::{self, WorkItem};
use loom_server::effects::dev_payloads;
use loom_server::failure::FailureKind;
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

type Dev = Engine<WorkItem, MemoryStore<WorkItem>>;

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

/// The dev loom. Every time in this file is well inside a lease.
fn dev_loom() -> Result<Loom<WorkItem>, String> {
    let mut parts: LoomParts<WorkItem> = dev::definition(dev::LEASE)
        .parts()
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.id = "dev::entry-test".to_string();
    parts.manifest.endpoint = "http://dev.test".to_string();
    parts.payloads = dev_payloads(dev::LEASE);
    Loom::new(parts).map_err(|errors| format!("{errors:?}"))
}

/// The work item `wi-1` in `state`. Its red test and its allowed path are
/// the loom's: no runner sends them.
fn item(state: &str) -> WorkItem {
    let mut item = WorkItem::new(
        "wi-1",
        "fix",
        vec!["login".to_string()],
        vec!["src/".to_string()],
    );
    item.state = state.to_string();
    item
}

/// `wi-1` in `state`, as a loom holds it from the time 0.
fn held(state: &str) -> Held<WorkItem> {
    Held::starting("wi-1", item(state), 0)
}

/// The dev loom holding `item` under the ID `wi-1`.
fn holding(item: WorkItem) -> Result<Dev, String> {
    let mut store = MemoryStore::new();
    store.insert("wi-1", item, 0);
    Ok(Engine::new(dev_loom()?, store))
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

fn state_of(dev: &Dev) -> Option<String> {
    dev.store()
        .get("wi-1")
        .map(|held| held.record().state.clone())
}

/// The record a placement placed.
fn placed(placement: Placement<WorkItem>) -> Result<Held<WorkItem>, String> {
    match placement {
        Placement::Placed(held) => Ok(held),
        Placement::Seen(_) => Err("the arrival had been seen".to_string()),
    }
}

/// **`LOOM-entry`.** A `work-result` from the runner about a running work
/// item places that work item in `returned`: it is the same record, it
/// carries the result's `green_tests` and `changed_files`, and what the
/// runner did not send — the loom's `red_tests` and `allowed_paths` — is
/// kept. The state the runner wrote is not read.
#[test]
fn looms_entry_work_result_from_the_runner_places_the_work_item_in_returned() -> TestResult {
    let loom = dev_loom()?;
    let result = Arrival::handed(work_result(2_000));

    let placed = placed(place(
        &loom.defined(),
        Some(held("running")),
        &result,
        2_500,
    )?)?;

    assert_eq!(placed.id(), "wi-1");
    let item = placed.record();
    assert_eq!(item.state, "returned");
    assert_eq!(item.green_tests, ["login"]);
    assert_eq!(item.changed_files, ["src/login.rs"]);
    assert_eq!(item.red_tests, ["login"]);
    assert_eq!(item.allowed_paths, ["src/"]);
    assert_eq!((item.id.as_str(), item.kind.as_str()), ("wi-1", "fix"));
    // Being placed is entering.
    assert_eq!(placed.entered_at, 2_500);
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-ladder`.** One more step takes the work item
/// the result placed in `returned` through the finish gate: it becomes a
/// `candidate`, and the loom produces the candidate envelope.
#[test]
fn looms_entry_one_more_step_makes_the_returned_work_item_a_candidate() -> TestResult {
    let loom = dev_loom()?;
    let result = Arrival::handed(work_result(2_000));
    let placed = placed(place(
        &loom.defined(),
        Some(held("running")),
        &result,
        2_500,
    )?)?;

    let stepped = step_record(&loom.defined(), Some(placed), None, 3_000)?
        .ok_or("there was no record to step")?;

    assert!(stepped.moved);
    assert_eq!(stepped.held.record().state, "candidate");
    assert_eq!(stepped.produced.len(), 1);
    assert_eq!(stepped.produced[0].id, "wi-1::candidate");
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-arrival`.** The same envelope arriving twice
/// places once: twice in one step and again in the next, it leaves one
/// record, which took one transition, and one candidate produced.
#[test]
fn looms_entry_same_envelope_twice_places_once_and_moves_once() -> TestResult {
    let mut dev = holding(item("running"))?;
    let twice = [
        Arrival::polled(work_result(2_000), "runner"),
        Arrival::polled(work_result(2_000), "runner"),
    ];

    let first = dev.step(&twice, 3_000)?;
    let second = dev.step(&twice, 3_001)?;

    assert_eq!(dev.store().len(), 1);
    assert_eq!(first.answers, [Answer::Accepted, Answer::Accepted]);
    assert_eq!(state_of(&dev).as_deref(), Some("candidate"));
    assert_eq!(first.produced.len() + second.produced.len(), 1);
    assert_eq!(dev.store().produced().len(), 1);

    // Offered again by hand: it has been seen, and the candidate is not put
    // back in `returned`.
    let again = Arrival::polled(work_result(2_000), "runner");
    let held = dev.store().about(&again.envelope)?;
    let placement = place(&dev.loom().defined(), held, &again, 4_000)?;
    assert!(
        matches!(&placement, Placement::Seen(held) if held.record().state == "candidate"),
        "{placement:?}"
    );
    Ok(())
}

/// **`LOOM-entry`.** A record from an upstream the definition maps nowhere
/// is a new record in the default entry state, whatever state its sender
/// wrote: a work item sent as `done` is placed in `queued`.
#[test]
fn looms_entry_record_from_an_unmapped_upstream_is_placed_in_the_default_state() -> TestResult {
    let loom = dev_loom()?;
    let mut sent = WorkItem::new("wi-new", "fix", Vec::new(), Vec::new());
    sent.state = "done".to_string();
    let arriving = Arrival::polled(
        envelope(
            "wi-new",
            "work-item",
            "inbox::desk",
            1_000,
            &[],
            serde_json::to_value(sent)?,
        ),
        "inbox",
    );

    let placed = placed(place(&loom.defined(), None, &arriving, 1_500)?)?;

    assert_eq!(placed.id(), "wi-new");
    assert_eq!(placed.record().state, "queued");
    Ok(())
}

/// **`LOOM-entry`.** A record sent with no state at all is still a record:
/// the loom gives it the only state it will have.
#[test]
fn looms_entry_record_sent_with_no_state_is_placed() -> TestResult {
    let loom = dev_loom()?;
    let arriving = Arrival::handed(envelope(
        "wi-bare",
        "work-item",
        "inbox",
        1_000,
        &[],
        json!({ "id": "wi-bare", "kind": "fix", "red_tests": [], "allowed_paths": [] }),
    ));

    let placed = placed(place(&loom.defined(), None, &arriving, 1_500)?)?;

    assert_eq!(placed.record().state, "queued");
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
    let loom = loom_engine::Defined::new(&table, "queued").entering(&entries);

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
    let loom = dev_loom()?;
    let item = serde_json::to_value(WorkItem::new("wi-2", "fix", Vec::new(), Vec::new()))?;
    let placed_in = |upstream: Option<&str>, produced_by: &str| {
        let arriving = Arrival {
            envelope: envelope("wi-2", "work-item", produced_by, 1_000, &[], item.clone()),
            upstream: upstream.map(str::to_string),
        };
        place(&loom.defined(), None, &arriving, 1_500).map(|placement| match placement {
            Placement::Placed(held) => held.envelope.record.state,
            Placement::Seen(_) => "seen".to_string(),
        })
    };

    assert_eq!(placed_in(None, "runner")?, "returned");
    assert_eq!(placed_in(None, "runner::host-7")?, "returned");
    assert_eq!(placed_in(None, "runner-up::host-7")?, "queued");
    assert_eq!(placed_in(Some("inbox"), "runner::host-7")?, "queued");
    assert_eq!(placed_in(Some("runner"), "inbox")?, "returned");
    Ok(())
}

/// The dev loom holding `wi-1` as a candidate it has produced the candidate
/// envelope for.
fn with_a_candidate() -> Result<Dev, Box<dyn Error>> {
    let mut returned = item("returned");
    returned.green_tests = vec!["login".to_string()];
    let mut dev = holding(returned)?;
    // The step that produces `wi-1::candidate`.
    dev.step(&[], 3_000)?;
    assert_eq!(state_of(&dev).as_deref(), Some("candidate"));
    Ok(dev)
}

/// **`LOOM-entry`** / **`LOOM-weave-cycle`.** The ci loom's `admission`
/// depends on the candidate's envelope, which the dev loom produced for the
/// work item: following `dependsOn` back, the admission is about the work
/// item, and places it in `admitted`. The step that placed it takes it to
/// `done`.
#[test]
fn looms_entry_admission_about_a_candidate_places_the_work_item_in_admitted() -> TestResult {
    let mut dev = with_a_candidate()?;

    let admission = Arrival::polled(ci_answer("admission", 4_000)?, "ci");
    let about = dev.store().about(&admission.envelope)?;
    assert_eq!(about.as_ref().map(Held::id), Some("wi-1"));
    let placement = place(&dev.loom().defined(), about, &admission, 4_500)?;
    assert!(
        matches!(&placement, Placement::Placed(held)
            if held.id() == "wi-1"
                && held.record().state == "admitted"
                && held.record().red_tests == ["login"]),
        "{placement:?}"
    );

    // Polled from the ci loom: placed, and tried in the same step.
    let stepped = dev.step(&[admission], 5_000)?;

    assert_eq!(stepped.answers, [Answer::Accepted]);
    assert!(stepped.produced.is_empty());
    assert_eq!(dev.store().len(), 1);
    assert_eq!(state_of(&dev).as_deref(), Some("done"));
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-weave-cycle`.** A `rejection` about the
/// candidate places the work item in `rejected`, and the step that placed it
/// puts it back in the queue. A second rejection of the same candidate,
/// produced later, is another envelope and is placed again.
#[test]
fn looms_entry_rejection_about_a_candidate_sends_the_work_item_back_to_the_queue() -> TestResult {
    let mut dev = with_a_candidate()?;

    let rejection = Arrival::polled(ci_answer("rejection", 4_000)?, "ci");
    let about = dev.store().about(&rejection.envelope)?;
    let placement = place(&dev.loom().defined(), about, &rejection, 4_500)?;
    assert!(
        matches!(&placement, Placement::Placed(held) if held.record().state == "rejected"),
        "{placement:?}"
    );

    dev.step(&[rejection], 5_000)?;
    assert_eq!(state_of(&dev).as_deref(), Some("queued"));

    let later = Arrival::polled(ci_answer("rejection", 9_000)?, "ci");
    let about = dev.store().about(&later.envelope)?;
    let placement = place(&dev.loom().defined(), about, &later, 9_500)?;
    assert!(
        matches!(&placement, Placement::Placed(held) if held.record().state == "rejected"),
        "{placement:?}"
    );
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-weave-reverify`.** A record the loom cannot
/// read is not placed: one that is not an object, a new one that is not a
/// work item, and one that would make the held work item unreadable. Each is
/// an input failure naming the envelope. In a step it is answered as
/// unreadable and left out, and does not cost the step the record beside it.
#[test]
fn looms_entry_unreadable_record_is_not_placed() -> TestResult {
    let mut dev = holding(item("running"))?;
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
        let about = dev.store().about(unreadable)?;
        let arrival = Arrival::handed(unreadable.clone());
        let Err(error) = place(&dev.loom().defined(), about, &arrival, 1_500) else {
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
    let arrivals = [not_an_object, not_a_work_item, spoils_the_held, good].map(Arrival::handed);
    let stepped = dev.step(&arrivals, 2_000)?;

    assert!(
        matches!(
            stepped.answers.as_slice(),
            [
                Answer::Unreadable(_),
                Answer::Unreadable(_),
                Answer::Unreadable(_),
                Answer::Accepted
            ]
        ),
        "{:?}",
        stepped.answers
    );
    assert_eq!(dev.store().len(), 2);
    assert_eq!(state_of(&dev).as_deref(), Some("running"));
    let good = dev.store().get("wi-good").ok_or("wi-good is not held")?;
    assert_eq!(good.record().state, "leased");
    Ok(())
}
