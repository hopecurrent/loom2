//! `check`: every fault the host would refuse a weave for, each placed in
//! the weave's text (decision 0026, point 2; plan item 24.1).
//!
//! The check is a function of the text, with no IO, so a language server
//! can call it in its own process. It adds no rule of its own: its faults
//! are the ones reading and building the weave return.

use std::error::Error;

use stol_engine::construct::Stol;
use stol_engine::define::Weave;
use stol_tools::check::{Fault, Place, check, namings, refused, warnings};

type TestResult = Result<(), Box<dyn Error>>;

/// The dev example, as the host reads it.
const DEV: &str = include_str!("../../../examples/weaves/dev.stol.json");

/// Each fault as `check` says it: `<line>:<column>: <message>`.
fn said(weave: &str) -> Vec<String> {
    check(weave).iter().map(ToString::to_string).collect()
}

/// Each fault's place, as `(line, column, path)`.
fn placed(weave: &str) -> Vec<(usize, usize, String)> {
    check(weave)
        .into_iter()
        .map(|fault| (fault.line, fault.column, fault.path))
        .collect()
}

/// Decision 0026, item 24.1: a weave with no fault has none. The dev
/// example is one.
#[test]
fn check_0026_finds_no_fault_in_the_dev_example() {
    assert_eq!(check(DEV), Vec::<Fault>::new());
}

/// Decision 0026, item 24.1: a weave that does not parse is one fault, at
/// serde's own line and column, its message serde's without the place.
#[test]
fn check_0026_places_a_weave_that_does_not_parse_where_serde_does() -> TestResult {
    let weave = "{\n  \"weavecode\": 0.1,\n  \"start\": \"a\"\n  \"state\": {}\n}\n";
    let Err(serde) = Weave::from_json(weave) else {
        return Err("the weave parsed".into());
    };

    assert_eq!(
        placed(weave),
        [(serde.line(), serde.column(), String::new())]
    );
    assert_eq!(said(weave), ["4:3: expected `,` or `}`"]);
    Ok(())
}

/// Decision 0026, item 24.1: a key the document does not know is a fault
/// of reading it, as the host's, said in serde's words.
#[test]
fn check_0026_says_an_unknown_key_as_reading_does() {
    let weave = "{ \"weavecode\": 0.1, \"start\": \"a\", \"stat\": {} }";

    assert_eq!(
        said(weave),
        [
            "1:40: unknown field `stat`, expected one of `weavecode`, `loom`, `start`, `says`, `event`, `entries`, `state`, `states`, `$schema`"
        ]
    );
}

/// Decision 0026, item 24.1: every fault building the weave returns is
/// said, not the first, each with the message the host would refuse it
/// with.
#[test]
fn check_0026_says_every_fault_building_returns() -> TestResult {
    let weave = r#"{
  "weavecode": 0.1,
  "start": "a",
  "state": {
    "a": {
      "run": "./x",
      "move": [
        { "completed": "b" },
        { "completed": "c" },
        { "go": "d" }
      ]
    },
    "b": { "move": [{ "failed": "a" }] }
  }
}"#;
    let mut parts = Weave::from_json(weave)?
        .parts::<(), ()>("weave")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://127.0.0.1".to_string();
    let host: Vec<String> = Stol::new(parts)
        .err()
        .unwrap_or_default()
        .iter()
        .map(ToString::to_string)
        .collect();
    let messages: Vec<String> = check(weave).into_iter().map(|f| f.message).collect();

    assert_eq!(host.len(), 3);
    assert_eq!(messages, host);
    Ok(())
}

