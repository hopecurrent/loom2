//! A definition is data (decision 0003, plan item 14.7).
//!
//! **`LOOM-construct`.** A definition written as a JSON document is the
//! definition the builder writes: it round-trips, it yields the same table,
//! and what is wrong with it is the `ConstructionError` a Rust one gets.

use std::error::Error;
use std::time::Duration;

use loom_core::{Exited, Expr, Op, Stateful, Times, WayOut, way_out};
use loom_engine::construct::{ConstructionError, Loom, LoomParts};
use loom_engine::define::{
    Carries, Definition, arrived, days, minutes, read_duration, write_duration,
};
use loom_engine::{Command, Line, Verb};
use serde::Serialize;
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// A record with a state and one field a condition reads.
#[derive(Debug, Clone, Serialize)]
struct Ticket {
    state: String,
    green: bool,
}

impl Stateful for Ticket {
    fn state(&self) -> &str {
        &self.state
    }

    fn set_state(&mut self, new_state: String) {
        self.state = new_state;
    }
}

/// A definition that uses every word the builder has.
#[rustfmt::skip]
fn code() -> Definition {
    Definition::new()
        .gate("tests green")
        .start("queued")
        .state("queued")
            .go("leased")
        .state("leased")
            .after(minutes(1)).go("lost")
            .otherwise("running")
        .state("running")
            .after(Duration::from_millis(1_500)).go("lost").named("timeout")
        .state("returned")
            .when(Expr::field("green")).go("candidate")
            .unless(Expr::compare(Op::Lt, Expr::SinceEntered, Expr::literal(5))).go("lost")
        .state("candidate")
        .consumes("work-item")
        .consumes("admission")
        .produces("lease")
            .carrying(
                Carries::fields(["id"])
                    .set("kind", "lease")
                    .entered_at_plus("lease_expiry", minutes(1)),
            )
            .on_entering("leased")
        .produces("candidate").on_entering("candidate")
}

/// The parts of `definition` for a [`Ticket`], or its faults.
fn parts(definition: Definition) -> Result<LoomParts<Ticket>, Vec<ConstructionError>> {
    definition.parts("code")
}

/// What a table says of each row, guards aside.
fn rows(parts: &LoomParts<Ticket>) -> Vec<(&str, &str, &str, &[String])> {
    parts
        .table
        .iter()
        .map(|row| {
            (
                row.from.as_str(),
                row.event.as_str(),
                row.to.as_str(),
                row.effects.as_slice(),
            )
        })
        .collect()
}

/// **`LOOM-construct`.** A definition written to JSON and read back is the
/// same definition, and the two build equal tables: the same rows, and the
/// same way out for a record whatever its state, its fields and the time.
#[test]
fn looms_construct_definition_round_trips_through_json() -> TestResult {
    let built = code();

    let read = Definition::from_json(&built.to_json())?;

    assert_eq!(read, built);
    assert_eq!(read.to_json(), built.to_json());
    let (built, read) = (
        parts(built).map_err(|errors| format!("{errors:?}"))?,
        parts(read).map_err(|errors| format!("{errors:?}"))?,
    );
    assert_eq!(rows(&read), rows(&built));
    assert_eq!(read.manifest.gate, "tests green");
    assert_eq!(read.start, "queued");
    assert_eq!((&read.start, &read.states), (&built.start, &built.states));
    assert!(read.bindings.is_empty() && built.bindings.is_empty());
    assert_eq!(read.produces_on_entering, built.produces_on_entering);
    assert_eq!(read.timeouts, built.timeouts);
    for state in ["queued", "leased", "running", "returned", "candidate"] {
        for green in [true, false] {
            for waited in [0, 4, 5, 1_499, 1_500, 60_000] {
                let ticket = Ticket {
                    state: state.to_string(),
                    green,
                };
                let at = Times::at(10_000 + waited).entered(10_000);
                let taken: WayOut = way_out(&read.table, &ticket, None, &(), at);
                assert_eq!(
                    taken,
                    way_out(&built.table, &ticket, None, &(), at),
                    "{state} {green} {waited}"
                );
            }
        }
    }
    Ok(())
}

