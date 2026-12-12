//! `stol check --json <weave>`, run as a process (decision 0026, point 2;
//! plan item 24.2).
//!
//! It prints one JSON object whatever it finds, `{"weave", "faults"}`,
//! each fault `{"line", "column", "path", "code", "message"}`: `path` a
//! JSON Pointer to what the fault is about, `code` a stable kebab-case name
//! of its kind. The exit statuses are those without `--json`. A weave that
//! cannot be read is `{"weave", "error"}` and exits 2.

use std::error::Error;
use std::io::Write;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// The dev example, by its path from this crate's directory.
const DEV: &str = "../../examples/weaves/dev.stol.json";

/// `stol check --json <weave>`, with `stdin` handed to it.
fn check(weave: &str, stdin: &str) -> std::io::Result<Output> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_stol"))
        .args(["check", "--json", weave])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut input) = child.stdin.take() {
        input.write_all(stdin.as_bytes())?;
    }
    child.wait_with_output()
}

/// The status, stdout read as one JSON value, and stderr.
fn checked(weave: &str, stdin: &str) -> Result<(Option<i32>, Value, String), Box<dyn Error>> {
    let output = check(weave, stdin)?;
    let out: Value = serde_json::from_slice(&output.stdout)?;
    let err = String::from_utf8_lossy(&output.stderr).into_owned();
    Ok((output.status.code(), out, err))
}

/// The `code` of each fault `--json` prints for `weave` on stdin.
fn codes(weave: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let (_, out, _) = checked("-", weave)?;
    let faults = out["faults"].as_array().ok_or("no faults list")?;
    Ok(faults
        .iter()
        .map(|fault| fault["code"].as_str().unwrap_or_default().to_string())
        .collect())
}

/// Decision 0026, item 24.2: a weave with no fault is one object with an
/// empty list, and exits 0.
#[test]
fn check_0026_json_a_weave_with_no_fault_is_an_empty_list() -> TestResult {
    let (status, out, err) = checked(DEV, "")?;

    assert_eq!(status, Some(0));
    assert_eq!(out, json!({ "weave": DEV, "faults": [], "warnings": [] }));
    assert_eq!(err, "");
    Ok(())
}

/// Decision 0026, item 24.2: each fault is its line, column, JSON Pointer,
/// code and message, the weave named once, and the status is 1.
#[test]
fn check_0026_json_says_each_fault_as_data() -> TestResult {
    let weave = r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "go": "b" }, { "go": "c" }] }, "b": {}, "c": {} } }"#;
    let (status, out, err) = checked("-", weave)?;

    assert_eq!(status, Some(1));
    assert_eq!(
        out,
        json!({
            "weave": "-",
            "faults": [{
                "line": 1,
                "column": 77,
                "path": "/state/a/move/1",
                "code": "dead-way-out",
                "message": "state \"a\": the way out to \"c\" can never be taken, it is written after a way out with no condition",
            }],
            "warnings": [],
        })
    );
    assert_eq!(err, "");
    Ok(())
}

/// Decision 0026, item 24.2: the whole output is one object on one line,
/// however many faults there are.
#[test]
fn check_0026_json_prints_one_object_on_one_line() -> TestResult {
    let weave = r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "go": "b" }, { "go": "c" }, { "go": "d" }] } } }"#;
    let output = check("-", weave)?;
    let out = String::from_utf8(output.stdout)?;

    assert_eq!(out.lines().count(), 1);
    let value: Value = serde_json::from_str(&out)?;
    assert_eq!(value["faults"].as_array().map(Vec::len), Some(2));
    Ok(())
}

/// Decision 0026, item 24.2: a weave that cannot be read is
/// `{"weave", "error"}` and exits 2.
#[test]
fn check_0026_json_a_weave_that_cannot_be_read_is_an_error_and_exits_2() -> TestResult {
    let (status, out, err) = checked("no/such/weave.json", "")?;

    assert_eq!(status, Some(2));
    assert_eq!(out["weave"], "no/such/weave.json");
    assert!(
        out["error"].as_str().is_some_and(|e| !e.is_empty()),
        "{out}"
    );
    assert_eq!(out.as_object().map(serde_json::Map::len), Some(2));
    assert_eq!(err, "");
    Ok(())
}

/// Decision 0026, item 24.2: `code` names the kind of fault, in kebab
/// case, one for each kind the check says.
#[test]
fn check_0026_json_names_each_kind_of_fault() -> TestResult {
    let cases = [
        ("{ \"weavecode\": 0.1, \"start\": \"a\"", "not-json"),
        (
            "{ \"weavecode\": 0.1, \"start\": \"a\", \"stat\": {} }",
            "not-a-weave",
        ),
        (
            "{ \"weavecode\": 0.1, \"start\": \"a\", \"state\": { \"a\": {} } }",
            "empty-table",
        ),
        (
            "{ \"weavecode\": 0.1, \"start\": \"a\", \"state\": { \"a\": { \"move\": [{ \"go\": \"\" }] } } }",
            "empty-field",
        ),
        (
            "{ \"weavecode\": 0.1, \"start\": \"\", \"state\": { \"a\": { \"move\": [{ \"go\": \"b\" }] } } }",
            "no-start",
        ),
        (
            "{ \"weavecode\": 0.1, \"start\": \"z\", \"state\": { \"a\": { \"move\": [{ \"go\": \"b\" }] } } }",
            "unknown-start",
        ),
        (
            "{ \"weavecode\": 0.1, \"start\": \"a\", \"state\": { \"a\": { \"move\": [{ \"go\": \"b\" }, { \"go\": \"c\" }] } } }",
            "dead-way-out",
        ),
        (
            "{ \"weavecode\": 0.1, \"start\": \"a\", \"state\": { \"a\": { \"run\": \"./x\", \"move\": [{ \"completed\": \"b\" }] }, \"a\": { \"run\": \"./y\" } } }",
            "two-commands",
        ),
        (
            "{ \"weavecode\": 0.1, \"start\": \"a\", \"state\": { \"a\": { \"move\": [{ \"go\": \"b\" }] }, \"b\": { \"move\": [{ \"failed\": \"a\" }] } } }",
            "no-command",
        ),
        (
            "{ \"weavecode\": 0.1, \"start\": \"a\", \"state\": { \"a\": { \"run\": \"./x\", \"move\": [{ \"completed\": \"b\" }, { \"completed\": \"c\" }] } } }",
            "dead-after-command",
        ),
        (
            "{ \"weavecode\": 0.1, \"start\": \"a\", \"state\": { \"a\": { \"run\": \"./x\", \"move\": [{ \"completed\": \"b\" }, { \"go\": \"c\" }] } } }",
            "beside-command",
        ),
    ];
    for (weave, code) in cases {
        assert_eq!(codes(weave)?, [code], "{weave}");
    }
    Ok(())
}

/// Decision 0026, item 25.1: `warnings` carries each warning as a fault is
/// carried; `faults` stays what the host refuses, so a weave with warnings
/// alone has none and exits 0.
#[test]
fn check_0026_json_carries_the_warnings() -> TestResult {
    let weave =
        r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "go": "b" }] } } }"#;
    let (status, out, err) = checked("-", weave)?;

    assert_eq!(status, Some(0));
    assert_eq!(
        out,
        json!({
            "weave": "-",
            "faults": [],
            "warnings": [{
                "line": 1,
                "column": 62,
                "path": "/state/a/move/0",
                "code": "unwritten-state",
                "message": "state \"a\": the way out to \"b\" goes to a state the weave does not write under \"state\"; the stol makes it a state with no way out",
            }],
        })
    );
    assert_eq!(err, "");
    Ok(())
}
