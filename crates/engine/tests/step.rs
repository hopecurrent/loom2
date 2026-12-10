//! **`LOOM-step`.** A loom stepped by hand: an engine, a store in memory and
//! a clock the test holds. Nothing here sleeps, polls or listens.

use std::cell::Cell;
use std::error::Error;
use std::fmt;
use std::time::Duration;

use loom_core::{Envelope, Exited, Stateful, Transition};
use loom_engine::construct::{Binding, ConstructionError, Loom, LoomParts, Source};
use loom_engine::define::{Definition, arrived as a, input};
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

/// A parcel is sorted at once, which names two effects and produces a
/// receipt, and waits on the shelf: it is collected when a signature for it
/// arrives, and held after 50 milliseconds otherwise. A held parcel is
/// sorted again when a recall for it arrives. A parcel placed in `returned`
/// goes through `sorting`. A signature or a recall is a record of its own,
/// placed in `noted`, which has no way out.
#[rustfmt::skip]
fn post() -> Definition {
    Definition::new()
        .start("sorting")
        .state("sorting")
            .go("shelved").run("weigh", []).run("label", [])
        .state("shelved")
            .when(a("signature")).go("collected")
            .after(Duration::from_millis(50)).go("held")
        .state("held")
            .when(a("recall")).go("sorting")
        .state("returned")
            .go("sorting")
        .state("noted")
        .consumes("parcel")
        .consumes("signature")
        .consumes("recall")
        .produces("receipt").on_entering("shelved")
}

/// The address of the depot, an upstream.
const DEPOT: &str = "http://depot.test";

/// The loom [`post`] makes, built and checked. A posted parcel is placed in
/// `sorting` and one from the depot in `returned`; a posted signature or
/// recall is placed in `noted`.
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
    parts.effects = vec!["weigh".to_string(), "label".to_string()];
    parts.upstreams = vec![DEPOT.to_string()];
    parts.bindings = vec![
        Binding::posted("parcel", "sorting"),
        Binding::posted("signature", "noted"),
        Binding::posted("recall", "noted"),
        Binding::upstream(DEPOT, "parcel", "returned"),
    ];
    Ok(parts)
}

fn engine() -> Result<Engine<Parcel, MemoryStore<Parcel>>, String> {
    Ok(Engine::new(loom()?, MemoryStore::new()))
}

