//! **`LOOM-guard`.** Expressions: the blocks a guard or a condition is built
//! from, evaluated against a record read as JSON, the time now and the time
//! the record entered its state.

use loom_core::{Envelope, Expr, Guard, Input, Op, Times, failure_type};
use serde::{Serialize, Serializer};
use serde_json::{Value, json};

fn record() -> Value {
    json!({
        "state": "running",
        "fence": 100,
        "ratio": 1.5,
        "ready": true,
        "stale": false,
        "red": ["login", "signup"],
        "green": ["login"],
        "files": ["src/a.rs", "docs/b.md"],
        "paths": ["src/"],
        "mixed": ["src/a.rs", 7],
        "numbers": [1, 2],
    })
}

fn compare(op: Op, left: Expr, right: Expr) -> Option<String> {
    Expr::compare(op, left, right).check(&record(), 0)
}

/// A record that cannot be read as JSON.
struct Unreadable;

impl Serialize for Unreadable {
    fn serialize<S: Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("no JSON form"))
    }
}

/// **`LOOM-guard`.** An expression naming a field the record does not have is
/// an error message, not a panic.
#[test]
fn looms_guard_expr_missing_field_is_an_error() {
    let expr = Expr::compare(Op::Eq, Expr::field("absent"), Expr::literal(1));

    assert_eq!(
        expr.check(&record(), 0),
        Some("the record has no field `absent`".to_string())
    );
    assert_eq!(
        expr.check(&json!("not an object"), 0),
        Some("the record has no field `absent`".to_string())
    );
}

/// **`LOOM-guard`.** A value of the wrong type is an error message.
#[test]
fn looms_guard_expr_wrong_type_is_an_error() {
    let ordered = compare(Op::Lt, Expr::field("state"), Expr::field("fence"));
    assert_eq!(
        ordered,
        Some("\"running\" and 100 cannot be ordered".to_string())
    );

    let not_a_list = Expr::subset(Expr::field("fence"), Expr::field("green"), "missing");
    assert_eq!(
        not_a_list.check(&record(), 0),
        Some("`fence` is 100, not a list".to_string())
    );
    let not_a_list = Expr::subset(Expr::field("red"), Expr::field("state"), "missing");
    assert_eq!(
        not_a_list.check(&record(), 0),
        Some("`state` is \"running\", not a list".to_string())
    );

    let not_strings = Expr::prefixed(Expr::field("mixed"), Expr::field("paths"), "outside");
    assert_eq!(
        not_strings.check(&record(), 0),
        Some("`mixed` holds 7, not a string".to_string())
    );
    let not_strings = Expr::prefixed(Expr::field("files"), Expr::field("numbers"), "outside");
    assert_eq!(
        not_strings.check(&record(), 0),
        Some("`numbers` holds 1, not a string".to_string())
    );

    assert_eq!(
        Expr::field("fence").check(&record(), 0),
        Some("`fence` is 100, not true or false".to_string())
    );
}

/// **`LOOM-guard`.** A field or a literal that is true passes; one that is
/// false is an error.
#[test]
fn looms_guard_expr_true_passes_and_false_errors() {
    assert_eq!(Expr::field("ready").check(&record(), 0), None);
    assert_eq!(Expr::literal(true).check(&record(), 0), None);
    assert_eq!(
        Expr::field("stale").check(&record(), 0),
        Some("`stale` is false".to_string())
    );
    assert_eq!(
        Expr::literal(false).check(&record(), 0),
        Some("false is false".to_string())
    );
}

/// **`LOOM-guard`.** Equality takes any two values.
#[test]
fn looms_guard_expr_compares_for_equality() {
    assert_eq!(
        compare(Op::Eq, Expr::field("state"), Expr::literal("running")),
        None
    );
    assert_eq!(
        compare(Op::Ne, Expr::field("state"), Expr::literal("queued")),
        None
    );
    assert_eq!(
        compare(Op::Eq, Expr::field("paths"), Expr::literal(json!(["src/"]))),
        None
    );
    assert_eq!(
        compare(Op::Eq, Expr::field("fence"), Expr::literal(100.0)),
        None
    );
    assert_eq!(
        compare(Op::Ne, Expr::field("fence"), Expr::literal(100.5)),
        None
    );
    assert_eq!(
        compare(Op::Eq, Expr::field("state"), Expr::literal(3)),
        Some("expected `state` == 3, got \"running\" and 3".to_string())
    );
    assert_eq!(
        compare(Op::Ne, Expr::field("fence"), Expr::literal(100)),
        Some("expected `fence` != 100, got 100 and 100".to_string())
    );
}

