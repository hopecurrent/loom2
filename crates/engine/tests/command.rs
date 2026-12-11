//! **`LOOM-verb`.** A state carries at most one command, with its verb and
//! its line. No builder word writes one yet: most of these tests build a
//! loom's parts by hand, and push the command onto them; one reads them from
//! the JSON form.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use stoe_core::{Exited, Expr, Guard, Op, Times, Transition, all};
use stoe_engine::construct::{ConstructionError, Loom, LoomParts, Timeout};
use stoe_engine::define::Definition;
use stoe_engine::failure::FailureKind;
use stoe_engine::{
    Arrival, Command, Ended, Engine, Gone, Held, MemoryStore, Started, Store, Verb, serve,
    step_record,
};

/// A record is queued, and goes at once to `checking`, which has no way out
/// of its own: the tests give it its command and its ways out by hand.
#[rustfmt::skip]
fn checks() -> Definition {
    Definition::new()
        .start("queued")
        .state("queued")
            .go("checking")
        .state("checking")
        .state("landing")
        .into()
}

/// The parts [`checks`] makes, with an endpoint so they build.
fn parts() -> Result<LoomParts<Value>, String> {
    let mut parts: LoomParts<Value> = checks()
        .parts("checks")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://checks.test".to_string();
    Ok(parts)
}

/// The command `line`, run with `verb` in `state`.
fn command(state: &str, verb: Verb, line: &str) -> Command {
    Command {
        state: state.to_string(),
        verb,
        line: line.into(),
    }
}

/// A way out of `from` to `to` after the state's command ended as `exited`.
fn after(exited: Exited, from: &str, to: &str) -> Transition<Value> {
    Transition {
        from: from.to_string(),
        event: format!("{from}->{to}"),
        guard: None,
        to: to.to_string(),
        exited: Some(exited),
        timeout: false,
    }
}

/// **`LOOM-verb`** / **`LOOM-construct`.** Parts that give one state a
/// command build, and the loom says which state has it: `checking` has the
/// command it was given, and `queued` has none.
#[test]
fn looms_verb_a_state_given_one_command_builds() -> Result<(), String> {
    let mut parts = parts()?;
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));
    parts
        .table
        .push(after(Exited::Completed, "checking", "landing"));
    let loom = Loom::new(parts).map_err(|errors| format!("{errors:?}"))?;

    assert_eq!(
        loom.command("checking"),
        Some(&command("checking", Verb::Run, "./check"))
    );
    assert_eq!(loom.command("queued"), None);
    assert_eq!(loom.commands(), [command("checking", Verb::Run, "./check")]);
    assert_eq!(loom.defined().commands, loom.commands());
    Ok(())
}

/// **`LOOM-construct`** / **`LOOM-exit`.** A definition read from JSON
/// whose `checking` runs `./check` builds a loom with that one command, a
/// completed row to `landing`, a failed row to `queued`, and a timeout.
#[test]
fn looms_construct_the_json_form_builds_a_command_and_its_ways_out() -> Result<(), String> {
    let definition = Definition::from_json(
        r#"{
          "weavecode": 1,
          "start": "checking",
          "state": {
            "checking": {
              "run": "./check",
              "move": [
                { "completed": "landing" },
                { "failed": "queued" },
                { "after": "30m", "go": "queued" }
              ]
            }
          }
        }"#,
    )
    .map_err(|error| error.to_string())?;
    let mut parts: LoomParts<Value> = definition
        .parts("checks")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://checks.test".to_string();
    let loom = Loom::new(parts).map_err(|errors| format!("{errors:?}"))?;

    assert_eq!(loom.commands(), [command("checking", Verb::Run, "./check")]);
    let rows: Vec<_> = loom
        .defined()
        .table
        .iter()
        .map(|row| (row.to.as_str(), row.exited, row.guard.is_some()))
        .collect();
    assert_eq!(
        rows,
        [
            ("landing", Some(Exited::Completed), false),
            ("queued", Some(Exited::Failed), false),
            ("queued", None, true),
        ]
    );
    let timeout = Timeout {
        state: "checking".to_string(),
        after: 1_800_000,
    };
    assert_eq!(loom.defined().timeouts, [timeout]);
    Ok(())
}

/// The faults building `parts` reports, or none when it builds.
fn faults(parts: LoomParts<Value>) -> Vec<ConstructionError> {
    Loom::new(parts).err().unwrap_or_default()
}

/// **`LOOM-verb`** / **`LOOM-construct`.** A state given two commands is
/// refused, once, however many it is given: two commands are two states.
#[test]
fn looms_verb_a_state_given_two_commands_is_refused() -> Result<(), String> {
    let mut parts = parts()?;
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));
    parts
        .commands
        .push(command("checking", Verb::Query, "./lint"));
    parts
        .commands
        .push(command("checking", Verb::Take, "./fix"));

    let faults = faults(parts);

    assert_eq!(
        faults,
        [ConstructionError::TwoCommands {
            state: "checking".to_string()
        }]
    );
    assert!(
        faults[0]
            .to_string()
            .contains("\"checking\" has more than one command")
    );
    Ok(())
}

/// **`LOOM-verb`** / **`LOOM-construct`.** A way out after a pass, out of a
/// state with no command, is refused: there is nothing for it to be after.
#[test]
fn looms_verb_a_way_out_after_no_command_is_refused() -> Result<(), String> {
    let mut parts = parts()?;
    let row = parts.table.len();
    parts
        .table
        .push(after(Exited::Completed, "checking", "landing"));

    let faults = faults(parts);

    assert_eq!(
        faults,
        [ConstructionError::NoCommand {
            row,
            state: "checking".to_string(),
            to: "landing".to_string(),
        }]
    );
    assert!(
        faults[0]
            .to_string()
            .contains("a way out to \"landing\" is after a command, and the state has none")
    );
    Ok(())
}

