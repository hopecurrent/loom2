//! **`LOOM-step`.** A loom stepped by hand: an engine, a store in memory and
//! a clock the test holds. Nothing here sleeps, polls or listens.

use std::cell::Cell;
use std::error::Error;
use std::fmt;
use std::time::Duration;

use loom_core::{Envelope, Exited, Stateful, Transition};
use loom_engine::construct::{Binding, ConstructionError, Loom, LoomParts, Source};
use loom_engine::define::Definition;
use loom_engine::{
    Arrival, Command, Ended, Engine, Held, MemoryStore, Outcome, StepError, Store, Verb,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// A parcel: a state, and a weight the sender may give.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Parcel {
    state: String,
    #[serde(default)]
    grams: u64,
}

impl Stateful for Parcel {
    fn state(&self) -> &str {
        &self.state
    }

    fn set_state(&mut self, new_state: String) {
        self.state = new_state;
    }
}

fn parcel(state: &str) -> Parcel {
    Parcel {
        state: state.to_string(),
        grams: 0,
    }
}

/// A parcel is sorted at once, which produces a receipt, and waits on the
/// shelf: it is held after 50 milliseconds, and there it stays. A parcel
/// placed in `returned` goes through `sorting`. A signature or a recall is
/// a record of its own, placed in `noted`, which has no way out.
#[rustfmt::skip]
fn post() -> Definition {
    Definition::new()
        .start("sorting")
        .state("sorting")
            .go("shelved")
        .state("shelved")
            .after(Duration::from_millis(50)).go("held")
        .state("held")
        .state("returned")
            .go("sorting")
        .state("noted")
        .consumes("parcel")
        .consumes("signature")
        .consumes("recall")
        .produces("receipt").on_entering("shelved")
}

/// The loom [`post`] makes, built and checked. A posted parcel is placed in
/// `sorting`; a posted signature or recall is placed in `noted`.
fn loom() -> Result<Loom<Parcel>, String> {
    Loom::new(post_parts()?).map_err(|errors| format!("{errors:?}"))
}

/// The parts of [`loom`], before they are built.
fn post_parts() -> Result<LoomParts<Parcel>, String> {
    let mut parts: LoomParts<Parcel> = post()
        .parts("post")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.id = "post::test".to_string();
    parts.manifest.endpoint = "http://post.test".to_string();
    parts.bindings = vec![
        Binding::posted("parcel", "sorting"),
        Binding::posted("signature", "noted"),
        Binding::posted("recall", "noted"),
    ];
    Ok(parts)
}

fn engine() -> Result<Engine<Parcel, MemoryStore<Parcel>>, String> {
    Ok(Engine::new(loom()?, MemoryStore::new()))
}

fn envelope(id: &str, record_type: &str, produced_at: u64, depends_on: &[&str]) -> Envelope {
    Envelope {
        id: id.to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: "inbox".to_string(),
        produced_at,
        depends_on: depends_on.iter().map(|id| (*id).to_string()).collect(),
        record: json!({}),
    }
}

/// A parcel posted under the ID `id`.
fn posted(id: &str) -> Arrival {
    Arrival::handed(envelope(id, "parcel", 10, &[]))
}

/// Where the record `id` is, and since when.
fn stands(store: &MemoryStore<Parcel>, id: &str) -> Option<(String, u64)> {
    let held = store.get(id)?;
    Some((held.record().state.clone(), held.entered_at))
}

fn types(produced: &[Envelope]) -> Vec<&str> {
    produced
        .iter()
        .map(|envelope| envelope.envelope_type.as_str())
        .collect()
}

/// **`LOOM-step`** / **`LOOM-effects`.** One call: what arrived and the time
/// now go in; what was produced, a result for the arrival and the next wake
/// time come out. The record is placed and moved in that step, what it
/// produces on entering its new state is returned, and what was produced is
/// in the store.
#[test]
fn looms_step_takes_arrivals_and_the_time_and_returns_what_was_produced_outcomes_and_wake()
-> TestResult {
    let mut engine = engine()?;

    let stepped = engine.step(&[posted("p1")], &[], 1_000)?;

    assert_eq!(stepped.outcomes, [Outcome::Accepted]);
    assert_eq!(types(&stepped.produced), ["receipt"]);
    assert_eq!(stepped.wake, Some(1_050));
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("shelved".to_string(), 1_000))
    );
    assert_eq!(engine.store().produced(), stepped.produced);
    assert_eq!(engine.loom().manifest().name, "post");
    Ok(())
}