/// **`LOOM-construct`.** The document is written by state, in the builder's
/// words: each state under `state` is one object, its ways out in order
/// under `move`, and an unconditioned way out after another holds its state
/// under `otherwise` (decisions 0020 and 0021). This is the whole of it.
#[test]
fn looms_construct_definition_is_written_by_state() -> TestResult {
    let written: Value = serde_json::from_str(&code().to_json())?;

    assert_eq!(
        written,
        json!({
            "start": "queued",
            "gate": "tests green",
            "state": {
                "queued": { "move": [{ "go": "leased" }] },
                "leased": {
                    "move": [
                        { "after": "1m", "go": "lost" },
                        { "otherwise": "running" }
                    ]
                },
                "running": {
                    "move": [{ "after": "1500ms", "go": "lost", "named": "timeout" }]
                },
                "returned": {
                    "move": [
                        { "when": { "field": "green" }, "go": "candidate" },
                        {
                            "unless": { "lt": [{ "since_entered": true }, 5] },
                            "go": "lost"
                        }
                    ]
                },
                "candidate": {}
            },
            "consumes": ["work-item", "admission"],
            "produces": [
                {
                    "record": "lease",
                    "on_entering": "leased",
                    "carries": {
                        "fields": ["id"],
                        "set": { "kind": "lease" },
                        "entered_at_plus": { "lease_expiry": "1m" }
                    }
                },
                { "record": "candidate", "on_entering": "candidate" }
            ]
        })
    );
    Ok(())
}

