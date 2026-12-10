//! The runner example, `examples/definitions/runner.json`: its table, read
//! with `way_out()`, and its one effect.

mod example;

use std::error::Error;
use std::time::Duration;

use loom_core::{Envelope, Input, Times, Transition, WayOut, way_out};
use loom_engine::construct::{ConstructionError, Loom, LoomParts};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// The effect that does the work.
const WORK: &str = "work";

/// How long the runner waits for its work in the example.
const PATIENCE: Duration = example::THIRTY_MINUTES;

/// The runner example's parts, waiting `patience` for its work.
fn parts(patience: Duration) -> Result<LoomParts<Value>, Box<dyn Error>> {
    Ok(example::definition_with("runner", patience)?
        .parts("runner")
        .map_err(|errors| format!("{errors:?}"))?)
}

fn table() -> Result<Vec<Transition<Value>>, Box<dyn Error>> {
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
fn looms_construct_runner_is_a_loom_when_its_effect_has_an_adapter() -> TestResult {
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
fn looms_ladder_runner_queued_lease_is_worked_on_by_the_effect() -> TestResult {
    assert_eq!(
        way_out(&table()?, &record_in("queued", &[], &[]), None, &(), 0),
        moved("queued", "working", &[WORK])
    );
    Ok(())
}

/// **`LOOM-timeout`.** A lease being worked on waits, and is abandoned
/// once it has waited as long as the definition says and not before.
#[test]
fn looms_timeout_runner_working_lease_is_abandoned_after_its_patience() -> TestResult {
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
fn looms_input_runner_working_lease_listens_for_the_commands_result() -> TestResult {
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
fn looms_guard_runner_reported_result_is_finished_only_with_its_tests_green() -> TestResult {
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
fn looms_ladder_runner_ends_have_no_way_out() -> TestResult {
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
