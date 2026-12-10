//! Core types shared across every loom. No domain knowledge here.

use serde::{Deserialize, Serialize};

/// The times a guard is handed, both in Unix milliseconds: the time now, and
/// the time the record entered the state it is in. Only `after` reads them
/// (decision 0019): an expression reads no time.
///
/// Neither is read from a clock or from the record: whoever holds the record
/// keeps when it entered its state, and hands that in beside `now`. A bare
/// time converts to one with nothing elapsed, a record that has only just
/// entered its state, which is what an arriving envelope is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Times {
    /// The time now.
    pub now: u64,
    /// When the record entered the state it is in.
    pub entered_at: u64,
}

impl Times {
    /// The time `now`, for a record that entered its state at that moment.
    #[must_use]
    pub const fn at(now: u64) -> Self {
        Self {
            now,
            entered_at: now,
        }
    }

    /// The same time now, for a record that entered its state at
    /// `entered_at`.
    #[must_use]
    pub const fn entered(self, entered_at: u64) -> Self {
        Self {
            now: self.now,
            entered_at,
        }
    }

    /// How long the record has been in its state, in milliseconds. A record
    /// said to have entered after `now` has been there no time at all.
    #[must_use]
    pub const fn in_state(self) -> u64 {
        self.now.saturating_sub(self.entered_at)
    }
}

impl From<u64> for Times {
    /// [`Times::at`]: a bare time is a record that has only just entered
    /// its state.
    fn from(now: u64) -> Self {
        Self::at(now)
    }
}

/// A guard is a pure predicate over a record, what came back, the params,
/// and the [`Times`]: the time now and the time the record entered its
/// state. Returns `None` to pass; `Some(reason)` to error. It is handed no
/// other record (decision 0019).
///
/// **`LOOM-query`.** What came back is the JSON object a state's `query`
/// printed, handed to the ways out of that state for the one try after the
/// command ended, when it passed: a guard may read it, and nothing of it is
/// kept. Every other try has none.
///
/// The times are handed in, never read: a guard that asks whether a record
/// has waited long enough gives the same result for the same four
/// arguments.
pub type Guard<R, P = ()> =
    Box<dyn Fn(&R, Option<&serde_json::Value>, &P, Times) -> Option<String> + Send + Sync>;

/// **`LOOM-exit`.** How a command ended, as a way out reads it: passed or
/// failed, and nothing else. A command that crashed, could not be started,
/// or was still running when its time limit passed has failed, as any
/// non-zero exit has. Which exit is which is the host's to read (22.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exited {
    /// The command's exit status was 0.
    Passed,
    /// Any other end: a non-zero status, a crash, no start, or no end in time.
    Failed,
}

/// One row in a DFA table: a way out of one state. `way_out()` tries the rows
/// from a record's state in the order they are written and takes the first
/// that is open.
///
/// A row owns its names, so a table may be built as well as written: the
/// name of an unnamed way out is computed.
pub struct Transition<R, P = ()> {
    /// The state this row leaves.
    pub from: String,
    /// The row's name. A step takes a row without being told its event.
    pub event: String,
    /// Optional guard function. `None` means always pass.
    pub guard: Option<Guard<R, P>>,
    /// The state this row goes to.
    pub to: String,
    /// `Some` for a way out after the state's command: open only when the
    /// command ended so (`LOOM-exit`). `None` for every other row.
    pub exited: Option<Exited>,
    /// Whether the row is a timeout, written `after`: open once the record
    /// has been in its state long enough. Its guard says how long; this says
    /// only that the row opens by time, so [`Opened::After`] can be told
    /// from [`Opened::When`] (decision 0025).
    pub timeout: bool,
}

/// Why a way out is open, as one reason (decision 0025): the kind of row
/// that was taken. A row after the state's command is opened by how the
/// command ended; any other row by its condition.
///
/// A command that ran out of time has failed, as far as core can say
/// ([`Exited::Failed`]): that it timed out is the host's to know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opened {
    /// A way out after the state's command, which passed. Written `passed`
    /// in weavecode.
    Completed,
    /// A way out after the state's command, which failed.
    Failed,
    /// A way out written `when`: its condition held.
    When,
    /// A way out with no condition, written `otherwise`.
    Otherwise,
    /// A timeout, written `after`: the record had been in its state long
    /// enough.
    After,
}

impl<R, P> Transition<R, P> {
    /// Why this row is open when it is: by how the command ended for a row
    /// after it, else [`Opened::After`] for a timeout, [`Opened::When`] for
    /// any other row with a guard, and [`Opened::Otherwise`] for a row with
    /// none.
    #[must_use]
    pub fn opened(&self) -> Opened {
        match (self.exited, self.timeout, &self.guard) {
            (Some(Exited::Passed), _, _) => Opened::Completed,
            (Some(Exited::Failed), _, _) => Opened::Failed,
            (None, true, _) => Opened::After,
            (None, false, Some(_)) => Opened::When,
            (None, false, None) => Opened::Otherwise,
        }
    }
}

/// Result of `way_out()` for one record: what a step does with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WayOut {
    /// A transition from the record's state is open: take it. When several
    /// are open, this is the first of them as the table writes them.
    Open {
        /// The transition's name.
        event: String,
        /// Target state.
        new_state: String,
        /// Why the row is open (decision 0025).
        reason: Opened,
    },
    /// No transition from the record's state is open. Not an error: the
    /// record stays where it is.
    Stays,
}

/// Every record that moves between looms is wrapped in an envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope<R = serde_json::Value> {
    /// Unique record ID.
    pub id: String,
    /// Record type for routing: "work-item", "candidate", "finding", etc.
    #[serde(rename = "type")]
    pub envelope_type: String,
    /// Schema version for evolution.
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    /// Loom ID that produced this envelope.
    #[serde(rename = "producedBy")]
    pub produced_by: String,
    /// Unix milliseconds — cursor for polling.
    #[serde(rename = "producedAt")]
    pub produced_at: u64,
    /// Envelope IDs this record depends on.
    #[serde(rename = "dependsOn")]
    pub depends_on: Vec<String>,
    /// Domain payload.
    pub record: R,
}

/// A loom's public declaration — served at `/.well-known/loom.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoomManifest {
    /// Human-readable name, e.g. "dev-loom".
    pub name: String,
    /// Unique instance ID, e.g. "dev-loom::dawn-macbook".
    pub id: String,
    /// URL where this loom is reachable.
    pub endpoint: String,
}

/// Trait for records that carry a state string.
pub trait Stateful {
    /// Return the current state.
    fn state(&self) -> &str;
    /// Set the state after a successful transition.
    fn set_state(&mut self, new_state: String);
}

/// A record with no Rust type of its own: a JSON object whose `state` field
/// is its state.
///
/// This is what lets a loom be served from a definition that is only data
/// (decision 0003). A value with no `state`, or one that is not a string, is
/// in no state at all, which no row of a table leaves; a value that is not
/// an object has no field to set, and stays as it is.
impl Stateful for serde_json::Value {
    fn state(&self) -> &str {
        self.get("state")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
    }

    fn set_state(&mut self, new_state: String) {
        if let Some(fields) = self.as_object_mut() {
            fields.insert("state".to_string(), Self::String(new_state));
        }
    }
}
