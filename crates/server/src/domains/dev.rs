//! The dev loom domain: work items become candidates.
//!
//! A work item is a task with red tests. The loom moves it through
//! `queued -> leased -> running`, with a recovery path for a dead lease,
//! before or after the work starts (`timeout -> lost -> reclaim -> queued`).
//!
//! Nothing names a move. Each pass the loop tries every row of
//! [`DEV_TABLE`] from a work item's state and takes the one whose guard
//! passes, so the table alone says what happens. The order of the rows
//! decides nothing: a leased item times out when its lease has run out and
//! starts while it stands, two guards that cannot both pass.
//!
//! Three states are entered from outside, not by a row: a work item is
//! placed in `returned` when the runner sends it back, and in `admitted` or
//! `rejected` when the ci loom has answered. From there the table carries
//! on: `returned -> candidate` through the finish gate, `admitted -> done`,
//! `rejected -> queued`.

use std::sync::LazyLock;

use loom_core::{Expr, Guard, Op, Stateful, Transition};
use serde::{Deserialize, Serialize};

/// A task with red tests that the dev loom moves toward a candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkItem {
    /// Unique work-item ID.
    pub id: String,
    /// Current DFA state: queued, leased, running, lost, returned,
    /// candidate, admitted, rejected, or done.
    pub state: String,
    /// Work kind, e.g. `fix`, `refactor`, or `test`.
    pub kind: String,
    /// Tests that must go from red to green for the gate to pass.
    pub red_tests: Vec<String>,
    /// Path prefixes the work may modify, e.g. `src/`.
    pub allowed_paths: Vec<String>,
    /// Lease expiry timestamp in Unix milliseconds. Zero when not leased.
    pub fence: u64,
    /// Git branch holding the work, once a worker starts.
    pub branch: Option<String>,
    /// Commit SHA at the head of the work branch.
    pub head: Option<String>,
    /// Base commit the candidate was tested against.
    pub tested_on: Option<String>,
    /// Tests that passed on the worker's run.
    pub green_tests: Vec<String>,
    /// Files the worker changed.
    pub changed_files: Vec<String>,
    /// Why a candidate was rejected, if it was.
    pub failure_reason: Option<String>,
}

impl Stateful for WorkItem {
    fn state(&self) -> &str {
        &self.state
    }

    fn set_state(&mut self, new_state: String) {
        self.state = new_state;
    }
}

impl WorkItem {
    /// Create a queued work item with no lease and no run results yet.
    pub fn new(
        id: impl Into<String>,
        kind: impl Into<String>,
        red_tests: Vec<String>,
        allowed_paths: Vec<String>,
    ) -> Self {
        Self {
            id: id.into(),
            state: "queued".to_string(),
            kind: kind.into(),
            red_tests,
            allowed_paths,
            fence: 0,
            branch: None,
            head: None,
            tested_on: None,
            green_tests: Vec::new(),
            changed_files: Vec::new(),
            failure_reason: None,
        }
    }
}

/// **`LOOM-guard`.** The finish gate: every red test is green and every
/// changed file lies under an allowed path. Returns `None` to pass and an
/// error message otherwise.
pub fn finish_guard(item: &WorkItem, _params: &(), _now: u64) -> Option<String> {
    let still_red: Vec<&str> = item
        .red_tests
        .iter()
        .filter(|test| !item.green_tests.contains(test))
        .map(String::as_str)
        .collect();

    if !still_red.is_empty() {
        return Some(format!("tests still red: {}", still_red.join(", ")));
    }

    let outside: Vec<&str> = item
        .changed_files
        .iter()
        .filter(|file| !item.allowed_paths.iter().any(|path| file.starts_with(path)))
        .map(String::as_str)
        .collect();

    if !outside.is_empty() {
        return Some(format!(
            "changed files outside allowed paths: {}",
            outside.join(", ")
        ));
    }

    None
}

/// **`LOOM-guard`.** The finish gate as an expression: every red test is
/// green and every changed file lies under an allowed path. It gives the same
/// answer as [`finish_guard`], error message included.
pub fn finish_expr() -> Expr {
    Expr::All(vec![
        Expr::subset(
            Expr::field("red_tests"),
            Expr::field("green_tests"),
            "tests still red",
        ),
        Expr::prefixed(
            Expr::field("changed_files"),
            Expr::field("allowed_paths"),
            "changed files outside allowed paths",
        ),
    ])
}

/// The lease has run out, as an expression: `now` is past the `fence`.
pub fn lease_expired_expr() -> Expr {
    Expr::compare(Op::Gt, Expr::Now, Expr::field("fence"))
}