/// **`LOOM-verb`** / **`LOOM-construct`.** Every fault is reported, in order:
/// the table's own, then each state given two commands in the order first
/// named, then each way out after no command in row order.
#[test]
fn looms_construct_command_faults_follow_the_table_faults() -> Result<(), String> {
    let mut parts = parts()?;
    let failed = parts.table.len();
    parts.table.push(after(Exited::Failed, "queued", "landing"));
    parts.table.push(Transition {
        event: String::new(),
        ..after(Exited::Completed, "landing", "queued")
    });
    let unnamed = parts.table.len() - 1;
    parts.commands.push(command("landing", Verb::Run, "./land"));
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));
    parts.commands.push(command("landing", Verb::Run, "./land"));
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));

    assert_eq!(
        faults(parts),
        [
            ConstructionError::EmptyField {
                row: unnamed,
                field: "event",
            },
            ConstructionError::TwoCommands {
                state: "landing".to_string()
            },
            ConstructionError::TwoCommands {
                state: "checking".to_string()
            },
            ConstructionError::NoCommand {
                row: failed,
                state: "queued".to_string(),
                to: "landing".to_string(),
            },
        ]
    );
    Ok(())
}

/// [`checks`], built, with `./check` run in `checking`: when it passes the
/// record goes to `landing`, and when it fails back to `queued`.
fn commanded() -> Result<Loom<Value>, String> {
    let mut parts = parts()?;
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));
    parts
        .table
        .push(after(Exited::Completed, "checking", "landing"));
    parts
        .table
        .push(after(Exited::Failed, "checking", "queued"));
    Loom::new(parts).map_err(|errors| format!("{errors:?}"))
}

/// **`LOOM-verb`** / **`LOOM-effects`.** A record that moves into a state
/// with a command starts it: the step says which command, with its verb and
/// line, and hands the record as it stands there. Nothing is run. A
/// record's step has no store, so the command has no number yet: it is 0,
/// and the record holds none (`LOOM-exit`).
#[test]
fn looms_verb_a_record_moved_into_a_state_with_a_command_starts_it() -> Result<(), String> {
    let loom = commanded()?;
    let queued = Held::new("w1", "queued", json!({ "sha": "abc" }), 5);

    let step = step_record(&loom.defined(), queued, 10).map_err(|error| error.to_string())?;

    assert!(step.moved);
    assert_eq!(
        step.started,
        Some(Started {
            number: 0,
            id: "w1".to_string(),
            state: "checking".to_string(),
            verb: Verb::Run,
            line: "./check".into(),
            record: json!({ "sha": "abc" }),
        })
    );
    assert_eq!(step.held.command, None);
    Ok(())
}

/// **`LOOM-verb`.** A command is handed the record without the state it is
/// in: the state is beside it, in [`Started::state`]. A `state` field its
/// sender wrote is its own, and is handed as it was sent (decision 0025,
/// point 8).
#[test]
fn decision_0025_a_command_is_handed_the_record_without_its_state() -> Result<(), String> {
    let loom = commanded()?;
    let sent = json!({ "state": "mine", "sha": "abc" });
    let queued = Held::new("w1", "queued", sent.clone(), 5);

    let step = step_record(&loom.defined(), queued, 10).map_err(|error| error.to_string())?;

    let started = step.started.ok_or("no command started")?;
    assert_eq!(started.state, "checking");
    assert_eq!(started.record, sent);
    Ok(())
}

/// **`LOOM-verb`.** A record that moves into a state with no command starts
/// nothing, and a record that does not move, in a state with a command,
/// starts nothing again.
#[test]
fn looms_verb_a_record_moved_into_a_state_with_no_command_starts_nothing() -> Result<(), String> {
    let plain: Loom<Value> = Loom::new(parts()?).map_err(|errors| format!("{errors:?}"))?;
    let loom = commanded()?;
    let queued = Held::new("w1", "queued", json!({}), 5);
    let checking = Held::new("w2", "checking", json!({}), 5);

    let moved = step_record(&plain.defined(), queued, 10).map_err(|e| e.to_string())?;
    let waits = step_record(&loom.defined(), checking, 10).map_err(|e| e.to_string())?;

    assert!(moved.moved);
    assert_eq!(moved.started, None);
    assert!(!waits.moved);
    assert_eq!(waits.started, None);
    Ok(())
}

/// A record that cannot be written as JSON: its `Serialize` always fails.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Unprintable {}

impl Serialize for Unprintable {
    fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("unwritable"))
    }
}

/// **`LOOM-verb`.** A record that enters a state with a command, and cannot
/// be written as JSON to be handed to it, is an error naming the record:
/// nothing of the step is returned.
#[test]
fn looms_verb_a_record_that_cannot_be_handed_to_its_command_is_an_error() -> Result<(), String> {
    let mut parts: LoomParts<Unprintable> = checks()
        .parts("checks")
        .map_err(|errors| format!("{errors:?}"))?;
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));
    let queued = Held::new("w1", "queued", Unprintable {}, 5);

    let Err(error) = step_record(&parts.defined(), queued, 10) else {
        return Err("a record that cannot be written started its command".to_string());
    };

    assert_eq!(error.record, "w1");
    Ok(())
}