/// **`LOOM-guard`.** The ordering operators take two numbers or two strings.
#[test]
fn looms_guard_expr_compares_for_order() {
    let fence = || Expr::field("fence");

    assert_eq!(compare(Op::Lt, fence(), Expr::literal(101)), None);
    assert_eq!(compare(Op::Le, fence(), Expr::literal(100)), None);
    assert_eq!(compare(Op::Gt, fence(), Expr::literal(99)), None);
    assert_eq!(compare(Op::Ge, fence(), Expr::literal(100)), None);
    assert_eq!(compare(Op::Gt, fence(), Expr::literal(-1)), None);
    assert_eq!(compare(Op::Lt, Expr::field("ratio"), fence()), None);
    assert_eq!(
        compare(Op::Lt, Expr::literal("abc"), Expr::literal("abd")),
        None
    );

    assert_eq!(
        compare(Op::Lt, fence(), Expr::literal(100)),
        Some("expected `fence` < 100, got 100 and 100".to_string())
    );
    assert_eq!(
        compare(Op::Le, fence(), Expr::literal(99)),
        Some("expected `fence` <= 99, got 100 and 99".to_string())
    );
    assert_eq!(
        compare(Op::Gt, fence(), Expr::literal(100)),
        Some("expected `fence` > 100, got 100 and 100".to_string())
    );
    assert_eq!(
        compare(Op::Ge, fence(), Expr::literal(100.5)),
        Some("expected `fence` >= 100.5, got 100 and 100.5".to_string())
    );
}

/// **`LOOM-guard`.** Evaluation reads no clock but the `now` it is handed:
/// the same record gives a different result only when `now` differs.
#[test]
fn looms_guard_expr_reads_only_the_now_it_is_handed() {
    let expired = Expr::compare(Op::Gt, Expr::Now, Expr::field("fence"));

    assert_eq!(
        expired.check(&record(), 100),
        Some("expected now > `fence`, got 100 and 100".to_string())
    );
    assert_eq!(expired.check(&record(), 100), expired.check(&record(), 100));
    assert_eq!(expired.check(&record(), 101), None);
}

/// **`LOOM-guard`.** Every member of one list is in another; the error names
/// the members that are not.
#[test]
fn looms_guard_expr_subset_names_the_missing_members() {
    let green = Expr::subset(Expr::field("green"), Expr::field("red"), "not red");
    assert_eq!(green.check(&record(), 0), None);

    let red = Expr::subset(Expr::field("red"), Expr::field("green"), "still red");
    assert_eq!(
        red.check(&record(), 0),
        Some("still red: signup".to_string())
    );

    let numbers = Expr::subset(
        Expr::literal(json!([1, 3, "x"])),
        Expr::field("numbers"),
        "unknown",
    );
    assert_eq!(
        numbers.check(&record(), 0),
        Some("unknown: 3, x".to_string())
    );
}

/// **`LOOM-guard`.** Every member of one list starts with some member of
/// another; the error names the members that start with none.
#[test]
fn looms_guard_expr_prefixed_names_the_members_outside() {
    let inside = Expr::prefixed(
        Expr::literal(json!(["src/a.rs", "src/b/c.rs"])),
        Expr::field("paths"),
        "outside",
    );
    assert_eq!(inside.check(&record(), 0), None);

    let outside = Expr::prefixed(Expr::field("files"), Expr::field("paths"), "outside");
    assert_eq!(
        outside.check(&record(), 0),
        Some("outside: docs/b.md".to_string())
    );
}

/// **`LOOM-guard-all`.** `All` passes only when every expression passes, and
/// its error is the first one's.
#[test]
fn looms_guard_all_expr_errors_on_the_first_failure() {
    let pass = || Expr::literal(true);

    assert_eq!(Expr::All(vec![]).check(&record(), 0), None);
    assert_eq!(Expr::All(vec![pass(), pass()]).check(&record(), 0), None);
    assert_eq!(
        Expr::All(vec![pass(), Expr::field("stale"), Expr::literal(false)]).check(&record(), 0),
        Some("`stale` is false".to_string())
    );
}

/// **`LOOM-guard-any`.** `Any` passes when at least one expression passes.
#[test]
fn looms_guard_any_expr_passes_when_one_passes() {
    let any = Expr::Any(vec![Expr::field("stale"), Expr::field("ready")]);
    assert_eq!(any.check(&record(), 0), None);

    let none = Expr::Any(vec![Expr::field("stale"), Expr::literal(false)]);
    assert_eq!(none.check(&record(), 0), Some("false is false".to_string()));

    assert_eq!(
        Expr::Any(vec![]).check(&record(), 0),
        Some("no expression passed".to_string())
    );
}

