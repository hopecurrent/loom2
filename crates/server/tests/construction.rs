//! Construction: every way a loom cannot be built is a distinct reason, and
//! every reason is a construction failure.
//!
//! **`LOOM-construct`.** A loom MUST NOT start when its table, manifest, or
//! effect set is internally inconsistent, and MUST report every inconsistency.

use std::error::Error;

use serde_json::Value;
use stoe_core::{Exited, LoomManifest, Transition};
use stoe_engine::{
    construct::{ConstructionError, Loom, LoomParts},
    failure::FailureKind,
};

mod example;

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// A record for tables built in this file. Construction never reads a record,
/// so it carries nothing.
struct Ticket;

/// A row from `from` on `event` to `to`, with no guard and no effects.
fn row(from: &str, event: &str, to: &str) -> Transition<Ticket> {
    Transition {
        from: from.to_string(),
        event: event.to_string(),
        guard: None,
        to: to.to_string(),
        exited: None,
        timeout: false,
    }
}

/// A manifest with nothing wrong in it.
fn manifest(name: &str) -> LoomManifest {
    LoomManifest {
        name: name.to_string(),
        id: format!("{name}::test"),
        endpoint: "http://127.0.0.1:3000".to_string(),
    }
}

/// Parts with nothing wrong in them but what `table` brings.
fn parts<R>(table: Vec<Transition<R>>) -> LoomParts<R> {
    let mut states = vec!["queued".to_string()];
    for state in table.iter().flat_map(|row| [&row.from, &row.to]) {
        if !states.contains(state) {
            states.push(state.clone());
        }
    }
    LoomParts {
        manifest: manifest("test-loom"),
        table,
        start: "queued".to_string(),
        states,
        timeouts: Vec::new(),
        commands: Vec::new(),
    }
}

/// The reasons `parts` cannot be built, or an error if they can.
fn reasons<R>(parts: LoomParts<R>) -> Result<Vec<ConstructionError>, &'static str> {
    match Loom::new(parts) {
        Ok(_) => Err("the loom was built"),
        Err(errors) => Ok(errors),
    }
}

/// **`LOOM-construct`.** The dev example makes a loom: five ways out, one
/// timeout, a command in each of its two states with one, and no effect.
#[test]
fn looms_construct_dev_example_constructs() -> TestResult {
    let mut parts = example::definition("dev")?
        .parts::<Value, ()>("dev")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://127.0.0.1:3000".to_string();
    let loom = Loom::new(parts).map_err(|errors| format!("{errors:?}"))?;

    assert_eq!(loom.table().len(), 5);
    assert_eq!(loom.manifest().name, "dev");
    assert_eq!(loom.start(), "queued");
    assert_eq!(loom.timeouts().len(), 1);
    let commands: Vec<&str> = loom
        .commands()
        .iter()
        .map(|command| command.state.as_str())
        .collect();
    assert_eq!(commands, ["queued", "checking"]);
    Ok(())
}

/// **`LOOM-construct`.** Every table fault is reported, in row order, not
/// only the first one found.
#[test]
fn looms_construct_table_faults_are_all_reported_in_row_order() -> TestResult {
    let table = vec![
        row("", "claim", "leased"),
        row("queued", "claim", "leased"),
        row("queued", "claim", "lost"),
        row("leased", "start", ""),
    ];

    assert_eq!(
        reasons(parts(table))?,
        vec![
            ConstructionError::EmptyField {
                row: 0,
                field: "from"
            },
            ConstructionError::DeadRow { row: 2, first: 1 },
            ConstructionError::EmptyField {
                row: 3,
                field: "to"
            },
        ]
    );
    Ok(())
}

/// **`LOOM-construct`.** A table with no rows makes no loom.
#[test]
fn looms_construct_empty_table_is_refused() -> TestResult {
    let table: Vec<Transition<Ticket>> = Vec::new();

    assert_eq!(reasons(parts(table))?, vec![ConstructionError::EmptyTable]);
    Ok(())
}

