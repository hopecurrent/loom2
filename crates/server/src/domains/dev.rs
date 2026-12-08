//! The dev loom domain: work items become candidates.
//!
//! A work item is a task with red tests. The loom moves it through
//! `queued -> leased -> running`, with a recovery path for a dead lease,
//! before or after the work starts (`-> lost -> queued`).
//!
//! The lease is a timeout, and nothing more (decision 0011): a work item
//! that has been `leased` or `running` for the lease length is `lost`. The
//! length is this loom's, a parameter of [`definition`]; the engine knows
//! only when each record entered its state.
//!
//! The loom is written once, by state, in [`definition`]: each state, then
//! each way out of it with its condition. [`DEV_TABLE`] is that definition's
//! table.
//!
//! Nothing names a move: a way out is known by where it leaves and where it
//! goes, `queued->leased`. Each step tries the rows of [`DEV_TABLE`]
//! from a work item's state, in the order written, and takes the first whose
//! guard passes, so the table alone says what happens: a leased item is lost
//! once it has been leased for the lease length, and starts otherwise.
//!
//! Three states are entered from outside, not by a row (`LOOM-entry`): a
//! work item is placed in `returned` when the runner sends a `work-result`
//! about it, and in `admitted` or `rejected` when the ci loom's `admission`
//! or `rejection` of its candidate arrives. From there the table carries on:
//! `returned -> candidate` through the finish gate, `admitted -> done`,
//! `rejected -> queued`.
//!
//! What arrives about a work item is merged over it: the runner's
//! `green_tests` and `changed_files` replace the item's, and the `red_tests`
//! and `allowed_paths` the runner does not send stay the loom's.

use std::sync::LazyLock;
use std::time::Duration;

use loom_core::{Expr, Stateful, Transition};
use serde::{Deserialize, Serialize};

use crate::construct::{Loom, LoomParts};
use crate::define::{Carries, Definition, minutes};

/// How long a lease on a work item lasts, unless [`definition`] is told
/// otherwise.
pub const LEASE: Duration = minutes(1);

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
    /// Git branch holding the work, once a worker starts.
    pub branch: Option<String>,
    /// Commit SHA at the head of the work branch.
    pub head: Option<String>,
    /// Base commit the candidate was tested against.
    pub tested_on: Option<String>,
    /// Tests that passed on the worker's run.
    #[serde(default)]
    pub green_tests: Vec<String>,
    /// Files the worker changed.
    #[serde(default)]
    pub changed_files: Vec<String>,
    /// Why a candidate was rejected, if it was.
    pub failure_reason: Option<String>,
    /// The repository the work is done in, when the item says.
    #[serde(default)]
    pub repository: Option<String>,
    /// The commit the work starts from, when the item says.
    #[serde(default)]
    pub base: Option<String>,
    /// Where in the repository the brief for the work is, when the item
    /// says.
    #[serde(default)]
    pub brief_path: Option<String>,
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
    /// Create a queued work item with no run results yet.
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
            branch: None,
            head: None,
            tested_on: None,
            green_tests: Vec::new(),
            changed_files: Vec::new(),
            failure_reason: None,
            repository: None,
            base: None,
            brief_path: None,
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

/// **`LOOM-construct`.** The dev loom's definition, written by state as its
/// diagram is drawn.
///
/// `lease` is how long a lease lasts ([`LEASE`], unless a test wants a short
/// one). A `leased` item is lost once it has been leased that long and
/// starts otherwise. `running` waits: its only way out is having run that
/// long, until the runner sends the item back and it is placed in
/// `returned`. `candidate` and `done` have no way out and no timeout: an
/// item is parked there.
///
/// No way out names an effect. What the loom writes is said by `produces`,
/// not by a row.
///
/// It consumes the work items it is given, the runner's `work-result` about
/// one, and the ci loom's `admission` or `rejection` of one's candidate. It
/// produces a `lease` each time a work item is claimed, and a `candidate`
/// when one passes the finish gate.
///
/// A `lease` carries what a runner needs to do the work, and until when the
/// work is its to do: `lease_expiry` is `lease` after the item was claimed.
/// A `candidate` is a queued candidate under the work item's ID, naming the
/// repository, branch and commit the work is at. The finish gate has passed
/// by then and nothing yet reports the ci checks one by one, so all three
/// are set; real results are plan item 15.12.
///
/// Everything here is data: [`Definition::to_json`] writes it whole.
#[rustfmt::skip]
pub fn definition(lease: Duration) -> Definition {
    let leased = Carries::fields([
        "id", "repository", "base", "brief_path", "allowed_paths", "red_tests",
    ])
    .entered_at_plus("lease_expiry", lease);
    let offered = Carries::fields(["id", "repository", "branch", "head"])
        .set("state", "queued")
        .set("merge_ok", true)
        .set("type_ok", true)
        .set("lint_ok", true);

    Loom::define("dev")
        .gate("tests green, allowed paths only")
        .enters_at("queued")
        .state("queued")
            .go("leased")
        .state("leased")
            .after(lease).go("lost")
            .otherwise().go("running")
        .state("running")
            .after(lease).go("lost")
        .state("lost")
            .go("queued")
        .state("returned")
            .when(finish_expr()).go("candidate")
        .state("admitted")
            .go("done")
        .state("rejected")
            .go("queued")
        .enters("runner", "returned")
        .enters_as("ci", "admission", "admitted")
        .enters_as("ci", "rejection", "rejected")
        .consumes("work-item")
        .consumes("work-result")
        .consumes("admission")
        .consumes("rejection")
        .produces("lease").carrying(leased).on_entering("leased")
        .produces("candidate").carrying(offered).on_entering("candidate")
}