/// An engine for `loom`, its records in memory.
fn engine(loom: Loom<Value>) -> Engine<Value, MemoryStore<Value>> {
    Engine::new(loom, MemoryStore::new())
}

/// `parts`, built: a posted change is placed at the start, `queued`.
fn built(parts: LoomParts<Value>) -> Result<Loom<Value>, String> {
    Loom::new(parts).map_err(|errors| format!("{errors:?}"))
}

/// A change posted, with one field of its own. The store hands out the ID
/// it is held under: `1` for the first, `2` for the next.
fn change() -> Arrival {
    Arrival::handed(json!({ "sha": "abc" }))
}

/// **`LOOM-verb`** / **`LOOM-effects`** / **`LOOM-exit`.** `step` returns
/// the command a record started by moving into a state with one, for the
/// host to start, with a number the store handed out and the record keeps.
/// It is not a record: nothing of it is kept but its number.
#[test]
fn looms_verb_step_returns_the_command_a_move_started() -> Result<(), String> {
    let mut parts = parts()?;
    parts
        .commands
        .push(command("checking", Verb::Take, "./check"));
    let mut engine = engine(built(parts)?);

    let stepped = engine
        .step(&[change()], &[], 10)
        .map_err(|error| error.to_string())?;

    assert_eq!(
        stepped.started,
        [Started {
            number: 1,
            id: "1".to_string(),
            state: "checking".to_string(),
            verb: Verb::Take,
            line: "./check".into(),
            record: json!({ "sha": "abc" }),
        }]
    );
    assert_eq!(engine.store().len(), 1);
    let held = engine.store().get("1").ok_or("1 is not held")?;
    assert_eq!(held.command, Some(1));
    Ok(())
}

/// **`LOOM-verb`.** A record that moves into a state with no command starts
/// nothing.
#[test]
fn looms_verb_step_starts_nothing_for_a_state_with_no_command() -> Result<(), String> {
    let mut engine = engine(built(parts()?)?);

    let stepped = engine
        .step(&[change()], &[], 10)
        .map_err(|error| error.to_string())?;

    assert!(stepped.started.is_empty());
    Ok(())
}

/// **`LOOM-verb`** / **`LOOM-effects`.** Being placed is entering: a record
/// placed in an entry state with a command starts it, and when that command
/// passes and the record moves into another state with a command, starts
/// that too. `queued` leaves only by its command, as a state with a command
/// does (`LOOM-exit`); its `query` passed and printed one JSON object, as a
/// `query` that passed does (`LOOM-query`).
#[test]
fn looms_verb_a_record_placed_in_an_entry_state_with_a_command_starts_it() -> Result<(), String> {
    let mut parts = parts()?;
    for row in &mut parts.table {
        row.exited = Some(Exited::Completed);
    }
    parts.commands.push(command("queued", Verb::Query, "./ask"));
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));
    let mut engine = engine(built(parts)?);

    let placed = engine
        .step(&[change()], &[], 10)
        .map_err(|error| error.to_string())?;
    let moved = engine
        .step(&[], &[printing(1, Exited::Completed, "{}")], 20)
        .map_err(|error| error.to_string())?;

    assert_eq!(
        placed.started,
        [Started {
            number: 1,
            id: "1".to_string(),
            state: "queued".to_string(),
            verb: Verb::Query,
            line: "./ask".into(),
            record: json!({ "sha": "abc" }),
        }]
    );
    assert_eq!(
        moved.started,
        [Started {
            number: 2,
            id: "1".to_string(),
            state: "checking".to_string(),
            verb: Verb::Run,
            line: "./check".into(),
            record: json!({ "sha": "abc" }),
        }]
    );
    Ok(())
}

/// **`LOOM-verb`.** A record the timer moves into a state with a command
/// starts it, as a record moved by its arrival does.
#[test]
fn looms_verb_a_record_the_timer_moves_starts_its_command() -> Result<(), String> {
    let mut parts = parts()?;
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));
    let mut store = MemoryStore::new();
    let id = store.insert("queued", json!({}), 5);
    let mut engine = Engine::new(built(parts)?, store);

    let stepped = engine
        .step(&[], &[], 10)
        .map_err(|error| error.to_string())?;

    assert_eq!(numbers(&stepped.started), [1]);
    let held = engine.store().get(&id).ok_or("the record is not held")?;
    assert_eq!(held.command, Some(1));
    Ok(())
}

/// The numbers of the commands `started`, in order.
fn numbers(started: &[Started]) -> Vec<u64> {
    started.iter().map(|started| started.number).collect()
}

/// An engine for [`commanded`], with a change `1` posted at 10: it is in
/// `checking`, with `./check` started as command 1.
fn checking() -> Result<Engine<Value, MemoryStore<Value>>, String> {
    let mut parts = parts()?;
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));
    parts
        .table
        .push(after(Exited::Completed, "checking", "landing"));
    parts
        .table
        .push(after(Exited::Failed, "checking", "queued"));
    let mut engine = engine(built(parts)?);
    engine
        .step(&[change()], &[], 10)
        .map_err(|error| error.to_string())?;
    Ok(engine)
}

/// What the host says of command `number`: it ended as `exited`.
fn ended(number: u64, exited: Exited) -> Ended {
    Ended {
        number,
        exited,
        printed: Vec::new(),
        ending: stoe_engine::step::Ending::default(),
    }
}

/// Where `1` is held: the state it is in, kept beside it, its fields as
/// they stand, and since when.
fn where_is(engine: &Engine<Value, MemoryStore<Value>>) -> Option<(String, Value, u64)> {
    let held = engine.store().get("1")?;
    Some((held.state.clone(), held.record().clone(), held.since))
}

