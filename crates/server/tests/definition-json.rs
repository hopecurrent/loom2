//! The built-in definitions are data (decision 0003, plan item 14.7).
//!
//! **`LOOM-construct`.** `dev`, `ci` and `runner` are each written whole as
//! one JSON document: every guard is an expression, and what each produced
//! record carries is said in the definition. The documents are checked in
//! under `examples/definitions/`, and each is the built-in definition, to
//! the letter.

use std::error::Error;
use std::path::PathBuf;

use loom_core::{Times, WayOut, way_out};
use loom_engine::{Engine, MemoryStore};
use loom_server::construct::{ConstructionError, Loom, LoomParts};
use loom_server::define::Definition;
use loom_server::domains::dev::{self, LEASE, WorkItem};
use loom_server::domains::runner::{self, LeasedWork};
use loom_server::domains::{BUILT_IN, ci};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// The built-in definition called `name`, as Rust builds it.
fn built(name: &str) -> Definition {
    match name {
        "dev" => dev::definition(LEASE),
        "ci" => ci::definition(),
        _ => runner::definition(runner::PATIENCE),
    }
}

/// The checked-in document of the built-in definition called `name`.
fn checked_in(name: &str) -> std::io::Result<String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/definitions")
        .join(format!("{name}.json"));
    std::fs::read_to_string(path)
}

/// **`LOOM-construct`.** Each built-in definition round-trips through JSON,
/// and the document checked in for it is the one it writes: read, it is the
/// built-in definition, and nothing of the loom is left in Rust.
#[test]
fn looms_construct_built_in_definitions_are_their_checked_in_documents() -> TestResult {
    for name in BUILT_IN {
        let built = built(name);
        let document = checked_in(name)?;

        assert_eq!(Definition::from_json(&built.to_json())?, built, "{name}");
        assert_eq!(Definition::from_json(&document)?, built, "{name}");
        assert_eq!(document, built.to_json() + "\n", "{name}");
    }
    Ok(())
}

/// What a table says of each row, guards aside.
fn rows(parts: &LoomParts<WorkItem>) -> Vec<(&str, &str, Option<&str>, &[String])> {
    parts
        .table
        .iter()
        .map(|row| {
            (
                row.from.as_str(),
                row.event.as_str(),
                row.to.as_deref(),
                row.effects.as_slice(),
            )
        })
        .collect()
}

/// **`LOOM-construct`.** The dev definition written to JSON and read back
/// builds the table the built one builds: the same rows, and the same way
/// out for a work item in each state, with its gate passed or not, before
/// and after its lease.
#[test]
fn looms_construct_dev_definition_read_from_json_builds_an_equal_table() -> TestResult {
    let parts = |definition: Definition| -> Result<LoomParts<WorkItem>, String> {
        definition.parts().map_err(|errors| format!("{errors:?}"))
    };
    let built = parts(dev::definition(LEASE))?;
    let read = parts(Definition::from_json(&dev::definition(LEASE).to_json())?)?;

    assert_eq!(rows(&read), rows(&built));
    assert_eq!(read.manifest.gate, "tests green, allowed paths only");
    assert_eq!(read.timeouts, built.timeouts);
    let lease = u64::try_from(LEASE.as_millis())?;
    for state in [
        "queued",
        "leased",
        "running",
        "lost",
        "returned",
        "candidate",
        "admitted",
        "rejected",
        "done",
    ] {
        for green in [vec![], vec!["login".to_string()]] {
            for waited in [0, lease - 1, lease] {
                let mut item = WorkItem::new("wi-1", "fix", vec!["login".to_string()], Vec::new());
                item.state = state.to_string();
                item.green_tests.clone_from(&green);
                let at = Times::at(5_000 + waited).entered(5_000);
                let taken: WayOut = way_out(&read.table, &item, &(), at);
                assert_eq!(
                    taken,
                    way_out(&built.table, &item, &(), at),
                    "{state} {green:?} {waited}"
                );
            }
        }
    }
    Ok(())
}

/// A loom from `parts`, located so that it can be built.
fn located<R>(mut parts: LoomParts<R>) -> Result<Loom<R>, String> {
    parts.manifest.endpoint = "http://loom.test".to_string();
    Loom::new(parts).map_err(|errors| format!("{errors:?}"))
}

