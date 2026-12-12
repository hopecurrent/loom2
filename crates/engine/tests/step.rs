//! **`STOL-step`.** A stol stepped by hand: an engine, a store in memory and
//! a clock the test holds. Nothing here sleeps, polls or listens.

use std::cell::Cell;
use std::error::Error;
use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use stol_core::{Exited, Transition};
use stol_engine::construct::{Stol, StolParts};
use stol_engine::define::Weave;
use stol_engine::{
    Arrival, Command, Ended, Engine, Gone, Held, MemoryStore, Outcome, Reason, StepError, Store,
    Verb,
};

type TestResult = Result<(), Box<dyn Error>>;

/// A parcel: a weight the sender may give. The state it is in is kept
/// beside it (decision 0025, point 8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Parcel {
    #[serde(default)]
    grams: u64,
}

fn parcel() -> Parcel {
    Parcel { grams: 0 }
}

/// A parcel is sorted at once, and waits on the shelf: it is held after 50 milliseconds, and there it stays. A parcel
/// placed in `returned` goes through `sorting`. `noted` has no way out.
#[rustfmt::skip]
fn post() -> Weave {
    Weave::new()
        .start("sorting")
        .state("sorting")
            .go("shelved")
        .state("shelved")
            .after(Duration::from_millis(50)).go("held")
        .state("held")
        .state("returned")
            .go("sorting")
        .state("noted")
        .into()
}

/// The stol [`post`] makes, built and checked. A record sent to no state is
/// placed at the start, `sorting`.
fn stol() -> Result<Stol<Parcel>, String> {
    Stol::new(post_parts()?).map_err(|errors| format!("{errors:?}"))
}

/// The parts of [`stol`], before they are built.
fn post_parts() -> Result<StolParts<Parcel>, String> {
    let mut parts: StolParts<Parcel> = post()
        .parts("post")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://post.test".to_string();
    Ok(parts)
}

fn engine() -> Result<Engine<Parcel, MemoryStore<Parcel>>, String> {
    Ok(Engine::new(stol()?, MemoryStore::new()))
}

/// A parcel posted, naming no state: a record of no field. The store
/// hands out the ID it is held under, `1` for the first, `2` for the next.
fn posted() -> Arrival {
    Arrival::handed(json!({}))
}

/// The outcome of an arrival held under the ID `id`.
fn accepted(id: &str) -> Outcome {
    Outcome::Accepted(id.to_string())
}

/// Where the record `id` is, and since when.
fn stands(store: &MemoryStore<Parcel>, id: &str) -> Option<(String, u64)> {
    let held = store.get(id)?;
    Some((held.state.clone(), held.since))
}

/// **`STOL-step`** / **`STOL-no-produce`.** One call: what arrived and the
/// time now go in; a result for the arrival and the next wake time come
/// out. The record is placed and moved in that step, and is in the store
/// where it moved to.
#[test]
fn stol_step_takes_arrivals_and_the_time_and_returns_outcomes_and_wake() -> TestResult {
    let mut engine = engine()?;

    let stepped = engine.step(&[posted()], &[], 1_000)?;

    assert_eq!(stepped.outcomes, [accepted("1")]);
    assert_eq!(stepped.wake, Some(1_050));
    assert_eq!(
        stands(engine.store(), "1"),
        Some(("shelved".to_string(), 1_000))
    );
    assert_eq!(engine.stol().manifest().name, "post");
    Ok(())
}

/// **`STOL-timeout`** / **`STOL-step`.** A step with nothing in its hand is
/// a timer. Before the wake time it moves nothing and returns the same wake
/// time; at the wake time the record moves, and with every record parked the
/// stol asks for no wake at all.
#[test]
fn stol_timeout_timer_step_moves_what_is_due_and_not_before() -> TestResult {
    let mut engine = engine()?;
    engine.step(&[posted()], &[], 1_000)?;

    let early = engine.step(&[], &[], 1_049)?;
    assert!(early.outcomes.is_empty());
    assert_eq!(early.wake, Some(1_050));
    assert_eq!(
        stands(engine.store(), "1"),
        Some(("shelved".to_string(), 1_000))
    );

    let due = engine.step(&[], &[], 1_050)?;
    assert_eq!(due.wake, None);
    assert_eq!(
        stands(engine.store(), "1"),
        Some(("held".to_string(), 1_050))
    );
    Ok(())
}

