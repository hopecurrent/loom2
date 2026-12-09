//! `Journal`: a loom's store that survives a restart.
//!
//! The engine's [`Store`] over one append-only file. Every record a step
//! saves and everything it produces is one line of JSON, written and flushed
//! to the disk before the step is replied to; opening the file again replays
//! it, so the loom holds after a restart what it held before, each record in
//! its state with the time it entered it and its wake time (`LOOM-host`).
//!
//! The store is crash-only: there is no clean shutdown to run, and a process
//! killed at any moment leaves a file that opens again. A line ends with its
//! newline, the last byte written, so a file's tail with no newline is a
//! write that never finished, in a step that was never replied to.
//! [`Journal::open`] cuts that tail off and carries on.
//!
//! A step appends what a record produced before it saves the record. A
//! process killed between the two finds the record as it was and steps it
//! again: an envelope is produced twice under one ID, and none is lost.

use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
};

use loom_core::Envelope;
use loom_engine::{Held, MemoryStore, Store};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::weave::Served;

/// One line of the file: what one call to the store was handed.
#[derive(Deserialize)]
enum Line<R> {
    /// A record as a step left it, with its wake time.
    Saved(Held<R>, Option<u64>),
    /// What a step produced, as it was handed over to be appended.
    Produced(Vec<Envelope>),
}

/// A [`Line`] as it is written, borrowing what it carries.
#[derive(Serialize)]
enum Wrote<'a, R> {
    /// See [`Line::Saved`].
    Saved(&'a Held<R>, Option<u64>),
    /// See [`Line::Produced`].
    Produced(&'a [Envelope]),
}

/// A loom's records and what it produced, kept in one file.
///
/// The file is the store; what is in memory is a replay of it, kept so that
/// a step or a poll does not read the disk. Nothing is in memory that is not
/// on the disk.
#[derive(Debug)]
pub struct Journal<R> {
    /// The file, open for append.
    file: File,
    /// The length of the file's whole lines, in bytes: where a failed write
    /// is cut back to.
    len: u64,
    /// The replay of the file.
    kept: MemoryStore<R>,
}

impl<R> Journal<R>
where
    R: Clone + Serialize + DeserializeOwned,
{
    /// Open the store kept in the file at `path`, creating the file if there
    /// is none, and replay what it holds.
    ///
    /// A tail with no newline is a write a crash cut short: it is removed
    /// from the file and the store opens without it. The directory the file
    /// lives in is not created.
    ///
    /// # Errors
    ///
    /// An [`io::Error`] when the file cannot be opened, read or cut back, and
    /// one of kind [`io::ErrorKind::InvalidData`] naming the line when a
    /// whole line is not one this store wrote: that is damage, not a crash,
    /// and the store does not guess past it.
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

        let mut kept = MemoryStore::new();
        for (number, line) in bytes.split(|byte| *byte == b'\n').enumerate() {
            if line.is_empty() {
                continue;
            }
            let line: Line<R> = serde_json::from_slice(line).map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("line {}: {error}", number + 1),
                )
            })?;
            // The store in memory cannot fail.
            match line {
                Line::Saved(held, wake) => {
                    let Ok(()) = kept.save(held, wake);
                }
                Line::Produced(produced) => {
                    let Ok(_) = kept.append(produced);
                }
            }
        }

        Ok(Self {
            file,
            len: whole as u64,
            kept,
        })
    }

    /// Every record held, in the order each was first saved.
    pub fn held(&self) -> Vec<&Held<R>> {
        self.kept.iter().collect()
    }

    /// What was produced, the latest envelope of each ID.
    pub fn produced(&self) -> &[Envelope] {
        self.kept.produced()
    }

    /// Write `line` and flush it to the disk. A write that fails leaves the
    /// file as it was: it is cut back to its last whole line.
    fn write(&mut self, line: &Wrote<'_, R>) -> io::Result<()> {
        let mut bytes = serde_json::to_vec(line)?;
        bytes.push(b'\n');

        let written = self
            .file
            .write_all(&bytes)
            .and_then(|()| self.file.sync_data());
        if let Err(error) = written {
            // Best effort: if the cut fails too, the next open removes a
            // tail with no newline.
            let _ = self.file.set_len(self.len);
            return Err(error);
        }
        self.len += bytes.len() as u64;
        Ok(())
    }
}