/// **`LOOM-guard-not`.** `Not` turns pass into an error and an error into
/// pass.
#[test]
fn looms_guard_not_expr_inverts() {
    assert_eq!(
        Expr::negate(Expr::field("ready")).check(&record(), 0),
        Some("a condition holds that must not".to_string())
    );
    assert_eq!(Expr::negate(Expr::field("stale")).check(&record(), 0), None);
}

/// **`LOOM-guard-not`.** An expression that cannot be evaluated stays an
/// error under `Not` and under `Any`: a missing field never passes.
#[test]
fn looms_guard_not_expr_keeps_an_evaluation_error() {
    let missing = "the record has no field `absent`".to_string();

    assert_eq!(
        Expr::negate(Expr::field("absent")).check(&record(), 0),
        Some(missing.clone())
    );
    assert_eq!(
        Expr::Any(vec![Expr::field("absent"), Expr::field("ready")]).check(&record(), 0),
        Some(missing)
    );
}

/// **`LOOM-guard`.** A condition used where a value is needed is an error.
#[test]
fn looms_guard_expr_condition_is_not_a_value() {
    let nested = Expr::compare(Op::Eq, Expr::All(vec![]), Expr::literal(true));

    assert_eq!(
        nested.check(&record(), 0),
        Some("a condition was used where a value is needed".to_string())
    );

    let ordered = Expr::subset(Expr::All(vec![]), Expr::field("red"), "missing");
    let reason = ordered.check(&json!({"red": 1}), 0);
    assert_eq!(reason, Some("`red` is 1, not a list".to_string()));

    let strange = Expr::subset(Expr::literal(1), Expr::field("red"), "missing");
    assert_eq!(
        strange.check(&record(), 0),
        Some("1 is 1, not a list".to_string())
    );
    let strange = Expr::subset(Expr::Now, Expr::field("red"), "missing");
    assert_eq!(
        strange.check(&record(), 5),
        Some("now is 5, not a list".to_string())
    );
}

/// **`LOOM-guard`.** An expression becomes the guard of a transition for any
/// record that serialises, and replies as `check` does.
#[test]
fn looms_guard_expr_becomes_a_guard() {
    let guard: Guard<Value> =
        Expr::subset(Expr::field("red"), Expr::field("green"), "still red").into_guard();

    assert_eq!(
        guard(&record(), None, None, &(), Times::at(0)),
        Some("still red: signup".to_string())
    );
    assert_eq!(
        guard(
            &json!({"red": [], "green": []}),
            None,
            None,
            &(),
            Times::at(0)
        ),
        None
    );
    assert_eq!(
        guard(&json!({}), None, None, &(), Times::at(0)),
        Some("the record has no field `green`".to_string())
    );
}

/// **`LOOM-guard`.** A guard is handed the time now, so an expression that
/// asks for it works inside one: the same record passes or errors as the
/// time it is handed says.
#[test]
fn looms_guard_expr_guard_is_handed_the_time() {
    let expired: Guard<Value> = Expr::compare(Op::Gt, Expr::Now, Expr::field("fence")).into_guard();
    let leased = json!({"fence": 100});

    assert_eq!(
        expired(&leased, None, None, &(), Times::at(100)),
        Some("expected now > `fence`, got 100 and 100".to_string())
    );
    assert_eq!(expired(&leased, None, None, &(), Times::at(101)), None);
}

/// **`LOOM-guard`.** A record that has no JSON form is an error.
#[test]
fn looms_guard_expr_guard_needs_json() {
    let unreadable: Guard<Unreadable> = Expr::literal(true).into_guard();
    assert_eq!(
        unreadable(&Unreadable, None, None, &(), Times::at(0)),
        Some("the record cannot be read as JSON: no JSON form".to_string())
    );
}

/// **`LOOM-guard`.** As a condition an expression holds or does not; one that
/// cannot be evaluated does not hold.
#[test]
fn looms_guard_expr_holds_as_a_condition() {
    let expired = Expr::compare(Op::Gt, Expr::Now, Expr::field("fence"));

    assert!(!expired.holds(&record(), 100));
    assert!(expired.holds(&record(), 101));
    assert!(!expired.holds(&json!({}), 101));
    assert!(!Expr::literal(true).holds(&Unreadable, 0));
}