/// **`LOOM-construct`.** Manifest faults are all reported, after the
/// table's: name, then endpoint.
#[test]
fn looms_construct_manifest_faults_are_all_reported() -> TestResult {
    let mut parts = parts(vec![row("queued", "claim", "leased")]);
    parts.manifest.name = "Dev Loom".to_string();
    parts.manifest.endpoint = "http://127.0.0.1:3000/".to_string();

    assert_eq!(
        reasons(parts)?,
        vec![
            ConstructionError::InvalidName {
                name: "Dev Loom".to_string()
            },
            ConstructionError::InvalidEndpoint {
                endpoint: "http://127.0.0.1:3000/".to_string()
            },
        ]
    );
    Ok(())
}

/// **`LOOM-construct`.** A manifest fault is a construction failure, and
/// its reason names what made it wrong.
#[test]
fn looms_construct_manifest_reasons_name_what_is_wrong() {
    let errors = [
        (
            ConstructionError::InvalidName {
                name: "Dev Loom".to_string(),
            },
            "Dev Loom",
        ),
        (
            ConstructionError::InvalidEndpoint {
                endpoint: "ftp://loom.example".to_string(),
            },
            "ftp://loom.example",
        ),
    ];

    for (error, carried) in errors {
        assert_eq!(error.kind(), FailureKind::Construction);
        let reason = error.to_string();
        assert!(reason.contains(carried), "{reason}");
    }
}

/// **`LOOM-construct`** / **`LOOM-exit`.** A way out after a command that
/// can never be taken, and a way out beside a command, are construction
/// failures, and each reason names the state and the way out.
#[test]
fn looms_construct_command_reasons_name_what_is_wrong() {
    let errors = [
        ConstructionError::DeadAfterCommand {
            row: 1,
            state: "checking".to_string(),
            exited: Exited::Failed,
            to: "landing".to_string(),
        },
        ConstructionError::BesideCommand {
            row: 2,
            state: "checking".to_string(),
            to: "landing".to_string(),
        },
    ];

    for error in errors {
        assert_eq!(error.kind(), FailureKind::Construction);
        let reason = error.to_string();
        assert!(
            reason.contains("\"checking\"") && reason.contains("\"landing\""),
            "{reason}"
        );
    }
}

/// **`LOOM-construct`.** An empty table is a construction failure.
#[test]
fn looms_construct_empty_table_is_construction() {
    assert_eq!(
        ConstructionError::EmptyTable.kind(),
        FailureKind::Construction
    );
}

/// **`LOOM-construct`.** An empty `from`, `event` or `to` is a construction
/// failure.
#[test]
fn looms_construct_empty_field_is_construction() {
    let error = ConstructionError::EmptyField {
        row: 0,
        field: "from",
    };
    assert_eq!(error.kind(), FailureKind::Construction);
}

/// **`LOOM-construct`.** A dead row is a construction failure.
#[test]
fn looms_construct_dead_row_is_construction() {
    let error = ConstructionError::DeadRow { row: 1, first: 0 };
    assert_eq!(error.kind(), FailureKind::Construction);
}

/// **`LOOM-construct`.** A table fault's reason names what made it wrong: the
/// row, and the field where there is one.
#[test]
fn looms_construct_table_reasons_name_what_is_wrong() {
    assert!(!ConstructionError::EmptyTable.to_string().is_empty());

    let empty = ConstructionError::EmptyField {
        row: 3,
        field: "event",
    }
    .to_string();
    assert!(empty.contains('3') && empty.contains("event"), "{empty}");

    let dead = ConstructionError::DeadRow { row: 5, first: 2 }.to_string();
    assert!(dead.contains('5') && dead.contains('2'), "{dead}");
}

/// Parts whose one-row table and manifest have nothing wrong in them.
fn sound() -> LoomParts<Ticket> {
    parts(vec![row("queued", "claim", "leased")])
}

/// **`LOOM-construct`.** An empty `from`, `event` or `to` is refused, naming
/// the row and the field.
#[test]
fn looms_construct_empty_field_is_refused() -> TestResult {
    let table = vec![
        row("", "claim", "leased"),
        row("leased", "", "running"),
        row("running", "finish", ""),
    ];
    let parts = parts(table);

    assert_eq!(
        reasons(parts)?,
        vec![
            ConstructionError::EmptyField {
                row: 0,
                field: "from"
            },
            ConstructionError::EmptyField {
                row: 1,
                field: "event"
            },
            ConstructionError::EmptyField {
                row: 2,
                field: "to"
            },
        ]
    );
    Ok(())
}

