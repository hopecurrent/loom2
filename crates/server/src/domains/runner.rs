//! The runner loom domain: leases become work results.
//!
//! The dev loom hands work out as a `lease` and waits for a `work-result`
//! (decision 0004). This loom is what answers: it takes a lease, has the
//! work done, checks what came back, and produces the result. It is a loom
//! like any other, and nothing in the dev loom knows it is this one.
//!
//! The loom does none of the work itself. Leaving `queued` names one effect,
//! [`WORK`], and its host carries that out by running the command it was
//! given for it (`--run work=<command>`). Which command, and so which agent
//! and which model, is the host's configuration: no row here names one.
//!
//! What the command answers arrives from the host (`LOOM-entry`): `work-done`
//! places the lease in `reported`, with what the command reported merged
//! over it, and `work-failed` places it in `failed`. A report is this loom's
//! to check: the lease is `finished`, which produces the `work-result`, only
//! when every red test it was handed is reported green.
//!
//! A lease that is `failed` or `abandoned` produces nothing. The dev loom
//! hears nothing, its lease runs out, and the work is claimed again, which
//! arrives here as the same lease once more and is placed in `queued`.

use std::time::Duration;

use loom_core::{Expr, Stateful};
use serde::{Deserialize, Serialize};

use crate::construct::Loom;
use crate::define::{Carries, Definition, minutes};

/// The effect that does the work. The host is told the command for it.
pub const WORK: &str = "work";

/// How long the work may take before the runner gives it up, unless
/// [`definition`] is told otherwise.
pub const PATIENCE: Duration = minutes(30);

/// A lease as the runner holds it: the work handed out, and what the work
/// command reported back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeasedWork {
    /// The ID of the work item leased.
    pub id: String,
    /// Current DFA state: queued, working, reported, finished, failed, or
    /// abandoned.
    pub state: String,
    /// The repository the work is done in.
    #[serde(default)]
    pub repository: Option<String>,
    /// The commit the work starts from.
    #[serde(default)]
    pub base: Option<String>,
    /// Where in the repository the brief for the work is.
    #[serde(default)]
    pub brief_path: Option<String>,
    /// Path prefixes the work may modify.
    #[serde(default)]
    pub allowed_paths: Vec<String>,
    /// Tests that must go from red to green: each is a command, run in the
    /// repository.
    #[serde(default)]
    pub red_tests: Vec<String>,
    /// When the dev loom's lease runs out, in Unix milliseconds.
    #[serde(default)]
    pub lease_expiry: u64,
    /// The branch the work was pushed to, once reported.
    #[serde(default)]
    pub branch: Option<String>,
    /// The commit at the head of that branch.
    #[serde(default)]
    pub head: Option<String>,
    /// The commit the red tests were run on top of.
    #[serde(default)]
    pub tested_on: Option<String>,
    /// The files the work changed.
    #[serde(default)]
    pub changed_files: Vec<String>,
    /// The red tests that passed after the work.
    #[serde(default)]
    pub green_tests: Vec<String>,
    /// Why the work command failed, when it did.
    #[serde(default)]
    pub failure_reason: Option<String>,
}

impl Stateful for LeasedWork {
    fn state(&self) -> &str {
        &self.state
    }

    fn set_state(&mut self, new_state: String) {
        self.state = new_state;
    }
}

/// **`LOOM-guard`.** The runner's gate: every red test the lease names is
/// reported green. The error names the ones that are not.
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
/// A `queued` lease is worked on at once: the way out names the effect
/// [`WORK`], and the loom then waits in `working`. Its only way out of there
/// by the table is having waited `patience` ([`PATIENCE`], unless a test
/// wants less), so a command that never answers does not hold a lease for
/// ever. `finished`, `failed` and `abandoned` have no way out: a lease is
/// parked there until the dev loom hands the work out again.
///
/// It consumes the dev loom's `lease` and, from its own host, what the work
/// command answered. It produces a `work-result` for each lease that
/// finishes.
///
/// A `work-result` carries what the work command reported, and nothing the
/// dev loom decides for itself: the dev loom merges what arrives over its
/// work item, so a result that carried the lease's `red_tests` or
/// `allowed_paths` back would be a runner rewriting the gate it is checked
/// by. The `work` effect carries the lease as the runner holds it.
#[rustfmt::skip]
pub fn definition(patience: Duration) -> Definition {
    let reported = Carries::fields([
        "branch", "head", "tested_on", "green_tests", "changed_files",
    ]);

    Loom::define("runner")
        .gate("red tests reported green")
        .enters_at("queued")
        .state("queued")
            .go("working").effects([WORK])
        .state("working")
            .after(patience).go("abandoned")
        .state("reported")
            .when(tests_are_green()).go("finished")
            .otherwise().go("failed")
        .enters_as("host", "work-done", "reported")
        .enters_as("host", "work-failed", "failed")
        .consumes("lease")
        .consumes("work-done")
        .consumes("work-failed")
        .produces("work-result").carrying(reported).on_entering("finished")
}

