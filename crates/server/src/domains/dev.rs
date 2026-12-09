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
//! each way out of it with its condition.

use std::time::Duration;

use loom_core::{Expr, Stateful};
use serde::{Deserialize, Serialize};

use loom_engine::construct::Loom;
use loom_engine::define::{Carries, Definition, arrived, minutes};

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