fn envelope(id: &str, record_type: &str, produced_at: u64, depends_on: &[&str]) -> Envelope {
    Envelope {
        input: None,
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

/// A record of `record_type` from the desk, naming the envelopes in
/// `depends_on`.
fn from_desk(id: &str, record_type: &str, depends_on: &[&str]) -> Arrival {
    let mut envelope = envelope(id, record_type, 20, depends_on);
    envelope.produced_by = "desk".to_string();
    envelope.record = json!({ "grams": 900, "state": "sorting" });
    Arrival::handed(envelope)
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
/// time come out. The record is placed and moved in that step, the effects
/// its way out names are returned in declaration order and not performed,
/// and what was produced is in the store.
#[test]
fn looms_step_takes_arrivals_and_the_time_and_returns_what_was_produced_outcomes_and_wake()
-> TestResult {
    let mut engine = engine()?;

    let stepped = engine.step(&[arrived("p1")], &[], 1_000)?;

    assert_eq!(stepped.outcomes, [Outcome::Accepted]);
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
/// a timer. Before the wake time it moves nothing and returns the same wake
/// time; at the wake time the record moves, and with every record parked the
/// loom asks for no wake at all.
#[test]
fn looms_timeout_timer_step_moves_what_is_due_and_not_before() -> TestResult {
    let mut engine = engine()?;
    engine.step(&[arrived("p1")], &[], 1_000)?;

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
        engine.step(&[arrived("late")], &[], 1_030)?.wake,
        Some(1_080)
    );
    assert_eq!(
        engine.step(&[arrived("early")], &[], 1_040)?.wake,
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
    let parcels: Vec<Arrival> = (0..100).map(|n| arrived(&format!("p{n}"))).collect();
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

/// **`LOOM-step`.** A store that cannot be read or written is the step's
/// error: the host is told, and nothing is replied to as though it was kept.
#[test]
fn looms_step_store_that_fails_is_the_steps_error() -> TestResult {
    let broken = Watched {
        broken: true,
        ..Watched::default()
    };
    let mut engine = Engine::new(loom()?, broken);

    let Err(error) = engine.step(&[arrived("p1")], &[], 1_000) else {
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
/// produced. One from the depot goes to `sorting` producing nothing; the
/// way out of `sorting` runs effects, which cannot be written.
#[test]
fn looms_step_record_that_cannot_be_written_fails_the_step_and_keeps_nothing() -> TestResult {
    let mut parts: LoomParts<Unprintable> = post()
        .parts("post")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://post.test".to_string();
    parts.effects = vec!["weigh".to_string(), "label".to_string()];
    parts.upstreams = vec![DEPOT.to_string()];
    parts.bindings = vec![
        Binding::posted("parcel", "sorting"),
        Binding::upstream(DEPOT, "parcel", "returned"),
    ];
    let loom = Loom::new(parts).map_err(|errors| format!("{errors:?}"))?;
    let mut engine = Engine::new(loom, MemoryStore::new());
    let back = Arrival::polled(envelope("p1", "parcel", 10, &[]), DEPOT);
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
    assert!(engine.step(&[arrived("p2")], &[], 1_000).is_err());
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
        arrived("p1"),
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
/// state is placed there, and a record polled from an upstream no binding
/// names is placed at the start too. Nothing is refused for being bound to
/// no state.
#[test]
fn looms_start_a_record_bound_to_no_state_is_placed_at_the_start() -> TestResult {
    let mut parts = post_parts()?;
    parts.bindings = vec![
        Binding::posted("signature", "noted"),
        Binding::upstream(DEPOT, "parcel", "returned"),
    ];
    assert_eq!(parts.start, "sorting");
    let mut engine = Engine::new(
        Loom::new(parts).map_err(|errors| format!("{errors:?}"))?,
        MemoryStore::new(),
    );

    let stepped = engine.step(
        &[
            arrived("p1"),
            Arrival::handed(envelope("s1", "signature", 10, &[])),
            Arrival::polled(envelope("p2", "parcel", 10, &[]), DEPOT),
            Arrival::polled(envelope("r1", "recall", 10, &[]), DEPOT),
        ],
        &[],
        1_000,
    )?;

    assert_eq!(stepped.outcomes, [const { Outcome::Accepted }; 4]);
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
        stands(engine.store(), "p2").map(|(state, _)| state),
        Some("sorting".to_string())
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
            arrived("p4"),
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
    // way out open without a recall.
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
        Binding::upstream(DEPOT, "parcel", "sorting"),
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
    once.step(&[arrived("p1")], &[], 1_000)?;
    once.step(&[], &[], 1_050)?;

    let mut often = engine()?;
    let first = often.step(&[arrived("p1"), arrived("p1")], &[], 1_000)?;
    assert_eq!(first.outcomes, [Outcome::Accepted, Outcome::Accepted]);
    assert_eq!(types(&first.produced), ["weigh", "label", "receipt"]);
    for now in [1_000, 1_001, 1_020] {
        let again = often.step(&[arrived("p1")], &[], now)?;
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
/// out are tried. A parcel from the depot is placed in `returned` and goes
/// to `sorting`, and the step returns `now` as the wake time; the next step
/// takes it on.
#[test]
fn looms_ladder_one_transition_for_each_record_in_a_step() -> TestResult {
    let mut engine = engine()?;
    let back = Arrival::polled(envelope("p1", "parcel", 20, &[]), DEPOT);

    let stepped = engine.step(&[back], &[], 2_000)?;
    assert_eq!(stepped.wake, Some(2_000));
    assert!(stepped.produced.is_empty());
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("sorting".to_string(), 2_000))
    );

    let next = engine.step(&[], &[], 2_000)?;
    assert_eq!(types(&next.produced), ["weigh", "label", "receipt"]);
    assert_eq!(next.wake, Some(2_050));
    Ok(())
}

/// The record held under `id`, as JSON text, without its state: its data.
fn data(store: &MemoryStore<Parcel>, id: &str) -> Result<String, Box<dyn Error>> {
    let held = store.get(id).ok_or("no such record")?;
    let mut record = serde_json::to_value(held.record())?;
    if let Some(fields) = record.as_object_mut() {
        fields.remove("state");
    }
    Ok(serde_json::to_string(&record)?)
}

/// **`LOOM-input`** / **`LOOM-entry`.** A held record with a way out that
/// listens moves when a record naming it arrives, and its data is byte for
/// byte what it was. The arrival is a record of its own: held under its own
/// ID, in its entry state, with its own fields. Nothing of either is written
/// to the other.
#[test]
fn looms_input_arrival_moves_the_record_it_names_and_is_held_as_its_own() -> TestResult {
    let mut engine = engine()?;
    let mut parcel = envelope("p1", "parcel", 10, &[]);
    parcel.record = json!({ "grams": 7 });
    engine.step(&[Arrival::handed(parcel)], &[], 1_000)?;
    let before = data(engine.store(), "p1")?;
    assert_eq!(before, r#"{"grams":7}"#);

    let stepped = engine.step(&[from_desk("s1", "signature", &["p1"])], &[], 1_020)?;

    assert_eq!(stepped.outcomes, [Outcome::Accepted]);
    assert!(stepped.produced.is_empty());
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("collected".to_string(), 1_020))
    );
    assert_eq!(data(engine.store(), "p1")?, before);
    assert_eq!(
        stands(engine.store(), "s1"),
        Some(("noted".to_string(), 1_020))
    );
    assert_eq!(data(engine.store(), "s1")?, r#"{"grams":900}"#);
    let signature = engine.store().get("s1").ok_or("no signature")?;
    assert_eq!(signature.envelope.envelope_type, "signature");
    assert_eq!(signature.names.as_deref(), Some("p1"));
    assert_eq!(engine.store().get("p1").ok_or("no parcel")?.names, None);
    assert_eq!(engine.store().len(), 2);
    // Both are parked: the timeout the parcel left is not waited for.
    assert_eq!(stepped.wake, None);
    Ok(())
}

/// **`LOOM-input`.** An arrival for a record whose state has no way out that
/// listens for it moves nothing, and the arrival is held. A record that
/// passes through such a state misses what arrives at that moment: the
/// signature is not shown again when the parcel is back on the shelf.
#[test]
fn looms_input_arrival_for_a_record_that_is_not_listening_moves_nothing_and_is_held() -> TestResult
{
    let mut engine = engine()?;
    engine.step(&[arrived("p1")], &[], 1_000)?;
    engine.step(&[], &[], 1_050)?;
    let held = stands(engine.store(), "p1");
    assert_eq!(held, Some(("held".to_string(), 1_050)));

    // `held` listens for a recall, not for a signature.
    let stepped = engine.step(&[from_desk("s1", "signature", &["p1"])], &[], 1_060)?;

    assert_eq!(stepped.outcomes, [Outcome::Accepted]);
    assert_eq!(stands(engine.store(), "p1"), held);
    assert_eq!(
        stands(engine.store(), "s1"),
        Some(("noted".to_string(), 1_060))
    );

    // A recall puts the parcel back on the shelf, where a signature would
    // move it; the one that came too early stays where it is.
    engine.step(&[from_desk("r1", "recall", &["p1"])], &[], 1_070)?;
    engine.step(&[], &[], 1_070)?;
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("shelved".to_string(), 1_070))
    );
    engine.step(&[], &[], 1_080)?;
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("shelved".to_string(), 1_070))
    );
    Ok(())
}

/// **`LOOM-arrival`.** The same arrival twice moves nothing the second
/// time: its ID is held, so no step is taken and it is shown to no record,
/// though the record it names is listening again. No list of what arrived
/// is kept on any record: a held record is its envelope, its time of entry
/// and, when it names one, the record it names.
#[test]
fn looms_arrival_same_identity_again_is_shown_to_nothing_and_no_list_is_kept() -> TestResult {
    let mut engine = engine()?;
    engine.step(&[arrived("p1")], &[], 1_000)?;
    engine.step(&[], &[], 1_050)?;
    let signature = from_desk("s1", "signature", &["p1"]);
    engine.step(std::slice::from_ref(&signature), &[], 1_060)?;
    engine.step(&[from_desk("r1", "recall", &["p1"])], &[], 1_070)?;
    engine.step(&[], &[], 1_070)?;
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("shelved".to_string(), 1_070))
    );
    let before = serde_json::to_value(engine.store())?;

    // The parcel is on the shelf, where a signature moves it. This one
    // arrived before, and changing what it says does not make it another.
    let mut changed = signature.clone();
    changed.envelope.produced_at = 99;
    changed.envelope.record = json!({ "grams": 1 });
    let again = engine.step(&[signature, changed], &[], 1_080)?;

    assert_eq!(again.outcomes, [Outcome::Accepted, Outcome::Accepted]);
    assert!(again.produced.is_empty());
    assert_eq!(serde_json::to_value(engine.store())?, before);
    for held in engine.store().iter() {
        let kept = serde_json::to_value(held)?;
        let keys: Vec<&str> = kept
            .as_object()
            .map(|held| held.keys().map(String::as_str).collect())
            .unwrap_or_default();
        let mut expected = vec!["entered_at", "envelope"];
        if held.names.is_some() {
            expected.push("names");
        }
        assert_eq!(keys, expected, "{}", held.id());
    }

    // A signature under a new ID is another record, and does move it.
    engine.step(&[from_desk("s2", "signature", &["p1"])], &[], 1_090)?;
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("collected".to_string(), 1_090))
    );
    Ok(())
}

