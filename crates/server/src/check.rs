//! `stol check`: print every fault the host would refuse a weave for
//! (decision 0026, point 2), then each warning: what the host starts but
//! is likely a slip. Given a threading, it checks the weave the threading
//! names, and each command the host would not find.
//!
//! The faults are found by [`stol_tools::check`], in this process; this
//! file reads the files and says what was found, as lines or as one JSON
//! object, and the status `stol check` exits with.

use std::io::{Read, Write};
use std::path::Path;

use stol_engine::Verb;
use stol_engine::define::Weave;
use stol_host::threading::{Adapter, Heard};
use stol_tools::check::Fault;

use crate::command;
use crate::threading::{self, Threading};

/// `stol check <weave>`: read the weave, from `stdin` when it is `-`, and
/// print each fault [`stol_tools::check::check`] finds to `out`, the file
/// first, then each of its [`stol_tools::check::warnings`], after
/// `warning: `. The status is 0 with no fault and 1 with any, the warnings
/// aside; a weave that
/// cannot be read is 2, with the reason on `err`: "has faults" and "could
/// not be checked" are not the same answer. With `json`, one object is
/// printed to `out` whatever is found, the reason included.
pub fn check(
    weave: &str,
    json: bool,
    stdin: impl Read,
    out: &mut impl Write,
    err: &mut impl Write,
) -> u8 {
    let text = if weave == "-" {
        std::io::read_to_string(stdin)
    } else {
        std::fs::read_to_string(weave)
    };
    let text = match text {
        Ok(text) => text,
        Err(error) if json => {
            let unread = serde_json::json!({ "weave": weave, "error": error.to_string() });
            // A reader that has gone is not a fault of the weave.
            let _ = writeln!(out, "{unread}");
            return 2;
        }
        Err(error) => {
            // Nowhere is left to say that stderr could not be written.
            let _ = writeln!(err, "stol: {weave}: {error}");
            return 2;
        }
    };
    let faults = stol_tools::check::check(&text);
    let warnings = stol_tools::check::warnings(&text);
    if json {
        let checked = serde_json::json!({ "weave": weave, "faults": faults, "warnings": warnings });
        let _ = writeln!(out, "{checked}");
        return u8::from(!faults.is_empty());
    }
    print_said(out, weave, &faults, &warnings);
    u8::from(!faults.is_empty())
}

/// Each fault of the weave `shown`, one a line after the file, then each
/// warning after `warning: `.
pub(crate) fn print_said(out: &mut impl Write, shown: &str, faults: &[Fault], warnings: &[Fault]) {
    for fault in faults {
        // A reader that has gone, as `head` goes, is not a fault of the weave.
        let _ = writeln!(out, "{shown}:{fault}");
    }
    for warning in warnings {
        let (line, column, message) = (warning.line, warning.column, &warning.message);
        let _ = writeln!(out, "{shown}:{line}:{column}: warning: {message}");
    }
}

/// `stol check --host <threading>`: check the weave the threading names,
/// found beside the threading as a host finds it ([`threading::beside`]), as
/// [`check`] does, then each command the host's start would refuse it
/// for ([`command::unfound`]), each said at its state's command key, code
/// `missing-command`. A threading that does not parse, names no weave, or
/// has an adapter that hears nothing, is a fault of the threading's own
/// file; so is a name an adapter hears that no way out of the weave says,
/// placed at the name, code `never-said` (`STOL-hears`). A threading with a
/// `wrangler.jsonc` beside it is a Worker's, as `scripts/deploy` tells the
/// place: a weave with a call that is a command is then one more fault,
/// code `worker-runs-no-command`, at the top of the weave, in the words the
/// Worker refuses it in (`STOL-worker-requests`, decision 0045). The weave's
/// warnings follow, as [`check`] says them, and a warning at each way out
/// that says a name no adapter hears, code `unheard-say`. A threading or a
/// weave that cannot be read is 2, as in [`check`]. With `json`, one object
/// is printed whatever is found, as [`check`] prints, with `threading` and,
/// when the threading has faults of its own beside the weave's,
/// `threading_faults`.
pub fn check_threading(
    threading: &Path,
    json: bool,
    out: &mut impl Write,
    err: &mut impl Write,
) -> u8 {
    let threading_said = threading.display().to_string();
    let found = faults_of_threading(threading);
    let mut object = serde_json::json!({ "threading": threading_said });
    let weave = match &found {
        Ok(found) => found.weave.clone(),
        Err((weave, _)) => weave.clone(),
    };
    if let Some(weave) = &weave {
        object["weave"] = serde_json::json!(weave);
    }
    let shown = weave.unwrap_or_else(|| threading_said.clone());
    match found {
        Ok(found) if json => {
            object["faults"] = serde_json::json!(found.faults);
            object["warnings"] = serde_json::json!(found.warnings);
            if !found.threading.is_empty() {
                object["threading_faults"] = serde_json::json!(found.threading);
            }
            // A reader that has gone is not a fault of the weave.
            let _ = writeln!(out, "{object}");
            found.code()
        }
        Ok(found) => {
            print_said(out, &shown, &found.faults, &[]);
            print_said(out, &threading_said, &found.threading, &[]);
            print_said(out, &shown, &[], &found.warnings);
            found.code()
        }
        Err((_, error)) if json => {
            object["error"] = serde_json::json!(error);
            let _ = writeln!(out, "{object}");
            2
        }
        Err((_, error)) => {
            // Nowhere is left to say that stderr could not be written.
            let _ = writeln!(err, "stol: {error}");
            2
        }
    }
}