/// **`LOOM-construct`.** The document is laid out to be read: the states
/// stay in the order written, a way out that fits on a line is on one, and
/// a list that does not fit has a member to a line.
#[test]
fn looms_construct_definition_document_is_laid_out_to_be_read() {
    let text = code().to_json();

    let line = |wanted: &str| text.lines().any(|line| line == wanted);
    assert!(
        line(r#"    "queued": { "move": [{ "go": "leased" }] },"#),
        "{text}"
    );
    assert!(
        line(r#"      "move": [{ "after": "1m", "go": "lost" }, { "otherwise": "running" }]"#),
        "{text}"
    );
    assert!(line(r#"    "candidate": {}"#), "{text}");
    assert!(text.lines().all(|line| line.len() <= 80), "{text}");
    let at = |state: &str| text.find(&format!("\"{state}\": {{"));
    assert!(at("queued") < at("leased") && at("leased") < at("running"));
    assert!(at("running") < at("returned") && at("returned") < at("candidate"));

    // A quote, a backslash and a brace inside a string are part of it.
    let awkward = Definition::new().gate(r#"say "no" to \ and } and ,"#);
    let read = Definition::from_json(&awkward.to_json());
    assert_eq!(read.ok(), Some(awkward));
}

/// **`LOOM-construct`.** A definition read from JSON with a way out that can
/// never be taken gets the error a Rust one gets, and so does one whose
/// start is not a state it has, and one that names no start: every fault,
/// in the same order (**`LOOM-start`**).
///
/// **`LOOM-entry`.** A document names its start and no upstream: the keys
/// that named one, `enters_at` and `enters`, are keys the document does not
/// know, and `entries`, which listed the states a record came in at, is
/// refused in words that say `start` is written in its place.
#[test]
fn looms_construct_definition_read_from_json_gets_the_same_errors() -> TestResult {
    #[rustfmt::skip]
    let built = Definition::new()
        .state("queued")
            .go("leased")
            .when(Expr::field("green")).go("lost")
        .start("nowhere")
        .consumes("work-item");
    let read = Definition::from_json(
        r#"{
            "start": "nowhere",
            "state": {
                "queued": {
                    "move": [
                        { "go": "leased" },
                        { "when": { "field": "green" }, "go": "lost" }
                    ]
                }
            },
            "consumes": ["work-item"]
        }"#,
    )?;

    assert_eq!(read, built.clone());
    let errors = parts(read).err().unwrap_or_default();
    assert_eq!(
        errors,
        [
            ConstructionError::DeadWayOut {
                state: "queued".to_string(),
                to: "lost".to_string(),
            },
            ConstructionError::UnknownStart {
                state: "nowhere".to_string(),
            },
        ]
    );
    assert_eq!(parts(built).err().unwrap_or_default(), errors);
    assert_eq!(
        errors[1].to_string(),
        "the start \"nowhere\" is not a state the loom has"
    );

    let nowhere_to_enter = r#"{ "state": { "queued": { "move": [{ "go": "leased" }] } } }"#;
    let bare = Definition::from_json(nowhere_to_enter)?;
    assert_eq!(bare, Definition::new().state("queued").go("leased").into());
    let errors = parts(bare).err().unwrap_or_default();
    assert_eq!(errors, [ConstructionError::NoStart]);
    assert_eq!(errors[0].to_string(), "the definition names no start");

    let listed = "{ \"entries\": [\"queued\", \"returned\"], \"state\": { \"queued\": {} } }";
    let error = Definition::from_json(listed)
        .err()
        .map(|error| error.to_string());
    assert!(
        error.as_deref().is_some_and(|error| error.starts_with(
            "`entries` is not read: a definition names its one start, as in \"start\": \"received\""
        )),
        "{error:?}"
    );

    for gone in [
        r#"{ "enters_at": "queued" }"#,
        r#"{ "enters": [{ "from": "runner", "at": "queued" }] }"#,
    ] {
        let error = Definition::from_json(gone)
            .err()
            .map(|error| error.to_string());
        assert!(
            error
                .as_deref()
                .is_some_and(|error| error.contains("unknown field `enters")),
            "{error:?}"
        );
    }
    Ok(())
}

/// **`LOOM-start`** / **`LOOM-construct`.** A definition names its start
/// at the top, `"start": "<state>"`, and no other state a record may come
/// in at (decision 0020, points 2 and 8): it builds, and the loom knows its
/// start and its states. A second start cannot be written: the key said
/// twice is a read error.
#[test]
fn looms_start_a_definition_with_a_start_and_no_side_channel_builds() -> TestResult {
    let read = Definition::from_json(
        r#"{
            "start": "received",
            "state": {
                "received": { "move": [{ "when": { "field": "green" }, "go": "ruled" }] },
                "ruling": { "move": [{ "go": "ruled" }] }
            }
        }"#,
    )?;
    assert_eq!(
        read,
        Definition::new()
            .start("received")
            .state("received")
            .when(Expr::field("green"))
            .go("ruled")
            .state("ruling")
            .go("ruled")
            .into()
    );
    let mut parts = parts(read).map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://court.test".to_string();

    let loom = Loom::new(parts).map_err(|errors| format!("{errors:?}"))?;

    assert_eq!(loom.start(), "received");
    assert_eq!(loom.states(), ["received", "ruling", "ruled"]);
    assert!(loom.bindings().is_empty());

    let twice = r#"{ "start": "received", "start": "ruling", "state": { "received": {} } }"#;
    let error = Definition::from_json(twice)
        .err()
        .map(|error| error.to_string());
    assert!(
        error
            .as_deref()
            .is_some_and(|error| error.starts_with("duplicate field `start`")),
        "{error:?}"
    );
    Ok(())
}

/// **`LOOM-construct`.** What `Loom::new` checks, it checks of a definition
/// read from JSON as of any other: a loom with no address of its own is
/// refused, and the same one with an address is built.
#[test]
fn looms_construct_definition_read_from_json_is_validated_by_loom_new() -> TestResult {
    let read = Definition::from_json(
        r#"{
            "start": "sorting",
            "state": {
                "sorting": {
                    "move": [{ "go": "shelved" }]
                }
            },
            "consumes": ["parcel"]
        }"#,
    )?;
    let located = |mut parts: LoomParts<Ticket>| {
        parts.manifest.endpoint = "http://post.test".to_string();
        parts
    };

    let nowhere = parts(read.clone()).map_err(|errors| format!("{errors:?}"))?;
    assert_eq!(
        Loom::new(nowhere).err().unwrap_or_default(),
        [ConstructionError::InvalidEndpoint {
            endpoint: String::new(),
        }]
    );

    let located = located(parts(read).map_err(|errors| format!("{errors:?}"))?);
    assert!(Loom::new(located).is_ok());
    Ok(())
}

/// **`LOOM-construct`.** A document that is not one is refused when it is
/// read, with words that say what is wrong: a key it does not know, a way
/// out with two conditions, `otherwise` written false, `go` beside
/// `otherwise`, a way out that goes nowhere, a length of time that is not
/// one, a condition that is not an expression, a state that is not one.
#[test]
fn looms_construct_definition_document_errors_say_what_is_wrong() {
    let way = |way: &str| format!(r#"{{ "state": {{ "a": {{ "move": [{way}] }} }} }}"#);
    let cases = [
        (r#"{ "tabel": [] }"#.to_string(), "tabel"),
        (way(r#"{ "go": "b", "name": "n" }"#), "name"),
        (
            way(r#"{ "after": "1m", "when": { "field": "f" }, "go": "b" }"#),
            "state \"a\": the way out to \"b\" has more than one condition",
        ),
        (
            way(r#"{ "otherwise": "b", "after": "1m" }"#),
            "more than one condition",
        ),
        (
            way(r#"{ "otherwise": false, "go": "b" }"#),
            "`otherwise` is false; it holds the state it goes to: write { \"otherwise\": \"b\" }",
        ),
        (
            way(r#"{ "otherwise": "b", "go": "c" }"#),
            "`go` \"c\" beside `otherwise` \"b\"",
        ),
        (
            way(r#"{ "otherwise": 3 }"#),
            "the state the way out goes to",
        ),
        (way(r#"{ "after": "soon", "go": "b" }"#), "a length of time"),
        (way(r#"{ "after": 60, "go": "b" }"#), "expected a string"),
        (way(r#"{ "when": "green", "go": "b" }"#), "an expression is"),
        (
            way(r#"{ "when": { "field": "f" } }"#),
            "state \"a\": a way out has no `go`",
        ),
        (way(r#"{ "go": "b", "effects": ["tell"] }"#), "effects"),
        (r#"{ "state": [] }"#.to_string(), "each state"),
        (
            r#"{ "state": { "a": { "moves": [] } } }"#.to_string(),
            "unknown field `moves`, expected one of `run`, `take`, `query`, `move`",
        ),
        (
            r#"{ "state": { "a": "b" } }"#.to_string(),
            "a state: one object, its command under `run`, `take` or `query`, its ways out a list under `move`",
        ),
        (
            r#"{ "produces": [{ "record": "r", "on_entering": "a", "carries": { "copy": [] } }] }"#
                .to_string(),
            "copy",
        ),
        ("{ not json".to_string(), "key must be a string"),
    ];

    for (document, says) in cases {
        let error = Definition::from_json(&document)
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains(says), "{document}: {error:?}");
    }
}

/// **`LOOM-construct`.** A way out with no condition is the same written
/// with `otherwise` or without, wherever it stands; and a state opened twice
/// is written once, with the ways out of both.
#[test]
fn looms_construct_definition_document_has_one_spelling() -> TestResult {
    let plain = Definition::from_json(
        r#"{ "state": { "a": { "move": [{ "after": "1s", "go": "b" }, { "go": "c" }] } } }"#,
    )?;
    let otherwise = Definition::from_json(
        r#"{ "state": { "a": { "move": [{ "after": "1s", "go": "b" }, { "otherwise": "c" }] } } }"#,
    )?;
    assert_eq!(plain, otherwise);
    let first =
        Definition::from_json(r#"{ "state": { "a": { "move": [{ "otherwise": "c" }] } } }"#)?;
    assert_eq!(first, Definition::new().state("a").go("c").into());

    #[rustfmt::skip]
    let twice: Definition = Definition::new()
        .state("a")
            .when(Expr::field("green")).go("b")
        .state("b")
            .go("a")
        .state("a")
            .go("c")
        .into();
    let written: Value = serde_json::from_str(&twice.to_json())?;
    assert_eq!(
        written["state"],
        json!({
            "a": {
                "move": [
                    { "when": { "field": "green" }, "go": "b" },
                    { "otherwise": "c" }
                ]
            },
            "b": { "move": [{ "go": "a" }] }
        })
    );

    // What a type carries is said once: said again, the first stands.
    let said_twice = Definition::new()
        .produces("note")
        .carrying(Carries::fields(["a"]))
        .on_entering("b")
        .produces("note")
        .carrying(Carries::fields(["b"]))
        .on_entering("c");
    let written: Value = serde_json::from_str(&said_twice.to_json())?;
    assert_eq!(
        written["produces"],
        json!([
            { "record": "note", "on_entering": "b", "carries": { "fields": ["a"] } },
            { "record": "note", "on_entering": "c" }
        ])
    );
    Ok(())
}

/// **`LOOM-construct`.** A length of time is a whole number and a unit, and
/// is written in the longest unit that gives a whole number.
#[test]
fn looms_construct_lengths_of_time_are_read_and_written() {
    for (text, duration) in [
        ("500ms", Duration::from_millis(500)),
        ("90s", Duration::from_secs(90)),
        ("10m", minutes(10)),
        ("36h", Duration::from_secs(36 * 3_600)),
        ("7d", days(7)),
        ("0s", Duration::ZERO),
    ] {
        assert_eq!(read_duration(text), Ok(duration), "{text}");
        assert_eq!(write_duration(duration), text);
    }
    assert_eq!(read_duration("60s"), Ok(minutes(1)));
    assert_eq!(write_duration(Duration::from_secs(60)), "1m");
    assert_eq!(write_duration(Duration::from_micros(1_500)), "1ms");

    for wrong in ["", "10", "m", "1.5h", "10 m", "ten minutes", "-1s", "1w"] {
        let error = read_duration(wrong).err().unwrap_or_default();
        assert!(error.contains("a length of time"), "{wrong:?}: {error}");
    }
}

/// **`LOOM-effects`.** What a produced record carries is data: fields of the
/// record that produced it, where it has them; fixed values, which stand
/// over a field; and times counted from when the record entered the state.
#[test]
fn looms_effects_carries_builds_a_produced_record_from_data() {
    let record = json!({ "id": "wi-1", "branch": null, "kind": "fix", "secret": 1 });

    let carries = Carries::fields(["id", "branch", "kind", "absent"])
        .set("kind", "lease")
        .set("ok", true)
        .entered_at_plus("expires", minutes(1))
        .entered_at_plus("never", Duration::MAX);

    assert_eq!(
        carries.of(&record, 1_000),
        json!({
            "id": "wi-1",
            "branch": null,
            "kind": "lease",
            "ok": true,
            "expires": 61_000,
            "never": u64::MAX,
        })
    );
    assert_eq!(Carries::default().of(&record, 0), json!({}));
    assert_eq!(Carries::fields(["id"]).of(&json!(3), 0), json!({}));
}

/// **`LOOM-effects`.** A definition's `carries` is the payload of its parts:
/// a record entering the state produces an envelope whose record is what
/// the definition says, and a type that says nothing carries the record.
#[test]
fn looms_effects_parts_carry_what_the_definition_says() -> TestResult {
    use loom_engine::{Held, step_record};

    #[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
    struct Item {
        state: String,
        id: String,
    }
    impl Stateful for Item {
        fn state(&self) -> &str {
            &self.state
        }
        fn set_state(&mut self, new_state: String) {
            self.state = new_state;
        }
    }

    let read = Definition::from_json(
        r#"{
            "start": "queued",
            "state": { "queued": { "move": [{ "go": "leased" }] } },
            "consumes": ["work-item"],
            "produces": [
                {
                    "record": "lease",
                    "on_entering": "leased",
                    "carries": { "fields": ["id"], "entered_at_plus": { "lease_expiry": "1m" } }
                },
                { "record": "copy", "on_entering": "leased" }
            ]
        }"#,
    )?;
    let parts: LoomParts<Item> = read.parts("dev").map_err(|errors| format!("{errors:?}"))?;
    let item = Item {
        state: "queued".to_string(),
        id: "wi-1".to_string(),
    };

    let stepped = step_record(&parts.defined(), Held::starting("wi-1", item, 0), None, 500)?;

    let records: Vec<&Value> = stepped.produced.iter().map(|e| &e.record).collect();
    assert_eq!(
        records,
        [
            &json!({ "id": "wi-1", "lease_expiry": 60_500 }),
            &json!({ "id": "wi-1", "state": "leased" }),
        ]
    );
    Ok(())
}

/// **`LOOM-construct`.** The form written before decisions 0020 and 0021 is
/// refused when it is read, and the error says what is written in its
/// place: `"states"` is written `"state"`; a state written as a list is one
/// object, its ways out under `move`; `"otherwise": true` beside `go` is
/// `otherwise` holding the state; `go` beside `otherwise` is not written;
/// `"loom"` is not written, for the host names the loom; and `run` on a way
/// out is not written, for a way out runs nothing and a state has a command
/// (decision 0018).
#[test]
fn looms_construct_definition_old_form_is_refused_in_words() {
    let cases = [
        (
            r#"{ "loom": "x", "state": { "a": {} } }"#,
            "`loom` is not read: a definition has no name; the host names the loom, with --name or else the definition's file name",
        ),
        (
            r#"{ "states": { "a": [{ "go": "b" }] } }"#,
            "`states` is not read: the states are written under `state`, each one object with its ways out under `move`",
        ),
        (
            r#"{ "state": { "a": [{ "go": "b" }] } }"#,
            "state \"a\": a state is one object, not a list: write its ways out under `move`",
        ),
        (
            r#"{ "state": { "a": { "move": [{ "after": "1s", "go": "b" }, { "otherwise": true, "go": "c" }] } } }"#,
            "state \"a\": `otherwise` is true; it holds the state it goes to: write { \"otherwise\": \"c\" } in place of `otherwise` and `go`",
        ),
        (
            r#"{ "state": { "a": { "move": [{ "otherwise": "c", "go": "c" }] } } }"#,
            "state \"a\": `go` \"c\" beside `otherwise` \"c\"; `otherwise` holds the state it goes to: write { \"otherwise\": \"c\" }",
        ),
        (
            r#"{ "state": { "a": { "move": [{ "go": "b", "run": [{ "effect": "tell", "results": [] }] }] } } }"#,
            "state \"a\": `run` on a way out is not read: a way out runs nothing, and a state has a command, as in { \"run\": \"./check\", \"move\": [...] }",
        ),
    ];

    for (document, says) in cases {
        let error = Definition::from_json(document)
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains(says), "{document}: {error:?}");
    }
}

/// A definition whose start, `checking`, has the command `line` under the
/// verb `verb`, and after it a guarded passed way out and an unguarded one
/// to `landing`, a failed one to `queued` and a timeout to `queued`.
fn commanded(verb: &str, line: &Value) -> String {
    json!({
        "start": "checking",
        "state": {
            "checking": {
                verb: line,
                "move": [
                    { "passed": "landing", "when": { "eq": ["green", true] } },
                    { "passed": "landing" },
                    { "failed": "queued" },
                    { "after": "30m", "go": "queued" }
                ]
            },
            "landing": {},
            "queued": {}
        }
    })
    .to_string()
}

/// What a table says of each row: where it leaves and goes, the ending it
/// is after, and whether it has a guard.
fn exits(parts: &LoomParts<Ticket>) -> Vec<(&str, &str, Option<Exited>, bool)> {
    parts
        .table
        .iter()
        .map(|row| {
            let to = row.to.as_str();
            (row.from.as_str(), to, row.exited, row.guard.is_some())
        })
        .collect()
}

/// **`LOOM-verb`.** Each of `run`, `take` and `query` is a key of the
/// state: a definition read from JSON, written and read again, is the same
/// definition; the command is written first, before its ways out; and the
/// parts have the command the JSON says.
#[test]
fn looms_verb_each_command_round_trips_through_json() -> TestResult {
    for (word, verb) in [
        ("run", Verb::Run),
        ("take", Verb::Take),
        ("query", Verb::Query),
    ] {
        let read = Definition::from_json(&commanded(word, &json!("./check")))?;
        let written = read.to_json();
        assert_eq!(Definition::from_json(&written)?, read, "{written}");

        let key = format!("\"{word}\": \"./check\"");
        let at = written.find(&key).unwrap_or(usize::MAX);
        assert!(at < written.find("\"move\"").unwrap_or(0), "{written}");

        let parts = parts(read).map_err(|errors| format!("{errors:?}"))?;
        let command = Command {
            state: "checking".to_string(),
            verb,
            line: "./check".into(),
        };
        assert_eq!(parts.commands, [command]);
        assert_eq!(
            exits(&parts),
            [
                ("checking", "landing", Some(Exited::Passed), true),
                ("checking", "landing", Some(Exited::Passed), false),
                ("checking", "queued", Some(Exited::Failed), false),
                ("checking", "queued", None, true),
            ]
        );
    }
    Ok(())
}

/// **`LOOM-exit`.** `passed` and `failed` hold the state the way out goes
/// to, and are written back so; `when` beside `passed` is the row's guard,
/// and opens it only when it holds (R1).
#[test]
fn looms_exit_passed_and_failed_are_read_and_written_as_written() -> TestResult {
    let read = Definition::from_json(&commanded("run", &json!("./check")))?;
    let written: Value = serde_json::from_str(&read.to_json())?;
    assert_eq!(
        written["state"]["checking"],
        json!({
            "run": "./check",
            "move": [
                { "passed": "landing", "when": { "eq": ["green", true] } },
                { "passed": "landing" },
                { "failed": "queued" },
                { "after": "30m", "go": "queued" }
            ]
        })
    );

    let parts = parts(read).map_err(|errors| format!("{errors:?}"))?;
    let guard = parts.table.first().and_then(|row| row.guard.as_ref());
    let opens = |green: bool| {
        let ticket = Ticket {
            state: "checking".to_string(),
            green,
        };
        guard.map(|guard| guard(&ticket, None, None, &(), Times::at(0)).is_none())
    };
    assert_eq!(opens(true), Some(true));
    assert_eq!(opens(false), Some(false));
    Ok(())
}

/// **`LOOM-exit`** / **`LOOM-construct`.** Which way out after a command is
/// never reached is not a fault of the definition: its parts are built, and
/// `Loom::new` says it.
#[test]
fn looms_exit_dead_way_out_after_a_command_is_for_loom_new() -> TestResult {
    let read = Definition::from_json(
        r#"{ "start": "a", "state": { "a": { "run": "./check", "move": [{ "passed": "b" }, { "passed": "c" }] } } }"#,
    )?;
    let mut parts = parts(read).map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://code.test".to_string();
    let faults = Loom::new(parts).err().unwrap_or_default();
    assert_eq!(
        faults,
        [ConstructionError::DeadAfterCommand {
            state: "a".to_string(),
            exited: Exited::Passed,
            to: "c".to_string(),
        }]
    );
    Ok(())
}

/// **`LOOM-verb`.** A command written as a list, the program and each
/// argument, is read as a list and written as one.
#[test]
fn looms_verb_command_written_as_a_list_reads_and_writes_as_a_list() -> TestResult {
    let read = Definition::from_json(&commanded("run", &json!(["./check", "--strict"])))?;
    let written: Value = serde_json::from_str(&read.to_json())?;
    assert_eq!(
        written["state"]["checking"]["run"],
        json!(["./check", "--strict"])
    );
    assert_eq!(Definition::from_json(&read.to_json())?, read);

    let parts = parts(read).map_err(|errors| format!("{errors:?}"))?;
    let line = parts.commands.first().map(|command| command.line.clone());
    let list = Line::List(vec!["./check".to_string(), "--strict".to_string()]);
    assert_eq!(line, Some(list));
    Ok(())
}

/// **`LOOM-verb`** / **`LOOM-exit`.** A state with two commands, or a
/// command that is not a string or a list of strings, is refused when it is
/// read, with words that name the state and say what was expected; and so
/// is `"passed": true`, `go` beside `passed` or `failed`, and a way out
/// after a command with a second condition other than `when`
/// (decision 0021).
#[test]
fn looms_verb_command_that_is_not_one_is_a_read_error() {
    let two = r#"{ "state": { "checking": { "run": "./a", "take": "./b" } } }"#.to_string();
    let way = |way: &str| {
        format!(r#"{{ "state": {{ "checking": {{ "run": "./a", "move": [{way}] }} }} }}"#)
    };
    let cases = [
        (
            way(r#"{ "passed": true, "go": "landing" }"#),
            "state \"checking\": `passed` is true; it holds the state it goes to: write { \"passed\": \"landing\" } in place of `passed` and `go`",
        ),
        (
            way(r#"{ "failed": "queued", "go": "queued" }"#),
            "state \"checking\": `go` \"queued\" beside `failed` \"queued\"; `failed` holds the state it goes to: write { \"failed\": \"queued\" }",
        ),
        (
            way(r#"{ "passed": "landing", "after": "1m" }"#),
            "state \"checking\": the way out to \"landing\" has more than one condition",
        ),
        (
            way(r#"{ "failed": "queued", "unless": { "field": "f" } }"#),
            "the way out to \"queued\" has more than one condition",
        ),
        (
            way(r#"{ "passed": "landing", "failed": "queued" }"#),
            "the way out to \"landing\" has more than one condition",
        ),
        (
            way(r#"{ "otherwise": "landing", "passed": "landing" }"#),
            "the way out to \"landing\" has more than one condition",
        ),
        (
            two,
            "state \"checking\": `run` and `take`: a state has at most one command, under one of `run`, `take` and `query`",
        ),
        (
            commanded("query", &json!(3)),
            "state \"checking\": `query`: invalid type: integer `3`, expected a command: a string, the line to run, or a list of strings, the program and each argument",
        ),
        (
            commanded("run", &json!({ "line": "./check" })),
            "expected a command: a string, the line to run, or a list of strings",
        ),
        (
            commanded("run", &json!(["./check", 3])),
            "state \"checking\": `run`: a command's list holds strings, the program and each argument, not 3",
        ),
        (
            commanded("take", &json!([])),
            "state \"checking\": `take`: a command's list is empty: it holds the program, then each argument",
        ),
    ];

    for (document, says) in cases {
        let error = Definition::from_json(&document)
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains(says), "{document}: {error:?}");
    }
}

/// `built`, read back from `json`, is the same definition, and `built`
/// writes `json`, laid out as it is.
fn mirrors(built: &Definition, json: &str) -> TestResult {
    assert_eq!(&Definition::from_json(json)?, built, "{json}");
    assert_eq!(built.to_json(), json);
    Ok(())
}

/// **`LOOM-verb`.** `.run(line)`, `.take(line)` and `.query(line)` on an
/// open state are the keys `run`, `take` and `query` of the state: the
/// definition the calls write is the one its JSON reads as, and writes
/// that JSON. A line is a string or a list, as in the document.
#[test]
fn looms_verb_the_rust_calls_for_a_command_mirror_the_json() -> TestResult {
    let document = |command: &str| {
        format!(
            "{{\n  \"start\": \"checking\",\n  \"state\": {{ \"checking\": {{ {command} }} }},\n  \"consumes\": [],\n  \"produces\": []\n}}"
        )
    };
    for word in ["run", "take", "query"] {
        let state = Definition::new().start("checking").state("checking");
        let built = match word {
            "run" => state.run("./check"),
            "take" => state.take("./check"),
            _ => state.query("./check"),
        };
        mirrors(
            &built.into(),
            &document(&format!("\"{word}\": \"./check\"")),
        )?;
    }

    let built = Definition::new()
        .start("checking")
        .state("checking")
        .run(["./check", "--strict"]);
    let json = document(r#""run": ["./check", "--strict"]"#);
    mirrors(&built.into(), &json)
}

/// **`LOOM-exit`.** `.passed(state)` and `.failed(state)` are the ways out
/// after the command, each holding its state, and `.when(…)` after one is
/// the `when` beside it (R1): the definition the calls write is the one
/// its JSON reads as, and writes that JSON.
#[test]
#[rustfmt::skip]
fn looms_exit_the_rust_calls_for_passed_and_failed_mirror_the_json() -> TestResult {
    let built = Definition::new()
        .start("checking")
        .state("checking")
            .run("./check")
            .passed("landing").when(Expr::compare(Op::Eq, Expr::field("green"), Expr::literal(true)))
            .passed("landing")
            .failed("queued")
            .after(minutes(30)).go("queued")
        .state("landing")
        .state("queued");
    let json = r#"{
  "start": "checking",
  "state": {
    "checking": {
      "run": "./check",
      "move": [
        { "passed": "landing", "when": { "eq": ["green", true] } },
        { "passed": "landing" },
        { "failed": "queued" },
        { "after": "30m", "go": "queued" }
      ]
    },
    "landing": {},
    "queued": {}
  },
  "consumes": [],
  "produces": []
}"#;
    mirrors(&built.into(), json)?;

    let built = Definition::new()
        .start("checking")
        .state("checking")
            .take("./check")
            .failed("queued").when(Expr::field("green"))
            .failed("parked")
            .passed("landing");
    let json = r#"{
  "start": "checking",
  "state": {
    "checking": {
      "take": "./check",
      "move": [
        { "failed": "queued", "when": { "field": "green" } },
        { "failed": "parked" },
        { "passed": "landing" }
      ]
    }
  },
  "consumes": [],
  "produces": []
}"#;
    mirrors(&built.into(), json)?;

    let built = Definition::new()
        .start("a")
        .state("a")
            .run("./a")
            .passed("b")
        .state("b");
    let json = r#"{
  "start": "a",
  "state": { "a": { "run": "./a", "move": [{ "passed": "b" }] }, "b": {} },
  "consumes": [],
  "produces": []
}"#;
    mirrors(&built.into(), json)
}

/// **`LOOM-start`** / **`LOOM-construct`.** `.start(state)` is `start` at
/// the top of the document, on the definition or after a state; said
/// twice, the last one stands, as a definition has one start: the
/// definition the calls write is the one its JSON reads as, and writes
/// that JSON.
#[test]
fn looms_start_the_rust_call_for_start_mirrors_the_json() -> TestResult {
    let json = "{\n  \"start\": \"checking\",\n  \"state\": { \"checking\": { \"move\": [{ \"go\": \"done\" }] } },\n  \"consumes\": [],\n  \"produces\": []\n}";
    let built = Definition::new()
        .start("checking")
        .state("checking")
        .go("done");
    mirrors(&built.into(), json)?;

    let built = Definition::new()
        .start("done")
        .state("checking")
        .go("done")
        .start("checking");
    mirrors(&built, json)
}

/// **`LOOM-construct`.** `.otherwise(state)` holds the state, as
/// `otherwise` does in the document (decision 0021): the definition the
/// calls write is the one its JSON reads as, and writes that JSON.
#[test]
#[rustfmt::skip]
fn looms_construct_the_rust_call_for_otherwise_mirrors_the_json() -> TestResult {
    let built = Definition::new()
        .start("ruling")
        .state("ruling")
            .when(Expr::field("green")).go("building")
            .otherwise("parked");
    let json = r#"{
  "start": "ruling",
  "state": {
    "ruling": {
      "move": [
        { "when": { "field": "green" }, "go": "building" },
        { "otherwise": "parked" }
      ]
    }
  },
  "consumes": [],
  "produces": []
}"#;
    mirrors(&built.into(), json)
}

/// **`LOOM-construct`.** A condition that waits for an arrival nothing can
/// cause is refused: a record type the definition does not consume, under
/// a `not` or in an `unless` too. A consumed type may be waited for. Built
/// or read from JSON, the faults are the same.
#[test]
fn looms_construct_an_arrival_nothing_causes_is_refused() -> TestResult {
    #[rustfmt::skip]
    let hoping = Definition::new()
        .start("waiting")
        .state("waiting")
            .when(arrived("letter")).go("read")
            .when(arrived("parcel")).go("opened")
            .unless(arrived("postcard")).go("waiting")
        .state("read")
            .when(Expr::negate(arrived("card"))).go("waiting")
        .consumes("parcel");

    let read = Definition::from_json(&hoping.to_json())?;
    let errors = parts(hoping).err().unwrap_or_default();
    assert_eq!(parts(read).err().unwrap_or_default(), errors);
    let nothing = |state: &str, record_type: &str| ConstructionError::NothingCausesArrival {
        state: state.to_string(),
        record_type: record_type.to_string(),
    };
    assert_eq!(
        errors,
        [
            nothing("waiting", "letter"),
            nothing("waiting", "postcard"),
            nothing("read", "card"),
        ]
    );
    assert_eq!(
        errors[0].to_string(),
        "state \"waiting\": a way out waits for \"letter\" to arrive, and nothing can cause \
         one; declare \"letter\" as a result of a run, or say the definition consumes it"
    );
    Ok(())
}