/// **`LOOM-input`.** Naming something a record produced names that record:
/// an arrival that depends on `p1::receipt::1000` has `p1` as the record it names.
/// A record that names one is a reply, and naming a reply names the record
/// the reply was to: the second signature depends on the first, and is
/// shown to `p1`. Each hop is one key the store wrote down, so no chain is
/// walked. An arrival that names nothing the loom holds is shown to nothing.
#[test]
fn looms_input_naming_what_a_record_produced_names_the_record() -> TestResult {
    let mut engine = engine()?;
    engine.step(&[arrived("p1"), arrived("p2")], &[], 1_000)?;
    let names = |engine: &Engine<Parcel, MemoryStore<Parcel>>, id: &str| {
        engine.store().get(id).and_then(|held| held.names.clone())
    };

    // One hop: the receipt was produced by `p1`.
    engine.step(
        &[from_desk("s1", "signature", &["p1::receipt::1000"])],
        &[],
        1_010,
    )?;
    assert_eq!(names(&engine, "s1").as_deref(), Some("p1"));
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("collected".to_string(), 1_010))
    );
    assert_eq!(
        stands(engine.store(), "p2"),
        Some(("shelved".to_string(), 1_000))
    );

    // A reply to a reply: `s1` names `p1`, so naming `s1` names `p1`.
    engine.step(&[from_desk("s2", "signature", &["s1"])], &[], 1_020)?;
    assert_eq!(names(&engine, "s2").as_deref(), Some("p1"));

    // The first of `dependsOn` the loom knows is the one named.
    let both = from_desk("s3", "signature", &["elsewhere", "p2::receipt::1000", "p1"]);
    engine.step(&[both], &[], 1_030)?;
    assert_eq!(names(&engine, "s3").as_deref(), Some("p2"));
    assert_eq!(
        stands(engine.store(), "p2"),
        Some(("collected".to_string(), 1_030))
    );

    // Nothing known, and a record naming itself: shown to nothing.
    engine.step(
        &[
            from_desk("s4", "signature", &["nobody"]),
            from_desk("s5", "signature", &["s5"]),
        ],
        &[],
        1_040,
    )?;
    assert_eq!(names(&engine, "s4"), None);
    assert_eq!(names(&engine, "s5"), None);
    assert_eq!(engine.store().len(), 7);
    Ok(())
}

