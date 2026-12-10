//! **`LOOM-entry`.** An arriving record is held as a record of its own and
//! placed in the state it is sent to. The definition names its start, and a
//! record sent to no state is placed at the start, whatever its type
//! (`LOOM-start`).
//! What its sender wrote as its state is not read: the state a record is
//! in is kept beside it (decision 0025, point 8), and a `state` in the record
//! is a field like any other. Nothing is copied from one record to another.
//!
//! These tests place records on a dev loom written here, directly with
//! `loom_engine::place` where the state a record is placed in has to be
//! seen, and through `Engine::step` where what the step then does with it is
//! the point: a step places what arrived and tries it in the same step.

use std::error::Error;
use std::time::Duration;

use loom_core::Expr;
use loom_engine::construct::{Loom, LoomParts};
use loom_engine::define::Definition;
use loom_engine::failure::FailureKind;
use loom_engine::{Arrival, Engine, Held, MemoryStore, Outcome, place, step_record};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

type Dev = Engine<Value, MemoryStore<Value>>;

/// The dev loom: a record sent to no state is placed at its start,
/// `queued`, and leased from there for thirty minutes; a result returned
/// green is the candidate, or else is refused. Every time in this file is
/// well inside a lease.
#[rustfmt::skip]
fn dev_loom() -> Result<Loom<Value>, Box<dyn Error>> {
    let mut parts: LoomParts<Value> = Definition::new()
        .start("queued")
        .state("queued")
            .go("leased")
        .state("leased")
            .after(Duration::from_secs(30 * 60)).go("queued")
        .state("returned")
            .when(Expr::field("green")).go("candidate")
            .otherwise("refused")
        .parts("dev")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.id = "dev::entry-test".to_string();
    parts.manifest.endpoint = "http://dev.test".to_string();
    Ok(Loom::new(parts).map_err(|errors| format!("{errors:?}"))?)
}

/// The record `arrival` is, placed in the state it is sent to, or at the
/// start of `loom`, and held under `1`, as a store would hold it under the
/// ID it handed out.
fn placed(loom: &Loom<Value>, arrival: &Arrival, now: u64) -> Result<Held<Value>, Box<dyn Error>> {
    let state = arrival.state.as_deref().unwrap_or(loom.start());
    Ok(Held::new("1", state, place(&arrival.record)?, now))
}

/// A work item called `id`, as a sender hands one to the dev loom.
fn work_item(id: &str) -> Value {
    json!({ "id": id, "state": "queued", "kind": "fix", "allowed_paths": ["src/"] })
}

/// The work item `wi-1` in `state`.
fn item(state: &str) -> Result<Value, serde_json::Error> {
    let mut item = work_item("wi-1");
    item["state"] = json!(state);
    Ok(item)
}

/// The dev loom holding `wi-1`, leased, under the ID `1`: the first step
/// claimed it.
fn leased() -> Result<Dev, Box<dyn Error>> {
    let mut dev = Engine::new(dev_loom()?, MemoryStore::new());
    dev.step(&[Arrival::handed(item("queued")?)], &[], 1_000)?;
    assert_eq!(state_of(&dev, "1").as_deref(), Some("leased"));
    Ok(dev)
}

/// What the runner sends back for the lease of `wi-1`: the whole of its
/// result, and a state of its own, which no loom reads.
fn work_result() -> Value {
    json!({
        "id": "wi-1",
        "state": "done",
        "green": true,
        "changed_files": ["src/login.rs"],
    })
}

/// What the ci loom sends about the candidate the work-result of `wi-1`
/// became: a record whose state is `state`.
fn ci_reply(state: &str) -> Value {
    json!({ "id": "wi-1", "state": state })
}

fn state_of(dev: &Dev, id: &str) -> Option<String> {
    let held = dev.store().get(id)?;
    Some(held.state.clone())
}

