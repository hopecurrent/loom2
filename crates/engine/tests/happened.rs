//! What a step says happened, for a host to tell as events (decision
//! 0025): each move with its record, the states it left and entered, and
//! its reason; the record each command started is for; and each record let
//! go.

use std::error::Error;
use std::time::Duration;

use serde_json::{Value, json};
use stol_core::{Exited, Expr};
use stol_engine::construct::Stol;
use stol_engine::define::Weave;
use stol_engine::{Arrival, Ended, Engine, Gone, MemoryStore, Moved, Reason, Started, Verb};

type TestResult = Result<(), Box<dyn Error>>;

/// A change is checked when it is green and parked when it is not. A parked
/// change comes back after a minute. `./check` runs in `checking`: on a
/// pass the change lands, on a failure it is parked, and a pass that is
/// not `big` has no way out at all, so its change is let go.
#[rustfmt::skip]
fn changes() -> Weave {
    Weave::new()
        .start("posted")
        .state("posted")
            .when(Expr::field("green")).go("checking")
            .otherwise("parked")
        .state("parked")
            .after(Duration::from_secs(60)).go("posted")
        .state("checking")
            .run("./check")
            .completed("landed").when(Expr::field("big"))
            .failed("parked")
        .state("landed")
        .into()
}

fn engine() -> Result<Engine<Value, MemoryStore<Value>>, String> {
    let mut parts = changes()
        .parts("changes")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://changes.test".to_string();
    let stol = Stol::new(parts).map_err(|errors| format!("{errors:?}"))?;
    Ok(Engine::new(stol, MemoryStore::new()))
}

fn moved(id: &str, from: &str, to: &str, reason: Reason) -> Moved {
    Moved {
        id: id.to_string(),
        from: from.to_string(),
        to: to.to_string(),
        reason,
        event: None,
        record: Default::default(),
    }
}

fn ended(number: u64, exited: Exited) -> Ended {
    Ended {
        number,
        exited,
        printed: Vec::new(),
        ending: stol_engine::step::Ending::default(),
    }
}

/// Decision 0025, "A reason is one of", and decision 0044: the eleven
/// reasons are written on the wire exactly as the decisions name them, and
/// read back.
#[test]
fn decision_0025_reasons_are_written_as_named() -> TestResult {
    let reasons = [
        Reason::Posted,
        Reason::Refused,
        Reason::Completed,
        Reason::Failed,
        Reason::TimedOut,
        Reason::When,
        Reason::Otherwise,
        Reason::After,
        Reason::Gone,
        Reason::Patched,
        Reason::Deleted,
    ];
    let written = serde_json::to_value(reasons)?;

    assert_eq!(
        written,
        json!([
            "Posted",
            "Refused",
            "Completed",
            "Failed",
            "TimedOut",
            "When",
            "Otherwise",
            "After",
            "Gone",
            "Patched",
            "Deleted"
        ])
    );
    assert_eq!(serde_json::from_value::<Vec<Reason>>(written)?, reasons);
    Ok(())
}

/// Decision 0025, point 6 and "A reason is one of": a step says every move
/// it made, in order, each with the record's ID, the state it left, the
/// state it entered and why: an arrival's move by `when` and by
/// `otherwise`, then a move after a command that passed (`completed` in
/// weavecode, `Completed`) and one that failed, then a timeout's (`After`).
/// Being placed is not a move.
#[test]
fn decision_0025_step_says_each_move_in_order_with_its_reason() -> TestResult {
    let mut engine = engine()?;

    let placed = engine.step(
        &[
            Arrival::handed(json!({ "green": true, "big": true })),
            Arrival::handed(json!({ "green": false })),
            Arrival::handed(json!({ "green": true })),
        ],
        &[],
        0,
    )?;
    assert_eq!(
        placed.moved,
        [
            moved("1", "posted", "checking", Reason::When),
            moved("2", "posted", "parked", Reason::Otherwise),
            moved("3", "posted", "checking", Reason::When),
        ]
    );

    let numbers: Vec<(u64, &str)> = placed
        .started
        .iter()
        .map(|started| (started.number, started.id.as_str()))
        .collect();
    assert_eq!(numbers, [(1, "1"), (2, "3")]);
    let later = engine.step(
        &[],
        &[ended(2, Exited::Failed), ended(1, Exited::Completed)],
        60_000,
    )?;
    assert_eq!(
        later.moved,
        [
            moved("3", "checking", "parked", Reason::Failed),
            moved("1", "checking", "landed", Reason::Completed),
            moved("2", "parked", "posted", Reason::After),
        ]
    );
    assert!(later.gone.is_empty());
    Ok(())
}

/// Decision 0025: a step that moves nothing says no move, and a record
/// that stays is not said to have moved.
#[test]
fn decision_0025_a_step_that_moves_nothing_says_no_move() -> TestResult {
    let mut engine = engine()?;
    engine.step(&[Arrival::handed(json!({ "green": false }))], &[], 0)?;

    let waiting = engine.step(&[], &[], 59_999)?;

    assert!(waiting.moved.is_empty());
    Ok(())
}

/// Decision 0025: each command a step starts says the ID of the record it
/// is for, so its events can name the record. What the command is handed
/// is the record as before, and its ending is still told by its number.
#[test]
fn decision_0025_a_started_command_names_its_record() -> TestResult {
    let mut engine = engine()?;

    let placed = engine.step(
        &[
            Arrival::handed(json!({ "green": false })),
            Arrival::handed(json!({ "green": true, "big": true })),
        ],
        &[],
        0,
    )?;

    assert_eq!(
        placed.started,
        [Started {
            number: 1,
            id: "2".to_string(),
            state: "checking".to_string(),
            verb: Verb::Run,
            line: "./check".into(),
            record: json!({ "green": true, "big": true }),
        }]
    );
    let landed = engine.step(&[], &[ended(1, Exited::Completed)], 10)?;
    assert_eq!(
        landed.moved,
        [moved("2", "checking", "landed", Reason::Completed)]
    );
    Ok(())
}

/// Decision 0025 and `STOL-gone`: a record let go is said with its ID and
/// the state it left, and is not said to have moved.
#[test]
fn decision_0025_a_record_let_go_says_its_id_and_the_state_it_left() -> TestResult {
    let mut engine = engine()?;
    engine.step(&[Arrival::handed(json!({ "green": true }))], &[], 0)?;

    let stepped = engine.step(&[], &[ended(1, Exited::Completed)], 10)?;

    assert_eq!(
        stepped.gone,
        [Gone {
            id: "1".to_string(),
            from: "checking".to_string(),
            reason: Reason::Gone,
            record: Default::default(),
        }]
    );
    assert!(stepped.moved.is_empty());
    Ok(())
}