/// **`LOOM-effects`.** What the dev loom's `lease` and `candidate` carry is
/// said by its definition, as data, and survives the trip through JSON: a
/// work item claimed produces a lease with what a runner needs and when it
/// runs out, and one that passes the finish gate produces a queued candidate
/// with its three checks set.
#[test]
fn looms_effects_dev_definition_read_from_json_carries_lease_and_candidate() -> TestResult {
    let read = Definition::from_json(&checked_in("dev")?)?;
    let parts: LoomParts<WorkItem> = read.parts().map_err(|errors| format!("{errors:?}"))?;
    let mut store = MemoryStore::new();
    let mut item = WorkItem::new("wi-1", "fix", vec!["login".to_string()], Vec::new());
    item.repository = Some("git@example.test:r.git".to_string());
    item.branch = Some("work/wi-1".to_string());
    store.insert("wi-1", item.clone(), 0);
    item.state = "returned".to_string();
    item.green_tests = vec!["login".to_string()];
    item.head = Some("abc1234".to_string());
    store.insert("wi-2", item, 0);
    let mut dev = Engine::new(located(parts)?, store);

    let produced = dev.step(&[], 1_000)?.produced;

    let records: Vec<(&str, &Value)> = produced
        .iter()
        .map(|envelope| (envelope.envelope_type.as_str(), &envelope.record))
        .collect();
    assert_eq!(
        records,
        [
            (
                "lease",
                &json!({
                    "id": "wi-1",
                    "repository": "git@example.test:r.git",
                    "base": null,
                    "brief_path": null,
                    "allowed_paths": [],
                    "red_tests": ["login"],
                    "lease_expiry": 61_000,
                })
            ),
            (
                "candidate",
                &json!({
                    "id": "wi-1",
                    "state": "queued",
                    "merge_ok": true,
                    "type_ok": true,
                    "lint_ok": true,
                    "repository": "git@example.test:r.git",
                    "branch": "work/wi-1",
                    "head": "abc1234",
                })
            ),
        ]
    );
    Ok(())
}

/// **`LOOM-effects`.** The runner's `work-result` carries what the work
/// command reported and nothing else: no red test and no allowed path goes
/// back to the loom whose gate they are.
#[test]
fn looms_effects_runner_definition_read_from_json_carries_only_the_report() -> TestResult {
    let read = Definition::from_json(&checked_in("runner")?)?;
    let mut parts: LoomParts<LeasedWork> = read.parts().map_err(|errors| format!("{errors:?}"))?;
    parts.effects = vec![runner::WORK.to_string()];
    let work: LeasedWork = serde_json::from_value(json!({
        "id": "wi-1",
        "state": "reported",
        "red_tests": ["login"],
        "allowed_paths": ["src/"],
        "green_tests": ["login"],
        "branch": "work/wi-1",
        "head": "abc1234",
        "changed_files": ["src/login.rs"],
    }))?;
    let mut store = MemoryStore::new();
    store.insert("wi-1", work, 0);
    let mut runner = Engine::new(located(parts)?, store);

    let produced = runner.step(&[], 1_000)?.produced;

    assert_eq!(produced.len(), 1);
    assert_eq!(produced[0].envelope_type, "work-result");
    assert_eq!(
        produced[0].record,
        json!({
            "branch": "work/wi-1",
            "head": "abc1234",
            "tested_on": null,
            "green_tests": ["login"],
            "changed_files": ["src/login.rs"],
        })
    );
    Ok(())
}

/// **`LOOM-construct`.** A dev definition edited by hand into one that
/// cannot be a loom is refused with the `ConstructionError` a Rust one
/// gets: here a way out written after the unconditioned one.
#[test]
fn looms_construct_dev_document_with_a_dead_way_out_is_refused() -> TestResult {
    let document = checked_in("dev")?.replace(
        r#""queued": [{ "go": "leased" }],"#,
        r#""queued": [{ "go": "leased" }, { "after": "1m", "go": "lost" }],"#,
    );

    let errors = Definition::from_json(&document)?
        .parts::<WorkItem, ()>()
        .err()
        .unwrap_or_default();

    assert_eq!(
        errors,
        [ConstructionError::DeadWayOut {
            state: "queued".to_string(),
            to: "lost".to_string(),
        }]
    );
    assert_eq!(
        errors,
        dev::definition(LEASE)
            .state("queued")
            .after(LEASE)
            .go("lost")
            .parts::<WorkItem, ()>()
            .err()
            .unwrap_or_default()
    );
    Ok(())
}
