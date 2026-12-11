//! Decision 0026, item 24.4: `loom graph <draft>` prints the draft as
//! Mermaid's `stateDiagram-v2`, run as a user runs it, as a process.
//!
//! No spec id names the drawing yet; each test names the decision and the
//! item. What is drawn is the engine's to say (`crates/engine/tests/graph.rs`);
//! here is what the command does with a file, with stdin, and with a draft
//! that has faults.

use std::error::Error;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

type TestResult = Result<(), Box<dyn Error>>;

/// The dev example, from the crate's folder.
const DEV: &str = "../../examples/definitions/dev.json";

/// What the dev example is drawn as.
const DEV_DRAWN: &str = "\
stateDiagram-v2
    queued : take work
    checking : run check
    [*] --> queued
    queued --> checking: completed
    queued --> failed: failed
    queued --> abandoned: after 30m
    checking --> done: completed
    checking --> rejected: failed
    done --> [*]
    failed --> [*]
    abandoned --> [*]
    rejected --> [*]
";

/// A file in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn holding(name: &str, text: &str) -> std::io::Result<Self> {
        let file = format!("loom-graph-{}-{name}", std::process::id());
        let scratch = Self(std::env::temp_dir().join(file));
        std::fs::write(&scratch.0, text)?;
        Ok(scratch)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `loom graph <draft>`, its stdin `input`.
fn graph(draft: &Path, input: &str) -> std::io::Result<Output> {
    let mut process = Command::new(env!("CARGO_BIN_EXE_loom"))
        .arg("graph")
        .arg(draft)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = process.stdin.take() {
        stdin.write_all(input.as_bytes())?;
    }
    process.wait_with_output()
}

/// Decision 0026, item 24.4: `loom graph <draft>` prints the draft as
/// Mermaid and exits 0; the dev example is printed exactly so.
#[test]
fn graph_0026_24_4_prints_the_dev_example_and_exits_0() -> TestResult {
    let output = graph(Path::new(DEV), "")?;
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8(output.stdout)?, DEV_DRAWN);
    assert!(output.stderr.is_empty());
    Ok(())
}

/// Decision 0026, item 24.4: `-` reads the draft from stdin, so an editor
/// can draw text it has not saved.
#[test]
fn graph_0026_24_4_reads_the_draft_from_stdin() -> TestResult {
    let draft = std::fs::read_to_string(DEV)?;
    let output = graph(Path::new("-"), &draft)?;
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8(output.stdout)?, DEV_DRAWN);
    Ok(())
}

/// Decision 0026, items 24.4 and 25.4: a draft with faults is not drawn:
/// each fault is printed on stderr as `loom check` prints it on stdout,
/// `<draft>:<line>:<column>: <message>`, and it exits 1.
#[test]
fn graph_0026_25_4_prints_each_fault_at_its_line_and_column_and_exits_1() -> TestResult {
    let draft = Scratch::holding(
        "faults.json",
        r#"{
          "weavecode": 1,
          "start": "nowhere",
          "state": { "a": { "move": [{ "go": "b" }, { "otherwise": "c" }] } }
        }"#,
    )?;
    let output = graph(&draft.0, "")?;
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let name = draft.0.display();
    assert_eq!(
        String::from_utf8(output.stderr.clone())?,
        format!(
            "{name}:4:53: state \"a\": the way out to \"c\" can never be taken, it is written after a way out with no condition\n\
             {name}:3:11: the start \"nowhere\" is not a state the loom has\n"
        )
    );
    let checked = Command::new(env!("CARGO_BIN_EXE_loom"))
        .arg("check")
        .arg(&draft.0)
        .output()?;
    // `check` says the faults the same, then the warnings `graph` leaves out.
    assert!(checked.stdout.starts_with(&output.stderr));
    Ok(())
}

/// Decision 0026, items 24.4 and 25.4: a draft that is not one, here JSON
/// that does not parse, is a fault too: it is printed where serde stopped
/// and it exits 1. From stdin the draft is `-`, as `loom check` names it.
#[test]
fn graph_0026_25_4_names_a_draft_from_stdin_as_check_does() -> TestResult {
    let output = graph(Path::new("-"), "{ \"start\": ")?;
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr)?,
        "-:1:11: EOF while parsing a value\n"
    );
    Ok(())
}

/// Decision 0026, item 25.4: a draft with only a warning is drawn and
/// exits 0; the warning is not printed. The intake example has one, for
/// `ruling`, which only a post reaches.
#[test]
fn graph_0026_25_4_draws_a_draft_with_only_a_warning() -> TestResult {
    let output = graph(Path::new("../../examples/intake/intake.json"), "")?;
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8(output.stdout)?.starts_with("stateDiagram-v2\n"));
    assert!(output.stderr.is_empty());
    Ok(())
}

/// Decision 0026, item 24.4: a draft that cannot be read is not a draft
/// with faults: it says why and exits 2.
#[test]
fn graph_0026_24_4_says_a_file_it_cannot_read_and_exits_2() -> TestResult {
    let missing = std::env::temp_dir().join(format!("loom-graph-{}-none.json", std::process::id()));
    let output = graph(&missing, "")?;
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr)?;
    assert!(stderr.starts_with("loom: "), "{stderr}");
    assert!(stderr.contains(&missing.display().to_string()), "{stderr}");
    Ok(())
}
