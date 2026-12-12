//! `stol check` called in this process, handed its reader and writers.

use super::*;

/// The dev example, by the path of its file from this crate's directory,
/// where a test runs.
const DEV: &str = "../../examples/weaves/dev.stol.json";

/// What `check` printed to stdout and stderr, and the status it returned.
fn checked(weave: &str, stdin: &str) -> (u8, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let status = check(weave, false, stdin.as_bytes(), &mut out, &mut err);
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
    (status, text(out), text(err))
}

/// Decision 0026, item 24.1: the dev example has no fault: nothing is
/// printed and the status is 0.
#[test]
fn check_0026_the_dev_example_has_no_fault() {
    assert_eq!(checked(DEV, ""), (0, String::new(), String::new()));
}

/// Decision 0026, item 24.1: each fault is one line, the file it is in
/// first, and the status is 1; `-` is the weave on stdin, and is the file
/// the faults are said of.
#[test]
fn check_0026_prints_each_fault_of_the_file_it_read() {
    let weave = r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "go": "b" }, { "go": "c" }, { "go": "d" }] }, "b": {}, "c": {}, "d": {} } }"#;
    let dead = |column: usize, to: &str| {
        format!(
            "-:1:{column}: state \"a\": the way out to \"{to}\" can never be taken, it is written after a way out with no condition\n"
        )
    };

    assert_eq!(
        checked("-", weave),
        (1, dead(77, "c") + &dead(92, "d"), String::new())
    );
}

/// Decision 0026, item 24.1: a weave that cannot be read is status 2, with
/// the reason on stderr and nothing on stdout.
#[test]
fn check_0026_a_weave_that_cannot_be_read_is_status_2() {
    let (status, out, err) = checked("no/such/weave.json", "");

    assert_eq!((status, out.as_str()), (2, ""));
    assert!(err.starts_with("stol: no/such/weave.json: "), "{err}");
}
