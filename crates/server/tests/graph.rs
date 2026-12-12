//! Decision 0026, items 24.4, 24.17 and 24.18: `stoe graph <weave>` prints
//! the weave as Mermaid's `stateDiagram-v2`, every state and every way out, run as a user runs it, as a
//! process.
//!
//! No spec id names the drawing yet; each test names the decision and the
//! item. What is drawn is the engine's to say (`crates/engine/tests/graph.rs`);
//! here is what the command does with a file, with stdin, and with a weave
//! that has faults.

use std::error::Error;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

type TestResult = Result<(), Box<dyn Error>>;

/// The dev example, from the crate's folder.
const DEV: &str = "../../examples/weaves/dev.stoe.json";

/// What the dev example is drawn as.
const DEV_DRAWN: &str = include_str!("../../engine/tests/fixtures/dev.mmd");

/// A file in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn holding(name: &str, text: &str) -> std::io::Result<Self> {
        let file = format!("stoe-graph-{}-{name}", std::process::id());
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

/// `stoe graph <weave>`, its stdin `input`.
fn graph(weave: &Path, input: &str) -> std::io::Result<Output> {
    let mut process = Command::new(env!("CARGO_BIN_EXE_stoe"))
        .arg("graph")
        .arg(weave)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = process.stdin.take() {
        stdin.write_all(input.as_bytes())?;
    }
    process.wait_with_output()
}

/// Decision 0026, item 24.4: `stoe graph <weave>` prints the weave as
/// Mermaid and exits 0; the dev example is printed exactly so.
#[test]
fn graph_0026_24_4_prints_the_dev_example_and_exits_0() -> TestResult {
    let output = graph(Path::new(DEV), "")?;
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8(output.stdout)?, DEV_DRAWN);
    assert!(output.stderr.is_empty());
    Ok(())
}

/// Item 24.18: the design loop's weave is printed whole, every state and
/// every way out, as the engine draws it (`crates/engine/tests/fixtures`).
#[test]
fn graph_0026_24_18_prints_the_design_loop_whole() -> TestResult {
    let output = graph(
        Path::new("../engine/tests/fixtures/design-loop.stoe.json"),
        "",
    )?;
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        include_str!("../../engine/tests/fixtures/design-loop.mmd")
    );
    Ok(())
}

/// Item 24.18: there is no `--all`, for nothing is left out: given, it is
/// refused as any flag `stoe graph` does not have, before a weave is read.
#[test]
fn graph_0026_24_18_refuses_all_as_any_unknown_flag() -> TestResult {
    let output = Command::new(env!("CARGO_BIN_EXE_stoe"))
        .args(["graph", "--all", DEV])
        .output()?;
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr)?;
    assert!(stderr.contains("unexpected argument '--all'"), "{stderr}");
    Ok(())
}

/// Decision 0026, item 24.4: `-` reads the weave from stdin, so an editor
/// can draw text it has not saved.
#[test]
fn graph_0026_24_4_reads_the_weave_from_stdin() -> TestResult {
    let weave = std::fs::read_to_string(DEV)?;
    let output = graph(Path::new("-"), &weave)?;
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8(output.stdout)?, DEV_DRAWN);
    Ok(())
}

/// Decision 0026, items 24.4 and 25.4: a weave with faults is not drawn:
/// each fault is printed on stderr as `stoe check` prints it on stdout,
/// `<weave>:<line>:<column>: <message>`, and it exits 1.
#[test]
fn graph_0026_25_4_prints_each_fault_at_its_line_and_column_and_exits_1() -> TestResult {
    let weave = Scratch::holding(
        "faults.json",
        r#"{
          "weavecode": 0.1,
          "start": "nowhere",
          "state": { "a": { "move": [{ "go": "b" }, { "otherwise": "c" }] } }
        }"#,
    )?;
    let output = graph(&weave.0, "")?;
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let name = weave.0.display();
    assert_eq!(
        String::from_utf8(output.stderr.clone())?,
        format!(
            "{name}:4:53: state \"a\": the way out to \"c\" can never be taken, it is written after a way out with no condition\n\
             {name}:3:11: the start \"nowhere\" is not a state the stoe has\n"
        )
    );
    let checked = Command::new(env!("CARGO_BIN_EXE_stoe"))
        .arg("check")
        .arg(&weave.0)
        .output()?;
    // `check` says the faults the same, then the warnings `graph` leaves out.
    assert!(checked.stdout.starts_with(&output.stderr));
    Ok(())
}

/// Decision 0026, items 24.4 and 25.4: a weave that is not one, here JSON
/// that does not parse, is a fault too: it is printed where serde stopped
/// and it exits 1. From stdin the weave is `-`, as `stoe check` names it.
#[test]
fn graph_0026_25_4_names_a_weave_from_stdin_as_check_does() -> TestResult {
    let output = graph(Path::new("-"), "{ \"start\": ")?;
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr)?,
        "-:1:11: EOF while parsing a value\n"
    );
    Ok(())
}

/// Decision 0026, item 25.4: a weave with only a warning is drawn and
/// exits 0; the warning is not printed. The intake example has one, for
/// `ruling`, which only a post reaches.
#[test]
fn graph_0026_25_4_draws_a_weave_with_only_a_warning() -> TestResult {
    let output = graph(Path::new("../../examples/intake/intake.stoe.json"), "")?;
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8(output.stdout)?.starts_with("stateDiagram-v2\n"));
    assert!(output.stderr.is_empty());
    Ok(())
}

/// Decision 0026, item 24.4: a weave that cannot be read is not a weave
/// with faults: it says why and exits 2.
#[test]
fn graph_0026_24_4_says_a_file_it_cannot_read_and_exits_2() -> TestResult {
    let missing = std::env::temp_dir().join(format!("stoe-graph-{}-none.json", std::process::id()));
    let output = graph(&missing, "")?;
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr)?;
    assert!(stderr.starts_with("stoe: "), "{stderr}");
    assert!(stderr.contains(&missing.display().to_string()), "{stderr}");
    Ok(())
}
