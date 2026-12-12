//! The store a stoe's records live in, as the engine sees it.
//!
//! **`STOE-step-record`.** The engine asks a store for four things: an ID
//! to hold an arriving record under; a number for a command; the record a
//! command's ending is about, found by that number; and the records whose
//! wake time has passed.
//! It never asks for every record, so a stoe with a great many parked
//! records costs nothing to step. It saves each record it stepped with the
//! time the record next needs looking at, and asks for the earliest wake
//! time saved, which is what `step` returns. Nothing produced is kept
//! (**`STOE-no-produce`**).
//!
//! Everything a stoe knows is in its store (decision 0012): a host that
//! stops at any moment starts again from the store alone.
//!
//! [`MemoryStore`] is the store kept in memory. A host that needs its
//! records to survive keeps a store of its own behind the same trait.

use std::collections::{BTreeSet, HashMap};
use std::convert::Infallible;

use serde::{Deserialize, Serialize};

use crate::record::Held;

/// What the engine needs of the place a stoe's records are kept.
pub trait Store<R> {
    /// Why the store could not do what it was asked.
    type Error: std::error::Error;

    /// **`STOE-arrival`.** A new ID to hold an arriving record under: one
    /// this store has never handed out before, also across a reopen. The
    /// ID is the store's (decision 0019, point 3): the engine never looks
    /// inside it.
    ///
    /// # Errors
    ///
    /// When the store could not keep that the ID was handed out.
    fn id(&mut self) -> Result<String, Self::Error>;

    /// **`STOE-exit`.** A new number for a command: one this store has
    /// never handed out before, also across a reopen. The stoe hands it
    /// out and reads it back; the host only passes it on.
    ///
    /// # Errors
    ///
    /// When the store could not keep that the number was handed out.
    fn number(&mut self) -> Result<u64, Self::Error>;

    /// **`STOE-exit`.** The held record whose [`Held::command`] is
    /// `number`, when one is: the record whose present stay started the
    /// command a host says has ended. None is a command whose record has
    /// left that stay, or is not held.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    fn commanded(&self, number: u64) -> Result<Option<Held<R>>, Self::Error>;

    /// The records whose wake time is `now` or earlier, earliest first.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    fn due(&self, now: u64) -> Result<Vec<Held<R>>, Self::Error>;

    /// Keep `held` under its ID, in the place of the record held under that
    /// ID if there is one, to be looked at again at `wake`; `None` is not
    /// until something arrives for it.
    ///
    /// # Errors
    ///
    /// When the record could not be kept. A record that was not kept was
    /// not stepped: the store holds it as it was.
    fn save(&mut self, held: Held<R>, wake: Option<u64>) -> Result<(), Self::Error>;

    /// **`STOE-gone`.** The record held under `id` is no longer held: it
    /// has no wake time and its command's number finds nothing. Nothing of
    /// it is kept, also
    /// across a reopen. An `id` that is not held is not an error.
    ///
    /// # Errors
    ///
    /// When the store could not let the record go: it holds it as it was.
    fn forget(&mut self, id: &str) -> Result<(), Self::Error>;

    /// The earliest wake time any record was saved with, when there is one.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    fn next_wake(&self) -> Result<Option<u64>, Self::Error>;
}

/// A held record with the time it next needs looking at.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Kept<R> {
    held: Held<R>,
    wake: Option<u64>,
}

/// A stoe's records, kept in memory.
///
/// The whole store reads and writes as JSON, times of entry and wake times
/// included, so a host that stores it gets back what it stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryStore<R> {
    /// The records, in the order they were first saved.
    kept: Vec<Kept<R>>,
    /// Where in `kept` the record held under each ID is.
    index: HashMap<String, usize>,
    /// Each wake time saved, with the ID of the record it is for.
    wakes: BTreeSet<(u64, String)>,
    /// The last number handed out for a command; 0 when none was.
    #[serde(default)]
    numbered: u64,
    /// The last ID handed out, as a number; 0 when none was.
    #[serde(default)]
    identified: u64,
    /// The ID of the held record whose present stay started each command,
    /// by the command's number.
    #[serde(default)]
    commands: HashMap<u64, String>,
    /// **`STOE-arrival`.** What a host keeps beside the records: each
    /// post's `Idempotency-Key` it handed to `step`, with the ID its record
    /// was held under (R16). The engine never reads it.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    sent: HashMap<String, String>,
}

impl<R> Default for MemoryStore<R> {
    fn default() -> Self {
        Self {
            kept: Vec::new(),
            index: HashMap::new(),
            wakes: BTreeSet::new(),
            numbered: 0,
            identified: 0,
            commands: HashMap::new(),
            sent: HashMap::new(),
        }
    }
}

