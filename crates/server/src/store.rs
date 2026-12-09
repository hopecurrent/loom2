//! `FileStore`: a record store that survives a restart.
//!
//! A [`Records`] implementation over one append-only file. Each accepted
//! envelope is one line of JSON, written and flushed to the disk before
//! [`Records::submit`] returns `Ok`; opening the file again replays it, so the
//! store holds after a restart what it held before (`LOOM-http-submit`,
//! `LOOM-envelope-poll`).
//!
//! The store is crash-only: there is no clean shutdown to run, and a process
//! killed at any moment leaves a file that opens again. A line ends with its
//! newline, the last byte written, so a file's tail with no newline is a write
//! that never finished and was never returned `Ok`. [`FileStore::open`] cuts
//! that tail off and carries on.

use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
};

use loom_core::{Envelope, Transition, WalkResult, walk};

use crate::{
    failure::StoreError,
    http::{EnvelopeView, Records, SubmitError, unix_ms},
};

/// A record store kept in one file, one envelope per line.
///
/// The file is the store; the envelopes in memory are a replay of it, kept so
/// a poll does not read the disk. An envelope is in memory only after its line
/// is on the disk.
#[derive(Debug)]
pub struct FileStore {
    inner: Mutex<Inner>,
}

/// The open file and the replay of it.
#[derive(Debug)]
struct Inner {
    /// The file, open for append.
    file: File,
    /// The length of the file's whole lines, in bytes: where a failed write
    /// is cut back to.
    len: u64,
    /// The stored envelopes, in the order their lines appear.
    records: Vec<Envelope>,
    /// The IDs of `records`, for the duplicate check.
    ids: HashSet<String>,
}

impl FileStore {
    /// Open the store kept in the file at `path`, creating the file if there
    /// is none, and replay what it holds.
    ///
    /// A tail with no newline is a write a crash cut short: it is removed from
    /// the file and the store opens without it. A line that repeats an earlier
    /// ID is skipped, so the first copy is the one kept. The directory the
    /// file lives in is not created.
    ///
    /// # Errors
    ///
    /// An [`io::Error`] when the file cannot be opened, read or cut back, and
    /// one of kind [`io::ErrorKind::InvalidData`] naming the line when a whole
    /// line is not an envelope: that is damage, not a crash, and the store
    /// does not guess past it.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(path)?;

        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;

        let whole = bytes
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |last| last + 1);
        if whole < bytes.len() {
            file.set_len(whole as u64)?;
            file.sync_data()?;
            bytes.truncate(whole);
        }

        let mut records = Vec::new();
        let mut ids = HashSet::new();
        for (number, line) in bytes.split(|byte| *byte == b'\n').enumerate() {
            if line.is_empty() {
                continue;
            }
            let envelope: Envelope = serde_json::from_slice(line).map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("line {}: {error}", number + 1),
                )
            })?;
            if ids.insert(envelope.id.clone()) {
                records.push(envelope);
            }
        }

        Ok(Self {
            inner: Mutex::new(Inner {
                file,
                len: whole as u64,
                records,
                ids,
            }),
        })
    }

    /// The file and its replay, locked.
    ///
    /// A poisoned lock is taken anyway. Memory changes only after the file
    /// has, and in one step, so a thread that panicked while holding the lock
    /// left nothing half done.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Inner {
    /// Write `envelope` as one line and flush it to the disk.
    fn append(&mut self, envelope: &Envelope) -> io::Result<()> {
        let mut line = serde_json::to_vec(envelope)?;
        line.push(b'\n');

        self.file.write_all(&line)?;
        self.file.sync_data()?;
        self.len += line.len() as u64;

        Ok(())
    }
}

impl Records for FileStore {
    fn poll(&self, record_type: &str, since: u64) -> Result<Vec<Envelope>, StoreError> {
        Ok(self
            .lock()
            .records
            .iter()
            .filter(|envelope| {
                envelope.envelope_type == record_type && envelope.produced_at > since
            })
            .cloned()
            .collect())
    }

    /// Walk `table`, then write the envelope's line and flush it before
    /// returning `Ok`.
    ///
    /// A write that fails stores nothing: the file is cut back to its last
    /// whole line and the result is an error carrying the cause. `SubmitError`
    /// has no variant for a store that could not write, so the error is a
    /// [`SubmitError::Gate`] whose message starts `record store:`.
    fn submit(
        &self,
        table: &[Transition<EnvelopeView, ()>],
        envelope: Envelope,
    ) -> Result<(), SubmitError> {
        let view = EnvelopeView(envelope);

        match walk(table, &view, &view.0.envelope_type, &(), unix_ms()) {
            WalkResult::Allowed { .. } => {}
            WalkResult::Error { reason } => return Err(SubmitError::Gate { message: reason }),
        }

        let mut inner = self.lock();
        if inner.ids.contains(&view.0.id) {
            return Ok(());
        }

        if let Err(error) = inner.append(&view.0) {
            // Best effort: if the cut fails too, the next open removes a tail
            // with no newline.
            let _ = inner.file.set_len(inner.len);
            return Err(SubmitError::Gate {
                message: format!("record store: {error}"),
            });
        }

        inner.ids.insert(view.0.id.clone());
        inner.records.push(view.0);

        Ok(())
    }
}

#[cfg(test)]
mod tests;
