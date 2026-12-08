//! **`LOOM-step`.** A loom stepped by hand: an engine, a store in memory and
//! a clock the test holds. Nothing here sleeps, polls or listens.

use std::cell::Cell;
use std::error::Error;
use std::fmt;
use std::time::Duration;

use loom_core::{Envelope, Stateful};
use loom_engine::construct::{Loom, LoomParts};
use loom_engine::define::Definition;
use loom_engine::{Answer, Arrival, Engine, Held, MemoryStore, Store};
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

/// A parcel is sorted at once, which names two effects and produces a
/// receipt, waits 50 milliseconds on the shelf, and is then held. One that
/// comes back from the depot is placed in `returned`, and goes through
/// `sorting` again.
#[rustfmt::skip]
fn post() -> Definition {
    Loom::define("post")
        .enters_at("sorting")
        .state("sorting")
            .go("shelved").effects(["weigh", "label"])
        .state("shelved")
            .after(Duration::from_millis(50)).go("held")
        .state("returned")
            .go("sorting")
        .enters("depot", "returned")
        .consumes("parcel")
        .consumes("return")
        .produces("receipt").on_entering("shelved")
}

/// The loom [`post`] makes, built and checked.
fn loom() -> Result<Loom<Parcel>, String> {
    let mut parts: LoomParts<Parcel> = post().parts().map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.id = "post::test".to_string();
    parts.manifest.endpoint = "http://post.test".to_string();
    parts.effects = vec!["weigh".to_string(), "label".to_string()];
    Loom::new(parts).map_err(|errors| format!("{errors:?}"))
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

fn arrived(id: &str) -> Arrival {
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
/// now go in; what was produced, an answer for the arrival and the next wake
/// time come out. The record is placed and moved in that step, the effects
/// its way out names are returned in declaration order and not performed,
/// and what was produced is in the store.
#[test]
fn looms_step_takes_arrivals_and_the_time_and_answers_produced_answers_and_wake() -> TestResult {
    let mut engine = engine()?;

    let stepped = engine.step(&[arrived("p1")], 1_000)?;

    assert_eq!(stepped.answers, [Answer::Accepted]);
    assert_eq!(types(&stepped.produced), ["weigh", "label", "receipt"]);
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
/// a timer. Before the wake time it moves nothing and answers the same wake
/// time; at the wake time the record moves, and with every record parked the
/// loom asks for no wake at all.
#[test]
fn looms_timeout_timer_step_moves_what_is_due_and_not_before() -> TestResult {
    let mut engine = engine()?;
    engine.step(&[arrived("p1")], 1_000)?;

    let early = engine.step(&[], 1_049)?;
    assert!(early.produced.is_empty() && early.answers.is_empty());
    assert_eq!(early.wake, Some(1_050));
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("shelved".to_string(), 1_000))
    );

    let due = engine.step(&[], 1_050)?;
    assert_eq!(due.wake, None);
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("held".to_string(), 1_050))
    );
    Ok(())
}