/// **`STOL-timeout`.** The wake time a stol returns is the earliest among
/// its records, each counted from its own time of entry.
#[test]
fn stol_timeout_wake_is_the_earliest_among_the_records() -> TestResult {
    let mut engine = engine()?;

    assert_eq!(engine.step(&[posted()], &[], 1_030)?.wake, Some(1_080));
    assert_eq!(engine.step(&[posted()], &[], 1_040)?.wake, Some(1_080));

    let first = engine.step(&[], &[], 1_080)?;
    assert_eq!(first.wake, Some(1_090));
    assert_eq!(
        stands(engine.store(), "1"),
        Some(("held".to_string(), 1_080))
    );
    assert_eq!(
        stands(engine.store(), "2"),
        Some(("shelved".to_string(), 1_040))
    );
    assert_eq!(engine.step(&[], &[], 1_090)?.wake, None);
    Ok(())
}

/// A store that counts the records it hands the engine, and can be made to
/// fail.
#[derive(Default)]
struct Watched {
    inner: MemoryStore<Parcel>,
    read: Cell<usize>,
    broken: bool,
}

#[derive(Debug)]
struct Broken;

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the store is broken")
    }
}

impl Error for Broken {}

impl Watched {
    fn check(&self) -> Result<(), Broken> {
        if self.broken { Err(Broken) } else { Ok(()) }
    }
}

impl Store<Parcel> for Watched {
    type Error = Broken;

    fn id(&mut self) -> Result<String, Broken> {
        self.check()?;
        let Ok(id) = self.inner.id();
        Ok(id)
    }

    fn number(&mut self) -> Result<u64, Broken> {
        self.check()?;
        let Ok(number) = self.inner.number();
        Ok(number)
    }

    fn commanded(&self, number: u64) -> Result<Option<Held<Parcel>>, Broken> {
        self.check()?;
        let Ok(held) = self.inner.commanded(number);
        self.read.set(self.read.get() + usize::from(held.is_some()));
        Ok(held)
    }

    fn due(&self, now: u64) -> Result<Vec<Held<Parcel>>, Broken> {
        self.check()?;
        let Ok(due) = self.inner.due(now);
        self.read.set(self.read.get() + due.len());
        Ok(due)
    }

    fn save(&mut self, held: Held<Parcel>, wake: Option<u64>) -> Result<(), Broken> {
        self.check()?;
        let Ok(()) = self.inner.save(held, wake);
        Ok(())
    }

    fn forget(&mut self, id: &str) -> Result<(), Broken> {
        self.check()?;
        let Ok(()) = self.inner.forget(id);
        Ok(())
    }

    fn next_wake(&self) -> Result<Option<u64>, Broken> {
        self.check()?;
        let Ok(wake) = self.inner.next_wake();
        Ok(wake)
    }
}

/// **`STOL-step-record`** / **`STOL-timeout`.** A stol with only parked
/// records returns that it needs no wake, and stepping it reads no record:
/// the engine asks the store for what is due, and nothing is.
#[test]
fn stol_step_record_parked_stol_needs_no_wake_and_stepping_it_reads_no_record() -> TestResult {
    let mut engine = Engine::new(stol()?, Watched::default());
    let parcels: Vec<Arrival> = (0..100).map(|_| posted()).collect();
    engine.step(&parcels, &[], 1_000)?;
    assert_eq!(engine.step(&[], &[], 1_050)?.wake, None);

    let store = engine.store();
    assert_eq!(store.inner.len(), 100);
    assert!(store.inner.iter().all(|held| held.state == "held"));
    store.read.set(0);

    // A day later, a year later, and at the end of time.
    for now in [86_400_000, 31_536_000_000, u64::MAX] {
        let stepped = engine.step(&[], &[], now)?;
        assert_eq!(stepped.wake, None, "at {now}");
    }
    assert_eq!(engine.store().read.get(), 0);
    Ok(())
}

