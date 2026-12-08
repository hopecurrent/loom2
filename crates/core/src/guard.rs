//! Guard combinators — compose guards into compound gates.

use crate::types::Guard;

/// **`LOOM-guard-all`.** Passes only when every guard passes.
/// Short-circuits on the first refusal.
///
/// Stub — panics. A worker will implement this.
pub fn all<R: 'static, P: 'static>(guards: Vec<Guard<R, P>>) -> Guard<R, P> {
    Box::new(move |r: &R, p: &P| -> Option<String> {
        for guard in &guards {
            if let Some(reason) = guard(r, p) {
                return Some(reason);
            }
        }
        None
    })
}

/// **`LOOM-guard-any`.** Passes when at least one guard passes.
/// Short-circuits on the first pass.
///
/// Stub — panics. A worker will implement this.
pub fn any<R: 'static, P: 'static>(guards: Vec<Guard<R, P>>) -> Guard<R, P> {
    Box::new(move |r: &R, p: &P| -> Option<String> {
        let mut last_reason = None;
        for guard in &guards {
            last_reason = Some(guard(r, p)?);
        }
        Some(last_reason.unwrap_or_else(|| "no guard passed".to_string()))
    })
}

/// **`LOOM-guard-not`.** Inverts a guard: pass becomes refuse, refuse becomes pass.
///
/// Stub — panics. A worker will implement this.
pub fn not<R: 'static, P: 'static>(guard: Guard<R, P>) -> Guard<R, P> {
    Box::new(move |r: &R, p: &P| -> Option<String> {
        match guard(r, p) {
            None => Some("guard passed (negated)".to_string()),
            Some(_) => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass<R, P>(_r: &R, _p: &P) -> Option<String> {
        None
    }

    fn refuse<R, P>(_r: &R, _p: &P) -> Option<String> {
        Some("refused".to_string())
    }

    fn refuse_a<R, P>(_r: &R, _p: &P) -> Option<String> {
        Some("a".to_string())
    }

    fn refuse_b<R, P>(_r: &R, _p: &P) -> Option<String> {
        Some("b".to_string())
    }

    fn g_pass<R: 'static, P: 'static>() -> Guard<R, P> {
        Box::new(pass)
    }

    fn g_refuse<R: 'static, P: 'static>() -> Guard<R, P> {
        Box::new(refuse)
    }

    fn g_refuse_a<R: 'static, P: 'static>() -> Guard<R, P> {
        Box::new(refuse_a)
    }

    fn g_refuse_b<R: 'static, P: 'static>() -> Guard<R, P> {
        Box::new(refuse_b)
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
        assert_eq!(g(&r, &()), None);
    }

    #[test]
    fn looms_guard_all_refuses_on_first_failure() {
        let g = all(vec![g_refuse_a(), g_refuse_b()]);
        let r = TestRecord { state: "x".into() };
        assert_eq!(g(&r, &()), Some("a".to_string()));
    }

    #[test]
    fn looms_guard_all_refuses_when_one_fails() {
        let g = all(vec![g_pass(), g_refuse(), g_pass()]);
        let r = TestRecord { state: "x".into() };
        assert_eq!(g(&r, &()), Some("refused".to_string()));
    }

    #[test]
    fn looms_guard_all_empty_passes() {
        let g: Vec<Guard<TestRecord>> = vec![];
        let g = all(g);
        let r = TestRecord { state: "x".into() };
        assert_eq!(g(&r, &()), None);
    }

    // -----------------------------------------------------------------------
    // **`LOOM-guard-any`.**
    // -----------------------------------------------------------------------

    #[test]
    fn looms_guard_any_passes_when_one_passes() {
        let g = any(vec![g_refuse(), g_pass(), g_refuse()]);
        let r = TestRecord { state: "x".into() };
        assert_eq!(g(&r, &()), None);
    }

    #[test]
    fn looms_guard_any_short_circuits_on_first_pass() {
        let g = any(vec![g_pass(), g_refuse_a()]);
        let r = TestRecord { state: "x".into() };
        assert_eq!(g(&r, &()), None);
    }

    #[test]
    fn looms_guard_any_refuses_when_all_refuse() {
        let g = any(vec![g_refuse_a(), g_refuse_b()]);
        let r = TestRecord { state: "x".into() };
        assert!(g(&r, &()).is_some());
    }

    #[test]
    fn looms_guard_any_empty_refuses() {
        let g: Vec<Guard<TestRecord>> = vec![];
        let g = any(g);
        let r = TestRecord { state: "x".into() };
        assert!(g(&r, &()).is_some());
    }

    // -----------------------------------------------------------------------
    // **`LOOM-guard-not`.**
    // -----------------------------------------------------------------------

    #[test]
    fn looms_guard_not_inverts_pass_to_refuse() {
        let g = not(g_pass());
        let r = TestRecord { state: "x".into() };
        assert!(g(&r, &()).is_some());
    }

    #[test]
    fn looms_guard_not_inverts_refuse_to_pass() {
        let g = not(g_refuse());
        let r = TestRecord { state: "x".into() };
        assert_eq!(g(&r, &()), None);
    }

    #[test]
    fn looms_guard_not_not_passes_when_original_passes() {
        let g = not(not(g_pass()));
        let r = TestRecord { state: "x".into() };
        assert_eq!(g(&r, &()), None);
    }
}
