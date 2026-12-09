//! The built-in definitions are data (decision 0003, plan item 14.7).
//!
//! **`LOOM-construct`.** `dev`, `ci` and `runner` are each written whole as
//! one JSON document: every guard is an expression, and what each produced
//! record carries is said in the definition. The documents are checked in
//! under `examples/definitions/`, and each is the built-in definition, to
//! the letter.

use std::error::Error;
use std::path::PathBuf;

use loom_core::{Envelope, Input, Times, WayOut, way_out};
use loom_engine::construct::{Binding, ConstructionError, Loom, LoomParts};
use loom_engine::define::Definition;
use loom_engine::{Arrival, Engine, MemoryStore};
use loom_server::domains::dev::{self, LEASE};
use loom_server::domains::runner;
use loom_server::domains::{BUILT_IN, ci};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// The address of a dev loom, an upstream.
const DEV: &str = "http://dev.test";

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
fn rows(parts: &LoomParts<Value>) -> Vec<(&str, &str, &str, &[String])> {
    parts
        .table
        .iter()
        .map(|row| {
            (
                row.from.as_str(),
                row.event.as_str(),
                row.to.as_str(),
                row.effects.as_slice(),
            )
        })
        .collect()
}

/// **`LOOM-construct`.** The dev definition written to JSON and read back
/// builds the table the built one builds: the same rows, and the same way
/// out for a record in each state, with its gate passed or not, before and
/// after its lease, with no input and with each record that may arrive as
/// one.
#[test]
fn looms_construct_dev_definition_read_from_json_builds_an_equal_table() -> TestResult {
    let parts = |definition: Definition| -> Result<LoomParts<Value>, String> {
        definition.parts().map_err(|errors| format!("{errors:?}"))
    };
    let built = parts(dev::definition(LEASE))?;
    let read = parts(Definition::from_json(&dev::definition(LEASE).to_json())?)?;
    let arriving = |record_type: &str| Envelope {
        input: None,
        id: "in-1".to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: "elsewhere".to_string(),
        produced_at: 1,
        depends_on: Vec::new(),
        record: json!({}),
    };
    let inputs = [
        None,
        Some(arriving("work-result")),
        Some(arriving("admission")),
        Some(arriving("rejection")),
    ];

    assert_eq!(rows(&read), rows(&built));
    assert_eq!(read.manifest.gate, "tests green, allowed paths only");
    assert_eq!(read.timeouts, built.timeouts);
    let lease = u64::try_from(LEASE.as_millis())?;
    let mut moved = 0;
    for state in [
        "queued",
        "leased",
        "ended",
        "returned",
        "candidate",
        "refused",
        "admitted",
        "rejected",
        "done",
    ] {
        for green in [vec![], vec!["login"]] {
            for waited in [0, lease - 1, lease] {
                for input in &inputs {
                    let item = json!({
                        "id": "wi-1",
                        "state": state,
                        "red_tests": ["login"],
                        "allowed_paths": [],
                        "green_tests": green,
                        "changed_files": [],
                    });
                    let at = Times::at(5_000 + waited).entered(5_000);
                    let taken: WayOut =
                        way_out(&read.table, &item, input.as_ref().map(Input::new), &(), at);
                    moved += usize::from(matches!(taken, WayOut::Open { .. }));
                    assert_eq!(
                        taken,
                        way_out(&built.table, &item, input.as_ref().map(Input::new), &(), at),
                        "{state} {green:?} {waited}"
                    );
                }
            }
        }
    }
    assert!(moved > 0);
    Ok(())
}

/// A loom from `parts`, located so that it can be built.
fn located<R>(mut parts: LoomParts<R>) -> Result<Loom<R>, String> {
    parts.manifest.endpoint = "http://loom.test".to_string();
    Loom::new(parts).map_err(|errors| format!("{errors:?}"))
}

/// **`LOOM-effects`.** What the dev loom's `lease` and `candidate` carry is
/// said by its definition, as data, and survives the trip through JSON: a
/// work item claimed produces a lease with what a runner needs, as far as
/// the item says it, and when it runs out, and a work-result that passes the finish gate produces a queued
/// candidate, made of its own fields, with its three checks set.
#[test]
fn looms_effects_dev_definition_read_from_json_carries_lease_and_candidate() -> TestResult {
    let read = Definition::from_json(&checked_in("dev")?)?;
    let parts: LoomParts<Value> = read.parts().map_err(|errors| format!("{errors:?}"))?;
    let mut store = MemoryStore::new();
    store.insert(
        "wi-1",
        json!({
            "id": "wi-1",
            "state": "queued",
            "kind": "fix",
            "red_tests": ["login"],
            "allowed_paths": [],
            "repository": "git@example.test:r.git",
        }),
        0,
    );
    store.insert(
        "wr-1",
        json!({
            "id": "wi-1",
            "state": "returned",
            "red_tests": ["login"],
            "allowed_paths": [],
            "green_tests": ["login"],
            "changed_files": [],
            "repository": "git@example.test:r.git",
            "branch": "work/wi-1",
            "head": "abc1234",
        }),
        0,
    );
    let mut dev = Engine::new(located(parts)?, store);

    let produced = dev.step(&[], &[], 1_000)?.produced;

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
                    "allowed_paths": [],
                    "red_tests": ["login"],
                    "lease_expiry": 1_801_000,
                })
            ),
            (
                "candidate",
                &json!({
                    "id": "wi-1",
                    "repository": "git@example.test:r.git",
                    "branch": "work/wi-1",
                    "head": "abc1234",
                    "state": "queued",
                    "merge_ok": true,
                    "type_ok": true,
                    "lint_ok": true,
                })
            ),
        ]
    );
    Ok(())
}

