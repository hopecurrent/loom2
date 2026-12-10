//! Construction: every way a loom cannot be built is a distinct reason, and
//! every reason is a construction failure.
//!
//! **`LOOM-construct`.** A loom MUST NOT start when its table, manifest, or
//! effect set is internally inconsistent, and MUST report every inconsistency.

use std::error::Error;

use loom_core::{Exited, LoomManifest, Transition};
use loom_engine::Payloads;
use loom_engine::{
    construct::{Binding, ConstructionError, Loom, LoomParts, Source, register_upstreams},
    define::Definition,
    failure::FailureKind,
};
use serde_json::Value;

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
        effects: Vec::new(),
        exited: None,
    }
}

/// A manifest with nothing wrong in it.
fn manifest(name: &str) -> LoomManifest {
    LoomManifest {
        name: name.to_string(),
        id: format!("{name}::test"),
        consumes: vec!["work-item".to_string()],
        produces: vec!["candidate".to_string()],
        gate: "none".to_string(),
        endpoint: "http://127.0.0.1:3000".to_string(),
    }
}

/// Parts with nothing wrong in them but what `table` and `effects` bring.
fn parts<R>(table: Vec<Transition<R>>, effects: &[&str]) -> LoomParts<R> {
    let mut states = vec!["queued".to_string()];
    for state in table.iter().flat_map(|row| [&row.from, &row.to]) {
        if !states.contains(state) {
            states.push(state.clone());
        }
    }
    LoomParts {
        manifest: manifest("test-loom"),
        table,
        upstreams: Vec::new(),
        effects: effects.iter().map(|effect| (*effect).to_string()).collect(),
        start: "queued".to_string(),
        states,
        bindings: Vec::new(),
        produces_on_entering: Vec::new(),
        timeouts: Vec::new(),
        payloads: Payloads::new(),
        runs: Vec::new(),
        commands: Vec::new(),
    }
}

/// The table a definition yields, or its faults as one message.
fn table_of<R: serde::Serialize + 'static>(
    definition: Definition,
) -> Result<Vec<Transition<R>>, String> {
    match definition.parts::<R, ()>("loom") {
        Ok(parts) => Ok(parts.table),
        Err(errors) => Err(format!("{errors:?}")),
    }
}

/// The reasons `parts` cannot be built, or an error if they can.
fn reasons<R>(parts: LoomParts<R>) -> Result<Vec<ConstructionError>, &'static str> {
    match Loom::new(parts) {
        Ok(_) => Err("the loom was built"),
        Err(errors) => Ok(errors),
    }
}

/// **`LOOM-construct`.** The dev example's table names no effect, and
/// makes a loom with none declared; the loom hands back the parts it was
/// built from.
#[test]
fn looms_construct_dev_table_constructs() -> TestResult {
    let table = table_of::<Value>(example::definition("dev")?)?;
    let rows = table.len();
    let Ok(loom) = Loom::new(parts(table, &[])) else {
        return Err("the dev table did not construct".into());
    };

    assert_eq!(loom.table().len(), rows);
    assert_eq!(loom.manifest().name, "test-loom");
    assert!(loom.timeouts().is_empty());
    assert!(loom.upstreams().is_empty());
    assert!(loom.effects().is_empty());
    Ok(())
}

/// **`LOOM-construct`.** The ci example's table names no effect, and makes
/// a loom with none declared.
#[test]
fn looms_construct_ci_table_constructs() -> TestResult {
    let table = table_of::<Value>(example::definition("ci")?)?;

    // Three ways out.
    assert_eq!(table.len(), 3);
    assert!(Loom::new(parts(table, &[])).is_ok());
    Ok(())
}

/// **`LOOM-construct`.** Every table fault is reported, in row order, not
/// only the first one found.
#[test]
fn looms_construct_table_faults_are_all_reported_in_row_order() -> TestResult {
    let mut undeclared = row("leased", "start", "running");
    undeclared.effects = vec!["page_owner".to_string()];
    let table = vec![
        row("", "claim", "leased"),
        row("queued", "claim", "leased"),
        row("queued", "claim", "lost"),
        undeclared,
    ];

    assert_eq!(
        reasons(parts(table, &[]))?,
        vec![
            ConstructionError::EmptyField {
                row: 0,
                field: "from"
            },
            ConstructionError::DeadRow { row: 2, first: 1 },
            ConstructionError::UnknownEffect {
                row: 3,
                effect: "page_owner".to_string()
            },
        ]
    );
    Ok(())
}

