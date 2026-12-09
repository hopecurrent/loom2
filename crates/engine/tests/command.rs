//! **`LOOM-verb`.** A state carries at most one command, with its verb and
//! its line. No builder word or JSON key writes one yet: these tests build a
//! loom's parts by hand, and push the command onto them.

use loom_core::{Exited, Transition};
use loom_engine::construct::{Loom, LoomParts};
use loom_engine::define::Definition;
use loom_engine::{Command, Verb};
use serde_json::Value;

/// A record is queued, and goes at once to `checking`, which has no way out
/// of its own: the tests give it its command and its ways out by hand.
#[rustfmt::skip]
fn checks() -> Definition {
    Loom::define("checks")
        .entry("queued")
        .state("queued")
            .go("checking")
        .state("checking")
        .state("landing")
        .consumes("change")
}

/// The parts [`checks`] makes, with an endpoint so they build.
fn parts() -> Result<LoomParts<Value>, String> {
    let mut parts: LoomParts<Value> = checks().parts().map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://checks.test".to_string();
    Ok(parts)
}

/// The command `line`, run with `verb` in `state`.
fn command(state: &str, verb: Verb, line: &str) -> Command {
    Command {
        state: state.to_string(),
        verb,
        line: line.to_string(),
    }
}

/// A way out of `from` to `to` after the state's command ended as `exited`.
fn after(exited: Exited, from: &str, to: &str) -> Transition<Value> {
    Transition {
        from: from.to_string(),
        event: format!("{from}->{to}"),
        guard: None,
        to: to.to_string(),
        effects: Vec::new(),
        exited: Some(exited),
    }
}

/// **`LOOM-verb`** / **`LOOM-construct`.** Parts that give one state a
/// command build, and the loom says which state has it: `checking` has the
/// command it was given, and `queued` has none.
#[test]
fn looms_verb_a_state_given_one_command_builds() -> Result<(), String> {
    let mut parts = parts()?;
    parts.commands.push(command("checking", Verb::Run, "./check"));
    parts.table.push(after(Exited::Passed, "checking", "landing"));
    let loom = Loom::new(parts).map_err(|errors| format!("{errors:?}"))?;

    assert_eq!(
        loom.command("checking"),
        Some(&command("checking", Verb::Run, "./check"))
    );
    assert_eq!(loom.command("queued"), None);
    assert_eq!(loom.commands(), [command("checking", Verb::Run, "./check")]);
    assert_eq!(loom.defined().commands, loom.commands());
    Ok(())
}
