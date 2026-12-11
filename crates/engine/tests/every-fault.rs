//! A draft with faults of two kinds says both (item 25.2, finding 81).
//!
//! **`LOOM-construct`.** A loom MUST report every inconsistency. A draft's
//! own faults (no start, a dead way out, a start it does not have) and the
//! faults of its table and its commands are said at once, its own first:
//! not the first kind alone.

use stoe_core::Exited;
use stoe_engine::construct::{ConstructionError, Loom};
use stoe_engine::define::Definition;

/// Every fault `definition` is refused with: by [`Definition::parts`], or
/// by [`Loom::new`] when the parts are made. Empty when it is a loom.
fn faults(definition: impl Into<Definition>) -> Vec<ConstructionError> {
    match definition.into().parts::<(), ()>("test-loom") {
        Err(errors) => errors,
        Ok(mut parts) => {
            parts.manifest.endpoint = "http://127.0.0.1:3000".to_string();
            Loom::new(parts).err().unwrap_or_default()
        }
    }
}

fn no_command(row: usize, state: &str, to: &str) -> ConstructionError {
    ConstructionError::NoCommand {
        row,
        state: state.to_string(),
        to: to.to_string(),
    }
}

/// **`LOOM-construct`.** The finding's draft, with no start and a `failed`
/// way out of a state with no command, gives both faults, its own first.
#[test]
fn looms_construct_a_draft_with_faults_of_two_kinds_says_both() -> Result<(), serde_json::Error> {
    let draft = Definition::from_json(
        r#"{ "weavecode": 1, "state": { "a": { "move": [{ "failed": "b" }] } } }"#,
    )?;

    assert_eq!(
        faults(draft),
        [ConstructionError::NoStart, no_command(0, "a", "b")]
    );
    Ok(())
}

/// **`LOOM-construct`.** A start the loom does not have, with a way out
/// beside a command and a dead `completed` way out: all three are said, the
/// draft's own first, then the commands' in the order `Loom::new` says
/// them.
#[test]
fn looms_construct_an_unknown_start_does_not_hide_the_commands_faults() {
    let draft = Definition::new()
        .start("nowhere")
        .state("a")
        .run("./check")
        .completed("b")
        .completed("c")
        .state("d")
        .run("./check")
        .when(stoe_core::Expr::field("green"))
        .go("e");

    assert_eq!(
        faults(draft),
        [
            ConstructionError::UnknownStart {
                state: "nowhere".to_string()
            },
            ConstructionError::DeadAfterCommand {
                row: 1,
                state: "a".to_string(),
                exited: Exited::Completed,
                to: "c".to_string(),
            },
            ConstructionError::BesideCommand {
                row: 2,
                state: "d".to_string(),
                to: "e".to_string(),
            },
        ]
    );
}

/// **`LOOM-construct`.** A way out said as a dead way out is not said
/// again as a dead row: the same state, the same state it goes to, no
/// condition on either is one fault, said once.
#[test]
fn looms_construct_a_dead_way_out_is_said_once() {
    let draft = Definition::new().start("a").state("a").go("b").go("b");

    assert_eq!(
        faults(draft),
        [ConstructionError::DeadWayOut {
            row: 1,
            state: "a".to_string(),
            to: "b".to_string(),
        }]
    );
}

/// **`LOOM-construct`.** A draft whose faults are all of one kind is
/// refused as before: its own alone, or its table's alone.
#[test]
fn looms_construct_faults_of_one_kind_are_said_as_before() {
    let own = Definition::new().state("a").go("b");
    assert_eq!(faults(own), [ConstructionError::NoStart]);

    let table = Definition::new().start("a").state("a").failed("b");
    assert_eq!(faults(table), [no_command(0, "a", "b")]);

    let sound = Definition::new().start("a").state("a").go("b");
    assert_eq!(faults(sound), []);
}
