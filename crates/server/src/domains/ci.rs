//! The CI loom domain: candidates become admissions.
//!
//! The CI loom watches candidates produced by the dev loom. It runs the
//! candidate through the DFA: `queued -> testing -> admitted` when the merge,
//! type, and lint checks are green, or `testing -> rejected` when they are
//! not. Both ends are final: a candidate that was rejected comes back as a
//! new record, not by a row of this table.
//!
//! Nothing names a move. Each pass the loop tries every row of [`CI_TABLE`]
//! from a candidate's state and takes the one whose guard passes. The order
//! of the rows decides nothing: `admit` is behind the admission gate and
//! `reject` behind its negation, two guards that cannot both pass.

use std::sync::LazyLock;

use loom_core::{Guard, Stateful, Transition, not};
use serde::{Deserialize, Serialize};

/// A dev-loom candidate offered to CI for admission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    /// Unique candidate ID.
    pub id: String,
    /// Current DFA state: queued, testing, admitted, or rejected.
    pub state: String,
    /// Whether the merge check passed.
    pub merge_ok: bool,
    /// Whether the type check passed.
    pub type_ok: bool,
    /// Whether the lint check passed.
    pub lint_ok: bool,
}

impl Stateful for Candidate {
    fn state(&self) -> &str {
        &self.state
    }

    fn set_state(&mut self, new_state: String) {
        self.state = new_state;
    }
}

impl Candidate {
    /// Create a queued candidate whose checks have not passed yet.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            state: "queued".to_string(),
            merge_ok: false,
            type_ok: false,
            lint_ok: false,
        }
    }

    /// Return `true` only when the merge, type, and lint checks all pass.
    pub fn checks_green(&self) -> bool {
        self.merge_ok && self.type_ok && self.lint_ok
    }
}

/// **`LOOM-guard`.** The admission gate: the merge, type, and lint checks
/// must all be green. Returns `None` to pass and an error message otherwise.
pub fn ci_gate_guard(candidate: &Candidate, _params: &(), _now: u64) -> Option<String> {
    if !candidate.merge_ok {
        return Some("merge check failed".to_string());
    }
    if !candidate.type_ok {
        return Some("type check failed".to_string());
    }
    if !candidate.lint_ok {
        return Some("lint check failed".to_string());
    }
    None
}

/// **`LOOM-guard`.** At least one check is not green: the negation of
/// [`ci_gate_guard`], so the two never both pass.
pub fn checks_red() -> Guard<Candidate> {
    not(Box::new(ci_gate_guard))
}

/// **`LOOM-walk`.** The CI loom's DFA table.
///
/// Every row is tried on every pass for a candidate in its `from` state, and
/// the guards of rows that share a state never both pass: `admit` is behind
/// the gate and `reject` behind its negation. `admitted` and `rejected` have no way out. The
/// catch-all row is last, so a move named to `walk()` that no row allows is
/// an error.
pub static CI_TABLE: LazyLock<Vec<Transition<Candidate>>> = LazyLock::new(|| {
    vec![
        Transition {
            from: "queued",
            event: "test",
            guard: None,
            to: Some("testing"),
            effects: &["write_candidate"],
        },
        Transition {
            from: "testing",
            event: "admit",
            guard: Some(Box::new(ci_gate_guard)),
            to: Some("admitted"),
            effects: &["write_candidate"],
        },
        Transition {
            from: "testing",
            event: "reject",
            guard: Some(checks_red()),
            to: Some("rejected"),
            effects: &["write_candidate"],
        },
        Transition {
            from: "*",
            event: "*",
            guard: None,
            to: None,
            effects: &[],
        },
    ]
});