/// **`LOOM-construct`.** A table with no rows makes no loom.
#[test]
fn looms_construct_empty_table_is_refused() -> TestResult {
    let table: Vec<Transition<Ticket>> = Vec::new();

    assert_eq!(
        reasons(parts(table, &[]))?,
        vec![ConstructionError::EmptyTable]
    );
    Ok(())
}

/// **`LOOM-construct`.** A loom may consume a type and have no upstream: the
/// first loom in a weave takes its records by `POST /records`.
#[test]
fn looms_construct_consuming_with_no_upstream_constructs() {
    let parts = parts(vec![row("queued", "claim", "leased")], &[]);

    assert!(!parts.manifest.consumes.is_empty());
    assert!(parts.upstreams.is_empty());
    assert!(Loom::new(parts).is_ok());
}

/// **`LOOM-construct`.** A built loom keeps its upstreams in the order given,
/// without a trailing slash.
#[test]
fn looms_construct_loom_keeps_upstreams_without_trailing_slash() -> TestResult {
    let mut parts = parts(vec![row("queued", "claim", "leased")], &[]);
    parts.upstreams = vec![
        "http://127.0.0.1:3001/".to_string(),
        "https://dev.example".to_string(),
    ];

    let Ok(loom) = Loom::new(parts) else {
        return Err("two distinct http upstreams did not construct".into());
    };
    assert_eq!(
        loom.upstreams(),
        ["http://127.0.0.1:3001", "https://dev.example"]
    );
    Ok(())
}

/// **`LOOM-construct`.** Manifest and upstream faults are all reported, after
/// the table's: name, endpoint, each upstream in order, then an upstream with
/// nothing consumed.
#[test]
fn looms_construct_manifest_and_upstream_faults_are_all_reported() -> TestResult {
    let mut parts = parts(vec![row("queued", "claim", "leased")], &[]);
    parts.manifest.name = "Dev Loom".to_string();
    parts.manifest.endpoint = "http://127.0.0.1:3000/".to_string();
    parts.manifest.consumes = Vec::new();
    parts.upstreams = vec![
        "http://127.0.0.1:3001".to_string(),
        "ftp://example.invalid".to_string(),
        "http://127.0.0.1:3001/".to_string(),
    ];

    assert_eq!(
        reasons(parts)?,
        vec![
            ConstructionError::InvalidName {
                name: "Dev Loom".to_string()
            },
            ConstructionError::InvalidEndpoint {
                endpoint: "http://127.0.0.1:3000/".to_string()
            },
            ConstructionError::InvalidUpstream {
                url: "ftp://example.invalid".to_string()
            },
            ConstructionError::DuplicateUpstream {
                url: "http://127.0.0.1:3001".to_string()
            },
            ConstructionError::UpstreamWithoutConsumes {
                upstream: "http://127.0.0.1:3001".to_string()
            },
        ]
    );
    Ok(())
}

/// **`LOOM-construct`** (with **`LOOM-weave-no-orchestrator`**). An upstream is
/// a URL a manifest can be fetched from, so a non-http one is refused.
#[test]
fn looms_construct_register_upstreams_refuses_a_non_http_upstream() {
    let urls = vec![
        "http://127.0.0.1:1".to_string(),
        "ftp://example.invalid".to_string(),
    ];

    assert_eq!(
        register_upstreams(&urls),
        Err(ConstructionError::InvalidUpstream {
            url: "ftp://example.invalid".to_string()
        })
    );
}

/// **`LOOM-construct`** (with **`LOOM-weave-no-orchestrator`**). Http and https
/// upstreams are registered in argument order, without a trailing slash.
#[test]
fn looms_construct_register_upstreams_trims_the_trailing_slash() {
    let urls = vec![
        "http://127.0.0.1:1/".to_string(),
        "https://dev.example".to_string(),
    ];

    assert_eq!(
        register_upstreams(&urls),
        Ok(vec![
            "http://127.0.0.1:1".to_string(),
            "https://dev.example".to_string()
        ])
    );
}

