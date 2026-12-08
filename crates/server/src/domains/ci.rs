//! The CI loom domain: candidates become admissions.
//!
//! The CI loom watches candidates produced by the dev loom. It runs the
//! candidate through the DFA: `queued -> testing -> admitted` when the merge,
//! type, and lint checks are green, or `testing -> rejected` when they are
//! not. Both ends are final: a candidate that was rejected comes back as a
//! new record, not by a row of this table.
//!
//! The loom is written once, by state, in [`definition`]; [`CI_TABLE`] is
//! that definition's table.
//!
//! Nothing names a move. Each pass the loop tries every row of [`CI_TABLE`]
//! from a candidate's state and takes the one whose guard passes. The order
//! of the rows decides nothing: `admit` is behind the admission gate and
//! `reject` is taken otherwise, two guards that cannot both pass.

use std::sync::LazyLock;

use loom_core::{Expr, Stateful, Transition};
use serde::{Deserialize, Serialize};

use crate::construct::{Loom, LoomParts};
use crate::define::{Definition, borrowed};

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
/// are all green. The error names the first check that is not.
pub fn checks_are_green() -> Expr {
    Expr::All(vec![
        Expr::field("merge_ok"),
        Expr::field("type_ok"),
        Expr::field("lint_ok"),
    ])
}

/// **`LOOM-construct`.** The ci loom's definition, one line for each row of
/// its diagram.
///
/// A `testing` candidate is admitted when its checks are green and rejected
/// otherwise. `admitted` and `rejected` have no way out: a candidate that
/// was rejected comes back as a new record.
#[rustfmt::skip]
pub fn definition() -> Definition {
    Loom::define("ci")
        .consumes("candidate")
        .produces("admission").on_entering("admitted")
        .produces("rejection").on_entering("rejected")
        .enters_at("queued")
        .state("queued")
            .go("testing").named("test").effects(&["write_candidate"])
        .state("testing")
            .when(checks_are_green()).go("admitted").named("admit").effects(&["write_candidate"])
            .otherwise().go("rejected").named("reject").effects(&["write_candidate"])
        .into()
}

/// The table [`definition`] yields, held so that [`CI_TABLE`] can borrow its
/// names. A definition that could not be built would give no rows; a test
/// builds this one.
static CI_ROWS: LazyLock<Vec<Transition<Candidate, (), String>>> = LazyLock::new(|| {
    definition()
        .parts()
        .map(|parts: LoomParts<Candidate>| parts.table)
        .unwrap_or_default()
});

/// **`LOOM-walk`.** The CI loom's DFA table: the rows of [`definition`], in
/// the order it writes them, then the catch-all row, so a move named to
/// `walk()` that no row allows is an error.
///
/// Every row is tried on every pass for a candidate in its `from` state, and
/// the guards of rows that share a state never both pass.
pub static CI_TABLE: LazyLock<Vec<Transition<Candidate>>> = LazyLock::new(|| borrowed(&CI_ROWS));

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

    fn moved(event: &str, new_state: &str) -> Step {
        Step::Moved {
            event: event.to_string(),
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
