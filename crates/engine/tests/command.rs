//! **`LOOM-verb`.** A state carries at most one command, with its verb and
//! its line. No builder word or JSON key writes one yet: these tests build a
//! loom's parts by hand, and push the command onto them.

use loom_core::{Exited, Transition};
use loom_engine::construct::{ConstructionError, Loom, LoomParts};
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
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));
    parts
        .table
        .push(after(Exited::Passed, "checking", "landing"));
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

/// The faults building `parts` reports, or none when it builds.
fn faults(parts: LoomParts<Value>) -> Vec<ConstructionError> {
    Loom::new(parts).err().unwrap_or_default()
}

/// **`LOOM-verb`** / **`LOOM-construct`.** A state given two commands is
/// refused, once, however many it is given: two commands are two states.
#[test]
fn looms_verb_a_state_given_two_commands_is_refused() -> Result<(), String> {
    let mut parts = parts()?;
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));
    parts
        .commands
        .push(command("checking", Verb::Query, "./lint"));
    parts
        .commands
        .push(command("checking", Verb::Take, "./fix"));

    let faults = faults(parts);

    assert_eq!(
        faults,
        [ConstructionError::TwoCommands {
            state: "checking".to_string()
        }]
    );
    assert!(
        faults[0]
            .to_string()
            .contains("\"checking\" has more than one command")
    );
    Ok(())
}

/// **`LOOM-verb`** / **`LOOM-construct`.** A way out after a pass, out of a
/// state with no command, is refused: there is nothing for it to be after.
#[test]
fn looms_verb_a_way_out_after_no_command_is_refused() -> Result<(), String> {
    let mut parts = parts()?;
    parts
        .table
        .push(after(Exited::Passed, "checking", "landing"));

    let faults = faults(parts);

    assert_eq!(
        faults,
        [ConstructionError::NoCommand {
            state: "checking".to_string(),
            to: "landing".to_string(),
        }]
    );
    assert!(
        faults[0]
            .to_string()
            .contains("a way out to \"landing\" is after a command, and the state has none")
    );
    Ok(())
}

/// **`LOOM-verb`** / **`LOOM-construct`.** Every fault is reported, in order:
/// the table's own, then each state given two commands in the order first
/// named, then each way out after no command in row order.
#[test]
fn looms_construct_command_faults_follow_the_table_faults() -> Result<(), String> {
    let mut parts = parts()?;
    parts.table.push(after(Exited::Failed, "queued", "landing"));
    parts.table.push(Transition {
        effects: vec!["nobody".to_string()],
        ..after(Exited::Passed, "landing", "queued")
    });
    let unknown = parts.table.len() - 1;
    parts.commands.push(command("landing", Verb::Run, "./land"));
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));
    parts.commands.push(command("landing", Verb::Run, "./land"));
    parts
        .commands
        .push(command("checking", Verb::Run, "./check"));

    assert_eq!(
        faults(parts),
        [
            ConstructionError::UnknownEffect {
                row: unknown,
                effect: "nobody".to_string(),
            },
            ConstructionError::TwoCommands {
                state: "landing".to_string()
            },
            ConstructionError::TwoCommands {
                state: "checking".to_string()
            },
            ConstructionError::NoCommand {
                state: "queued".to_string(),
                to: "landing".to_string(),
            },
        ]
    );
    Ok(())
}
