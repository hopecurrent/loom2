//! **`LOOM-guard`.** Expressions: the blocks a guard or a condition is built
//! from, evaluated against a record read as JSON, and what a `query` brought
//! back. An expression reads no time (decision 0019).

use serde::{Serialize, Serializer};
use serde_json::{Value, json};
use stoe_core::{Expr, Guard, Op, Times};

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
    Expr::compare(op, left, right).check(&record())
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
        expr.check(&record()),
        Some("the record has no field `absent`".to_string())
    );
    assert_eq!(
        expr.check(&json!("not an object")),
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

    assert_eq!(
        Expr::field("fence").check(&record()),
        Some("`fence` is 100, not true or false".to_string())
    );
}

/// **`LOOM-guard`.** A field or a literal that is true passes; one that is
/// false is an error.
#[test]
fn looms_guard_expr_true_passes_and_false_errors() {
    assert_eq!(Expr::field("ready").check(&record()), None);
    assert_eq!(Expr::literal(true).check(&record()), None);
    assert_eq!(
        Expr::field("stale").check(&record()),
        Some("`stale` is false".to_string())
    );
    assert_eq!(
        Expr::literal(false).check(&record()),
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

/// **`LOOM-guard-all`.** `All` passes only when every expression passes, and
/// its error is the first one's.
#[test]
fn looms_guard_all_expr_errors_on_the_first_failure() {
    let pass = || Expr::literal(true);

    assert_eq!(Expr::All(vec![]).check(&record()), None);
    assert_eq!(Expr::All(vec![pass(), pass()]).check(&record()), None);
    assert_eq!(
        Expr::All(vec![pass(), Expr::field("stale"), Expr::literal(false)]).check(&record()),
        Some("`stale` is false".to_string())
    );
}

/// **`LOOM-guard-any`.** `Any` passes when at least one expression passes.
#[test]
fn looms_guard_any_expr_passes_when_one_passes() {
    let any = Expr::Any(vec![Expr::field("stale"), Expr::field("ready")]);
    assert_eq!(any.check(&record()), None);

    let none = Expr::Any(vec![Expr::field("stale"), Expr::literal(false)]);
    assert_eq!(none.check(&record()), Some("false is false".to_string()));

    assert_eq!(
        Expr::Any(vec![]).check(&record()),
        Some("no expression passed".to_string())
    );
}

/// **`LOOM-guard-not`.** `Not` turns pass into an error and an error into
/// pass.
#[test]
fn looms_guard_not_expr_inverts() {
    assert_eq!(
        Expr::negate(Expr::field("ready")).check(&record()),
        Some("a condition holds that must not".to_string())
    );
    assert_eq!(Expr::negate(Expr::field("stale")).check(&record()), None);
}

/// **`LOOM-guard-not`.** An expression that cannot be evaluated stays an
/// error under `Not` and under `Any`: a missing field never passes.
#[test]
fn looms_guard_not_expr_keeps_an_evaluation_error() {
    let missing = "the record has no field `absent`".to_string();

    assert_eq!(
        Expr::negate(Expr::field("absent")).check(&record()),
        Some(missing.clone())
    );
    assert_eq!(
        Expr::Any(vec![Expr::field("absent"), Expr::field("ready")]).check(&record()),
        Some(missing)
    );
}

/// **`LOOM-guard`.** A condition used where a value is needed is an error.
#[test]
fn looms_guard_expr_condition_is_not_a_value() {
    let nested = Expr::compare(Op::Eq, Expr::All(vec![]), Expr::literal(true));

    assert_eq!(
        nested.check(&record()),
        Some("a condition was used where a value is needed".to_string())
    );
}

/// **`LOOM-guard`.** An expression becomes the guard of a transition for any
/// record that serialises, and replies as `check` does.
#[test]
fn looms_guard_expr_becomes_a_guard() {
    let guard: Guard<Value> =
        Expr::compare(Op::Lt, Expr::field("fence"), Expr::literal(100)).into_guard();

    assert_eq!(
        guard(&record(), None, &(), Times::at(0)),
        Some("expected `fence` < 100, got 100 and 100".to_string())
    );
    assert_eq!(guard(&json!({"fence": 99}), None, &(), Times::at(0)), None);
    assert_eq!(
        guard(&json!({}), None, &(), Times::at(0)),
        Some("the record has no field `fence`".to_string())
    );
}

/// **`LOOM-guard`.** An expression reads no time (decision 0019): a guard
/// made from one gives the same result whatever times it is handed.
#[test]
fn looms_guard_expr_guard_reads_no_time() {
    let guard: Guard<Value> = Expr::field("ready").into_guard();

    for at in [Times::at(0), Times::at(u64::MAX).entered(0)] {
        assert_eq!(guard(&record(), None, &(), at), None);
        assert!(guard(&json!({"ready": false}), None, &(), at).is_some());
    }
}

/// **`LOOM-guard`.** A record that has no JSON form is an error.
#[test]
fn looms_guard_expr_guard_needs_json() {
    let unreadable: Guard<Unreadable> = Expr::literal(true).into_guard();
    assert_eq!(
        unreadable(&Unreadable, None, &(), Times::at(0)),
        Some("the record cannot be read as JSON: no JSON form".to_string())
    );
}

/// **`LOOM-guard`.** As a condition an expression holds or does not; one that
/// cannot be evaluated does not hold.
#[test]
fn looms_guard_expr_holds_as_a_condition() {
    let fenced = Expr::compare(Op::Gt, Expr::field("fence"), Expr::literal(100));

    assert!(!fenced.holds(&record()));
    assert!(fenced.holds(&json!({"fence": 101})));
    assert!(!fenced.holds(&json!({})));
    assert!(!Expr::literal(true).holds(&Unreadable));
}

/// **`LOOM-guard`.** An expression is data: it survives a trip through JSON
/// unchanged.
#[test]
fn looms_guard_expr_round_trips_through_json() -> Result<(), serde_json::Error> {
    let expr = Expr::All(vec![
        Expr::Any(vec![
            Expr::negate(Expr::compare(
                Op::Gt,
                Expr::field("fence"),
                Expr::literal(3),
            )),
            Expr::field("stale"),
        ]),
        Expr::compare(Op::Ge, Expr::field("ratio"), Expr::query("limit")),
    ]);

    let parsed: Expr = serde_json::from_str(&serde_json::to_string(&expr)?)?;

    assert_eq!(parsed, expr);
    Ok(())
}

/// **`LOOM-guard`.** An expression is written in JSON to be read by a
/// person: each block under its own word, and the keys of a block in the
/// order they read.
#[test]
fn looms_guard_expr_is_written_in_json_by_its_words() -> Result<(), serde_json::Error> {
    let every_block = Expr::All(vec![
        Expr::Any(vec![
            Expr::negate(Expr::compare(
                Op::Gt,
                Expr::field("fence"),
                Expr::literal(3),
            )),
            Expr::field("stale"),
        ]),
        Expr::compare(Op::Eq, Expr::field("state"), Expr::literal("running")),
        Expr::compare(Op::Ne, Expr::field("state"), Expr::literal(json!(null))),
        Expr::compare(Op::Lt, Expr::field("ratio"), Expr::literal(2)),
        Expr::compare(Op::Le, Expr::field("ratio"), Expr::literal(1.5)),
    ]);
    let written = json!({ "all": [
        { "any": [
            { "not": { "gt": ["fence", 3] } },
            { "field": "stale" }
        ] },
        { "eq": ["state", "running"] },
        { "ne": ["state", null] },
        { "lt": ["ratio", 2] },
        { "le": ["ratio", 1.5] }
    ] });

    assert_eq!(serde_json::to_value(&every_block)?, written);
    assert_eq!(serde_json::from_value::<Expr>(written)?, every_block);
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
            "exactly one of field, query, eq, ne, lt, le, gt, ge, all, any, not",
        ),
        (json!({ "field": "a", "query": "b" }), "exactly one of"),
        // The words decision 0019 sets aside are not read.
        (json!({ "now": true }), "exactly one of"),
        (json!({ "since_entered": true }), "exactly one of"),
        (
            json!({ "subset": { "field": "a" }, "of": { "field": "b" }, "message": "m" }),
            "exactly one of",
        ),
        (
            json!({ "prefixed": { "field": "a" }, "prefixes": { "field": "b" }, "message": "m" }),
            "exactly one of",
        ),
        (json!({ "feild": "a" }), "exactly one of"),
        (json!({ "failed": "check" }), "exactly one of"),
        (
            json!({ "field": "a", "of": [] }),
            "unknown key `of` beside `field`",
        ),
        (json!({ "field": 3 }), "`field` is a field's name, not 3"),
        (json!({ "input": "a" }), "exactly one of"),
        (json!({ "arrived": "reply" }), "exactly one of"),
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
    ];

    for (json, says) in cases {
        let error = serde_json::from_value::<Expr>(json.clone())
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains(says), "{json}: {error:?}");
    }
}

