//! A run declares its answers (decision 0016).
//!
//! **`LOOM-construct`.** A way out that runs an effect names the effect and
//! the answers its command may give. The definition keeps each run with its
//! answers, the table each effect in the order written, and the JSON
//! document says the same as the builder.

use std::error::Error;

use loom_engine::construct::{ConstructionError, Loom, LoomParts, Run};
use loom_engine::define::{Definition, arrived, failed, input, minutes};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// The decision's example, as it is written there.
#[rustfmt::skip]
fn landing() -> Definition {
    let limit = minutes(10);
    Loom::define("landing")
        .entry("queued")
        .state("queued")
            .go("checking").run("check", ["checked"])
        .state("checking")
            .when(arrived("checked").and(input("green"))).go("landing").run("land", ["landed", "refused"])
            .when(arrived("checked")).go("rejected")
            .when(failed("check")).go("queued")
            .after(limit).go("queued")
        .state("landing")
            .when(arrived("landed")).go("landed")
            .when(arrived("refused")).go("rejected")
            .when(failed("land")).go("queued")
        .consumes("change")
}

/// The parts of `definition`, or its faults as one message.
fn parts(definition: Definition) -> Result<LoomParts<Value>, String> {
    definition
        .parts()
        .map_err(|errors: Vec<ConstructionError>| format!("{errors:?}"))
}

fn run(effect: &str, answers: &[&str]) -> Run {
    Run {
        effect: effect.to_string(),
        answers: answers.iter().map(|answer| (*answer).to_string()).collect(),
    }
}

/// **`LOOM-construct`.** Each run is kept with the answers it declares, in
/// the order the ways out are written, and the table's row runs its effect.
#[test]
fn looms_construct_a_run_keeps_its_answers() -> TestResult {
    let parts = parts(landing())?;

    assert_eq!(
        parts.runs,
        [
            run("check", &["checked"]),
            run("land", &["landed", "refused"])
        ]
    );
    let effects: Vec<(&str, &[String])> = parts
        .table
        .iter()
        .map(|row| (row.event.as_str(), row.effects.as_slice()))
        .filter(|(_, effects)| !effects.is_empty())
        .collect();
    assert_eq!(
        effects,
        [
            ("queued->checking", &["check".to_string()][..]),
            ("checking->landing", &["land".to_string()][..]),
        ]
    );
    Ok(())
}

/// **`LOOM-construct`.** A way out may run more than one effect, each in
/// the order written; one with no answers is not waited for and reads as
/// an empty list.
#[test]
fn looms_construct_a_way_out_runs_each_effect_in_order() -> TestResult {
    #[rustfmt::skip]
    let told: Definition = Loom::define("desk")
        .entry("new")
        .state("new")
            .go("told").run("stamp", []).run("tell", [])
        .into();

    let parts = parts(told.clone())?;
    assert_eq!(parts.runs, [run("stamp", &[]), run("tell", &[])]);
    assert_eq!(
        parts.table.first().map(|row| row.effects.clone()),
        Some(vec!["stamp".to_string(), "tell".to_string()])
    );

    let written: Value = serde_json::from_str(&told.to_json())?;
    assert_eq!(
        written["states"]["new"],
        json!([{
            "go": "told",
            "run": [
                { "effect": "stamp", "answers": [] },
                { "effect": "tell", "answers": [] }
            ]
        }])
    );
    Ok(())
}

/// **`LOOM-construct`.** The decision's example written as JSON is the one
/// the builder writes: a run is its effect and its answers, `failed` and
/// `and` are written in their own words, and reading it back gives the
/// same definition.
#[test]
fn looms_construct_a_run_is_written_in_json() -> TestResult {
    let built = landing();
    let written: Value = serde_json::from_str(&built.to_json())?;

    assert_eq!(
        written["states"]["queued"],
        json!([{ "go": "checking", "run": [{ "effect": "check", "answers": ["checked"] }] }])
    );
    assert_eq!(
        written["states"]["checking"][0],
        json!({
            "when": { "all": [{ "arrived": "checked" }, { "input": "green" }] },
            "go": "landing",
            "run": [{ "effect": "land", "answers": ["landed", "refused"] }]
        })
    );
    assert_eq!(
        written["states"]["checking"][2],
        json!({ "when": { "failed": "check" }, "go": "queued" })
    );

    let read = Definition::from_json(&built.to_json())?;
    assert_eq!(read, built);
    assert_eq!(parts(read)?.runs, parts(built)?.runs);
    Ok(())
}
