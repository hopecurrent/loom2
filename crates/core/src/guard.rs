//! Guard combinators — compose guards into compound gates.

use serde_json::Value;

use crate::types::{Guard, Input, Times};

/// **`LOOM-guard-all`.** Passes only when every guard passes.
/// Short-circuits on the first error.
///
/// The guards are called in order; the first that fails gives its reason,
/// and the rest are not called. An empty list passes.
pub fn all<R: 'static, P: 'static>(guards: Vec<Guard<R, P>>) -> Guard<R, P> {
    Box::new(
        move |r: &R,
              input: Option<Input<'_>>,
              came_back: Option<&Value>,
              p: &P,
              at: Times|
              -> Option<String> {
            for guard in &guards {
                if let Some(reason) = guard(r, input, came_back, p, at) {
                    return Some(reason);
                }
            }
            None
        },
    )
}

/// **`LOOM-guard-any`.** Passes when at least one guard passes.
/// Short-circuits on the first pass.
///
/// The guards are called in order; the first that passes ends the call.
/// When every one fails, the reason is the last one's. An empty list fails
/// with `"no guard passed"`.
pub fn any<R: 'static, P: 'static>(guards: Vec<Guard<R, P>>) -> Guard<R, P> {
    Box::new(
        move |r: &R,
              input: Option<Input<'_>>,
              came_back: Option<&Value>,
              p: &P,
              at: Times|
              -> Option<String> {
            let mut last_reason = None;
            for guard in &guards {
                last_reason = Some(guard(r, input, came_back, p, at)?);
            }
            Some(last_reason.unwrap_or_else(|| "no guard passed".to_string()))
        },
    )
}

/// **`LOOM-guard-not`.** Inverts a guard: pass becomes error, error becomes pass.
///
/// A guard that fails makes `not` pass; a guard that passes makes `not` fail
/// with `"guard passed (negated)"`.
pub fn not<R: 'static, P: 'static>(guard: Guard<R, P>) -> Guard<R, P> {
    Box::new(
        move |r: &R,
              input: Option<Input<'_>>,
              came_back: Option<&Value>,
              p: &P,
              at: Times|
              -> Option<String> {
            match guard(r, input, came_back, p, at) {
                None => Some("guard passed (negated)".to_string()),
                Some(_) => None,
            }
        },
    )
}
