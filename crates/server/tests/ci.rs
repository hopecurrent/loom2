//! The ci loom: its table, read with `way_out()`, and its gate.

use loom_core::{Transition, WayOut, way_out};
use loom_engine::construct::LoomParts;
use loom_server::domains::ci::{Candidate, definition};

/// The ci loom's table.
fn table() -> Result<Vec<Transition<Candidate>>, String> {
    definition()
        .parts()
        .map(|parts: LoomParts<Candidate>| parts.table)
        .map_err(|errors| format!("{errors:?}"))
}

fn testing_candidate(id: &str, merge_ok: bool, type_ok: bool, lint_ok: bool) -> Candidate {
    let mut candidate = Candidate::new(id);
    candidate.state = "testing".to_string();
    candidate.merge_ok = merge_ok;
    candidate.type_ok = type_ok;
    candidate.lint_ok = lint_ok;
    candidate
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
fn looms_ladder_ci_queued_is_tested() -> Result<(), String> {
    let table = table()?;
    assert_eq!(
        way_out(&table, &Candidate::new("cand-6"), None, &(), 0),
        moved("queued", "testing")
    );
    Ok(())
}

/// **`LOOM-ladder`.** A testing candidate is admitted when every check is
/// green, and rejected when any one is not.
#[test]
fn looms_ladder_ci_testing_is_admitted_or_rejected_by_the_gate() -> Result<(), String> {
    let table = table()?;
    assert_eq!(
        way_out(
            &table,
            &testing_candidate("cand-g", true, true, true),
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
                &testing_candidate("cand-7", merge_ok, type_ok, lint_ok),
                None,
                &(),
                0
            ),
            moved("testing", "rejected")
        );
    }
    Ok(())
}

/// **`LOOM-ladder`.** `admitted` and `rejected` have no way out: a rejected
/// candidate is not put back in the queue by this table.
#[test]
fn looms_ladder_ci_admitted_and_rejected_have_no_way_out() -> Result<(), String> {
    let table = table()?;
    for state in ["admitted", "rejected"] {
        let mut candidate = testing_candidate("cand-end", true, true, true);
        candidate.state = state.to_string();

        assert_eq!(
            way_out(&table, &candidate, None, &(), 0),
            WayOut::Stays,
            "state {state}"
        );
    }
    Ok(())
}
