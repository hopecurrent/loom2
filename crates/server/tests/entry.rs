//! **`LOOM-entry`.** An arriving record is held as a record of its own and
//! placed in its entry state, chosen by the upstream that sent it and its
//! type. What its sender wrote as its state is not read. A record that names
//! a held one is shown to it as an input (`LOOM-input`), and nothing is
//! copied from one to the other.
//!
//! These tests place envelopes on the dev loom's definition, directly with
//! `loom_engine::place` where the state a record is placed in has to be
//! seen, and through `Engine::step` where what the step then does with it is
//! the point: a step places what arrived and tries it in the same step.

use std::error::Error;

use loom_core::Envelope;
use loom_engine::{Answer, Arrival, Engine, Held, MemoryStore, Store, place, step_record};
use loom_server::construct::{EntryState, Loom, LoomParts};
use loom_server::domains::dev::{self, WorkItem};
use loom_server::failure::FailureKind;
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

type Dev = Engine<Value, MemoryStore<Value>>;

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
fn dev_loom() -> Result<Loom<Value>, String> {
    let mut parts: LoomParts<Value> = dev::definition(dev::LEASE)
        .parts()
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.id = "dev::entry-test".to_string();
    parts.manifest.endpoint = "http://dev.test".to_string();
    Loom::new(parts).map_err(|errors| format!("{errors:?}"))
}

/// The work item `wi-1` in `state`.
fn item(state: &str) -> Result<Value, serde_json::Error> {
    let mut item = WorkItem::new(
        "wi-1",
        "fix",
        vec!["login".to_string()],
        vec!["src/".to_string()],
    );
    item.state = state.to_string();
    serde_json::to_value(item)
}

/// The dev loom holding `wi-1`, leased: the first step claimed it and
/// produced `wi-1::lease`.
fn leased() -> Result<Dev, Box<dyn Error>> {
    let mut dev = Engine::new(dev_loom()?, MemoryStore::new());
    let sent = envelope("wi-1", "work-item", "inbox", 1_000, &[], item("queued")?);
    let stepped = dev.step(&[Arrival::polled(sent, "inbox")], 1_000)?;
    assert_eq!(stepped.produced.len(), 1);
    assert_eq!(stepped.produced[0].id, "wi-1::lease");
    assert_eq!(state_of(&dev, "wi-1").as_deref(), Some("leased"));
    Ok(dev)
}

/// What the runner sends back for the lease of `wi-1`: the whole of its
/// result, and a state of its own, which no loom reads. It names the lease.
fn work_result(produced_at: u64) -> Envelope {
    envelope(
        "wi-1::result",
        "work-result",
        "runner::host-7",
        produced_at,
        &["wi-1::lease"],
        json!({
            "id": "wi-1",
            "state": "done",
            "red_tests": ["login"],
            "allowed_paths": ["src/"],
            "green_tests": ["login"],
            "changed_files": ["src/login.rs"],
        }),
    )
}

/// What the ci loom sends about the candidate the work-result of `wi-1`
/// produced: an envelope of `record_type` that depends on the candidate's
/// envelope, and on nothing else.
fn ci_answer(record_type: &str, produced_at: u64) -> Envelope {
    envelope(
        &format!("wi-1::result::candidate::{record_type}"),
        record_type,
        "ci::http://127.0.0.1:3001",
        produced_at,
        &["wi-1::result::candidate"],
        json!({ "id": "wi-1", "state": record_type }),
    )
}

fn state_of(dev: &Dev, id: &str) -> Option<String> {
    let held = dev.store().get(id)?;
    Some(held.record().get("state")?.as_str()?.to_string())
}