/// **`LOOM-timeout`.** The wake time a loom answers is the earliest among
/// its records, each counted from its own time of entry.
#[test]
fn looms_timeout_wake_is_the_earliest_among_the_records() -> TestResult {
    let mut engine = engine()?;

    assert_eq!(engine.step(&[arrived("late")], 1_030)?.wake, Some(1_080));
    assert_eq!(engine.step(&[arrived("early")], 1_040)?.wake, Some(1_080));

    let first = engine.step(&[], 1_080)?;
    assert_eq!(first.wake, Some(1_090));
    assert_eq!(
        stands(engine.store(), "late"),
        Some(("held".to_string(), 1_080))
    );
    assert_eq!(
        stands(engine.store(), "early"),
        Some(("shelved".to_string(), 1_040))
    );
    assert_eq!(engine.step(&[], 1_090)?.wake, None);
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

    fn about(&self, arrival: &Envelope) -> Result<Option<Held<Parcel>>, Broken> {
        self.check()?;
        let Ok(held) = self.inner.about(arrival);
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
/// records answers that it needs no wake, and stepping it reads no record:
/// the engine asks the store for what is due, and nothing is.
#[test]
fn looms_step_record_parked_loom_needs_no_wake_and_stepping_it_reads_no_record() -> TestResult {
    let mut engine = Engine::new(loom()?, Watched::default());
    let parcels: Vec<Arrival> = (0..100).map(|n| arrived(&format!("p{n}"))).collect();
    engine.step(&parcels, 1_000)?;
    assert_eq!(engine.step(&[], 1_050)?.wake, None);

    let store = engine.store();
    assert_eq!(store.inner.len(), 100);
    assert!(store.inner.iter().all(|held| held.record().state == "held"));
    store.read.set(0);

    // A day later, a year later, and at the end of time.
    for now in [86_400_000, 31_536_000_000, u64::MAX] {
        let stepped = engine.step(&[], now)?;
        assert_eq!(stepped.wake, None, "at {now}");
        assert!(stepped.produced.is_empty(), "at {now}");
    }
    assert_eq!(engine.store().read.get(), 0);
    Ok(())
}

/// **`LOOM-step`.** A store that cannot be read or written is the step's
/// error: the host is told, and nothing is answered as though it was kept.
#[test]
fn looms_step_store_that_fails_is_the_steps_error() -> TestResult {
    let broken = Watched {
        broken: true,
        ..Watched::default()
    };
    let mut engine = Engine::new(loom()?, broken);

    let Err(error) = engine.step(&[arrived("p1")], 1_000) else {
        return Err("a step over a broken store answered".into());
    };
    assert_eq!(error.to_string(), "the store is broken");
    assert!(engine.step(&[], 1_000).is_err());
    assert!(engine.into_store().inner.is_empty());
    Ok(())
}

/// **`LOOM-step`** / **`LOOM-weave-reverify`.** Every arrival is answered, in
/// order. One of a type the loom does not consume is the gate's error; one
/// whose record cannot be read is unreadable; neither is held, and neither
/// costs the step the arrival beside it.
#[test]
fn looms_step_each_arrival_is_answered_and_a_bad_one_costs_nothing_else() -> TestResult {
    let mut engine = engine()?;
    let mut unreadable = envelope("odd", "parcel", 10, &[]);
    unreadable.record = json!({ "grams": "heavy" });
    let arrivals = [
        Arrival::handed(envelope("letter-1", "letter", 10, &[])),
        Arrival::handed(unreadable),
        arrived("p1"),
    ];

    let stepped = engine.step(&arrivals, 1_000)?;

    assert_eq!(stepped.answers.len(), 3);
    assert_eq!(
        stepped.answers[0],
        Answer::Refused {
            reason: "no transition from \"letter\" on event \"letter\"".to_string()
        }
    );
    assert!(
        matches!(&stepped.answers[1], Answer::Unreadable(unreadable) if unreadable.envelope == "odd"),
        "{:?}",
        stepped.answers[1]
    );
    assert_eq!(stepped.answers[2], Answer::Accepted);
    assert_eq!(engine.store().len(), 1);
    assert!(engine.store().get("p1").is_some());
    Ok(())
}

/// **`LOOM-arrival`** / **`LOOM-host`.** Stepping the same arrival twice
/// leaves what stepping it once left, and a host may step more often than it
/// needs to: neither changes where a record ends up or what was produced.
#[test]
fn looms_arrival_same_arrival_twice_and_extra_steps_change_nothing() -> TestResult {
    let mut once = engine()?;
    once.step(&[arrived("p1")], 1_000)?;
    once.step(&[], 1_050)?;

    let mut often = engine()?;
    let first = often.step(&[arrived("p1"), arrived("p1")], 1_000)?;
    assert_eq!(first.answers, [Answer::Accepted, Answer::Accepted]);
    assert_eq!(types(&first.produced), ["weigh", "label", "receipt"]);
    for now in [1_000, 1_001, 1_020] {
        let again = often.step(&[arrived("p1")], now)?;
        assert_eq!(again.answers, [Answer::Accepted]);
        assert!(again.produced.is_empty(), "at {now}");
        often.step(&[], now)?;
    }
    often.step(&[], 1_050)?;
    often.step(&[], 1_050)?;

    assert_eq!(often.store().len(), 1);
    assert_eq!(stands(often.store(), "p1"), stands(once.store(), "p1"));
    assert_eq!(often.store().produced(), once.store().produced());
    Ok(())
}

/// **`LOOM-ladder`.** At most one transition for each record in a step. A
/// record that comes back is placed in `returned` and goes to `sorting`, and
/// the step answers `now` as the wake time; the next step takes it on. Two
/// arrivals about one record in one step place it twice and move it once.
#[test]
fn looms_ladder_one_transition_for_each_record_in_a_step() -> TestResult {
    let mut engine = engine()?;
    engine.step(&[arrived("p1")], 1_000)?;
    let back = |id: &str, produced_at| {
        Arrival::polled(envelope(id, "return", produced_at, &["p1"]), "depot")
    };

    let stepped = engine.step(&[back("p1::back", 20)], 2_000)?;
    assert_eq!(stepped.wake, Some(2_000));
    assert!(stepped.produced.is_empty());
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("sorting".to_string(), 2_000))
    );

    let next = engine.step(&[], 2_000)?;
    assert_eq!(types(&next.produced), ["weigh", "label", "receipt"]);
    assert_eq!(next.wake, Some(2_050));

    // Twice in one step: placed, moved, placed again, and not moved again.
    let twice = engine.step(&[back("p1::again", 30), back("p1::again", 31)], 3_000)?;
    assert_eq!(twice.answers, [Answer::Accepted, Answer::Accepted]);
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("returned".to_string(), 3_000))
    );
    assert_eq!(twice.wake, Some(3_000));
    assert_eq!(engine.store().len(), 1);
    Ok(())
}

