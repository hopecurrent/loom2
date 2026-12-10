//! `loom check <draft>`, run as a process (decision 0026, point 2; plan
//! item 24.1).
//!
//! It prints every fault the host would refuse the draft for at start, one
//! a line, `<file>:<line>:<column>: <message>`, and exits 1; a draft with
//! none prints nothing and exits 0; a draft that cannot be read exits 2
//! with the reason. `-` reads the draft from stdin.

use std::error::Error;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

type TestResult = Result<(), Box<dyn Error>>;

/// The dev example, by its path from this crate's directory.
const DEV: &str = "../../examples/definitions/dev.json";

/// A draft with two faults: a passed way out after one with no condition,
/// and a way out beside a command.
const TWO_FAULTS: &str = r#"{
  "start": "queued",
  "state": {
    "queued": {
      "take": "work",
      "move": [
        { "passed": "checking" },
        { "passed": "done" },
        { "go": "abandoned" }
      ]
    },
    "checking": {}
  }
}
"#;

/// A draft in the temporary directory, removed when dropped.
struct Draft(PathBuf);

impl Draft {
    fn holding(name: &str, text: &str) -> std::io::Result<Self> {
        let file = format!("loom-check-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(file);
        std::fs::write(&path, text)?;
        Ok(Self(path))
    }

    fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `loom check <draft>`, with `stdin` handed to it.
fn check(draft: &str, stdin: &str) -> std::io::Result<Output> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_loom"))
        .args(["check", draft])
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

/// Decision 0026, item 24.1: a draft with no fault prints nothing and
/// exits 0. The dev example is one.
#[test]
fn check_0026_a_draft_with_no_fault_prints_nothing_and_exits_0() -> TestResult {
    let output = check(DEV, "")?;

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(text(&output.stdout), "");
    assert_eq!(text(&output.stderr), "");
    Ok(())
}

/// Decision 0026, item 24.1: every fault, one a line, as
/// `<file>:<line>:<column>: <message>`, and the exit status is 1.
#[test]
fn check_0026_prints_every_fault_one_a_line_and_exits_1() -> TestResult {
    let draft = Draft::holding("two.json", TWO_FAULTS)?;
    let file = draft.path();

    let output = check(&file, "")?;

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stdout),
        format!(
            "{file}:8:9: state \"queued\": the passed way out to \"done\" can never be taken: it is written after one with no condition\n\
             {file}:9:9: state \"queued\" has a command, and its way out to \"abandoned\" is not after it: only passed, failed and after may leave a state with a command\n"
        )
    );
    assert_eq!(text(&output.stderr), "");
    Ok(())
}

/// Decision 0026, item 24.1: a draft that does not parse is a fault too,
/// at serde's line and column, and exits 1: it was checked.
#[test]
fn check_0026_a_draft_that_does_not_parse_is_a_fault() -> TestResult {
    let draft = Draft::holding("broken.json", "{\n  \"start\": \"a\",\n}\n")?;
    let file = draft.path();

    let output = check(&file, "")?;

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stdout),
        format!("{file}:3:1: trailing comma\n")
    );
    Ok(())
}

/// Decision 0026, item 24.1: a draft that cannot be read is not a draft
/// with faults: it exits 2, prints no fault, and says why on stderr.
#[test]
fn check_0026_a_draft_that_cannot_be_read_exits_2_with_the_reason() -> TestResult {
    let output = check("no/such/draft.json", "")?;

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(text(&output.stdout), "");
    let said = text(&output.stderr);
    assert!(said.starts_with("loom: no/such/draft.json: "), "{said}");
    assert!(said.contains("No such file or directory"), "{said}");
    Ok(())
}

/// Decision 0026, item 24.1: `-` reads the draft from stdin, so an editor
/// can check text it has not saved; its faults are said of `-`.
#[test]
fn check_0026_dash_reads_the_draft_from_stdin() -> TestResult {
    let clean = check("-", &std::fs::read_to_string(DEV)?)?;
    let faulty = check("-", TWO_FAULTS)?;

    assert_eq!(clean.status.code(), Some(0));
    assert_eq!(text(&clean.stdout), "");
    assert_eq!(faulty.status.code(), Some(1));
    let lines: Vec<String> = text(&faulty.stdout).lines().map(str::to_string).collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("-:8:9: "), "{lines:?}");
    assert!(lines[1].starts_with("-:9:9: "), "{lines:?}");
    Ok(())
}