/// **`STOL-entry`.** An arrival is placed as a record of its own, and
/// nothing else happens because it arrived: the parcel held already stays
/// where it is, entered when it was, and the step reads no held record at
/// all.
#[test]
fn stol_entry_an_arrival_does_not_move_a_held_record() -> TestResult {
    let mut engine = Engine::new(stol()?, Watched::default());
    engine.step(&[posted()], &[], 1_000)?;
    assert_eq!(
        stands(&engine.store().inner, "1"),
        Some(("shelved".to_string(), 1_000))
    );
    engine.store().read.set(0);

    let signed = Arrival::sent(json!({}), "noted");
    let stepped = engine.step(&[signed], &[], 1_020)?;

    assert_eq!(stepped.outcomes, [accepted("2")]);
    assert_eq!(stepped.wake, Some(1_050));
    let store = &engine.store().inner;
    assert_eq!(stands(store, "1"), Some(("shelved".to_string(), 1_000)));
    assert_eq!(stands(store, "2"), Some(("noted".to_string(), 1_020)));
    assert_eq!(engine.store().read.get(), 0);
    Ok(())
}

/// **`STOL-step`.** A store that cannot be read or written is the step's
/// error: the host is told, and nothing is replied to as though it was kept.
#[test]
fn stol_step_store_that_fails_is_the_steps_error() -> TestResult {
    let broken = Watched {
        broken: true,
        ..Watched::default()
    };
    let mut engine = Engine::new(stol()?, broken);

    let Err(error) = engine.step(&[posted()], &[], 1_000) else {
        return Err("a step over a broken store replied".into());
    };
    assert_eq!(error.to_string(), "record store: the store is broken");
    assert!(engine.step(&[], &[], 1_000).is_err());
    assert!(engine.into_store().inner.is_empty());
    Ok(())
}

/// A parcel that cannot be written as JSON: its `Serialize` always fails.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Unprintable {}

impl Serialize for Unprintable {
    fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("unwritable"))
    }
}

/// **`STOL-step`** / **`STOL-stdin`.** A record that moves and cannot be
/// written as JSON fails the step with [`StepError::Unwritable`] naming it,
/// and the store holds what it held before: the record where it was. One
/// sent to `returned` goes to `sorting`, which has no command, and on to
/// `shelved`, whose command it cannot be handed.
#[test]
fn stol_step_record_that_cannot_be_written_fails_the_step_and_keeps_nothing() -> TestResult {
    #[rustfmt::skip]
    let mut parts: StolParts<Unprintable> = Weave::new()
        .start("sorting")
        .state("sorting")
            .go("shelved")
        .state("shelved")
            .run("./shelve")
        .state("returned")
            .go("sorting")
        .parts("post")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://post.test".to_string();
    let stol = Stol::new(parts).map_err(|errors| format!("{errors:?}"))?;
    let mut engine = Engine::new(stol, MemoryStore::new());
    let back = Arrival::sent(json!({}), "returned");
    engine.step(&[back], &[], 1_000)?;
    let before = engine.store().get("1").cloned();
    assert_eq!(
        before.as_ref().map(|held| held.state.as_str()),
        Some("sorting")
    );

    let Err(error) = engine.step(&[], &[], 1_000) else {
        return Err("a record that cannot be written was stepped".into());
    };
    let StepError::Unwritable(unwritable) = &error else {
        return Err(format!("not an unwritable record: {error}").into());
    };
    assert_eq!(unwritable.record, "1");
    assert_eq!(engine.store().get("1").cloned(), before);

    // A posted one that cannot be written is not held.
    assert!(engine.step(&[posted()], &[], 1_000).is_err());
    assert_eq!(engine.store().get("2"), None);
    assert_eq!(engine.store().len(), 1);
    Ok(())
}

/// **`STOL-step`** / **`STOL-weave-reverify`** / **`STOL-entry`.** Every
/// arrival gets an outcome, in order. One whose record cannot be read is
/// unreadable: it is not held, and it costs the step none of the arrivals
/// beside it, and takes no ID.
#[test]
fn stol_step_each_arrival_has_an_outcome_and_a_bad_one_costs_nothing_else() -> TestResult {
    let mut engine = engine()?;
    let arrivals = [
        posted(),
        Arrival::handed(json!({ "grams": "heavy" })),
        posted(),
    ];

    let stepped = engine.step(&arrivals, &[], 1_000)?;

    assert_eq!(stepped.outcomes.len(), 3);
    assert_eq!(stepped.outcomes[0], accepted("1"));
    assert!(
        matches!(&stepped.outcomes[1], Outcome::Unreadable(_)),
        "{:?}",
        stepped.outcomes[1]
    );
    assert_eq!(stepped.outcomes[2], accepted("2"));
    assert_eq!(engine.store().len(), 2);
    Ok(())
}

