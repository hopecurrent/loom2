//! A case: one JSON file that says everything that comes to a weave from
//! outside, and where each record must go (decision 0042, points 2 to 4).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Map, Value};

/// One case, as its file writes it. A key it does not know is refused.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Case {
    /// The weave's file, from the case's folder; [`weave_of`] finds it
    /// when the case names none.
    pub weave: Option<String>,
    /// One sentence: what the case shows.
    pub why: String,
    /// The records posted, in order. Each has an `id`.
    pub post: Vec<Value>,
    /// How each command ends: `answers.<command>.<record's id>` is a list,
    /// one answer for each call of that command for that record.
    #[serde(default)]
    pub answers: BTreeMap<String, BTreeMap<String, Vec<Answer>>>,
    /// For each record's `id`, where it must go.
    pub expect: BTreeMap<String, Expect>,
}

/// How one call of a command ends. Every key may be left out.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Answer {
    /// Fields laid over the record, which is then what the command prints.
    #[serde(default)]
    pub set: Map<String, Value>,
    /// Records posted to the same stol before the command ends.
    #[serde(default)]
    pub post: Vec<Value>,
    /// What the command writes on its standard error.
    #[serde(default)]
    pub stderr: String,
    /// The status the command exits with.
    #[serde(default)]
    pub exit: i32,
}

/// Where one record must go.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Expect {
    /// The states it entered, in order.
    pub trace: Vec<String>,
    /// Fields it must hold at the end.
    pub record: Option<Map<String, Value>>,
    /// The names said for it, in order (decision 0046, point 15); not
    /// checked when left out.
    pub said: Option<Vec<String>>,
}

impl Case {
    /// The case `text` writes; or why it is not one: it is not JSON, a
    /// key is missing or not known, or a record posted has no `id`.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let case: Self = serde_json::from_str(text).map_err(|error| error.to_string())?;
        let answered = case.answers.values().flat_map(BTreeMap::values).flatten();
        let posted = case
            .post
            .iter()
            .chain(answered.flat_map(|answer| &answer.post));
        for record in posted {
            if id(record).is_none() {
                return Err(format!("a record posted has no `id`: {record}"));
            }
        }
        Ok(case)
    }
}

/// The `id` of `record`, as a case names it: a string as it is, a number
/// as it is written; none when it has neither.
pub(super) fn id(record: &Value) -> Option<String> {
    match record.get("id")? {
        Value::String(id) => Some(id.clone()),
        Value::Number(id) => Some(id.to_string()),
        _ => None,
    }
}

/// The weave of a case in `folder`. A case that names one, `named`, names
/// it from its own folder. For one that names none, with `<name>` the
/// folder's name: the nearest `<name>.stol.json` or
/// `<name>/<name>.stol.json` in the case's folder or a folder above it.
pub(super) fn weave_of(folder: &Path, named: Option<&str>) -> Option<PathBuf> {
    if let Some(named) = named {
        return Some(folder.join(named));
    }
    let whole = std::fs::canonicalize(folder).ok()?;
    let name = name_of_folder(folder);
    let file = format!("{name}.stol.json");
    let mut above = Some(folder.to_path_buf());
    let mut whole = Some(whole.as_path());
    while let (Some(at), Some(real)) = (above, whole) {
        for found in [at.join(&file), at.join(&name).join(&file)] {
            if found.is_file() {
                return Some(found);
            }
        }
        // The folder above, as a person would write it: `test/cases` is
        // above `test/cases/refine`, and `..` above the folder run in.
        above = Some(match at.parent() {
            Some(parent) if at.file_name().is_some() => parent.to_path_buf(),
            _ => at.join(".."),
        });
        whole = real.parent();
    }
    None
}

/// Why a case in `folder` that names no weave has none.
pub(super) fn no_weave(folder: &Path) -> String {
    let name = name_of_folder(folder);
    format!(
        "the case names no weave, and no {name}.stol.json or {name}/{name}.stol.json is in its \
         folder or above it: say which with \"weave\""
    )
}

/// The name of `folder`: its last part, once it is made whole, as a folder
/// named `.` has its name only then. Empty for one that is not there.
pub(super) fn name_of_folder(folder: &Path) -> String {
    std::fs::canonicalize(folder)
        .ok()
        .and_then(|whole| Some(whole.file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_default()
}