/// **`LOOM-effects`** / **`LOOM-input`.** The runner definition read from
/// JSON holds what the work command gave as a record of its own, and
/// its `work-result` is made of that record's fields: what the command
/// reported, with the work item's ID and the gate's words as the command
/// said them again. The lease the result names is `ended`, and its data
/// is as it was.
#[test]
fn looms_effects_runner_definition_read_from_json_carries_the_commands_report() -> TestResult {
    let read = Definition::from_json(&checked_in("runner")?)?;
    let mut parts: LoomParts<Value> = read.parts().map_err(|errors| format!("{errors:?}"))?;
    parts.effects = vec![runner::WORK.to_string()];
    parts.bindings = vec![
        Binding::upstream(DEV, "lease", "queued"),
        Binding::leaf(runner::WORK, "worked", "reported"),
        Binding::leaf(runner::WORK, "work-failed", "failed"),
    ];
    let mut runner = Engine::new(located(parts)?, MemoryStore::new());
    let envelope = |id: &str, record_type: &str, depends_on: &[&str], record: Value| Envelope {
        input: None,
        id: id.to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: "elsewhere".to_string(),
        produced_at: 1_000,
        depends_on: depends_on.iter().map(|id| (*id).to_string()).collect(),
        record,
    };
    let lease = json!({ "id": "wi-1", "red_tests": ["login"], "allowed_paths": ["src/"] });

    let leased = runner.step(
        &[Arrival::polled(
            envelope("wi-1::lease::900", "lease", &["wi-1"], lease.clone()),
            DEV,
        )],
        &[],
        1_000,
    )?;
    assert_eq!(leased.produced.len(), 1);
    assert_eq!(leased.produced[0].id, "wi-1::lease::900::work::1000");
    assert_eq!(leased.produced[0].envelope_type, "work");

    let result = envelope(
        "wi-1::lease::900::work::1000::result",
        "worked",
        &["wi-1::lease::900::work::1000"],
        json!({
            "id": "wi-1",
            "red_tests": ["login"],
            "allowed_paths": ["src/"],
            "green_tests": ["login"],
            "branch": "work/wi-1",
            "head": "abc1234",
            "changed_files": ["src/login.rs"],
        }),
    );
    let produced = runner
        .step(&[Arrival::leaf(result, runner::WORK)], &[], 2_000)?
        .produced;

    assert_eq!(produced.len(), 1);
    assert_eq!(produced[0].envelope_type, "work-result");
    assert_eq!(
        produced[0].id,
        "wi-1::lease::900::work::1000::result::work-result::2000"
    );
    // The work-result names the result it is made of, and the lease that
    // result names: the dev loom finds its work item by the lease.
    assert_eq!(
        produced[0].depends_on,
        ["wi-1::lease::900::work::1000::result", "wi-1::lease::900"]
    );
    assert_eq!(
        produced[0].record,
        json!({
            "id": "wi-1",
            "branch": "work/wi-1",
            "head": "abc1234",
            "green_tests": ["login"],
            "changed_files": ["src/login.rs"],
            "red_tests": ["login"],
            "allowed_paths": ["src/"],
        })
    );
    let held = |id: &str| runner.store().get(id).map(|held| held.record().clone());
    let mut replied = lease;
    replied["state"] = json!("ended");
    assert_eq!(held("wi-1::lease::900"), Some(replied));
    assert_eq!(
        held("wi-1::lease::900::work::1000::result").map(|record| record["state"].clone()),
        Some(json!("finished"))
    );
    Ok(())
}

/// **`LOOM-construct`.** A dev definition edited by hand into one that
/// cannot be a loom is refused with the `ConstructionError` a Rust one
/// gets: here a way out written after the unconditioned one.
#[test]
fn looms_construct_dev_document_with_a_dead_way_out_is_refused() -> TestResult {
    let document = checked_in("dev")?.replace(
        r#"{ "otherwise": true, "go": "leased" }"#,
        r#"{ "otherwise": true, "go": "leased" }, { "after": "1m", "go": "lost" }"#,
    );

    let errors = Definition::from_json(&document)?
        .parts::<Value, ()>()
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
            .parts::<Value, ()>()
            .err()
            .unwrap_or_default()
    );
    Ok(())
}
