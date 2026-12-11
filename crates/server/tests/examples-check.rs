//! Every example draft is checked and drawn (decision 0026; plan item 24.6).
//!
//! For every threading under `examples/` (a JSON file with a `loom` key),
//! the binary's `check --json` runs on the draft it names and must say no
//! fault, and `graph` runs on it and must exit 0 and draw every state.
//! `./check` runs every test, so it now fails on an example draft with a
//! fault. The threadings are found by walking `examples/`, so one added
//! later is checked without this file changing.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

type TestResult = Result<(), Box<dyn Error>>;

/// The repository's root, from this crate's folder.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every threading under `folder`, at any depth, in a stable order: each
/// `.json` file that is an object with a `loom` key naming a string.
fn threadings(folder: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let mut found = Vec::new();
    let mut entries: Vec<PathBuf> = std::fs::read_dir(folder)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()?;
    entries.sort();
    for path in entries {
        if path.is_dir() {
            found.extend(threadings(&path)?);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            let text = std::fs::read_to_string(&path)?;
            let names_a_loom = serde_json::from_str::<Value>(&text)
                .is_ok_and(|value| value.get("loom").is_some_and(Value::is_string));
            if names_a_loom {
                found.push(path);
            }
        }
    }
    Ok(found)
}

/// The draft `threading` names. A host reads `loom` from the folder it is
/// started in; the examples are started from the repository's root or
/// from the threading's own folder, so the draft is looked for under
/// `root` first, then beside the threading.
fn draft_of(threading: &Path, root: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let value: Value = serde_json::from_str(&std::fs::read_to_string(threading)?)?;
    let named = value["loom"].as_str().ok_or("no loom named")?;
    let folder = threading.parent().ok_or("a threading with no folder")?;
    [root.join(named), folder.join(named)]
        .into_iter()
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| format!("{}: the draft {named:?} is not found", threading.display()).into())
}