/// The lease still stands, as an expression: `now` has not passed the
/// `fence`. It is the negation of [`lease_expired_expr`], so the two never
/// both pass.
pub fn lease_live_expr() -> Expr {
    Expr::negate(lease_expired_expr())
}

/// **`LOOM-guard`.** The lease still stands, as a guard: it passes while
/// the time it is handed has not passed the work item's fence. It is
/// [`lease_live_expr`], nothing more.
pub fn lease_live() -> Guard<WorkItem> {
    lease_live_expr().into_guard()
}

/// **`LOOM-guard`.** The lease has run out, as a guard: it passes when the
/// time it is handed is past the work item's fence, and errors while the
/// lease still stands. It is [`lease_expired_expr`], nothing more.
pub fn lease_expired() -> Guard<WorkItem> {
    lease_expired_expr().into_guard()
}

/// **`LOOM-walk`.** The dev loom's DFA table.
///
/// Every row is tried on every pass for a work item in its `from` state, and
/// the guards of rows that share a state never both pass: a `leased` item
/// is lost when its lease has run out and starts while it stands. `running`
/// waits: its only way out is the
/// lease running out, until the runner sends the item back and it is placed
/// in `returned`. `candidate` and `done` have no way out. The catch-all row
/// is last, so a move named to `walk()` that no row allows is an error.
pub static DEV_TABLE: LazyLock<Vec<Transition<WorkItem>>> = LazyLock::new(|| {
    vec![
        Transition {
            from: "queued",
            event: "claim",
            guard: None,
            to: Some("leased"),
            effects: &["stamp_lease", "write_item"],
        },
        Transition {
            from: "leased",
            event: "timeout",
            guard: Some(lease_expired()),
            to: Some("lost"),
            effects: &["write_item"],
        },
        Transition {
            from: "leased",
            event: "start",
            guard: Some(lease_live()),
            to: Some("running"),
            effects: &["write_item"],
        },
        Transition {
            from: "running",
            event: "timeout",
            guard: Some(lease_expired()),
            to: Some("lost"),
            effects: &["write_item"],
        },
        Transition {
            from: "lost",
            event: "reclaim",
            guard: None,
            to: Some("queued"),
            effects: &["write_item"],
        },
        Transition {
            from: "returned",
            event: "finish",
            guard: Some(finish_expr().into_guard()),
            to: Some("candidate"),
            effects: &["write_item"],
        },
        Transition {
            from: "admitted",
            event: "accept",
            guard: None,
            to: Some("done"),
            effects: &["write_item"],
        },
        Transition {
            from: "rejected",
            event: "reject",
            guard: None,
            to: Some("queued"),
            effects: &["write_item"],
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

#[cfg(test)]
mod tests {
    use super::*;
    use loom_core::{Step, WalkResult, step, walk};

    /// A work item the runner has sent back, with what its run reported.
    fn returned_item(id: &str, red: &[&str], green: &[&str]) -> WorkItem {
        let mut item = WorkItem::new(
            id,
            "fix",
            red.iter().map(|test| (*test).to_string()).collect(),
            vec!["src/".to_string()],
        );
        item.state = "returned".to_string();
        item.green_tests = green.iter().map(|test| (*test).to_string()).collect();
        item
    }

    /// A work item in `state` whose lease runs out after 1000.
    fn item_in(id: &str, state: &str) -> WorkItem {
        let mut item = WorkItem::new(id, "fix", vec![], vec!["src/".to_string()]);
        item.state = state.to_string();
        item.fence = 1_000;
        item
    }

    fn moved(event: &'static str, new_state: &str) -> Step {
        Step::Moved {
            event,
            new_state: new_state.to_string(),
            effects: vec!["write_item".to_string()],
        }
    }

    /// **`LOOM-walk`.** A queued work item is claimed into the leased state.
    #[test]
    fn looms_walk_claim_moves_queued_to_leased() {
        let item = WorkItem::new("work-1", "fix", vec![], vec!["src/".to_string()]);

        let result = walk(&DEV_TABLE, &item, "claim", &(), 0);

        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "leased".to_string(),
                effects: vec!["stamp_lease".to_string(), "write_item".to_string()],
            }
        );
    }

    /// **`LOOM-guard`.** The finish guard passes when every red test is green
    /// and every changed file is under an allowed path.
    #[test]
    fn looms_guard_finish_passes_when_tests_green_and_paths_allowed() {
        let mut item = returned_item("work-2", &["login", "signup"], &["login", "signup"]);
        item.changed_files = vec!["src/login.rs".to_string(), "src/signup.rs".to_string()];

        let result = walk(&DEV_TABLE, &item, "finish", &(), 0);

        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "candidate".to_string(),
                effects: vec!["write_item".to_string()],
            }
        );
    }

    /// **`LOOM-guard`.** The finish guard errors when a red test is still red.
    #[test]
    fn looms_guard_finish_errors_when_tests_still_red() {
        let mut item = returned_item("work-3", &["login", "signup"], &["login"]);
        item.changed_files = vec!["src/login.rs".to_string()];

        let result = walk(&DEV_TABLE, &item, "finish", &(), 0);

        let reason = match result {
            WalkResult::Error { reason } => reason,
            allowed => format!("expected error, got {allowed:?}"),
        };
        assert!(reason.contains("signup"));
    }

    /// **`LOOM-guard`.** The finish guard errors when a changed file lies
    /// outside the allowed paths.
    #[test]
    fn looms_guard_finish_errors_when_files_outside_allowed_paths() {
        let mut item = returned_item("work-7", &["login"], &["login"]);
        item.changed_files = vec!["src/login.rs".to_string(), "docs/README.md".to_string()];

        let result = walk(&DEV_TABLE, &item, "finish", &(), 0);

        let reason = match result {
            WalkResult::Error { reason } => reason,
            allowed => format!("expected error, got {allowed:?}"),
        };
        assert!(reason.contains("outside allowed paths"));
        assert!(reason.contains("docs/README.md"));
    }

    /// **`LOOM-walk`.** The work is finished from `returned`, not from
    /// `running`: a running item named `finish` has no row.
    #[test]
    fn looms_walk_finish_is_not_a_move_from_running() {
        let item = item_in("work-r", "running");

        let result = walk(&DEV_TABLE, &item, "finish", &(), 0);

        assert!(matches!(result, WalkResult::Error { .. }), "{result:?}");
    }

    /// **`LOOM-loop`.** A queued work item is claimed, with nothing naming
    /// the move, and the claim stamps the lease before it writes.
    #[test]
    fn looms_loop_dev_queued_is_claimed() {
        assert_eq!(
            step(&DEV_TABLE, &item_in("work-q", "queued"), &(), 0),
            Step::Moved {
                event: "claim",
                new_state: "leased".to_string(),
                effects: vec!["stamp_lease".to_string(), "write_item".to_string()],
            }
        );
    }

    /// **`LOOM-loop`.** A leased item starts while its lease stands, and is
    /// lost once it has run out: the two guards never both pass.
    #[test]
    fn looms_loop_dev_leased_starts_or_times_out_by_its_lease() {
        let item = item_in("work-4", "leased");

        assert_eq!(
            step(&DEV_TABLE, &item, &(), 1_000),
            moved("start", "running")
        );
        assert_eq!(
            step(&DEV_TABLE, &item, &(), 1_001),
            moved("timeout", "lost")
        );
    }

    /// **`LOOM-loop`.** A running item waits while its lease stands and is
    /// lost once it has run out; a lost item is reclaimed into the queue. A
    /// worker that dies mid-run strands nothing.
    #[test]
    fn looms_loop_dev_running_past_its_lease_is_lost_then_queued() {
        let mut item = item_in("work-late", "running");

        assert_eq!(step(&DEV_TABLE, &item, &(), 1_000), Step::Stays);
        assert_eq!(
            step(&DEV_TABLE, &item, &(), 1_001),
            moved("timeout", "lost")
        );

        item.state = "lost".to_string();
        assert_eq!(
            step(&DEV_TABLE, &item, &(), 1_001),
            moved("reclaim", "queued")
        );
    }

    /// **`LOOM-loop`.** The states a work item is placed in from outside
    /// carry on by the table: admitted is accepted into done, rejected goes
    /// back to the queue.
    #[test]
    fn looms_loop_dev_admitted_is_done_and_rejected_is_queued() {
        assert_eq!(
            step(&DEV_TABLE, &item_in("work-8", "admitted"), &(), 0),
            moved("accept", "done")
        );
        assert_eq!(
            step(&DEV_TABLE, &item_in("work-9", "rejected"), &(), 0),
            moved("reject", "queued")
        );
    }

    /// **`LOOM-loop`.** `candidate` and `done` have no way out, before or
    /// after the lease has run out.
    #[test]
    fn looms_loop_dev_candidate_and_done_have_no_way_out() {
        for state in ["candidate", "done"] {
            for now in [0, u64::MAX] {
                assert_eq!(
                    step(&DEV_TABLE, &item_in("work-end", state), &(), now),
                    Step::Stays,
                    "state {state} at {now}"
                );
            }
        }
    }

    /// **`LOOM-loop`.** The table is ambiguous for no work item: in every
    /// state, before and after the lease runs out, with the finish gate
    /// passing and not, at most one row is open.
    #[test]
    fn looms_loop_dev_table_is_never_ambiguous() {
        let states = [
            "queued",
            "leased",
            "running",
            "lost",
            "returned",
            "candidate",
            "admitted",
            "rejected",
            "done",
        ];
        for state in states {
            for now in [0, 1_000, 1_001, u64::MAX] {
                for green in [&["login"][..], &[]] {
                    let mut item = returned_item("work-any", &["login"], green);
                    item.state = state.to_string();
                    item.fence = 1_000;

                    assert_eq!(
                        step(&DEV_TABLE, &item, &(), now).ambiguity(),
                        None,
                        "state {state} at {now}"
                    );
                }
            }
        }
    }

    /// The work items of every finish-guard test in this file, then the
    /// cases between them: nothing to check, several offenders, both faults.
    fn finish_cases() -> Vec<WorkItem> {
        let mut green_and_allowed =
            returned_item("work-2", &["login", "signup"], &["login", "signup"]);
        green_and_allowed.changed_files =
            vec!["src/login.rs".to_string(), "src/signup.rs".to_string()];

        let mut still_red = returned_item("work-3", &["login", "signup"], &["login"]);
        still_red.changed_files = vec!["src/login.rs".to_string()];

        let mut outside = returned_item("work-7", &["login"], &["login"]);
        outside.changed_files = vec!["src/login.rs".to_string(), "docs/README.md".to_string()];

        let nothing = returned_item("work-a", &[], &[]);

        let mut all_red = returned_item("work-b", &["login", "signup"], &["other"]);
        all_red.changed_files = vec!["docs/README.md".to_string()];

        let mut several_outside = returned_item("work-c", &[], &["login"]);
        several_outside.changed_files = vec![
            "docs/README.md".to_string(),
            "src/lib.rs".to_string(),
            "Cargo.toml".to_string(),
        ];

        let mut no_paths = returned_item("work-d", &["login"], &["login"]);
        no_paths.allowed_paths = Vec::new();
        no_paths.changed_files = vec!["src/login.rs".to_string()];

        vec![
            green_and_allowed,
            still_red,
            outside,
            nothing,
            all_red,
            several_outside,
            no_paths,
        ]
    }

    /// **`LOOM-guard`.** The finish gate as an expression gives the answer the
    /// function gives on every finish-guard case: the same pass, and the same
    /// error message naming the red tests and the files outside.
    #[test]
    fn looms_guard_finish_expr_answers_as_the_function_does() {
        let guard: loom_core::Guard<WorkItem> = finish_expr().into_guard();
        let mut errors = 0;

        for item in finish_cases() {
            let expected = finish_guard(&item, &(), 0);
            errors += usize::from(expected.is_some());

            assert_eq!(guard(&item, &(), 0), expected, "item {}", item.id);
        }
        assert_eq!(errors, 5);
    }

    /// **`LOOM-guard`.** The finish gate's error names every red test, and
    /// every file outside the allowed paths.
    #[test]
    fn looms_guard_finish_expr_names_what_failed() {
        let guard: loom_core::Guard<WorkItem> = finish_expr().into_guard();
        let cases = finish_cases();
        let reasons: Vec<Option<String>> = cases.iter().map(|item| guard(item, &(), 0)).collect();

        assert_eq!(
            reasons,
            vec![
                None,
                Some("tests still red: signup".to_string()),
                Some("changed files outside allowed paths: docs/README.md".to_string()),
                None,
                Some("tests still red: login, signup".to_string()),
                Some("changed files outside allowed paths: docs/README.md, Cargo.toml".to_string()),
                Some("changed files outside allowed paths: src/login.rs".to_string()),
            ]
        );
    }

    /// **`LOOM-guard`.** The lease guards follow the fence: one passes
    /// exactly when the time it is handed is past it, the other exactly when
    /// it is not, so the two never both pass.
    #[test]
    fn looms_guard_lease_guards_follow_the_fence() {
        let guard = lease_expired();
        let live = lease_live();

        for fence in [0, 100, u64::MAX] {
            for now in [0, 99, 100, 101, u64::MAX] {
                let mut item = WorkItem::new("work-l", "fix", vec![], vec![]);
                item.fence = fence;

                assert_eq!(
                    guard(&item, &(), now).is_none(),
                    now > fence,
                    "{now} > {fence}"
                );
                assert_eq!(
                    live(&item, &(), now).is_none(),
                    now <= fence,
                    "{now} <= {fence}"
                );
            }
        }
    }
}
