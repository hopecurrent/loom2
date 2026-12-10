//! The ci example, `examples/definitions/ci.json`: its table, read with
//! `way_out()`, and its gate.

mod example;

use std::error::Error;

use loom_core::{Transition, WayOut, way_out};
use loom_engine::construct::LoomParts;
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// The ci example's table.
fn table() -> Result<Vec<Transition<Value>>, Box<dyn Error>> {
    Ok(example::definition("ci")?
        .parts("ci")
        .map(|parts: LoomParts<Value>| parts.table)
        .map_err(|errors| format!("{errors:?}"))?)
}

/// A candidate in `state`, with what its three checks say.
fn candidate_in(state: &str, merge_ok: bool, type_ok: bool, lint_ok: bool) -> Value {
    json!({
        "id": "cand-1",
        "state": state,
        "merge_ok": merge_ok,
        "type_ok": type_ok,
        "lint_ok": lint_ok,
    })
}

/// A move by the way out from `from` to `to`, which names no effect.
fn moved(from: &str, to: &str) -> WayOut {
    WayOut::Open {
        event: format!("{from}->{to}"),
        new_state: to.to_string(),
        effects: Vec::new(),
    }
}

/// **`LOOM-ladder`.** A queued candidate is tested, with nothing naming
/// the move.
#[test]
fn looms_ladder_ci_queued_is_tested() -> TestResult {
    let table = table()?;
    assert_eq!(
        way_out(
            &table,
            &candidate_in("queued", false, false, false),
            None,
            &(),
            0
        ),
        moved("queued", "testing")
    );
    Ok(())
}

/// **`LOOM-ladder`.** A testing candidate is admitted when every check is
/// green, and rejected when any one is not, or says nothing.
#[test]
fn looms_ladder_ci_testing_is_admitted_or_rejected_by_the_gate() -> TestResult {
    let table = table()?;
    assert_eq!(
        way_out(
            &table,
            &candidate_in("testing", true, true, true),
            None,
            &(),
            0
        ),
        moved("testing", "admitted")
    );
    for (merge_ok, type_ok, lint_ok) in [
        (false, true, true),
        (true, false, true),
        (true, true, false),
    ] {
        assert_eq!(
            way_out(
                &table,
                &candidate_in("testing", merge_ok, type_ok, lint_ok),
                None,
                &(),
                0
            ),
            moved("testing", "rejected")
        );
    }
    let says_nothing = json!({ "id": "cand-2", "state": "testing" });
    assert_eq!(
        way_out(&table, &says_nothing, None, &(), 0),
        moved("testing", "rejected")
    );
    Ok(())
}

/// **`LOOM-ladder`.** `admitted` and `rejected` have no way out: a rejected
/// candidate is not put back in the queue by this table.
#[test]
fn looms_ladder_ci_admitted_and_rejected_have_no_way_out() -> TestResult {
    let table = table()?;
    for state in ["admitted", "rejected"] {
        assert_eq!(
            way_out(&table, &candidate_in(state, true, true, true), None, &(), 0),
            WayOut::Stays,
            "state {state}"
        );
    }
    Ok(())
}