/// The CI transition table as a slice.
pub fn ci_table() -> &'static [Transition<Candidate>] {
    &CI_TABLE
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_core::{Step, WalkResult, step, walk};

    fn testing_candidate(id: &str, merge_ok: bool, type_ok: bool, lint_ok: bool) -> Candidate {
        let mut candidate = Candidate::new(id);
        candidate.state = "testing".to_string();
        candidate.merge_ok = merge_ok;
        candidate.type_ok = type_ok;
        candidate.lint_ok = lint_ok;
        candidate
    }

    /// **`LOOM-walk`.** A queued candidate is tested into the testing state.
    #[test]
    fn looms_walk_test_moves_queued_to_testing() {
        let candidate = Candidate::new("cand-1");

        let result = walk(&CI_TABLE, &candidate, "test", &(), 0);

        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "testing".to_string(),
                effects: vec!["write_candidate".to_string()],
            }
        );
    }

    /// **`LOOM-guard`.** Admission passes when merge, type, and lint are all
    /// green.
    #[test]
    fn looms_guard_admit_passes_when_all_checks_green() {
        let candidate = testing_candidate("cand-2", true, true, true);

        let result = walk(&CI_TABLE, &candidate, "admit", &(), 0);

        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "admitted".to_string(),
                effects: vec!["write_candidate".to_string()],
            }
        );
    }

    /// **`LOOM-guard`.** Admission errors when the lint check fails.
    #[test]
    fn looms_guard_admit_errors_when_lint_fails() {
        let candidate = testing_candidate("cand-3", true, true, false);

        let result = walk(&CI_TABLE, &candidate, "admit", &(), 0);

        let reason = match result {
            WalkResult::Error { reason } => reason,
            allowed => format!("expected error, got {allowed:?}"),
        };
        assert!(reason.contains("lint"));
    }

    /// **`LOOM-walk`.** A testing candidate is rejected into the rejected
    /// state.
    #[test]
    fn looms_walk_reject_moves_testing_to_rejected() {
        let candidate = testing_candidate("cand-4", false, true, true);

        let result = walk(&CI_TABLE, &candidate, "reject", &(), 0);

        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "rejected".to_string(),
                effects: vec!["write_candidate".to_string()],
            }
        );
    }

    /// **`LOOM-walk`.** The catch-all row errors a move with no concrete row.
    #[test]
    fn looms_walk_unknown_move_is_error() {
        let candidate = Candidate::new("cand-5");

        let result = walk(&CI_TABLE, &candidate, "admit", &(), 0);

        assert!(matches!(result, WalkResult::Error { .. }));
    }

    fn moved(event: &'static str, new_state: &str) -> Step {
        Step::Moved {
            event,
            new_state: new_state.to_string(),
            effects: vec!["write_candidate".to_string()],
        }
    }

    /// **`LOOM-loop`.** A queued candidate is tested, with nothing naming
    /// the move.
    #[test]
    fn looms_loop_ci_queued_is_tested() {
        assert_eq!(
            step(&CI_TABLE, &Candidate::new("cand-6"), &(), 0),
            moved("test", "testing")
        );
    }

    /// **`LOOM-loop`.** A testing candidate is admitted when every check is
    /// green, and rejected when any one is not: the two guards never both
    /// pass, so the table is ambiguous for no candidate.
    #[test]
    fn looms_loop_ci_testing_is_admitted_or_rejected_by_the_gate() {
        assert_eq!(
            step(
                &CI_TABLE,
                &testing_candidate("cand-g", true, true, true),
                &(),
                0
            ),
            moved("admit", "admitted")
        );
        for (merge_ok, type_ok, lint_ok) in [
            (false, true, true),
            (true, false, true),
            (true, true, false),
        ] {
            assert_eq!(
                step(
                    &CI_TABLE,
                    &testing_candidate("cand-7", merge_ok, type_ok, lint_ok),
                    &(),
                    0
                ),
                moved("reject", "rejected")
            );
        }
    }

    /// **`LOOM-loop`.** `admitted` and `rejected` have no way out: a rejected
    /// candidate is not put back in the queue by this table.
    #[test]
    fn looms_loop_ci_admitted_and_rejected_have_no_way_out() {
        for state in ["admitted", "rejected"] {
            let mut candidate = testing_candidate("cand-end", true, true, true);
            candidate.state = state.to_string();

            assert_eq!(
                step(&CI_TABLE, &candidate, &(), 0),
                Step::Stays,
                "state {state}"
            );
        }
    }
}
