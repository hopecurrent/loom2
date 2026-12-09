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
//! Nothing names a move: a way out is known by where it leaves and where it
//! goes, `testing->admitted`. Each step tries the rows of
//! [`CI_TABLE`] from a candidate's state, in the order written, and takes the
//! first whose guard passes: admission is behind its gate and rejection is
//! taken otherwise.

use std::sync::LazyLock;

use loom_core::{Expr, Stateful, Transition};
use serde::{Deserialize, Serialize};

use crate::construct::{Loom, LoomParts};
use crate::define::Definition;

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
    /// The repository the candidate's commit is in, when its sender says.
    #[serde(default)]
    pub repository: Option<String>,
    /// The branch the candidate's commit is at the head of, when its sender
    /// says.
    #[serde(default)]
    pub branch: Option<String>,
    /// The commit offered, when its sender says.
    #[serde(default)]
    pub head: Option<String>,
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
            repository: None,
            branch: None,
            head: None,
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

/// **`LOOM-construct`.** The ci loom's definition, written by state as its
/// diagram is drawn.
///
/// A `testing` candidate is admitted when its checks are green and rejected
/// otherwise. `admitted` and `rejected` have no way out: a candidate that
/// was rejected comes back as a new record. No row names an effect: what the
/// loom writes is said by `produces`.
#[rustfmt::skip]
pub fn definition() -> Definition {
    Loom::define("ci")
        .gate("merge, type, and lint checks green")
        .entry("queued")
        .state("queued")
            .go("testing")
        .state("testing")
            .when(checks_are_green()).go("admitted")
            .otherwise().go("rejected")
        .consumes("candidate")
        .produces("admission").on_entering("admitted")
        .produces("rejection").on_entering("rejected")
}

/// **`LOOM-walk`.** The CI loom's DFA table: the rows of [`definition`], in
/// the order it writes them, then the catch-all row, so a move named to
/// `walk()` that no row allows is an error.
///
/// A definition that could not be built would give no rows; a test builds
/// this one.
pub static CI_TABLE: LazyLock<Vec<Transition<Candidate>>> = LazyLock::new(|| {
    definition()
        .parts()
        .map(|parts: LoomParts<Candidate>| parts.table)
        .unwrap_or_default()
});

/// The CI transition table as a slice.
pub fn ci_table() -> &'static [Transition<Candidate>] {
    &CI_TABLE
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_core::{WalkResult, WayOut, walk, way_out};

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

    /// **`LOOM-walk`.** A queued candidate is tested into the testing state.
    #[test]
    fn looms_walk_test_moves_queued_to_testing() -> Result<(), String> {
        let table = table()?;
        let candidate = Candidate::new("cand-1");

        let result = walk(&table, &candidate, "queued->testing", &(), 0);

        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "testing".to_string(),
                effects: Vec::new(),
            }
        );
        Ok(())
    }

    /// **`LOOM-guard`.** Admission passes when merge, type, and lint are all
    /// green.
    #[test]
    fn looms_guard_admit_passes_when_all_checks_green() -> Result<(), String> {
        let table = table()?;
        let candidate = testing_candidate("cand-2", true, true, true);

        let result = walk(&table, &candidate, "testing->admitted", &(), 0);

        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "admitted".to_string(),
                effects: Vec::new(),
            }
        );
        Ok(())
    }

    /// **`LOOM-guard`.** Admission errors when the lint check fails.
    #[test]
    fn looms_guard_admit_errors_when_lint_fails() -> Result<(), String> {
        let table = table()?;
        let candidate = testing_candidate("cand-3", true, true, false);

        let result = walk(&table, &candidate, "testing->admitted", &(), 0);

        let reason = match result {
            WalkResult::Error { reason } => reason,
            allowed => format!("expected error, got {allowed:?}"),
        };
        assert!(reason.contains("lint"));
        Ok(())
    }

    /// **`LOOM-walk`.** A testing candidate is rejected into the rejected
    /// state.
    #[test]
    fn looms_walk_reject_moves_testing_to_rejected() -> Result<(), String> {
        let table = table()?;
        let candidate = testing_candidate("cand-4", false, true, true);

        let result = walk(&table, &candidate, "testing->rejected", &(), 0);

        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "rejected".to_string(),
                effects: Vec::new(),
            }
        );
        Ok(())
    }

    /// **`LOOM-walk`.** The catch-all row errors a move with no concrete row.
    #[test]
    fn looms_walk_unknown_move_is_error() -> Result<(), String> {
        let table = table()?;
        let candidate = Candidate::new("cand-5");

        let result = walk(&table, &candidate, "testing->admitted", &(), 0);

        assert!(matches!(result, WalkResult::Error { .. }));
        Ok(())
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
}