/// **`LOOM-input`** / **`LOOM-ladder`.** Two arrivals in one step that name
/// one record are each shown to it, in order: each is one try of its ways
/// out. The timer of that step does not try a record again that an input
/// has moved in it.
#[test]
fn looms_input_two_arrivals_naming_one_record_are_each_shown_to_it() -> TestResult {
    let mut engine = engine()?;
    engine.step(&[arrived("p1")], &[], 1_000)?;
    engine.step(&[], &[], 1_050)?;

    // A recall, then a parcel: `p1` is recalled into `sorting`, which has
    // an open way out, and is not moved on by this step's timer.
    let stepped = engine.step(&[from_desk("r1", "recall", &["p1"])], &[], 1_060)?;
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("sorting".to_string(), 1_060))
    );
    assert_eq!(stepped.wake, Some(1_060));
    engine.step(&[], &[], 1_060)?;

    // A signature and a recall together: the signature collects it, and the
    // recall finds it in a state that does not listen for one.
    engine.step(
        &[
            from_desk("s1", "signature", &["p1"]),
            from_desk("r2", "recall", &["p1"]),
        ],
        &[],
        1_070,
    )?;
    assert_eq!(
        stands(engine.store(), "p1"),
        Some(("collected".to_string(), 1_070))
    );
    Ok(())
}