/// Decision 0034, point 4: a weave's faults are found in one place.
/// [`refused`] says what building the weave refuses, in the host's words,
/// and `check` says the same faults, placed; a weave with none has none.
#[test]
fn check_0034_finds_the_faults_refused_finds() -> TestResult {
    let weave = r#"{
  "weavecode": 0.1,
  "start": "a",
  "state": {
    "a": { "move": [{ "go": "b" }, { "otherwise": "c" }] },
    "b": { "run": "./x", "move": [{ "go": "a" }] }
  }
}"#;
    let refusals: Vec<String> = refused(&Weave::from_json(weave)?)
        .iter()
        .map(ToString::to_string)
        .collect();
    let messages: Vec<String> = check(weave).into_iter().map(|f| f.message).collect();

    assert_eq!(refusals.len(), 2, "{refusals:?}");
    assert_eq!(messages, refusals);
    assert!(refused(&Weave::from_json(DEV)?).is_empty());
    Ok(())
}

/// Decision 0026, item 24.1: a way out's fault is placed at its entry
/// under `move`, and its path is the JSON Pointer to that entry.
#[test]
fn check_0026_places_a_way_outs_fault_at_its_entry() {
    let weave = r#"{
  "weavecode": 0.1,
  "start": "a",
  "state": {
    "a": {
      "run": "./x",
      "move": [
        { "completed": "b" },
        { "completed": "c" },
        { "go": "d" }
      ]
    },
    "b": { "move": [{ "failed": "a" }] }
  }
}"#;

    assert_eq!(
        placed(weave),
        [
            (13, 21, "/state/b/move/0".to_string()),
            (9, 9, "/state/a/move/1".to_string()),
            (10, 9, "/state/a/move/2".to_string()),
        ]
    );
}

/// Decision 0026, item 24.1: a way out written after one with no
/// condition is placed at its own entry, not at the first that goes to
/// the same state. Numbers, `true` and `null` written before it are
/// stepped over.
#[test]
fn check_0026_places_a_dead_way_out_at_the_one_that_is_dead() {
    let weave = r#"{"weavecode": 0.1, "start": "a", "state": {"a": {"move": [
  { "when": { "eq": ["size", 3] }, "go": "b" },
  { "when": { "eq": ["open", true] }, "go": "b" },
  { "when": { "eq": ["gone", null] }, "go": "b" },
  { "go": "c" },
  { "when": { "field": "y" }, "go": "b" }
]}}}"#;

    assert_eq!(
        said(weave),
        [
            "6:3: state \"a\": the way out to \"b\" can never be taken, it is written after a way out with no condition"
        ]
    );
    assert_eq!(placed(weave)[0].2, "/state/a/move/4");
}

/// Decision 0026, item 24.1: a way out with an empty field is placed at
/// its entry, in a state named by the empty string too.
#[test]
fn check_0026_places_an_empty_field_at_its_entry() {
    let weave = "{\"weavecode\":0.1,\"start\": \"\\u0061\", \"state\": {\"a\": {\"move\": [{\"go\": \"\"}]}}}";

    assert_eq!(placed(weave), [(1, 62, "/state/a/move/0".to_string())]);
}

/// Decision 0026, item 24.1: a state's fault is placed at that state's
/// key under `state`. A state written twice, each with a command, has two.
#[test]
fn check_0026_places_a_states_fault_at_its_key() {
    let weave = r#"{
  "weavecode": 0.1,
  "start": "a",
  "state": {
    "a": { "run": "./x", "move": [{ "completed": "b" }] },
    "a": { "run": "./y" }
  }
}"#;

    assert_eq!(
        said(weave),
        [
            "5:5: state \"a\" has more than one command; a state has at most one, and two commands are two states"
        ]
    );
    assert_eq!(placed(weave)[0].2, "/state/a");
}

/// Decision 0026, item 24.1: the start's fault is placed at `start`.
#[test]
fn check_0026_places_the_starts_fault_at_start() {
    let unknown = "{\n  \"weavecode\": 0.1,\n  \"state\": { \"a\": { \"move\": [{ \"go\": \"b\" }] } },\n  \"start\": \"z\"\n}";
    let empty = "{ \"weavecode\": 0.1, \"start\": \"\", \"state\": { \"a\": { \"move\": [{ \"go\": \"b\" }] } } }";

    assert_eq!(
        said(unknown),
        ["4:3: the start \"z\" is not a state the stol has"]
    );
    assert_eq!(placed(unknown)[0].2, "/start");
    assert_eq!(said(empty), ["1:21: the weave names no start"]);
}

