//! `stol test`: run a weave's cases in process, and say whether every
//! record went where its case says (decision 0042, **`STOL-test`**).
//!
//! A test here is a test of a weave, not of stol and not of a command. A
//! case says everything that comes from outside: the records posted and how
//! each command ends. Time passes by itself. What is checked is each
//! record's trace: the states it entered, in order.
//!
//! `run` is the place: it drives the host of `stol-host` over a store in
//! memory, as the contract's "host alone" does. No port, no process, no
//! clock, no adapter and nothing written. This file reads the files and
//! says what was found, as lines or as one JSON object, and the status
//! `stol test` exits with.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::json;
use stol_engine::define::Weave;
use stol_tools::check::Fault;

use crate::check::print_said;
use crate::threading::name_of;

mod case;
mod run;

use case::Case;
use run::{Ran, Way};

/// One case, as it ran.
#[derive(Debug, Serialize)]
struct Tested {
    /// The case's file, as it was named.
    case: String,
    /// The case's name: its folder and its file with no `.json`.
    name: String,
    /// The weave's file.
    weave: String,
    /// The case's `why`.
    why: String,
    /// Whether every record went where the case says, and nothing failed.
    ok: bool,
    /// Each record the case expects, by its `id`.
    records: BTreeMap<String, run::Record>,
    /// What failed beside a trace: a call with no answer, a post refused,
    /// a weave that did not settle.
    failures: Vec<String>,
}

/// One weave, and what its cases showed of it.
#[derive(Debug, Serialize)]
struct Woven {
    /// The weave's file.
    weave: String,
    /// Its faults, as `stol check` finds them: with any, no case of it ran.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    faults: Vec<Fault>,
    /// The ways out no case took.
    untaken: Vec<Way>,
    /// Its warnings, printed with its faults.
    #[serde(skip)]
    warnings: Vec<Fault>,
    /// The weave read, and its text: none with faults.
    #[serde(skip)]
    read: Option<(Weave, String)>,
    /// The ways out a case took.
    #[serde(skip)]
    taken: BTreeSet<Way>,
}

/// A file that could not be read, and why.
#[derive(Debug, Serialize)]
struct Unread {
    /// The file.
    file: String,
    /// Why.
    error: String,
}

/// Everything `stol test` says.
#[derive(Debug, Default, Serialize)]
struct Report {
    /// Each case that ran, in the order named.
    cases: Vec<Tested>,
    /// Each weave the cases name, in the order first named.
    weaves: Vec<Woven>,
    /// Each case or weave that could not be read.
    unread: Vec<Unread>,
    /// How many cases passed.
    passed: usize,
    /// How many did not.
    failed: usize,
    /// How many did not run: their weave has faults.
    not_run: usize,
}

/// `stol test <case file or folder>…`: run each case and print, to `out`,
/// one line a case, `ok` or `not ok`, with each record's trace under it;
/// then, for each weave, the ways out no case took; then how many passed.
/// A weave with faults is not run: its faults are printed as `stol check`
/// prints them. The status is 0 when every case passed, 1 when one did not
/// or a weave has faults, and 2 when a case or a weave could not be read,
/// with the reason on `err`. With `json`, one object is printed to `out`
/// whatever is found.
pub fn test(named: &[PathBuf], json: bool, out: &mut impl Write, err: &mut impl Write) -> u8 {
    let mut report = Report::default();
    for file in files(named, &mut report.unread) {
        one(&file, &mut report);
    }
    for woven in &mut report.weaves {
        if let Some((weave, _)) = &woven.read {
            woven.untaken = run::ways(weave)
                .into_iter()
                .filter(|way| !woven.taken.contains(way))
                .collect();
        }
    }
    let faulty = report.weaves.iter().any(|woven| !woven.faults.is_empty());
    if json {
        // A reader that has gone is not a fault of the weave.
        let _ = writeln!(out, "{}", json!(report));
    } else {
        print(&report, out, err);
    }
    if !report.unread.is_empty() {
        2
    } else {
        u8::from(report.failed > 0 || faulty)
    }
}

/// Each case's file among `named`: a file as it is, and under a folder
/// every `.json` file but a weave's (`.stol.json`), by path. One that
/// cannot be listed is `unread`.
fn files(named: &[PathBuf], unread: &mut Vec<Unread>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for path in named {
        if path.is_dir() {
            let before = files.len();
            under(path, &mut files, unread);
            if let Some(found) = files.get_mut(before..) {
                found.sort();
            }
        } else {
            files.push(path.clone());
        }
    }
    files
}