/// **`LOOM-timeout`** / **`LOOM-step`.** A step with nothing in its hand is
/// a timer. Before the wake time it moves nothing and returns the same wake
/// time; at the wake time the record moves, and with every record parked the
/// loom asks for no wake at all.
#[test]
fn looms_timeout_timer_step_moves_what_is_due_and_not_before() -> TestResult {
    let mut engine = engine()?;
    engine.step(&[posted("p1")], &[], 1_000)?;

    let early = engine.step(&[], &[], 1_049)?;
    assert!(early.produced.is_empty() && early.outcomes.is_empty());
    assert_eq!(early.wake, Some(1_050));
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("shelved".to_string(), 1_000))
    );

    let due = engine.step(&[], &[], 1_050)?;
    assert_eq!(due.wake, None);
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("held".to_string(), 1_050))
    );
    Ok(())
}

/// **`LOOM-timeout`.** The wake time a loom returns is the earliest among
/// its records, each counted from its own time of entry.
#[test]
fn looms_timeout_wake_is_the_earliest_among_the_records() -> TestResult {
    let mut engine = engine()?;

    assert_eq!(
        engine.step(&[posted("late")], &[], 1_030)?.wake,
        Some(1_080)
    );
    assert_eq!(
        engine.step(&[posted("early")], &[], 1_040)?.wake,
        Some(1_080)
    );

    let first = engine.step(&[], &[], 1_080)?;
    assert_eq!(first.wake, Some(1_090));
    assert_eq!(
        stands(engine.store(), "late"),
        Some(("held".to_string(), 1_080))
    );
    assert_eq!(
        stands(engine.store(), "early"),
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

    fn holds(&self, id: &str) -> Result<bool, Broken> {
        self.check()?;
        let Ok(holds) = self.inner.holds(id);
        Ok(holds)
    }

    fn named(&self, arrival: &Envelope) -> Result<Option<Held<Parcel>>, Broken> {
        self.check()?;
        let Ok(held) = self.inner.named(arrival);
        self.read.set(self.read.get() + usize::from(held.is_some()));
        Ok(held)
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

    fn append(&mut self, produced: Vec<Envelope>) -> Result<Vec<Envelope>, Broken> {
        self.check()?;
        let Ok(appended) = self.inner.append(produced);
        Ok(appended)
    }

    fn next_wake(&self) -> Result<Option<u64>, Broken> {
        self.check()?;
        let Ok(wake) = self.inner.next_wake();
        Ok(wake)
    }
}

/// **`LOOM-step-record`** / **`LOOM-timeout`.** A loom with only parked
/// records returns that it needs no wake, and stepping it reads no record:
/// the engine asks the store for what is due, and nothing is.
#[test]
fn looms_step_record_parked_loom_needs_no_wake_and_stepping_it_reads_no_record() -> TestResult {
    let mut engine = Engine::new(loom()?, Watched::default());
    let parcels: Vec<Arrival> = (0..100).map(|n| posted(&format!("p{n}"))).collect();
    engine.step(&parcels, &[], 1_000)?;
    assert_eq!(engine.step(&[], &[], 1_050)?.wake, None);

    let store = engine.store();
    assert_eq!(store.inner.len(), 100);
    assert!(store.inner.iter().all(|held| held.record().state == "held"));
    store.read.set(0);

    // A day later, a year later, and at the end of time.
    for now in [86_400_000, 31_536_000_000, u64::MAX] {
        let stepped = engine.step(&[], &[], now)?;
        assert_eq!(stepped.wake, None, "at {now}");
        assert!(stepped.produced.is_empty(), "at {now}");
    }
    assert_eq!(engine.store().read.get(), 0);
    Ok(())
}

/// **`LOOM-entry`.** A record whose `dependsOn` names a held record is
/// placed as a record of its own, and nothing else happens because it
/// arrived: the parcel it names stays where it is, entered when it was, and
/// the step reads no held record at all.
#[test]
fn looms_entry_a_record_that_names_a_held_one_does_not_move_it() -> TestResult {
    let mut engine = Engine::new(loom()?, Watched::default());
    engine.step(&[posted("p1")], &[], 1_000)?;
    assert_eq!(
        stands(&engine.store().inner, "p1"),
        Some(("shelved".to_string(), 1_000))
    );
    engine.store().read.set(0);

    let signed = Arrival::handed(envelope("s1", "signature", 20, &["p1"]));
    let stepped = engine.step(&[signed], &[], 1_020)?;

    assert_eq!(stepped.outcomes, [Outcome::Accepted]);
    assert!(stepped.produced.is_empty());
    assert_eq!(stepped.wake, Some(1_050));
    let store = &engine.store().inner;
    assert_eq!(stands(store, "p1"), Some(("shelved".to_string(), 1_000)));
    assert_eq!(stands(store, "s1"), Some(("noted".to_string(), 1_020)));
    assert_eq!(engine.store().read.get(), 0);
    Ok(())
}

/// **`LOOM-step`.** A store that cannot be read or written is the step's
/// error: the host is told, and nothing is replied to as though it was kept.
#[test]
fn looms_step_store_that_fails_is_the_steps_error() -> TestResult {
    let broken = Watched {
        broken: true,
        ..Watched::default()
    };
    let mut engine = Engine::new(loom()?, broken);

    let Err(error) = engine.step(&[posted("p1")], &[], 1_000) else {
        return Err("a step over a broken store replied".into());
    };
    assert_eq!(error.to_string(), "record store: the store is broken");
    assert!(engine.step(&[], &[], 1_000).is_err());
    assert!(engine.into_store().inner.is_empty());
    Ok(())
}

/// A parcel that cannot be written as JSON: its `Serialize` always fails.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Unprintable {
    state: String,
}

impl Serialize for Unprintable {
    fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("unwritable"))
    }
}

