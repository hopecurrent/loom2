//! The `walk()` interpreter — scans a DFA table for one (record, event) pair.

use crate::types::{Stateful, Transition, WalkResult};

/// Walk the DFA table for one (record, event, params) triple at the time
/// `now`, in Unix milliseconds.
///
/// Rows are scanned in array order and the first row whose `from` (or `"*"`)
/// matches the record's state and whose `event` (or `"*"`)
/// matches the event wins. That row's guard decides the outcome: no guard or
/// `None` passes, `Some(reason)` errors. The guard is handed `now`; `walk()`
/// reads no clock of its own. A row with no target state errors.
/// If no row matches, the result is an error with a descriptive reason.
pub fn walk<R: Stateful, P>(
    table: &[Transition<R, P>],
    record: &R,
    event: &str,
    params: &P,
    now: u64,
) -> WalkResult {
    for row in table {
        let from_matches = row.from == "*" || row.from == record.state();
        let event_matches = row.event == "*" || row.event == event;

        if !from_matches || !event_matches {
            continue;
        }

        if let Some(guard) = &row.guard
            && let Some(reason) = guard(record, params, now)
        {
            return WalkResult::Error { reason };
        }

        return match row.to {
            Some(new_state) => WalkResult::Allowed {
                new_state: new_state.to_string(),
                effects: row.effects.iter().map(|e| e.to_string()).collect(),
            },
            None => WalkResult::Error {
                reason: format!(
                    "no transition from {:?} on event {:?}",
                    record.state(),
                    event
                ),
            },
        };
    }

    WalkResult::Error {
        reason: format!(
            "no transition from {:?} on event {:?}",
            record.state(),
            event
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Guard;

    /// A simple record for testing.
    #[derive(Debug, Clone)]
    #[allow(dead_code)]
    struct TestRecord {
        #[allow(dead_code)] // constructed by tests; not every test reads it
        id: String,
        state: String,
    }

    impl Stateful for TestRecord {
        fn state(&self) -> &str {
            &self.state
        }

        fn set_state(&mut self, new_state: String) {
            self.state = new_state;
        }
    }

    fn always_pass<R: Stateful>(_r: &R, _p: &(), _now: u64) -> Option<String> {
        None
    }

    fn always_error<R: Stateful>(_r: &R, _p: &(), _now: u64) -> Option<String> {
        Some("nope".to_string())
    }

    fn pass<R: Stateful + 'static>() -> Guard<R> {
        Box::new(always_pass)
    }

    fn error<R: Stateful + 'static>() -> Guard<R> {
        Box::new(always_error)
    }

    // -----------------------------------------------------------------------
    // **`LOOM-walk`.** First match wins — scan in array order.
    // -----------------------------------------------------------------------

    /// **`LOOM-walk`.** First matching row wins when two rows share the same
    /// (from, event).
    #[test]
    fn looms_walk_first_match_wins() {
        let table: &[Transition<TestRecord>] = &[
            Transition {
                from: "queued",
                event: "claim",
                guard: None,
                to: Some("leased"),
                effects: &[],
                trigger: None,
            },
            Transition {
                from: "queued",
                event: "claim",
                guard: Some(error()),
                to: Some("lost"),
                effects: &[],
                trigger: None,
            },
        ];

        let record = TestRecord {
            id: "r1".into(),
            state: "queued".into(),
        };

        let result = walk(table, &record, "claim", &(), 0);
        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "leased".into(),
                effects: vec![]
            }
        );
    }

    /// **`LOOM-walk`.** Catch-all row (`"*"`, `"*"`) errors when no concrete
    /// row matches.
    #[test]
    fn looms_walk_catch_all_errors_when_no_concrete_match() {
        let table: &[Transition<TestRecord>] = &[
            Transition {
                from: "queued",
                event: "claim",
                guard: None,
                to: Some("leased"),
                effects: &[],
                trigger: None,
            },
            Transition {
                from: "*",
                event: "*",
                guard: None,
                to: None, // catch-all error
                effects: &[],
                trigger: None,
            },
        ];

        let record = TestRecord {
            id: "r1".into(),
            state: "running".into(),
        };

        let result = walk(table, &record, "claim", &(), 0);
        assert!(matches!(result, WalkResult::Error { .. }));
    }

    /// **`LOOM-walk`.** No row matches at all → error.
    #[test]
    fn looms_walk_no_row_matches_error() {
        let table: &[Transition<TestRecord>] = &[Transition {
            from: "queued",
            event: "claim",
            guard: None,
            to: Some("leased"),
            effects: &[],
            trigger: None,
        }];

        let record = TestRecord {
            id: "r1".into(),
            state: "queued".into(),
        };

        let result = walk(table, &record, "admit", &(), 0);
        assert!(matches!(result, WalkResult::Error { .. }));
    }

    // -----------------------------------------------------------------------
    // **`LOOM-guard`.** A guard is pure fn(&R, &P, u64) -> Option<String>.
    // None passes, Some(reason) errors.
    // -----------------------------------------------------------------------

    /// **`LOOM-guard`.** Guard returning None passes the transition.
    #[test]
    fn looms_guard_passes_when_none() {
        let table: &[Transition<TestRecord>] = &[Transition {
            from: "queued",
            event: "admit",
            guard: Some(pass()),
            to: Some("admitted"),
            effects: &[],
            trigger: None,
        }];

        let record = TestRecord {
            id: "r1".into(),
            state: "queued".into(),
        };

        let result = walk(table, &record, "admit", &(), 0);
        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "admitted".into(),
                effects: vec![]
            }
        );
    }

    /// **`LOOM-guard`.** Guard returning Some(reason) errors the transition.
    #[test]
    fn looms_guard_errors_on_some() {
        let table: &[Transition<TestRecord>] = &[Transition {
            from: "queued",
            event: "admit",
            guard: Some(error()),
            to: Some("admitted"),
            effects: &[],
            trigger: None,
        }];

        let record = TestRecord {
            id: "r1".into(),
            state: "queued".into(),
        };

        let result = walk(table, &record, "admit", &(), 0);
        assert_eq!(
            result,
            WalkResult::Error {
                reason: "nope".into()
            }
        );
    }

    /// **`LOOM-guard`.** Transition with no guard always passes.
    #[test]
    fn looms_no_guard_always_passes() {
        let table: &[Transition<TestRecord>] = &[Transition {
            from: "queued",
            event: "claim",
            guard: None,
            to: Some("leased"),
            effects: &[],
            trigger: None,
        }];

        let record = TestRecord {
            id: "r1".into(),
            state: "queued".into(),
        };

        let result = walk(table, &record, "claim", &(), 0);
        assert!(matches!(result, WalkResult::Allowed { .. }));
    }

    // -----------------------------------------------------------------------
    // **`LOOM-effects`.** Effects returned in declaration order.
    // -----------------------------------------------------------------------

    /// **`LOOM-effects`.** Successful transition returns effects in the order
    /// declared in the table row.
    #[test]
    fn looms_effects_returned_in_declaration_order() {
        let table: &[Transition<TestRecord>] = &[Transition {
            from: "queued",
            event: "claim",
            guard: None,
            to: Some("leased"),
            effects: &["stamp_fence", "notify_worker"],
            trigger: None,
        }];

        let record = TestRecord {
            id: "r1".into(),
            state: "queued".into(),
        };

        let result = walk(table, &record, "claim", &(), 0);
        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "leased".into(),
                effects: vec!["stamp_fence".to_string(), "notify_worker".to_string()]
            }
        );
    }

    // -----------------------------------------------------------------------
    // Wildcard matching
    // -----------------------------------------------------------------------

    /// Wildcard `"*"` from matches any state.
    #[test]
    fn wildcard_from_matches_any_state() {
        let table: &[Transition<TestRecord>] = &[Transition {
            from: "*",
            event: "timeout",
            guard: None,
            to: Some("lost"),
            effects: &[],
            trigger: None,
        }];

        let record = TestRecord {
            id: "r1".into(),
            state: "running".into(),
        };

        let result = walk(table, &record, "timeout", &(), 0);
        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "lost".into(),
                effects: vec![]
            }
        );
    }

    /// Wildcard `"*"` event matches any event.
    #[test]
    fn wildcard_event_matches_any_event() {
        let table: &[Transition<TestRecord>] = &[Transition {
            from: "queued",
            event: "*",
            guard: None,
            to: Some("processing"),
            effects: &[],
            trigger: None,
        }];

        let record = TestRecord {
            id: "r1".into(),
            state: "queued".into(),
        };

        let result = walk(table, &record, "anything", &(), 0);
        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "processing".into(),
                effects: vec![]
            }
        );
    }
}