impl<R> Store<R> for Journal<R>
where
    R: Clone + Serialize + DeserializeOwned,
{
    type Error = io::Error;

    fn holds(&self, id: &str) -> io::Result<bool> {
        let Ok(holds) = self.kept.holds(id);
        Ok(holds)
    }

    fn named(&self, arrival: &Envelope) -> io::Result<Option<Held<R>>> {
        let Ok(named) = self.kept.named(arrival);
        Ok(named)
    }

    fn due(&self, now: u64) -> io::Result<Vec<Held<R>>> {
        let Ok(due) = self.kept.due(now);
        Ok(due)
    }

    /// Write the record's line and flush it, then keep the record.
    fn save(&mut self, held: Held<R>, wake: Option<u64>) -> io::Result<()> {
        self.write(&Wrote::Saved(&held, wake))?;
        let Ok(()) = self.kept.save(held, wake);
        Ok(())
    }

    /// Write the line and flush it, then append as the store in memory
    /// does. The line carries the envelopes as they were handed over; a
    /// replay appends the same envelopes in the same order, so it stamps
    /// them the same.
    fn append(&mut self, produced: Vec<Envelope>) -> io::Result<Vec<Envelope>> {
        self.write(&Wrote::Produced(&produced))?;
        let Ok(appended) = self.kept.append(produced);
        Ok(appended)
    }

    fn next_wake(&self) -> io::Result<Option<u64>> {
        let Ok(wake) = self.kept.next_wake();
        Ok(wake)
    }
}

impl<R> Served<R> for Journal<R>
where
    R: Clone + Serialize + DeserializeOwned,
{
    fn held_of(&self, record_type: &str, since: u64) -> io::Result<Vec<Held<R>>> {
        let Ok(held) = self.kept.held_of(record_type, since);
        Ok(held)
    }

    fn produced_of(&self, record_type: &str, since: u64) -> io::Result<Vec<Envelope>> {
        let Ok(produced) = self.kept.produced_of(record_type, since);
        Ok(produced)
    }
}

#[cfg(test)]
mod tests {
    //! What only the journal's private parts can show: a write that fails.

    use std::error::Error;
    use std::fs;

    use serde_json::{Value, json};

    use super::*;

    /// **`LOOM-host`.** A record whose line cannot be written is not kept,
    /// and neither is what a step produced: the step fails, so a sender is
    /// never replied to for a record a restart would lose. The file handle
    /// here is read-only, which makes every write fail.
    #[test]
    fn looms_host_journal_that_cannot_write_keeps_nothing() -> Result<(), Box<dyn Error>> {
        let path = std::env::temp_dir().join(format!(
            "loom-journal-{}-cannot-write.jsonl",
            std::process::id()
        ));
        fs::write(&path, b"")?;
        let mut journal: Journal<Value> = Journal {
            file: File::open(&path)?,
            len: 0,
            kept: MemoryStore::new(),
        };
        let produced = Envelope {
            input: None,
            id: "r1::note".to_string(),
            envelope_type: "note".to_string(),
            schema_version: 1,
            produced_by: "loom::test".to_string(),
            produced_at: 1_000,
            depends_on: vec!["r1".to_string()],
            record: json!({}),
        };

        let saved = journal.save(Held::starting("r1", json!({}), 0), Some(5));
        let appended = journal.append(vec![produced]);
        let on_disk = fs::read(&path);
        fs::remove_file(&path)?;

        assert!(saved.is_err());
        assert!(appended.is_err());
        assert!(journal.held().is_empty());
        assert!(journal.produced().is_empty());
        assert_eq!(journal.next_wake()?, None);
        assert!(journal.due(u64::MAX)?.is_empty());
        assert!(on_disk?.is_empty());
        Ok(())
    }
}