/// `state`, `record` and `since`, as [`where_is`] gives them.
fn at(state: &str, record: Value, since: u64) -> Option<(String, Value, u64)> {
    Some((state.to_string(), record, since))
}

/// **`LOOM-exit`** / **`LOOM-verb`.** A `run` command that passed takes the
/// record by the way out written for a pass, and one that failed by the way
/// out written for a failure. With `run` the record's fields are as they
/// were.
#[test]
fn looms_exit_a_run_command_moves_its_record_by_how_it_ended() -> Result<(), String> {
    let mut passed = checking()?;
    let mut failed = checking()?;

    passed
        .step(&[], &[ended(1, Exited::Completed)], 20)
        .map_err(|error| error.to_string())?;
    failed
        .step(&[], &[ended(1, Exited::Failed)], 20)
        .map_err(|error| error.to_string())?;

    assert_eq!(
        where_is(&passed),
        at("landing", json!({ "sha": "abc" }), 20)
    );
    assert_eq!(where_is(&failed), at("queued", json!({ "sha": "abc" }), 20));
    Ok(())
}

/// **`LOOM-exit`.** An ending counts only for the stay that started the
/// command: once the record has left by its way out `after` the ending and
/// come back, it holds a new number, the ending of the first command is
/// shown to nothing, and the record waits for its new one.
#[test]
fn looms_exit_an_exit_for_an_earlier_stay_changes_nothing() -> Result<(), String> {
    let mut engine = checking()?;
    engine
        .step(&[], &[ended(1, Exited::Failed)], 20)
        .map_err(|error| error.to_string())?;
    let again = engine
        .step(&[], &[], 30)
        .map_err(|error| error.to_string())?;
    assert_eq!(numbers(&again.started), [2]);

    let late = engine
        .step(&[], &[ended(1, Exited::Completed)], 40)
        .map_err(|error| error.to_string())?;

    assert!(late.started.is_empty());
    assert_eq!(
        where_is(&engine),
        at("checking", json!({ "sha": "abc" }), 30)
    );
    Ok(())
}

/// **`LOOM-exit`.** An ending whose number no held record has is shown to
/// nothing and changes nothing.
#[test]
fn looms_exit_an_exit_for_a_record_not_held_changes_nothing() -> Result<(), String> {
    let mut engine = checking()?;

    let stepped = engine
        .step(&[], &[ended(99, Exited::Completed)], 20)
        .map_err(|error| error.to_string())?;

    assert!(stepped.started.is_empty());
    assert_eq!(
        where_is(&engine),
        at("checking", json!({ "sha": "abc" }), 10)
    );
    assert_eq!(engine.store().len(), 1);
    Ok(())
}

/// **`LOOM-exit`.** The same exit told twice moves the record once: after
/// the first it has left the stay the command was for.
#[test]
fn looms_exit_the_same_exit_twice_moves_the_record_once() -> Result<(), String> {
    let mut engine = checking()?;
    let passed = ended(1, Exited::Completed);

    let twice = engine
        .step(&[], &[passed.clone(), passed.clone()], 20)
        .map_err(|error| error.to_string())?;
    let once = where_is(&engine);
    let again = engine
        .step(&[], &[passed], 30)
        .map_err(|error| error.to_string())?;

    assert_eq!(once, at("landing", json!({ "sha": "abc" }), 20));
    assert_eq!(where_is(&engine), once);
    assert!(twice.started.is_empty() && again.started.is_empty());
    Ok(())
}

/// An engine for [`checks`] with `./check` run in `checking` and `rows`
/// after it, and a change `1` posted at 10: it is in `checking`, with
/// `./check` started as command 1.
fn checking_by(rows: Vec<Transition<Value>>) -> Result<Engine<Value, MemoryStore<Value>>, String> {
    let mut engine = engine(built(checked_by(rows)?)?);
    engine
        .step(&[change()], &[], 10)
        .map_err(|error| error.to_string())?;
    Ok(engine)
}

/// The change `1`, gone from `checking`.
fn gone_from_checking() -> Gone {
    Gone {
        id: "1".to_string(),
        from: "checking".to_string(),
    }
}

/// `1` is gone from `engine`: it is not held, by its ID or its command's
/// number, `held` does not serve it, and nothing is due for it.
fn is_gone(engine: &Engine<Value, MemoryStore<Value>>) -> Result<(), String> {
    let store = engine.store();
    let (Ok(commanded), Ok(due)) = (store.commanded(1), store.due(u64::MAX));
    assert!(store.get("1").is_none());
    assert!(commanded.is_none());
    assert!(due.is_empty());
    assert!(store.is_empty());
    let shown = serve::held(engine).map_err(|error| error.to_string())?;
    assert!(shown.is_empty(), "{shown:?}");
    Ok(())
}

/// **`LOOM-gone`.** A `run` command with only a completed way out written: on
/// a failure the record has nowhere to go. It is not held, nothing goes out
/// for it, and the step names it and the state it left (decision 0025).
#[test]
fn looms_gone_a_failure_with_only_a_completed_way_out_lets_the_record_go() -> Result<(), String> {
    let mut engine = checking_by(vec![after(Exited::Completed, "checking", "landing")])?;

    let stepped = engine
        .step(&[], &[ended(1, Exited::Failed)], 20)
        .map_err(|error| error.to_string())?;

    assert!(stepped.started.is_empty());
    assert_eq!(stepped.gone, [gone_from_checking()]);
    assert_eq!(stepped.wake, None);
    is_gone(&engine)
}

