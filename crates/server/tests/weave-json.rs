//! Weaves are data (decision 0003, plan item 14.7).
//!
//! **`STOE-construct`.** The dev example, `examples/weaves/dev.stoe.json`,
//! is written whole as one JSON document. No host knows it by name, and
//! nothing of it is written in Rust.

mod example;

use std::error::Error;
use std::time::Duration;

use serde_json::{Value, json};
use stoe_core::{Times, WayOut, way_out};
use stoe_engine::construct::{ConstructionError, StoeParts};
use stoe_engine::define::{Weave, minutes};

type TestResult = Result<(), Box<dyn Error>>;

/// How long the dev example waits for its work.
const LEASE: Duration = Duration::from_secs(30 * 60);

/// **`STOE-construct`.** The dev example round-trips through JSON, and its
/// document is the one the weave it reads as writes, to the letter: a
/// weave that produces nothing writes no `produces` (finding 61).
#[test]
fn stoe_construct_weaves_are_written_as_the_json_form_writes_them() -> TestResult {
    let dev = example::weave("dev")?;
    assert_eq!(Weave::from_json(&dev.to_json())?, dev);
    assert_eq!(example::json("dev")?, dev.to_json() + "\n");
    Ok(())
}

/// What a table says of each row, guards aside.
fn rows(parts: &StoeParts<Value>) -> Vec<(&str, &str, &str)> {
    parts
        .table
        .iter()
        .map(|row| (row.from.as_str(), row.event.as_str(), row.to.as_str()))
        .collect()
}

/// **`STOE-construct`.** The dev example written to JSON and read back
/// builds the table it builds: the same rows, and the same way out for a
/// record in each state, before and after the time it waits for its work.
#[test]
fn stoe_construct_dev_weave_read_from_json_builds_an_equal_table() -> TestResult {
    let parts = |weave: Weave| -> Result<StoeParts<Value>, String> {
        weave.parts("dev").map_err(|errors| format!("{errors:?}"))
    };
    let built = parts(example::weave("dev")?)?;
    let read = parts(Weave::from_json(&example::weave("dev")?.to_json())?)?;
    assert_eq!(rows(&read), rows(&built));
    assert_eq!(read.timeouts, built.timeouts);
    let lease = u64::try_from(LEASE.as_millis())?;
    let mut moved = 0;
    for state in [
        "queued",
        "checking",
        "done",
        "failed",
        "abandoned",
        "rejected",
        "nowhere",
    ] {
        for waited in [0, lease - 1, lease] {
            let item = json!({ "id": "wi-1", "state": state });
            let at = Times::at(5_000 + waited).entered(5_000);
            let taken: WayOut = way_out(&read.table, state, &item, &(), at);
            moved += usize::from(matches!(taken, WayOut::Open { .. }));
            assert_eq!(
                taken,
                way_out(&built.table, state, &item, &(), at),
                "{state} {waited}"
            );
        }
    }
    // Not vacuous: a queued item that has waited for its work is abandoned.
    assert_eq!(moved, 1);
    Ok(())
}

/// **`STOE-construct`.** A dev weave edited by hand into one that
/// cannot be a stoe is refused with the `ConstructionError` a Rust one
/// gets: here a way out written after the unconditioned one.
#[test]
fn stoe_construct_dev_document_with_a_dead_way_out_is_refused() -> TestResult {
    let document = example::json("dev")?.replace(
        r#""done": {}"#,
        r#""done": { "move": [{ "go": "failed" }, { "after": "1m", "go": "lost" }] }"#,
    );

    let errors = Weave::from_json(&document)?
        .parts::<Value, ()>("dev")
        .err()
        .unwrap_or_default();

    assert_eq!(
        errors,
        [ConstructionError::DeadWayOut {
            row: 6,
            state: "done".to_string(),
            to: "lost".to_string(),
        }]
    );
    assert_eq!(
        errors,
        example::weave("dev")?
            .state("done")
            .go("failed")
            .after(minutes(1))
            .go("lost")
            .parts::<Value, ()>("dev")
            .err()
            .unwrap_or_default()
    );
    Ok(())
}
