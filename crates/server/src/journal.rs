//! `Journal`: a loom's store that survives a restart.
//!
//! The engine's [`Store`] over one append-only file. Every record a step
//! saves or lets go, everything it produces and each number it hands a
//! command is one line of JSON, written and flushed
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
    /// A record as a step left it, with its wake time. Boxed, as it is the
    /// largest line by far; it is written as the record itself.
    Saved(Box<Held<R>>, Option<u64>),
    /// What a step produced, as it was handed over to be appended.
    Produced(Vec<Envelope>),
    /// A number handed out for a command: the next one. A replay hands it
    /// out again, so a number is never handed out twice, across a restart
    /// too.
    Numbered,
    /// A record let go (`LOOM-gone`): nothing of it is held after this
    /// line.
    Forgotten(String),
}

/// A [`Line`] as it is written, borrowing what it carries.
#[derive(Serialize)]
enum Wrote<'a, R> {
    /// See [`Line::Saved`].
    Saved(&'a Held<R>, Option<u64>),
    /// See [`Line::Produced`].
    Produced(&'a [Envelope]),
    /// See [`Line::Numbered`].
    Numbered,
    /// See [`Line::Forgotten`].
    Forgotten(&'a str),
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
                    let Ok(()) = kept.save(*held, wake);
                }
                Line::Produced(produced) => {
                    let Ok(_) = kept.append(produced);
                }
                Line::Numbered => {
                    let Ok(_) = kept.number();
                }
                Line::Forgotten(id) => {
                    let Ok(()) = kept.forget(&id);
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

    /// Write the line that a number was handed out and flush it, then
    /// hand it out: a number whose line is not on the disk is not handed
    /// out.
    fn number(&mut self) -> io::Result<u64> {
        self.write(&Wrote::Numbered)?;
        let Ok(number) = self.kept.number();
        Ok(number)
    }

    fn commanded(&self, number: u64) -> io::Result<Option<Held<R>>> {
        let Ok(held) = self.kept.commanded(number);
        Ok(held)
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

    /// Write the line that the record is let go and flush it, then let it
    /// go.
    fn forget(&mut self, id: &str) -> io::Result<()> {
        self.write(&Wrote::Forgotten(id))?;
        let Ok(()) = self.kept.forget(id);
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
mod tests;