/// **`LOOM-gone`.** A `run` command with only a failed way out written: on
/// a pass the record is gone.
#[test]
fn looms_gone_a_pass_with_only_a_failed_way_out_lets_the_record_go() -> Result<(), String> {
    let mut engine = checking_by(vec![after(Exited::Failed, "checking", "queued")])?;

    let stepped = engine
        .step(&[], &[ended(1, Exited::Completed)], 20)
        .map_err(|error| error.to_string())?;

    assert!(stepped.started.is_empty());
    assert_eq!(stepped.gone, [gone_from_checking()]);
    is_gone(&engine)
}

/// **`LOOM-gone`.** A `run` command with neither way out written: the
/// record is gone however the command ended. Nothing is assumed in place
/// of the ways out not written.
#[test]
fn looms_gone_a_command_with_no_way_out_lets_the_record_go_either_way() -> Result<(), String> {
    for exited in [Exited::Completed, Exited::Failed] {
        let mut engine = checking_by(Vec::new())?;

        let stepped = engine
            .step(&[], &[ended(1, exited)], 20)
            .map_err(|error| error.to_string())?;

        assert!(stepped.started.is_empty());
        assert_eq!(stepped.gone, [gone_from_checking()], "{exited:?}");
        is_gone(&engine)?;
    }
    Ok(())
}

/// **`LOOM-gone`.** A completed way out is written, and its condition does not
/// hold: on a pass no way out is open, and the record is gone as when none
/// is written (R2).
#[test]
fn looms_gone_a_pass_whose_way_out_is_not_open_lets_the_record_go() -> Result<(), String> {
    let mut engine = checking_by(vec![
        when_green(after(Exited::Completed, "checking", "landing")),
        after(Exited::Failed, "checking", "queued"),
    ])?;

    let stepped = engine
        .step(&[], &[ended(1, Exited::Completed)], 20)
        .map_err(|error| error.to_string())?;

    assert_eq!(stepped.gone, [gone_from_checking()]);
    is_gone(&engine)
}

/// **`LOOM-gone`.** Only the record with nowhere to go is let go: the
/// record beside it is held as it was, and its command's ending still moves
/// it. The ending of the gone record's command, told again, is shown to
/// nothing.
#[test]
fn looms_gone_only_the_record_with_nowhere_to_go_is_gone() -> Result<(), String> {
    let rows = vec![after(Exited::Completed, "checking", "landing")];
    let mut engine = engine(built(checked_by(rows)?)?);
    engine
        .step(&[change(), change()], &[], 10)
        .map_err(|error| error.to_string())?;

    let stepped = engine
        .step(&[], &[ended(1, Exited::Failed)], 20)
        .map_err(|error| error.to_string())?;
    let again = engine
        .step(
            &[],
            &[ended(1, Exited::Failed), ended(2, Exited::Completed)],
            30,
        )
        .map_err(|error| error.to_string())?;

    assert_eq!(stepped.gone, [gone_from_checking()]);
    assert!(again.gone.is_empty());
    assert!(engine.store().get("1").is_none());
    let c2 = engine.store().get("2").ok_or("2 is not held")?;
    assert_eq!(c2.state, "landing");
    Ok(())
}

/// **`LOOM-gone`.** A record in a state with no command and no way out is
/// held there: it has nowhere to go, but no command ended, so it is not
/// gone.
#[test]
fn looms_gone_a_record_in_a_state_with_no_command_and_no_way_out_is_held() -> Result<(), String> {
    let mut engine = engine(built(parts()?)?);

    let placed = engine
        .step(&[change()], &[], 10)
        .map_err(|error| error.to_string())?;
    let later = engine
        .step(&[], &[], 1_000_000)
        .map_err(|error| error.to_string())?;

    assert!(placed.gone.is_empty() && later.gone.is_empty());
    assert_eq!(
        where_is(&engine),
        at("checking", json!({ "sha": "abc" }), 10)
    );
    let shown = serve::held(&engine).map_err(|error| error.to_string())?;
    assert_eq!(shown.len(), 1);
    Ok(())
}

/// **`LOOM-exit`.** Two records entering states with commands in one step
/// get two numbers, each kept by its own record; the ending of one moves
/// that record and no other.
#[test]
fn looms_exit_two_records_starting_commands_in_one_step_get_two_numbers() -> Result<(), String> {
    let mut parts = parts()?;
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));
    parts
        .table
        .push(after(Exited::Completed, "checking", "landing"));
    let mut engine = engine(built(parts)?);

    let stepped = engine
        .step(&[change(), change()], &[], 10)
        .map_err(|error| error.to_string())?;

    assert_eq!(numbers(&stepped.started), [1, 2]);
    let command = |id: &str| engine.store().get(id).and_then(|held| held.command);
    assert_eq!((command("1"), command("2")), (Some(1), Some(2)));

    engine
        .step(&[], &[ended(2, Exited::Completed)], 20)
        .map_err(|error| error.to_string())?;

    let state = |id: &str| {
        let held = engine.store().get(id)?;
        Some((json!(held.state), held.command))
    };
    assert_eq!(state("1"), Some((json!("checking"), Some(1))));
    assert_eq!(state("2"), Some((json!("landing"), None)));
    Ok(())
}

