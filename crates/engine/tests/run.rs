//! A run declares its results (decision 0016).
//!
//! **`LOOM-construct`.** A way out that runs an effect names the effect and
//! the results its command may give. The definition keeps each run with its
//! results, the table each effect in the order written, and the JSON
//! document says the same as the builder.

use std::error::Error;

use loom_core::Expr;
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

fn run(effect: &str, results: &[&str]) -> Run {
    Run {
        effect: effect.to_string(),
        results: results.iter().map(|result| (*result).to_string()).collect(),
        sh: None,
    }
}

/// **`LOOM-construct`.** Each run is kept with the results it declares, in
/// the order the ways out are written, and the table's row runs its effect.
#[test]
fn looms_construct_a_run_keeps_its_results() -> TestResult {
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
/// the order written; one with no results is not waited for and reads as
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
        written["state"]["new"]["move"],
        json!([{
            "go": "told",
            "run": [
                { "effect": "stamp", "results": [] },
                { "effect": "tell", "results": [] }
            ]
        }])
    );
    Ok(())
}

/// **`LOOM-construct`.** The decision's example written as JSON is the one
/// the builder writes: a run is its effect and its results, `failed` and
/// `and` are written in their own words, and reading it back gives the
/// same definition.
#[test]
fn looms_construct_a_run_is_written_in_json() -> TestResult {
    let built = landing();
    let written: Value = serde_json::from_str(&built.to_json())?;

    assert_eq!(
        written["state"]["queued"]["move"],
        json!([{ "go": "checking", "run": [{ "effect": "check", "results": ["checked"] }] }])
    );
    assert_eq!(
        written["state"]["checking"]["move"][0],
        json!({
            "when": { "all": [{ "arrived": "checked" }, { "input": "green" }] },
            "go": "landing",
            "run": [{ "effect": "land", "results": ["landed", "refused"] }]
        })
    );
    assert_eq!(
        written["state"]["checking"]["move"][2],
        json!({ "when": { "failed": "check" }, "go": "queued" })
    );

    let read = Definition::from_json(&built.to_json())?;
    assert_eq!(read, built);
    assert_eq!(parts(read)?.runs, parts(built)?.runs);
    Ok(())
}

/// The faults of `definition`, or an error if it builds.
fn faults(definition: Definition) -> Result<Vec<ConstructionError>, String> {
    match definition.parts::<Value, ()>() {
        Ok(_) => Err("the definition built".to_string()),
        Err(errors) => Ok(errors),
    }
}

/// The faults of `definition` built, and of the same definition written as
/// JSON and read back: they are the same.
fn faults_both_ways(definition: Definition) -> Result<Vec<ConstructionError>, Box<dyn Error>> {
    let read = Definition::from_json(&definition.to_json())?;
    let built = faults(definition)?;
    assert_eq!(faults(read)?, built);
    Ok(built)
}

/// **`LOOM-construct`.** The decision's example builds into a loom, once a
/// host declares its two effects; so does it read from JSON.
#[test]
fn looms_construct_the_decisions_example_builds() -> TestResult {
    for definition in [landing(), Definition::from_json(&landing().to_json())?] {
        let mut parts = parts(definition)?;
        parts.manifest.endpoint = "http://landing.test".to_string();
        parts.effects = vec!["check".to_string(), "land".to_string()];
        let loom = Loom::new(parts).map_err(|errors| format!("{errors:?}"))?;
        assert_eq!(loom.runs().len(), 2);
    }
    Ok(())
}

/// **`LOOM-construct`.** An effect with no results is not waited for: the
/// state it leads to need not listen for anything, nor handle its failure.
#[test]
fn looms_construct_an_effect_not_waited_for_builds() -> TestResult {
    #[rustfmt::skip]
    let told: Definition = Loom::define("desk")
        .entry("new")
        .state("new")
            .go("told").run("tell", [])
        .state("told")
            .after(minutes(1)).go("closed")
        .into();

    parts(told.clone())?;
    parts(Definition::from_json(&told.to_json())?)?;
    Ok(())
}