/// **`LOOM-construct`.** A manifest or upstream fault is a construction
/// failure, and its reason names what made it wrong.
#[test]
fn looms_construct_manifest_and_upstream_reasons_name_what_is_wrong() {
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
        (
            ConstructionError::InvalidUpstream {
                url: "ftp://up.example".to_string(),
            },
            "ftp://up.example",
        ),
        (
            ConstructionError::DuplicateUpstream {
                url: "http://twice.example".to_string(),
            },
            "http://twice.example",
        ),
        (
            ConstructionError::UpstreamWithoutConsumes {
                upstream: "http://idle.example".to_string(),
            },
            "http://idle.example",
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
            state: "checking".to_string(),
            exited: Exited::Failed,
            to: "landing".to_string(),
        },
        ConstructionError::BesideCommand {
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

/// **`LOOM-construct`.** An effect no adapter declares is a construction
/// failure.
#[test]
fn looms_construct_unknown_effect_is_construction() {
    let error = ConstructionError::UnknownEffect {
        row: 0,
        effect: "page_owner".to_string(),
    };
    assert_eq!(error.kind(), FailureKind::Construction);
}

/// **`LOOM-construct`.** A table fault's reason names what made it wrong: the
/// row, and the field or effect where there is one.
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

    let effect = ConstructionError::UnknownEffect {
        row: 6,
        effect: "page_owner".to_string(),
    }
    .to_string();
    assert!(
        effect.contains('6') && effect.contains("page_owner"),
        "{effect}"
    );
}

/// Parts whose one-row table and manifest have nothing wrong in them.
fn sound() -> LoomParts<Ticket> {
    parts(vec![row("queued", "claim", "leased")], &[])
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
    let parts = parts(table, &[]);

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
        reasons(parts(table, &[]))?,
        vec![ConstructionError::DeadRow { row: 2, first: 0 }]
    );
    Ok(())
}

/// **`LOOM-construct`.** Rows that share a `from` and `event` are not dead
/// when a guard chooses between them.
#[test]
fn looms_construct_guarded_rows_are_not_dead() {
    let mut guarded = row("queued", "claim", "lost");
    guarded.guard = Some(Box::new(|_ticket, _input, _came_back, _params, _now| None));
    let table = vec![row("queued", "claim", "leased"), guarded];

    assert!(Loom::new(parts(table, &[])).is_ok());
}