/// **`LOOM-exit`.** A record that leaves its state and comes back within
/// the same millisecond holds a new number: the ending meant for its first
/// stay is shown to nothing, though the record is in the same state, entered
/// at the same time, and the ending of the new command moves it.
#[test]
fn looms_exit_a_record_back_in_the_same_millisecond_has_a_new_number() -> Result<(), String> {
    let mut engine = checking()?;
    engine
        .step(&[], &[ended(1, Exited::Failed)], 10)
        .map_err(|error| error.to_string())?;
    let back = engine
        .step(&[], &[], 10)
        .map_err(|error| error.to_string())?;
    assert_eq!(numbers(&back.started), [2]);
    let checking = at("checking", json!({ "sha": "abc" }), 10);
    assert_eq!(where_is(&engine), checking);

    let late = engine
        .step(&[], &[ended(1, Exited::Completed)], 10)
        .map_err(|error| error.to_string())?;

    assert!(late.started.is_empty());
    assert_eq!(where_is(&engine), checking);

    engine
        .step(&[], &[ended(2, Exited::Completed)], 10)
        .map_err(|error| error.to_string())?;
    assert_eq!(
        where_is(&engine),
        at("landing", json!({ "sha": "abc" }), 10)
    );
    Ok(())
}

/// `row`, with a guard that is open when the record's `green` is true.
fn when_green(row: Transition<Value>) -> Transition<Value> {
    Transition {
        guard: Some(Box::new(|record: &Value, _, _: &(), _| {
            (record["green"] != json!(true)).then(|| "not green".to_string())
        })),
        ..row
    }
}

/// [`parts`], with `./check` run in `checking` and `rows` after it.
fn checked_by(rows: Vec<Transition<Value>>) -> Result<LoomParts<Value>, String> {
    let mut parts = parts()?;
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));
    parts.table.extend(rows);
    Ok(parts)
}

/// **`LOOM-exit`** / **`LOOM-construct`.** A condition may stand beside
/// `completed` or `failed`: a guarded completed way out, then an unguarded one,
/// builds, as does the same for failed. A passed and a failed way out to the
/// same state, neither guarded, build too: they are after different
/// endings, and neither hides the other.
#[test]
fn looms_exit_a_guarded_way_out_after_a_command_then_an_unguarded_one_builds() -> Result<(), String>
{
    let parts = checked_by(vec![
        when_green(after(Exited::Completed, "checking", "landing")),
        after(Exited::Completed, "checking", "queued"),
        when_green(after(Exited::Failed, "checking", "landing")),
        after(Exited::Failed, "checking", "queued"),
    ])?;
    let same = checked_by(vec![
        after(Exited::Completed, "checking", "landing"),
        after(Exited::Failed, "checking", "landing"),
    ])?;

    assert_eq!(faults(parts), []);
    assert_eq!(faults(same), []);
    Ok(())
}

/// **`LOOM-exit`** / **`LOOM-construct`.** A completed way out written after a
/// passed one with no condition can never be taken, and is refused, and the
/// same for failed; the refusal names the state, the ending and the way out.
/// A guarded way out after the unguarded one is as dead as an unguarded one.
#[test]
fn looms_exit_a_way_out_after_an_unguarded_one_of_the_same_ending_is_refused() -> Result<(), String>
{
    let base = parts()?.table.len();
    let parts = checked_by(vec![
        after(Exited::Completed, "checking", "landing"),
        after(Exited::Failed, "checking", "queued"),
        after(Exited::Completed, "checking", "queued"),
        when_green(after(Exited::Failed, "checking", "landing")),
    ])?;

    let faults = faults(parts);

    assert_eq!(
        faults,
        [
            ConstructionError::DeadAfterCommand {
                row: base + 2,
                state: "checking".to_string(),
                exited: Exited::Completed,
                to: "queued".to_string(),
            },
            ConstructionError::DeadAfterCommand {
                row: base + 3,
                state: "checking".to_string(),
                exited: Exited::Failed,
                to: "landing".to_string(),
            },
        ]
    );
    assert_eq!(
        faults[0].to_string(),
        "state \"checking\": the completed way out to \"queued\" can never be taken: it is written after one with no condition"
    );
    assert!(
        faults[1]
            .to_string()
            .contains("state \"checking\": the failed way out to \"landing\"")
    );
    assert!(
        faults
            .iter()
            .all(|fault| fault.kind() == FailureKind::Construction)
    );
    Ok(())
}

/// **`LOOM-exit`** / **`LOOM-construct`.** A way out of a state with a
/// command that is not after it is refused, guarded or not: it could take
/// the record away before the command ends. The refusal names the state and
/// the way out.
#[test]
fn looms_exit_a_way_out_beside_a_command_is_refused() -> Result<(), String> {
    let base = parts()?.table.len();
    let parts = checked_by(vec![
        after(Exited::Completed, "checking", "landing"),
        Transition {
            exited: None,
            ..after(Exited::Completed, "checking", "queued")
        },
        Transition {
            exited: None,
            ..when_green(after(Exited::Completed, "checking", "landing"))
        },
    ])?;

    let faults = faults(parts);

    assert_eq!(
        faults,
        [
            ConstructionError::BesideCommand {
                row: base + 1,
                state: "checking".to_string(),
                to: "queued".to_string(),
            },
            ConstructionError::BesideCommand {
                row: base + 2,
                state: "checking".to_string(),
                to: "landing".to_string(),
            },
        ]
    );
    assert_eq!(
        faults[0].to_string(),
        "state \"checking\" has a command, and its way out to \"queued\" is not after it: only completed, failed and after may leave a state with a command"
    );
    assert!(
        faults
            .iter()
            .all(|fault| fault.kind() == FailureKind::Construction)
    );
    Ok(())
}

