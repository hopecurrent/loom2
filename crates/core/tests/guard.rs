//! The guard combinators: `all`, `any` and `not`.

use loom_core::{Guard, Input, Times, all, any, not};

fn pass<R, P>(
    _r: &R,
    _input: Option<Input<'_>>,
    _came_back: Option<&serde_json::Value>,
    _p: &P,
    _at: Times,
) -> Option<String> {
    None
}

fn error<R, P>(
    _r: &R,
    _input: Option<Input<'_>>,
    _came_back: Option<&serde_json::Value>,
    _p: &P,
    _at: Times,
) -> Option<String> {
    Some("error".to_string())
}

fn error_a<R, P>(
    _r: &R,
    _input: Option<Input<'_>>,
    _came_back: Option<&serde_json::Value>,
    _p: &P,
    _at: Times,
) -> Option<String> {
    Some("a".to_string())
}

fn error_b<R, P>(
    _r: &R,
    _input: Option<Input<'_>>,
    _came_back: Option<&serde_json::Value>,
    _p: &P,
    _at: Times,
) -> Option<String> {
    Some("b".to_string())
}

fn g_pass<R: 'static, P: 'static>() -> Guard<R, P> {
    Box::new(pass)
}

fn g_error<R: 'static, P: 'static>() -> Guard<R, P> {
    Box::new(error)
}

fn g_error_a<R: 'static, P: 'static>() -> Guard<R, P> {
    Box::new(error_a)
}

fn g_error_b<R: 'static, P: 'static>() -> Guard<R, P> {
    Box::new(error_b)
}

// A simple record for test parameter types.
#[derive(Debug, Clone)]
#[allow(dead_code)]
struct TestRecord {
    #[allow(dead_code)] // constructed by tests; not every test reads it
    state: String,
}

// -----------------------------------------------------------------------
// **`LOOM-guard-all`.**
// -----------------------------------------------------------------------

#[test]
fn looms_guard_all_passes_when_all_pass() {
    let g = all(vec![g_pass(), g_pass()]);
    let r = TestRecord { state: "x".into() };
    assert_eq!(g(&r, None, None, &(), Times::at(0)), None);
}

#[test]
fn looms_guard_all_errors_on_first_failure() {
    let g = all(vec![g_error_a(), g_error_b()]);
    let r = TestRecord { state: "x".into() };
    assert_eq!(g(&r, None, None, &(), Times::at(0)), Some("a".to_string()));
}

#[test]
fn looms_guard_all_errors_when_one_fails() {
    let g = all(vec![g_pass(), g_error(), g_pass()]);
    let r = TestRecord { state: "x".into() };
    assert_eq!(
        g(&r, None, None, &(), Times::at(0)),
        Some("error".to_string())
    );
}

#[test]
fn looms_guard_all_empty_passes() {
    let g: Vec<Guard<TestRecord>> = vec![];
    let g = all(g);
    let r = TestRecord { state: "x".into() };
    assert_eq!(g(&r, None, None, &(), Times::at(0)), None);
}

// -----------------------------------------------------------------------
// **`LOOM-guard-any`.**
// -----------------------------------------------------------------------

#[test]
fn looms_guard_any_passes_when_one_passes() {
    let g = any(vec![g_error(), g_pass(), g_error()]);
    let r = TestRecord { state: "x".into() };
    assert_eq!(g(&r, None, None, &(), Times::at(0)), None);
}

#[test]
fn looms_guard_any_short_circuits_on_first_pass() {
    let g = any(vec![g_pass(), g_error_a()]);
    let r = TestRecord { state: "x".into() };
    assert_eq!(g(&r, None, None, &(), Times::at(0)), None);
}

#[test]
fn looms_guard_any_errors_when_all_error() {
    let g = any(vec![g_error_a(), g_error_b()]);
    let r = TestRecord { state: "x".into() };
    assert!(g(&r, None, None, &(), Times::at(0)).is_some());
}

#[test]
fn looms_guard_any_empty_errors() {
    let g: Vec<Guard<TestRecord>> = vec![];
    let g = any(g);
    let r = TestRecord { state: "x".into() };
    assert!(g(&r, None, None, &(), Times::at(0)).is_some());
}

// -----------------------------------------------------------------------
// **`LOOM-guard-not`.**
// -----------------------------------------------------------------------

#[test]
fn looms_guard_not_inverts_pass_to_error() {
    let g = not(g_pass());
    let r = TestRecord { state: "x".into() };
    assert!(g(&r, None, None, &(), Times::at(0)).is_some());
}

#[test]
fn looms_guard_not_inverts_error_to_pass() {
    let g = not(g_error());
    let r = TestRecord { state: "x".into() };
    assert_eq!(g(&r, None, None, &(), Times::at(0)), None);
}

#[test]
fn looms_guard_not_not_passes_when_original_passes() {
    let g = not(not(g_pass()));
    let r = TestRecord { state: "x".into() };
    assert_eq!(g(&r, None, None, &(), Times::at(0)), None);
}
