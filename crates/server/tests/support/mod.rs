//! A stand-in for a loom that another loom polls: it holds the envelopes a
//! test gives it and serves them through [`Records`].

// Each test file uses its own part of this.
#![allow(dead_code)]

use std::sync::{Arc, Mutex, PoisonError};

use loom_core::Envelope;
use loom_engine::failure::StoreError;
use loom_server::http::{Records, SubmitError};

/// The envelopes a stand-in loom holds, in the order they were held.
#[derive(Clone, Default)]
pub struct StandIn {
    records: Arc<Mutex<Vec<Envelope>>>,
}

impl StandIn {
    /// A stand-in that holds nothing yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Hold `envelope`, as the loom's own effects would.
    pub fn hold(&self, envelope: Envelope) {
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(envelope);
    }

    /// Poison the lock: a thread takes it and unwinds while holding it.
    pub fn poison(&self) {
        let records = Arc::clone(&self.records);
        let _ = std::thread::spawn(move || {
            let _guard = records.lock();
            std::panic::resume_unwind(Box::new("poisoning the stand-in"));
        })
        .join();
    }
}

impl Records for StandIn {
    fn poll(&self, record_type: &str, since: u64) -> Result<Vec<Envelope>, StoreError> {
        let records = self.records.lock().map_err(|_| StoreError::Poisoned)?;

        Ok(records
            .iter()
            .filter(|envelope| {
                envelope.envelope_type == record_type && envelope.produced_at > since
            })
            .cloned()
            .collect())
    }

    fn submit(&self, envelope: Envelope, _state: Option<&str>) -> Result<(), SubmitError> {
        let mut records = self.records.lock().unwrap_or_else(PoisonError::into_inner);

        if !records.iter().any(|held| held.id == envelope.id) {
            records.push(envelope);
        }

        Ok(())
    }
}
