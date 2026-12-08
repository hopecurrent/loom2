//! The CI loom domain: candidates become admissions.
//!
//! The CI loom watches candidates produced by the dev loom. It runs the
//! candidate through the DFA: `queued -> testing -> admitted` when the merge,
//! type, and lint checks are green, or `testing -> rejected` when they are
//! not. A rejected candidate can return to the queue with `retry`.
//!
//! `decide_ci()` is the pure strategy: it names the moves to try. The engine
//! calls `walk()` with [`CI_TABLE`] to check each move, so the transition
//! rules stay in the table and the strategy stays in the function.

use std::sync::LazyLock;

use loom_core::{Stateful, Transition, Trigger};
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

/// Every check on the candidate passed.
pub fn checks_green(candidate: &Candidate, _now: u64) -> bool {
    candidate.checks_green()
}

/// At least one check on the candidate did not pass.
pub fn checks_red(candidate: &Candidate, now: u64) -> bool {
    !checks_green(candidate, now)
}

/// **`LOOM-walk`.** The CI loom's DFA table. Concrete rows come first and the
/// catch-all row is last, so an unknown move is an error.
pub static CI_TABLE: LazyLock<Vec<Transition<Candidate>>> = LazyLock::new(|| {
    vec![
        Transition {
            from: "queued",
            event: "test",
            guard: None,
            to: Some("testing"),
            effects: &["write_candidate"],
            trigger: Some(Trigger::Pass),
        },
        Transition {
            from: "testing",
            event: "admit",
            guard: Some(Box::new(ci_gate_guard)),
            to: Some("admitted"),
            effects: &["write_candidate"],
            trigger: Some(Trigger::When(checks_green)),
        },
        Transition {
            from: "testing",
            event: "reject",
            guard: None,
            to: Some("rejected"),
            effects: &["write_candidate"],
            trigger: Some(Trigger::When(checks_red)),
        },
        Transition {
            from: "rejected",
            event: "retry",
            guard: None,
            to: Some("queued"),
            effects: &["write_candidate"],
            trigger: Some(Trigger::Pass),
        },
        Transition {
            from: "*",
            event: "*",
            guard: None,
            to: None,
            effects: &[],
            trigger: None,
        },
    ]
});

/// The CI transition table as a slice.
pub fn ci_table() -> &'static [Transition<Candidate>] {
    &CI_TABLE
}

fn event(candidate: &Candidate, kind: &str) -> String {
    format!("{}:{kind}", candidate.id)
}

/// Choose the moves the CI loom should try on the next pass.
///
/// Each returned string names a record and an event as `record_id:kind`.
/// The engine walks each event against [`CI_TABLE`] separately. A queued
/// candidate is tested; a testing candidate is admitted when all checks are
/// green and rejected otherwise; a rejected candidate is retried. `now` is
/// part of the pure strategy signature and is unused until a retry delay is
/// added to the domain.
pub fn decide_ci(candidates: &[Candidate], _now: u64) -> Vec<String> {
    let mut events = Vec::new();

    for candidate in candidates {
        match candidate.state.as_str() {
            "queued" => events.push(event(candidate, "test")),
            "testing" if candidate.checks_green() => events.push(event(candidate, "admit")),
            "testing" => events.push(event(candidate, "reject")),
            "rejected" => events.push(event(candidate, "retry")),
            _ => {}
        }
    }

    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_core::{WalkResult, walk};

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

    /// **`LOOM-walk`.** `decide_ci` starts a queued candidate with `test`.
    #[test]
    fn looms_walk_decide_ci_tests_queued_candidates() {
        let candidate = Candidate::new("cand-6");

        let events = decide_ci(std::slice::from_ref(&candidate), 0);

        assert_eq!(events, vec!["cand-6:test".to_string()]);
    }

    /// **`LOOM-walk`.** `decide_ci` rejects a testing candidate whose checks
    /// are not all green.
    #[test]
    fn looms_walk_decide_ci_rejects_failed_checks() {
        let candidate = testing_candidate("cand-7", true, true, false);

        let events = decide_ci(std::slice::from_ref(&candidate), 0);

        assert_eq!(events, vec!["cand-7:reject".to_string()]);
    }

    fn fired(candidate: &Candidate, now: u64) -> Vec<String> {
        CI_TABLE
            .iter()
            .filter(|row| row.from == candidate.state)
            .filter(|row| {
                row.trigger
                    .as_ref()
                    .is_some_and(|trigger| trigger.holds(candidate, now))
            })
            .map(|row| format!("{}:{}", candidate.id, row.event))
            .collect()
    }

    /// **`LOOM-loop`.** In every state, with the checks green and not, the
    /// rows whose trigger holds are the moves the strategy names.
    #[test]
    fn looms_loop_ci_triggers_name_the_moves_the_strategy_names() {
        for state in ["queued", "testing", "admitted", "rejected"] {
            for green in [true, false] {
                let mut candidate = Candidate::new("cand-t");
                candidate.state = state.to_string();
                candidate.merge_ok = green;
                candidate.type_ok = true;
                candidate.lint_ok = true;

                assert_eq!(
                    fired(&candidate, 0),
                    decide_ci(std::slice::from_ref(&candidate), 0),
                    "state {state}, green {green}"
                );
            }
        }
    }

    /// **`LOOM-loop`.** Every row but the catch-all says what fires it.
    #[test]
    fn looms_loop_ci_rows_say_what_fires_them() {
        for row in CI_TABLE.iter() {
            assert_eq!(row.trigger.is_some(), row.to.is_some(), "row {}", row.event);
        }
    }
}