impl Stateful for Unprintable {
    fn state(&self) -> &str {
        &self.state
    }

    fn set_state(&mut self, new_state: String) {
        self.state = new_state;
    }
}

/// **`LOOM-step`.** A record that moves and cannot be written as JSON
/// fails the step with [`StepError::Unwritable`] naming it, and the store
/// holds what it held before: the record where it was, and nothing
/// produced. One sent to `returned` goes to `sorting` producing nothing,
/// and on to `shelved`, which produces a receipt that cannot be written.
#[test]
fn looms_step_record_that_cannot_be_written_fails_the_step_and_keeps_nothing() -> TestResult {
    let mut parts: LoomParts<Unprintable> = post()
        .parts("post")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://post.test".to_string();
    parts.bindings = vec![Binding::posted("parcel", "sorting")];
    let loom = Loom::new(parts).map_err(|errors| format!("{errors:?}"))?;
    let mut engine = Engine::new(loom, MemoryStore::new());
    let back = Arrival::sent(envelope("p1", "parcel", 10, &[]), "returned");
    let stepped = engine.step(&[back], &[], 1_000)?;
    assert!(stepped.produced.is_empty());
    let before = engine.store().get("p1").cloned();
    assert_eq!(
        before.as_ref().map(|held| held.record().state.as_str()),
        Some("sorting")
    );

    let Err(error) = engine.step(&[], &[], 1_000) else {
        return Err("a record that cannot be written was stepped".into());
    };
    let StepError::Unwritable(unwritable) = &error else {
        return Err(format!("not an unwritable record: {error}").into());
    };
    assert_eq!(unwritable.record, "p1");
    assert_eq!(engine.store().get("p1").cloned(), before);
    assert!(engine.store().produced().is_empty());

    // A posted one that cannot be written is not held.
    assert!(engine.step(&[posted("p2")], &[], 1_000).is_err());
    assert_eq!(engine.store().get("p2"), None);
    Ok(())
}

