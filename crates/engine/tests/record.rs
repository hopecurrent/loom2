//! **`LOOM-step-record`.** One record, stepped by the pure function alone.
//!
//! No test here has a store, a clock or an engine: each hands
//! `step_record` a record, the time it entered its state, an arrival or
//! none, and a time, and reads the answer.

use std::error::Error;
use std::time::Duration;

use loom_core::{Envelope, Stateful, Transition};
use loom_engine::construct::{EntryState, Loom, LoomParts, Timeout};
use loom_engine::define::Definition;
use loom_engine::failure::FailureKind;
use loom_engine::{Arrival, Defined, Held, Payloads, Placement, place, step_record};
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

/// A parcel is sorted at once, which names two effects and produces a
/// receipt, waits 50 milliseconds on the shelf, and is then held. One that
/// comes back from the depot is placed in `returned`, and goes straight
/// through `sorting` again.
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
        .produces("receipt").on_entering("shelved")
}

/// The parts of [`post`], produced as `post::test`.
fn parts() -> Result<LoomParts<Parcel>, String> {
    let mut parts: LoomParts<Parcel> = post().parts().map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.id = "post::test".to_string();
    Ok(parts)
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

/// **`LOOM-step-record`** / **`LOOM-entry`** / **`LOOM-effects`.** An
/// arrival about no record is a new record: placed in its entry state and,
/// in the same step, moved by the one open way out. What that produced is
/// returned and nothing is performed: an envelope for each effect the way
/// out names, in declaration order, then the one the definition produces on
/// entering the new state. The next look is when the shelf's timeout opens.
#[test]
fn looms_step_record_arrival_is_placed_moved_once_and_what_it_produced_is_returned() -> TestResult {
    let parts = parts()?;
    let arrival = Arrival::handed(envelope(
        "p1",
        "inbox",
        &[],
        json!({"state": "held", "grams": 7}),
    ));

    let step = step_record(&parts.defined(), None, Some(&arrival), 1_000)?.ok_or("no step")?;

    assert!(step.moved);
    assert_eq!(step.held.id(), "p1");
    assert_eq!(step.held.record().state, "shelved");
    assert_eq!(step.held.record().grams, 7);
    assert_eq!(step.held.entered_at, 1_000);
    assert_eq!(step.wake, Some(1_050));

    let produced: Vec<(&str, &str)> = step
        .produced
        .iter()
        .map(|envelope| (envelope.id.as_str(), envelope.envelope_type.as_str()))
        .collect();
    assert_eq!(
        produced,
        [
            ("p1::weigh", "weigh"),
            ("p1::label", "label"),
            ("p1::receipt", "receipt"),
        ]
    );
    for envelope in &step.produced {
        assert_eq!(envelope.produced_by, "post::test");
        assert_eq!(envelope.produced_at, 1_000);
        assert_eq!(envelope.depends_on, ["p1"]);
        assert_eq!(envelope.schema_version, 1);
        // With no payload given, the record as it stands.
        assert_eq!(envelope.record, serde_json::to_value(step.held.record())?);
    }
    Ok(())
}

/// **`LOOM-timeout`** / **`LOOM-ladder`.** A record with nothing arriving
/// stays while its timeout has not opened: the same record, the same time of
/// entry, nothing produced, and the moment the timeout opens as its next
/// look. At that moment it moves, and in a state with no way out it needs no
/// further look.
#[test]
fn looms_timeout_record_waits_for_its_timeout_and_says_when_it_opens() -> TestResult {
    let parts = parts()?;
    let shelved = Held::starting("p1", parcel("shelved"), 100);

    let early =
        step_record(&parts.defined(), Some(shelved.clone()), None, 149)?.ok_or("no step")?;
    assert!(!early.moved);
    assert_eq!(early.held, shelved);
    assert!(early.produced.is_empty());
    assert_eq!(early.wake, Some(150));

    let due = step_record(&parts.defined(), Some(shelved), None, 150)?.ok_or("no step")?;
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
    let held = Held::starting("p1", parcel("held"), 0);
    let back = Arrival::polled(envelope("p1::back", "post", &["p1"], json!({})), "depot");

    let step = step_record(&parts.defined(), Some(held), Some(&back), 2_000)?.ok_or("no step")?;

    assert_eq!(step.held.record().state, "sorting");
    assert_eq!(step.held.entered_at, 2_000);
    assert_eq!(step.wake, Some(2_000));
    assert!(step.produced.is_empty());
    Ok(())
}

/// **`LOOM-arrival`.** The same arrival stepped twice leaves what stepping
/// it once left: the second time nothing is placed, nothing moves and
/// nothing is produced.
#[test]
fn looms_arrival_same_arrival_twice_is_as_once() -> TestResult {
    let parts = parts()?;
    let arrival = Arrival::handed(envelope("p1", "inbox", &[], json!({})));

    let once = step_record(&parts.defined(), None, Some(&arrival), 1_000)?.ok_or("no step")?;
    let twice = step_record(
        &parts.defined(),
        Some(once.held.clone()),
        Some(&arrival),
        1_020,
    )?
    .ok_or("no step")?;

    assert!(!twice.moved);
    assert_eq!(twice.held, once.held);
    assert!(twice.produced.is_empty());
    assert_eq!(twice.wake, Some(1_050));

    // Produced later, it is another arrival, and places the record again.
    let mut later = arrival.clone();
    later.envelope.produced_at = 11;
    let again =
        step_record(&parts.defined(), Some(twice.held), Some(&later), 1_030)?.ok_or("no step")?;
    assert!(again.moved);
    assert_eq!(again.held.entered_at, 1_030);
    assert_eq!(again.held.placed.len(), 2);
    Ok(())
}

/// **`LOOM-entry`.** An arrival about a held record is merged over it: a
/// field the arrival carries replaces the loom's, one it does not carry is
/// kept, and the state the sender wrote is not read. Being placed is
/// entering: the time of entry is the time of the placement.
#[test]
fn looms_entry_arrival_about_a_held_record_is_merged_over_it() -> TestResult {
    let parts = parts()?;
    let mut held = Held::starting("p1", parcel("held"), 5);
    held.envelope.record.grams = 7;
    let back = Arrival::polled(
        envelope(
            "p1::back",
            "x",
            &["p1"],
            json!({"state": "held", "note": "torn"}),
        ),
        "depot",
    );

    let placed = place(&parts.defined(), Some(held), &back, 900)?;

    let Placement::Placed(held) = placed else {
        return Err("the arrival was not placed".into());
    };
    assert_eq!(held.id(), "p1");
    assert_eq!(held.record().state, "returned");
    assert_eq!(held.record().grams, 7);
    assert_eq!(held.record().note.as_deref(), Some("torn"));
    assert_eq!(held.entered_at, 900);
    assert_eq!(held.placed.len(), 1);

    // The same arrival again has been seen, and the record is as it was.
    let again = place(&parts.defined(), Some(held.clone()), &back, 950)?;
    assert_eq!(again, Placement::Seen(held));
    Ok(())
}

/// **`LOOM-entry`.** The entry state is the one for the upstream and the
/// record type, else the one for the upstream, else the default, whatever
/// order the entries are written in.
#[test]
fn looms_entry_state_is_chosen_by_upstream_and_type_then_upstream_then_default() {
    let entry = |upstream: &str, record_type: Option<&str>, state: &str| EntryState {
        upstream: upstream.to_string(),
        record_type: record_type.map(str::to_string),
        state: state.to_string(),
    };
    let entries = [
        entry("ci", None, "answered"),
        entry("ci", Some("admission"), "admitted"),
        entry("runner", None, "returned"),
    ];
    let table: [Transition<Parcel>; 0] = [];
    let loom = Defined::new(&table, "queued").entering(&entries);

    assert_eq!(loom.entry_state("ci", "admission"), "admitted");
    assert_eq!(loom.entry_state("ci", "rejection"), "answered");
    assert_eq!(loom.entry_state("runner", "work-result"), "returned");
    assert_eq!(loom.entry_state("runner", "admission"), "returned");
    assert_eq!(loom.entry_state("inbox", "admission"), "queued");
}

/// **`LOOM-entry`.** The upstream an arrival was polled from chooses its
/// entry state. Only one handed in with no upstream known is placed by the
/// name in its `producedBy`, read up to the first `::`.
#[test]
fn looms_entry_known_upstream_decides_and_produced_by_only_when_none_is_known() -> TestResult {
    let parts = parts()?;
    let placed_in = |upstream: Option<&str>, produced_by: &str| {
        let arrival = Arrival {
            envelope: envelope("p2", produced_by, &[], json!({})),
            upstream: upstream.map(str::to_string),
        };
        place(&parts.defined(), None, &arrival, 0).map(|placement| match placement {
            Placement::Placed(held) | Placement::Seen(held) => held.envelope.record.state,
        })
    };

    assert_eq!(placed_in(None, "depot")?, "returned");
    assert_eq!(placed_in(None, "depot::north")?, "returned");
    assert_eq!(placed_in(None, "depot-two::north")?, "sorting");
    assert_eq!(placed_in(Some("inbox"), "depot::north")?, "sorting");
    assert_eq!(placed_in(Some("depot"), "inbox")?, "returned");
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-weave-reverify`.** A record the loom cannot
/// read is not placed: one that is not an object, and one that is not a
/// parcel. Each is an input failure naming the envelope.
#[test]
fn looms_entry_unreadable_record_is_not_placed() -> TestResult {
    let parts = parts()?;
    let not_an_object = envelope("odd-1", "inbox", &[], json!(7));
    let not_a_parcel = envelope("odd-2", "inbox", &[], json!({"grams": "heavy"}));

    for unreadable in [not_an_object, not_a_parcel] {
        let id = unreadable.id.clone();
        let arrival = Arrival::handed(unreadable);
        let Err(error) = step_record(&parts.defined(), None, Some(&arrival), 0) else {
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

/// **`LOOM-step-record`.** With neither a record nor an arrival there is
/// nothing to step.
#[test]
fn looms_step_record_nothing_to_step_is_none() -> TestResult {
    let parts = parts()?;
    assert_eq!(step_record(&parts.defined(), None, None, 0)?, None);
    Ok(())
}

/// **`LOOM-step-record`.** The function is pure: the same record, time of
/// entry, arrival and time give the same answer, whatever was stepped
/// between.
#[test]
fn looms_step_record_same_arguments_same_answer() -> TestResult {
    let parts = parts()?;
    let held = Held::starting("p1", parcel("held"), 0);
    let arrival = Arrival::handed(envelope("p1", "inbox", &[], json!({"grams": 3})));

    let first = step_record(&parts.defined(), Some(held.clone()), Some(&arrival), 77)?;
    let other = step_record(&parts.defined(), None, Some(&arrival), 5)?;
    let second = step_record(&parts.defined(), Some(held), Some(&arrival), 77)?;

    assert_eq!(first, second);
    assert_ne!(first, other);
    Ok(())
}

/// **`LOOM-effects`.** A loom may say how the record of a produced envelope
/// is built, as a pure function of the record and the time it entered the
/// state. A type with no payload carries the record itself.
#[test]
fn looms_effects_payload_builds_the_record_of_what_is_produced() -> TestResult {
    let mut parts = parts()?;
    parts.payloads = Payloads::new().with(
        "receipt",
        |parcel: &Parcel, entered_at| json!({ "grams": parcel.grams, "shelved_at": entered_at }),
    );
    let arrival = Arrival::handed(envelope("p1", "inbox", &[], json!({"grams": 9})));

    let step = step_record(&parts.defined(), None, Some(&arrival), 400)?.ok_or("no step")?;

    let receipt = step.produced.last().ok_or("nothing was produced")?;
    assert_eq!(receipt.envelope_type, "receipt");
    assert_eq!(receipt.record, json!({ "grams": 9, "shelved_at": 400 }));
    let weigh = step.produced.first().ok_or("nothing was produced")?;
    assert_eq!(weigh.record.get("state"), Some(&json!("shelved")));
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
    let loom = Defined::new(&table, "held").timing(&timeouts);
    let held = Held::starting("p1", parcel("held"), 100);

    let wake_at = |now| -> Result<Option<u64>, Box<dyn Error>> {
        Ok(step_record(&loom, Some(held.clone()), None, now)?
            .ok_or("no step")?
            .wake)
    };
    assert_eq!(wake_at(100)?, Some(110));
    assert_eq!(wake_at(110)?, Some(600));
    assert_eq!(wake_at(600)?, None);
    Ok(())
}