/// **`LOOM-guard`.** An expression is data: it survives a trip through JSON
/// unchanged.
#[test]
fn looms_guard_expr_round_trips_through_json() -> Result<(), serde_json::Error> {
    let expr = Expr::All(vec![
        Expr::subset(Expr::field("red"), Expr::field("green"), "still red"),
        Expr::prefixed(Expr::field("files"), Expr::field("paths"), "outside"),
        Expr::Any(vec![
            Expr::negate(Expr::compare(Op::Gt, Expr::Now, Expr::field("fence"))),
            Expr::field("stale"),
        ]),
        waited(60_000),
    ]);

    let parsed: Expr = serde_json::from_str(&serde_json::to_string(&expr)?)?;

    assert_eq!(parsed, expr);
    Ok(())
}

/// How long a record has been in its state, compared to `limit`.
fn waited(limit: u64) -> Expr {
    Expr::compare(Op::Ge, Expr::SinceEntered, Expr::literal(limit))
}

/// **`LOOM-guard`.** The time since a record entered its state is the time
/// now less the time of entry it is handed: a condition on it does not hold
/// before the duration has passed and holds from then on. It is counted
/// from the entry handed in, whatever the record itself says.
#[test]
fn looms_guard_expr_since_entered_before_and_after_a_duration() {
    let entered_at = 5_000;
    let at = |now: u64| Times::at(now).entered(entered_at);

    assert_eq!(
        waited(60).check(&record(), at(5_059)),
        Some("expected the time in this state >= 60, got 59 and 60".to_string())
    );
    assert_eq!(waited(60).check(&record(), at(5_060)), None);
    assert_eq!(waited(60).check(&record(), at(u64::MAX)), None);

    assert!(!waited(60).holds(&json!({}), at(5_059)));
    assert!(waited(60).holds(&json!({}), at(5_060)));
    assert!(waited(60).holds(&json!({"entered_at": 0}), at(5_060)));
    assert!(!waited(60).holds(&json!({"entered_at": 0}), at(5_059)));
}

/// **`LOOM-guard`.** A bare time is a record that has only just entered its
/// state, and so is one said to have entered after now: no time has passed
/// for either.
#[test]
fn looms_guard_expr_since_entered_is_nothing_for_a_record_just_entered() {
    assert_eq!(waited(0).check(&record(), 7_000), None);
    assert!(!waited(1).holds(&record(), 7_000));
    assert!(!waited(1).holds(&record(), Times::at(7_000).entered(9_000)));
    assert_eq!(Times::from(7_000), Times::at(7_000));
    assert_eq!(Times::at(7_000).entered(6_000).in_state(), 1_000);
}

/// **`LOOM-guard`.** The time in a state is a value, not a condition: used
/// as one it is an error that names it. A guard built from it is handed the
/// times a guard is handed.
#[test]
fn looms_guard_expr_since_entered_is_a_value_inside_a_guard() {
    assert_eq!(
        Expr::SinceEntered.check(&record(), Times::at(30).entered(10)),
        Some("the time in this state is 20, not true or false".to_string())
    );

    let timed_out: Guard<Value> = waited(60).into_guard();
    let at = Times::at(1_000);
    assert!(timed_out(&json!({}), None, None, &(), at.entered(941)).is_some());
    assert_eq!(
        timed_out(&json!({}), None, None, &(), at.entered(940)),
        None
    );
}

/// **`LOOM-guard`.** An expression is written in JSON to be read by a
/// person: each block under its own word, and the keys of a block in the
/// order they read.
#[test]
fn looms_guard_expr_is_written_in_json_by_its_words() -> Result<(), serde_json::Error> {
    let every_block = Expr::All(vec![
        Expr::subset(Expr::field("red"), Expr::field("green"), "still red"),
        Expr::prefixed(Expr::field("files"), Expr::field("paths"), "outside"),
        Expr::Any(vec![
            Expr::negate(Expr::compare(Op::Gt, Expr::Now, Expr::field("fence"))),
            Expr::field("stale"),
        ]),
        waited(60),
        Expr::compare(Op::Eq, Expr::field("state"), Expr::literal("running")),
        Expr::compare(Op::Ne, Expr::field("state"), Expr::literal(json!(null))),
        Expr::compare(Op::Lt, Expr::field("ratio"), Expr::literal(2)),
        Expr::compare(Op::Le, Expr::field("ratio"), Expr::literal(1.5)),
    ]);
    let written = json!({ "all": [
        { "subset": { "field": "red" }, "of": { "field": "green" }, "message": "still red" },
        { "prefixed": { "field": "files" }, "prefixes": { "field": "paths" }, "message": "outside" },
        { "any": [
            { "not": { "gt": [{ "now": true }, { "field": "fence" }] } },
            { "field": "stale" }
        ] },
        { "ge": [{ "since_entered": true }, 60] },
        { "eq": ["state", "running"] },
        { "ne": ["state", null] },
        { "lt": ["ratio", 2] },
        { "le": ["ratio", 1.5] }
    ] });

    assert_eq!(serde_json::to_value(&every_block)?, written);
    assert_eq!(serde_json::from_value::<Expr>(written)?, every_block);
    assert_eq!(
        serde_json::to_string(&Expr::subset(Expr::field("a"), Expr::field("b"), "m"))?,
        r#"{"subset":{"field":"a"},"of":{"field":"b"},"message":"m"}"#
    );
    Ok(())
}