/// Every case's file under `folder`, added to `files`.
fn under(folder: &Path, files: &mut Vec<PathBuf>, unread: &mut Vec<Unread>) {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        // A folder that was there a moment ago and cannot be listed now:
        // not reached by a test without changing a folder's permissions.
        Err(error) => {
            unread.push(Unread {
                file: folder.display().to_string(),
                error: error.to_string(),
            });
            return;
        }
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if path.is_dir() {
            under(&path, files, unread);
        } else if name.ends_with(".json") && !name.ends_with(".stol.json") {
            files.push(path);
        }
    }
}

/// Run the case in `file`, and write what it showed in `report`.
fn one(file: &Path, report: &mut Report) {
    let shown = file.display().to_string();
    let mut unread = |file: String, error: String| report.unread.push(Unread { file, error });
    let case = match std::fs::read_to_string(file)
        .map_err(|error| error.to_string())
        .and_then(|text| Case::from_json(&text))
    {
        Ok(case) => case,
        Err(error) => return unread(shown, error),
    };
    // A file named alone is in the folder `stol test` was run in.
    let folder = match file.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    let Some(weave) = case::weave_of(folder, case.weave.as_deref()) else {
        return unread(shown, case::no_weave(folder));
    };
    let weave = weave.display().to_string();
    let at = match report.weaves.iter().position(|woven| woven.weave == weave) {
        Some(at) => at,
        None => match read(&weave) {
            Ok(woven) => {
                report.weaves.push(woven);
                report.weaves.len() - 1
            }
            Err(error) => return unread(weave, error),
        },
    };
    // `at` is a place in the list: the `else` is never taken.
    let Some(woven) = report.weaves.get_mut(at) else {
        return;
    };
    let Some((read, text)) = &woven.read else {
        report.not_run += 1;
        return;
    };
    let Ran {
        records,
        failures,
        taken,
    } = match run::run(read, &name_of(Path::new(&weave)), text, &case) {
        Ok(ran) => ran,
        // A weave `check` finds no fault in makes a stol: not reached.
        Err(error) => return unread(weave, error),
    };
    woven.taken.extend(taken);
    let ok = failures.is_empty() && records.values().all(|record| record.wanted.is_none());
    if ok {
        report.passed += 1;
    } else {
        report.failed += 1;
    }
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let within = case::name_of_folder(folder);
    report.cases.push(Tested {
        case: shown,
        name: format!("{within}/{stem}"),
        weave,
        why: case.why,
        ok,
        records,
        failures,
    });
}

/// The weave in `file`, with its faults when it has any.
fn read(file: &str) -> Result<Woven, String> {
    let text = std::fs::read_to_string(file).map_err(|error| error.to_string())?;
    let faults = stol_tools::check::check(&text);
    let read = if faults.is_empty() {
        let weave = Weave::from_json(&text).map_err(|error| error.to_string())?;
        Some((weave, text.clone()))
    } else {
        None
    };
    Ok(Woven {
        weave: file.to_string(),
        warnings: if faults.is_empty() {
            Vec::new()
        } else {
            stol_tools::check::warnings(&text)
        },
        faults,
        untaken: Vec::new(),
        read,
        taken: BTreeSet::new(),
    })
}

/// The report as lines: what could not be read on `err`, the rest on
/// `out`.
fn print(report: &Report, out: &mut impl Write, err: &mut impl Write) {
    // A reader that has gone, as `head` goes, is not a fault of the weave.
    for Unread { file, error } in &report.unread {
        let _ = writeln!(err, "stol: {file}: {error}");
    }
    for woven in &report.weaves {
        print_said(out, &woven.weave, &woven.faults, &woven.warnings);
    }
    for case in &report.cases {
        let said = if case.ok { "ok    " } else { "not ok" };
        let _ = writeln!(out, "{said}  {}: {}", case.name, case.why);
        for (id, record) in &case.records {
            let _ = writeln!(out, "        {id}: {}", record.shown());
        }
        for (id, record) in &case.records {
            if let Some(wanted) = &record.wanted {
                let _ = writeln!(out, "        wanted {id}: {}", wanted.shown());
            }
        }
        for failure in &case.failures {
            let _ = writeln!(out, "        {failure}");
        }
    }
    let _ = writeln!(out);
    for woven in report.weaves.iter().filter(|woven| woven.read.is_some()) {
        if woven.untaken.is_empty() {
            let _ = writeln!(out, "every way out of {} was taken", woven.weave);
            continue;
        }
        let _ = writeln!(out, "ways out no case took, {}:", woven.weave);
        for way in &woven.untaken {
            let _ = writeln!(out, "        {way}");
        }
    }
    let _ = write!(out, "{} passed, {} failed", report.passed, report.failed);
    if report.not_run > 0 {
        let _ = write!(out, ", {} not run", report.not_run);
    }
    let _ = writeln!(out);
}