/// Decision 0026, item 24.1: a fault that names no place is at 1:1, with
/// the path of the whole weave: no start written, no way out at all, and
/// no `weavecode` (decision 0025, point 12).
#[test]
fn check_0026_places_a_fault_that_names_no_place_at_the_top() {
    let no_start =
        "\n\n{ \"weavecode\": 0.1, \"state\": { \"a\": { \"move\": [{ \"go\": \"b\" }] } } }";
    let no_way_out = "{ \"weavecode\": 0.1, \"start\": \"a\", \"state\": { \"a\": {} } }";

    let no_weavecode = "{\n  \"start\": \"a\",\n  \"state\": { \"a\": {} }\n}";

    assert_eq!(placed(no_start), [(1, 1, String::new())]);
    assert_eq!(
        said(no_weavecode),
        [
            "1:1: a weave says the weavecode version it is written in, at the top: write \"weavecode\": 0.1"
        ]
    );
    assert_eq!(said(no_way_out), ["1:1: the table has no rows"]);
}

/// Decision 0026, item 24.1: a key is found by what it says, escapes
/// read, and a pointer escapes `~` and `/` as RFC 6901 says.
#[test]
fn check_0026_finds_a_key_written_with_escapes() {
    let weave = r#"{"weavecode":0.1,"start": "a/b~", "state": {"a\/b~": {"move": [{"go": "c"}, {"go": "d"}]}}}"#;

    assert_eq!(placed(weave), [(1, 77, "/state/a~1b~0/move/1".to_string())]);
}

/// Decision 0026, item 24.1: a column counts the bytes of its line, as
/// serde's does, and the first is 1.
#[test]
fn check_0026_counts_a_column_in_bytes_as_serde_does() {
    let weave = "{\"weavecode\":0.1,\"start\": \"é\", \"state\": {\"é\": {\"move\": [{\"go\": \"x\"}, {\"go\": \"y\"}]}}}";

    assert_eq!(said(weave).len(), 1);
    assert_eq!(placed(weave)[0].1, 72);
}

/// A weave whose way out goes to `acepted`, a state it does not write
/// under `state`: the host starts it, and makes `acepted` a state with no
/// way out.
const UNWRITTEN: &str = r#"{
  "weavecode": 0.1,
  "start": "new",
  "state": {
    "new": { "move": [{ "after": "1d", "go": "accepted" }, { "go": "acepted" }] },
    "accepted": {}
  }
}"#;

/// Decision 0026, item 25.1: a way out to a state the weave does not write
/// under `state` is a warning, placed at its entry under `move` as a way
/// out's fault is, code `unwritten-state`; it is not a fault, for the host
/// starts the weave.
#[test]
fn check_0026_warns_of_a_way_out_to_a_state_not_written_at_the_way_out() {
    assert_eq!(check(UNWRITTEN), Vec::<Fault>::new());
    assert_eq!(
        warnings(UNWRITTEN),
        [Fault {
            line: 5,
            column: 60,
            path: "/state/new/move/1".to_string(),
            code: "unwritten-state",
            message: "state \"new\": the way out to \"acepted\" goes to a state the weave does not write under \"state\"; the stol makes it a state with no way out".to_string(),
        }]
    );
}

/// Decision 0026, item 25.1: a weave with no such way out has no warning;
/// nor has one that does not parse, whose fault `check` says.
#[test]
fn check_0026_has_no_warning_without_such_a_way_out() {
    assert_eq!(warnings(DEV), Vec::<Fault>::new());
    assert_eq!(warnings("{ \"start\": "), Vec::<Fault>::new());
}

