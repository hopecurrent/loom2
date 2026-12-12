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
/// `missing-command`. A threading with a `wrangler.jsonc` beside it is a
/// Worker's, as `scripts/deploy` tells the place: a weave with a state that
/// runs a command is then one more fault, code `worker-runs-no-command`, at
/// the top of the weave, in the words the Worker refuses it in
/// (`STOL-worker-requests`, decision 0045). A threading that does not
/// parse, or names no weave,
/// is a fault of the threading's own file. The weave's warnings follow,
/// as [`check`] says them; a threading's own file has none. A threading or
/// a weave that cannot be read is 2, as in [`check`]. With `json`, one
/// object is printed whatever is found, as [`check`] prints, with
/// `threading`.
pub fn check_threading(
    threading: &Path,
    json: bool,
    out: &mut impl Write,
    err: &mut impl Write,
) -> u8 {
    let threading_said = threading.display().to_string();
    let (file, said) = match faults_of_threading(threading) {
        Ok((file, faults, warnings)) => (file, Ok((faults, warnings))),
        Err((file, error)) => (file, Err(error)),
    };
    let mut object = serde_json::json!({ "threading": threading_said });
    if let Some(weave) = &file {
        object["weave"] = serde_json::json!(weave);
    }
    let shown = file.unwrap_or_else(|| threading_said.clone());
    match said {
        Ok((faults, warnings)) if json => {
            object["faults"] = serde_json::json!(faults);
            object["warnings"] = serde_json::json!(warnings);
            // A reader that has gone is not a fault of the weave.
            let _ = writeln!(out, "{object}");
            u8::from(!faults.is_empty())
        }
        Ok((faults, warnings)) => {
            print_said(out, &shown, &faults, &warnings);
            u8::from(!faults.is_empty())
        }
        Err(error) if json => {
            object["error"] = serde_json::json!(error);
            let _ = writeln!(out, "{object}");
            2
        }
        Err(error) => {
            // Nowhere is left to say that stderr could not be written.
            let _ = writeln!(err, "stol: {error}");
            2
        }
    }
}

/// The faults and the warnings [`check_threading`] says, and the weave
/// they are in: none when they are the threading's. A file that cannot be
/// read is why, and the weave, when it was the weave that could not be.
type Said = Result<(Option<String>, Vec<Fault>, Vec<Fault>), (Option<String>, String)>;

/// What [`check_threading`] finds in `threading` and the weave it names.
fn faults_of_threading(threading: &Path) -> Said {
    let read = |path: &Path| {
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let text = read(threading).map_err(|error| (None, error))?;
    // The weave is found beside the threading, as the host finds it.
    let document =
        Threading::from_json(&text).map(|document| threading::beside(document, threading));
    let (weave, leaves) = match document {
        Ok(Threading {
            weave: Some(weave),
            leaves,
            ..
        }) => (weave, leaves),
        Ok(_) => {
            let message = "the threading names no weave: say which with \"weave\"".to_string();
            let fault = stol_tools::check::at(&text, &[], "no-weave", message);
            return Ok((None, vec![fault], Vec::new()));
        }
        Err(error) => {
            let mut fault = stol_tools::check::unread(&error);
            if fault.code == "not-a-weave" {
                fault.code = "not-a-threading";
            }
            return Ok((None, vec![fault], Vec::new()));
        }
    };
    let text = read(Path::new(&weave)).map_err(|error| (Some(weave.clone()), error))?;
    let mut faults = stol_tools::check::check(&text);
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
    }
    let warnings = stol_tools::check::warnings(&text);
    Ok((Some(weave), faults, warnings))
}

#[cfg(test)]
mod tests;
