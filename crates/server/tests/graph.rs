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
    classDef waiting fill:#fdf2d0,stroke:#b7791f
    classDef running fill:#dbeafe,stroke:#2563eb
    [*] --> queued
    queued --> checking: passed
    queued --> failed: failed
    queued --> abandoned: after 30m
    checking --> done: passed
    checking --> rejected: failed
    done --> [*]
    failed --> [*]
    abandoned --> [*]
    rejected --> [*]
    class queued waiting
    class checking running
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

/// Decision 0026, item 24.4: a draft with faults is not drawn: each fault
/// is printed on stderr, one to a line after the draft's name, and it
/// exits 1.
#[test]
fn graph_0026_24_4_prints_the_faults_and_exits_1() -> TestResult {
    let draft = Scratch::holding(
        "faults.json",
        r#"{
          "start": "nowhere",
          "state": { "a": { "move": [{ "go": "b" }, { "otherwise": "c" }] } }
        }"#,
    )?;
    let output = graph(&draft.0, "")?;
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let name = draft.0.display();
    assert_eq!(
        String::from_utf8(output.stderr)?,
        format!(
            "{name}: state \"a\": the way out to \"c\" can never be taken, it is written after a way out with no condition\n\
             {name}: the start \"nowhere\" is not a state the loom has\n"
        )
    );
    Ok(())
}

/// Decision 0026, item 24.4: a draft that is not one, here JSON that does
/// not parse, is a fault too: it is printed and it exits 1. From stdin the
/// draft's name is `<stdin>`.
#[test]
fn graph_0026_24_4_says_a_draft_that_does_not_parse() -> TestResult {
    let output = graph(Path::new("-"), "{ \"start\": ")?;
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr)?;
    assert!(stderr.starts_with("<stdin>: "), "{stderr}");
    assert!(stderr.contains("line 1 column"), "{stderr}");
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
