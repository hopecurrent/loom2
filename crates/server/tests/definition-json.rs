//! Definitions are data (decision 0003, plan item 14.7).
//!
//! **`LOOM-construct`.** The dev example, `examples/definitions/dev.json`,
//! is written whole as one JSON document. So are the three looms of the
//! weave the examples were before decision 0019, `dev`, `ci` and `runner`
//! (`tests/woven/`): every guard is an expression. No host knows any of them by
//! name, and nothing of them is written in Rust.

mod example;
mod woven;

use std::error::Error;
use std::time::Duration;

use loom_core::{Times, WayOut, way_out};
use loom_engine::construct::{ConstructionError, LoomParts};
use loom_engine::define::Definition;
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// The looms of the weave, by name.
const WOVEN: [&str; 3] = ["dev", "ci", "runner"];

/// How long a lease lasts in the dev loom of the weave.
const LEASE: Duration = woven::THIRTY_MINUTES;

/// **`LOOM-construct`.** The dev example round-trips through JSON, and its
/// document is the one the definition it reads as writes, to the letter: a
/// definition that produces nothing writes no `produces` (finding 61). Each
/// loom of the weave round-trips too, and is written the same way.
#[test]
fn looms_construct_definitions_are_written_as_the_json_form_writes_them() -> TestResult {
    let dev = example::definition("dev")?;
    assert_eq!(Definition::from_json(&dev.to_json())?, dev);
    assert_eq!(example::json("dev")?, dev.to_json() + "\n");

    for name in WOVEN {
        let document = woven::json(name)?;
        let read = Definition::from_json(&document)?;

        assert_eq!(Definition::from_json(&read.to_json())?, read, "{name}");
        assert_eq!(document, read.to_json() + "\n", "{name}");
    }
    Ok(())
}

/// What a table says of each row, guards aside.
fn rows(parts: &LoomParts<Value>) -> Vec<(&str, &str, &str)> {
    parts
        .table
        .iter()
        .map(|row| (row.from.as_str(), row.event.as_str(), row.to.as_str()))
        .collect()
}

/// **`LOOM-construct`.** The weave's dev loom written to JSON and read
/// back builds the table it builds: the same rows, and the same way
/// out for a record in each state, with its gate passed or not, before and
/// after its lease.
#[test]
fn looms_construct_dev_definition_read_from_json_builds_an_equal_table() -> TestResult {
    let parts = |definition: Definition| -> Result<LoomParts<Value>, String> {
        definition
            .parts("dev")
            .map_err(|errors| format!("{errors:?}"))
    };
    let built = parts(woven::definition("dev")?)?;
    let read = parts(Definition::from_json(&woven::definition("dev")?.to_json())?)?;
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
                let item = json!({
                    "id": "wi-1",
                    "state": state,
                    "red_tests": ["login"],
                    "allowed_paths": [],
                    "green_tests": green,
                    "changed_files": [],
                });
                let at = Times::at(5_000 + waited).entered(5_000);
                let taken: WayOut = way_out(&read.table, &item, &(), at);
                moved += usize::from(matches!(taken, WayOut::Open { .. }));
                assert_eq!(
                    taken,
                    way_out(&built.table, &item, &(), at),
                    "{state} {green:?} {waited}"
                );
            }
        }
    }
    assert!(moved > 0);
    Ok(())
}

/// **`LOOM-construct`.** A dev definition edited by hand into one that
/// cannot be a loom is refused with the `ConstructionError` a Rust one
/// gets: here a way out written after the unconditioned one.
#[test]
fn looms_construct_dev_document_with_a_dead_way_out_is_refused() -> TestResult {
    let document = woven::json("dev")?.replace(
        r#"{ "go": "leased" }"#,
        r#"{ "go": "leased" }, { "after": "1m", "go": "lost" }"#,
    );

    let errors = Definition::from_json(&document)?
        .parts::<Value, ()>("dev")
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
        woven::definition("dev")?
            .state("queued")
            .after(LEASE)
            .go("lost")
            .parts::<Value, ()>("dev")
            .err()
            .unwrap_or_default()
    );
    Ok(())
}