/// **`STOL-start`** / **`STOL-entry`.** A posted record sent to no state
/// is placed at the start, with no host to say so.
#[test]
fn stol_start_a_record_sent_to_no_state_is_placed_at_the_start() -> TestResult {
    let parts = post_parts()?;
    assert_eq!(parts.start, "sorting");
    let mut engine = Engine::new(
        Stol::new(parts).map_err(|errors| format!("{errors:?}"))?,
        MemoryStore::new(),
    );

    let stepped = engine.step(
        &[
            posted(),
            Arrival::handed(json!({ "grams": 2 })),
            Arrival::handed(json!({ "state": "held" })),
        ],
        &[],
        1_000,
    )?;

    assert_eq!(
        stepped.outcomes,
        [accepted("1"), accepted("2"), accepted("3")]
    );
    // Placed at the start, `sorting`, and on to `shelved` at once.
    assert_eq!(
        stands(engine.store(), "1").map(|(state, _)| state),
        Some("shelved".to_string())
    );
    assert_eq!(
        stands(engine.store(), "2").map(|(state, _)| state),
        Some("shelved".to_string())
    );
    assert_eq!(
        stands(engine.store(), "3").map(|(state, _)| state),
        Some("shelved".to_string())
    );
    Ok(())
}

/// **`STOL-side-channel`** / **`STOL-http-submit`.** A record sent to a
/// state is placed there, and takes
/// the first open way out of it as any placed record does; one sent to no
/// state is placed as before. One sent to a state the stol does not have is
/// refused with a reason that names the state, and nothing is held for it.
#[test]
fn stol_side_channel_an_arrival_sent_to_a_state_is_placed_there() -> TestResult {
    let mut engine = engine()?;

    let stepped = engine.step(
        &[
            Arrival::sent(json!({}), "held"),
            Arrival::sent(json!({}), "returned"),
            Arrival::sent(json!({}), "nowhere"),
            posted(),
            Arrival::sent(json!({}), "elsewhere"),
        ],
        &[],
        1_000,
    )?;

    assert_eq!(
        stepped.outcomes,
        [
            accepted("1"),
            accepted("2"),
            Outcome::Refused {
                reason: "\"nowhere\" is not a state the stol has".to_string()
            },
            accepted("3"),
            Outcome::Refused {
                reason: "\"elsewhere\" is not a state the stol has".to_string()
            },
        ]
    );
    // Sent to `held`: placed in `held`, which has no way out.
    assert_eq!(
        stands(engine.store(), "1"),
        Some(("held".to_string(), 1_000))
    );
    // Placed in `returned`, and on to `sorting` at once.
    assert_eq!(
        stands(engine.store(), "2").map(|(state, _)| state),
        Some("sorting".to_string())
    );
    assert_eq!(
        stands(engine.store(), "3").map(|(state, _)| state),
        Some("shelved".to_string())
    );
    assert_eq!(engine.store().len(), 3);
    Ok(())
}

/// **`STOL-arrival`** / **`STOL-host`.** The engine reads nothing of an
/// envelope: each arrival is a record of its own, held under an ID the
/// store hands out, the same record sent twice included (the host drops
/// that before `step`). A host may step more often than it needs to: that
/// changes nowhere a record ends up.
#[test]
fn stol_arrival_each_arrival_is_its_own_record_and_extra_steps_change_nothing() -> TestResult {
    let mut once = engine()?;
    once.step(&[posted()], &[], 1_000)?;
    once.step(&[], &[], 1_050)?;

    let mut often = engine()?;
    let first = often.step(&[posted(), posted()], &[], 1_000)?;
    assert_eq!(first.outcomes, [accepted("1"), accepted("2")]);
    for now in [1_000, 1_001, 1_020] {
        often.step(&[], &[], now)?;
    }
    often.step(&[], &[], 1_050)?;
    often.step(&[], &[], 1_050)?;

    assert_eq!(often.store().len(), 2);
    assert_eq!(stands(often.store(), "1"), stands(once.store(), "1"));
    assert_eq!(stands(often.store(), "2"), stands(once.store(), "1"));
    Ok(())
}