/// **`LOOM-entry`.** A `work-result` from the runner is placed in `returned`
/// as a record of its own, held under its own ID: its fields are the ones it
/// was sent with, and the state the runner wrote is not read. It keeps the
/// name of the record it names.
#[test]
fn looms_entry_work_result_from_the_runner_is_its_own_record_in_returned() -> TestResult {
    let loom = dev_loom()?;
    let result = Arrival::handed(work_result(2_000));

    let placed = place(&loom.defined(), &result, Some("wi-1"), 2_500)?;

    assert_eq!(placed.id(), "wi-1::result");
    assert_eq!(placed.names.as_deref(), Some("wi-1"));
    let mut sent = work_result(2_000).record;
    sent["state"] = json!("returned");
    assert_eq!(placed.record(), &sent);
    // Being placed is entering.
    assert_eq!(placed.entered_at, 2_500);
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-ladder`.** The result placed in `returned`
/// takes its own way out, through the finish gate on its own fields: it
/// becomes the `candidate`, and produces the candidate envelope, which
/// depends on the result and on the record the result names.
#[test]
fn looms_entry_returned_work_result_takes_its_own_way_out() -> TestResult {
    let loom = dev_loom()?;
    let result = Arrival::handed(work_result(2_000));
    let placed = place(&loom.defined(), &result, Some("wi-1"), 2_500)?;

    let stepped = step_record(&loom.defined(), placed, None, 3_000);

    assert!(stepped.moved);
    assert_eq!(stepped.held.record()["state"], "candidate");
    assert_eq!(stepped.produced.len(), 1);
    assert_eq!(stepped.produced[0].id, "wi-1::result::candidate");
    assert_eq!(stepped.produced[0].depends_on, ["wi-1::result", "wi-1"]);
    Ok(())
}

/// **`LOOM-arrival`.** The same envelope arriving twice is held once and
/// shown to the record it names once: twice in one step and again in the
/// next, it leaves the work item and one result, each of which took one
/// transition, and one candidate produced.
#[test]
fn looms_arrival_same_envelope_twice_is_held_once_and_moves_once() -> TestResult {
    let mut dev = leased()?;
    let twice = [
        Arrival::polled(work_result(2_000), "runner"),
        Arrival::polled(work_result(2_000), "runner"),
    ];

    let first = dev.step(&twice, 3_000)?;
    let second = dev.step(&twice, 3_001)?;

    assert_eq!(dev.store().len(), 2);
    assert_eq!(first.answers, [Answer::Accepted, Answer::Accepted]);
    assert_eq!(second.answers, [Answer::Accepted, Answer::Accepted]);
    assert_eq!(state_of(&dev, "wi-1").as_deref(), Some("answered"));
    assert_eq!(state_of(&dev, "wi-1::result").as_deref(), Some("candidate"));
    assert_eq!(first.produced.len(), 1);
    assert!(second.produced.is_empty());
    // The lease and the candidate.
    assert_eq!(dev.store().produced().len(), 2);
    let entered = |id: &str| dev.store().get(id).map(|held| held.entered_at);
    assert_eq!(entered("wi-1"), Some(3_000));
    assert_eq!(entered("wi-1::result"), Some(3_000));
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

    let placed = place(&loom.defined(), &arriving, None, 1_500)?;

    assert_eq!(placed.id(), "wi-new");
    assert_eq!(placed.names, None);
    assert_eq!(placed.record()["state"], "queued");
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

    let placed = place(&loom.defined(), &arriving, None, 1_500)?;

    assert_eq!(placed.record()["state"], "queued");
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
    let table: [loom_core::Transition<Value>; 0] = [];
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
    let result = work_result(1_000).record;
    let placed_in = |upstream: Option<&str>, produced_by: &str| {
        let arriving = Arrival {
            envelope: envelope(
                "wr-2",
                "work-result",
                produced_by,
                1_000,
                &[],
                result.clone(),
            ),
            upstream: upstream.map(str::to_string),
        };
        place(&loom.defined(), &arriving, None, 1_500).map(|held| held.record()["state"].clone())
    };

    assert_eq!(placed_in(None, "runner")?, "returned");
    assert_eq!(placed_in(None, "runner::host-7")?, "returned");
    assert_eq!(placed_in(None, "runner-up::host-7")?, "queued");
    assert_eq!(placed_in(Some("inbox"), "runner::host-7")?, "queued");
    assert_eq!(placed_in(Some("runner"), "inbox")?, "returned");
    Ok(())
}

/// The dev loom holding `wi-1` answered, and the work-result that answered
/// it as the candidate, with the candidate envelope produced.
fn with_a_candidate() -> Result<Dev, Box<dyn Error>> {
    let mut dev = leased()?;
    let stepped = dev.step(&[Arrival::polled(work_result(2_000), "runner")], 3_000)?;
    assert_eq!(stepped.produced.len(), 1);
    assert_eq!(stepped.produced[0].id, "wi-1::result::candidate");
    assert_eq!(state_of(&dev, "wi-1").as_deref(), Some("answered"));
    Ok(dev)
}

/// **`LOOM-input`.** Each hop by which a reply finds the work item, one at a
/// time. The work item produced its lease, so a `work-result` that depends
/// on `wi-1::lease` names `wi-1`. The work-result names `wi-1` and produced
/// the candidate, so an `admission` that depends on the candidate names
/// `wi-1` too. Each is one read by key: the store wrote down, as it kept
/// each envelope and each record, which held record naming it names.
#[test]
fn looms_input_each_hop_from_a_reply_to_its_work_item_is_one_lookup() -> TestResult {
    let mut dev = leased()?;
    let names = |dev: &Dev, envelope: &Envelope| -> Result<Option<String>, Box<dyn Error>> {
        let named = dev.store().named(envelope)?;
        Ok(named.map(|held| held.id().to_string()))
    };

    // Hop one: `wi-1` produced `wi-1::lease`; the result depends on the
    // lease.
    let result = work_result(2_000);
    assert_eq!(result.depends_on, ["wi-1::lease"]);
    assert_eq!(names(&dev, &result)?.as_deref(), Some("wi-1"));

    // The result is held as its own record, and keeps the name.
    let stepped = dev.step(&[Arrival::polled(result, "runner")], 3_000)?;
    let held = dev.store().get("wi-1::result").ok_or("no result held")?;
    assert_eq!(held.names.as_deref(), Some("wi-1"));

    // Hop two: the result produced the candidate, which depends on the
    // result and on what the result names.
    assert_eq!(stepped.produced[0].id, "wi-1::result::candidate");
    assert_eq!(stepped.produced[0].depends_on, ["wi-1::result", "wi-1"]);

    // Hop three: the ci loom's answer depends on the candidate alone, and
    // names the work item, not the result that produced the candidate.
    let admission = ci_answer("admission", 4_000);
    assert_eq!(admission.depends_on, ["wi-1::result::candidate"]);
    assert_eq!(names(&dev, &admission)?.as_deref(), Some("wi-1"));

    // An envelope that depends on nothing held names nothing.
    let stray = envelope("x", "admission", "ci", 1, &["elsewhere"], json!({}));
    assert_eq!(names(&dev, &stray)?, None);
    Ok(())
}

/// **`LOOM-input`** / **`LOOM-weave-cycle`.** The ci loom's `admission` is
/// held in `admitted` as a record of its own, and the work item it names,
/// which was listening for it, is `done` in the same step. The work item's
/// data is as it was: nothing of the admission is copied onto it.
#[test]
fn looms_input_admission_naming_a_candidate_ends_the_work_item() -> TestResult {
    let mut dev = with_a_candidate()?;
    let before = dev
        .store()
        .get("wi-1")
        .ok_or("no work item")?
        .record()
        .clone();

    let admission = Arrival::polled(ci_answer("admission", 4_000), "ci");
    let stepped = dev.step(&[admission], 5_000)?;

    assert_eq!(stepped.answers, [Answer::Accepted]);
    assert!(stepped.produced.is_empty());
    assert_eq!(dev.store().len(), 3);
    assert_eq!(
        state_of(&dev, "wi-1::result::candidate::admission").as_deref(),
        Some("admitted")
    );
    assert_eq!(state_of(&dev, "wi-1").as_deref(), Some("done"));
    let mut after = dev
        .store()
        .get("wi-1")
        .ok_or("no work item")?
        .record()
        .clone();
    after["state"] = json!("answered");
    assert_eq!(after, before);
    Ok(())
}

/// **`LOOM-input`.** A reply that arrives late moves nothing: a `done` work
/// item has no way out that listens, so a second result for it, under a new
/// ID, leaves it `done`. The late result is held as a record of its own all
/// the same, and takes its own way out.
#[test]
fn looms_input_late_reply_to_a_done_work_item_leaves_it_done() -> TestResult {
    let mut dev = with_a_candidate()?;
    dev.step(
        &[Arrival::polled(ci_answer("admission", 4_000), "ci")],
        5_000,
    )?;
    assert_eq!(state_of(&dev, "wi-1").as_deref(), Some("done"));
    let done = dev.store().get("wi-1").cloned();

    let mut late = work_result(6_000);
    late.id = "wi-1::result-again".to_string();
    let stepped = dev.step(&[Arrival::polled(late, "runner")], 7_000)?;
    let later = Arrival::polled(ci_answer("rejection", 8_000), "ci");
    dev.step(&[later], 9_000)?;

    assert_eq!(stepped.answers, [Answer::Accepted]);
    assert_eq!(dev.store().get("wi-1").cloned(), done);
    assert_eq!(
        state_of(&dev, "wi-1::result-again").as_deref(),
        Some("candidate")
    );
    assert_eq!(
        state_of(&dev, "wi-1::result::candidate::rejection").as_deref(),
        Some("rejected")
    );
    Ok(())
}

/// **`LOOM-input`** / **`LOOM-weave-cycle`.** A `rejection` naming the
/// candidate is held in `rejected`, and the work item it names goes back to
/// the queue, where the next step claims it again.
#[test]
fn looms_input_rejection_naming_a_candidate_sends_the_work_item_back_to_the_queue() -> TestResult {
    let mut dev = with_a_candidate()?;

    let rejection = Arrival::polled(ci_answer("rejection", 4_000), "ci");
    let stepped = dev.step(&[rejection], 5_000)?;

    assert_eq!(
        state_of(&dev, "wi-1::result::candidate::rejection").as_deref(),
        Some("rejected")
    );
    assert_eq!(state_of(&dev, "wi-1").as_deref(), Some("queued"));
    assert_eq!(stepped.wake, Some(5_000));

    let claimed = dev.step(&[], 5_000)?;
    assert_eq!(state_of(&dev, "wi-1").as_deref(), Some("leased"));
    assert_eq!(claimed.produced.len(), 1);
    assert_eq!(claimed.produced[0].id, "wi-1::lease");
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-weave-reverify`.** A record the loom cannot
/// read is not placed: one that is not an object. It is an input failure
/// naming the envelope. In a step it is answered as unreadable and left out,
/// and does not cost the step the record beside it.
#[test]
fn looms_entry_unreadable_record_is_not_placed() -> TestResult {
    let mut dev = leased()?;
    let not_an_object = envelope("odd-1", "work-item", "inbox", 1_000, &[], json!(7));

    let arrival = Arrival::handed(not_an_object.clone());
    let Err(error) = place(&dev.loom().defined(), &arrival, None, 1_500) else {
        return Err("a record that is not an object was read".into());
    };
    assert_eq!(error.kind(), FailureKind::Input);
    assert_eq!(error.envelope, "odd-1");
    assert!(
        error
            .to_string()
            .starts_with("envelope \"odd-1\" carries no record this loom can read: "),
        "{error}"
    );

    let good = envelope(
        "wi-good",
        "work-item",
        "inbox",
        1_003,
        &[],
        serde_json::to_value(WorkItem::new("wi-good", "fix", Vec::new(), Vec::new()))?,
    );
    let arrivals = [not_an_object, good].map(Arrival::handed);
    let stepped = dev.step(&arrivals, 2_000)?;

    assert!(
        matches!(
            stepped.answers.as_slice(),
            [Answer::Unreadable(_), Answer::Accepted]
        ),
        "{:?}",
        stepped.answers
    );
    assert_eq!(dev.store().len(), 2);
    assert_eq!(state_of(&dev, "wi-1").as_deref(), Some("leased"));
    assert_eq!(state_of(&dev, "wi-good").as_deref(), Some("leased"));
    let _: Option<&Held<Value>> = dev.store().get("odd-1");
    assert!(dev.store().get("odd-1").is_none());
    Ok(())
}