/// Decision 0026, item 25.1: the start is no exception: a way out to a
/// start not written under `state` is a warning, one for each such way
/// out, in the order written, beside any fault the weave has.
#[test]
fn check_0026_warns_of_each_way_out_beside_the_faults() {
    let weave = r#"{ "weavecode": 0.1, "start": "b", "state": { "a": { "move": [{ "go": "b" }, { "go": "c" }] } } }"#;

    assert_eq!(
        check(weave)
            .iter()
            .map(|fault| fault.code)
            .collect::<Vec<_>>(),
        ["dead-way-out"]
    );
    let warned: Vec<(usize, String)> = warnings(weave)
        .into_iter()
        .filter(|warning| warning.code == "unwritten-state")
        .map(|warning| (warning.column, warning.path))
        .collect();
    assert_eq!(
        warned,
        [
            (62, "/state/a/move/0".to_string()),
            (77, "/state/a/move/1".to_string())
        ]
    );
}

/// Finding 88's weave: `ci-result` is not the start and no way out goes to
/// it.
const POSTED: &str = r#"{
  "weavecode": 0.1,
  "start": "waiting",
  "state": {
    "waiting": { "run": "ok", "move": [{ "completed": "done" }, { "failed": "done" }] },
    "done": {},
    "ci-result": {}
  }
}"#;

/// Each warning's code and path.
fn warned(weave: &str) -> Vec<(&'static str, String)> {
    warnings(weave)
        .into_iter()
        .map(|warning| (warning.code, warning.path))
        .collect()
}

/// Decision 0026, item 25.7, `STOL-side-channel`: a state that is not the
/// start and that no way out goes to is a warning, placed at its key under
/// `state`, code `reached-only-by-a-post`: only a post that names it
/// places a record there. It is not a fault.
#[test]
fn check_0026_side_channel_warns_of_a_state_only_a_post_reaches_at_its_key() {
    assert_eq!(check(POSTED), Vec::<Fault>::new());
    assert_eq!(
        warnings(POSTED),
        [Fault {
            line: 7,
            column: 5,
            path: "/state/ci-result".to_string(),
            code: "reached-only-by-a-post",
            message: "state \"ci-result\": it is not the start and no way out goes to it; only a post that names it, POST /records?state=ci-result, places a record here".to_string(),
        }]
    );
}

/// Decision 0026, item 25.7, `STOL-side-channel`: the start is never said,
/// though no way out goes to it.
#[test]
fn check_0026_side_channel_never_says_the_start() {
    let weave = r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "go": "b" }] }, "b": {} } }"#;

    assert_eq!(warned(weave), []);
}

/// Decision 0026, item 25.7, `STOL-side-channel`: a state whose only way in
/// is its own way out is said: that way out brings no record in.
#[test]
fn check_0026_side_channel_says_a_state_whose_only_way_in_is_its_own() {
    let weave = r#"{
  "weavecode": 0.1,
  "start": "a",
  "state": {
    "a": { "move": [{ "go": "c" }] },
    "b": { "move": [{ "after": "1h", "go": "b" }, { "go": "c" }] },
    "c": {}
  }
}"#;

    assert_eq!(
        warned(weave),
        [("reached-only-by-a-post", "/state/b".to_string())]
    );
}

/// Decision 0026, item 25.7, `STOL-side-channel`: the intake example, whose
/// stol posts to `ruling`, warns of `ruling` alone, and has no fault.
#[test]
fn check_0026_side_channel_warns_of_ruling_alone_in_the_intake_example() {
    let intake = include_str!("../../../examples/intake/intake.stol.json");

    assert_eq!(check(intake), Vec::<Fault>::new());
    assert_eq!(
        warned(intake),
        [("reached-only-by-a-post", "/state/ruling".to_string())]
    );
}

