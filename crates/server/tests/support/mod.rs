//! A store in memory that fails when a test tells it to, for what a host
//! does then; and the time a served `since` says.

// Each test file uses its own part of this.
#![allow(dead_code)]

use std::fmt;

use serde_json::Value;
use stol_engine::{Engine, Held, MemoryStore, Stepped, Store};
use stol_host::Served;
use stol_host::keep::{self, Keep, Work};

/// Why a [`Failing`] store failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Broken;

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the disk failed")
    }
}

impl std::error::Error for Broken {}

/// A store in memory whose writes fail when they are told to: each write
/// (one step, [`Keep::one_write`]) whose place among them, counted from 1,
/// is in `failing` keeps nothing and fails with [`Broken`]. When
/// `unreadable`, what it holds cannot be read.
#[derive(Default)]
pub struct Failing {
    kept: MemoryStore<Value>,
    writes: usize,
    failing: Vec<usize>,
    unreadable: bool,
}

impl Failing {
    /// A store whose writes in `failing`, counted from 1, fail.
    #[must_use]
    pub fn writes(failing: &[usize]) -> Self {
        Self {
            failing: failing.to_vec(),
            ..Self::default()
        }
    }

    /// A store that keeps what it is handed, and cannot say what it holds.
    #[must_use]
    pub fn unreadable() -> Self {
        Self {
            unreadable: true,
            ..Self::default()
        }
    }
}

impl Store<Value> for Failing {
    type Error = Broken;

    fn id(&mut self) -> Result<String, Broken> {
        let Ok(id) = self.kept.id();
        Ok(id)
    }

    fn number(&mut self) -> Result<u64, Broken> {
        let Ok(number) = self.kept.number();
        Ok(number)
    }

    fn commanded(&self, number: u64) -> Result<Option<Held<Value>>, Broken> {
        let Ok(held) = self.kept.commanded(number);
        Ok(held)
    }

    fn due(&self, now: u64) -> Result<Vec<Held<Value>>, Broken> {
        let Ok(due) = self.kept.due(now);
        Ok(due)
    }

    fn save(&mut self, held: Held<Value>, wake: Option<u64>) -> Result<(), Broken> {
        let Ok(()) = self.kept.save(held, wake);
        Ok(())
    }

    fn forget(&mut self, id: &str) -> Result<(), Broken> {
        let Ok(()) = self.kept.forget(id);
        Ok(())
    }

    fn next_wake(&self) -> Result<Option<u64>, Broken> {
        let Ok(wake) = self.kept.next_wake();
        Ok(wake)
    }
}

impl Keep<Value> for Failing {
    fn sent(&self, key: &str) -> Result<Option<String>, Broken> {
        Ok(self.kept.sent(key).map(str::to_string))
    }

    fn one_write<E>(
        engine: &mut Engine<Value, Self>,
        key: Option<&str>,
        work: impl Work<Value, Self, E>,
    ) -> Result<Result<Stepped, E>, Broken> {
        let store = engine.store_mut();
        store.writes += 1;
        let fails = store.failing.contains(&store.writes);
        let before = store.kept.clone();
        let stepped = work(engine);
        let store = engine.store_mut();
        match &stepped {
            Ok(_) if fails => {
                store.kept = before;
                return Err(Broken);
            }
            Ok(done) => {
                if let Some((key, held)) = keep::kept(key, done) {
                    store.kept.keep_sent(key, held);
                }
            }
            Err(_) => store.kept = before,
        }
        Ok(stepped)
    }
}

impl Served<Value> for Failing {
    fn every_held(&self) -> Result<Vec<Held<Value>>, Broken> {
        if self.unreadable {
            return Err(Broken);
        }
        let Ok(held) = self.kept.every_held();
        Ok(held)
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