/// Every name a draft gives a state: the start, each key under `state`,
/// and each state a way out goes to.
fn states_of(draft: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let value: Value = serde_json::from_str(&std::fs::read_to_string(draft)?)?;
    let mut names: Vec<String> = value["start"]
        .as_str()
        .map(String::from)
        .into_iter()
        .collect();
    if let Some(states) = value["state"].as_object() {
        for (name, state) in states {
            names.push(name.clone());
            let ways_out = state["move"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            for way_out in ways_out {
                for key in ["passed", "failed", "go"] {
                    names.extend(way_out[key].as_str().map(String::from));
                }
            }
        }
    }
    names.sort();
    names.dedup();
    Ok(names)
}

/// Whether `drawing` draws a state named `name`: as an id on an edge
/// (`a --> b`, before any label) or in a `class` line, or as
/// `state "<name>" as …` when the name cannot be an id.
fn draws(drawing: &str, name: &str) -> bool {
    drawing.contains(&format!("state \"{name}\" as "))
        || drawing.lines().any(|line| {
            let line = line.trim();
            if let Some(class) = line.strip_prefix("class ") {
                return class.split(' ').next() == Some(name);
            }
            let Some((from, to)) = line.split_once(" --> ") else {
                return false;
            };
            let to = to.split_once(':').map_or(to, |(to, _)| to);
            from == name || to.trim() == name
        })
}

/// What is wrong with the draft `threading` names: each fault
/// `check --json` says, a `graph` that does not exit 0, and each state the
/// drawing leaves out. Empty when nothing is.
fn faults_of(threading: &Path, root: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let draft = draft_of(threading, root)?;
    let at = draft.display();
    let mut faults = Vec::new();

    let checked = Command::new(env!("CARGO_BIN_EXE_loom"))
        .args(["check", "--json"])
        .arg(&draft)
        .output()?;
    let said: Value = serde_json::from_slice(&checked.stdout)?;
    if checked.status.code() != Some(0) {
        faults.push(format!("{at}: check exits {:?}", checked.status.code()));
    }
    if let Some(error) = said.get("error") {
        faults.push(format!("{at}: check cannot read it: {error}"));
    }
    for fault in said["faults"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        faults.push(format!("{at}: check says {fault}"));
    }

    let drawn = Command::new(env!("CARGO_BIN_EXE_loom"))
        .arg("graph")
        .arg(&draft)
        .output()?;
    if drawn.status.code() != Some(0) {
        faults.push(format!(
            "{at}: graph exits {:?}: {}",
            drawn.status.code(),
            String::from_utf8_lossy(&drawn.stderr).trim_end()
        ));
    } else {
        let drawing = String::from_utf8(drawn.stdout)?;
        for state in states_of(&draft)? {
            if !draws(&drawing, &state) {
                faults.push(format!("{at}: graph does not draw the state {state:?}"));
            }
        }
    }
    Ok(faults)
}

/// A folder in the temporary directory, of its own in this process,
/// removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> std::io::Result<Self> {
        let folder =
            std::env::temp_dir().join(format!("loom-examples-check-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder)?;
        Ok(Self(folder))
    }

    fn write(&self, file: &str, text: &str) -> std::io::Result<PathBuf> {
        let path = self.0.join(file);
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(&path, text)?;
        Ok(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Decision 0026, item 24.6: every draft a threading under `examples/`
/// names says no fault to `check --json`, and `graph` exits 0 on it and
/// draws every state.
#[test]
fn check_0026_every_example_draft_is_checked_and_drawn() -> TestResult {
    let root = root();
    let found = threadings(&root.join("examples"))?;
    assert!(!found.is_empty(), "no threading under examples/");

    let mut faults = Vec::new();
    for threading in &found {
        faults.extend(faults_of(threading, &root)?);
    }

    assert!(faults.is_empty(), "{}", faults.join("\n"));
    Ok(())
}

/// Decision 0026, item 24.6: the threadings are found by walking the
/// folder, at any depth, so one added later is found; a JSON file with no
/// `loom` key, and a file that is not JSON, are not threadings.
#[test]
fn check_0026_a_threading_added_later_is_found() -> TestResult {
    let scratch = Scratch::new("found")?;
    let top = scratch.write("top.json", r#"{ "loom": "a.json" }"#)?;
    let deep = scratch.write(
        "deeper/still/threading.json",
        r#"{ "loom": "b.json", "port": 1 }"#,
    )?;
    scratch.write("draft.json", r#"{ "start": "a", "state": { "a": {} } }"#)?;
    scratch.write("not-a-string.json", r#"{ "loom": 3 }"#)?;
    scratch.write("not-json.json", "{")?;
    scratch.write("other.jsonc", r#"{ "loom": "c.json" }"#)?;

    let mut expected = vec![top, deep];
    expected.sort();
    assert_eq!(threadings(&scratch.0)?, expected);
    Ok(())
}

/// Decision 0026, item 24.6: the examples' threadings are found, each
/// naming a draft that is there.
#[test]
fn check_0026_the_examples_threadings_are_found() -> TestResult {
    let root = root();
    let found = threadings(&root.join("examples"))?;
    let named: Vec<String> = found
        .iter()
        .filter_map(|path| path.strip_prefix(root.join("examples")).ok())
        .map(|path| path.display().to_string())
        .collect();
    for threading in ["dev.json", "intake/host.json", "issues/threading.json"] {
        assert!(
            named.iter().any(|name| name == threading),
            "{threading} in {named:?}"
        );
    }
    for threading in &found {
        draft_of(threading, &root)?;
    }
    Ok(())
}

/// Decision 0026, item 24.6: a draft with a fault is said, so `./check`
/// fails on an example draft that has one: its fault from `check --json`
/// and `graph` not exiting 0.
#[test]
fn check_0026_a_draft_with_a_fault_is_said() -> TestResult {
    let scratch = Scratch::new("fault")?;
    let threading = scratch.write("threading.json", r#"{ "loom": "draft.json" }"#)?;
    scratch.write(
        "draft.json",
        r#"{ "start": "a", "state": { "a": { "move": [{ "go": "b" }, { "go": "c" }] } } }"#,
    )?;

    let faults = faults_of(&threading, &scratch.0)?;

    assert_eq!(faults.len(), 3, "{faults:?}");
    assert!(faults[0].ends_with("check exits Some(1)"), "{faults:?}");
    assert!(faults[1].contains("dead-way-out"), "{faults:?}");
    assert!(faults[2].contains("graph exits Some(1)"), "{faults:?}");
    Ok(())
}

/// Decision 0026, item 24.6: the draft a threading names is looked for
/// from the root, then beside the threading; one found in neither is said.
#[test]
fn check_0026_the_draft_is_found_from_the_root_or_beside() -> TestResult {
    let scratch = Scratch::new("draft")?;
    let from_root = scratch.write("deeper/root.json", r#"{ "loom": "drafts/a.json" }"#)?;
    let beside = scratch.write("deeper/beside.json", r#"{ "loom": "b.json" }"#)?;
    let missing = scratch.write("deeper/missing.json", r#"{ "loom": "c.json" }"#)?;
    let a = scratch.write("drafts/a.json", "{}")?;
    let b = scratch.write("deeper/b.json", "{}")?;

    assert_eq!(
        draft_of(&from_root, &scratch.0)?,
        scratch.0.join("drafts/a.json")
    );
    assert_eq!(
        draft_of(&beside, &scratch.0)?,
        scratch.0.join("deeper/b.json")
    );
    assert!(a.is_file() && b.is_file());
    let said = draft_of(&missing, &scratch.0)
        .err()
        .map(|error| error.to_string());
    assert!(said.is_some_and(|said| said.contains("\"c.json\" is not found")));
    Ok(())
}

/// Decision 0026, item 24.6: every state a draft names is drawn, a plain
/// name as an id and any other in quotes; a state the drawing leaves out
/// is not.
#[test]
fn check_0026_every_state_is_drawn() {
    let drawing = "stateDiagram-v2\n    [*] --> queued\n    queued --> done: passed\n    state \"a b\" as _2\n    class held waiting\n";
    assert!(draws(drawing, "queued"));
    assert!(draws(drawing, "done"));
    assert!(draws(drawing, "a b"));
    assert!(draws(drawing, "held"));
    assert!(!draws(drawing, "passed"), "a label is not a state");
    assert!(!draws(drawing, "rejected"));
}
