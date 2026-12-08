//! The dev loom domain: work items become candidates.
//!
//! A work item is a task with red tests. The loom moves it through
//! `queued -> leased -> running -> candidate`, with recovery paths for a
//! dead lease, before or after the work starts
//! (`timeout -> lost -> reclaim -> queued`), and a rejected
//! candidate (`reject -> queued`).
//!
//! `decide_dev()` is the pure strategy: it names the moves to try. The
//! engine calls `walk()` with [`DEV_TABLE`] to check each move, so the
//! transition rules stay in the table and the strategy stays in the
//! function.

use std::sync::LazyLock;

use loom_core::{Expr, Op, Stateful, Transition, Trigger};
use serde::{Deserialize, Serialize};

/// A task with red tests that the dev loom moves toward a candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkItem {
    /// Unique work-item ID.
    pub id: String,
    /// Current DFA state: queued, leased, running, candidate, done, or lost.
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
/// `fence`.
pub fn lease_live_expr() -> Expr {
    Expr::negate(lease_expired_expr())
}

static LEASE_EXPIRED: LazyLock<Expr> = LazyLock::new(lease_expired_expr);
static LEASE_LIVE: LazyLock<Expr> = LazyLock::new(lease_live_expr);

/// The lease has run out: `now` is past the work item's fence.
///
/// A condition is a plain function, so this one evaluates
/// [`lease_expired_expr`].
pub fn lease_expired(item: &WorkItem, now: u64) -> bool {
    LEASE_EXPIRED.holds(item, now)
}

/// The lease still stands: `now` has not passed the work item's fence.
///
/// A condition is a plain function, so this one evaluates
/// [`lease_live_expr`].
pub fn lease_live(item: &WorkItem, now: u64) -> bool {
    LEASE_LIVE.holds(item, now)
}

