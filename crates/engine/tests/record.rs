//! **`LOOM-step-record`.** One record, stepped by the pure function alone.
//!
//! No test here has a store, a clock or an engine: each hands
//! `step_record` a record, the time it entered its state, an input or none,
//! and a time, and reads the result. A record that arrives is made one by
//! `place`, which is as pure.

use std::error::Error;
use std::time::Duration;

use loom_core::{Envelope, Input, Stateful, Transition};
use loom_engine::construct::{Binding, Loom, LoomParts, Source, Timeout};
use loom_engine::define::{Definition, arrived};
use loom_engine::failure::FailureKind;
use loom_engine::serve;
use loom_engine::{
    Arrival, Defined, Engine, Held, MemoryStore, Payloads, StepError, Store, Unwritable, place,
    step_record,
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

/// A parcel is sorted at once, which names two effects and produces a
/// receipt, and waits on the shelf: it is collected when a signature for it
/// arrives, and held after 50 milliseconds otherwise. `returned` is an
/// entry state too, and one placed there goes straight through `sorting`.
#[rustfmt::skip]
fn post() -> Definition {
    Definition::new()
        .entry("sorting")
        .entry("returned")
        .state("sorting")
            .go("shelved").run("weigh", []).run("label", [])
        .state("shelved")
            .when(arrived("signature")).go("collected")
            .after(Duration::from_millis(50)).go("held")
        .state("returned")
            .go("sorting")
        .consumes("parcel")
        .consumes("signature")
        .produces("receipt").on_entering("shelved")
}

/// The address of the depot, an upstream.
const DEPOT: &str = "http://depot.test";

/// The parts of [`post`], produced as `post::test`. A posted parcel is
/// placed in `sorting`, and one from the depot in `returned`.
fn parts() -> Result<LoomParts<Parcel>, String> {
    let mut parts: LoomParts<Parcel> = post()
        .parts("post")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.id = "post::test".to_string();
    parts.bindings = vec![
        Binding::posted("parcel", "sorting"),
        Binding::upstream(DEPOT, "parcel", "returned"),
    ];
    Ok(parts)
}

/// The record `arrival` is, placed where `parts` bind its source and type.
fn placed(
    parts: &LoomParts<Parcel>,
    arrival: &Arrival,
    names: Option<&str>,
    now: u64,
) -> Result<Held<Parcel>, Box<dyn Error>> {
    let record_type = &arrival.envelope.envelope_type;
    let state = parts
        .defined()
        .entry_state(&arrival.source, record_type)
        .ok_or("no entry state is bound")?;
    Ok(place(&arrival.envelope, state, names, now)?)
}

fn envelope(id: &str, produced_by: &str, depends_on: &[&str], record: Value) -> Envelope {
    Envelope {
        input: None,
        id: id.to_string(),
        envelope_type: "parcel".to_string(),
        schema_version: 1,
        produced_by: produced_by.to_string(),
        produced_at: 10,
        depends_on: depends_on.iter().map(|id| (*id).to_string()).collect(),
        record,
    }
}

/// A `signature` naming the envelopes in `depends_on`.
fn signature(id: &str, depends_on: &[&str], record: Value) -> Envelope {
    Envelope {
        input: None,
        envelope_type: "signature".to_string(),
        ..envelope(id, "desk", depends_on, record)
    }
}

/// **`LOOM-step-record`** / **`LOOM-entry`** / **`LOOM-effects`.** An
/// arriving record is a record of its own: placed in its entry state, held
/// under the ID of its envelope, and then moved by the one open way out.
/// What that produced is returned and nothing is performed: an envelope for
/// each effect the way out names, in declaration order, then the one the
/// definition produces on entering the new state. The next look is when the
/// shelf's timeout opens.
#[test]
fn looms_step_record_arrival_is_placed_moved_once_and_what_it_produced_is_returned() -> TestResult {
    let parts = parts()?;
    let arrival = Arrival::handed(envelope(
        "p1",
        "inbox",
        &[],
        json!({"state": "held", "grams": 7}),
    ));

    let placed = placed(&parts, &arrival, None, 1_000)?;
    assert_eq!(placed.id(), "p1");
    assert_eq!(placed.record().state, "sorting");
    assert_eq!(placed.entered_at, 1_000);
    assert_eq!(placed.names, None);
    let step = step_record(&parts.defined(), placed, None, 1_000)?;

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
            ("p1::weigh::1000", "weigh"),
            ("p1::label::1000", "label"),
            ("p1::receipt::1000", "receipt"),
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

/// **`LOOM-effects`.** What a record produces is named by the record, the
/// type, and the time the record entered the state it left. The same
/// entering stepped twice, at two times, produces the same records; the
/// state entered again, from another stay, produces new ones.
#[test]
fn looms_effects_produced_identity_is_the_entering_and_not_the_time_of_the_step() -> TestResult {
    let parts = parts()?;
    let ids = |held: Held<Parcel>, now: u64| -> Result<Vec<String>, Unwritable> {
        let step = step_record(&parts.defined(), held, None, now)?;
        Ok(step
            .produced
            .into_iter()
            .map(|envelope| envelope.id)
            .collect())
    };
    let sorting = |entered_at: u64| Held::starting("p1", parcel("sorting"), entered_at);

    let first = ids(sorting(1_000), 1_000)?;
    assert_eq!(
        first,
        ["p1::weigh::1000", "p1::label::1000", "p1::receipt::1000"]
    );
    // The same entering, stepped later: the same three records.
    assert_eq!(ids(sorting(1_000), 1_700)?, first);
    // In `sorting` again, since a later time: three new ones.
    assert_eq!(
        ids(sorting(2_000), 2_000)?,
        ["p1::weigh::2000", "p1::label::2000", "p1::receipt::2000"]
    );
    Ok(())
}

/// The record of `held` as JSON text, without its state: its data.
fn data(held: &Held<Parcel>) -> Result<String, Box<dyn Error>> {
    let mut record = serde_json::to_value(held.record())?;
    if let Some(fields) = record.as_object_mut() {
        fields.remove("state");
    }
    Ok(serde_json::to_string(&record)?)
}

/// **`LOOM-input`.** A held record with a way out that listens moves when a
/// record of that type is its input, and its data is byte for byte what it
/// was: nothing of the input is written to it, and nothing about the input
/// is kept on it. The input carries fields of the same names, and none
/// crosses.
#[test]
fn looms_input_held_record_moves_on_the_input_and_its_data_is_unchanged() -> TestResult {
    let parts = parts()?;
    let mut shelved = Held::starting("p1", parcel("shelved"), 100);
    shelved.envelope.record.grams = 7;
    shelved.envelope.record.note = Some("fragile".to_string());
    let before = data(&shelved)?;
    let signed = signature(
        "s1",
        &["p1"],
        json!({"state": "held", "grams": 900, "note": "signed for", "by": "A"}),
    );

    let step = step_record(
        &parts.defined(),
        shelved.clone(),
        Some(Input::new(&signed)),
        120,
    )?;

    assert!(step.moved);
    assert_eq!(step.held.record().state, "collected");
    assert_eq!(step.held.entered_at, 120);
    assert_eq!(data(&step.held)?, before);
    // The record after is the record before, in its new state: nothing
    // else is kept, of the input or of anything.
    let mut expected = shelved;
    expected.envelope.record.state = "collected".to_string();
    expected.entered_at = 120;
    assert_eq!(step.held, expected);
    assert_eq!(
        serde_json::to_value(&step.held)?
            .as_object()
            .map(|held| held.keys().cloned().collect::<Vec<_>>()),
        Some(vec!["entered_at".to_string(), "envelope".to_string()])
    );
    Ok(())
}

/// **`LOOM-input`.** A way out that listens is open only for an input of its
/// type: with no input, or one of another type, the record stays, and its
/// next look is its timeout, not now. A record whose state has no way out
/// that listens is moved by no input.
#[test]
fn looms_input_only_a_listening_way_out_is_opened_by_an_input() -> TestResult {
    let parts = parts()?;
    let shelved = Held::starting("p1", parcel("shelved"), 100);
    let parcel_again = envelope("p9", "inbox", &["p1"], json!({}));

    for input in [None, Some(Input::new(&parcel_again))] {
        let step = step_record(&parts.defined(), shelved.clone(), input, 120)?;
        assert!(!step.moved);
        assert_eq!(step.held, shelved);
        assert_eq!(step.wake, Some(150));
    }

    let held = Held::starting("p1", parcel("held"), 100);
    let signed = signature("s1", &["p1"], json!({}));
    let step = step_record(
        &parts.defined(),
        held.clone(),
        Some(Input::new(&signed)),
        120,
    )?;
    assert!(!step.moved);
    assert_eq!(step.held, held);
    assert!(step.produced.is_empty());
    assert_eq!(step.wake, None);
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

    let early = step_record(&parts.defined(), shelved.clone(), None, 149)?;
    assert!(!early.moved);
    assert_eq!(early.held, shelved);
    assert!(early.produced.is_empty());
    assert_eq!(early.wake, Some(150));

    let due = step_record(&parts.defined(), shelved, None, 150)?;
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
    let back = Arrival::polled(envelope("p1", "post", &[], json!({})), DEPOT);

    let placed = placed(&parts, &back, None, 2_000)?;
    assert_eq!(placed.record().state, "returned");
    let step = step_record(&parts.defined(), placed, None, 2_000)?;

    assert_eq!(step.held.record().state, "sorting");
    assert_eq!(step.held.entered_at, 2_000);
    assert_eq!(step.wake, Some(2_000));
    assert!(step.produced.is_empty());
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-input`.** An arrival that names a held record
/// is still a record of its own: its fields are the ones it carries and no
/// other, the state its sender wrote is not read, and the ID of the record
/// it names is kept with it. What it produces on entering a state then
/// names both: its own ID, then the record it names. An effect's envelope
/// names only the record that ran the effect, which its result is for.
#[test]
fn looms_entry_arrival_that_names_a_record_is_its_own_record_and_keeps_the_name() -> TestResult {
    let parts = parts()?;
    let back = Arrival::polled(
        envelope(
            "p1::back",
            "x",
            &["p1"],
            json!({"state": "held", "note": "torn"}),
        ),
        DEPOT,
    );

    let placed = placed(&parts, &back, Some("p1"), 900)?;

    assert_eq!(placed.id(), "p1::back");
    assert_eq!(placed.record().state, "returned");
    assert_eq!(placed.record().grams, 0);
    assert_eq!(placed.record().note.as_deref(), Some("torn"));
    assert_eq!(placed.entered_at, 900);
    assert_eq!(placed.names.as_deref(), Some("p1"));
    assert_eq!(placed.envelope.depends_on, ["p1"]);

    let sorting = step_record(&parts.defined(), placed, None, 900)?;
    let shelved = step_record(&parts.defined(), sorting.held, None, 900)?;
    assert_eq!(shelved.held.record().state, "shelved");
    let depends_on: Vec<(&str, Vec<&str>)> = shelved
        .produced
        .iter()
        .map(|envelope| {
            let ids = envelope.depends_on.iter().map(String::as_str).collect();
            (envelope.envelope_type.as_str(), ids)
        })
        .collect();
    assert_eq!(
        depends_on,
        [
            ("weigh", vec!["p1::back"]),
            ("label", vec!["p1::back"]),
            ("receipt", vec!["p1::back", "p1"]),
        ]
    );
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-start`.** The state an arrival is placed in
/// is the one bound for the source and the record type, whatever order the
/// bindings are written in. A posted or polled source and type bound to
/// nothing is placed at the start; a leaf's result bound to nothing is not
/// placed. A loom with no start places nothing that is not bound. An
/// upstream is the same one with or without a trailing slash.
#[test]
fn looms_start_takes_what_is_bound_to_no_state_and_a_binding_places_elsewhere() {
    let bindings = [
        Binding::upstream("http://ci.test/", "rejection", "checking"),
        Binding::upstream("http://ci.test", "admission", "admitted"),
        Binding::upstream("http://runner.test", "work-result", "returned"),
        Binding::posted("work-item", "queued"),
        Binding::leaf("work", "worked", "reported"),
    ];
    let table: [Transition<Parcel>; 0] = [];
    let loom = Defined::new(&table).starting("queued").bound(&bindings);
    let ci = Source::upstream("http://ci.test/");
    let runner = Source::upstream("http://runner.test");
    let leaf = Source::Leaf("work".to_string());

    assert_eq!(loom.entry_state(&ci, "admission"), Some("admitted"));
    assert_eq!(loom.entry_state(&ci, "rejection"), Some("checking"));
    assert_eq!(loom.entry_state(&runner, "work-result"), Some("returned"));
    assert_eq!(
        loom.entry_state(&Source::Posted, "work-item"),
        Some("queued")
    );
    assert_eq!(loom.entry_state(&leaf, "worked"), Some("reported"));

    assert_eq!(loom.entry_state(&runner, "admission"), Some("queued"));
    assert_eq!(
        loom.entry_state(&Source::Posted, "admission"),
        Some("queued")
    );
    // A leaf's result bound to nothing has no entry state: it is not
    // placed, and the step makes it the input and holds nothing.
    assert_eq!(loom.entry_state(&leaf, "work-failed"), None);
    assert_eq!(
        loom.entry_state(&Source::Leaf("tell".to_string()), "worked"),
        None
    );
    assert_eq!(
        Defined::new(&table).entry_state(&Source::Posted, "work-item"),
        None
    );
}

/// **`LOOM-entry`.** Where an arrival came from chooses its entry state, as
/// the host knows it. What the envelope says of its sender is not read.
#[test]
fn looms_entry_the_source_decides_and_produced_by_is_not_read() -> TestResult {
    let parts = parts()?;
    let placed_in =
        |arrival: Arrival| placed(&parts, &arrival, None, 0).map(|held| held.envelope.record.state);
    let from = |produced_by: &str| envelope("p2", produced_by, &[], json!({}));

    assert_eq!(placed_in(Arrival::handed(from("depot")))?, "sorting");
    assert_eq!(placed_in(Arrival::handed(from(DEPOT)))?, "sorting");
    assert_eq!(
        placed_in(Arrival::polled(from("inbox"), DEPOT))?,
        "returned"
    );
    assert_eq!(
        placed_in(Arrival::polled(from("inbox"), "http://depot.test/"))?,
        "returned"
    );
    // **`LOOM-start`.** Polled from an upstream no binding names, it is
    // placed at the start.
    assert_eq!(
        placed_in(Arrival::polled(from("depot"), "http://other.test"))?,
        "sorting"
    );
    assert!(placed_in(Arrival::leaf(from("depot"), "weigh")).is_err());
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
        let Err(error) = place::<Parcel>(&unreadable, "sorting", None, 0) else {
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
/// entry, input and time give the same result, whatever was stepped
/// between.
#[test]
fn looms_step_record_same_arguments_same_step() -> TestResult {
    let parts = parts()?;
    let shelved = Held::starting("p1", parcel("shelved"), 0);
    let signed = signature("s1", &["p1"], json!({}));

    let first = step_record(
        &parts.defined(),
        shelved.clone(),
        Some(Input::new(&signed)),
        30,
    )?;
    let other = step_record(&parts.defined(), shelved.clone(), None, 30)?;
    let second = step_record(&parts.defined(), shelved, Some(Input::new(&signed)), 30)?;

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

/// **`LOOM-effects`.** A record that moves through a way out with an effect,
/// and cannot be written as JSON, is an error naming the record: it is not
/// produced as a `null` record, and nothing of the step is returned.
#[test]
fn looms_effects_record_that_cannot_be_written_is_an_error_not_a_null_record() -> TestResult {
    let parts: LoomParts<Unprintable> = post()
        .parts("post")
        .map_err(|errors| format!("{errors:?}"))?;
    let arrival = envelope("p1", "inbox", &[], json!({}));
    let placed = place::<Unprintable>(&arrival, "sorting", None, 1_000)?;

    let Err(error) = step_record(&parts.defined(), placed, None, 1_000) else {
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
    parts.effects = vec!["weigh".to_string(), "label".to_string()];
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

    let Err(error) = serve::held(&engine, "parcel") else {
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

/// **`LOOM-effects`.** A loom may say how the record of a produced envelope
/// is built, as a pure function of the record and the time it entered the
/// state. A type with no payload carries the record itself.
#[test]
fn looms_effects_payload_builds_the_record_of_what_is_produced() -> TestResult {
    let mut parts = parts()?;
    parts.payloads = Payloads::new().with("receipt", |parcel: &Parcel, entered_at| {
        Ok(json!({ "grams": parcel.grams, "shelved_at": entered_at }))
    });
    let arrival = Arrival::handed(envelope("p1", "inbox", &[], json!({"grams": 9})));

    let placed = placed(&parts, &arrival, None, 400)?;
    let step = step_record(&parts.defined(), placed, None, 400)?;

    let receipt = step.produced.last().ok_or("nothing was produced")?;
    assert_eq!(receipt.envelope_type, "receipt");
    assert_eq!(receipt.record, json!({ "grams": 9, "shelved_at": 400 }));
    let weigh = step.produced.first().ok_or("nothing was produced")?;
    assert_eq!(weigh.record.get("state"), Some(&json!("shelved")));
    Ok(())
}

/// **`LOOM-effects`.** A payload that cannot be built is the same error as
/// a record that cannot be written, with the payload's reason.
#[test]
fn looms_effects_payload_that_fails_is_an_error_not_a_null_record() -> TestResult {
    let mut parts = parts()?;
    parts.payloads = Payloads::new().with("receipt", |_: &Parcel, _| Err("no scale".to_string()));
    let placed = Held::starting("p1", parcel("sorting"), 400);

    let Err(error) = step_record(&parts.defined(), placed, None, 400) else {
        return Err("a payload that failed was produced".into());
    };
    assert_eq!(error.record, "p1");
    assert_eq!(error.cause, "no scale");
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

    let wake_at = |now| step_record(&loom, held.clone(), None, now).map(|step| step.wake);
    assert_eq!(wake_at(100)?, Some(110));
    assert_eq!(wake_at(110)?, Some(600));
    assert_eq!(wake_at(600)?, None);
    Ok(())
}
