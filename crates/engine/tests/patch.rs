//! A held record patched or deleted (decision 0044): `Engine::patch` and
//! `Engine::delete`, over a store in memory.

use std::error::Error;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use stol_engine::construct::Stol;
use stol_engine::define::Weave;
use stol_engine::step::no_such_state;
use stol_engine::{Arrival, Engine, Gone, Held, MemoryStore, Reason, StepError, Store};

type TestResult = Result<(), Box<dyn Error>>;

/// A question waits in `asking` until it has an `answer`, is then told by
/// a command, and waits in `parked` for a minute.
const ASKING: &str = r#"{
  "weavecode": 0.1,
  "start": "asking",
  "event": { "fields": ["q"] },
  "state": {
    "asking": { "move": [{ "when": { "ne": ["answer", null] }, "go": "answered" }] },
    "answered": { "run": "tell", "move": [{ "completed": "parked" }] },
    "parked": { "move": [{ "after": "1m", "go": "asking" }] }
  }
}"#;

/// The engine of [`ASKING`], its records read as `R`.
fn engine<R>() -> Result<Engine<R, MemoryStore<R>>, Box<dyn Error>>
where
    R: Serialize + for<'de> Deserialize<'de> + Clone + 'static,
{
    let mut parts = Weave::from_json(ASKING)?
        .parts::<R, ()>("asking")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://asking.test".to_string();
    let stol = Stol::new(parts).map_err(|errors| format!("{errors:?}"))?;
    Ok(Engine::new(stol, MemoryStore::new()))
}

/// The fields of `patch`, a JSON object.
fn fields(patch: Value) -> Map<String, Value> {
    patch.as_object().cloned().unwrap_or_default()
}

/// The record held under `id`.
fn held<R>(engine: &Engine<R, MemoryStore<R>>, id: &str) -> Result<Held<R>, String>
where
    R: Serialize + for<'de> Deserialize<'de> + Clone,
{
    let held = engine.store().get(id).cloned();
    held.ok_or_else(|| format!("no record is held under {id}"))
}

/// **`STOL-patch`.** A patch lays its fields over the record as a JSON
/// Merge Patch (RFC 7396): a field given is set, one given as `null` is
/// removed, an object given is laid over what is there, which it replaces
/// when that is no object. The record's state and time of entry stay; its
/// log gains the patch.
#[test]
fn stol_patch_lays_a_merge_patch_over_the_record() -> TestResult {
    let mut engine = engine::<Value>()?;
    let asked =
        json!({ "q": "one", "by": { "name": "ada", "team": "x" }, "tags": "none", "draft": true });
    engine.step(&[Arrival::handed(asked)], &[], 1_000)?;

    let patch = fields(json!({
        "draft": null,
        "absent": null,
        "by": { "team": null, "role": "lead" },
        "tags": { "first": "a", "none": null },
        "more": { "deep": { "er": 1 } },
        "n": 7
    }));
    let stepped = engine
        .patch(held(&engine, "1")?, &patch, 2_000)?
        .map_err(|unreadable| unreadable.to_string())?;

    assert!(stepped.moved.is_empty() && stepped.started.is_empty() && stepped.gone.is_empty());
    assert_eq!(stepped.wake, None);
    let after = held(&engine, "1")?;
    assert_eq!(
        after.record,
        json!({
            "q": "one",
            "by": { "name": "ada", "role": "lead" },
            "tags": { "first": "a" },
            "more": { "deep": { "er": 1 } },
            "n": 7
        })
    );
    assert_eq!((after.state.as_str(), after.since), ("asking", 1_000));
    let log: Vec<(Option<&str>, &str, Reason, u64)> = after
        .log
        .iter()
        .map(|entry| {
            (
                entry.from.as_deref(),
                entry.to.as_str(),
                entry.reason,
                entry.at,
            )
        })
        .collect();
    assert_eq!(
        log,
        [
            (None, "asking", Reason::Posted, 1_000),
            (None, "asking", Reason::Patched, 2_000),
        ]
    );
    Ok(())
}

/// **`STOL-patch`** / **`STOL-ladder`** / **`STOL-verb`.** After a patch
/// the ways out of the record's state are tried with the record as it now
/// is: a `when` the patch opened is taken, the move is said with the
/// fields the weave names and written in the log after the patch, and the
/// command of the state entered is started with the record as patched.
#[test]
fn stol_patch_tries_the_ways_out_with_the_record_as_it_now_is() -> TestResult {
    let mut engine = engine::<Value>()?;
    engine.step(&[Arrival::handed(json!({ "q": "one" }))], &[], 1_000)?;

    let patch = fields(json!({ "answer": 42 }));
    let stepped = engine
        .patch(held(&engine, "1")?, &patch, 2_000)?
        .map_err(|unreadable| unreadable.to_string())?;

    assert_eq!(stepped.moved.len(), 1);
    let moved = &stepped.moved[0];
    assert_eq!(
        (
            moved.id.as_str(),
            moved.from.as_str(),
            moved.to.as_str(),
            moved.reason
        ),
        ("1", "asking", "answered", Reason::When)
    );
    assert_eq!(serde_json::to_value(&moved.record)?, json!({ "q": "one" }));
    assert_eq!(stepped.started.len(), 1);
    assert_eq!(
        stepped.started[0].record,
        json!({ "q": "one", "answer": 42 })
    );
    let after = held(&engine, "1")?;
    assert_eq!((after.state.as_str(), after.since), ("answered", 2_000));
    assert_eq!(after.command, Some(stepped.started[0].number));
    let reasons: Vec<Reason> = after.log.iter().map(|entry| entry.reason).collect();
    assert_eq!(reasons, [Reason::Posted, Reason::Patched, Reason::When]);
    Ok(())
}

