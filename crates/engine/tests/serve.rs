//! What a sender is told of the step that took its envelope.
//!
//! **`LOOM-http-submit`.** A store that could not keep the envelope is the
//! loom's own failure, replied with 500; a record the gate refused is still
//! the sender's, replied with 422.

use std::fmt;

use loom_engine::serve::verdict;
use loom_engine::{Outcome, Reply, StepError, SubmitError};
use serde_json::json;

/// A store's error, as a step returns it.
#[derive(Debug)]
struct Full;

impl fmt::Display for Full {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the shelf is full")
    }
}

/// **`LOOM-http-submit`.** A step whose store failed is
/// [`SubmitError::Local`], replied with 500 and the store's own words.
#[test]
fn looms_http_submit_a_store_that_cannot_write_is_a_local_failure() {
    let error = verdict::<StepError<Full>>(Err(StepError::Store(Full)));

    assert_eq!(
        error,
        Err(SubmitError::Local {
            message: "record store: the shelf is full".to_string()
        })
    );
    let reply = Reply::submitted("p-1", &error);
    assert_eq!(reply.status, 500);
    assert_eq!(
        reply.body,
        json!({ "error": "record store: the shelf is full" })
    );
}

/// **`LOOM-http-submit`.** A refusal is still a gate error, replied with 422.
#[test]
fn looms_http_submit_a_refusal_is_still_a_gate_error() {
    let error = verdict::<Full>(Ok(Some(Outcome::Refused {
        reason: "no room".to_string(),
    })));

    assert_eq!(
        error,
        Err(SubmitError::Gate {
            message: "no room".to_string()
        })
    );
    assert_eq!(Reply::submitted("p-1", &error).status, 422);
}
