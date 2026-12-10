//! **`LOOM-entry`.** An arriving record is held as a record of its own and
//! placed in the state it is sent to. The definition names its start, and a
//! record sent to no state is placed at the start, whatever its type
//! (`LOOM-start`).
//! What its sender wrote as its state, or as its sender, is not read, and
//! nothing is copied from one record to another.
//!
//! These tests place envelopes on the definition of the weave's dev loom, directly with
//! `loom_engine::place` where the state a record is placed in has to be
//! seen, and through `Engine::step` where what the step then does with it is
//! the point: a step places what arrived and tries it in the same step.

mod woven;

use std::error::Error;

use loom_core::Envelope;
use loom_engine::construct::{Loom, LoomParts};
use loom_engine::failure::FailureKind;
use loom_engine::{Arrival, Engine, Held, MemoryStore, Outcome, place, step_record};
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

/// The address of the runner loom, as an envelope's sender may write it.
const RUNNER: &str = "http://runner.test";

/// The dev loom: a record sent to no state is placed at its start,
/// `queued`. Every time in this file is well inside a lease.
fn dev_loom() -> Result<Loom<Value>, Box<dyn Error>> {
    let mut parts: LoomParts<Value> = woven::definition("dev")?
        .parts("dev")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.id = "dev::entry-test".to_string();
    parts.manifest.endpoint = "http://dev.test".to_string();
    Ok(Loom::new(parts).map_err(|errors| format!("{errors:?}"))?)
}

/// The record `arrival` is, placed in the state it is sent to, or at the
/// start of `loom`.
fn placed(loom: &Loom<Value>, arrival: &Arrival, now: u64) -> Result<Held<Value>, Box<dyn Error>> {
    let state = arrival.state.as_deref().unwrap_or(loom.start());
    Ok(place(&arrival.envelope, state, now)?)
}

/// The work item `wi-1` in `state`.
fn item(state: &str) -> Result<Value, serde_json::Error> {
    let mut item = woven::work_item("wi-1", "fix", &["login"], &["src/"]);
    item["state"] = json!(state);
    Ok(item)
}

/// The lease `wi-1` produces when it is claimed at the time 1000.
const LEASE: &str = "wi-1::lease::1000";

/// The candidate the work-result of `wi-1` produces when it arrives at the
/// time 3000.
const CANDIDATE: &str = "wi-1::result::candidate::3000";