/// **`LOOM-construct`.** A second unguarded row with the same `from` and
/// `event` can never match, and is refused, naming the row that wins.
#[test]
fn looms_construct_dead_row_is_refused() -> TestResult {
    let table = vec![
        row("queued", "claim", "leased"),
        row("leased", "start", "running"),
        row("queued", "claim", "lost"),
    ];

    assert_eq!(
        reasons(parts(table))?,
        vec![ConstructionError::DeadRow { row: 2, first: 0 }]
    );
    Ok(())
}

/// **`LOOM-construct`.** Rows that share a `from` and `event` are not dead
/// when a guard chooses between them.
#[test]
fn looms_construct_guarded_rows_are_not_dead() {
    let mut guarded = row("queued", "claim", "lost");
    guarded.guard = Some(Box::new(|_ticket, _came_back, _params, _now| None));
    let table = vec![row("queued", "claim", "leased"), guarded];

    assert!(Loom::new(parts(table)).is_ok());
}

/// **`LOOM-construct`.** A manifest name that is empty, or is not
/// `[a-z0-9-]+`, is refused.
#[test]
fn looms_construct_invalid_name_is_refused() -> TestResult {
    for name in ["", "Dev-Loom", "dev loom", "dev_loom"] {
        let mut parts = sound();
        parts.manifest.name = name.to_string();

        assert_eq!(
            reasons(parts)?,
            vec![ConstructionError::InvalidName {
                name: name.to_string()
            }]
        );
    }
    Ok(())
}

/// **`LOOM-construct`.** A manifest endpoint that is not http(s), or ends in
/// `/`, is refused; an https endpoint is sound.
#[test]
fn looms_construct_invalid_endpoint_is_refused() -> TestResult {
    for endpoint in ["", "ftp://loom.example", "https://loom.example/"] {
        let mut parts = sound();
        parts.manifest.endpoint = endpoint.to_string();

        assert_eq!(
            reasons(parts)?,
            vec![ConstructionError::InvalidEndpoint {
                endpoint: endpoint.to_string()
            }]
        );
    }

    let mut parts = sound();
    parts.manifest.endpoint = "https://loom.example".to_string();
    assert!(Loom::new(parts).is_ok());
    Ok(())
}

/// **`LOOM-construct`.** Three faults, in the table, the manifest's name
/// and its endpoint, are all three reported, in that order: construction
/// does not stop at the first.
#[test]
fn looms_construct_three_faults_are_all_reported_in_order() -> TestResult {
    let mut parts = parts(vec![row("queued", "claim", "")]);
    parts.manifest.name = "Dev Loom".to_string();
    parts.manifest.endpoint = "ftp://loom.test".to_string();

    assert_eq!(
        reasons(parts)?,
        vec![
            ConstructionError::EmptyField {
                row: 0,
                field: "to"
            },
            ConstructionError::InvalidName {
                name: "Dev Loom".to_string()
            },
            ConstructionError::InvalidEndpoint {
                endpoint: "ftp://loom.test".to_string()
            },
        ]
    );
    Ok(())
}

/// **`LOOM-construct`.** The laptop host, started with a draft that has
/// faults of two kinds, is refused naming both: it names no start, and a
/// `failed` way out leaves a state with no command (finding 81). The
/// draft's own fault is said first.
#[tokio::test]
async fn looms_construct_host_refuses_a_draft_naming_faults_of_both_kinds() -> TestResult {
    let draft = r#"{ "weavecode": 1, "state": { "a": { "move": [{ "failed": "b" }] } } }"#;
    let path = std::env::temp_dir().join(format!(
        "loom-construction-{}-both-kinds.json",
        std::process::id()
    ));
    std::fs::write(&path, draft)?;

    let started = stoe_server::host::start_at(
        &path,
        ("127.0.0.1", 0),
        None,
        stoe_server::weave::HostConfig::default(),
    )
    .await;
    let _ = std::fs::remove_file(&path);

    let Err(error) = started else {
        return Err("the loom started".into());
    };
    assert_eq!(
        error.to_string(),
        "the definition names no start; \
         state \"a\": a way out to \"b\" is after a command, and the state has none"
    );
    Ok(())
}