#[cfg(test)]
mod tests {
    use loom_core::{Times, Transition, WayOut, way_out};

    use super::*;
    use crate::construct::{ConstructionError, LoomParts};

    fn parts(patience: Duration) -> Result<LoomParts<LeasedWork>, String> {
        definition(patience)
            .parts()
            .map_err(|errors| format!("{errors:?}"))
    }

    fn table() -> Result<Vec<Transition<LeasedWork>>, String> {
        Ok(parts(PATIENCE)?.table)
    }

    fn lease_in(state: &str, red: &[&str], green: &[&str]) -> LeasedWork {
        let named = |tests: &[&str]| tests.iter().map(|test| (*test).to_string()).collect();
        LeasedWork {
            id: "wi-1".to_string(),
            state: state.to_string(),
            repository: None,
            base: None,
            brief_path: None,
            allowed_paths: Vec::new(),
            red_tests: named(red),
            lease_expiry: 0,
            branch: None,
            head: None,
            tested_on: None,
            changed_files: Vec::new(),
            green_tests: named(green),
            failure_reason: None,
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
        let located = |mut parts: LoomParts<LeasedWork>| {
            parts.manifest.endpoint = "http://runner.test".to_string();
            parts
        };

        let mut with_adapter = located(parts(PATIENCE)?);
        with_adapter.effects = vec![WORK.to_string()];
        let loom = Loom::new(with_adapter).map_err(|errors| format!("{errors:?}"))?;
        assert_eq!(loom.manifest().name, "runner");
        assert_eq!(
            loom.manifest().consumes,
            ["lease", "work-done", "work-failed"]
        );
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
            way_out(&table()?, &lease_in("queued", &[], &[]), &(), 0),
            moved("queued", "working", &[WORK])
        );
        Ok(())
    }

    /// **`LOOM-timeout`.** A lease being worked on waits, and is abandoned
    /// once it has waited as long as the definition says and not before.
    #[test]
    fn looms_timeout_runner_working_lease_is_abandoned_after_its_patience() -> Result<(), String> {
        let table = parts(Duration::from_millis(20))?.table;
        let lease = lease_in("working", &[], &[]);
        let after = |waited: u64| Times::at(1_000 + waited).entered(1_000);

        assert_eq!(way_out(&table, &lease, &(), after(19)), WayOut::Stays);
        assert_eq!(
            way_out(&table, &lease, &(), after(20)),
            moved("working", "abandoned", &[])
        );
        Ok(())
    }

    /// **`LOOM-guard`.** A reported lease is finished when every red test is
    /// reported green, and failed when one is not.
    #[test]
    fn looms_guard_runner_reported_lease_is_finished_only_with_its_tests_green()
    -> Result<(), String> {
        let table = table()?;

        for (red, green) in [(vec![], vec![]), (vec!["a", "b"], vec!["b", "a", "c"])] {
            assert_eq!(
                way_out(&table, &lease_in("reported", &red, &green), &(), 0),
                moved("reported", "finished", &[])
            );
        }
        assert_eq!(
            way_out(&table, &lease_in("reported", &["a", "b"], &["a"]), &(), 0),
            moved("reported", "failed", &[])
        );
        Ok(())
    }

    /// **`LOOM-ladder`.** `finished`, `failed` and `abandoned` have no way
    /// out.
    #[test]
    fn looms_ladder_runner_ends_have_no_way_out() -> Result<(), String> {
        let table = table()?;
        for state in ["finished", "failed", "abandoned"] {
            assert_eq!(
                way_out(
                    &table,
                    &lease_in(state, &[], &[]),
                    &(),
                    Times::at(u64::MAX).entered(0)
                ),
                WayOut::Stays,
                "state {state}"
            );
        }
        Ok(())
    }
}
