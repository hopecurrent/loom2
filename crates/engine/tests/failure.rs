//! A store that fails is a local failure.

use loom_engine::failure::{FailureKind, StoreError};

/// A poisoned store is local: the pass aborts and
/// the transition is not committed.
#[test]
fn store_error_is_local() {
    assert_eq!(StoreError::Poisoned.kind(), FailureKind::Local);
    assert_eq!(StoreError::Poisoned.to_string(), "record store poisoned");
    let unreadable = StoreError::Unreadable {
        cause: "disk gone".to_string(),
    };
    assert_eq!(unreadable.kind(), FailureKind::Local);
    assert_eq!(unreadable.to_string(), "record store: disk gone");
}
