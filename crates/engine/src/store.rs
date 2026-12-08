//! The store a loom's records live in, as the engine sees it.
//!
//! **`LOOM-step-record`.** The engine asks a store for two things: the
//! record an arrival is about, and the records whose wake time has passed.
//! It never asks for every record, so a loom with a great many parked
//! records costs nothing to step. It saves each record it stepped with the
//! time the record next needs looking at, appends what was produced, and
//! asks for the earliest wake time saved, which is what `step` answers.
//!
//! Everything a loom knows is in its store (decision 0012): a host that
//! stops at any moment starts again from the store alone.
//!
//! [`MemoryStore`] is the store kept in memory. A host that needs its
//! records to survive keeps a store of its own behind the same trait.

use std::collections::{BTreeSet, HashMap};
use std::convert::Infallible;

use loom_core::Envelope;
use serde::{Deserialize, Serialize};

use crate::record::Held;

/// What the engine needs of the place a loom's records are kept.
pub trait Store<R> {
    /// Why the store could not do what it was asked.
    type Error: std::error::Error;

    /// The record `arrival` is about, when the loom holds one: the record
    /// held under the envelope's own ID, else the first of its `dependsOn`
    /// that is a held record's ID, or the ID of an envelope placed on a held
    /// record, or of an envelope a held record produced.
    ///
    /// That last step is how a chain is followed back: a work item's
    /// `<id>::candidate` was produced by the work item, so an admission that
    /// depends on `<id>::candidate` is about the work item.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    fn about(&self, arrival: &Envelope) -> Result<Option<Held<R>>, Self::Error>;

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

    /// Append what a record produced, in order, and answer with the
    /// envelopes as they were appended.
    ///
    /// `producedAt` is the cursor a consumer polls from, so across
    /// everything a store appends it only goes up: an envelope whose
    /// `producedAt` is not past the last one appended is given one past it.
    /// An envelope with the ID of one appended before takes its place: the
    /// latest of an ID is the one kept.
    ///
    /// # Errors
    ///
    /// When the envelopes could not be appended.
    fn append(&mut self, produced: Vec<Envelope>) -> Result<Vec<Envelope>, Self::Error>;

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

/// A loom's records, kept in memory.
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
    /// The ID of the held record an envelope is about, by the ID of each
    /// envelope placed on a held record or produced by one.
    about: HashMap<String, String>,
    /// What was produced, the latest of each ID, in the order first
    /// appended.
    produced: Vec<Envelope>,
    /// The `producedAt` of the last envelope appended.
    produced_at: u64,
}

impl<R> Default for MemoryStore<R> {
    fn default() -> Self {
        Self {
            kept: Vec::new(),
            index: HashMap::new(),
            wakes: BTreeSet::new(),
            about: HashMap::new(),
            produced: Vec::new(),
            produced_at: 0,
        }
    }
}

impl<R> MemoryStore<R> {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Hold `record` under `id` as it is, in the state it carries, which it
    /// entered at `entered_at`, in Unix milliseconds: a record the loom
    /// starts with, which did not arrive and so is not placed. It is due at
    /// once, so the first step looks at it.
    ///
    /// Duplicate IDs are idempotent: the first record wins, and keeps its
    /// time of entry. Returns whether the record was taken.
    pub fn insert(&mut self, id: impl Into<String>, record: R, entered_at: u64) -> bool {
        let id = id.into();
        if self.index.contains_key(&id) {
            return false;
        }
        self.keep(Held::starting(id, record, entered_at), Some(0));
        true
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

    /// What was produced, the latest of each ID, in the order first
    /// appended.
    #[must_use]
    pub fn produced(&self) -> &[Envelope] {
        &self.produced
    }

    /// The ID of the held record the envelope `id` is, or is about.
    fn resolve(&self, id: &String) -> Option<&str> {
        self.index
            .get_key_value(id)
            .map(|(held, _)| held)
            .or_else(|| self.about.get(id))
            .map(String::as_str)
    }

    /// Keep `held` to be looked at again at `wake`.
    fn keep(&mut self, held: Held<R>, wake: Option<u64>) {
        let id = held.id().to_string();
        for delivery in &held.placed {
            if delivery.id != id {
                self.about.insert(delivery.id.clone(), id.clone());
            }
        }
        if let Some(wake) = wake {
            self.wakes.insert((wake, id.clone()));
        }
        let kept = Kept { held, wake };
        match self.index.get(&id).and_then(|at| self.kept.get_mut(*at)) {
            Some(before) => {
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

impl<R: Clone> Store<R> for MemoryStore<R> {
    type Error = Infallible;

    fn about(&self, arrival: &Envelope) -> Result<Option<Held<R>>, Infallible> {
        let id = self
            .index
            .get_key_value(&arrival.id)
            .map(|(held, _)| held.as_str())
            .or_else(|| arrival.depends_on.iter().find_map(|id| self.resolve(id)));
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

    fn append(&mut self, produced: Vec<Envelope>) -> Result<Vec<Envelope>, Infallible> {
        let mut appended = Vec::with_capacity(produced.len());
        for mut envelope in produced {
            self.produced_at = envelope.produced_at.max(self.produced_at.saturating_add(1));
            envelope.produced_at = self.produced_at;
            // What depends on the envelope is about the record it came from.
            // A record that has just arrived is saved after what it
            // produced is appended, so it may not be held yet: then the
            // envelope's first `dependsOn` is the ID it will be held under.
            let from = envelope
                .depends_on
                .iter()
                .find_map(|id| self.resolve(id))
                .or(envelope.depends_on.first().map(String::as_str));
            if let Some(from) = from.map(str::to_string) {
                self.about.insert(envelope.id.clone(), from);
            }
            match self
                .produced
                .iter_mut()
                .find(|existing| existing.id == envelope.id)
            {
                Some(existing) => *existing = envelope.clone(),
                None => self.produced.push(envelope.clone()),
            }
            appended.push(envelope);
        }
        Ok(appended)
    }

    fn next_wake(&self) -> Result<Option<u64>, Infallible> {
        Ok(self.wakes.first().map(|(wake, _)| *wake))
    }
}
