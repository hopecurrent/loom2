//! The store a loom's records live in, as the engine sees it.
//!
//! **`LOOM-step-record`.** The engine asks a store for three things: the
//! record an arrival is about, which is whether its ID is held already and
//! which held record it names; the record a command's ending is about,
//! found by the number it handed the command; and the records whose wake
//! time has passed.
//! It never asks for every record, so a loom with a great many parked
//! records costs nothing to step. It saves each record it stepped with the
//! time the record next needs looking at, appends what was produced, and
//! asks for the earliest wake time saved, which is what `step` returns.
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

    /// **`LOOM-arrival`.** Whether a record is held under `id`. An arrival
    /// whose ID is held is the same record again.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    fn holds(&self, id: &str) -> Result<bool, Self::Error>;

    /// **`LOOM-input`.** The held record `arrival` names, when it names
    /// one: the first of its `dependsOn` that is known to the store.
    ///
    /// An ID is known when it is a held record's, or that of an envelope a
    /// held record produced: naming something a record produced names that
    /// record. A work item's `<id>::lease::<since>` was produced by the
    /// work item, so a result that depends on it names the work item,
    /// whichever of the item's leases it was.
    ///
    /// A held record that itself names one is a reply, and naming a reply,
    /// or a record it produced on entering a state, names the record the
    /// reply was to. Naming an effect's envelope names the record that ran
    /// the effect, a reply too: a result is for that record. The store
    /// writes that down as each record is saved and each envelope appended
    /// ([`append`](Store::append)), so finding the record is one read by key
    /// and no chain is walked.
    ///
    /// An arrival does not name itself.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    fn named(&self, arrival: &Envelope) -> Result<Option<Held<R>>, Self::Error>;

    /// **`LOOM-exit`.** A new number for a command: one this store has
    /// never handed out before, also across a reopen. The loom hands it
    /// out and reads it back; the host only passes it on.
    ///
    /// # Errors
    ///
    /// When the store could not keep that the number was handed out.
    fn number(&mut self) -> Result<u64, Self::Error>;

    /// **`LOOM-exit`.** The held record whose [`Held::command`] is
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

    /// **`LOOM-gone`.** The record held under `id` is no longer held: it
    /// has no wake time, its command's number finds nothing, and naming it,
    /// or anything it produced, names nothing. Nothing of it is kept, also
    /// across a reopen. An `id` that is not held is not an error.
    ///
    /// # Errors
    ///
    /// When the store could not let the record go: it holds it as it was.
    fn forget(&mut self, id: &str) -> Result<(), Self::Error>;

    /// Append what a record produced, in order, and reply with the
    /// envelopes as they were appended.
    ///
    /// `producedAt` is the cursor a consumer polls from, so across
    /// everything a store appends it only goes up: an envelope whose
    /// `producedAt` is not past the last one appended is given one past it.
    /// An envelope with the ID of one appended before takes its place: the
    /// latest of an ID is the one kept.
    ///
    /// Naming an envelope appended names the record its last `dependsOn`
    /// is: the record the record that produced it names, when the envelope
    /// carries that ID too, else the record that produced it. An effect's
    /// envelope carries only the ID of the record that ran the effect. A
    /// last `dependsOn` that is not a held record's ID names what naming it
    /// names.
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
    /// The ID of the held record that naming an ID names, by that ID: the
    /// ID of each envelope a held record produced, and of each held record
    /// that itself names one.
    about: HashMap<String, String>,
    /// What was produced, the latest of each ID, in the order first
    /// appended.
    produced: Vec<Envelope>,
    /// The `producedAt` of the last envelope appended.
    produced_at: u64,
    /// The last number handed out for a command; 0 when none was.
    #[serde(default)]
    numbered: u64,
    /// The ID of the held record whose present stay started each command,
    /// by the command's number.
    #[serde(default)]
    commands: HashMap<u64, String>,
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
            numbered: 0,
            commands: HashMap::new(),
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
    /// starts with, which did not arrive and so was not placed. It is due at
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

    /// The ID of the held record that naming `id` names.
    fn resolve(&self, id: &String) -> Option<&str> {
        self.about
            .get(id)
            .or_else(|| self.index.get_key_value(id).map(|(held, _)| held))
            .map(String::as_str)
    }

    /// Keep `held` to be looked at again at `wake`.
    fn keep(&mut self, held: Held<R>, wake: Option<u64>) {
        let id = held.id().to_string();
        // Naming this record names the one it names.
        if let Some(names) = &held.names {
            self.about.insert(id.clone(), names.clone());
        }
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
    /// Let the record held under `id` go, from what is kept and from every
    /// index.
    fn drop_record(&mut self, id: &str) {
        self.about.retain(|named, about| named != id && about != id);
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

    fn holds(&self, id: &str) -> Result<bool, Infallible> {
        Ok(self.index.contains_key(id))
    }

    fn named(&self, arrival: &Envelope) -> Result<Option<Held<R>>, Infallible> {
        let id = arrival
            .depends_on
            .iter()
            .find_map(|id| self.resolve(id))
            .filter(|id| *id != arrival.id);
        Ok(id.and_then(|id| self.get(id)).cloned())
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

    fn append(&mut self, produced: Vec<Envelope>) -> Result<Vec<Envelope>, Infallible> {
        let mut appended = Vec::with_capacity(produced.len());
        for mut envelope in produced {
            self.produced_at = envelope.produced_at.max(self.produced_at.saturating_add(1));
            envelope.produced_at = self.produced_at;
            // Naming the envelope names the record it came from, or the one
            // that record names when the envelope carries that ID: its last
            // `dependsOn`. That is a held record's ID; one that is not is
            // followed to the record naming it names.
            if let Some(last) = envelope.depends_on.last() {
                let from = match self.index.get_key_value(last) {
                    Some((held, _)) => held.clone(),
                    None => self.about.get(last).unwrap_or(last).clone(),
                };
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