/// Decision 0026, point 7; item 24.9: `namings` passes over a key that is
/// neither `start` nor `state`, and still names the states after it.
#[test]
fn check_0026_namings_pass_over_a_key_that_names_no_state() {
    let weave = r#"{ "note": "x", "start": "a", "state": { "a": {} } }"#;

    let found: Vec<(String, Place)> = namings(weave)
        .into_iter()
        .map(|naming| (naming.state, naming.place))
        .collect();
    assert_eq!(
        found,
        [
            ("a".to_string(), Place::Start),
            ("a".to_string(), Place::Key)
        ]
    );
}

/// A weave that points an editor at its JSON Schema.
const WITH_SCHEMA: &str = "{\n  \"$schema\": \"https://example.com/weavecode.schema.json\",\n  \"weavecode\": 0.1,\n  \"start\": \"a\",\n  \"state\": { \"a\": { \"move\": [{ \"go\": \"b\" }] }, \"b\": {} }\n}\n";

/// **`STOL-construct`**, decision 0032: a weave may say `"$schema"` at the
/// top, a string. It is read and set aside: no fault, and the weave read
/// is the weave without it, written back without it.
#[test]
fn decision_0032_a_weave_may_say_its_schema() -> TestResult {
    assert_eq!(check(WITH_SCHEMA), Vec::<Fault>::new());
    let without = WITH_SCHEMA.replace(
        "  \"$schema\": \"https://example.com/weavecode.schema.json\",\n",
        "",
    );
    assert_eq!(
        Weave::from_json(WITH_SCHEMA)?.to_json(),
        Weave::from_json(&without)?.to_json()
    );
    assert!(!Weave::from_json(WITH_SCHEMA)?.to_json().contains("$schema"));
    Ok(())
}

/// **`STOL-construct`**, decision 0032: a `"$schema"` that is not a
/// string, `null` too, is a fault at its value, as any value of the wrong
/// type is; written anywhere but the top, it is a key the document does
/// not know.
#[test]
fn decision_0032_a_schema_not_a_string_or_not_at_the_top_is_a_fault() {
    for (value, read) in [("1", "integer `1`"), ("null", "null")] {
        let weave = WITH_SCHEMA.replace("\"https://example.com/weavecode.schema.json\"", value);
        assert_eq!(
            said(&weave),
            [format!(
                "2:{}: invalid type: {read}, expected a string",
                13 + value.len()
            )]
        );
    }
    let in_a_state = "{ \"weavecode\": 0.1, \"start\": \"a\", \"state\": { \"a\": { \"$schema\": \"s\", \"move\": [{ \"go\": \"b\" }] } } }";
    let faults = said(in_a_state);
    assert_eq!(faults.len(), 1, "{faults:?}");
    assert!(faults[0].contains("unknown field `$schema`"), "{faults:?}");
}

/// **`STOL-say`** / decision 0046, point 5. A way out that says a name
/// `says` does not define, or says `trace`, is a fault placed at its `say`,
/// code `unknown-say`, as a way out to a state the weave does not have is
/// placed at its way out.
#[test]
fn check_0046_places_an_unknown_say_at_its_key() {
    let weave = r#"{
  "weavecode": 0.1,
  "says": { "answered": ["model"] },
  "start": "a",
  "state": { "a": { "move": [
    { "when": { "field": "x" }, "go": "b", "say": "answerd" },
    { "otherwise": "c", "say": "trace" }
  ] } }
}"#;
    let faults = check(weave);
    let codes: Vec<&str> = faults.iter().map(|fault| fault.code).collect();
    assert_eq!(codes, ["unknown-say", "unknown-say"]);
    assert_eq!(
        placed(weave),
        [
            (6, 44, "/state/a/move/0/say".to_string()),
            (7, 25, "/state/a/move/1/say".to_string())
        ]
    );
    assert_eq!(
        faults[0].message,
        "state \"a\": the way out to \"b\" says \"answerd\", which `says` does not define; define it at the top, as in \"says\": { \"answerd\": [] }"
    );
    assert!(faults[1].message.contains("which the stol says itself"));
}
