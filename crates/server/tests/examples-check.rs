//! Every example weave is checked and drawn (decision 0026; plan item 24.6).
//!
//! For every threading under `examples/` (a JSON file with a `weave` key),
//! the binary's `check --json` runs on the weave it names and must say no
//! fault, and `graph --all` runs on it and must exit 0 and draw every state.
//! `./check` runs every test, so it now fails on an example weave with a
//! fault. The threadings are found by walking `examples/`, so one added
//! later is checked without this file changing.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use stoe_server::threading;

type TestResult = Result<(), Box<dyn Error>>;

/// The repository's root, from this crate's folder.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every threading under `folder`, at any depth, in a stable order: each
/// `.json` file that is an object with a `weave` key naming a string.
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
            let names_a_stoe = serde_json::from_str::<Value>(&text)
                .is_ok_and(|value| value.get("weave").is_some_and(Value::is_string));
            if names_a_stoe {
                found.push(path);
            }
        }
    }
    Ok(found)
}

/// The weave `threading` names, found as the host finds it: a relative
/// `weave` beside the threading (`threading::read`, item 25.5a), and nowhere
/// else. One not there is said.
fn weave_of(threading: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let document = threading::read(threading)?;
    let named = document.weave.ok_or("no stoe named")?;
    let weave = PathBuf::from(&named);
    if weave.is_file() {
        Ok(weave)
    } else {
        Err(format!("{}: the weave {named:?} is not found", threading.display()).into())
    }
}

/// Every name a weave gives a state: the start, each key under `state`,
/// and each state a way out goes to.
fn states_of(weave: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let value: Value = serde_json::from_str(&std::fs::read_to_string(weave)?)?;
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
                for key in ["completed", "failed", "go"] {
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

/// What is wrong with the weave `threading` names: each fault
/// `check --json` says, a `graph` that does not exit 0, and each state the
/// drawing leaves out. Empty when nothing is.
fn faults_of(threading: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let weave = weave_of(threading)?;
    let at = weave.display();
    let mut faults = Vec::new();

    let checked = Command::new(env!("CARGO_BIN_EXE_stoe"))
        .args(["check", "--json"])
        .arg(&weave)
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

    let drawn = Command::new(env!("CARGO_BIN_EXE_stoe"))
        .arg("graph")
        .arg(&weave)
        .output()?;
    if drawn.status.code() != Some(0) {
        faults.push(format!(
            "{at}: graph exits {:?}: {}",
            drawn.status.code(),
            String::from_utf8_lossy(&drawn.stderr).trim_end()
        ));
    } else {
        let drawing = String::from_utf8(drawn.stdout)?;
        for state in states_of(&weave)? {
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
            std::env::temp_dir().join(format!("stoe-examples-check-{}-{name}", std::process::id()));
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

/// Decision 0026, item 24.6: every weave a threading under `examples/`
/// names says no fault to `check --json`, and `graph` exits 0 on it and
/// draws every state.
#[test]
fn check_0026_every_example_weave_is_checked_and_drawn() -> TestResult {
    let root = root();
    let found = threadings(&root.join("examples"))?;
    assert!(!found.is_empty(), "no threading under examples/");

    let mut faults = Vec::new();
    for threading in &found {
        faults.extend(faults_of(threading)?);
    }

    assert!(faults.is_empty(), "{}", faults.join("\n"));
    Ok(())
}

/// Decision 0026, item 24.6: the threadings are found by walking the
/// folder, at any depth, so one added later is found; a JSON file with no
/// `weave` key, and a file that is not JSON, are not threadings.
#[test]
fn check_0026_a_threading_added_later_is_found() -> TestResult {
    let scratch = Scratch::new("found")?;
    let top = scratch.write("top.json", r#"{ "weave": "a.json" }"#)?;
    let deep = scratch.write(
        "deeper/still/threading.json",
        r#"{ "weave": "b.json", "port": 1 }"#,
    )?;
    scratch.write(
        "weave.json",
        r#"{ "weavecode": 0.1, "start": "a", "state": { "a": {} } }"#,
    )?;
    scratch.write("not-a-string.json", r#"{ "weave": 3 }"#)?;
    scratch.write("not-json.json", "{")?;
    scratch.write("other.jsonc", r#"{ "weave": "c.json" }"#)?;

    let mut expected = vec![top, deep];
    expected.sort();
    assert_eq!(threadings(&scratch.0)?, expected);
    Ok(())
}

/// Decision 0026, item 24.6: the examples' threadings are found, each
/// naming a weave that is there.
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
        weave_of(threading)?;
    }
    Ok(())
}

/// Decision 0026, item 24.6: a weave with a fault is said, so `./check`
/// fails on an example weave that has one: its fault from `check --json`
/// and `graph` not exiting 0.
#[test]
fn check_0026_a_weave_with_a_fault_is_said() -> TestResult {
    let scratch = Scratch::new("fault")?;
    let threading = scratch.write("threading.json", r#"{ "weave": "weave.json" }"#)?;
    scratch.write(
        "weave.json",
        r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "go": "b" }, { "go": "c" }] } } }"#,
    )?;

    let faults = faults_of(&threading)?;

    assert_eq!(faults.len(), 3, "{faults:?}");
    assert!(faults[0].ends_with("check exits Some(1)"), "{faults:?}");
    assert!(faults[1].contains("dead-way-out"), "{faults:?}");
    assert!(faults[2].contains("graph exits Some(1)"), "{faults:?}");
    Ok(())
}

/// Decision 0026, items 24.6 and 25.5b: the weave a threading names is
/// looked for beside the threading, as the host looks, and nowhere else:
/// one named from the root, or not there, is said.
#[test]
fn check_0026_the_weave_is_found_beside_and_nowhere_else() -> TestResult {
    let scratch = Scratch::new("weave")?;
    let beside = scratch.write("deeper/beside.json", r#"{ "weave": "b.json" }"#)?;
    let from_root = scratch.write("deeper/root.json", r#"{ "weave": "weaves/a.json" }"#)?;
    let missing = scratch.write("deeper/missing.json", r#"{ "weave": "c.json" }"#)?;
    let a = scratch.write("weaves/a.json", "{}")?;
    scratch.write("deeper/b.json", "{}")?;

    assert_eq!(weave_of(&beside)?, scratch.0.join("deeper/b.json"));
    assert!(a.is_file());
    for (threading, named) in [(&from_root, "weaves/a.json"), (&missing, "c.json")] {
        let said = weave_of(threading).err().map(|error| error.to_string());
        assert!(
            said.as_deref()
                .is_some_and(|said| said.contains("is not found") && said.contains(named)),
            "{said:?}"
        );
    }
    Ok(())
}

/// Decision 0026, item 24.6: every state a weave names is drawn, a plain
/// name as an id and any other in quotes; a state the drawing leaves out
/// is not.
#[test]
fn check_0026_every_state_is_drawn() {
    let drawing = "stateDiagram-v2\n    [*] --> queued\n    queued --> done: completed\n    state \"a b\" as _2\n    class held waiting\n";
    assert!(draws(drawing, "queued"));
    assert!(draws(drawing, "done"));
    assert!(draws(drawing, "a b"));
    assert!(draws(drawing, "held"));
    assert!(!draws(drawing, "completed"), "a label is not a state");
    assert!(!draws(drawing, "rejected"));
}