/// **`LOOM-walk`.** The dev loom's DFA table: the rows of [`definition`]
/// with leases of [`LEASE`], in the order it writes them, then the catch-all
/// row, so a move named to `walk()` that no row allows is an error.
///
/// A definition that could not be built would give no rows; a test builds
/// this one.
pub static DEV_TABLE: LazyLock<Vec<Transition<WorkItem>>> = LazyLock::new(|| {
    definition(LEASE)
        .parts()
        .map(|parts: LoomParts<WorkItem>| parts.table)
        .unwrap_or_default()
});

#[cfg(test)]
mod tests {
    use super::*;
    use loom_core::{Times, WalkResult, WayOut, walk, way_out};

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

    /// A work item in `state`.
    fn item_in(id: &str, state: &str) -> WorkItem {
        let mut item = WorkItem::new(id, "fix", vec![], vec!["src/".to_string()]);
        item.state = state.to_string();
        item
    }

    /// [`LEASE`] in milliseconds.
    fn lease_ms() -> u64 {
        u64::try_from(LEASE.as_millis()).unwrap_or(u64::MAX)
    }

    /// The times for an item that entered its state at 1000 and has been
    /// there `waited` milliseconds.
    fn after(waited: u64) -> Times {
        Times::at(1_000 + waited).entered(1_000)
    }

    /// A move by the way out from `from` to `to`, which names no effect.
    fn moved(from: &str, to: &str) -> WayOut {
        WayOut::Open {
            event: format!("{from}->{to}"),
            new_state: to.to_string(),
            effects: Vec::new(),
        }
    }

