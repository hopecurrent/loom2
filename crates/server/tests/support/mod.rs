//! A stand-in for a loom's records: it keeps the records a test gives it,
//! or that are posted to it, behind [`Records`].

// Each test file uses its own part of this.
#![allow(dead_code)]

use std::sync::{Arc, Mutex, PoisonError};

use loom_engine::AsItStands;
use loom_engine::failure::StoreError;
use loom_server::http::{Records, SubmitError};
use serde_json::Value;

/// The records a stand-in loom keeps, each under its ID, in the order
/// they were kept.
#[derive(Clone, Default)]
pub struct StandIn {
    records: Arc<Mutex<Vec<(String, Value)>>>,
}

impl StandIn {
    /// A stand-in that holds nothing yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Keep `record` under `id`, as the loom's own effects would.
    pub fn hold(&self, id: &str, record: Value) {
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((id.to_string(), record));
    }

    /// The records it keeps, each under its ID, in the order they were
    /// kept.
    #[must_use]
    pub fn kept(&self) -> Vec<(String, Value)> {
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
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
    /// A store of records alone holds no record in a state: it holds
    /// none, once its lock is read.
    fn held(&self) -> Result<Vec<AsItStands>, StoreError> {
        let _records = self.records.lock().map_err(|_| StoreError::Poisoned)?;
        Ok(Vec::new())
    }

    /// Keep `record` under its key, once; a record with no key under the
    /// number of records kept.
    fn submit(
        &self,
        record: Value,
        key: Option<String>,
        _state: Option<&str>,
    ) -> Result<String, SubmitError> {
        let mut records = self.records.lock().unwrap_or_else(PoisonError::into_inner);

        let id = key.unwrap_or_else(|| (records.len() + 1).to_string());
        if !records.iter().any(|(held, _)| *held == id) {
            records.push((id.clone(), record));
        }

        Ok(id)
    }
}

/// The time a served `since` says, in Unix milliseconds: `since` is RFC
/// 3339 in UTC to the millisecond, as `2026-12-10T09:30:00.000Z`. `None`
/// when it is not written so.
#[must_use]
pub fn millis_of(since: &str) -> Option<u64> {
    let bytes = since.as_bytes();
    let marks = [
        (4, b'-'),
        (7, b'-'),
        (10, b'T'),
        (13, b':'),
        (16, b':'),
        (19, b'.'),
        (23, b'Z'),
    ];
    let shape = bytes.len() == 24 && marks.iter().all(|(at, byte)| bytes.get(*at) == Some(byte));
    if !shape {
        return None;
    }
    let part = |from: usize, to: usize| since.get(from..to)?.parse::<u64>().ok();
    let (year, month, day) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
    let (hour, minute) = (part(11, 13)?, part(14, 16)?);
    let (second, milli) = (part(17, 19)?, part(20, 23)?);
    // Howard Hinnant's `days_from_civil`, for years from 1970.
    let year = year - u64::from(month <= 2);
    let (era, year_of_era) = (year / 400, year % 400);
    let from_march = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = (era * 146_097 + day_of_era).checked_sub(719_468)?;
    Some(((days * 24 + hour) * 60 + minute) * 60_000 + second * 1_000 + milli)
}
