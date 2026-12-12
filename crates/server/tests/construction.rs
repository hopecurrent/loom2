//! Construction: every way a stol cannot be built is a distinct reason, and
//! every reason is a construction failure.
//!
//! **`STOL-construct`.** A stol MUST NOT start when its table, manifest, or
//! effect set is internally inconsistent, and MUST report every inconsistency.

use std::error::Error;

use serde_json::Value;
use stol_core::{Exited, StolManifest, Transition};
use stol_engine::{
    Carry,
    construct::{ConstructionError, Stol, StolParts},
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
fn manifest(name: &str) -> StolManifest {
    StolManifest {
        name: name.to_string(),
        id: format!("{name}::test"),
        endpoint: "http://127.0.0.1:3000".to_string(),
    }
}

/// Parts with nothing wrong in them but what `table` brings.
fn parts<R>(table: Vec<Transition<R>>) -> StolParts<R> {
    let mut states = vec!["queued".to_string()];
    for state in table.iter().flat_map(|row| [&row.from, &row.to]) {
        if !states.contains(state) {
            states.push(state.clone());
        }
    }
    StolParts {
        manifest: manifest("test-stol"),
        table,
        start: "queued".to_string(),
        states,
        timeouts: Vec::new(),
        commands: Vec::new(),
        carry: Carry::default(),
    }
}

/// The reasons `parts` cannot be built, or an error if they can.
fn reasons<R>(parts: StolParts<R>) -> Result<Vec<ConstructionError>, &'static str> {
    match Stol::new(parts) {
        Ok(_) => Err("the stol was built"),
        Err(errors) => Ok(errors),
    }
}

/// **`STOL-construct`.** The dev example makes a stol: five ways out, one
/// timeout, a command in each of its two states with one, and no effect.
#[test]
fn stol_construct_dev_example_constructs() -> TestResult {
    let mut parts = example::weave("dev")?
        .parts::<Value, ()>("dev")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://127.0.0.1:3000".to_string();
    let stol = Stol::new(parts).map_err(|errors| format!("{errors:?}"))?;

    assert_eq!(stol.table().len(), 5);
    assert_eq!(stol.manifest().name, "dev");
    assert_eq!(stol.start(), "queued");
    assert_eq!(stol.timeouts().len(), 1);
    let commands: Vec<&str> = stol
        .commands()
        .iter()
        .map(|command| command.state.as_str())
        .collect();
    assert_eq!(commands, ["queued", "checking"]);
    Ok(())
}