    /// **`LOOM-walk`.** A queued work item is claimed into the leased state.
    #[test]
    fn looms_walk_claim_moves_queued_to_leased() {
        let item = WorkItem::new("work-1", "fix", vec![], vec!["src/".to_string()]);

        let result = walk(&DEV_TABLE, &item, "queued->leased", &(), 0);

        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "leased".to_string(),
                effects: Vec::new(),
            }
        );
    }

    /// **`LOOM-guard`.** The finish guard passes when every red test is green
    /// and every changed file is under an allowed path.
    #[test]
    fn looms_guard_finish_passes_when_tests_green_and_paths_allowed() {
        let mut item = returned_item("work-2", &["login", "signup"], &["login", "signup"]);
        item.changed_files = vec!["src/login.rs".to_string(), "src/signup.rs".to_string()];

        let result = walk(&DEV_TABLE, &item, "returned->candidate", &(), 0);

        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "candidate".to_string(),
                effects: Vec::new(),
            }
        );
    }

    /// **`LOOM-guard`.** The finish guard errors when a red test is still red.
    #[test]
    fn looms_guard_finish_errors_when_tests_still_red() {
        let mut item = returned_item("work-3", &["login", "signup"], &["login"]);
        item.changed_files = vec!["src/login.rs".to_string()];

        let result = walk(&DEV_TABLE, &item, "returned->candidate", &(), 0);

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

        let result = walk(&DEV_TABLE, &item, "returned->candidate", &(), 0);

        let reason = match result {
            WalkResult::Error { reason } => reason,
            allowed => format!("expected error, got {allowed:?}"),
        };
        assert!(reason.contains("outside allowed paths"));
        assert!(reason.contains("docs/README.md"));
    }

    /// **`LOOM-walk`.** The work is finished from `returned`, not from
    /// `running`: a running item named that way out has no row.
    #[test]
    fn looms_walk_finish_is_not_a_move_from_running() {
        let item = item_in("work-r", "running");

        let result = walk(&DEV_TABLE, &item, "returned->candidate", &(), 0);

        assert!(matches!(result, WalkResult::Error { .. }), "{result:?}");
    }

    /// **`LOOM-ladder`.** A queued work item is claimed, with nothing naming
    /// the move.
    #[test]
    fn looms_ladder_dev_queued_is_claimed() {
        assert_eq!(
            way_out(&DEV_TABLE, &item_in("work-q", "queued"), &(), 0),
            moved("queued", "leased")
        );
    }

    /// **`LOOM-ladder`.** A leased item starts while its lease stands, and is
    /// lost once it has been leased for the lease length and not a
    /// millisecond before: the first open way out is taken.
    #[test]
    fn looms_ladder_dev_leased_starts_or_is_lost_by_how_long_it_has_been_leased() {
        let item = item_in("work-4", "leased");

        for waited in [0, 1, lease_ms() - 1] {
            assert_eq!(
                way_out(&DEV_TABLE, &item, &(), after(waited)),
                moved("leased", "running"),
                "after {waited}"
            );
        }
        for waited in [lease_ms(), lease_ms() + 1, u64::MAX - 1_000] {
            assert_eq!(
                way_out(&DEV_TABLE, &item, &(), after(waited)),
                moved("leased", "lost"),
                "after {waited}"
            );
        }
    }

    /// **`LOOM-ladder`.** A running item waits while its lease stands and is
    /// lost once it has run for the lease length; a lost item is reclaimed
    /// into the queue. A worker that dies mid-run strands nothing.
    #[test]
    fn looms_ladder_dev_running_for_the_lease_length_is_lost_then_queued() {
        let mut item = item_in("work-late", "running");

        assert_eq!(way_out(&DEV_TABLE, &item, &(), after(0)), WayOut::Stays);
        assert_eq!(
            way_out(&DEV_TABLE, &item, &(), after(lease_ms() - 1)),
            WayOut::Stays
        );
        assert_eq!(
            way_out(&DEV_TABLE, &item, &(), after(lease_ms())),
            moved("running", "lost")
        );

        item.state = "lost".to_string();
        assert_eq!(
            way_out(&DEV_TABLE, &item, &(), after(0)),
            moved("lost", "queued")
        );
    }

    /// **`LOOM-ladder`.** The lease is as long as the definition is told: with
    /// a lease of 20 milliseconds, a running item is lost after 20.
    #[test]
    fn looms_ladder_dev_lease_is_as_long_as_the_definition_says() {
        let table = definition(Duration::from_millis(20))
            .parts()
            .map(|parts: LoomParts<WorkItem>| parts.table)
            .unwrap_or_default();
        let item = item_in("work-short", "running");

        assert_eq!(way_out(&table, &item, &(), after(19)), WayOut::Stays);
        assert_eq!(
            way_out(&table, &item, &(), after(20)),
            moved("running", "lost")
        );
    }

    /// **`LOOM-ladder`.** The states a work item is placed in from outside
    /// carry on by the table: admitted is accepted into done, rejected goes
    /// back to the queue.
    #[test]
    fn looms_ladder_dev_admitted_is_done_and_rejected_is_queued() {
        assert_eq!(
            way_out(&DEV_TABLE, &item_in("work-8", "admitted"), &(), 0),
            moved("admitted", "done")
        );
        assert_eq!(
            way_out(&DEV_TABLE, &item_in("work-9", "rejected"), &(), 0),
            moved("rejected", "queued")
        );
    }

    /// **`LOOM-ladder`.** `candidate` and `done` have no way out and no
    /// timeout: an item is parked there however long it has been.
    #[test]
    fn looms_ladder_dev_candidate_and_done_have_no_way_out() {
        for state in ["candidate", "done"] {
            for now in [0, lease_ms(), u64::MAX] {
                assert_eq!(
                    way_out(
                        &DEV_TABLE,
                        &item_in("work-end", state),
                        &(),
                        Times::at(now).entered(0)
                    ),
                    WayOut::Stays,
                    "state {state} at {now}"
                );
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

            assert_eq!(
                guard(&item, &(), Times::at(0)),
                expected,
                "item {}",
                item.id
            );
        }
        assert_eq!(errors, 5);
    }

    /// **`LOOM-guard`.** The finish gate's error names every red test, and
    /// every file outside the allowed paths.
    #[test]
    fn looms_guard_finish_expr_names_what_failed() {
        let guard: loom_core::Guard<WorkItem> = finish_expr().into_guard();
        let cases = finish_cases();
        let reasons: Vec<Option<String>> = cases
            .iter()
            .map(|item| guard(item, &(), Times::at(0)))
            .collect();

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
}
