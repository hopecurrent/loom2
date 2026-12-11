//! A fault of a draft's document is placed at the line and column of the
//! value it is about (decision 0026, point 2; plan item 25.3, finding 82).
//!
//! These faults are refused while serde reads the document: `weavecode` at
//! a version not read, `loom`, `entries` and `states`, and a way out with no
//! `go`, with two conditions, with `go` beside `completed`, with
//! `"completed": true`, or with `run` on it. Each is said where it is written,
//! not at 1:1, in its own words.

use std::error::Error;

use loom_engine::check::check;
use loom_engine::define::Definition;

type TestResult = Result<(), Box<dyn Error>>;

/// The one fault `check` finds in `draft`, as `(line, code, message)`.
fn one_fault(draft: &str) -> Result<(usize, &'static str, String), Box<dyn Error>> {
    let faults = check(draft);
    let [fault] = faults.as_slice() else {
        return Err(format!("{draft}: not one fault: {faults:?}").into());
    };
    Ok((fault.line, fault.code, fault.message.clone()))
}

/// The line `Definition::from_json` places its error on, and its message.
fn read_error(draft: &str) -> Result<(usize, String), Box<dyn Error>> {
    let Err(error) = Definition::from_json(draft) else {
        return Err(format!("{draft}: read").into());
    };
    Ok((error.line(), error.to_string()))
}

/// Decision 0026, point 2, item 25.3: a fault of a key at the top of the
/// draft is placed on that key's line, in its own words, the code
/// `not-a-draft`; the host's error says the same line. The key is written
/// last, before the `}` on a line of its own, and is still placed on its
/// own line. The draft says no `"weavecode": 1`: the key is refused where
/// it is read, before a draft without it is.
#[test]
fn check_0026_places_a_refused_key_on_its_line() -> TestResult {
    let cases = [
        (
            r#""weavecode": 2"#,
            "`weavecode` 2 is not read: this loom reads weavecode 1, written as \"weavecode\": 1",
        ),
        (
            r#""loom": "x""#,
            "`loom` is not read: a definition has no name; the host names the loom, with --name or else the definition's file name",
        ),
        (
            r#""entries": ["a"]"#,
            "`entries` is not read: a definition names its one start, as in \"start\": \"received\", and a sender may name any other state",
        ),
        (
            r#""states": { "a": {} }"#,
            "`states` is not read: the states are written under `state`, each one object with its ways out under `move`",
        ),
    ];
    for (key, says) in cases {
        let draft =
            format!("{{\n  \"start\": \"a\",\n  \"state\": {{ \"a\": {{}} }},\n  {key}\n}}\n");

        assert_eq!(
            one_fault(&draft)?,
            (4, "not-a-draft", says.to_string()),
            "{draft}"
        );
        let (line, message) = read_error(&draft)?;
        assert_eq!(line, 4, "{draft}");
        assert!(message.starts_with(says), "{message}");
    }
    Ok(())
}