/// **`LOOM-step`** / **`LOOM-weave-reverify`** / **`LOOM-entry`.** Every
/// arrival gets an outcome, in order. One of a type the loom does not consume is
/// refused with a reason that says so and lists what it consumes; one whose
/// record cannot be read is unreadable. Neither is held, and neither costs
/// the step the arrival beside it.
#[test]
fn looms_step_each_arrival_has_an_outcome_and_a_bad_one_costs_nothing_else() -> TestResult {
    let mut engine = engine()?;
    let mut unreadable = envelope("odd", "parcel", 10, &[]);
    unreadable.record = json!({ "grams": "heavy" });
    let arrivals = [
        Arrival::handed(envelope("letter-1", "letter", 10, &[])),
        Arrival::handed(unreadable),
        posted("p1"),
    ];

    let stepped = engine.step(&arrivals, &[], 1_000)?;

    assert_eq!(stepped.outcomes.len(), 3);
    assert_eq!(
        stepped.outcomes[0],
        Outcome::Refused {
            reason: "this loom does not consume \"letter\" records: it consumes [\"parcel\", \"signature\", \"recall\"]"
                .to_string()
        }
    );
    assert!(
        matches!(&stepped.outcomes[1], Outcome::Unreadable(unreadable) if unreadable.envelope == "odd"),
        "{:?}",
        stepped.outcomes[1]
    );
    assert_eq!(stepped.outcomes[2], Outcome::Accepted);
    assert_eq!(engine.store().len(), 1);
    assert!(engine.store().get("p1").is_some());
    Ok(())
}

/// **`LOOM-start`** / **`LOOM-entry`.** A posted record no binding names
/// is placed at the start, with no host to say so; one bound to another
/// state is placed there. Nothing is refused for being bound to no state.
#[test]
fn looms_start_a_record_bound_to_no_state_is_placed_at_the_start() -> TestResult {
    let mut parts = post_parts()?;
    parts.bindings = vec![Binding::posted("signature", "noted")];
    assert_eq!(parts.start, "sorting");
    let mut engine = Engine::new(
        Loom::new(parts).map_err(|errors| format!("{errors:?}"))?,
        MemoryStore::new(),
    );

    let stepped = engine.step(
        &[
            posted("p1"),
            Arrival::handed(envelope("s1", "signature", 10, &[])),
            Arrival::handed(envelope("r1", "recall", 10, &[])),
        ],
        &[],
        1_000,
    )?;

    assert_eq!(stepped.outcomes, [const { Outcome::Accepted }; 3]);
    // Placed at the start, `sorting`, and on to `shelved` at once.
    assert_eq!(
        stands(engine.store(), "p1").map(|(state, _)| state),
        Some("shelved".to_string())
    );
    assert_eq!(
        stands(engine.store(), "s1").map(|(state, _)| state),
        Some("noted".to_string())
    );
    assert_eq!(
        stands(engine.store(), "r1").map(|(state, _)| state),
        Some("shelved".to_string())
    );
    Ok(())
}

/// **`LOOM-side-channel`** / **`LOOM-http-submit`.** A record sent to a
/// state is placed there, whatever the host binds its type to, and takes
/// the first open way out of it as any placed record does; one sent to no
/// state is placed as before. One sent to a state the loom does not have is
/// refused with a reason that names the state, and nothing is held for it,
/// not even under an ID the loom already holds.
#[test]
fn looms_side_channel_an_arrival_sent_to_a_state_is_placed_there() -> TestResult {
    let mut engine = engine()?;

    let stepped = engine.step(
        &[
            Arrival::sent(envelope("p1", "parcel", 10, &[]), "held"),
            Arrival::sent(envelope("p2", "parcel", 10, &[]), "returned"),
            Arrival::sent(envelope("p3", "parcel", 10, &[]), "nowhere"),
            posted("p4"),
            Arrival::sent(envelope("p4", "parcel", 10, &[]), "elsewhere"),
        ],
        &[],
        1_000,
    )?;

    assert_eq!(
        stepped.outcomes,
        [
            Outcome::Accepted,
            Outcome::Accepted,
            Outcome::Refused {
                reason: "\"nowhere\" is not a state the loom has".to_string()
            },
            Outcome::Accepted,
            Outcome::Refused {
                reason: "\"elsewhere\" is not a state the loom has".to_string()
            },
        ]
    );
    // Bound to `sorting`, sent to `held`: placed in `held`, which has no
    // way out.
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("held".to_string(), 1_000))
    );
    // Placed in `returned`, and on to `sorting` at once.
    assert_eq!(
        stands(engine.store(), "p2").map(|(state, _)| state),
        Some("sorting".to_string())
    );
    assert_eq!(stands(engine.store(), "p3"), None);
    assert_eq!(
        stands(engine.store(), "p4").map(|(state, _)| state),
        Some("shelved".to_string())
    );
    assert_eq!(engine.store().len(), 3);
    Ok(())
}