/// **`LOOM-guard`.** JSON that is not an expression is not read, and the
/// error says what was expected.
#[test]
fn looms_guard_expr_json_that_is_not_one_is_refused_in_words() {
    let cases = [
        (json!("soon"), "an expression is an object"),
        (json!("now"), "an expression is an object"),
        (json!(7), "not 7"),
        (
            json!({}),
            "exactly one of field, input, arrived, failed, now, since_entered",
        ),
        (json!({ "field": "a", "input": "b" }), "exactly one of"),
        (
            json!({ "now": "yes" }),
            "`now` is written `true`, not \"yes\"",
        ),
        (
            json!({ "since_entered": false }),
            "`since_entered` is written `true`, not false",
        ),
        (json!({ "feild": "a" }), "exactly one of"),
        (
            json!({ "field": "a", "of": [] }),
            "unknown key `of` beside `field`",
        ),
        (json!({ "field": 3 }), "`field` is a field's name, not 3"),
        (json!({ "input": 3 }), "`input` is a field's name, not 3"),
        (
            json!({ "arrived": [] }),
            "`arrived` is a record type, not []",
        ),
        (
            json!({ "arrived": "reply", "input": "a" }),
            "exactly one of",
        ),
        (
            json!({ "failed": 3 }),
            "`failed` is an effect's name, not 3",
        ),
        (
            json!({ "failed": "check", "arrived": "checked" }),
            "exactly one of",
        ),
        (
            json!({ "eq": ["a"] }),
            "`eq` compares exactly two: a field's name, then a value",
        ),
        (json!({ "eq": ["a", 1, 1] }), "exactly two"),
        (
            json!({ "ge": "now" }),
            "`ge` is a list of a field's name, then a value",
        ),
        (json!({ "ge": [3, "size"] }), "an expression is an object"),
        (
            json!({ "ge": ["size", { "field": 3 }] }),
            "`field` is a field's name",
        ),
        (json!({ "all": { "field": "a" } }), "`all` is a list"),
        (json!({ "any": ["never"] }), "an expression is"),
        (json!({ "not": 1 }), "an expression is"),
        (
            json!({ "subset": { "field": "a" }, "message": "m" }),
            "`subset` needs `of` beside it",
        ),
        (
            json!({ "subset": { "field": "a" }, "of": { "field": "b" } }),
            "`subset` needs `message` beside it",
        ),
        (
            json!({ "prefixed": { "field": "a" }, "prefixes": { "field": "b" }, "message": 4 }),
            "`message` is words, not 4",
        ),
        (
            json!({ "prefixed": { "field": "a" }, "of": { "field": "b" }, "message": "m" }),
            "unknown key `of` beside `prefixed`",
        ),
    ];

    for (json, says) in cases {
        let error = serde_json::from_value::<Expr>(json.clone())
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains(says), "{json}: {error:?}");
    }
}

/// A record of `record_type` that arrived, carrying `record`.
fn arriving(record_type: &str, record: Value) -> Envelope {
    Envelope {
        input: None,
        id: "reply-1".to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: "elsewhere".to_string(),
        produced_at: 1_000,
        depends_on: vec!["r1".to_string()],
        record,
    }
}

/// **`LOOM-input`.** "A record of this type arrived" passes when the input
/// is one, and only then: another type does not pass, and with no input
/// nothing arrived. Its negation holds exactly where it does not.
#[test]
fn looms_input_arrived_passes_only_for_an_input_of_that_type() {
    let arrived = Expr::arrived("reply");
    let reply = arriving("reply", json!({}));
    let other = arriving("notice", json!({}));

    assert_eq!(
        arrived.check_with(&record(), Some(Input::new(&reply)), None, 0),
        None
    );
    assert_eq!(
        arrived.check_with(&record(), Some(Input::new(&other)), None, 0),
        Some("a `notice` arrived, not a `reply`".to_string())
    );
    assert_eq!(
        arrived.check_with(&record(), None, None, 0),
        Some("no `reply` arrived".to_string())
    );
    assert_eq!(
        arrived.check(&record(), 0),
        Some("no `reply` arrived".to_string())
    );
    assert!(!arrived.holds(&record(), 0));

    let nothing_arrived = Expr::negate(arrived);
    assert_eq!(nothing_arrived.check(&record(), 0), None);
    assert!(
        nothing_arrived
            .check_with(&record(), Some(Input::new(&reply)), None, 0)
            .is_some()
    );
}