/// **`LOOM-walk`.** The dev loom's DFA table. Concrete rows come first and
/// the catch-all row is last, so an unknown move is an error.
pub static DEV_TABLE: LazyLock<Vec<Transition<WorkItem>>> = LazyLock::new(|| {
    vec![
        Transition {
            from: "queued",
            event: "claim",
            guard: None,
            to: Some("leased"),
            effects: &["write_item"],
            trigger: Some(Trigger::Pass),
        },
        Transition {
            from: "leased",
            event: "start",
            guard: None,
            to: Some("running"),
            effects: &["write_item"],
            trigger: Some(Trigger::When(lease_live)),
        },
        Transition {
            from: "running",
            event: "finish",
            guard: Some(finish_expr().into_guard()),
            to: Some("candidate"),
            effects: &["write_item"],
            trigger: Some(Trigger::Record("work-result")),
        },
        Transition {
            from: "candidate",
            event: "accept",
            guard: None,
            to: Some("done"),
            effects: &["write_item"],
            trigger: Some(Trigger::Record("admission")),
        },
        Transition {
            from: "candidate",
            event: "reject",
            guard: None,
            to: Some("queued"),
            effects: &["write_item"],
            trigger: Some(Trigger::Record("rejection")),
        },
        Transition {
            from: "leased",
            event: "timeout",
            guard: None,
            to: Some("lost"),
            effects: &["write_item"],
            trigger: Some(Trigger::When(lease_expired)),
        },
        Transition {
            from: "running",
            event: "timeout",
            guard: None,
            to: Some("lost"),
            effects: &["write_item"],
            trigger: Some(Trigger::When(lease_expired)),
        },
        Transition {
            from: "lost",
            event: "reclaim",
            guard: None,
            to: Some("queued"),
            effects: &["write_item"],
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

fn event(item: &WorkItem, kind: &str) -> String {
    format!("{}:{kind}", item.id)
}

/// Choose the moves the dev loom should try on the next pass.
///
/// Each returned string names a record and an event as `record_id:kind`.
/// The engine walks each event against [`DEV_TABLE`] separately. `finish`,
/// `accept`, and `reject` are external reports, so this function never
/// emits them. A leased or running item whose fence has passed times out; a lost item
/// is reclaimed; a queued item is claimed.
pub fn decide_dev(items: &[WorkItem], now: u64) -> Vec<String> {
    let mut events = Vec::new();

    for item in items {
        match item.state.as_str() {
            "queued" => events.push(event(item, "claim")),
            "leased" if now > item.fence => events.push(event(item, "timeout")),
            "leased" => events.push(event(item, "start")),
            "running" if now > item.fence => events.push(event(item, "timeout")),
            "lost" => events.push(event(item, "reclaim")),
            _ => {}
        }
    }

    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_core::{WalkResult, walk};

    fn running_item(id: &str, red: &[&str], green: &[&str]) -> WorkItem {
        let mut item = WorkItem::new(
            id,
            "fix",
            red.iter().map(|test| (*test).to_string()).collect(),
            vec!["src/".to_string()],
        );
        item.state = "running".to_string();
        item.green_tests = green.iter().map(|test| (*test).to_string()).collect();
        item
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
                effects: vec!["write_item".to_string()],
            }
        );
    }

    /// **`LOOM-guard`.** The finish guard passes when every red test is green
    /// and every changed file is under an allowed path.
    #[test]
    fn looms_guard_finish_passes_when_tests_green_and_paths_allowed() {
        let mut item = running_item("work-2", &["login", "signup"], &["login", "signup"]);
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
        let mut item = running_item("work-3", &["login", "signup"], &["login"]);
        item.changed_files = vec!["src/login.rs".to_string()];

        let result = walk(&DEV_TABLE, &item, "finish", &(), 0);

        let reason = match result {
            WalkResult::Error { reason } => reason,
            allowed => format!("expected error, got {allowed:?}"),
        };
        assert!(reason.contains("signup"));
    }

    /// **`LOOM-walk`.** A leased item whose fence has passed times out and
    /// moves to lost.
    #[test]
    fn looms_walk_timeout_moves_leased_to_lost_when_fence_expired() {
        let mut item = WorkItem::new("work-4", "fix", vec![], vec!["src/".to_string()]);
        item.state = "leased".to_string();
        item.fence = 1_000;

        let events = decide_dev(std::slice::from_ref(&item), 1_001);
        assert_eq!(events, vec!["work-4:timeout".to_string()]);

        let result = walk(&DEV_TABLE, &item, "timeout", &(), 0);
        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "lost".to_string(),
                effects: vec!["write_item".to_string()],
            }
        );
    }

    /// **`LOOM-walk`.** A lost item is reclaimed into the queued state.
    #[test]
    fn looms_walk_reclaim_moves_lost_to_queued() {
        let mut item = WorkItem::new("work-5", "fix", vec![], vec!["src/".to_string()]);
        item.state = "lost".to_string();

        let events = decide_dev(std::slice::from_ref(&item), 0);
        assert_eq!(events, vec!["work-5:reclaim".to_string()]);

        let result = walk(&DEV_TABLE, &item, "reclaim", &(), 0);
        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "queued".to_string(),
                effects: vec!["write_item".to_string()],
            }
        );
    }

    /// **`LOOM-walk`.** A leased item whose fence has not passed starts into
    /// the running state.
    #[test]
    fn looms_walk_start_moves_leased_to_running() {
        let mut item = WorkItem::new("work-6", "fix", vec![], vec!["src/".to_string()]);
        item.state = "leased".to_string();
        item.fence = 1_000;

        let events = decide_dev(std::slice::from_ref(&item), 999);
        assert_eq!(events, vec!["work-6:start".to_string()]);

        let result = walk(&DEV_TABLE, &item, "start", &(), 0);
        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "running".to_string(),
                effects: vec!["write_item".to_string()],
            }
        );
    }

    /// **`LOOM-guard`.** The finish guard errors when a changed file lies
    /// outside the allowed paths.
    #[test]
    fn looms_guard_finish_errors_when_files_outside_allowed_paths() {
        let mut item = running_item("work-7", &["login"], &["login"]);
        item.changed_files = vec!["src/login.rs".to_string(), "docs/README.md".to_string()];

        let result = walk(&DEV_TABLE, &item, "finish", &(), 0);

        let reason = match result {
            WalkResult::Error { reason } => reason,
            allowed => format!("expected error, got {allowed:?}"),
        };
        assert!(reason.contains("outside allowed paths"));
        assert!(reason.contains("docs/README.md"));
    }

    /// **`LOOM-walk`.** An external accept moves a candidate into the done
    /// state.
    #[test]
    fn looms_walk_accept_moves_candidate_to_done() {
        let mut item = WorkItem::new("work-8", "fix", vec![], vec!["src/".to_string()]);
        item.state = "candidate".to_string();

        // `accept` is an external report, so the strategy never emits it.
        assert!(decide_dev(std::slice::from_ref(&item), 0).is_empty());

        let result = walk(&DEV_TABLE, &item, "accept", &(), 0);
        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "done".to_string(),
                effects: vec!["write_item".to_string()],
            }
        );
    }

    /// **`LOOM-walk`.** An external reject moves a candidate back into the
    /// queued state.
    #[test]
    fn looms_walk_reject_moves_candidate_to_queued() {
        let mut item = WorkItem::new("work-9", "fix", vec![], vec!["src/".to_string()]);
        item.state = "candidate".to_string();
        item.failure_reason = Some("review rejected".to_string());

        // `reject` is an external report, so the strategy never emits it.
        assert!(decide_dev(std::slice::from_ref(&item), 0).is_empty());

        let result = walk(&DEV_TABLE, &item, "reject", &(), 0);
        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "queued".to_string(),
                effects: vec!["write_item".to_string()],
            }
        );
    }

    /// The work items of every finish-guard test in this file, then the
    /// cases between them: nothing to check, several offenders, both faults.
    fn finish_cases() -> Vec<WorkItem> {
        let mut green_and_allowed =
            running_item("work-2", &["login", "signup"], &["login", "signup"]);
        green_and_allowed.changed_files =
            vec!["src/login.rs".to_string(), "src/signup.rs".to_string()];

        let mut still_red = running_item("work-3", &["login", "signup"], &["login"]);
        still_red.changed_files = vec!["src/login.rs".to_string()];

        let mut outside = running_item("work-7", &["login"], &["login"]);
        outside.changed_files = vec!["src/login.rs".to_string(), "docs/README.md".to_string()];

        let nothing = running_item("work-a", &[], &[]);

        let mut all_red = running_item("work-b", &["login", "signup"], &["other"]);
        all_red.changed_files = vec!["docs/README.md".to_string()];

        let mut several_outside = running_item("work-c", &[], &["login"]);
        several_outside.changed_files = vec![
            "docs/README.md".to_string(),
            "src/lib.rs".to_string(),
            "Cargo.toml".to_string(),
        ];

        let mut no_paths = running_item("work-d", &["login"], &["login"]);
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

    /// **`LOOM-loop`.** The lease conditions, written as expressions, hold
    /// exactly when `now` has and has not passed the fence.
    #[test]
    fn looms_loop_lease_conditions_follow_the_fence() {
        for fence in [0, 100, u64::MAX] {
            for now in [0, 99, 100, 101, u64::MAX] {
                let mut item = WorkItem::new("work-l", "fix", vec![], vec![]);
                item.fence = fence;

                assert_eq!(lease_expired(&item, now), now > fence, "{now} > {fence}");
                assert_eq!(lease_live(&item, now), now <= fence, "{now} <= {fence}");
            }
        }
    }

    fn fired(item: &WorkItem, now: u64) -> Vec<String> {
        DEV_TABLE
            .iter()
            .filter(|row| row.from == item.state)
            .filter(|row| {
                row.trigger
                    .as_ref()
                    .is_some_and(|trigger| trigger.holds(item, now))
            })
            .map(|row| format!("{}:{}", item.id, row.event))
            .collect()
    }

    /// **`LOOM-loop`.** In every state, before and after the lease runs out,
    /// the rows whose trigger holds are the moves the strategy names.
    #[test]
    fn looms_loop_dev_triggers_name_the_moves_the_strategy_names() {
        for state in ["queued", "leased", "running", "candidate", "done", "lost"] {
            for now in [50, 100, 101] {
                let mut item = WorkItem::new("work-t", "fix", vec![], vec![]);
                item.state = state.to_string();
                item.fence = 100;

                assert_eq!(
                    fired(&item, now),
                    decide_dev(std::slice::from_ref(&item), now),
                    "state {state} at {now}"
                );
            }
        }
    }

    /// **`LOOM-loop`.** `finish`, `accept` and `reject` are fired by a record
    /// arriving, and every row but the catch-all says what fires it.
    #[test]
    fn looms_loop_dev_rows_say_what_fires_them() {
        let by_record: Vec<(&str, &str)> = DEV_TABLE
            .iter()
            .filter_map(|row| {
                let record_type = row.trigger.as_ref()?.record_type()?;
                Some((row.event, record_type))
            })
            .collect();

        assert_eq!(
            by_record,
            vec![
                ("finish", "work-result"),
                ("accept", "admission"),
                ("reject", "rejection"),
            ]
        );
        for row in DEV_TABLE.iter() {
            assert_eq!(row.trigger.is_some(), row.to.is_some(), "row {}", row.event);
        }
    }

    /// **`LOOM-walk`.** A running work item whose lease has run out goes to
    /// `lost` and back to `queued`: a worker that dies mid-run strands nothing.
    #[test]
    fn looms_walk_running_past_its_lease_is_lost_then_queued() {
        let mut item = running_item("work-late", &[], &[]);
        item.fence = 100;

        assert_eq!(fired(&item, 100), Vec::<String>::new());
        assert_eq!(fired(&item, 101), vec!["work-late:timeout".to_string()]);

        let lost = walk(&DEV_TABLE, &item, "timeout", &(), 0);
        assert_eq!(
            lost,
            WalkResult::Allowed {
                new_state: "lost".to_string(),
                effects: vec!["write_item".to_string()],
            }
        );

        item.state = "lost".to_string();
        assert_eq!(fired(&item, 101), vec!["work-late:reclaim".to_string()]);
    }
}
