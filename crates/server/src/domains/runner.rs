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

#[cfg(test)]
mod tests {
    use loom_core::{Envelope, Input, Times, Transition, WayOut, way_out};
    use serde_json::{Value, json};

    use super::*;
    use loom_engine::construct::{ConstructionError, LoomParts};

    fn parts(patience: Duration) -> Result<LoomParts<Value>, String> {
        definition(patience)
            .parts()
            .map_err(|errors| format!("{errors:?}"))
    }

    fn table() -> Result<Vec<Transition<Value>>, String> {
        Ok(parts(PATIENCE)?.table)
    }

    fn record_in(state: &str, red: &[&str], green: &[&str]) -> Value {
        json!({ "id": "wi-1", "state": state, "red_tests": red, "green_tests": green })
    }

    /// A record of `record_type` arriving from the host, as an input.
    fn arriving(record_type: &str) -> Envelope {
        Envelope {
            input: None,
            id: "wi-1::lease::work::result".to_string(),
            envelope_type: record_type.to_string(),
            schema_version: 1,
            produced_by: "host".to_string(),
            produced_at: 1,
            depends_on: vec!["wi-1::lease::work".to_string()],
            record: json!({}),
        }
    }

    fn moved(from: &str, to: &str, effects: &[&str]) -> WayOut {
        WayOut::Open {
            event: format!("{from}->{to}"),
            new_state: to.to_string(),
            effects: effects.iter().map(|effect| (*effect).to_string()).collect(),
        }
    }

    /// **`LOOM-construct`.** The definition is a loom once something declares
    /// its one effect, and is not a loom while nothing does: the error names
    /// the effect.
    #[test]
    fn looms_construct_runner_is_a_loom_when_its_effect_has_an_adapter() -> Result<(), String> {
        let located = |mut parts: LoomParts<Value>| {
            parts.manifest.endpoint = "http://runner.test".to_string();
            parts
        };

        let mut with_adapter = located(parts(PATIENCE)?);
        with_adapter.effects = vec![WORK.to_string()];
        let loom = Loom::new(with_adapter).map_err(|errors| format!("{errors:?}"))?;
        assert_eq!(loom.manifest().name, "runner");
        assert_eq!(loom.manifest().consumes, ["lease"]);
        assert_eq!(loom.manifest().produces, ["work-result"]);

        let errors = Loom::new(located(parts(PATIENCE)?))
            .err()
            .unwrap_or_default();
        assert_eq!(
            errors,
            [ConstructionError::UnknownEffect {
                row: 0,
                effect: WORK.to_string()
            }]
        );
        Ok(())
    }

    /// **`LOOM-ladder`** / **`LOOM-effects`.** A queued lease is worked on,
    /// and that way out names the one effect.
    #[test]
    fn looms_ladder_runner_queued_lease_is_worked_on_by_the_effect() -> Result<(), String> {
        assert_eq!(
            way_out(&table()?, &record_in("queued", &[], &[]), None, &(), 0),
            moved("queued", "working", &[WORK])
        );
        Ok(())
    }

    /// **`LOOM-timeout`.** A lease being worked on waits, and is abandoned
    /// once it has waited as long as the definition says and not before.
    #[test]
    fn looms_timeout_runner_working_lease_is_abandoned_after_its_patience() -> Result<(), String> {
        let table = parts(Duration::from_millis(20))?.table;
        let lease = record_in("working", &[], &[]);
        let after = |waited: u64| Times::at(1_000 + waited).entered(1_000);

        assert_eq!(way_out(&table, &lease, None, &(), after(19)), WayOut::Stays);
        assert_eq!(
            way_out(&table, &lease, None, &(), after(20)),
            moved("working", "abandoned", &[])
        );
        Ok(())
    }

    /// **`LOOM-input`.** A lease being worked on is replied to by what the
    /// command gave as its result, done or failed, and by no other record. A queued
    /// lease does not listen: it is worked on. A `work-failed` that no leaf
    /// gave is not the host's failure, and moves nothing (`LOOM-failed`).
    #[test]
    fn looms_input_runner_working_lease_listens_for_the_commands_result() -> Result<(), String> {
        let table = table()?;
        let lease = record_in("working", &["a"], &[]);

        for result in ["worked", "work-failed"] {
            let given = arriving(result);
            assert_eq!(
                way_out(&table, &lease, Some(Input::from_leaf(&given, WORK)), &(), 0),
                moved("working", "ended", &[]),
                "{result}"
            );
        }
        assert_eq!(
            way_out(&table, &lease, Some(Input::new(&arriving("lease"))), &(), 0),
            WayOut::Stays
        );
        let posted = arriving("work-failed");
        assert_eq!(
            way_out(&table, &lease, Some(Input::new(&posted)), &(), 0),
            WayOut::Stays
        );
        Ok(())
    }

    /// **`LOOM-guard`.** A reported result is finished when every red test
    /// it names is reported green, and unfinished when one is not.
    #[test]
    fn looms_guard_runner_reported_result_is_finished_only_with_its_tests_green()
    -> Result<(), String> {
        let table = table()?;

        for (red, green) in [(vec![], vec![]), (vec!["a", "b"], vec!["b", "a", "c"])] {
            assert_eq!(
                way_out(&table, &record_in("reported", &red, &green), None, &(), 0),
                moved("reported", "finished", &[])
            );
        }
        assert_eq!(
            way_out(
                &table,
                &record_in("reported", &["a", "b"], &["a"]),
                None,
                &(),
                0
            ),
            moved("reported", "unfinished", &[])
        );
        Ok(())
    }

    /// **`LOOM-ladder`.** The ends have no way out, by the clock or by an
    /// result that arrives late.
    #[test]
    fn looms_ladder_runner_ends_have_no_way_out() -> Result<(), String> {
        let table = table()?;
        let late = arriving("worked");
        for state in ["ended", "abandoned", "finished", "unfinished", "failed"] {
            for input in [None, Some(Input::new(&late))] {
                assert_eq!(
                    way_out(
                        &table,
                        &record_in(state, &[], &[]),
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
}