/// **`LOOM-input`.** A condition reads a field of the input beside the
/// record's own: here every red test of the record is green in the input.
/// With no input, or an input without the field, there is nothing to read,
/// which is an error message and not a pass, under a negation too.
#[test]
fn looms_input_field_of_the_input_is_read_beside_the_records_own() {
    let green = Expr::subset(Expr::field("red"), Expr::input("green"), "still red");
    let all_green = arriving("reply", json!({ "green": ["signup", "login"] }));
    let one_green = arriving("reply", json!({ "green": ["login"] }));
    let no_field = arriving("reply", json!({}));

    assert_eq!(
        green.check_with(&record(), Some(Input::new(&all_green)), None, 0),
        None
    );
    assert_eq!(
        green.check_with(&record(), Some(Input::new(&one_green)), None, 0),
        Some("still red: signup".to_string())
    );
    assert_eq!(
        green.check_with(&record(), Some(Input::new(&no_field)), None, 0),
        Some("the input has no field `green`".to_string())
    );
    assert_eq!(
        green.check(&record(), 0),
        Some("nothing arrived, so there is no input `green`".to_string())
    );
    assert!(Expr::negate(green).check(&record(), 0).is_some());

    // A field of the input that is true or false is a condition by itself,
    // and one that is neither says so by its name.
    let ok = arriving("reply", json!({ "ok": true, "count": 2 }));
    assert_eq!(
        Expr::input("ok").check_with(&record(), Some(Input::new(&ok)), None, 0),
        None
    );
    assert_eq!(
        Expr::input("count").check_with(&record(), Some(Input::new(&ok)), None, 0),
        Some("the input's `count` is 2, not true or false".to_string())
    );
}

/// **`LOOM-input`.** A guard made from an expression is handed the input, and
/// the two blocks are written in JSON under their own words.
#[test]
fn looms_input_guard_is_handed_the_input_and_the_blocks_are_written_by_their_words()
-> Result<(), serde_json::Error> {
    let listening = Expr::All(vec![
        Expr::arrived("reply"),
        Expr::compare(Op::Eq, Expr::input("about"), Expr::field("state")),
    ]);
    let guard: Guard<Value> = listening.clone().into_guard();
    let reply = arriving("reply", json!({ "about": "running" }));

    assert_eq!(
        guard(&record(), Some(Input::new(&reply)), None, &(), Times::at(0)),
        None
    );
    assert!(guard(&record(), None, None, &(), Times::at(0)).is_some());

    let written = json!({ "all": [
        { "arrived": "reply" },
        { "eq": [{ "input": "about" }, { "field": "state" }] }
    ] });
    assert_eq!(serde_json::to_value(&listening)?, written);
    assert_eq!(serde_json::from_value::<Expr>(written)?, listening);
    Ok(())
}

/// **`LOOM-input`** / **`LOOM-failed`.** "The command of this effect
/// broke" passes when the input is the host's record of that, and only
/// then: the leaf of the effect gave it. A record of the same type that no
/// leaf gave, posted or polled, does not pass, and the reason says only the
/// host makes one; nor does one the leaf of another effect gave, a result
/// of the effect, or the failure of another effect, and with no input
/// nothing broke. It is written `{"failed": "<effect>"}`.
#[test]
fn looms_input_failed_passes_only_for_the_failure_of_that_effect() -> Result<(), serde_json::Error>
{
    let failed = Expr::failed("check");
    let broke = arriving(
        &failure_type("check"),
        json!({ "failure_reason": "exit 3" }),
    );
    let replied = arriving("checked", json!({}));
    let other = arriving(&failure_type("land"), json!({}));

    assert_eq!(failure_type("check"), "check-failed");
    assert_eq!(
        failed.check_with(&record(), Some(Input::from_leaf(&broke, "check")), None, 0),
        None
    );
    let posted = failed.check_with(&record(), Some(Input::new(&broke)), None, 0);
    let posted = posted.unwrap_or_default();
    assert!(posted.contains("only the host makes that"), "{posted}");
    assert!(
        failed
            .check_with(&record(), Some(Input::from_leaf(&broke, "land")), None, 0)
            .is_some()
    );
    assert!(Input::from_leaf(&broke, "check").broke("check"));
    assert!(!Input::new(&broke).broke("check"));
    assert_eq!(Input::new(&broke).envelope_type, "check-failed");
    assert_eq!(
        failed.check_with(
            &record(),
            Some(Input::from_leaf(&replied, "check")),
            None,
            0
        ),
        Some("a `checked` arrived, not the failure of `check`".to_string())
    );
    assert!(
        failed
            .check_with(&record(), Some(Input::from_leaf(&other, "land")), None, 0)
            .is_some()
    );
    assert_eq!(
        failed.check(&record(), 0),
        Some("nothing arrived, so `check` has not failed".to_string())
    );

    let written = json!({ "failed": "check" });
    assert_eq!(serde_json::to_value(&failed)?, written);
    assert_eq!(serde_json::from_value::<Expr>(written)?, failed);
    Ok(())
}