/// **`STOL-construct`.** Every table fault is reported, in row order, not
/// only the first one found.
#[test]
fn stol_construct_table_faults_are_all_reported_in_row_order() -> TestResult {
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

/// **`STOL-construct`.** A table with no rows makes no stol.
#[test]
fn stol_construct_empty_table_is_refused() -> TestResult {
    let table: Vec<Transition<Ticket>> = Vec::new();

    assert_eq!(reasons(parts(table))?, vec![ConstructionError::EmptyTable]);
    Ok(())
}

/// **`STOL-construct`.** Manifest faults are all reported, after the
/// table's: name, then endpoint.
#[test]
fn stol_construct_manifest_faults_are_all_reported() -> TestResult {
    let mut parts = parts(vec![row("queued", "claim", "leased")]);
    parts.manifest.name = "Dev Stol".to_string();
    parts.manifest.endpoint = "http://127.0.0.1:3000/".to_string();

    assert_eq!(
        reasons(parts)?,
        vec![
            ConstructionError::InvalidName {
                name: "Dev Stol".to_string()
            },
            ConstructionError::InvalidEndpoint {
                endpoint: "http://127.0.0.1:3000/".to_string()
            },
        ]
    );
    Ok(())
}

/// **`STOL-construct`.** A manifest fault is a construction failure, and
/// its reason names what made it wrong.
#[test]
fn stol_construct_manifest_reasons_name_what_is_wrong() {
    let errors = [
        (
            ConstructionError::InvalidName {
                name: "Dev Stol".to_string(),
            },
            "Dev Stol",
        ),
        (
            ConstructionError::InvalidEndpoint {
                endpoint: "ftp://stol.example".to_string(),
            },
            "ftp://stol.example",
        ),
    ];

    for (error, carried) in errors {
        assert_eq!(error.kind(), FailureKind::Construction);
        let reason = error.to_string();
        assert!(reason.contains(carried), "{reason}");
    }
}

/// **`STOL-construct`** / **`STOL-exit`.** A way out after a command that
/// can never be taken, and a way out beside a command, are construction
/// failures, and each reason names the state and the way out.
#[test]
fn stol_construct_command_reasons_name_what_is_wrong() {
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

/// **`STOL-construct`.** An empty table is a construction failure.
#[test]
fn stol_construct_empty_table_is_construction() {
    assert_eq!(
        ConstructionError::EmptyTable.kind(),
        FailureKind::Construction
    );
}

/// **`STOL-construct`.** An empty `from`, `event` or `to` is a construction
/// failure.
#[test]
fn stol_construct_empty_field_is_construction() {
    let error = ConstructionError::EmptyField {
        row: 0,
        field: "from",
    };
    assert_eq!(error.kind(), FailureKind::Construction);
}

/// **`STOL-construct`.** A dead row is a construction failure.
#[test]
fn stol_construct_dead_row_is_construction() {
    let error = ConstructionError::DeadRow { row: 1, first: 0 };
    assert_eq!(error.kind(), FailureKind::Construction);
}

/// **`STOL-construct`.** A table fault's reason names what made it wrong: the
/// row, and the field where there is one.
#[test]
fn stol_construct_table_reasons_name_what_is_wrong() {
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
fn sound() -> StolParts<Ticket> {
    parts(vec![row("queued", "claim", "leased")])
}

/// **`STOL-construct`.** An empty `from`, `event` or `to` is refused, naming
/// the row and the field.
#[test]
fn stol_construct_empty_field_is_refused() -> TestResult {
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

/// **`STOL-construct`.** A second unguarded row with the same `from` and
/// `event` can never match, and is refused, naming the row that wins.
#[test]
fn stol_construct_dead_row_is_refused() -> TestResult {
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

/// **`STOL-construct`.** Rows that share a `from` and `event` are not dead
/// when a guard chooses between them.
#[test]
fn stol_construct_guarded_rows_are_not_dead() {
    let mut guarded = row("queued", "claim", "lost");
    guarded.guard = Some(Box::new(|_ticket, _came_back, _params, _now| None));
    let table = vec![row("queued", "claim", "leased"), guarded];

    assert!(Stol::new(parts(table)).is_ok());
}

/// **`STOL-construct`.** A manifest name that is empty, or is not
/// `[a-z0-9-]+`, is refused.
#[test]
fn stol_construct_invalid_name_is_refused() -> TestResult {
    for name in ["", "Dev-Stol", "dev stol", "dev_stol"] {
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

/// **`STOL-construct`.** A manifest endpoint that is not http(s), or ends in
/// `/`, is refused; an https endpoint is sound.
#[test]
fn stol_construct_invalid_endpoint_is_refused() -> TestResult {
    for endpoint in ["", "ftp://stol.example", "https://stol.example/"] {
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
    parts.manifest.endpoint = "https://stol.example".to_string();
    assert!(Stol::new(parts).is_ok());
    Ok(())
}

/// **`STOL-construct`.** Three faults, in the table, the manifest's name
/// and its endpoint, are all three reported, in that order: construction
/// does not stop at the first.
#[test]
fn stol_construct_three_faults_are_all_reported_in_order() -> TestResult {
    let mut parts = parts(vec![row("queued", "claim", "")]);
    parts.manifest.name = "Dev Stol".to_string();
    parts.manifest.endpoint = "ftp://stol.test".to_string();

    assert_eq!(
        reasons(parts)?,
        vec![
            ConstructionError::EmptyField {
                row: 0,
                field: "to"
            },
            ConstructionError::InvalidName {
                name: "Dev Stol".to_string()
            },
            ConstructionError::InvalidEndpoint {
                endpoint: "ftp://stol.test".to_string()
            },
        ]
    );
    Ok(())
}

/// **`STOL-construct`.** The laptop host, started with a weave that has
/// faults of two kinds, is refused naming both: it names no start, and a
/// `failed` way out leaves a state with no command (finding 81). The
/// weave's own fault is said first.
#[tokio::test]
async fn stol_construct_host_refuses_a_weave_naming_faults_of_both_kinds() -> TestResult {
    let weave = r#"{ "weavecode": 0.1, "state": { "a": { "move": [{ "failed": "b" }] } } }"#;
    let path = std::env::temp_dir().join(format!(
        "stol-construction-{}-both-kinds.json",
        std::process::id()
    ));
    std::fs::write(&path, weave)?;

    let started = stol_server::threading::start_at(
        &path,
        ("127.0.0.1", 0),
        None,
        stol_server::stol::HostConfig::default(),
    )
    .await;
    let _ = std::fs::remove_file(&path);

    let Err(error) = started else {
        return Err("the stol started".into());
    };
    assert_eq!(
        error.to_string(),
        "the weave names no start; \
         state \"a\": a way out to \"b\" is after a command, and the state has none"
    );
    Ok(())
}