/// **`LOOM-construct`.** A run whose result the state it leads to does not
/// wait for is refused, once for each result missing, naming the state, the
/// effect and the result. Built or read from JSON, the faults are the same.
#[test]
fn looms_construct_an_result_not_waited_for_is_refused() -> TestResult {
    #[rustfmt::skip]
    let deaf: Definition = Loom::define("landing")
        .entry("queued")
        .state("queued")
            .go("landing").run("land", ["landed", "refused"])
        .state("landing")
            .when(failed("land")).go("queued")
            .after(minutes(1)).go("queued")
        .into();

    let errors = faults_both_ways(deaf)?;
    let missing = |result: &str| ConstructionError::ResultNotWaitedFor {
        state: "landing".to_string(),
        effect: "land".to_string(),
        result: result.to_string(),
    };
    assert_eq!(errors, [missing("landed"), missing("refused")]);
    assert_eq!(
        missing("landed").to_string(),
        "state \"landing\": a way out into it runs \"land\", which may result \"landed\", \
         and no way out of \"landing\" waits for it; add `when(arrived(\"landed\"))` there, \
         or take \"landed\" off the results of \"land\""
    );
    Ok(())
}

/// A definition whose state `b` is led to by a run of `ask` whose result is
/// `told`, and leaves `b` when `condition` holds or `ask` failed.
fn waiting(condition: Expr) -> Definition {
    #[rustfmt::skip]
    let definition = Loom::define("x")
        .entry("a")
        .state("a")
            .go("b").run("ask", ["told"])
        .state("b")
            .when(condition).go("c")
            .when(failed("ask")).go("a")
        .into();
    definition
}

/// **`LOOM-construct`.** A result is waited for wherever `arrived` stands
/// in a `when`, inside `all` or `any` too; not under a `not`, and not in
/// an `unless`, which are open when it has not arrived.
#[test]
fn looms_construct_an_result_is_waited_for_inside_all_or_any() -> TestResult {
    parts(waiting(arrived("told").and(input("ok"))))?;
    parts(waiting(Expr::Any(vec![input("ok"), arrived("told")])))?;
    let not_waited = [ConstructionError::ResultNotWaitedFor {
        state: "b".to_string(),
        effect: "ask".to_string(),
        result: "told".to_string(),
    }];
    assert_eq!(
        faults_both_ways(waiting(Expr::negate(arrived("told"))))?,
        not_waited
    );

    #[rustfmt::skip]
    let unless: Definition = Loom::define("x")
        .entry("a")
        .state("a")
            .go("b").run("ask", ["told"])
        .state("b")
            .unless(arrived("told")).go("c")
            .when(failed("ask")).go("a")
        .into();
    assert_eq!(faults_both_ways(unless)?, not_waited);
    Ok(())
}

/// **`LOOM-construct`.** A run whose effect's failure the state it leads
/// to does not handle is refused, naming the state and the effect. Two
/// ways out into the same state running the same effect say it once.
#[test]
fn looms_construct_a_failure_not_handled_is_refused() -> TestResult {
    #[rustfmt::skip]
    let stuck: Definition = Loom::define("checks")
        .entry("queued")
        .entry("again")
        .state("queued")
            .go("checking").run("check", ["checked"])
        .state("again")
            .go("checking").run("check", ["checked"])
        .state("checking")
            .when(arrived("checked")).go("done")
        .into();

    let unhandled = ConstructionError::FailureNotHandled {
        state: "checking".to_string(),
        effect: "check".to_string(),
    };
    assert_eq!(faults_both_ways(stuck)?, std::slice::from_ref(&unhandled));
    assert_eq!(
        unhandled.to_string(),
        "state \"checking\": a way out into it runs \"check\", and no way out of \"checking\" \
         waits for `failed(\"check\")`; add one there, so a record is not left waiting when \
         the command of \"check\" breaks"
    );
    Ok(())
}