/// **`LOOM-construct`.** A row naming an effect no adapter declares is
/// refused, naming the row and the effect; a declared effect is not.
#[test]
fn looms_construct_unknown_effect_is_refused() -> TestResult {
    let mut effectful = row("queued", "claim", "leased");
    effectful.effects = vec!["stamp_lease".to_string(), "page_owner".to_string()];

    assert_eq!(
        reasons(parts(vec![effectful], &["stamp_lease"]))?,
        vec![ConstructionError::UnknownEffect {
            row: 0,
            effect: "page_owner".to_string()
        }]
    );
    Ok(())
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

/// **`LOOM-construct`.** An upstream that is not an http(s) URL is refused.
#[test]
fn looms_construct_invalid_upstream_is_refused() -> TestResult {
    let mut parts = sound();
    parts.upstreams = vec!["ftp://up.example".to_string()];

    assert_eq!(
        reasons(parts)?,
        vec![ConstructionError::InvalidUpstream {
            url: "ftp://up.example".to_string()
        }]
    );
    Ok(())
}

/// **`LOOM-construct`.** The same upstream registered twice is refused, and a
/// trailing slash does not make it a different upstream.
#[test]
fn looms_construct_duplicate_upstream_is_refused() -> TestResult {
    let mut parts = sound();
    parts.upstreams = vec![
        "http://up.example".to_string(),
        "http://up.example/".to_string(),
    ];

    assert_eq!(
        reasons(parts)?,
        vec![ConstructionError::DuplicateUpstream {
            url: "http://up.example".to_string()
        }]
    );
    Ok(())
}

/// **`LOOM-construct`.** An upstream registered on a loom that consumes
/// nothing is refused: there is nothing to poll it for.
#[test]
fn looms_construct_upstream_without_consumes_is_refused() -> TestResult {
    let mut parts = sound();
    parts.manifest.consumes = Vec::new();
    parts.upstreams = vec!["http://up.example".to_string()];

    assert_eq!(
        reasons(parts)?,
        vec![ConstructionError::UpstreamWithoutConsumes {
            upstream: "http://up.example".to_string()
        }]
    );
    Ok(())
}

/// **`LOOM-construct`.** Three faults, in the table, the manifest and the
/// upstreams, are all three reported, in that order: construction does not
/// stop at the first.
#[test]
fn looms_construct_three_faults_are_all_reported_in_order() -> TestResult {
    let mut effectful = row("queued", "claim", "leased");
    effectful.effects = vec!["page_owner".to_string()];
    let mut parts = parts(vec![effectful], &[]);
    parts.manifest.name = "Dev Loom".to_string();
    parts.upstreams = vec!["ftp://up.example".to_string()];

    assert_eq!(
        reasons(parts)?,
        vec![
            ConstructionError::UnknownEffect {
                row: 0,
                effect: "page_owner".to_string()
            },
            ConstructionError::InvalidName {
                name: "Dev Loom".to_string()
            },
            ConstructionError::InvalidUpstream {
                url: "ftp://up.example".to_string()
            },
        ]
    );
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-construct`.** A host may bind a source and
/// record type to any state the loom has, the start or another. A binding
/// to a state the loom does not have is refused when the loom is built,
/// each one reported, and the reason names the source, the type and the
/// state. A binding to a state the loom has is kept, an upstream's address
/// without its trailing slash, and says which types that upstream is asked
/// for.
#[test]
fn looms_entry_binding_to_a_state_the_loom_does_not_have_is_refused() -> TestResult {
    let mut bound = sound();
    bound.states.push("returned".to_string());
    bound.upstreams = vec!["http://runner.test".to_string()];
    bound.bindings = vec![
        Binding::posted("work-item", "queued"),
        Binding::upstream("http://runner.test/", "work-result", "returned"),
        Binding::upstream("http://runner.test", "note", "queued"),
    ];
    let mut unbound = sound();
    unbound.bindings = vec![
        Binding::posted("work-item", "queued"),
        Binding::posted("work-result", "leased"),
        Binding::posted("note", "returned"),
        Binding::upstream("http://runner.test/", "work-result", "candidate"),
        Binding::leaf("work", "worked", "reported"),
    ];

    let not_an_entry =
        |source: Source, record_type: &str, state: &str| ConstructionError::NotAnEntryState {
            source,
            record_type: record_type.to_string(),
            state: state.to_string(),
        };
    let errors = reasons(unbound)?;
    assert_eq!(
        errors,
        vec![
            not_an_entry(Source::Posted, "note", "returned"),
            not_an_entry(
                Source::Upstream("http://runner.test".to_string()),
                "work-result",
                "candidate"
            ),
            not_an_entry(Source::Leaf("work".to_string()), "worked", "reported"),
        ]
    );
    assert_eq!(
        errors[1].to_string(),
        "upstream \"http://runner.test\": \"work-result\" records are bound to \"candidate\", which is not a state the loom has"
    );

    let Ok(loom) = Loom::new(bound) else {
        return Err("bindings to states the loom has did not construct".into());
    };
    assert_eq!(loom.start(), "queued");
    assert_eq!(loom.states(), ["queued", "leased", "returned"]);
    let runner = Source::Upstream("http://runner.test".to_string());
    assert_eq!(loom.bindings()[1].source, runner);
    assert_eq!(
        loom.bound_types(&runner).collect::<Vec<_>>(),
        ["work-result", "note"]
    );
    assert_eq!(
        loom.bound_types(&Source::Posted).collect::<Vec<_>>(),
        ["work-item"]
    );
    assert_eq!(
        loom.defined().entry_state(&runner, "work-result"),
        Some("returned")
    );
    // **`LOOM-start`.** A posted type bound to nothing goes to the start.
    assert_eq!(
        loom.defined().entry_state(&Source::Posted, "note"),
        Some("queued")
    );
    Ok(())
}