/// **`STOL-ladder`.** At most one transition for a record each time its ways
/// out are tried. A parcel sent to `returned` is placed there and goes
/// to `sorting`, and the step returns `now` as the wake time; the next step
/// takes it on.
#[test]
fn stol_ladder_one_transition_for_each_record_in_a_step() -> TestResult {
    let mut engine = engine()?;
    let back = Arrival::sent(json!({}), "returned");

    let stepped = engine.step(&[back], &[], 2_000)?;
    assert_eq!(stepped.wake, Some(2_000));
    assert_eq!(
        stands(engine.store(), "1"),
        Some(("sorting".to_string(), 2_000))
    );

    let next = engine.step(&[], &[], 2_000)?;
    assert_eq!(
        stands(engine.store(), "1"),
        Some(("shelved".to_string(), 2_000))
    );
    assert_eq!(next.wake, Some(2_050));
    Ok(())
}

/// **`STOL-timeout`.** A record a stol starts with is held as it is, in the
/// state it is given, under an ID the store hands out, and is looked at by
/// the first step. The store reads and writes as JSON with each
/// record's time of entry and wake time, so a store written to a file and
/// read back still waits from the same moment.
#[test]
fn stol_timeout_store_keeps_time_of_entry_and_wake_through_being_stored() -> TestResult {
    let mut store = MemoryStore::new();
    assert!(store.is_empty());
    assert_eq!(store.insert("shelved", parcel(), 4_000), "1");
    assert_eq!(store.len(), 1);
    assert_eq!(store.wake("nobody"), None);

    let mut engine = Engine::new(stol()?, store);
    assert_eq!(engine.step(&[], &[], 4_010)?.wake, Some(4_050));
    assert_eq!(engine.store().wake("1"), Some(4_050));

    let path = std::env::temp_dir().join(format!("stol-store-{}.json", std::process::id()));
    std::fs::write(&path, serde_json::to_vec(engine.store())?)?;
    let read = std::fs::read(&path);
    std::fs::remove_file(&path)?;
    let reopened: MemoryStore<Parcel> = serde_json::from_slice(&read?)?;
    assert_eq!(stands(&reopened, "1"), Some(("shelved".to_string(), 4_000)));

    let mut engine = Engine::new(stol()?, reopened);
    assert_eq!(engine.step(&[], &[], 4_049)?.wake, Some(4_050));
    assert_eq!(engine.step(&[], &[], 4_050)?.wake, None);
    assert_eq!(
        stands(engine.store(), "1"),
        Some(("held".to_string(), 4_050))
    );
    let _: Value = serde_json::to_value(engine.store())?;
    Ok(())
}

/// **`STOL-step`** / **`STOL-exit`.** In one step, beside an arrival, the
/// host tells of four endings, by number: one no record holds, one that
/// ended a way no way out is written for, one that passed, and the same
/// again, for a stay its record has just left. The second lets its record
/// go (`STOL-gone`), the third moves its record, and the rest change
/// nothing. `shelved` keeps its timeout: beside a command only `after`
/// stands.
#[test]
fn stol_exit_step_shows_each_ended_command_to_its_stay_only() -> TestResult {
    let mut parts = post_parts()?;
    parts.commands.push(Command {
        state: "shelved".to_string(),
        verb: Verb::Run,
        line: "./ring-the-bell".into(),
    });
    parts.table.push(Transition {
        from: "shelved".to_string(),
        event: "rang".to_string(),
        guard: None,
        to: "collected".to_string(),
        exited: Some(Exited::Completed),
        timeout: false,
    });
    let mut engine = Engine::new(
        Stol::new(parts).map_err(|e| format!("{e:?}"))?,
        MemoryStore::new(),
    );
    let first = engine.step(&[posted(), posted()], &[], 1_000)?;
    let numbers: Vec<u64> = first.started.iter().map(|s| s.number).collect();
    assert_eq!(numbers, [1, 2]);
    let ended = |number: u64, exited: Exited| Ended {
        number,
        exited,
        printed: Vec::new(),
        ending: stol_engine::step::Ending::default(),
    };
    let second = engine.step(
        &[posted()],
        &[
            ended(99, Exited::Completed),
            ended(2, Exited::Failed),
            ended(1, Exited::Completed),
            ended(1, Exited::Completed),
        ],
        1_010,
    )?;

    assert_eq!(
        stands(engine.store(), "1"),
        Some(("collected".to_string(), 1_010))
    );
    assert_eq!(stands(engine.store(), "2"), None);
    assert_eq!(
        second.gone,
        [Gone {
            id: "2".to_string(),
            from: "shelved".to_string(),
            reason: Reason::Gone,
            record: Default::default(),
        }]
    );
    let numbers: Vec<u64> = second.started.iter().map(|s| s.number).collect();
    assert_eq!(numbers, [3]);
    Ok(())
}