/// **`LOOM-construct`** / **`LOOM-entry`.** A binding may name any state
/// the loom has, the start or another, one that no way out leaves or
/// leads to included; a binding to a state the loom does not have is
/// refused, naming the binding and the state.
#[test]
fn looms_construct_a_binding_to_a_state_the_loom_does_not_have_is_refused() -> TestResult {
    let mut parts = post_parts()?;
    parts.bindings = vec![
        Binding::posted("parcel", "held"),
        Binding::posted("signature", "noted"),
        Binding::posted("recall", "nowhere"),
    ];
    let Err(errors) = Loom::new(parts) else {
        return Err("a binding to a state the loom does not have was built".into());
    };

    assert_eq!(
        errors,
        [ConstructionError::NotAnEntryState {
            source: Source::Posted,
            record_type: "recall".to_string(),
            state: "nowhere".to_string(),
        }]
    );
    assert_eq!(
        errors[0].to_string(),
        "posted: \"recall\" records are bound to \"nowhere\", which is not a state the loom has"
    );
    Ok(())
}

/// **`LOOM-arrival`** / **`LOOM-host`.** Stepping the same arrival twice
/// leaves what stepping it once left, and a host may step more often than it
/// needs to: neither changes where a record ends up or what was produced.
#[test]
fn looms_arrival_same_arrival_twice_and_extra_steps_change_nothing() -> TestResult {
    let mut once = engine()?;
    once.step(&[posted("p1")], &[], 1_000)?;
    once.step(&[], &[], 1_050)?;

    let mut often = engine()?;
    let first = often.step(&[posted("p1"), posted("p1")], &[], 1_000)?;
    assert_eq!(first.outcomes, [Outcome::Accepted, Outcome::Accepted]);
    assert_eq!(types(&first.produced), ["receipt"]);
    for now in [1_000, 1_001, 1_020] {
        let again = often.step(&[posted("p1")], &[], now)?;
        assert_eq!(again.outcomes, [Outcome::Accepted]);
        assert!(again.produced.is_empty(), "at {now}");
        often.step(&[], &[], now)?;
    }
    often.step(&[], &[], 1_050)?;
    often.step(&[], &[], 1_050)?;

    assert_eq!(often.store().len(), 1);
    assert_eq!(stands(often.store(), "p1"), stands(once.store(), "p1"));
    assert_eq!(often.store().produced(), once.store().produced());
    Ok(())
}

/// **`LOOM-ladder`.** At most one transition for a record each time its ways
/// out are tried. A parcel sent to `returned` is placed there and goes
/// to `sorting`, and the step returns `now` as the wake time; the next step
/// takes it on.
#[test]
fn looms_ladder_one_transition_for_each_record_in_a_step() -> TestResult {
    let mut engine = engine()?;
    let back = Arrival::sent(envelope("p1", "parcel", 20, &[]), "returned");

    let stepped = engine.step(&[back], &[], 2_000)?;
    assert_eq!(stepped.wake, Some(2_000));
    assert!(stepped.produced.is_empty());
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("sorting".to_string(), 2_000))
    );

    let next = engine.step(&[], &[], 2_000)?;
    assert_eq!(types(&next.produced), ["receipt"]);
    assert_eq!(next.wake, Some(2_050));
    Ok(())
}

