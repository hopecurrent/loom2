//! **`LOOM-step-record`.** One record, stepped by the pure function alone.
//!
//! No test here has a store, a clock or an engine: each hands
//! `step_record` a record, the time it entered its state and a time, and
//! reads the result. A record that arrives is made one by
//! `place`, which is as pure.

use std::error::Error;
use std::time::Duration;

use loom_core::{Envelope, Stateful, Transition};
use loom_engine::construct::{Loom, LoomParts, Timeout};
use loom_engine::define::Definition;
use loom_engine::failure::FailureKind;
use loom_engine::serve;
use loom_engine::{
    Arrival, Defined, Engine, Held, MemoryStore, StepError, Store, place, step_record,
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
    #[serde(default)]
    note: Option<String>,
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
        note: None,
    }
}

/// A parcel is sorted at once, and waits on the shelf: it is held after 50 milliseconds. `sorting` is the
/// start; a parcel placed in `returned` goes straight through `sorting`.
#[rustfmt::skip]
fn post() -> Definition {
    Definition::new()
        .start("sorting")
        .state("sorting")
            .go("shelved")
        .state("shelved")
            .after(Duration::from_millis(50)).go("held")
        .state("returned")
            .go("sorting")
        .into()
}

/// The address of the depot, as an envelope's sender may write it.
const DEPOT: &str = "http://depot.test";

/// The parts of [`post`]. A posted parcel is placed at the start,
/// `sorting`.
fn parts() -> Result<LoomParts<Parcel>, String> {
    post().parts("post").map_err(|errors| format!("{errors:?}"))
}

/// The record `arrival` is, placed in the state its sender named, or else
/// at the start of `parts`.
fn placed(
    parts: &LoomParts<Parcel>,
    arrival: &Arrival,
    now: u64,
) -> Result<Held<Parcel>, Box<dyn Error>> {
    let state = arrival.state.as_deref().unwrap_or(&parts.start);
    Ok(place(&arrival.envelope, state, now)?)
}

fn envelope(id: &str, produced_by: &str, depends_on: &[&str], record: Value) -> Envelope {
    Envelope {
        id: id.to_string(),
        envelope_type: "parcel".to_string(),
        schema_version: 1,
        produced_by: produced_by.to_string(),
        produced_at: 10,
        depends_on: depends_on.iter().map(|id| (*id).to_string()).collect(),
        record,
    }
}

/// **`LOOM-step-record`** / **`LOOM-entry`**. An arriving record is a
/// record of its own: placed in its entry state, held under the ID of its
/// envelope, and then moved by the one open way out. Nothing is performed.
/// The next look is when the shelf's timeout opens.
#[test]
fn looms_step_record_arrival_is_placed_and_moved_once() -> TestResult {
    let parts = parts()?;
    let arrival = Arrival::handed(envelope(
        "p1",
        "inbox",
        &[],
        json!({"state": "held", "grams": 7}),
    ));

    let placed = placed(&parts, &arrival, 1_000)?;
    assert_eq!(placed.id(), "p1");
    assert_eq!(placed.record().state, "sorting");
    assert_eq!(placed.entered_at, 1_000);
    let step = step_record(&parts.defined(), placed, 1_000)?;

    assert!(step.moved);
    assert_eq!(step.held.id(), "p1");
    assert_eq!(step.held.record().state, "shelved");
    assert_eq!(step.held.record().grams, 7);
    assert_eq!(step.held.entered_at, 1_000);
    assert_eq!(step.wake, Some(1_050));
    assert_eq!(step.started, None);
    Ok(())
}

/// **`LOOM-timeout`** / **`LOOM-ladder`.** A record with nothing arriving
/// stays while its timeout has not opened: the same record, the same time of
/// entry, and the moment the timeout opens as its next
/// look. At that moment it moves, and in a state with no way out it needs no
/// further look.
#[test]
fn looms_timeout_record_waits_for_its_timeout_and_says_when_it_opens() -> TestResult {
    let parts = parts()?;
    let shelved = Held::starting("p1", parcel("shelved"), 100);

    let early = step_record(&parts.defined(), shelved.clone(), 149)?;
    assert!(!early.moved);
    assert_eq!(early.held, shelved);
    assert_eq!(early.wake, Some(150));

    let due = step_record(&parts.defined(), shelved, 150)?;
    assert!(due.moved);
    assert_eq!(due.held.record().state, "held");
    assert_eq!(due.held.entered_at, 150);
    assert_eq!(due.wake, None);
    Ok(())
}