/// **`STOL-step`.** The engine assumes nothing of a record (decision 0019,
/// point 3; decision 0025, point 8): the state it is in is kept beside it.
/// A record of no field at all is placed, moved by `after`, and moved by
/// how its state's command ended, and is a record of no field throughout:
/// the command is handed it so, with its state beside it.
#[test]
fn stol_step_a_record_of_no_field_is_placed_and_moved_by_after_and_by_an_ending() -> TestResult {
    #[rustfmt::skip]
    let mut parts: StolParts<Value> = Weave::new()
        .start("waiting")
        .state("waiting")
            .after(Duration::from_millis(50)).go("checking")
        .state("checking")
            .run("./check")
        .state("done")
        .parts("bare")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://bare.test".to_string();
    parts.table.push(Transition {
        from: "checking".to_string(),
        event: "checked".to_string(),
        guard: None,
        to: "done".to_string(),
        exited: Some(Exited::Completed),
        timeout: false,
    });
    let stol = Stol::new(parts).map_err(|errors| format!("{errors:?}"))?;
    let mut engine = Engine::new(stol, MemoryStore::new());
    let record = |engine: &Engine<Value, MemoryStore<Value>>, id: &str| {
        engine
            .store()
            .get(id)
            .map(|held| (held.state.clone(), held.record().clone()))
    };
    let stands = |state: &str| Some((state.to_string(), json!({})));

    let placed = engine.step(&[Arrival::handed(json!({}))], &[], 1_000)?;
    let [Outcome::Accepted(id)] = placed.outcomes.as_slice() else {
        return Err(format!("not held: {:?}", placed.outcomes).into());
    };
    assert_eq!(record(&engine, id), stands("waiting"));

    let after = engine.step(&[], &[], 1_050)?;
    let [started] = after.started.as_slice() else {
        return Err(format!("not one command: {:?}", after.started).into());
    };
    assert_eq!(
        (started.state.as_str(), &started.record),
        ("checking", &json!({}))
    );
    assert_eq!(record(&engine, id), stands("checking"));

    let ended = Ended {
        number: started.number,
        exited: Exited::Completed,
        printed: Vec::new(),
        ending: stol_engine::step::Ending::default(),
    };
    engine.step(&[], &[ended], 1_060)?;
    assert_eq!(record(&engine, id), stands("done"));
    Ok(())
}

/// **`STOL-entry`** / **`STOL-step`.** A posted record that carries a
/// `state` field keeps it as an ordinary field: it is placed at the start,
/// and moved, and the field is as it was sent (decision 0025, point 8).
#[test]
fn decision_0025_a_posted_state_field_is_an_ordinary_field() -> TestResult {
    let mut parts: StolParts<Value> = post().parts("post").map_err(|e| format!("{e:?}"))?;
    parts.manifest.endpoint = "http://post.test".to_string();
    let stol = Stol::new(parts).map_err(|e| format!("{e:?}"))?;
    let mut engine = Engine::new(stol, MemoryStore::new());
    let sent = json!({ "state": "noted", "grams": 3 });

    engine.step(&[Arrival::handed(sent.clone())], &[], 1_000)?;
    let held = engine.store().get("1").ok_or("not held")?;
    assert_eq!((held.state.as_str(), &held.record), ("shelved", &sent));

    engine.step(&[], &[], 1_050)?;
    let held = engine.store().get("1").ok_or("not held")?;
    assert_eq!((held.state.as_str(), &held.record), ("held", &sent));
    Ok(())
}
