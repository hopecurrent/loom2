//! **`STOL-gone`**, **`STOL-take`**, **`STOL-query`.** What a host serves
//! of a record after its command ended: one gone is served by nothing, and
//! what a `query` brought back is not served. The step itself is tested in
//! the engine's `tests/command.rs`; these read what `serve::held` shows.

use serde_json::{Value, json};
use stol_core::{Exited, Expr, Guard, Op, Times, Transition, all};
use stol_engine::construct::{Stol, StolParts, Timeout};
use stol_engine::define::Weave;
use stol_engine::{
    Arrival, Command, Ended, Engine, Gone, MemoryStore, Reason, Started, Store, Verb,
};
use stol_host::serve;

/// A record is queued, and goes at once to `checking`, which has no way out
/// of its own: the tests give it its command and its ways out by hand.
#[rustfmt::skip]
fn checks() -> Weave {
    Weave::new()
        .start("queued")
        .state("queued")
            .go("checking")
        .state("checking")
        .state("landing")
        .into()
}

/// The parts [`checks`] makes, with an endpoint so they build.
fn parts() -> Result<StolParts<Value>, String> {
    let mut parts: StolParts<Value> = checks()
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

/// An engine for `stol`, its records in memory.
fn engine(stol: Stol<Value>) -> Engine<Value, MemoryStore<Value>> {
    Engine::new(stol, MemoryStore::new())
}

/// `parts`, built: a posted change is placed at the start, `queued`.
fn built(parts: StolParts<Value>) -> Result<Stol<Value>, String> {
    Stol::new(parts).map_err(|errors| format!("{errors:?}"))
}

/// A change posted, with one field of its own. The store hands out the ID
/// it is held under: `1` for the first, `2` for the next.
fn change() -> Arrival {
    Arrival::handed(json!({ "sha": "abc" }))
}

/// What the host says of command `number`: it ended as `exited`.
fn ended(number: u64, exited: Exited) -> Ended {
    Ended {
        number,
        exited,
        printed: Vec::new(),
        ending: stol_engine::step::Ending::default(),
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
        reason: Reason::Gone,
        record: Default::default(),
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
    let shown = serve::held(engine, None).map_err(|error| error.to_string())?;
    assert!(shown.is_empty(), "{shown:?}");
    Ok(())
}

/// **`STOL-gone`.** A `run` command with only a completed way out written: on
/// a failure the record has nowhere to go. It is not held, nothing goes out
/// for it, and the step names it and the state it left (decision 0025).
#[test]
fn stol_gone_a_failure_with_only_a_completed_way_out_lets_the_record_go() -> Result<(), String> {
    let mut engine = checking_by(vec![after(Exited::Completed, "checking", "landing")])?;

    let stepped = engine
        .step(&[], &[ended(1, Exited::Failed)], 20)
        .map_err(|error| error.to_string())?;

    assert!(stepped.started.is_empty());
    assert_eq!(stepped.gone, [gone_from_checking()]);
    assert_eq!(stepped.wake, None);
    is_gone(&engine)
}

/// **`STOL-gone`.** A `run` command with only a failed way out written: on
/// a pass the record is gone.
#[test]
fn stol_gone_a_pass_with_only_a_failed_way_out_lets_the_record_go() -> Result<(), String> {
    let mut engine = checking_by(vec![after(Exited::Failed, "checking", "queued")])?;

    let stepped = engine
        .step(&[], &[ended(1, Exited::Completed)], 20)
        .map_err(|error| error.to_string())?;

    assert!(stepped.started.is_empty());
    assert_eq!(stepped.gone, [gone_from_checking()]);
    is_gone(&engine)
}

/// **`STOL-gone`.** A `run` command with neither way out written: the
/// record is gone however the command ended. Nothing is assumed in place
/// of the ways out not written.
#[test]
fn stol_gone_a_command_with_no_way_out_lets_the_record_go_either_way() -> Result<(), String> {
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

/// **`STOL-gone`.** A completed way out is written, and its condition does not
/// hold: on a pass no way out is open, and the record is gone as when none
/// is written (R2).
#[test]
fn stol_gone_a_pass_whose_way_out_is_not_open_lets_the_record_go() -> Result<(), String> {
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

/// **`STOL-gone`.** A record in a state with no command and no way out is
/// held there: it has nowhere to go, but no command ended, so it is not
/// gone.
#[test]
fn stol_gone_a_record_in_a_state_with_no_command_and_no_way_out_is_held() -> Result<(), String> {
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
    let shown = serve::held(&engine, None).map_err(|error| error.to_string())?;
    assert_eq!(shown.len(), 1);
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
fn checked_by(rows: Vec<Transition<Value>>) -> Result<StolParts<Value>, String> {
    let mut parts = parts()?;
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));
    parts.table.extend(rows);
    Ok(parts)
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

/// **`STOL-take`** / **`STOL-gone`.** A record a `take` replaced, and that
/// no way out takes, has nowhere to go: it is gone, and nothing of it is
/// kept, the record printed included.
#[test]
fn stol_take_a_replaced_record_no_way_out_takes_is_gone() -> Result<(), String> {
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

/// **`STOL-query`.** What came back lasts for one decision: after the step
/// it was handed to, the record, the store, what is served and the command
/// started again hold no field of it. The
/// next step, by the timer, does not see it: the timeout's way out, which
/// opens a minute in when two came back open, stays shut, and the record
/// waits.
#[test]
fn stol_query_what_came_back_is_gone_after_its_one_try() -> Result<(), String> {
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
    let shown = serve::held(&engine, None).map_err(|error| error.to_string())?;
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