/// **`LOOM-input`.** A posted record that names a held one is its input for
/// one step: a way out that waits for `arrived("answer")` and
/// `input("yes")` moves the held question when the answer says yes, and not
/// when it says no. Each answer is held as a record of its own.
#[test]
fn looms_input_posted_record_naming_a_held_one_moves_it_by_arrived_and_input() -> TestResult {
    #[rustfmt::skip]
    let desk = Definition::new()
        .start("asked")
        .state("asked")
            .when(a("answer").and(input("yes"))).go("agreed")
        .state("agreed")
        .state("noted")
        .consumes("question")
        .consumes("answer");
    let mut parts: LoomParts<Value> = desk.parts("desk").map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://desk.test".to_string();
    parts.bindings = vec![
        Binding::posted("question", "asked"),
        Binding::posted("answer", "noted"),
    ];
    let loom = Loom::new(parts).map_err(|errors| format!("{errors:?}"))?;
    let mut engine = Engine::new(loom, MemoryStore::new());
    let state = |engine: &Engine<Value, MemoryStore<Value>>, id: &str| {
        let held = engine.store().get(id)?;
        Some(held.record().state().to_string())
    };
    let answer = |id: &str, yes: bool| {
        let mut answer = envelope(id, "answer", 20, &["q1"]);
        answer.record = json!({ "yes": yes });
        Arrival::handed(answer)
    };
    engine.step(
        &[Arrival::handed(envelope("q1", "question", 10, &[]))],
        &[],
        1_000,
    )?;

    engine.step(&[answer("a1", false)], &[], 1_010)?;
    assert_eq!(state(&engine, "q1").as_deref(), Some("asked"));
    engine.step(&[answer("a2", true)], &[], 1_020)?;
    assert_eq!(state(&engine, "q1").as_deref(), Some("agreed"));
    assert_eq!(state(&engine, "a1").as_deref(), Some("noted"));
    assert_eq!(state(&engine, "a2").as_deref(), Some("noted"));
    Ok(())
}

/// **`LOOM-envelope-poll`.** `producedAt` is the poll cursor, so it only
/// goes up: across the envelopes of one step, across steps at the same time,
/// and when the clock handed in goes back.
///
/// **`LOOM-effects`.** A record that enters a state again produces new
/// records, beside the ones it produced the first time.
#[test]
fn looms_envelope_produced_at_only_goes_up() -> TestResult {
    let mut engine = engine()?;
    let mut stamps = Vec::new();
    for (id, now) in [("a", 5_000), ("b", 5_000), ("c", 1_000)] {
        let stepped = engine.step(&[arrived(id)], &[], now)?;
        stamps.extend(stepped.produced.iter().map(|envelope| envelope.produced_at));
    }
    assert_eq!(stamps, (5_000..5_009).collect::<Vec<u64>>());
    assert_eq!(engine.store().produced().len(), 9);

    // `a` is held after its timeout, recalled, and sorted again.
    engine.step(&[], &[], 5_100)?;
    engine.step(&[from_desk("a::back", "recall", &["a"])], &[], 9_000)?;
    engine.step(&[], &[], 9_000)?;
    let produced = engine.store().produced();
    assert_eq!(produced.len(), 12);
    let stamp = |id: &str| {
        produced
            .iter()
            .find(|envelope| envelope.id == id)
            .map(|envelope| envelope.produced_at)
    };
    assert_eq!(stamp("a::receipt::5000"), Some(5_002));
    assert_eq!(stamp("a::receipt::9000"), Some(9_002));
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
/// nothing. `shelved` keeps its timeout, and loses its way out on a
/// signature: beside a command only `after` stands.
#[test]
fn looms_exit_step_shows_each_ended_command_to_its_stay_only() -> TestResult {
    let mut parts = post_parts()?;
    parts
        .table
        .retain(|row| !(row.from == "shelved" && row.to == "collected"));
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
        effects: Vec::new(),
        exited: Some(Exited::Passed),
    });
    let mut engine = Engine::new(
        Loom::new(parts).map_err(|e| format!("{e:?}"))?,
        MemoryStore::new(),
    );
    let first = engine.step(&[arrived("p1"), arrived("p2")], &[], 1_000)?;
    let numbers: Vec<u64> = first.started.iter().map(|s| s.number).collect();
    assert_eq!(numbers, [1, 2]);
    let ended = |number: u64, exited: Exited| Ended {
        number,
        exited,
        printed: Vec::new(),
    };
    let second = engine.step(
        &[arrived("p3")],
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
