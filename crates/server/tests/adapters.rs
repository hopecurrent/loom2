//! The adapters in `adapters/`: what a threading lists to be told each
//! event (decision 0025, point 2). No requirement id names them yet: each
//! test cites the decision.

use std::error::Error;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;

type TestResult = Result<(), Box<dyn Error>>;

/// The six event types (decision 0025, point 1 and "Read without asking").
const TYPES: [&str; 6] = [
    "stol.record.posted",
    "stol.record.refused",
    "stol.record.moved",
    "stol.record.gone",
    "stol.command.started",
    "stol.command.ended",
];

/// What `data` may hold of what a weave says (decision 0039, point 9;
/// decision 0046, point 10).
const CARRIED: [&str; 3] = ["say", "record", "record_cut"];

/// The type of what a way out says (decision 0046, point 10): not of the
/// six.
const SAID: &str = "stol.record.said";

/// The fields `data` may hold (decision 0025, "Read without asking").
const DATA_FIELDS: [&str; 8] = [
    "from",
    "to",
    "reason",
    "message",
    "command",
    "exit",
    "stderr",
    "duration_ms",
];

/// The repository's `adapters/` folder.
fn adapters() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../adapters")
}

/// A folder of its own in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> std::io::Result<Self> {
        let path =
            std::env::temp_dir().join(format!("stol-adapters-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `adapters/append-to-file`, run in `dir` with `env` set and `event` on
/// its stdin, as a host runs an adapter that is a command.
fn append(dir: &Path, env: &[(&str, &Path)], event: &str) -> std::io::Result<Output> {
    let mut child = Command::new(adapters().join("append-to-file"))
        .current_dir(dir)
        .env_remove("STOL_EVENTS_FILE")
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(event.as_bytes())?;
    }
    child.wait_with_output()
}

/// The example events, one of each type, as `adapters/examples.jsonl`
/// holds them.
fn examples() -> Result<Vec<String>, Box<dyn Error>> {
    let text = std::fs::read_to_string(adapters().join("examples.jsonl"))?;
    Ok(text.lines().map(str::to_string).collect())
}

/// Decision 0025, point 2: an adapter that is a command is handed the
/// event on its stdin. `append-to-file` appends each event, as it came, as
/// one line of the file `STOL_EVENTS_FILE` names; a pretty-printed event
/// is still one line, and prints nothing.
#[test]
fn append_to_file_appends_each_event_as_one_line() -> TestResult {
    let scratch = Scratch::new("named")?;
    let file = scratch.0.join("kept.jsonl");
    let events = examples()?;
    let mut sent: Vec<Value> = Vec::new();
    for event in &events {
        let value: Value = serde_json::from_str(event)?;
        // Every other event is handed over pretty-printed.
        let text = if sent.len().is_multiple_of(2) {
            event.clone()
        } else {
            serde_json::to_string_pretty(&value)?
        };
        let ran = append(&scratch.0, &[("STOL_EVENTS_FILE", &file)], &text)?;
        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
        assert!(ran.stdout.is_empty());
        sent.push(value);
    }
    let written = std::fs::read_to_string(&file)?;
    let lines: Vec<Value> = written
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    assert_eq!(lines, sent);
    assert!(written.ends_with('\n'));
    Ok(())
}

/// Decision 0025, point 2: with no `STOL_EVENTS_FILE`, the events go to
/// `events.jsonl` in the directory the command is run in.
#[test]
fn append_to_file_writes_events_jsonl_by_default() -> TestResult {
    let scratch = Scratch::new("default")?;
    let events = examples()?;
    for event in &events[..2] {
        let ran = append(&scratch.0, &[], event)?;
        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }
    let written = std::fs::read_to_string(scratch.0.join("events.jsonl"))?;
    assert_eq!(written, format!("{}\n{}\n", events[0], events[1]));
    Ok(())
}

/// Decision 0025, point 2: an empty stdin is no event. The command fails
/// and says why, and the file is as it was.
#[test]
fn append_to_file_refuses_an_empty_stdin() -> TestResult {
    let scratch = Scratch::new("empty")?;
    let file = scratch.0.join("kept.jsonl");
    std::fs::write(&file, "before\n")?;
    let ran = append(&scratch.0, &[("STOL_EVENTS_FILE", &file)], "\n")?;
    assert_eq!(ran.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&ran.stderr).trim(),
        "no event on stdin"
    );
    assert_eq!(std::fs::read_to_string(&file)?, "before\n");
    Ok(())
}

/// Decision 0025, "Read without asking": the example events are
/// CloudEvents 1.0, the first six one of each of the six types, whose `data`
/// holds only the eight fields and what a weave names of a record
/// (decision 0039), the rest of the six or what a way out says (decision
/// 0046); and the migrations in `adapters/clickhouse/migrations`
/// give each of the eight its own typed path, and a column to each
/// attribute the events carry. What a weave names is the table's with no
/// migration (decision 0039, point 14): none declares it.
#[test]
fn the_examples_and_the_clickhouse_table_say_the_events_of_decision_0025() -> TestResult {
    let mut types = Vec::new();
    for line in examples()? {
        let event: Value = serde_json::from_str(&line)?;
        assert_eq!(event["specversion"], "1.0");
        for attribute in ["id", "source", "type", "time", "subject"] {
            assert!(event[attribute].is_string(), "{attribute} in {line}");
        }
        let data = event["data"].as_object().ok_or("data is not an object")?;
        for key in data.keys() {
            assert!(
                DATA_FIELDS.contains(&key.as_str()) || CARRIED.contains(&key.as_str()),
                "{key} in {line}"
            );
        }
        types.push(event["type"].as_str().unwrap_or_default().to_string());
    }
    let carried = types.split_off(TYPES.len());
    assert!(
        carried
            .iter()
            .all(|kind| TYPES.contains(&kind.as_str()) || kind == SAID)
    );
    assert!(carried.iter().any(|kind| kind == SAID));
    types.sort();
    let mut expected = TYPES.map(str::to_string).to_vec();
    expected.sort();
    assert_eq!(types, expected);

    let mut files = Vec::new();
    for entry in std::fs::read_dir(adapters().join("clickhouse/migrations"))? {
        files.push(entry?.path());
    }
    files.sort();
    let mut sql = String::new();
    for file in &files {
        sql.push_str(&std::fs::read_to_string(file)?);
    }
    assert!(
        !sql.is_empty(),
        "adapters/clickhouse/migrations holds no migration"
    );
    let declares = |name: &str| {
        sql.lines().any(|line| {
            let line = line.trim_start();
            line.starts_with(&format!("{name} ")) || line.starts_with(&format!("`{name}` "))
        })
    };
    for name in DATA_FIELDS.iter().chain(&[
        "specversion",
        "id",
        "source",
        "type",
        "time",
        "subject",
        "data",
    ]) {
        assert!(declares(name), "the migrations declare no {name}");
    }
    for name in CARRIED {
        assert!(!declares(name), "a migration declares {name}");
    }
    Ok(())
}