/// **`LOOM-exit`** / **`LOOM-timeout`** / **`LOOM-construct`.** `after` may
/// stand beside a command: a state with a command and a timeout builds,
/// whether its timeout is written as a definition writes one, a guarded way
/// out with no ending, or is in the parts' timeouts alone. A timeout's way
/// out is one way out: a second guarded one beside it is refused.
#[test]
fn looms_exit_a_state_with_a_command_and_a_timeout_builds() -> Result<(), String> {
    let timeout = Timeout {
        state: "checking".to_string(),
        after: 60_000,
    };
    let beside = || Transition {
        exited: None,
        ..when_green(after(Exited::Completed, "checking", "queued"))
    };
    let mut written = checked_by(vec![
        after(Exited::Completed, "checking", "landing"),
        beside(),
    ])?;
    written.timeouts.push(timeout.clone());
    let mut alone = checked_by(vec![after(Exited::Completed, "checking", "landing")])?;
    alone.timeouts.push(timeout.clone());
    let mut twice = checked_by(vec![beside(), beside()])?;
    let first = parts()?.table.len();
    twice.timeouts.push(timeout);

    assert_eq!(faults(written), []);
    assert_eq!(faults(alone), []);
    assert_eq!(
        faults(twice),
        [ConstructionError::BesideCommand {
            row: first,
            state: "checking".to_string(),
            to: "queued".to_string(),
        }]
    );
    Ok(())
}

/// An engine for [`checks`] with `./fix` taken in `checking`: when it
/// passes and the record it printed is green the record goes to `landing`,
/// and when it fails back to `queued`. A change `1` posted at 10 is in
/// `checking`, with `./fix` started as command 1.
fn taking() -> Result<Engine<Value, MemoryStore<Value>>, String> {
    let mut parts = checked_by(vec![
        when_green(after(Exited::Completed, "checking", "landing")),
        after(Exited::Failed, "checking", "queued"),
    ])?;
    parts.commands = vec![command("checking", Verb::Take, "./fix")];
    let mut engine = engine(built(parts)?);
    engine
        .step(&[change()], &[], 10)
        .map_err(|error| error.to_string())?;
    Ok(engine)
}

/// Command `number` ended as `exited`, having printed `printed`.
fn printing(number: u64, exited: Exited, printed: &str) -> Ended {
    Ended {
        printed: printed.as_bytes().to_vec(),
        ..ended(number, exited)
    }
}

/// **`LOOM-take`** / **`LOOM-exit`.** A `take` that passed replaces the
/// record with what it printed: the state it printed is not read, and the
/// record is in the state it was in, which is kept beside it: a command
/// cannot move a record by rewriting it (decision 0025, point 8). The
/// printed `state` is kept as a field like any other. The ways out are
/// tried with the new record, so a completed way out whose condition reads a
/// printed field opens.
#[test]
fn looms_take_a_take_that_completed_replaces_its_record() -> Result<(), String> {
    let mut engine = taking()?;
    let printed = r#"{ "state": "queued", "sha": "def", "green": true }"#;

    let stepped = engine
        .step(&[], &[printing(1, Exited::Completed, printed)], 20)
        .map_err(|error| error.to_string())?;

    assert!(stepped.started.is_empty());
    assert_eq!(
        where_is(&engine),
        at(
            "landing",
            json!({ "state": "queued", "sha": "def", "green": true }),
            20
        )
    );
    Ok(())
}