/// **`STOL-patch`** / **`STOL-timeout`.** A record patched where a timeout
/// waits keeps its time of entry, so the timeout opens when it would have.
#[test]
fn stol_patch_keeps_the_time_a_timeout_opens() -> TestResult {
    let mut engine = engine::<Value>()?;
    engine.step(
        &[Arrival::sent(json!({ "q": "one" }), "parked")],
        &[],
        1_000,
    )?;

    let stepped = engine
        .patch(held(&engine, "1")?, &fields(json!({ "q": "two" })), 30_000)?
        .map_err(|unreadable| unreadable.to_string())?;

    assert_eq!(stepped.wake, Some(61_000));
    assert_eq!(engine.store().wake("1"), Some(61_000));
    Ok(())
}

/// A question whose answer is a number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Question {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    answer: Option<u64>,
}

/// **`STOL-patch`.** A record that, patched, is not one this stol can
/// read is not patched: the inner error says why, and the store holds it
/// as it was.
#[test]
fn stol_patch_that_makes_the_record_unreadable_changes_nothing() -> TestResult {
    let mut engine = engine::<Question>()?;
    engine.step(&[Arrival::handed(json!({}))], &[], 1_000)?;
    let before = held(&engine, "1")?;

    let patched = engine.patch(before.clone(), &fields(json!({ "answer": "x" })), 2_000)?;

    let Err(unreadable) = patched else {
        return Err("a record that cannot be read was patched".into());
    };
    assert!(
        unreadable
            .to_string()
            .starts_with("the record is not one this stol can read")
    );
    assert_eq!(held(&engine, "1")?, before);
    Ok(())
}

/// A question that cannot be written as JSON: its `Serialize` always fails.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Unprintable {}

impl Serialize for Unprintable {
    fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("unwritable"))
    }
}

/// **`STOL-patch`.** A record that cannot be written as JSON cannot be
/// patched: the step fails, naming it, and nothing changes.
#[test]
fn stol_patch_of_a_record_that_cannot_be_written_fails() -> TestResult {
    let mut engine = engine::<Unprintable>()?;
    engine.step(&[Arrival::handed(json!({}))], &[], 1_000)?;
    let before = held(&engine, "1")?;

    let Err(error) = engine.patch(before.clone(), &Map::new(), 2_000) else {
        return Err("a record that cannot be written was patched".into());
    };

    let StepError::Unwritable(unwritable) = &error else {
        return Err(format!("not an unwritable record: {error}").into());
    };
    assert_eq!(unwritable.record, "1");
    assert_eq!(held(&engine, "1")?, before);
    Ok(())
}

/// **`STOL-delete`** / **`STOL-gone`.** A record deleted is forgotten, its
/// wake time and its command's number with it, and the step names it gone
/// with the reason `Deleted`, the state it left and the fields the weave
/// names.
#[test]
fn stol_delete_forgets_the_record_and_says_it_deleted() -> TestResult {
    let mut engine = engine::<Value>()?;
    let asked = json!({ "q": "one", "answer": 1 });
    let stepped = engine.step(&[Arrival::handed(asked)], &[], 1_000)?;
    let number = stepped.started[0].number;
    engine.step(
        &[Arrival::sent(json!({ "q": "two" }), "parked")],
        &[],
        1_000,
    )?;

    let stepped = engine.delete(&held(&engine, "1")?)?;

    assert_eq!(stepped.gone.len(), 1);
    let Gone {
        id,
        from,
        reason,
        record,
    } = &stepped.gone[0];
    assert_eq!(
        (id.as_str(), from.as_str(), *reason),
        ("1", "answered", Reason::Deleted)
    );
    assert_eq!(serde_json::to_value(record)?, json!({ "q": "one" }));
    assert!(stepped.moved.is_empty() && stepped.started.is_empty());
    assert_eq!(stepped.wake, Some(61_000));
    assert!(engine.store().get("1").is_none());
    assert!(engine.store().commanded(number)?.is_none());
    assert_eq!(engine.store().len(), 1);
    Ok(())
}

/// **`STOL-side-channel`.** A state the stol has not is refused in one
/// set of words, for a post sent to it and for a list asked by it.
#[test]
fn stol_side_channel_a_state_the_stol_has_not_is_said_in_one_way() -> TestResult {
    let mut engine = engine::<Value>()?;
    let stepped = engine.step(&[Arrival::sent(json!({}), "nowhere")], &[], 1_000)?;
    assert_eq!(
        stepped.outcomes,
        [stol_engine::Outcome::Refused {
            reason: no_such_state("nowhere")
        }]
    );
    assert_eq!(
        no_such_state("nowhere"),
        "\"nowhere\" is not a state the stol has"
    );
    Ok(())
}
