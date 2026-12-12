//! The JSON Schemas in `schema/`, which `schema/make` makes from the CUE in
//! `cue/`, held to the same fixtures and examples by a validator other than
//! cue, as an editor's is (decision 0026, point 7).
//!
//! A JSON Schema says the shape of a file, not the rules that need the whole
//! weave, and `cue def --out jsonschema` cannot say every shape CUE says:
//! the bad fixtures it lets through are listed in [`NOT_REFUSED`], each with
//! why, and the test fails if one of them starts to be refused or another
//! starts to pass. `cue/check` and `stol check` are the whole check.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use jsonschema::Validator;
use serde_json::Value;

type TestResult = Result<(), Box<dyn Error>>;

/// The bad fixtures the generated schemas accept, and why: rules CUE says
/// and the JSON Schema made from it does not.
const NOT_REFUSED: &[(&str, &str)] = &[
    // The checks of the whole weave, written in CUE as comprehensions
    // (`_faults`), which `cue def --out jsonschema` leaves out.
    (
        "weave/bad/beside-command.json",
        "a way out of a state with a command must be completed, failed or after",
    ),
    (
        "weave/bad/dead-after-command.json",
        "a way out after one of the same ending with no condition",
    ),
    (
        "weave/bad/dead-way-out.json",
        "a way out after one with no condition",
    ),
    (
        "weave/bad/no-command.json",
        "completed or failed in a state with no command",
    ),
    ("weave/bad/no-rows.json", "no state has a way out"),
    (
        "weave/bad/say-trace.json",
        "a way out says trace, which the stol says itself",
    ),
    (
        "weave/bad/say-unknown.json",
        "a way out says a name `says` does not define",
    ),
    (
        "weave/bad/two-commands.json",
        "at most one command in a state",
    ),
    (
        "weave/bad/unknown-start.json",
        "a start that is no state of the stol",
    ),
    // `error()` beside two optional keys, which the generator leaves out.
    (
        "weave/bad/two-conditions.json",
        "`when` and `after` on one way out",
    ),
    // On the right of a comparison, `field?: _|_` (no such key) is made
    // `true` (any value), not `false`: any one-key object passes there.
    (
        "weave/bad/expr-field-number.json",
        "`{\"field\": 3}` on the right of a comparison",
    ),
    (
        "weave/bad/expr-value-key.json",
        "an object whose one key is `value` on the right of a comparison",
    ),
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(file: &Path) -> Result<Value, Box<dyn Error>> {
    Ok(serde_json::from_str(&fs::read_to_string(file)?)?)
}

/// The validator for `schema/<name>.schema.json`.
fn validator(name: &str) -> Result<Validator, Box<dyn Error>> {
    let schema = read(&root().join("schema").join(format!("{name}.schema.json")))?;
    Ok(jsonschema::draft202012::new(&schema)?)
}

/// Each JSON file in `folder`, in name order.
fn json_files(folder: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let mut files: Vec<PathBuf> = fs::read_dir(folder)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()?;
    files.retain(|file| file.extension().is_some_and(|ext| ext == "json"));
    files.sort();
    assert!(!files.is_empty(), "no JSON files in {}", folder.display());
    Ok(files)
}

/// Each file `cue/testdata/<kind>/<verdict>`.
fn fixtures(kind: &str, verdict: &str) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    json_files(&root().join("cue/testdata").join(kind).join(verdict))
}

/// The weaves and the threadings under `examples/`, told apart as
/// `cue/check` tells them: a weave has `state` or `start`.
fn examples() -> Result<(Vec<PathBuf>, Vec<PathBuf>), Box<dyn Error>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(root().join("examples"))? {
        let path = entry?.path();
        if path.is_dir() {
            files.extend(json_files(&path)?);
        } else if path.extension().is_some_and(|ext| ext == "json") {
            files.push(path);
        }
    }
    let mut weaves = Vec::new();
    let mut threadings = Vec::new();
    for file in files {
        let json = read(&file)?;
        if json.get("state").is_some() || json.get("start").is_some() {
            weaves.push(file);
        } else {
            threadings.push(file);
        }
    }
    assert!(!weaves.is_empty() && !threadings.is_empty(), "no examples");
    Ok((weaves, threadings))
}

/// Every file in `files` is valid against `schema`.
fn all_valid(schema: &str, files: &[PathBuf]) -> TestResult {
    let validator = validator(schema)?;
    for file in files {
        let errors: Vec<String> = validator
            .iter_errors(&read(file)?)
            .map(|error| format!("{} at {}", error, error.instance_path()))
            .collect();
        assert!(errors.is_empty(), "{}: {errors:?}", file.display());
    }
    Ok(())
}

/// Every bad fixture of `kind` is refused by `schema`, but for those in
/// [`NOT_REFUSED`], which are each accepted.
fn bad_refused(kind: &str, schema: &str) -> TestResult {
    let validator = validator(schema)?;
    let mut wrong = Vec::new();
    for file in fixtures(kind, "bad")? {
        let name = file
            .strip_prefix(root().join("cue/testdata"))?
            .to_string_lossy()
            .replace('\\', "/");
        let valid = validator.is_valid(&read(&file)?);
        match NOT_REFUSED.iter().find(|(listed, _)| *listed == name) {
            Some((_, why)) if !valid => {
                wrong.push(format!(
                    "{name} is refused now: take it out of NOT_REFUSED ({why})"
                ));
            }
            None if valid => {
                wrong.push(format!("{name}: the schema accepts it, and cue refuses it"))
            }
            _ => {}
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

/// Decision 0026, point 7. Every weave cue passes, the weave schema passes:
/// the good fixtures and the examples.
#[test]
fn decision_0026_the_weave_schema_passes_every_good_weave() -> TestResult {
    all_valid("weavecode", &fixtures("weave", "ok")?)?;
    all_valid("weavecode", &examples()?.0)
}

/// Decision 0026, point 7. Every threading cue passes, the threading schema
/// passes: the good fixtures and the examples.
#[test]
fn decision_0026_the_threading_schema_passes_every_good_threading() -> TestResult {
    all_valid("threading", &fixtures("threading", "ok")?)?;
    all_valid("threading", &examples()?.1)
}

/// Decision 0026, point 7. The weave schema refuses every bad weave fixture
/// whose fault is one of shape; the rest are the ones it cannot say.
#[test]
fn decision_0026_the_weave_schema_refuses_each_fault_of_shape() -> TestResult {
    bad_refused("weave", "weavecode")
}

/// Decision 0026, point 7. The threading schema refuses every bad threading
/// fixture.
#[test]
fn decision_0026_the_threading_schema_refuses_every_bad_threading() -> TestResult {
    bad_refused("threading", "threading")
}

/// Decision 0026, point 7. A weave's schema is not a threading's: neither
/// passes the other's examples.
#[test]
fn decision_0026_a_weave_is_not_a_threading() -> TestResult {
    let (weaves, threadings) = examples()?;
    let weave = validator("weavecode")?;
    let threading = validator("threading")?;
    for file in &weaves {
        assert!(!threading.is_valid(&read(file)?), "{}", file.display());
    }
    for file in &threadings {
        assert!(!weave.is_valid(&read(file)?), "{}", file.display());
    }
    Ok(())
}
