//! The dev example, `examples/definitions/dev.json`: its table, read with
//! `way_out()`, and its guards.

mod example;

use std::error::Error;
use std::time::Duration;

use loom_core::{Envelope, Expr, Input, Times, Transition, WayOut, way_out};
use loom_engine::construct::LoomParts;
use loom_engine::define::Definition;
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// How long a lease lasts in the example: thirty minutes.
const LEASE: Duration = example::THIRTY_MINUTES;

/// The table `definition` builds.
fn table_of(definition: Definition) -> Result<Vec<Transition<Value>>, String> {
    definition
        .parts("dev")
        .map(|parts: LoomParts<Value>| parts.table)
        .map_err(|errors| format!("{errors:?}"))
}

/// The dev example's table, with leases of [`LEASE`].
fn table() -> Result<Vec<Transition<Value>>, Box<dyn Error>> {
    Ok(table_of(example::definition("dev")?)?)
}

/// What replies to a work item: the condition on a `queued` work item's
/// first way out.
fn passing_result() -> std::io::Result<Expr> {
    example::condition("dev", "queued", 0)
}

/// The finish gate a `returned` work-result passes on its own fields.
fn finish_expr() -> std::io::Result<Expr> {
    example::condition("dev", "returned", 0)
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

/// **`LOOM-ladder`.** A queued work item is claimed, with nothing naming
/// the move; a leased one waits while its lease stands, and is queued
/// again once it has been leased for the lease length and not a
/// millisecond before.
#[test]
fn looms_ladder_dev_work_item_is_claimed_and_its_lease_runs_out() -> TestResult {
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
fn looms_input_dev_work_item_listens_for_its_result_and_then_for_ci() -> TestResult {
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
fn looms_input_dev_work_item_moves_only_on_a_result_that_passes() -> TestResult {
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
fn looms_guard_passing_result_names_what_failed() -> TestResult {
    let passing_result = passing_result()?;
    let reason = |result: Value| {
        let input = saying("work-result", result);
        passing_result.check_with(&item_in("leased"), Some(Input::new(&input)), None, 0)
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
        passing_result.check(&item_in("leased"), 0),
        Some("no `work-result` arrived".to_string())
    );
    Ok(())
}

/// **`LOOM-input`.** `done` has no way out: a reply that arrives late
/// leaves a work item `done`. Neither have the states the other records
/// end in, or are held in.
#[test]
fn looms_input_dev_done_and_the_ends_listen_for_nothing() -> TestResult {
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
fn looms_guard_dev_work_result_gates_itself_on_its_own_fields() -> TestResult {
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
fn looms_guard_finish_expr_names_what_failed() -> TestResult {
    let finish_expr = finish_expr()?;
    let reason = |result: Value| finish_expr.check(&result, 0);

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
    Ok(())
}

/// **`LOOM-ladder`.** The lease is as long as the definition writes it:
/// with a lease of 20 milliseconds, a leased item is queued again after 20.
#[test]
fn looms_ladder_dev_lease_is_as_long_as_the_definition_says() -> TestResult {
    let table = table_of(example::definition_with("dev", Duration::from_millis(20))?)?;
    let item = item_in("leased");

    assert_eq!(way_out(&table, &item, None, &(), after(19)), WayOut::Stays);
    assert_eq!(
        way_out(&table, &item, None, &(), after(20)),
        moved("leased", "queued")
    );
    Ok(())
}
