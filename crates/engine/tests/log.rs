//! A record keeps its log (decisions 0024 and 0025, points 5 to 8): one
//! entry for every move, in order, being placed the first, kept beside the
//! record. How a host serves it is `stol-host`'s (its `tests/log.rs`).

use serde_json::{Value, json};
use stol_core::{Exited, Transition};
use stol_engine::construct::{Stol, StolParts};
use stol_engine::define::Weave;
use stol_engine::record::Entry;
use stol_engine::step::{CUT, Ending, kept_end};
use stol_engine::{Arrival, Command, Ended, Engine, Line, MemoryStore, Reason, Verb};

type MemoryEngine = Engine<Value, MemoryStore<Value>>;

/// A change is queued, and goes at once to `checking`, which runs `line`:
/// passed, it lands; failed, it is queued again.
fn checking(line: Line) -> Result<MemoryEngine, String> {
    checking_by(
        line,
        &[(Exited::Completed, "landing"), (Exited::Failed, "queued")],
    )
}

/// As [`checking`], with only the ways out of `checking` in `ways`.
#[rustfmt::skip]
fn checking_by(line: Line, ways: &[(Exited, &str)]) -> Result<MemoryEngine, String> {
    let mut parts: StolParts<Value> = Weave::new()
        .start("queued")
        .state("queued")
            .go("checking")
        .state("checking")
        .state("landing")
        .parts("checks")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://checks.test".to_string();
    parts.commands.push(Command {
        state: "checking".to_string(),
        verb: Verb::Run,
        line,
    });
    for (exited, to) in ways {
        parts.table.push(after(*exited, to));
    }
    let stol = Stol::new(parts).map_err(|errors| format!("{errors:?}"))?;
    Ok(Engine::new(stol, MemoryStore::new()))
}

/// A way out of `checking` to `to` after its command ended as `exited`.
fn after(exited: Exited, to: &str) -> Transition<Value> {
    Transition {
        from: "checking".to_string(),
        event: format!("checking->{to}"),
        guard: None,
        to: to.to_string(),
        exited: Some(exited),
        timeout: false,
    }
}

/// [`checking`] running `./check`, with a change posted at 10: held as
/// `1`, in `checking`, its command 1.
fn posted() -> Result<MemoryEngine, String> {
    let mut engine = checking("./check".into())?;
    engine
        .step(&[Arrival::handed(json!({ "sha": "abc" }))], &[], 10)
        .map_err(|error| error.to_string())?;
    Ok(engine)
}

/// Command 1 ended as `exited`, the host saying `ending` of it.
fn ended(exited: Exited, ending: Ending) -> Ended {
    Ended {
        number: 1,
        exited,
        printed: Vec::new(),
        ending,
    }
}

/// The log of the record held as `1`.
fn log(engine: &MemoryEngine) -> Vec<Entry> {
    engine
        .store()
        .get("1")
        .map(|held| held.log.clone())
        .unwrap_or_default()
}

/// A move out of `from` to `to` at `at`, for `reason`, with no command.
fn moved(at: u64, from: &str, to: &str, reason: Reason) -> Entry {
    Entry {
        from: Some(from.to_string()),
        reason,
        ..Entry::posted(to, at)
    }
}

/// Decision 0025, points 5 and 6. Being placed is the first entry, `Posted`
/// with no `from`, and the move the record makes at once is the next, at
/// the time of the step, with why its way out was open. A move with no
/// command behind it carries none of a command's details.
#[test]
fn being_placed_is_the_first_entry_and_each_move_the_next() -> Result<(), String> {
    let engine = posted()?;

    assert_eq!(
        log(&engine),
        [
            Entry::posted("queued", 10),
            moved(10, "queued", "checking", Reason::Otherwise),
        ]
    );
    let kept = serde_json::to_value(log(&engine)).map_err(|error| error.to_string())?;
    assert_eq!(
        kept,
        json!([
            { "at": 10, "to": "queued", "reason": "Posted" },
            { "at": 10, "from": "queued", "to": "checking", "reason": "Otherwise" },
        ])
    );
    Ok(())
}