/// **`LOOM-entry`.** What depends on an envelope a record produced is about
/// that record: an arrival that names `p1::receipt` in `dependsOn` is placed
/// on `p1`. So is one that depends on an envelope placed on it before.
#[test]
fn looms_entry_arrival_about_what_a_record_produced_is_about_the_record() -> TestResult {
    let mut engine = engine()?;
    engine.step(&[arrived("p1")], 1_000)?;

    let about_receipt =
        Arrival::polled(envelope("claim-1", "return", 20, &["p1::receipt"]), "depot");
    engine.step(&[about_receipt], 2_000)?;
    assert_eq!(engine.store().len(), 1);
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("sorting".to_string(), 2_000))
    );

    let about_claim = Arrival::polled(envelope("claim-2", "return", 30, &["claim-1"]), "depot");
    engine.step(&[about_claim], 2_500)?;
    assert_eq!(engine.store().len(), 1);
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("sorting".to_string(), 2_500))
    );
    Ok(())
}

/// **`LOOM-envelope-poll`.** `producedAt` is the poll cursor, so it only
/// goes up: across the envelopes of one step, across steps at the same time,
/// and when the clock handed in goes back. A record that enters a state
/// again produces its envelope again under the same ID, and the latest is
/// the one kept.
#[test]
fn looms_envelope_produced_at_only_goes_up() -> TestResult {
    let mut engine = engine()?;
    let mut stamps = Vec::new();
    for (id, now) in [("a", 5_000), ("b", 5_000), ("c", 1_000)] {
        let stepped = engine.step(&[arrived(id)], now)?;
        stamps.extend(stepped.produced.iter().map(|envelope| envelope.produced_at));
    }
    assert_eq!(stamps, (5_000..5_009).collect::<Vec<u64>>());
    assert_eq!(engine.store().produced().len(), 9);

    let back = Arrival::polled(envelope("a::back", "return", 20, &["a"]), "depot");
    engine.step(&[back], 9_000)?;
    engine.step(&[], 9_000)?;
    let produced = engine.store().produced();
    assert_eq!(produced.len(), 9);
    let receipt = produced
        .iter()
        .find(|envelope| envelope.id == "a::receipt")
        .ok_or("no receipt")?;
    assert_eq!(receipt.produced_at, 9_002);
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
    assert_eq!(engine.step(&[], 4_010)?.wake, Some(4_050));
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
    assert_eq!(engine.step(&[], 4_049)?.wake, Some(4_050));
    assert_eq!(engine.step(&[], 4_050)?.wake, None);
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("held".to_string(), 4_050))
    );
    let _: Value = serde_json::to_value(engine.store())?;
    Ok(())
}