/// `and` joins two conditions into one [`Expr::All`], and a chain of them
/// stays one list in the order written. A field of the input that is true
/// is a condition by itself.
#[test]
fn looms_guard_and_is_all_of_both_in_the_order_written() {
    let both = Expr::arrived("checked").and(Expr::input("green"));
    assert_eq!(
        both,
        Expr::All(vec![Expr::arrived("checked"), Expr::input("green")])
    );
    assert_eq!(
        both.clone().and(Expr::field("ready")),
        Expr::All(vec![
            Expr::arrived("checked"),
            Expr::input("green"),
            Expr::field("ready"),
        ])
    );

    let green = arriving("checked", json!({ "green": true }));
    let red = arriving("checked", json!({ "green": false }));
    assert_eq!(
        both.check_with(&record(), Some(Input::new(&green)), None, 0),
        None
    );
    assert_eq!(
        both.check_with(&record(), Some(Input::new(&red)), None, 0),
        Some("the input's `green` is false".to_string())
    );
}

/// **`LOOM-guard`** / **`LOOM-words`.** Each comparison is written with a
/// field's name, then a value written as itself (decision 0020), and it is
/// read back as it was written.
#[test]
fn looms_words_each_comparison_is_written_name_then_value() -> Result<(), serde_json::Error> {
    for (op, word) in [
        (Op::Eq, "eq"),
        (Op::Ne, "ne"),
        (Op::Lt, "lt"),
        (Op::Le, "le"),
        (Op::Gt, "gt"),
        (Op::Ge, "ge"),
    ] {
        for value in [
            json!(3),
            json!("draft"),
            json!(null),
            json!([1, 2]),
            json!({ "a": 1 }),
        ] {
            let expr = Expr::compare(op, Expr::field("size"), Expr::literal(value.clone()));
            let written = json!({ word: ["size", value] });

            assert_eq!(serde_json::to_value(&expr)?, written);
            assert_eq!(serde_json::from_value::<Expr>(written)?, expr);
        }
    }
    Ok(())
}

/// **`LOOM-guard`** / **`LOOM-words`.** On the right, a string is a value,
/// and `{"field": …}` is the record's field: the two sides of
/// `{"ge": ["size", {"field": "limit"}]}` are both fields of the record.
#[test]
fn looms_words_a_field_on_the_right_reads_the_records_field() -> Result<(), serde_json::Error> {
    let two_fields: Expr = serde_json::from_value(json!({ "ge": ["size", { "field": "limit" }] }))?;
    assert_eq!(
        two_fields,
        Expr::compare(Op::Ge, Expr::field("size"), Expr::field("limit"))
    );
    assert_eq!(two_fields.check(&json!({ "size": 3, "limit": 3 }), 0), None);
    assert_eq!(
        two_fields.check(&json!({ "size": 2, "limit": 3 }), 0),
        Some("expected `size` >= `limit`, got 2 and 3".to_string())
    );

    let named: Expr = serde_json::from_value(json!({ "eq": ["state", "fence"] }))?;
    assert_eq!(
        named,
        Expr::compare(Op::Eq, Expr::field("state"), Expr::literal("fence"))
    );
    assert!(named.check(&record(), 0).is_some());

    let timed: Expr = serde_json::from_value(json!({ "lt": ["fence", { "now": true }] }))?;
    assert_eq!(
        timed,
        Expr::compare(Op::Lt, Expr::field("fence"), Expr::Now)
    );
    assert_eq!(timed.check(&record(), 101), None);
    Ok(())
}