/// **`LOOM-guard-all`.** `and` joins two conditions into one
/// [`Expr::All`], and a chain of them stays one list in the order written.
/// A field that is true is a condition by itself.
#[test]
fn looms_guard_and_is_all_of_both_in_the_order_written() {
    let both = Expr::field("ready").and(Expr::field("stale"));
    assert_eq!(
        both,
        Expr::All(vec![Expr::field("ready"), Expr::field("stale")])
    );
    assert_eq!(
        both.clone().and(Expr::field("fence")),
        Expr::All(vec![
            Expr::field("ready"),
            Expr::field("stale"),
            Expr::field("fence"),
        ])
    );

    assert_eq!(
        Expr::field("ready")
            .and(Expr::field("ready"))
            .check(&record()),
        None
    );
    assert_eq!(both.check(&record()), Some("`stale` is false".to_string()));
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
    assert_eq!(two_fields.check(&json!({ "size": 3, "limit": 3 })), None);
    assert_eq!(
        two_fields.check(&json!({ "size": 2, "limit": 3 })),
        Some("expected `size` >= `limit`, got 2 and 3".to_string())
    );

    let named: Expr = serde_json::from_value(json!({ "eq": ["state", "fence"] }))?;
    assert_eq!(
        named,
        Expr::compare(Op::Eq, Expr::field("state"), Expr::literal("fence"))
    );
    assert!(named.check(&record()).is_some());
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

    assert_eq!(closed.check_with(&record(), Some(&came_back)), None);
    assert_eq!(
        closed.check_with(&record(), Some(&json!({ "open": 2 }))),
        Some("expected the `open` that came back == 0, got 2 and 0".to_string())
    );

    let both = Expr::All(vec![
        Expr::compare(Op::Eq, Expr::field("fence"), Expr::literal(100)),
        Expr::compare(Op::Eq, Expr::query("fence"), Expr::literal(3)),
        Expr::compare(Op::Gt, Expr::field("fence"), Expr::query("fence")),
    ]);
    assert_eq!(both.check_with(&record(), Some(&came_back)), None);

    assert_eq!(
        Expr::query("missing").check_with(&record(), Some(&came_back)),
        Some("what came back has no field `missing`".to_string())
    );
}

/// **`LOOM-query`.** With nothing come back there is nothing to read, so a
/// condition that reads what came back does not hold, and nor does its
/// opposite: it cannot be evaluated. A guard made from it is handed what
/// came back.
#[test]
fn looms_query_with_nothing_come_back_does_not_hold() {
    let closed = Expr::compare(Op::Eq, Expr::query("open"), Expr::literal(0));

    assert_eq!(
        closed.check(&record()),
        Some("nothing came back, so there is no `open` to read".to_string())
    );
    assert!(!closed.holds(&record()));
    assert!(Expr::negate(closed.clone()).check(&record()).is_some());

    let guard: Guard<Value> = closed.into_guard();
    let came_back = json!({ "open": 0 });
    assert_eq!(guard(&record(), Some(&came_back), &(), Times::at(0)), None);
    assert!(guard(&record(), None, &(), Times::at(0)).is_some());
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
