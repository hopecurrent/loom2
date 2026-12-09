//! The dev loom domain: work items become candidates.
//!
//! The loom holds four kinds of record, each with its own way through
//! (decision 0014). Nothing is copied from one to another.
//!
//! - **A work item** is a task with red tests. It is claimed
//!   (`queued -> leased`), which produces a `lease`, and waits to hear back.
//!   A `work-result` that names it is its result (`-> checking`) only when
//!   it passes, read as the input against the item's own terms: the item's
//!   red tests are among the tests the result says are green, and the files
//!   the result says it changed lie under the item's allowed paths. Any
//!   other reply does not move it. A lease that runs out with no result
//!   puts it back in the queue, and it is leased again: a new lease, which
//!   is a new record. Once `checking` it waits for the ci loom: an
//!   `admission` ends it (`-> done`), a `rejection` sends it back to the
//!   queue.
//! - **A work-result** is what a runner sends back. It is placed in
//!   `returned` and checks itself, on its own fields: every red test it
//!   names is green and every file it changed lies under a path it was
//!   allowed. One that passes is the `candidate`, and produces one; one
//!   that does not is `refused`. A sender may say what it likes, and what
//!   this loom sends on is its claim: the ci loom checks the commit for
//!   itself (decision 0010).
//! - **An admission** or **a rejection** is the ci loom's result about a
//!   candidate. It is placed in `admitted` or `rejected` and stays there:
//!   it is the record of what arrived.
//!
//! The lease is a timeout, and nothing more (decision 0011): a work item
//! that has been `leased` for the lease length with no result is `queued`
//! again. The length is this loom's, a parameter of [`definition`]; the
//! engine knows only when each record entered its state.
//!
//! A reply finds its work item by what it names. A work item produces a
//! `lease` each time it is leased; a `work-result` names one of them, and
//! so the work item. The work-result produces the `candidate`; an
//! `admission` names that candidate, which names what the work-result
//! names, and so the work item.
//!
//! The loom is written once, by state, in [`definition`]: each state, then
//! each way out of it with its condition. [`DEV_TABLE`] is that definition's
//! table.

use std::sync::LazyLock;
use std::time::Duration;

use loom_core::{Expr, Stateful, Transition};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::construct::{Loom, LoomParts};
use crate::define::{Carries, Definition, arrived, minutes};

/// How long a lease on a work item lasts, unless [`definition`] is told
/// otherwise: thirty minutes.
///
/// A work item whose lease runs out is leased again, and the new lease is a
/// new record, which a runner starts work on. So a lease is as long as the
/// built-in runner waits for its work before it gives a lease up, and as
/// long as a host lets a command run when its leaf writes no limit: work
/// that is still being done is not started a second time beside itself.
pub const LEASE: Duration = minutes(30);

/// A task with red tests, as it is handed to the dev loom.
///
/// The loom's records are JSON: this is the shape a work item is written
/// in, for whoever sends one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkItem {
    /// Unique work-item ID.
    pub id: String,
    /// Current DFA state: queued, leased, checking, or done.
    pub state: String,
    /// Work kind, e.g. `fix`, `refactor`, or `test`.
    pub kind: String,
    /// Tests that must go from red to green for the gate to pass.
    pub red_tests: Vec<String>,
    /// Path prefixes the work may modify, e.g. `src/`.
    pub allowed_paths: Vec<String>,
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
    /// Create a queued work item.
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
            repository: None,
            base: None,
            brief_path: None,
        }
    }
}

/// **`LOOM-guard`.** The finish gate, which a `work-result` passes on its
/// own fields: every red test it names is green and every file it changed
/// lies under a path it was allowed. The error names the tests still red,
/// or the files outside.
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

/// **`LOOM-input`.** What replies to a work item: a `work-result` arrived, and
/// read as the input it passes on the item's own terms. The item's
/// `red_tests` are all among the input's `green_tests`, and the input's
/// `changed_files` all lie under the item's `allowed_paths`.
///
/// The terms are the held record's and the claims are the input's
/// (decision 0014, point 7): what the result says its red tests or allowed
/// paths were is not read, so a sender cannot reply to an item by restating
/// its terms. A result that says nothing of its green tests or changed
/// files does not pass.
pub fn passing_result() -> Expr {
    Expr::All(vec![
        arrived("work-result"),
        Expr::subset(
            Expr::field("red_tests"),
            Expr::input("green_tests"),
            "tests still red",
        ),
        Expr::prefixed(
            Expr::input("changed_files"),
            Expr::field("allowed_paths"),
            "changed files outside allowed paths",
        ),
    ])
}