/// **`LOOM-guard`** / **`LOOM-words`.** `value` is not a word: `{"value": …}`
/// is a read error wherever it is written, and the error says a value is
/// written as itself. A value that stands alone, or one that would be read
/// back as a block, cannot be written.
#[test]
fn looms_words_value_is_a_read_error() {
    for written in [
        json!({ "value": 3 }),
        json!({ "ge": ["size", { "value": 3 }] }),
        json!({ "ge": [{ "value": 3 }, 3] }),
        json!({ "any": [{ "value": false }] }),
    ] {
        let error = serde_json::from_value::<Expr>(written.clone())
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(
            error.contains("`value` is not read: a value is written as itself"),
            "{written}: {error:?}"
        );
    }

    for unwritable in [
        Expr::literal(false),
        Expr::compare(Op::Lt, Expr::literal("abc"), Expr::field("state")),
        Expr::compare(
            Op::Eq,
            Expr::field("a"),
            Expr::literal(json!({ "field": "b" })),
        ),
    ] {
        assert!(serde_json::to_value(&unwritable).is_err(), "{unwritable:?}");
    }
}

/// **`LOOM-query`.** `{"query": "open"}` reads the field `open` of what a
/// `query` brought back, and a bare name beside it still reads the record:
/// `fence` is 100 on the record and 3 in what came back, and one condition
/// reads both.
#[test]
fn looms_query_reads_what_came_back_beside_the_records_own() {
    let came_back = json!({ "open": 0, "fence": 3 });
    let closed = Expr::compare(Op::Eq, Expr::query("open"), Expr::literal(0));

    assert_eq!(
        closed.check_with(&record(), None, Some(&came_back), 0),
        None
    );
    assert_eq!(
        closed.check_with(&record(), None, Some(&json!({ "open": 2 })), 0),
        Some("expected the `open` that came back == 0, got 2 and 0".to_string())
    );

    let both = Expr::All(vec![
        Expr::compare(Op::Eq, Expr::field("fence"), Expr::literal(100)),
        Expr::compare(Op::Eq, Expr::query("fence"), Expr::literal(3)),
        Expr::compare(Op::Gt, Expr::field("fence"), Expr::query("fence")),
    ]);
    assert_eq!(both.check_with(&record(), None, Some(&came_back), 0), None);

    assert_eq!(
        Expr::query("missing").check_with(&record(), None, Some(&came_back), 0),
        Some("what came back has no field `missing`".to_string())
    );
}

/// **`LOOM-query`.** With nothing come back there is nothing to read, so a
/// condition that reads what came back does not hold, and nor does its
/// opposite: it cannot be evaluated. A guard made from it is handed what
/// came back beside the input.
#[test]
fn looms_query_with_nothing_come_back_does_not_hold() {
    let closed = Expr::compare(Op::Eq, Expr::query("open"), Expr::literal(0));

    assert_eq!(
        closed.check(&record(), 0),
        Some("nothing came back, so there is no `open` to read".to_string())
    );
    assert!(!closed.holds(&record(), 0));
    assert!(Expr::negate(closed.clone()).check(&record(), 0).is_some());

    let guard: Guard<Value> = closed.into_guard();
    let came_back = json!({ "open": 0 });
    assert_eq!(
        guard(&record(), None, Some(&came_back), &(), Times::at(0)),
        None
    );
    assert!(guard(&record(), None, None, &(), Times::at(0)).is_some());
}

/// **`LOOM-query`.** What came back is written `{"query": "<name>"}`, on
/// either side of a comparison, and is read back the same; a bare name is
/// the record's field. `query` holds a field's name and nothing else.
#[test]
fn looms_query_is_written_to_and_read_from_json() -> Result<(), serde_json::Error> {
    let both = Expr::All(vec![
        Expr::compare(Op::Eq, Expr::query("open"), Expr::literal(0)),
        Expr::compare(Op::Ge, Expr::field("size"), Expr::query("limit")),
    ]);
    let written = json!({ "all": [
        { "eq": [{ "query": "open" }, 0] },
        { "ge": ["size", { "query": "limit" }] }
    ] });

    assert_eq!(serde_json::to_value(&both)?, written);
    assert_eq!(serde_json::from_value::<Expr>(written)?, both);
    assert_eq!(
        serde_json::from_value::<Expr>(json!({ "query": "ready" }))?,
        Expr::query("ready")
    );

    let refused = serde_json::from_value::<Expr>(json!({ "query": 3 }))
        .map(|_| ())
        .map_err(|error| error.to_string());
    assert_eq!(refused, Err("`query` is a field's name, not 3".to_string()));
    Ok(())
}
