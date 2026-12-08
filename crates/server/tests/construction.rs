//! Construction: every way a loom cannot be built is a distinct reason, and
//! every reason is a construction failure.
//!
//! **`LOOM-construct`.** A loom MUST NOT start when its table, manifest, or
//! effect set is internally inconsistent, and MUST report every inconsistency.

use std::error::Error;

use loom_core::{Guard, LoomManifest, Transition, Trigger};
use loom_server::{
    construct::{ConstructionError, Loom, LoomParts},
    domains::{ci::CI_TABLE, dev::DEV_TABLE},
    engine::RecordSet,
    failure::FailureKind,
};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// A record for tables built in this file. Construction never reads a record,
/// so it carries nothing.
struct Ticket;

/// A row from `from` on `event` to `to`, fired on every pass, with no guard
/// and no effects.
fn row(from: &'static str, event: &'static str, to: &'static str) -> Transition<Ticket> {
    Transition {
        from,
        event,
        guard: None,
        to: Some(to),
        effects: &[],
        trigger: Some(Trigger::Pass),
    }
}

/// The catch-all row: it answers with an error, so it needs no trigger.
fn catch_all<R>() -> Transition<R> {
    Transition {
        from: "*",
        event: "*",
        guard: None,
        to: None,
        effects: &[],
        trigger: None,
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
    LoomParts {
        manifest: manifest("test-loom"),
        table,
        records: RecordSet::new(),
        upstreams: Vec::new(),
        effects: effects.iter().map(|effect| (*effect).to_string()).collect(),
    }
}

/// An owned copy of a table the engine holds in a static: [`LoomParts`] owns
/// its table, and a row cannot be cloned because its guard is a boxed
/// closure, so each copied row's guard calls the original's.
fn owned<R: 'static>(table: &'static [Transition<R>]) -> Vec<Transition<R>> {
    table
        .iter()
        .map(|row| Transition {
            from: row.from,
            event: row.event,
            guard: row
                .guard
                .as_ref()
                .map(|guard| -> Guard<R> { Box::new(move |record, params| guard(record, params)) }),
            to: row.to,
            effects: row.effects,
            trigger: row.trigger.as_ref().map(|trigger| match trigger {
                Trigger::Pass => Trigger::Pass,
                Trigger::When(condition) => Trigger::When(*condition),
                Trigger::Record(record_type) => Trigger::Record(record_type),
            }),
        })
        .collect()
}

/// The reasons `parts` cannot be built, or an error if they can.
fn reasons<R>(parts: LoomParts<R>) -> Result<Vec<ConstructionError>, &'static str> {
    match Loom::new(parts) {
        Ok(_) => Err("the loom was built"),
        Err(errors) => Ok(errors),
    }
}

/// **`LOOM-construct`.** The dev table, with the effect its rows name
/// declared, makes a loom, and the loom hands back the parts it was built
/// from.
#[test]
fn looms_construct_dev_table_constructs() -> TestResult {
    let Ok(loom) = Loom::new(parts(owned(&DEV_TABLE), &["write_item"])) else {
        return Err("the dev table did not construct".into());
    };

    assert_eq!(loom.table().len(), DEV_TABLE.len());
    assert_eq!(loom.manifest().name, "test-loom");
    assert!(loom.records().is_empty());
    assert!(loom.upstreams().is_empty());
    assert_eq!(loom.effects(), ["write_item".to_string()]);
    Ok(())
}

/// **`LOOM-construct`.** The ci table, with the effect its rows name
/// declared, makes a loom.
#[test]
fn looms_construct_ci_table_constructs() {
    assert!(Loom::new(parts(owned(&CI_TABLE), &["write_candidate"])).is_ok());
}

/// **`LOOM-construct`.** Every table fault is reported, in row order, not
/// only the first one found.
#[test]
fn looms_construct_table_faults_are_all_reported_in_row_order() -> TestResult {
    let mut untriggered = row("queued", "claim", "leased");
    untriggered.trigger = None;
    let mut undeclared = row("leased", "start", "running");
    undeclared.effects = &["page_owner"];
    let table = vec![
        row("", "claim", "leased"),
        untriggered,
        row("queued", "claim", "lost"),
        undeclared,
        catch_all(),
    ];

    assert_eq!(
        reasons(parts(table, &[]))?,
        vec![
            ConstructionError::EmptyField {
                row: 0,
                field: "from"
            },
            ConstructionError::MissingTrigger { row: 1 },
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

/// **`LOOM-construct`.** A row with a target and no trigger is a construction
/// failure.
#[test]
fn looms_construct_missing_trigger_is_construction() {
    let error = ConstructionError::MissingTrigger { row: 0 };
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

    let trigger = ConstructionError::MissingTrigger { row: 4 }.to_string();
    assert!(trigger.contains('4'), "{trigger}");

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
