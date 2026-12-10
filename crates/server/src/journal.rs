//! `Journal`: a loom's store that survives a restart.
//!
//! The engine's [`Store`] over one append-only file. Every record a step
//! saves or lets go and each number it hands a command is one line of
//! JSON, written and flushed
//! to the disk before the step is replied to; opening the file again replays
//! it, so the loom holds after a restart what it held before, each record in
//! its state with `since`, the time it entered it, beside it, and its wake
//! time (`LOOM-host`). A journal saved before `since` was kept beside the
//! record holds `entered_at` in its place: it is not read.
//!
//! The store is crash-only: there is no clean shutdown to run, and a process
//! killed at any moment leaves a file that opens again. A line ends with its
//! newline, the last byte written, so a file's tail with no newline is a
//! write that never finished, in a step that was never replied to.
//! [`Journal::open`] cuts that tail off and carries on.
//!
//! Nothing produced is kept (**`LOOM-no-produce`**): a file with a line of
//! what a step produced is not one this store writes.

use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
};

use loom_engine::{Held, MemoryStore, Store};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::weave::{Sent, Served};

/// One line of the file: what one call to the store was handed.
#[derive(Deserialize)]
enum Line<R> {
    /// A record as a step left it, with its wake time. Boxed, as it is the
    /// largest line by far; it is written as the record itself.
    Saved(Box<Held<R>>, Option<u64>),
    /// A number handed out for a command: the next one. A replay hands it
    /// out again, so a number is never handed out twice, across a restart
    /// too.
    Numbered,
    /// An ID handed out for a record placed: the next one. A replay hands
    /// it out again, as for [`Line::Numbered`].
    Identified,
    /// A record let go (`LOOM-gone`): nothing of it is held after this
    /// line.
    Forgotten(String),
    /// **`LOOM-arrival`.** An envelope the host handed to `step`, by its
    /// ID, with the ID its record was held under (R16).
    Sent(String, String),
}

/// A [`Line`] as it is written, borrowing what it carries.
#[derive(Serialize)]
enum Wrote<'a, R> {
    /// See [`Line::Saved`].
    Saved(&'a Held<R>, Option<u64>),
    /// See [`Line::Numbered`].
    Numbered,
    /// See [`Line::Identified`].
    Identified,
    /// See [`Line::Forgotten`].
    Forgotten(&'a str),
    /// See [`Line::Sent`].
    Sent(&'a str, &'a str),
}

/// A loom's records, kept in one file.
///
/// The file is the store; what is in memory is a replay of it, kept so that
/// a step or a read of what is held does not read the disk. Nothing is in memory that is not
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
    /// Each envelope the host handed to `step`, with the ID its record was
    /// held under, in the order the file says.
    sent: Vec<(String, String)>,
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
        let mut sent = Vec::new();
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
                Line::Numbered => {
                    let Ok(_) = kept.number();
                }
                Line::Identified => {
                    let Ok(_) = kept.id();
                }
                Line::Forgotten(id) => {
                    let Ok(()) = kept.forget(&id);
                }
                Line::Sent(envelope, held) => sent.push((envelope, held)),
            }
        }

        Ok(Self {
            file,
            len: whole as u64,
            kept,
            sent,
        })
    }

    /// Every record held, in the order each was first saved.
    pub fn held(&self) -> Vec<&Held<R>> {
        self.kept.iter().collect()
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

    /// Write the line that an ID was handed out and flush it, then hand
    /// it out, as [`Store::number`] does.
    fn id(&mut self) -> io::Result<String> {
        self.write(&Wrote::Identified)?;
        let Ok(id) = self.kept.id();
        Ok(id)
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

    fn next_wake(&self) -> io::Result<Option<u64>> {
        let Ok(wake) = self.kept.next_wake();
        Ok(wake)
    }
}

impl<R> Sent<R> for Journal<R>
where
    R: Clone + Serialize + DeserializeOwned,
{
    fn sent(&self) -> Vec<(String, String)> {
        self.sent.clone()
    }

    /// Write the line that the envelope was handed to `step` and flush it,
    /// then keep it.
    fn keep_sent(&mut self, envelope: &str, held: &str) -> io::Result<()> {
        self.write(&Wrote::Sent(envelope, held))?;
        self.sent.push((envelope.to_string(), held.to_string()));
        Ok(())
    }
}

impl<R> Served<R> for Journal<R>
where
    R: Clone + Serialize + DeserializeOwned,
{
    fn every_held(&self) -> io::Result<Vec<Held<R>>> {
        let Ok(held) = self.kept.every_held();
        Ok(held)
    }
}

#[cfg(test)]
mod tests;