impl<R> MemoryStore<R> {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Hold `record` as it is, in `state`, which it entered at `since`, in
    /// Unix milliseconds: a record the stoe starts with,
    /// which did not arrive and so was not placed. It is due at once, so the
    /// first step looks at it. Replies with the ID the store handed out for
    /// it, as [`Store::id`] does.
    pub fn insert(&mut self, state: impl Into<String>, record: R, since: u64) -> String {
        let id = self.next_id();
        self.keep(Held::new(id.clone(), state, record, since), Some(0));
        id
    }

    /// The held record `id`, with its time of entry.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Held<R>> {
        let at = *self.index.get(id)?;
        self.kept.get(at).map(|kept| &kept.held)
    }

    /// The time the record held under `id` next needs looking at, when it
    /// has one.
    #[must_use]
    pub fn wake(&self, id: &str) -> Option<u64> {
        let at = *self.index.get(id)?;
        self.kept.get(at).and_then(|kept| kept.wake)
    }

    /// Every held record, in the order first saved.
    pub fn iter(&self) -> impl Iterator<Item = &Held<R>> {
        self.kept.iter().map(|kept| &kept.held)
    }

    /// How many records are held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.kept.len()
    }

    /// True when no record is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// **`STOE-arrival`.** The ID the record of the post whose
    /// `Idempotency-Key` is `key` was held under, when that key was kept.
    #[must_use]
    pub fn sent(&self, key: &str) -> Option<&str> {
        self.sent.get(key).map(String::as_str)
    }

    /// **`STOE-arrival`.** Keep that the post whose `Idempotency-Key` is
    /// `key` was handed to `step`, and its record held under `held`.
    pub fn keep_sent(&mut self, key: impl Into<String>, held: impl Into<String>) {
        self.sent.insert(key.into(), held.into());
    }

    /// Keep `held` to be looked at again at `wake`.
    fn keep(&mut self, held: Held<R>, wake: Option<u64>) {
        let id = held.id().to_string();
        if let Some(wake) = wake {
            self.wakes.insert((wake, id.clone()));
        }
        if let Some(number) = held.command {
            self.commands.insert(number, id.clone());
        }
        let command = held.command;
        let kept = Kept { held, wake };
        match self.index.get(&id).and_then(|at| self.kept.get_mut(*at)) {
            Some(before) => {
                if let Some(old) = before.held.command.filter(|old| Some(*old) != command) {
                    self.commands.remove(&old);
                }
                if let Some(old) = before.wake.filter(|old| Some(*old) != wake) {
                    self.wakes.remove(&(old, id));
                }
                *before = kept;
            }
            None => {
                self.index.insert(id, self.kept.len());
                self.kept.push(kept);
            }
        }
    }
}

impl<R> MemoryStore<R> {
    /// A new ID: the next whole number, written out.
    fn next_id(&mut self) -> String {
        self.identified += 1;
        self.identified.to_string()
    }

    /// Let the record held under `id` go, from what is kept and from every
    /// index.
    fn drop_record(&mut self, id: &str) {
        let Some(at) = self.index.remove(id) else {
            return;
        };
        let gone = self.kept.remove(at);
        if let Some(wake) = gone.wake {
            self.wakes.remove(&(wake, id.to_string()));
        }
        if let Some(number) = gone.held.command {
            self.commands.remove(&number);
        }
        // The records after it moved up one place.
        for place in self.index.values_mut() {
            if *place > at {
                *place -= 1;
            }
        }
    }
}

impl<R: Clone> Store<R> for MemoryStore<R> {
    type Error = Infallible;

    fn id(&mut self) -> Result<String, Infallible> {
        Ok(self.next_id())
    }

    fn number(&mut self) -> Result<u64, Infallible> {
        self.numbered += 1;
        Ok(self.numbered)
    }

    fn commanded(&self, number: u64) -> Result<Option<Held<R>>, Infallible> {
        let id = self.commands.get(&number);
        Ok(id.and_then(|id| self.get(id)).cloned())
    }

    fn due(&self, now: u64) -> Result<Vec<Held<R>>, Infallible> {
        Ok(self
            .wakes
            .iter()
            .take_while(|(wake, _)| *wake <= now)
            .filter_map(|(_, id)| self.get(id))
            .cloned()
            .collect())
    }

    fn save(&mut self, held: Held<R>, wake: Option<u64>) -> Result<(), Infallible> {
        self.keep(held, wake);
        Ok(())
    }

    fn forget(&mut self, id: &str) -> Result<(), Infallible> {
        self.drop_record(id);
        Ok(())
    }

    fn next_wake(&self) -> Result<Option<u64>, Infallible> {
        Ok(self.wakes.first().map(|(wake, _)| *wake))
    }
}