/// The dev loom holding `wi-1`, leased: the first step claimed it and
/// produced [`LEASE`].
fn leased() -> Result<Dev, Box<dyn Error>> {
    let mut dev = Engine::new(dev_loom()?, MemoryStore::new());
    let sent = envelope("wi-1", "work-item", "inbox", 1_000, &[], item("queued")?);
    let stepped = dev.step(&[Arrival::handed(sent)], &[], 1_000)?;
    assert_eq!(stepped.produced.len(), 1);
    assert_eq!(stepped.produced[0].id, LEASE);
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
        &[LEASE],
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
fn ci_reply(record_type: &str, produced_at: u64) -> Envelope {
    envelope(
        &format!("{CANDIDATE}::{record_type}::3500"),
        record_type,
        "ci::http://127.0.0.1:3001",
        produced_at,
        &[CANDIDATE],
        json!({ "id": "wi-1", "state": record_type }),
    )
}

fn state_of(dev: &Dev, id: &str) -> Option<String> {
    let held = dev.store().get(id)?;
    Some(held.record().get("state")?.as_str()?.to_string())
}

/// **`LOOM-entry`.** A `work-result` sent to `returned` is placed there
/// as a record of its own, held under its own ID: its fields are the ones it
/// was sent with, and the state the runner wrote is not read.
#[test]
fn looms_entry_work_result_from_the_runner_is_its_own_record_in_returned() -> TestResult {
    let loom = dev_loom()?;
    let result = Arrival::sent(work_result(2_000), "returned");

    let placed = placed(&loom, &result, 2_500)?;

    assert_eq!(placed.id(), "wi-1::result");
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
/// depends on the result alone.
#[test]
fn looms_entry_returned_work_result_takes_its_own_way_out() -> TestResult {
    let loom = dev_loom()?;
    let result = Arrival::sent(work_result(2_000), "returned");
    let placed = placed(&loom, &result, 2_500)?;

    let stepped = step_record(&loom.defined(), placed, 3_000)?;

    assert!(stepped.moved);
    assert_eq!(stepped.held.record()["state"], "candidate");
    assert_eq!(stepped.produced.len(), 1);
    // Named by when the result entered the state it left, not by now.
    assert_eq!(stepped.produced[0].id, "wi-1::result::candidate::2500");
    assert_eq!(stepped.produced[0].depends_on, ["wi-1::result"]);
    Ok(())
}

/// **`LOOM-arrival`.** The same envelope arriving twice is held once: twice
/// in one step and again in the next, it leaves the work item as it was,
/// one result, which took one transition, and one candidate produced.
#[test]
fn looms_arrival_same_envelope_twice_is_held_once_and_moves_once() -> TestResult {
    let mut dev = leased()?;
    let twice = [
        Arrival::sent(work_result(2_000), "returned"),
        Arrival::sent(work_result(2_000), "returned"),
    ];

    let first = dev.step(&twice, &[], 3_000)?;
    let second = dev.step(&twice, &[], 3_001)?;

    assert_eq!(dev.store().len(), 2);
    assert_eq!(first.outcomes, [Outcome::Accepted, Outcome::Accepted]);
    assert_eq!(second.outcomes, [Outcome::Accepted, Outcome::Accepted]);
    assert_eq!(state_of(&dev, "wi-1").as_deref(), Some("leased"));
    assert_eq!(state_of(&dev, "wi-1::result").as_deref(), Some("candidate"));
    assert_eq!(first.produced.len(), 1);
    assert!(second.produced.is_empty());
    // The lease and the candidate.
    assert_eq!(dev.store().produced().len(), 2);
    let entered = |id: &str| dev.store().get(id).map(|held| held.entered_at);
    assert_eq!(entered("wi-1"), Some(1_000));
    assert_eq!(entered("wi-1::result"), Some(3_000));
    Ok(())
}

/// **`LOOM-entry`.** A record is placed where it is sent, whatever state its
/// sender wrote: a work item sent as `done` to no state is placed at the
/// start, `queued`.
#[test]
fn looms_entry_record_is_placed_where_it_is_sent_whatever_its_sender_wrote() -> TestResult {
    let loom = dev_loom()?;
    let mut sent = woven::work_item("wi-new", "fix", &[], &[]);
    sent["state"] = json!("done");
    let arriving = Arrival::handed(envelope(
        "wi-new",
        "work-item",
        "inbox::desk",
        1_000,
        &[],
        sent,
    ));

    let placed = placed(&loom, &arriving, 1_500)?;

    assert_eq!(placed.id(), "wi-new");
    assert_eq!(placed.record()["state"], "queued");
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-start`.** A record sent to no state is
/// placed at the start, the dev definition's `queued`, whatever its type,
/// and refused for nothing (decision 0020, point 8): here a `work-result`,
/// an `admission` and a `work-item`.
#[test]
fn looms_start_record_sent_to_no_state_is_placed_at_the_start_whatever_its_type() -> TestResult {
    let loom = dev_loom()?;
    assert_eq!(loom.start(), "queued");
    let item = envelope("wi-2", "work-item", "inbox", 1_000, &[], item("queued")?);
    let arrivals = [
        Arrival::handed(work_result(2_000)),
        Arrival::handed(item),
        Arrival::handed(ci_reply("admission", 2_000)),
    ];
    for arrival in &arrivals {
        let placed = placed(&loom, arrival, 3_000)?;
        let record_type = &arrival.envelope.envelope_type;
        assert_eq!(placed.record()["state"], "queued", "{record_type}");
    }

    let mut dev = leased()?;
    let stepped = dev.step(&arrivals[..2], &[], 3_000)?;

    assert_eq!(stepped.outcomes, [Outcome::Accepted, Outcome::Accepted]);
    assert_eq!(dev.store().len(), 3);
    assert!(dev.store().get("wi-1::result").is_some());
    assert!(dev.store().get("wi-2").is_some());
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

    let placed = placed(&loom, &arriving, 1_500)?;

    assert_eq!(placed.record()["state"], "queued");
    Ok(())
}

/// **`LOOM-entry`.** The state an envelope is sent to chooses where it is
/// placed: what the envelope says of its sender is not read, so a
/// `work-result` sent to `returned` is placed there whoever it says sent
/// it.
#[test]
fn looms_entry_the_state_sent_to_decides_and_produced_by_is_not_read() -> TestResult {
    let loom = dev_loom()?;

    let result = work_result(1_000).record;
    let from = |produced_by: &str| {
        envelope(
            "wr-2",
            "work-result",
            produced_by,
            1_000,
            &[],
            result.clone(),
        )
    };
    let placed_in = |arrival: Arrival| {
        placed(&loom, &arrival, 1_500).map(|held| held.record()["state"].clone())
    };

    let sent = |produced_by: &str| Arrival::sent(from(produced_by), "returned");
    assert_eq!(placed_in(sent("inbox"))?, "returned");
    assert_eq!(placed_in(sent(RUNNER))?, "returned");
    assert_eq!(placed_in(sent("runner::http://runner.test"))?, "returned");
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-weave-reverify`.** A record the loom cannot
/// read is not placed: one that is not an object. It is an input failure
/// naming the envelope. In a step it is replied to as unreadable and left out,
/// and does not cost the step the record beside it.
#[test]
fn looms_entry_unreadable_record_is_not_placed() -> TestResult {
    let mut dev = leased()?;
    let not_an_object = envelope("odd-1", "work-item", "inbox", 1_000, &[], json!(7));

    let Err(error) = place::<Value>(&not_an_object, "queued", 1_500) else {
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
        woven::work_item("wi-good", "fix", &[], &[]),
    );
    let arrivals = [not_an_object, good].map(Arrival::handed);
    let stepped = dev.step(&arrivals, &[], 2_000)?;

    assert!(
        matches!(
            stepped.outcomes.as_slice(),
            [Outcome::Unreadable(_), Outcome::Accepted]
        ),
        "{:?}",
        stepped.outcomes
    );
    assert_eq!(dev.store().len(), 2);
    assert_eq!(state_of(&dev, "wi-1").as_deref(), Some("leased"));
    assert_eq!(state_of(&dev, "wi-good").as_deref(), Some("leased"));
    let _: Option<&Held<Value>> = dev.store().get("odd-1");
    assert!(dev.store().get("odd-1").is_none());
    Ok(())
}