/// **`LOOM-construct`.** A condition that waits for an arrival nothing can
/// cause is refused: a record type no run declares as a result and the
/// definition does not consume, under a `not` or in an `unless` too, and
/// the failure of an effect no way out runs. A consumed type may be waited
/// for.
#[test]
fn looms_construct_an_arrival_nothing_causes_is_refused() -> TestResult {
    #[rustfmt::skip]
    let hoping = Loom::define("hoping")
        .entry("waiting")
        .state("waiting")
            .when(arrived("letter")).go("read")
            .when(arrived("parcel")).go("opened")
            .unless(arrived("postcard")).go("waiting")
        .state("read")
            .when(Expr::negate(failed("post"))).go("waiting")
        .consumes("parcel");

    let errors = faults_both_ways(hoping)?;
    let nothing = |record_type: &str| ConstructionError::NothingCausesArrival {
        state: "waiting".to_string(),
        record_type: record_type.to_string(),
    };
    let never_run = ConstructionError::NoWayOutRunsEffect {
        state: "read".to_string(),
        effect: "post".to_string(),
    };
    assert_eq!(
        errors,
        [nothing("letter"), nothing("postcard"), never_run.clone()]
    );
    assert_eq!(
        nothing("letter").to_string(),
        "state \"waiting\": a way out waits for \"letter\" to arrive, and nothing can cause \
         one; declare \"letter\" as a result of a run, or say the definition consumes it"
    );
    assert_eq!(
        never_run.to_string(),
        "state \"read\": a way out waits for `failed(\"post\")`, and no way out runs \"post\"; \
         run it, or name the effect that is run"
    );
    Ok(())
}

/// **`LOOM-construct`.** An effect run on two ways out declares the same
/// results on both: the host reads a command's result against one list,
/// and its status picks by position in it. Two lists that differ are
/// refused, naming the effect and both lists; the same list twice builds.
#[test]
fn looms_construct_runs_of_one_effect_that_disagree_are_refused() -> TestResult {
    #[rustfmt::skip]
    let twice = |second: [&'static str; 2]| -> Definition {
        Loom::define("twice")
            .entry("new")
            .state("new")
                .when(input("urgent")).go("checking").run("check", ["green", "red"])
                .otherwise().go("checking").run("check", second)
            .state("checking")
                .when(arrived("green")).go("done")
                .when(arrived("red")).go("done")
                .when(failed("check")).go("done")
            .into()
    };

    parts(twice(["green", "red"]))?;
    let errors = faults_both_ways(twice(["red", "green"]))?;
    let disagree = ConstructionError::RunsDisagree {
        effect: "check".to_string(),
        first: vec!["green".to_string(), "red".to_string()],
        other: vec!["red".to_string(), "green".to_string()],
    };
    assert_eq!(errors, std::slice::from_ref(&disagree));
    assert_eq!(
        disagree.to_string(),
        "effect \"check\" is run declaring [\"green\", \"red\"], and run again declaring \
         [\"red\", \"green\"]; an effect's results are the same wherever it is run"
    );
    Ok(())
}

/// **`LOOM-construct`.** A run may carry its command (decision 0017):
/// `.run("check", ["green", "red"]).sh("./check")` is written
/// `{ "effect": "check", "results": ["green", "red"], "sh": "./check" }`,
/// and read back the same. A run that carries none writes no `sh`, and an
/// `sh` written on a way out that runs nothing says nothing.
#[test]
fn looms_construct_a_run_carries_its_command() -> TestResult {
    #[rustfmt::skip]
    let built = Loom::define("checker")
        .entry("asked")
        .state("asked")
            .go("checking").run("check", ["green", "red"]).sh("./check")
        .state("checking")
            .when(arrived("green")).go("green")
            .when(arrived("red")).go("red")
            .when(failed("check")).go("asked").sh("ignored")
        .consumes("question");
    let written: Value = serde_json::from_str(&built.to_json())?;

    assert_eq!(
        written["state"]["asked"]["move"],
        json!([{
            "go": "checking",
            "run": [{ "effect": "check", "results": ["green", "red"], "sh": "./check" }]
        }])
    );
    let read = Definition::from_json(&built.to_json())?;
    assert_eq!(read, built);
    let mut carried = run("check", &["green", "red"]);
    carried.sh = Some("./check".to_string());
    assert_eq!(parts(read)?.runs, [carried]);
    Ok(())
}