/// Decision 0026, point 2, item 25.3: `weavecode` written as any JSON
/// value but `1` is placed on its line, and says the value as written.
#[test]
fn check_0026_places_every_weavecode_not_read_on_its_line() -> TestResult {
    for (value, shown) in [
        ("true", "true"),
        ("-1", "-1"),
        ("2", "2"),
        ("1.5", "1.5"),
        (r#""1""#, r#""1""#),
        ("null", "null"),
        ("[1]", "[1]"),
        (r#"{ "v": 1 }"#, r#"{"v":1}"#),
    ] {
        let draft = format!(
            "{{\n  \"weavecode\": {value},\n  \"start\": \"a\",\n  \"state\": {{ \"a\": {{}} }}\n}}\n"
        );

        let (line, code, message) = one_fault(&draft)?;
        assert_eq!((line, code), (2, "not-a-draft"), "{draft}");
        assert_eq!(
            message,
            format!(
                "`weavecode` {shown} is not read: this loom reads weavecode 1, written as \"weavecode\": 1"
            )
        );
    }
    Ok(())
}

/// Decision 0026, point 2, item 25.3: a way out that is not one is placed
/// on its own line, after the state's name, in its own words, whether it is
/// the first way out of its state or the last; the host's error says the
/// same line.
#[test]
fn check_0026_places_a_way_out_that_is_not_one_on_its_line() -> TestResult {
    let cases = [
        (
            r#"{ "when": { "field": "f" } }"#,
            "state \"a\": a way out has no `go`, the state it goes to",
        ),
        (
            r#"{ "after": "1m", "when": { "field": "f" }, "go": "b" }"#,
            "state \"a\": the way out to \"b\" has more than one condition",
        ),
        (
            r#"{ "completed": "b", "go": "c" }"#,
            "state \"a\": `go` \"c\" beside `completed` \"b\"; `completed` holds the state it goes to: write { \"completed\": \"b\" }",
        ),
        (
            r#"{ "completed": true, "go": "b" }"#,
            "state \"a\": `completed` is true; it holds the state it goes to: write { \"completed\": \"b\" } in place of `completed` and `go`",
        ),
        (
            r#"{ "go": "b", "run": "./check" }"#,
            "state \"a\": `run` on a way out is not read: a way out runs nothing, and a state has a command, as in { \"run\": \"./check\", \"move\": [...] }",
        ),
    ];
    for (way, says) in cases {
        let first = format!(
            "{{\n  \"weavecode\": 1,\n  \"start\": \"a\",\n  \"state\": {{\n    \"a\": {{ \"run\": \"./x\", \"move\": [\n      {way},\n      {{ \"failed\": \"b\" }}\n    ] }},\n    \"b\": {{}}\n  }}\n}}\n"
        );
        let last = format!(
            "{{\n  \"weavecode\": 1,\n  \"start\": \"a\",\n  \"state\": {{\n    \"a\": {{ \"run\": \"./x\", \"move\": [\n      {{ \"failed\": \"b\" }},\n      {way}\n    ] }},\n    \"b\": {{}}\n  }}\n}}\n"
        );

        for (draft, line) in [(first, 6), (last, 7)] {
            assert_eq!(
                one_fault(&draft)?,
                (line, "not-a-draft", says.to_string()),
                "{draft}"
            );
            let (read, message) = read_error(&draft)?;
            assert_eq!(read, line, "{draft}");
            assert!(message.starts_with(says), "{message}");
        }
    }
    Ok(())
}

/// Decision 0026, point 2, item 25.3: a way out written as a list, which
/// serde reads key by key in their order, is placed on its line too.
#[test]
fn check_0026_places_a_way_out_written_as_a_list_on_its_line() -> TestResult {
    let draft = "{\n  \"weavecode\": 1,\n  \"start\": \"a\",\n  \"state\": {\n    \"a\": { \"move\": [\n      []\n    ] }\n  }\n}\n";

    assert_eq!(
        one_fault(draft)?,
        (
            6,
            "not-a-draft",
            "state \"a\": a way out has no `go`, the state it goes to".to_string()
        )
    );
    Ok(())
}

/// Decision 0026, point 2, item 25.3: placing a way out's faults where it
/// is read leaves the ways out that are ones read as before, in their
/// order, and written back as before.
#[test]
fn check_0026_reads_and_writes_good_ways_out_as_before() -> TestResult {
    let draft = r#"{ "weavecode": 1, "start": "a", "state": { "a": { "run": "./x", "move": [{ "completed": "b" }, { "failed": "a" }, { "after": "1m", "go": "b" }] }, "b": { "move": [{ "when": { "field": "f" }, "go": "a" }, { "otherwise": "b" }] } } }"#;

    let definition = Definition::from_json(draft)?;
    assert!(check(draft).is_empty(), "{:?}", check(draft));
    assert_eq!(Definition::from_json(&definition.to_json())?, definition);
    assert_eq!(
        definition.to_json(),
        "{\n  \"weavecode\": 1,\n  \"start\": \"a\",\n  \"state\": {\n    \"a\": {\n      \"run\": \"./x\",\n      \"move\": [\n        { \"completed\": \"b\" },\n        { \"failed\": \"a\" },\n        { \"after\": \"1m\", \"go\": \"b\" }\n      ]\n    },\n    \"b\": {\n      \"move\": [{ \"when\": { \"field\": \"f\" }, \"go\": \"a\" }, { \"otherwise\": \"b\" }]\n    }\n  }\n}"
    );
    Ok(())
}