/// **`LOOM-ladder`.** At most one transition: a record placed in `returned`
/// goes to `sorting` and no further, though `sorting` has an open way out.
/// Its next look is `now`, so whoever steps it steps it again.
#[test]
fn looms_ladder_one_transition_and_a_wake_at_now_when_another_is_open() -> TestResult {
    let parts = parts()?;
    let back = Arrival::sent(envelope("p1", "post", &[], json!({})), "returned");

    let placed = placed(&parts, &back, 2_000)?;
    assert_eq!(placed.record().state, "returned");
    let step = step_record(&parts.defined(), placed, 2_000)?;

    assert_eq!(step.held.record().state, "sorting");
    assert_eq!(step.held.entered_at, 2_000);
    assert_eq!(step.wake, Some(2_000));
    Ok(())
}

/// **`LOOM-entry`.** An arrival whose `dependsOn` names another record is
/// a record of its own: its fields are the ones it carries and no other,
/// and the state its sender wrote is not read.
#[test]
fn looms_entry_arrival_that_names_a_record_is_a_record_of_its_own() -> TestResult {
    let parts = parts()?;
    let back = Arrival::sent(
        envelope(
            "p1::back",
            "x",
            &["p1"],
            json!({"state": "held", "note": "torn"}),
        ),
        "returned",
    );

    let placed = placed(&parts, &back, 900)?;

    assert_eq!(placed.id(), "p1::back");
    assert_eq!(placed.record().state, "returned");
    assert_eq!(placed.record().grams, 0);
    assert_eq!(placed.record().note.as_deref(), Some("torn"));
    assert_eq!(placed.entered_at, 900);
    assert_eq!(placed.envelope.depends_on, ["p1"]);

    let sorting = step_record(&parts.defined(), placed, 900)?;
    let shelved = step_record(&parts.defined(), sorting.held, 900)?;
    assert_eq!(shelved.held.id(), "p1::back");
    assert_eq!(shelved.held.record().state, "shelved");
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-start`.** The state its sender named chooses
/// an arrival's entry state, and one sent to none is placed at the start.
/// What the envelope says of its sender is not read.
#[test]
fn looms_entry_the_state_sent_to_decides_and_produced_by_is_not_read() -> TestResult {
    let parts = parts()?;
    let placed_in =
        |arrival: Arrival| placed(&parts, &arrival, 0).map(|held| held.envelope.record.state);
    let from = |produced_by: &str| envelope("p2", produced_by, &[], json!({}));

    assert_eq!(placed_in(Arrival::handed(from("depot")))?, "sorting");
    assert_eq!(placed_in(Arrival::handed(from(DEPOT)))?, "sorting");
    assert_eq!(
        placed_in(Arrival::sent(from(DEPOT), "returned"))?,
        "returned"
    );
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-weave-reverify`.** A record the loom cannot
/// read is not placed: one that is not an object, and one that is not a
/// parcel. Each is an input failure naming the envelope.
#[test]
fn looms_entry_unreadable_record_is_not_placed() -> TestResult {
    let not_an_object = envelope("odd-1", "inbox", &[], json!(7));
    let not_a_parcel = envelope("odd-2", "inbox", &[], json!({"grams": "heavy"}));

    for unreadable in [not_an_object, not_a_parcel] {
        let id = unreadable.id.clone();
        let Err(error) = place::<Parcel>(&unreadable, "sorting", 0) else {
            return Err(format!("{id} was read").into());
        };
        assert_eq!(error.kind(), FailureKind::Input);
        assert_eq!(error.envelope, id);
        assert!(
            error.to_string().starts_with(&format!(
                "envelope {id:?} carries no record this loom can read: "
            )),
            "{error}"
        );
    }
    Ok(())
}

/// **`LOOM-step-record`.** The function is pure: the same record, time of
/// entry and time give the same result, whatever was stepped between.
#[test]
fn looms_step_record_same_arguments_same_step() -> TestResult {
    let parts = parts()?;
    let shelved = Held::starting("p1", parcel("shelved"), 0);

    let first = step_record(&parts.defined(), shelved.clone(), 60)?;
    let other = step_record(&parts.defined(), shelved.clone(), 30)?;
    let second = step_record(&parts.defined(), shelved, 60)?;

    assert_eq!(first, second);
    assert_ne!(first, other);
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

/// **`LOOM-verb`** / **`LOOM-stdin`.** A record that moves into a state
/// with a command, and cannot be written as JSON, is an error naming the
/// record: the command is not handed a `null` record, and nothing of the
/// step is returned.
#[test]
fn looms_verb_record_that_cannot_be_written_is_an_error_not_a_null_record() -> TestResult {
    #[rustfmt::skip]
    let parts: LoomParts<Unprintable> = Definition::new()
        .start("sorting")
        .state("sorting")
            .go("shelved")
        .state("shelved")
            .run("./shelve")
        .parts("post")
        .map_err(|errors| format!("{errors:?}"))?;
    let arrival = envelope("p1", "inbox", &[], json!({}));
    let placed = place::<Unprintable>(&arrival, "sorting", 1_000)?;

    let Err(error) = step_record(&parts.defined(), placed, 1_000) else {
        return Err("a record that cannot be written was stepped".into());
    };

    assert_eq!(error.record, "p1");
    assert_eq!(error.kind(), FailureKind::Local);
    assert_eq!(
        error.to_string(),
        "record \"p1\" cannot be written as JSON: unwritable"
    );
    Ok(())
}

/// **`LOOM-http-held`.** A held record that cannot be written as JSON is
/// not served as `null`: `serve::held` is an error naming it.
#[test]
fn looms_http_held_record_that_cannot_be_written_is_an_error_not_a_null_record() -> TestResult {
    let mut parts: LoomParts<Unprintable> = post()
        .parts("post")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://post.test".to_string();
    let loom = Loom::new(parts).map_err(|errors| format!("{errors:?}"))?;
    let mut held = Held::starting(
        "p1",
        Unprintable {
            state: "shelved".to_string(),
        },
        100,
    );
    held.envelope.envelope_type = "parcel".to_string();
    held.envelope.produced_at = 10;
    let mut store = MemoryStore::new();
    let Ok(()) = store.save(held, None);
    let engine = Engine::new(loom, store);

    let Err(error) = serve::held(&engine) else {
        return Err("a record that cannot be written was served".into());
    };
    let StepError::Unwritable(unwritable) = &error else {
        return Err(format!("not an unwritable record: {error}").into());
    };
    assert_eq!(unwritable.record, "p1");
    assert_eq!(
        error.to_string(),
        "record \"p1\" cannot be written as JSON: unwritable"
    );
    Ok(())
}

/// **`LOOM-timeout`.** The next look is only ever ahead: a timeout whose
/// moment has passed while no way out is open gives none, so a record is not
/// looked at again and again for a way out that is not there.
#[test]
fn looms_timeout_one_that_has_passed_with_no_way_out_open_gives_no_wake() -> TestResult {
    let table: [Transition<Parcel>; 0] = [];
    let timeouts = [
        Timeout {
            state: "held".to_string(),
            after: 10,
        },
        Timeout {
            state: "held".to_string(),
            after: 500,
        },
        Timeout {
            state: "shelved".to_string(),
            after: 20,
        },
    ];
    let loom = Defined::new(&table).timing(&timeouts);
    let held = Held::starting("p1", parcel("held"), 100);

    let wake_at = |now| step_record(&loom, held.clone(), now).map(|step| step.wake);
    assert_eq!(wake_at(100)?, Some(110));
    assert_eq!(wake_at(110)?, Some(600));
    assert_eq!(wake_at(600)?, None);
    Ok(())
}
