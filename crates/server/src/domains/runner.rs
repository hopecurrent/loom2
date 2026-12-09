//! The runner loom domain: leases become work results.
//!
//! The dev loom hands work out as a `lease` and waits for a `work-result`
//! (decision 0004). This loom is what replies: it takes a lease, has the
//! work done, checks what came back, and produces the result. It is a loom
//! like any other, and nothing in the dev loom knows it is this one.
//!
//! The loom does none of the work itself. Leaving `queued` names one effect,
//! [`WORK`], and its host carries that out by running the command of the
//! leaf it was given for it. Which command, and so which agent and which
//! model, is the host's configuration: no row here names one.
//!
//! The loom holds two kinds of record, each with its own way through
//! (decision 0014). Nothing is copied from one to the other.
//!
//! - **A lease** is worked on at once (`queued -> working`), and then
//!   listens: what the command gave as its result names it, and it is `ended`. A
//!   command that never gives its result does not hold it for ever: it is
//!   `abandoned` after the loom's patience.
//! - **What the command gave as its result** arrives from the leaf (`LOOM-entry`),
//!   and the host places it where the leaf's `results` say: `worked` in
//!   `reported` and `work-failed` in `failed`. A `worked` in `reported` checks
//!   itself, on its own fields: it is `finished`, which produces the
//!   `work-result`, only when every red test it names is reported green,
//!   and `unfinished` otherwise. A `work-failed` in `failed` stays there:
//!   it is the record of what arrived.
//!
//! So a work command reports the whole of its result: beside the branch it
//! pushed and the tests it saw green, it says again the `id`, `repository`,
//! `red_tests` and `allowed_paths` it was handed. The dev loom checks the
//! result on what it says, and the ci loom checks the commit for itself
//! (decision 0010).
//!
//! A lease that is `abandoned`, and a result that is `failed` or
//! `unfinished`, produce nothing. The dev loom hears nothing, its lease
//! runs out, and it leases the work again: a new lease, which arrives here
//! as a new record and is worked on like the first.

use std::time::Duration;

use loom_core::Expr;

use loom_engine::construct::Loom;
use loom_engine::define::{Carries, Definition, arrived, failed, minutes};

/// The effect that does the work. The host is told the command for it.
pub const WORK: &str = "work";

/// How long the work may take before the runner gives it up, unless
/// [`definition`] is told otherwise.
pub const PATIENCE: Duration = minutes(30);

/// **`LOOM-guard`.** The runner's gate, which a `worked` passes on its
/// own fields: every red test it names is reported green. The error names
/// the ones that are not.
pub fn tests_are_green() -> Expr {
    Expr::subset(
        Expr::field("red_tests"),
        Expr::field("green_tests"),
        "tests still red",
    )
}

/// **`LOOM-construct`.** The runner loom's definition, written by state as
/// its diagram is drawn.
///
/// A `queued` lease is worked on at once: the way out runs the effect
/// [`WORK`], whose one result is `worked`, and the lease then waits in
/// `working`. There it listens for that result and for the failure of
/// [`WORK`], and is `ended` by either; with neither it is `abandoned` once it has waited
/// `patience` ([`PATIENCE`], unless a test wants less). `ended` and
/// `abandoned` have no way out.
///
/// A `reported` result is `finished` when its red tests are green and
/// `unfinished` when they are not. `failed` has no way out: a `work-failed`
/// is held where it is placed.
///
/// **`LOOM-entry`.** It names three entry states, `queued`, `reported` and
/// `failed`, and no upstream: its host binds an upstream's `lease` to the
/// first and the leaf's two results to the others.
///
/// It consumes the dev loom's `lease`, and no other loom's record: what the
/// work command gives as its result is received as the run declares it. It produces a `work-result` for each result that
/// finishes, made of the result's own fields. The `work` effect carries the
/// lease as the runner holds it.
#[rustfmt::skip]
pub fn definition(patience: Duration) -> Definition {
    let reported = Carries::fields([
        "id", "repository", "branch", "head", "tested_on",
        "green_tests", "changed_files", "red_tests", "allowed_paths",
    ]);

    Loom::define("runner")
        .gate("red tests reported green")
        .entry("queued")
        .entry("reported")
        .entry("failed")
        // The lease.
        .state("queued")
            .go("working").run(WORK, ["worked"])
        .state("working")
            .when(arrived("worked")).go("ended")
            .when(failed(WORK)).go("ended")
            .after(patience).go("abandoned")
        // What the command gave as its result, a record of its own.
        .state("reported")
            .when(tests_are_green()).go("finished")
            .otherwise().go("unfinished")
        .state("failed")
        .consumes("lease")
        .produces("work-result").carrying(reported).on_entering("finished")
}