/// **`LOOM-entry`.** A `work-result` sent to `returned` is placed there
/// as a record of its own: its fields are the ones it
/// was sent with, the state the runner wrote among them, which is not
/// read: the state it is in is kept beside it.
#[test]
fn looms_entry_work_result_from_the_runner_is_its_own_record_in_returned() -> TestResult {
    let loom = dev_loom()?;
    let result = Arrival::sent(work_result(), "returned");

    let placed = placed(&loom, &result, 2_500)?;

    assert_eq!(placed.record(), &work_result());
    assert_eq!(placed.state, "returned");
    // Being placed is entering.
    assert_eq!(placed.since, 2_500);
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-ladder`.** The result placed in `returned`
/// takes its own way out, by the condition on its own fields: it
/// becomes the `candidate`, and is still held under the same ID.
#[test]
fn looms_entry_returned_work_result_takes_its_own_way_out() -> TestResult {
    let loom = dev_loom()?;
    let result = Arrival::sent(work_result(), "returned");
    let placed = placed(&loom, &result, 2_500)?;

    let stepped = step_record(&loom.defined(), placed, 3_000)?;

    assert!(stepped.moved);
    assert_eq!(stepped.held.state, "candidate");
    assert_eq!(stepped.held.id(), "1");
    assert_eq!(stepped.held.since, 3_000);
    Ok(())
}

/// **`LOOM-entry`.** A record is placed where it is sent, whatever state its
/// sender wrote: a work item sent as `done` to no state is placed at the
/// start, `queued`.
#[test]
fn looms_entry_record_is_placed_where_it_is_sent_whatever_its_sender_wrote() -> TestResult {
    let loom = dev_loom()?;
    let mut sent = work_item("wi-new");
    sent["state"] = json!("done");
    let arriving = Arrival::handed(sent);
    let placed = placed(&loom, &arriving, 1_500)?;
    assert_eq!(placed.state, "queued");
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-start`.** A record sent to no state is
/// placed at the start, the dev definition's `queued`, whatever it carries,
/// and refused for nothing (decision 0020, point 8): here a work result, an
/// admission and a work item.
#[test]
fn looms_start_record_sent_to_no_state_is_placed_at_the_start_whatever_it_carries() -> TestResult {
    let loom = dev_loom()?;
    assert_eq!(loom.start(), "queued");
    let arrivals = [
        Arrival::handed(work_result()),
        Arrival::handed(item("queued")?),
        Arrival::handed(ci_reply("admission")),
    ];
    for arrival in &arrivals {
        let placed = placed(&loom, arrival, 3_000)?;
        assert_eq!(placed.state, "queued", "{arrival:?}");
    }

    let mut dev = leased()?;
    let stepped = dev.step(&arrivals[..2], &[], 3_000)?;

    assert_eq!(
        stepped.outcomes,
        [
            Outcome::Accepted("2".to_string()),
            Outcome::Accepted("3".to_string())
        ]
    );
    assert_eq!(dev.store().len(), 3);
    Ok(())
}

/// **`LOOM-entry`.** A record sent with no state at all is still a record:
/// the loom gives it the only state it will have.
#[test]
fn looms_entry_record_sent_with_no_state_is_placed() -> TestResult {
    let loom = dev_loom()?;
    let arriving = Arrival::handed(
        json!({ "id": "wi-bare", "kind": "fix", "red_tests": [], "allowed_paths": [] }),
    );

    let placed = placed(&loom, &arriving, 1_500)?;

    assert_eq!(placed.state, "queued");
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-weave-reverify`.** A record the loom cannot
/// read is not placed: one that is not an object. It is an input failure.
/// In a step it is replied to as unreadable and left out,
/// and does not cost the step the record beside it.
#[test]
fn looms_entry_unreadable_record_is_not_placed() -> TestResult {
    let mut dev = leased()?;
    let not_an_object = json!(7);
    let Err(error) = place::<Value>(&not_an_object) else {
        return Err("a record that is not an object was read".into());
    };
    assert_eq!(error.kind(), FailureKind::Input);
    assert!(
        error
            .to_string()
            .starts_with("the record is not one this loom can read: "),
        "{error}"
    );

    let good = work_item("wi-good");
    let arrivals = [not_an_object, good].map(Arrival::handed);
    let stepped = dev.step(&arrivals, &[], 2_000)?;

    assert!(
        matches!(
            stepped.outcomes.as_slice(),
            [Outcome::Unreadable(_), Outcome::Accepted(_)]
        ),
        "{:?}",
        stepped.outcomes
    );
    assert_eq!(dev.store().len(), 2);
    assert_eq!(state_of(&dev, "1").as_deref(), Some("leased"));
    assert_eq!(state_of(&dev, "2").as_deref(), Some("leased"));
    Ok(())
}