/// **`LOOM-construct`.** The dev loom's definition, written by state as its
/// diagram is drawn.
///
/// `lease` is how long a lease lasts ([`LEASE`], unless a test wants a short
/// one). A `leased` work item listens for a `work-result` that passes
/// ([`passing_result`]), and is `queued` again once it has been leased that
/// long with none: a result that does not pass leaves it where it is, so
/// its lease runs out and it is leased again. A `queued` one is
/// claimed at once, and listens too, so a result that arrives in the moment
/// between two leases is not missed. An `checking` one listens for the ci
/// loom's `admission` or `rejection`, and has no timeout. `done` has no way
/// out: a reply that arrives late moves nothing.
///
/// A `returned` work-result is the `candidate` when it passes the finish
/// gate and `refused` when it does not. `admitted` and `rejected` have no
/// way out: an admission or a rejection is held where it is placed.
///
/// No way out names an effect. What the loom writes is said by `produces`,
/// not by a row.
///
/// **`LOOM-entry`.** It names four entry states, `queued`, `returned`,
/// `admitted` and `rejected`, and no upstream: which source's `work-item`,
/// `work-result`, `admission` and `rejection` is placed in which is its
/// host's to say.
///
/// It consumes the work items it is given, the runner's `work-result`, and
/// the ci loom's `admission` or `rejection`. It produces a `lease` each time
/// a work item is claimed, and a `candidate` for each work-result that
/// passes the finish gate.
///
/// A `lease` carries what a runner needs to do the work, and until when the
/// work is its to do: `lease_expiry` is `lease` after the item was claimed.
/// A `candidate` is a queued candidate, made of the work-result's own
/// fields: the work item's ID as the result gives it, and the repository,
/// branch and commit the work is at. The finish gate has passed by then and
/// nothing yet reports the ci checks one by one, so all three are set; real
/// results are plan item 15.12.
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
        .entry("queued")
        .entry("returned")
        .entry("admitted")
        .entry("rejected")
        // The work item.
        .state("queued")
            .when(passing_result()).go("checking")
            .otherwise().go("leased")
        .state("leased")
            .when(passing_result()).go("checking")
            .after(lease).go("queued")
        .state("checking")
            .when(arrived("admission")).go("done")
            .when(arrived("rejection")).go("queued")
        // The work-result, a record of its own.
        .state("returned")
            .when(finish_expr()).go("candidate")
            .otherwise().go("refused")
        // The ci loom's result, held where it is placed.
        .state("admitted")
        .state("rejected")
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
pub static DEV_TABLE: LazyLock<Vec<Transition<Value>>> = LazyLock::new(|| {
    definition(LEASE)
        .parts()
        .map(|parts: LoomParts<Value>| parts.table)
        .unwrap_or_default()
});

#[cfg(test)]
mod tests {
    use super::*;
    use loom_core::{Envelope, Input, Times, WalkResult, WayOut, walk, way_out};
    use serde_json::json;

    /// The dev loom's table, with leases of [`LEASE`].
    fn table() -> Result<Vec<Transition<Value>>, String> {
        definition(LEASE)
            .parts()
            .map(|parts: LoomParts<Value>| parts.table)
            .map_err(|errors| format!("{errors:?}"))
    }

    /// A work-result in `returned`, with what its run reported.
    fn returned(red: &[&str], green: &[&str], changed: &[&str]) -> Value {
        json!({
            "state": "returned",
            "red_tests": red,
            "green_tests": green,
            "changed_files": changed,
            "allowed_paths": ["src/"],
        })
    }

    /// A work item in `state`, whose one red test is `login` and whose
    /// work may change what is under `src/`.
    fn item_in(state: &str) -> Value {
        json!({
            "id": "work-1",
            "state": state,
            "kind": "fix",
            "red_tests": ["login"],
            "allowed_paths": ["src/"],
        })
    }

    /// A record of `record_type` arriving, as an input that says `record`.
    fn saying(record_type: &str, record: Value) -> Envelope {
        Envelope {
            input: None,
            id: format!("{record_type}-1"),
            envelope_type: record_type.to_string(),
            schema_version: 1,
            produced_by: "elsewhere".to_string(),
            produced_at: 1,
            depends_on: vec!["work-1".to_string()],
            record,
        }
    }

    /// A record of `record_type` arriving, as an input. It says what a
    /// result that passes for [`item_in`] says.
    fn arriving(record_type: &str) -> Envelope {
        saying(
            record_type,
            json!({ "green_tests": ["login"], "changed_files": ["src/login.rs"] }),
        )
    }

    /// [`LEASE`] in milliseconds.
    fn lease_ms() -> u64 {
        u64::try_from(LEASE.as_millis()).unwrap_or(u64::MAX)
    }