/// What [`check_threading`] finds.
struct Found {
    /// The weave the faults and warnings are in: none when they are the
    /// threading's own.
    weave: Option<String>,
    faults: Vec<Fault>,
    warnings: Vec<Fault>,
    /// The faults of the threading's own file, beside a weave's.
    threading: Vec<Fault>,
}

impl Found {
    /// The faults of the threading's own file alone.
    fn threading(fault: Fault) -> Self {
        Self {
            weave: None,
            faults: vec![fault],
            warnings: Vec::new(),
            threading: Vec::new(),
        }
    }

    /// 1 when anything is a fault, else 0.
    fn code(&self) -> u8 {
        u8::from(!self.faults.is_empty() || !self.threading.is_empty())
    }
}

/// What [`check_threading`] finds in `threading` and the weave it names; a
/// file that cannot be read is why, with the weave when it was the weave
/// that could not be.
fn faults_of_threading(threading: &Path) -> Result<Found, (Option<String>, String)> {
    let read = |path: &Path| {
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let written = read(threading).map_err(|error| (None, error))?;
    // The weave is found beside the threading, as the host finds it.
    let document =
        Threading::from_json(&written).map(|document| threading::beside(document, threading));
    let (weave, leaves, adapters) = match document {
        Ok(Threading {
            weave: Some(weave),
            leaves,
            adapters,
            ..
        }) => (weave, leaves, adapters),
        Ok(_) => {
            let message = "the threading names no weave: say which with \"weave\"".to_string();
            let fault = stol_tools::check::at(&written, &[], "no-weave", message);
            return Ok(Found::threading(fault));
        }
        Err(error) => {
            let mut fault = stol_tools::check::unread(&error);
            if fault.code == "not-a-weave" {
                fault.code = "not-a-threading";
            }
            return Ok(Found::threading(fault));
        }
    };
    let text = read(Path::new(&weave)).map_err(|error| (Some(weave.clone()), error))?;
    let mut faults = stol_tools::check::check(&text);
    let mut warnings = Vec::new();
    let mut threading_faults = Vec::new();
    // A weave that does not build says only why: the host stops there too.
    let parts = Weave::from_json(&text)
        .ok()
        .and_then(|weave| weave.parts::<serde_json::Value, ()>("weave").ok());
    if let Some(parts) = parts {
        let leaves = leaves
            .into_iter()
            .map(|(name, leaf)| (name, leaf.leaf()))
            .collect();
        let beside = threading.parent().unwrap_or(Path::new(""));
        if beside.join("wrangler.jsonc").is_file()
            && let Some(why) = stol_host::threading::commands_refused(&parts.commands)
        {
            faults.push(stol_tools::check::at(
                &text,
                &[],
                "worker-runs-no-command",
                why,
            ));
        }
        let folder = Path::new(&weave).parent().unwrap_or(Path::new(""));
        let missing = command::unfound(&leaves, &parts.commands, folder);
        faults.extend(missing.into_iter().map(|missing| {
            let key = match missing.verb {
                Verb::Run => "run",
                Verb::Take => "take",
                Verb::Query => "query",
            };
            let path = ["state", &missing.state, key];
            stol_tools::check::at(&text, &path, "missing-command", missing.to_string())
        }));
        let said = parts.carry.said();
        threading_faults = never_said(&written, &adapters, &said);
        warnings = unheard_says(&text, &stol_host::threading::unhearing(&adapters, &said));
    }
    warnings.splice(0..0, stol_tools::check::warnings(&text));
    Ok(Found {
        weave: Some(weave),
        faults,
        warnings,
        threading: threading_faults,
    })
}

/// **`STOL-hears`.** A fault at each name an adapter of the threading
/// `written` hears that no way out says, of those in `said`: the host would
/// not start with it.
fn never_said(written: &str, adapters: &[Adapter], said: &[&str]) -> Vec<Fault> {
    let mut faults = Vec::new();
    for (index, adapter) in adapters.iter().enumerate() {
        for (place, heard) in adapter.hears.iter().enumerate() {
            let Heard::Say(name) = heard else { continue };
            if said.contains(&name.as_str()) {
                continue;
            }
            let (index, place) = (index.to_string(), place.to_string());
            let message = format!(
                "the adapter hears {name:?}, which no way out of the weave says, so it would never be told it: hear \"trace\", one of the six types, or a name a way out says; the stol would not start"
            );
            let path = ["adapters", &index, "hears", &place];
            faults.push(stol_tools::check::at(written, &path, "never-said", message));
        }
    }
    faults
}

/// **`STOL-hears`.** A warning at each way out of the weave `text` that
/// says one of `unheard`: it is said, and no adapter is told it.
fn unheard_says(text: &str, unheard: &[&str]) -> Vec<Fault> {
    let Ok(serde_json::Value::Object(tree)) = serde_json::from_str(text) else {
        return Vec::new();
    };
    let mut warnings = Vec::new();
    let states = tree.get("state").and_then(serde_json::Value::as_object);
    for (state, body) in states.into_iter().flatten() {
        let ways = body.get("move").and_then(serde_json::Value::as_array);
        for (index, way) in ways.into_iter().flatten().enumerate() {
            let Some(name) = way.get("say").and_then(serde_json::Value::as_str) else {
                continue;
            };
            if !unheard.contains(&name) {
                continue;
            }
            let index = index.to_string();
            let message = format!(
                "{name:?} is said here and no adapter of the threading hears it: an adapter hears it with \"hears\": [{name:?}]"
            );
            let path = ["state", state.as_str(), "move", &index, "say"];
            warnings.push(stol_tools::check::at(text, &path, "unheard-say", message));
        }
    }
    warnings
}

#[cfg(test)]
mod tests;