/// **`LOOM-take`** / **`LOOM-gone`.** A record a `take` replaced, and that
/// no way out takes, has nowhere to go: it is gone, and nothing of it is
/// kept, the record printed included.
#[test]
fn looms_take_a_replaced_record_no_way_out_takes_is_gone() -> Result<(), String> {
    let mut engine = taking()?;

    let stepped = engine
        .step(
            &[],
            &[printing(1, Exited::Completed, r#"{ "sha": "def" }"#)],
            20,
        )
        .map_err(|error| error.to_string())?;

    assert_eq!(stepped.gone, [gone_from_checking()]);
    is_gone(&engine)
}

/// **`LOOM-take`** / **`LOOM-exit`.** A `take` that failed leaves the record
/// as it was, whatever it printed, and the failed way out is taken.
#[test]
fn looms_take_a_take_that_failed_leaves_its_record_as_it_was() -> Result<(), String> {
    let mut engine = taking()?;
    let printed = r#"{ "sha": "def", "green": true }"#;

    engine
        .step(&[], &[printing(1, Exited::Failed, printed)], 20)
        .map_err(|error| error.to_string())?;

    assert_eq!(where_is(&engine), at("queued", json!({ "sha": "abc" }), 20));
    Ok(())
}

/// **`LOOM-take`** / **`LOOM-exit`.** A `take` that passed and printed
/// nothing that reads as one JSON object did not do what `take` says: it
/// counts as failed, the failed way out is taken, and the record is as it
/// was. Nothing, text, a list, and two objects are each not one.
#[test]
fn looms_take_a_take_that_completed_printing_no_record_counts_as_failed() -> Result<(), String> {
    for printed in ["", "landed", "[1, 2]", r#"{ "sha": "x" } { "sha": "y" }"#] {
        let mut engine = taking()?;

        engine
            .step(&[], &[printing(1, Exited::Completed, printed)], 20)
            .map_err(|error| error.to_string())?;

        assert_eq!(
            where_is(&engine),
            at("queued", json!({ "sha": "abc" }), 20),
            "{printed:?}"
        );
    }
    Ok(())
}

/// `{ "eq": [{ "query": "open" }, open] }`: what came back has `open` open.
fn came_back_open(open: u64) -> Expr {
    Expr::compare(Op::Eq, Expr::query("open"), Expr::literal(open))
}

/// An engine for [`checks`] with `./count-open` queried in `checking`: when
/// it passes and what came back has none open the record goes to
/// `landing`; when it passes otherwise the record goes round to `checking`
/// again, to ask again; and when it fails back to `queued`. Beside the
/// command, a timeout's way out to `queued` opens a minute in when what
/// came back has two open, which it never has: what came back is gone by
/// then. A change `1` posted at 10 is in `checking`, with `./count-open`
/// started as command 1.
fn querying() -> Result<Engine<Value, MemoryStore<Value>>, String> {
    let late: Guard<Value> = Box::new(|_: &Value, _: Option<&Value>, _: &(), at: Times| {
        (at.in_state() < 60_000).then(|| "not a minute in".to_string())
    });
    let beside = Transition {
        guard: Some(all(vec![late, came_back_open(2).into_guard()])),
        exited: None,
        ..after(Exited::Completed, "checking", "queued")
    };
    let mut parts = checked_by(vec![
        Transition {
            guard: Some(came_back_open(0).into_guard()),
            ..after(Exited::Completed, "checking", "landing")
        },
        after(Exited::Completed, "checking", "checking"),
        after(Exited::Failed, "checking", "queued"),
        beside,
    ])?;
    parts.commands = vec![command("checking", Verb::Query, "./count-open")];
    parts.timeouts.push(Timeout {
        state: "checking".to_string(),
        after: 60_000,
    });
    let mut engine = engine(built(parts)?);
    engine
        .step(&[change()], &[], 10)
        .map_err(|error| error.to_string())?;
    Ok(engine)
}

/// **`LOOM-query`** / **`LOOM-exit`.** A completed way out whose condition
/// reads a field that came back opens when the field holds, and not
/// otherwise: with none open the record goes to `landing`, and with two
/// open the next completed way out is taken, round to `checking` again.
/// Either way the record is untouched by what came back.
#[test]
fn looms_query_a_way_out_reading_what_came_back_opens_when_it_holds() -> Result<(), String> {
    let mut none_open = querying()?;
    let mut two_open = querying()?;

    none_open
        .step(
            &[],
            &[printing(1, Exited::Completed, r#"{ "open": 0 }"#)],
            20,
        )
        .map_err(|error| error.to_string())?;
    two_open
        .step(
            &[],
            &[printing(1, Exited::Completed, r#"{ "open": 2 }"#)],
            20,
        )
        .map_err(|error| error.to_string())?;

    assert_eq!(
        where_is(&none_open),
        at("landing", json!({ "sha": "abc" }), 20)
    );
    assert_eq!(
        where_is(&two_open),
        at("checking", json!({ "sha": "abc" }), 20)
    );
    Ok(())
}

/// **`LOOM-query`.** What came back lasts for one decision: after the step
/// it was handed to, the record, the store, what is served and the command
/// started again hold no field of it. The
/// next step, by the timer, does not see it: the timeout's way out, which
/// opens a minute in when two came back open, stays shut, and the record
/// waits.
#[test]
fn looms_query_what_came_back_is_gone_after_its_one_try() -> Result<(), String> {
    let mut engine = querying()?;

    let stepped = engine
        .step(
            &[],
            &[printing(
                1,
                Exited::Completed,
                r#"{ "open": 2, "sha": "def" }"#,
            )],
            20,
        )
        .map_err(|error| error.to_string())?;

    assert_eq!(
        stepped.started,
        [Started {
            number: 2,
            id: "1".to_string(),
            state: "checking".to_string(),
            verb: Verb::Query,
            line: "./count-open".into(),
            record: json!({ "sha": "abc" }),
        }]
    );
    assert_eq!(
        where_is(&engine),
        at("checking", json!({ "sha": "abc" }), 20)
    );
    let shown = serve::held(&engine).map_err(|error| error.to_string())?;
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].state, "checking");
    assert_eq!(shown[0].record, json!({ "sha": "abc" }));

    let timed = engine
        .step(&[], &[], 60_020)
        .map_err(|error| error.to_string())?;

    assert!(timed.started.is_empty());
    assert_eq!(
        where_is(&engine),
        at("checking", json!({ "sha": "abc" }), 20)
    );
    let held = engine.store().get("1").ok_or("1 is not held")?;
    assert_eq!(held.command, Some(2));
    Ok(())
}

/// **`LOOM-query`** / **`LOOM-exit`.** A `query` that passed and printed
/// nothing that reads as one JSON object counts as failed: the failed way
/// out is taken. Nothing, text, a list, and two objects are each not one.
/// Of a `query` that failed nothing printed is read, so the failed way out
/// is taken though what it printed has none open.
#[test]
fn looms_query_exit_0_with_nothing_readable_takes_the_failed_way_out() -> Result<(), String> {
    let failed = [
        (Exited::Completed, ""),
        (Exited::Completed, "0"),
        (Exited::Completed, r#"[{ "open": 0 }]"#),
        (Exited::Completed, r#"{ "open": 0 } { "open": 0 }"#),
        (Exited::Failed, r#"{ "open": 0 }"#),
    ];
    for (exited, printed) in failed {
        let mut engine = querying()?;

        engine
            .step(&[], &[printing(1, exited, printed)], 20)
            .map_err(|error| error.to_string())?;

        assert_eq!(
            where_is(&engine),
            at("queued", json!({ "sha": "abc" }), 20),
            "{exited:?} {printed:?}"
        );
    }
    Ok(())
}