/// **`LOOM-envelope-poll`.** `producedAt` is the poll cursor, so it only
/// goes up: across steps at the same time, and when the clock handed in goes
/// back.
#[test]
fn looms_envelope_produced_at_only_goes_up() -> TestResult {
    let mut engine = engine()?;
    let mut stamps = Vec::new();
    for (id, now) in [("a", 5_000), ("b", 5_000), ("c", 1_000)] {
        let stepped = engine.step(&[posted(id)], &[], now)?;
        stamps.extend(stepped.produced.iter().map(|envelope| envelope.produced_at));
    }
    assert_eq!(stamps, [5_000, 5_001, 5_002]);
    assert_eq!(engine.store().produced().len(), 3);
    Ok(())
}

/// **`LOOM-timeout`.** A record a loom starts with is held as it is, in the
/// state it carries, and is looked at by the first step. A second under the
/// same ID is not taken. The store reads and writes as JSON with each
/// record's time of entry and wake time, so a store written to a file and
/// read back still waits from the same moment.
#[test]
fn looms_timeout_store_keeps_time_of_entry_and_wake_through_being_stored() -> TestResult {
    let mut store = MemoryStore::new();
    assert!(store.is_empty());
    assert!(store.insert("p1", parcel("shelved"), 4_000));
    assert!(!store.insert("p1", parcel("sorting"), 9_000));
    assert_eq!(store.len(), 1);
    assert_eq!(store.wake("nobody"), None);

    let mut engine = Engine::new(loom()?, store);
    assert_eq!(engine.step(&[], &[], 4_010)?.wake, Some(4_050));
    assert_eq!(engine.store().wake("p1"), Some(4_050));

    let path = std::env::temp_dir().join(format!("loom-store-{}.json", std::process::id()));
    std::fs::write(&path, serde_json::to_vec(engine.store())?)?;
    let read = std::fs::read(&path);
    std::fs::remove_file(&path)?;
    let reopened: MemoryStore<Parcel> = serde_json::from_slice(&read?)?;
    assert_eq!(
        stands(&reopened, "p1"),
        Some(("shelved".to_string(), 4_000))
    );

    let mut engine = Engine::new(loom()?, reopened);
    assert_eq!(engine.step(&[], &[], 4_049)?.wake, Some(4_050));
    assert_eq!(engine.step(&[], &[], 4_050)?.wake, None);
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("held".to_string(), 4_050))
    );
    let _: Value = serde_json::to_value(engine.store())?;
    Ok(())
}

/// **`LOOM-step`** / **`LOOM-exit`.** In one step, beside an arrival, the
/// host tells of four endings, by number: one no record holds, one that
/// ended a way no way out is written for, one that passed, and the same
/// again, for a stay its record has just left. The second lets its record
/// go (`LOOM-gone`), the third moves its record, and the rest change
/// nothing. `shelved` keeps its timeout: beside a command only `after`
/// stands.
#[test]
fn looms_exit_step_shows_each_ended_command_to_its_stay_only() -> TestResult {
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
        exited: Some(Exited::Passed),
    });
    let mut engine = Engine::new(
        Loom::new(parts).map_err(|e| format!("{e:?}"))?,
        MemoryStore::new(),
    );
    let first = engine.step(&[posted("p1"), posted("p2")], &[], 1_000)?;
    let numbers: Vec<u64> = first.started.iter().map(|s| s.number).collect();
    assert_eq!(numbers, [1, 2]);
    let ended = |number: u64, exited: Exited| Ended {
        number,
        exited,
        printed: Vec::new(),
    };
    let second = engine.step(
        &[posted("p3")],
        &[
            ended(99, Exited::Passed),
            ended(2, Exited::Failed),
            ended(1, Exited::Passed),
            ended(1, Exited::Passed),
        ],
        1_010,
    )?;

    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("collected".to_string(), 1_010))
    );
    assert_eq!(stands(engine.store(), "p2"), None);
    assert_eq!(second.gone, ["shelved"]);
    let numbers: Vec<u64> = second.started.iter().map(|s| s.number).collect();
    assert_eq!(numbers, [3]);
    Ok(())
}