    /// The times for a record that entered its state at 1000 and has been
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
    fn looms_walk_claim_moves_queued_to_leased() -> Result<(), String> {
        let table = table()?;
        let item = WorkItem::new("work-1", "fix", vec![], vec!["src/".to_string()]);
        let item = serde_json::to_value(item).unwrap_or_default();

        let result = walk(&table, &item, "queued->leased", &(), 0);

        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "leased".to_string(),
                effects: Vec::new(),
            }
        );
        Ok(())
    }

    /// **`LOOM-ladder`.** A queued work item is claimed, with nothing naming
    /// the move; a leased one waits while its lease stands, and is queued
    /// again once it has been leased for the lease length and not a
    /// millisecond before.
    #[test]
    fn looms_ladder_dev_work_item_is_claimed_and_its_lease_runs_out() -> Result<(), String> {
        let table = table()?;
        assert_eq!(
            way_out(&table, &item_in("queued"), None, &(), 0),
            moved("queued", "leased")
        );

        let leased = item_in("leased");
        for waited in [0, 1, lease_ms() - 1] {
            assert_eq!(
                way_out(&table, &leased, None, &(), after(waited)),
                WayOut::Stays,
                "after {waited}"
            );
        }
        for waited in [lease_ms(), lease_ms() + 1, u64::MAX - 1_000] {
            assert_eq!(
                way_out(&table, &leased, None, &(), after(waited)),
                moved("leased", "queued"),
                "after {waited}"
            );
        }
        Ok(())
    }

    /// **`LOOM-input`.** A work item that is leased, or queued between two
    /// leases, is replied to when a `work-result` that passes arrives for it,
    /// and by no other record. A checking one is done on an `admission`
    /// and queued again on a `rejection`, and is moved by nothing else,
    /// however long it waits.
    #[test]
    fn looms_input_dev_work_item_listens_for_its_result_and_then_for_ci() -> Result<(), String> {
        let table = table()?;
        let result = arriving("work-result");
        let admission = arriving("admission");
        let rejection = arriving("rejection");

        for state in ["queued", "leased"] {
            assert_eq!(
                way_out(&table, &item_in(state), Some(Input::new(&result)), &(), 0),
                moved(state, "checking"),
                "state {state}"
            );
        }
        assert_eq!(
            way_out(
                &table,
                &item_in("leased"),
                Some(Input::new(&admission)),
                &(),
                0
            ),
            WayOut::Stays
        );

        let replied = item_in("checking");
        assert_eq!(
            way_out(&table, &replied, Some(Input::new(&admission)), &(), 0),
            moved("checking", "done")
        );
        assert_eq!(
            way_out(&table, &replied, Some(Input::new(&rejection)), &(), 0),
            moved("checking", "queued")
        );
        for input in [None, Some(Input::new(&result))] {
            let long = Times::at(u64::MAX).entered(0);
            assert_eq!(way_out(&table, &replied, input, &(), long), WayOut::Stays);
        }
        Ok(())
    }

    /// **`LOOM-input`.** A work item counts only a reply that passes on the
    /// item's own terms. A result whose green tests miss one of the item's
    /// red tests, that changed a file outside the item's allowed paths, or
    /// that says nothing of either, leaves a leased item leased: its lease
    /// runs out as if nothing had arrived. What the result says its own red
    /// tests and allowed paths were is not read.
    #[test]
    fn looms_input_dev_work_item_moves_only_on_a_result_that_passes() -> Result<(), String> {
        let table = table()?;
        let leased = item_in("leased");
        let way = |result: Value| {
            let input = saying("work-result", result);
            way_out(&table, &leased, Some(Input::new(&input)), &(), after(1))
        };

        assert_eq!(
            way(json!({ "green_tests": ["login", "more"], "changed_files": [] })),
            moved("leased", "checking")
        );
        let red = json!({ "green_tests": [], "changed_files": ["src/login.rs"] });
        let outside = json!({ "green_tests": ["login"], "changed_files": ["Cargo.toml"] });
        let says_nothing = json!({});
        // Its own copy of the terms is easier than the item's, and is not
        // what is read.
        let restated = json!({
            "red_tests": [],
            "allowed_paths": [""],
            "green_tests": [],
            "changed_files": ["Cargo.toml"],
        });
        for result in [red, outside, says_nothing, restated] {
            assert_eq!(way(result.clone()), WayOut::Stays, "{result}");
        }

        // Between two leases a result that does not pass is no result
        // either: the item is leased, as it would have been.
        let red = saying(
            "work-result",
            json!({ "green_tests": [], "changed_files": [] }),
        );
        assert_eq!(
            way_out(&table, &item_in("queued"), Some(Input::new(&red)), &(), 0),
            moved("queued", "leased")
        );
        // And the lease of an item that heard only a red result runs out.
        assert_eq!(
            way_out(&table, &leased, None, &(), after(lease_ms())),
            moved("leased", "queued")
        );
        Ok(())
    }

    /// **`LOOM-guard`.** What replies to a work item names what failed: the
    /// item's tests the result does not say are green, or the files the
    /// result changed outside the item's paths.
    #[test]
    fn looms_guard_passing_result_names_what_failed() {
        let reason = |result: Value| {
            let input = saying("work-result", result);
            passing_result().check_with(&item_in("leased"), Some(Input::new(&input)), 0)
        };

        assert_eq!(
            reason(json!({ "green_tests": [], "changed_files": [] })),
            Some("tests still red: login".to_string())
        );
        assert_eq!(
            reason(json!({ "green_tests": ["login"], "changed_files": ["docs/a.md"] })),
            Some("changed files outside allowed paths: docs/a.md".to_string())
        );
        assert_eq!(
            reason(json!({ "changed_files": [] })),
            Some("the input has no field `green_tests`".to_string())
        );
        assert_eq!(
            passing_result().check(&item_in("leased"), 0),
            Some("no `work-result` arrived".to_string())
        );
    }

    /// **`LOOM-input`.** `done` has no way out: a reply that arrives late
    /// leaves a work item `done`. Neither have the states the other records
    /// end in, or are held in.
    #[test]
    fn looms_input_dev_done_and_the_ends_listen_for_nothing() -> Result<(), String> {
        let table = table()?;
        let late = [
            arriving("work-result"),
            arriving("admission"),
            arriving("rejection"),
        ];
        for state in ["done", "candidate", "refused", "admitted", "rejected"] {
            for input in late.iter().map(|late| Some(Input::new(late))).chain([None]) {
                assert_eq!(
                    way_out(
                        &table,
                        &item_in(state),
                        input,
                        &(),
                        Times::at(u64::MAX).entered(0)
                    ),
                    WayOut::Stays,
                    "state {state}"
                );
            }
        }
        Ok(())
    }

    /// **`LOOM-guard`.** A returned work-result is the candidate when every
    /// red test it names is green and every file it changed is under an
    /// allowed path, and is refused otherwise.
    #[test]
    fn looms_guard_dev_work_result_gates_itself_on_its_own_fields() -> Result<(), String> {
        let table = table()?;
        let green = returned(
            &["login", "signup"],
            &["login", "signup"],
            &["src/login.rs", "src/signup.rs"],
        );
        let nothing = returned(&[], &[], &[]);
        for result in [green, nothing] {
            assert_eq!(
                way_out(&table, &result, None, &(), 0),
                moved("returned", "candidate")
            );
        }

        let still_red = returned(&["login", "signup"], &["login"], &["src/login.rs"]);
        let outside = returned(&["login"], &["login"], &["src/login.rs", "docs/README.md"]);
        let says_nothing = json!({ "state": "returned" });
        for result in [still_red, outside, says_nothing] {
            assert_eq!(
                way_out(&table, &result, None, &(), 0),
                moved("returned", "refused")
            );
        }
        Ok(())
    }

    /// **`LOOM-guard`.** The finish gate's error names every red test, and
    /// every file outside the allowed paths.
    #[test]
    fn looms_guard_finish_expr_names_what_failed() {
        let reason = |result: Value| finish_expr().check(&result, 0);

        assert_eq!(
            reason(returned(&["login", "signup"], &["other"], &[])),
            Some("tests still red: login, signup".to_string())
        );
        assert_eq!(
            reason(returned(
                &[],
                &["login"],
                &["docs/README.md", "src/lib.rs", "Cargo.toml"]
            )),
            Some("changed files outside allowed paths: docs/README.md, Cargo.toml".to_string())
        );
        let mut no_paths = returned(&["login"], &["login"], &["src/login.rs"]);
        no_paths["allowed_paths"] = json!([]);
        assert_eq!(
            reason(no_paths),
            Some("changed files outside allowed paths: src/login.rs".to_string())
        );
        assert_eq!(reason(returned(&["a"], &["a"], &["src/a.rs"])), None);
    }

    /// **`LOOM-ladder`.** The lease is as long as the definition is told: with
    /// a lease of 20 milliseconds, a leased item is queued again after 20.
    #[test]
    fn looms_ladder_dev_lease_is_as_long_as_the_definition_says() {
        let table = definition(Duration::from_millis(20))
            .parts()
            .map(|parts: LoomParts<Value>| parts.table)
            .unwrap_or_default();
        let item = item_in("leased");

        assert_eq!(way_out(&table, &item, None, &(), after(19)), WayOut::Stays);
        assert_eq!(
            way_out(&table, &item, None, &(), after(20)),
            moved("leased", "queued")
        );
    }
}