/// Decision 0025, points 5 and 6; decision 0024. A move after a command
/// ended carries the command's line as the weave writes it, and the exit,
/// the kept end of the stderr and whether it was cut, as the host said them
/// in [`Ending`]: the engine cuts nothing. The move the timer makes after
/// it is the next entry: every move is in the log, in order.
#[test]
fn a_move_after_a_command_carries_how_it_ended() -> Result<(), String> {
    let mut engine = posted()?;
    let ending = Ending {
        exit: Some(1),
        ..Ending::default()
    }
    .stderr(b"0123456789 it broke\n", 9);

    engine
        .step(&[], &[ended(Exited::Failed, ending)], 20)
        .map_err(|error| error.to_string())?;
    engine
        .step(&[], &[], 30)
        .map_err(|error| error.to_string())?;

    assert_eq!(
        log(&engine),
        [
            Entry::posted("queued", 10),
            moved(10, "queued", "checking", Reason::Otherwise),
            Entry {
                command: Some("./check".to_string()),
                exit: Some(1),
                stderr: Some(format!("{CUT}it broke")),
                cut: true,
                ..moved(20, "checking", "queued", Reason::Failed)
            },
            moved(30, "queued", "checking", Reason::Otherwise),
        ]
    );
    Ok(())
}

/// Decision 0025, point 5: [`Ending::stderr`] keeps the end as the host's
/// events do ([`kept_end`]), and a stderr that fits is not cut.
#[test]
fn a_stderr_is_kept_as_the_events_keep_it() {
    let whole = Ending::default().stderr(b"short\n", 8);
    let cut = Ending::default().stderr(b"far too long for it", 8);

    assert_eq!(whole.stderr.as_deref(), Some("short"));
    assert!(!whole.cut);
    assert_eq!(cut.stderr, Some(kept_end(b"far too long for it", 8)));
    assert!(cut.cut);
}

/// Decision 0025, "A reason is one of", and finding 75. A command the host
/// killed at its time limit, said in [`Ending::timed_out`], is `TimedOut`
/// in the log where its way out is the one for a failure; one that passed
/// is `Completed` whatever the host says. The step's move says the same
/// as the log (item 23.7b): a host maps nothing itself.
#[test]
fn a_command_killed_at_its_limit_is_timed_out_in_the_log() -> Result<(), String> {
    let timed_out = Ending {
        timed_out: true,
        ..Ending::default()
    };
    let mut failed = posted()?;
    let mut passed = posted()?;

    let failed_moved = failed
        .step(&[], &[ended(Exited::Failed, timed_out.clone())], 20)
        .map_err(|error| error.to_string())?
        .moved;
    let passed_moved = passed
        .step(&[], &[ended(Exited::Completed, timed_out)], 20)
        .map_err(|error| error.to_string())?
        .moved;

    let reason = |engine: &MemoryEngine| log(engine).get(2).map(|entry| entry.reason);
    assert_eq!(reason(&failed), Some(Reason::TimedOut));
    assert_eq!(reason(&passed), Some(Reason::Completed));
    let said = |moved: &[stol_engine::step::Moved]| moved.first().map(|moved| moved.reason);
    assert_eq!(said(&failed_moved), Some(Reason::TimedOut));
    assert_eq!(said(&passed_moved), Some(Reason::Completed));
    Ok(())
}

/// Decision 0025, point 5. A host that says nothing of how a command ended
/// leaves the entry with what the engine knows: the command's line, a list
/// written with a space between its items, and no exit, stderr or cut.
#[test]
fn a_host_that_says_nothing_leaves_the_command_alone() -> Result<(), String> {
    let mut engine = checking(Line::List(vec!["./check".into(), "--strict".into()]))?;
    engine
        .step(&[Arrival::handed(json!({}))], &[], 10)
        .map_err(|error| error.to_string())?;

    engine
        .step(&[], &[ended(Exited::Completed, Ending::default())], 20)
        .map_err(|error| error.to_string())?;

    let kept = serde_json::to_value(log(&engine).get(2)).map_err(|error| error.to_string())?;
    assert_eq!(
        kept,
        json!({
            "at": 20,
            "from": "checking",
            "to": "landing",
            "reason": "Completed",
            "command": "./check --strict",
        })
    );
    Ok(())
}
