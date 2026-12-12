//! `stol check <weave>`, run as a process (decision 0026, point 2; plan
//! item 24.1).
//!
//! It prints every fault the host would refuse the weave for at start, one
//! a line, `<file>:<line>:<column>: <message>`, and exits 1; a weave with
//! none prints nothing and exits 0; a weave that cannot be read exits 2
//! with the reason. `-` reads the weave from stdin.

use std::error::Error;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

type TestResult = Result<(), Box<dyn Error>>;

/// The dev example, by its path from this crate's directory.
const DEV: &str = "../../examples/weaves/dev.stol.json";

/// A weave with two faults: a completed way out after one with no condition,
/// and a way out beside a command.
const TWO_FAULTS: &str = r#"{
  "weavecode": 0.1,
  "start": "queued",
  "state": {
    "queued": {
      "take": "work",
      "move": [
        { "completed": "checking" },
        { "completed": "done" },
        { "go": "abandoned" }
      ]
    },
    "checking": {},
    "done": {},
    "abandoned": {}
  }
}
"#;

/// A weave in the temporary directory, removed when dropped.
struct WeaveFile(PathBuf);

impl WeaveFile {
    fn holding(name: &str, text: &str) -> std::io::Result<Self> {
        let file = format!("stol-check-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(file);
        std::fs::write(&path, text)?;
        Ok(Self(path))
    }

    fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for WeaveFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `stol check <weave>`, with `stdin` handed to it.
fn check(weave: &str, stdin: &str) -> std::io::Result<Output> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_stol"))
        .args(["check", weave])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut input) = child.stdin.take() {
        input.write_all(stdin.as_bytes())?;
    }
    child.wait_with_output()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Decision 0026, item 24.1: a weave with no fault prints nothing and
/// exits 0. The dev example is one.
#[test]
fn check_0026_a_weave_with_no_fault_prints_nothing_and_exits_0() -> TestResult {
    let output = check(DEV, "")?;

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(text(&output.stdout), "");
    assert_eq!(text(&output.stderr), "");
    Ok(())
}

/// Decision 0026, point 8: `*.stol.json` is a convention, not a rule.
/// `stol check` and `stol graph` read a weave by its bytes, whatever its
/// file is called: `.stol.json`, `.json`, another suffix, or none.
#[test]
fn check_0026_a_weave_is_read_whatever_its_file_is_called() -> TestResult {
    let dev = std::fs::read_to_string(DEV)?;
    for name in ["any.stol.json", "any.json", "any.weave", "any"] {
        let weave = WeaveFile::holding(name, &dev)?;
        let output = check(&weave.path(), "")?;
        assert_eq!(output.status.code(), Some(0), "check {name}");
        assert_eq!(text(&output.stdout), "", "check {name}");
        let graph = Command::new(env!("CARGO_BIN_EXE_stol"))
            .args(["graph", &weave.path()])
            .output()?;
        assert_eq!(graph.status.code(), Some(0), "graph {name}");
        assert!(
            text(&graph.stdout).starts_with("stateDiagram-v2"),
            "graph {name}"
        );
    }
    Ok(())
}

/// Decision 0026, item 24.1: every fault, one a line, as
/// `<file>:<line>:<column>: <message>`, and the exit status is 1.
#[test]
fn check_0026_prints_every_fault_one_a_line_and_exits_1() -> TestResult {
    let weave = WeaveFile::holding("two.json", TWO_FAULTS)?;
    let file = weave.path();

    let output = check(&file, "")?;

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stdout),
        format!(
            "{file}:9:9: state \"queued\": the completed way out to \"done\" can never be taken: it is written after one with no condition\n\
             {file}:10:9: state \"queued\" has a command, and its way out to \"abandoned\" is not after it: only completed, failed and after may leave a state with a command\n"
        )
    );
    assert_eq!(text(&output.stderr), "");
    Ok(())
}

