//! `Journal`: a sto's store that survives a restart.
//!
//! The engine's [`Store`] over one append-only file. Every record a step
//! saves or lets go and each number it hands a command is one line of
//! JSON, written and flushed
//! to the disk before the step is replied to; opening the file again replays
//! it, so the sto holds after a restart what it held before, each record in
//! its state with `since`, the time it entered it, beside it, and its wake
//! time (`STOE-host`). A journal saved before `since` was kept beside the
//! record holds `entered_at` in its place: it is not read. Nor is one saved
//! before the state was kept beside the record, in a `state` beside `since`.
//!
//! The store is crash-only: there is no clean shutdown to run, and a process
//! killed at any moment leaves a file that opens again. A line ends with its
//! newline, the last byte written, so a file's tail with no newline is a
//! write that never finished, in a step that was never replied to.
//! [`Journal::open`] cuts that tail off and carries on.
//!
//! A step is one write ([`Keep::one_write`]): its lines are held while it
//! runs and written, with the `Idempotency-Key` of the post the step was
//! handed, as one line: a file cut anywhere in that line holds all of
//! them or none, so a record is never held without its key
//! (`STOE-arrival`). A step that fails writes nothing.
//!
//! Nothing produced is kept (**`STOE-no-produce`**): a file with a line of
//! what a step produced is not one this store writes.

use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use stoe_engine::{Engine, Held, MemoryStore, Stepped, Store};
use stoe_host::keep::{self, Keep};
use stoe_host::serve::Served;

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
    /// A record let go (`STOE-gone`): nothing of it is held after this
    /// line.
    Forgotten(String),
    /// **`STOE-arrival`.** A post the host handed to `step`, by its
    /// `Idempotency-Key`, with the ID its record was held under (R16).
    Sent(String, String),
    /// One step's lines, written as one: replayed in order, all of them or,
    /// when the line was cut, none.
    Step(Vec<Line<R>>),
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
    /// See [`Line::Step`]: each line as it was written.
    Step(Vec<serde_json::Value>),
}

/// The writes of one step, held until the host writes them as one line.
#[derive(Debug)]
struct Holding<R> {
    /// Each line the step wrote, in order.
    lines: Vec<serde_json::Value>,
    /// The store as it was before the step, put back when the line cannot
    /// be written: nothing is in memory that is not on the disk.
    before: MemoryStore<R>,
}

/// A sto's records, kept in one file.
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
    /// The replay of the file, each post's key the host handed to `step`
    /// among it.
    kept: MemoryStore<R>,
    /// A step's writes, while the host holds them.
    holding: Option<Holding<R>>,
}

/// Replay `line` onto `kept`, as [`Journal::open`] reads it.
fn replay<R: Clone>(line: Line<R>, kept: &mut MemoryStore<R>) {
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
        Line::Sent(key, held) => kept.keep_sent(key, held),
        Line::Step(lines) => {
            for line in lines {
                replay(line, kept);
            }
        }
    }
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
            replay(line, &mut kept);
        }

        Ok(Self {
            file,
            len: whole as u64,
            kept,
            holding: None,
        })
    }

    /// Every record held, in the order each was first saved.
    pub fn held(&self) -> Vec<&Held<R>> {
        self.kept.iter().collect()
    }

    /// Write `line` and flush it to the disk, or, while a step's writes are
    /// held, add it to them.
    fn write(&mut self, line: &Wrote<'_, R>) -> io::Result<()> {
        if let Some(holding) = &mut self.holding {
            holding.lines.push(serde_json::to_value(line)?);
            return Ok(());
        }
        self.append(line)
    }

    /// Write `line` and flush it to the disk. A write that fails leaves the
    /// file as it was: it is cut back to its last whole line.
    fn append(&mut self, line: &Wrote<'_, R>) -> io::Result<()> {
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

impl<R> Journal<R>
where
    R: Clone + Serialize + DeserializeOwned,
{
    /// Hold every line from here on, keeping what the store holds now to
    /// put back. Holding already, this changes nothing.
    fn hold(&mut self) {
        if self.holding.is_none() {
            self.holding = Some(Holding {
                lines: Vec::new(),
                before: self.kept.clone(),
            });
        }
    }

    /// Put back what the store held before [`Journal::hold`], and hold no
    /// more: nothing held is written.
    fn put_back(&mut self) {
        if let Some(Holding { before, .. }) = self.holding.take() {
            self.kept = before;
        }
    }

    /// Write the lines held, with the line that the post whose key is in
    /// `sent` was handed to `step` and held under `held` when there is one,
    /// as one [`Line::Step`], and flush it; then keep the key. Nothing held
    /// writes nothing.
    ///
    /// A line that cannot be written leaves the file as it was, and the
    /// store holds what it held before [`Journal::hold`].
    fn write_held(&mut self, sent: Option<(&str, &str)>) -> io::Result<()> {
        let (mut lines, before) = match self.holding.take() {
            Some(Holding { lines, before }) => (lines, Some(before)),
            None => (Vec::new(), None),
        };
        if let Some((key, held)) = sent {
            lines.push(serde_json::to_value(Wrote::<R>::Sent(key, held))?);
        }
        if lines.is_empty() {
            return Ok(());
        }
        if let Err(error) = self.append(&Wrote::Step(lines)) {
            if let Some(before) = before {
                self.kept = before;
            }
            return Err(error);
        }
        if let Some((key, held)) = sent {
            self.kept.keep_sent(key, held);
        }
        Ok(())
    }
}

impl<R> Keep<R> for Journal<R>
where
    R: Clone + Serialize + DeserializeOwned,
{
    fn sent(&self, key: &str) -> io::Result<Option<String>> {
        Ok(self.kept.sent(key).map(str::to_string))
    }

    /// Hold every line `work` writes, and write them, with the key, as one
    /// line ([`Line::Step`]). When `work` fails, or the line cannot be
    /// written, nothing is written and the store holds what it held before.
    fn one_write<E>(
        engine: &mut Engine<R, Self>,
        key: Option<&str>,
        work: impl FnOnce(&mut Engine<R, Self>) -> Result<Stepped, E>,
    ) -> io::Result<Result<Stepped, E>> {
        engine.store_mut().hold();
        let stepped = work(engine);
        match &stepped {
            Ok(done) => engine.store_mut().write_held(keep::kept(key, done))?,
            Err(_) => engine.store_mut().put_back(),
        }
        Ok(stepped)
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
