//! Guard combinators — compose guards into compound gates.

use crate::types::{Guard, Input, Times};

/// **`LOOM-guard-all`.** Passes only when every guard passes.
/// Short-circuits on the first error.
///
/// Stub — panics. A worker will implement this.
pub fn all<R: 'static, P: 'static>(guards: Vec<Guard<R, P>>) -> Guard<R, P> {
    Box::new(
        move |r: &R, input: Option<Input<'_>>, p: &P, at: Times| -> Option<String> {
            for guard in &guards {
                if let Some(reason) = guard(r, input, p, at) {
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
/// Stub — panics. A worker will implement this.
pub fn any<R: 'static, P: 'static>(guards: Vec<Guard<R, P>>) -> Guard<R, P> {
    Box::new(
        move |r: &R, input: Option<Input<'_>>, p: &P, at: Times| -> Option<String> {
            let mut last_reason = None;
            for guard in &guards {
                last_reason = Some(guard(r, input, p, at)?);
            }
            Some(last_reason.unwrap_or_else(|| "no guard passed".to_string()))
        },
    )
}

/// **`LOOM-guard-not`.** Inverts a guard: pass becomes error, error becomes pass.
///
/// Stub — panics. A worker will implement this.
pub fn not<R: 'static, P: 'static>(guard: Guard<R, P>) -> Guard<R, P> {
    Box::new(
        move |r: &R, input: Option<Input<'_>>, p: &P, at: Times| -> Option<String> {
            match guard(r, input, p, at) {
                None => Some("guard passed (negated)".to_string()),
                Some(_) => None,
            }
        },
    )
}
