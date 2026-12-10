//! Inside the crate, because `FailureKind` is `#[non_exhaustive]`: a match
//! with no wildcard compiles only here.

use super::*;

/// Every kind reaches exactly one arm. The match
/// has no wildcard, so a fourth kind fails to compile until it is given an
/// arm; a duplicated arm is an unreachable pattern.
#[test]
fn every_failure_kind_reaches_exactly_one_arm() {
    fn arm(kind: FailureKind) -> &'static str {
        match kind {
            FailureKind::Input => "input",
            FailureKind::Local => "local",
            FailureKind::Construction => "construction",
        }
    }

    let mut arms = vec![
        arm(FailureKind::Input),
        arm(FailureKind::Local),
        arm(FailureKind::Construction),
    ];
    arms.sort_unstable();
    arms.dedup();
    assert_eq!(arms.len(), 3, "each kind reaches one arm: {arms:?}");
}