/// Decision 0026, item 24.1: a weave that does not parse is a fault too,
/// at serde's line and column, and exits 1: it was checked.
#[test]
fn check_0026_a_weave_that_does_not_parse_is_a_fault() -> TestResult {
    let weave = WeaveFile::holding(
        "broken.json",
        "{\n  \"weavecode\": 0.1,\n  \"start\": \"a\",\n}\n",
    )?;
    let file = weave.path();

    let output = check(&file, "")?;

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stdout),
        format!("{file}:4:1: trailing comma\n")
    );
    Ok(())
}

/// Decision 0026, item 24.1: a weave that cannot be read is not a weave
/// with faults: it exits 2, prints no fault, and says why on stderr.
#[test]
fn check_0026_a_weave_that_cannot_be_read_exits_2_with_the_reason() -> TestResult {
    let output = check("no/such/weave.json", "")?;

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(text(&output.stdout), "");
    let said = text(&output.stderr);
    assert!(said.starts_with("stol: no/such/weave.json: "), "{said}");
    assert!(said.contains("No such file or directory"), "{said}");
    Ok(())
}

/// Decision 0026, item 24.1: `-` reads the weave from stdin, so an editor
/// can check text it has not saved; its faults are said of `-`.
#[test]
fn check_0026_dash_reads_the_weave_from_stdin() -> TestResult {
    let clean = check("-", &std::fs::read_to_string(DEV)?)?;
    let faulty = check("-", TWO_FAULTS)?;

    assert_eq!(clean.status.code(), Some(0));
    assert_eq!(text(&clean.stdout), "");
    assert_eq!(faulty.status.code(), Some(1));
    let lines: Vec<String> = text(&faulty.stdout).lines().map(str::to_string).collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("-:9:9: "), "{lines:?}");
    assert!(lines[1].starts_with("-:10:9: "), "{lines:?}");
    Ok(())
}

/// A weave whose way out goes to `acepted`, which it does not write under
/// `state`: no fault, one warning.
const UNWRITTEN: &str = r#"{
  "weavecode": 0.1,
  "start": "new",
  "state": {
    "new": { "move": [{ "after": "1d", "go": "accepted" }, { "go": "acepted" }] },
    "accepted": {}
  }
}
"#;

/// The warning [`UNWRITTEN`] has, said of `file`.
fn unwritten(file: &str) -> String {
    format!(
        "{file}:5:60: warning: state \"new\": the way out to \"acepted\" goes to a state the weave does not write under \"state\"; the stol makes it a state with no way out\n"
    )
}

/// Decision 0026, item 25.1: a weave with warnings and no fault prints
/// each warning, as `<file>:<line>:<column>: warning: <message>`, and
/// exits 0: the host starts it.
#[test]
fn check_0026_a_weave_with_warnings_alone_prints_them_and_exits_0() -> TestResult {
    let output = check("-", UNWRITTEN)?;

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(text(&output.stdout), unwritten("-"));
    assert_eq!(text(&output.stderr), "");
    Ok(())
}

/// Decision 0026, item 25.1: a weave with a fault and a warning prints the
/// fault, then the warning, and exits 1.
#[test]
fn check_0026_a_weave_with_a_fault_and_a_warning_prints_both_and_exits_1() -> TestResult {
    let weave = r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "go": "a" }, { "go": "b" }] } } }"#;
    let output = check("-", weave)?;

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stdout),
        "-:1:77: state \"a\": the way out to \"b\" can never be taken, it is written after a way out with no condition\n\
         -:1:77: warning: state \"a\": the way out to \"b\" goes to a state the weave does not write under \"state\"; the stol makes it a state with no way out\n"
    );
    Ok(())
}

/// Decision 0026, item 25.1: `check --host` says the warnings of the weave
/// the threading names, as `check` says them, and exits 0 on them alone.
#[test]
fn check_0026_host_says_the_weaves_warnings() -> TestResult {
    let weave = WeaveFile::holding("unwritten.json", UNWRITTEN)?;
    let file = weave.path();
    let threading = WeaveFile::holding(
        "unwritten-threading.json",
        &serde_json::json!({ "weave": file }).to_string(),
    )?;

    let output = Command::new(env!("CARGO_BIN_EXE_stol"))
        .args(["check", "--host", &threading.path()])
        .output()?;

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(text(&output.stdout), unwritten(&file));
    assert_eq!(text(&output.stderr), "");
    Ok(())
}
