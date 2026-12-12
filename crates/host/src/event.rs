//! The events a host says, each a CloudEvent, version 1.0, as JSON
//! (decision 0025, points 1 and 2, and "Read without asking"): the six of
//! the trace, and what a weave says (decision 0046).
//!
//! Built here, with no input or output and no clock, so that every host
//! says them alike: the time and the event's ID are handed in. What a host
//! does with an event, a command handed it on its stdin or an address it
//! is posted to, is the host's own. No event is kept.
//!
//! An event is `specversion`, `id`, `source` (the weave's name), `type`,
//! `time`, `subject` (the record's ID) and `data`, which holds what applies
//! of `from`, `to`, `reason`, `message`, `command`, `exit`, `stderr` and
//! `duration_ms`:
//!
//! | type | `data` |
//! |---|---|
//! | `stol.record.posted` | `to`, `reason` (`Posted`) |
//! | `stol.record.refused` | `reason` (`Refused`), `message` |
//! | `stol.record.moved` | `from`, `to`, `reason` |
//! | `stol.record.gone` | `from`, `reason` (`Gone` for a record let go, `Deleted` for one deleted) |
//! | `stol.command.started` | `from`, `command` |
//! | `stol.command.ended` | `from`, `command`, `exit`, `stderr`, `duration_ms`; `reason` (`TimedOut`) and `message` when they apply |
//! | `stol.record.said` | `say`, `from`, `to` |
//!
//! The first six are the trace: what the stol itself says of a record. A
//! weave may name, under `says.trace`, fields of its records (decisions
//! 0039 and 0046). Then every event of the trace carries, in
//! `data.record`, those of them the record has, as it is when the event is
//! said; `refused` carries them from what was posted. A way out's `say` is
//! said as `stol.record.said`, just after the `moved` of that move, with
//! the name in `data.say` and the fields `says` defines for it, and only
//! those, in `data.record`. Named fields that write as more than
//! [`RECORD_KEEP`] bytes of JSON are left out, and `data` says
//! `"record_cut": true` in their place. A weave with no `says` says each
//! event of the trace as before decision 0039, byte for byte.
//!
//! What both hosts do alike with them is written here once (decision 0034,
//! point 6): the events a step makes, in their order ([`Event::stepped`]),
//! the event a command's ending is said as ([`Event::ending`]), the line
//! said of a record that is gone ([`gone_line`]), and an address up to its
//! query ([`label`]).

use serde::Serialize;
use stol_engine::construct::Line;
use stol_engine::step::{Ending, Gone, Moved, Reason};
use stol_engine::{Carried, Carry, Stepped};

/// What a stderr that was cut starts with, and the end of a stderr that is
/// kept: the engine's, because `step` keeps the log's end as the events
/// keep theirs (decision 0034, point 3).
pub use stol_engine::step::{CUT, kept_end};

/// The CloudEvents version every event says.
pub const SPECVERSION: &str = "1.0";

/// The media type of one event written as JSON, as an address is posted it
/// (CloudEvents' structured mode).
pub const CONTENT_TYPE: &str = "application/cloudevents+json";

/// How much of the end of one command's stderr is kept when the threading
/// says nothing: 8 KB (decision 0025, point 5).
pub const LOG_KEEP: usize = 8 * 1024;

/// How many bytes the named fields of a record may write as, as JSON, for
/// one event to carry them: 16 KiB (decision 0039, point 15).
pub const RECORD_KEEP: usize = 16 * 1024;

/// Which event it is: one of the six of the trace, or what a weave said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A record arrived and is held.
    Posted,
    /// A record arrived and was refused: nothing is held for it.
    Refused,
    /// A record took a way out.
    Moved,
    /// A record was let go.
    Gone,
    /// A state's command was started for a record.
    Started,
    /// A state's command ended.
    Ended,
    /// A record took a way out that says a name (decision 0046). Not of
    /// the trace.
    Said,
}

impl Kind {
    /// The six of the trace, in the order decision 0025 names them.
    pub const ALL: [Self; 6] = [
        Self::Posted,
        Self::Refused,
        Self::Moved,
        Self::Gone,
        Self::Started,
        Self::Ended,
    ];

    /// The CloudEvents `type` of this kind, as an adapter's `events` names
    /// it: `stol.record.posted` and so on.
    #[must_use]
    pub const fn type_name(self) -> &'static str {
        match self {
            Self::Posted => "stol.record.posted",
            Self::Refused => "stol.record.refused",
            Self::Moved => "stol.record.moved",
            Self::Gone => "stol.record.gone",
            Self::Started => "stol.command.started",
            Self::Ended => "stol.command.ended",
            Self::Said => "stol.record.said",
        }
    }

    /// The kind whose `type` is `name`, when it is one of the six.
    #[must_use]
    pub fn of_type(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.type_name() == name)
    }
}

/// What an event's `data` holds: what applies of the eight, and what a
/// weave names of the record (decision 0039). A field that does not apply
/// is left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Data {
    /// The state the record left, or is in while its command runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The state the record entered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// Why, as one of the reasons.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
    /// Words: why a record was refused, or why a command has no exit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The state's command line, as the weave writes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The command's exit status, when it exited.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    /// The kept end of what the command wrote on its stderr ([`kept_end`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stderr: Option<String>,
    /// How long the command ran, in milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// The name a way out said, on a `said` (decision 0046).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub say: Option<String>,
    /// The named fields the record has, and their values; left out when it
    /// has none of them, or when they are too long to carry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record: Option<Carried>,
    /// `true` when the named fields wrote as more than [`RECORD_KEEP`]
    /// bytes and `record` was left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record_cut: Option<bool>,
}

impl Data {
    /// The way `moved` took: the state it left and the state it entered.
    fn way(moved: &Moved) -> Self {
        Self {
            from: Some(moved.from.clone()),
            to: Some(moved.to.clone()),
            ..Self::default()
        }
    }
}

/// One event, before it is given its ID, its source and its time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// Which of the six it is.
    pub kind: Kind,
    /// The record's ID; for a record refused, which has none, the ID its
    /// sender gave it.
    pub subject: String,
    /// What applies of the eight.
    pub data: Data,
}

impl Event {
    /// The record held under `id` arrived and was placed in the state `to`.
    #[must_use]
    pub fn posted(id: &str, to: &str) -> Self {
        Self::of(
            Kind::Posted,
            id,
            Data {
                to: Some(to.to_string()),
                reason: Some(Reason::Posted),
                ..Data::default()
            },
        )
    }

    /// A record its sender called `subject` arrived and was refused, for the
    /// reason `message`.
    #[must_use]
    pub fn refused(subject: &str, message: &str) -> Self {
        Self::of(
            Kind::Refused,
            subject,
            Data {
                reason: Some(Reason::Refused),
                message: Some(message.to_string()),
                ..Data::default()
            },
        )
    }

    /// A record took a way out, as `step` says it did, with the record's
    /// named fields as the step gives them.
    #[must_use]
    pub fn moved(moved: &Moved) -> Self {
        let data = Data {
            reason: Some(moved.reason),
            ..Data::way(moved)
        };
        Self::of(Kind::Moved, &moved.id, data).carrying(moved.record.clone())
    }

    /// **`STOL-say`.** What the way out of `moved` said, when it said
    /// something: its name, the way taken, and the fields the name is said
    /// with (decision 0046, point 10).
    #[must_use]
    pub fn said(moved: &Moved) -> Option<Self> {
        let said = moved.said.as_ref()?;
        let data = Data {
            say: Some(said.name.clone()),
            ..Data::way(moved)
        };
        Some(Self::of(Kind::Said, &moved.id, data).carrying(said.record.clone()))
    }

    /// A record is gone, as `step` says it is, with its named fields:
    /// let go, or deleted, as its reason says (decision 0044).
    #[must_use]
    pub fn gone(gone: &Gone) -> Self {
        Self::of(
            Kind::Gone,
            &gone.id,
            Data {
                from: Some(gone.from.clone()),
                reason: Some(gone.reason),
                ..Data::default()
            },
        )
        .carrying(gone.record.clone())
    }

    /// The same event, carrying `record`, the named fields of its record
    /// (decision 0039): as `data.record`, unless they write as more than
    /// [`RECORD_KEEP`] bytes of JSON, when `data` says `"record_cut": true`
    /// instead. Nothing named, nothing carried.
    #[must_use]
    pub fn carrying(mut self, record: Carried) -> Self {
        if record.is_empty() {
            return self;
        }
        // A map of JSON values with string keys: writing it cannot fail.
        let written = serde_json::to_string(&record).map_or(usize::MAX, |json| json.len());
        if written > RECORD_KEEP {
            self.data.record_cut = Some(true);
        } else {
            self.data.record = Some(record);
        }
        self
    }

    /// The command `line` of the state `from` was started for the record
    /// held under `id`.
    #[must_use]
    pub fn started(id: &str, from: &str, line: &Line) -> Self {
        Self::of(
            Kind::Started,
            id,
            Data {
                from: Some(from.to_string()),
                command: Some(written(line)),
                ..Data::default()
            },
        )
    }

    /// The command `line` of the state `from`, started for the record held
    /// under `id`, ended after `duration_ms`. Its `exit`, `stderr`,
    /// `message` and `reason` are set on [`Event::data`] by the host, as
    /// they apply.
    #[must_use]
    pub fn ended(id: &str, from: &str, line: &Line, duration_ms: u64) -> Self {
        Self::of(
            Kind::Ended,
            id,
            Data {
                from: Some(from.to_string()),
                command: Some(written(line)),
                duration_ms: Some(duration_ms),
                ..Data::default()
            },
        )
    }

    /// The events `stepped`, what one step did, makes, in their order: a
    /// move for each record moved, each followed by what its way out said,
    /// when it said something, then one for each record gone, then one
    /// for each command started, which carries what `carry` names of the
    /// record the command is handed. A move says the reason the step says:
    /// `TimedOut` for a command that ran past its limit. What arrived is
    /// said by the host, which knows what it was posted.
    #[must_use]
    pub fn stepped(stepped: &Stepped, carry: &Carry) -> Vec<Self> {
        let moved = stepped
            .moved
            .iter()
            .flat_map(|moved| std::iter::once(Self::moved(moved)).chain(Self::said(moved)));
        let gone = stepped.gone.iter().map(Self::gone);
        let started = stepped.started.iter().map(|started| {
            Self::started(&started.id, &started.state, &started.line)
                .carrying(carry.carried(&started.record, &[]))
        });
        moved.chain(gone).chain(started).collect()
    }

    /// The command `line` of the state `from`, started for the record held
    /// under `id`, ended after `duration_ms` as `ending` says, the ending
    /// the record's log is told: its exit and the kept end of its stderr.
    /// `message` is what the host said of an ending with no exit to tell,
    /// in its own words: the signal that ended it, or why it was lost or
    /// never started. One that ran past its limit says `TimedOut`.
    #[must_use]
    pub fn ending(
        id: &str,
        from: &str,
        line: &Line,
        duration_ms: u64,
        ending: &Ending,
        message: Option<String>,
    ) -> Self {
        let mut told = Self::ended(id, from, line, duration_ms);
        told.data.exit = ending.exit;
        told.data.stderr.clone_from(&ending.stderr);
        told.data.message = message;
        if ending.timed_out {
            told.timed_out()
        } else {
            told
        }
    }

    /// The same event, said of a command the host killed at its time
    /// limit: a move whose reason is `Failed` is `TimedOut` instead, and an
    /// ending says `TimedOut` (decision 0025). The engine never says it:
    /// only the host knows it killed the command.
    #[must_use]
    pub fn timed_out(mut self) -> Self {
        let failed = self.data.reason == Some(Reason::Failed);
        if failed || self.kind == Kind::Ended {
            self.data.reason = Some(Reason::TimedOut);
        }
        self
    }

    fn of(kind: Kind, subject: &str, data: Data) -> Self {
        Self {
            kind,
            subject: subject.to_string(),
            data,
        }
    }

    /// The event as one CloudEvent written as JSON on one line: `id`, which
    /// the host makes unique within `source`, the weave's name, and `time`,
    /// in Unix milliseconds, written as RFC 3339 in UTC ([`rfc3339`]).
    #[must_use]
    pub fn to_json(&self, source: &str, id: &str, time_ms: u64) -> String {
        let wire = Wire {
            specversion: SPECVERSION,
            id,
            source,
            kind: self.kind.type_name(),
            time: rfc3339(time_ms),
            subject: &self.subject,
            data: &self.data,
        };
        // Strings and numbers only, with string keys: writing it cannot fail.
        serde_json::to_string(&wire).unwrap_or_default()
    }
}

/// **`STOL-gone`.** The one line a host writes of a record that is
/// `gone`, with the state it left: nothing else of it is kept. A record
/// deleted is said so (`STOL-delete`).
#[must_use]
pub fn gone_line(gone: &Gone) -> String {
    if gone.reason == Reason::Deleted {
        return format!("stol: a record in {:?} was deleted and is gone", gone.from);
    }
    format!(
        "stol: a record left {:?} for nowhere and is gone",
        gone.from
    )
}

/// An address up to its query, which may be long or hold a key: what an
/// adapter that posts to it is called.
#[must_use]
pub fn label(url: &str) -> String {
    url.split('?').next().unwrap_or(url).to_string()
}

/// An event as it is written, in the order the attributes are written.
#[derive(Serialize)]
struct Wire<'a> {
    specversion: &'static str,
    id: &'a str,
    source: &'a str,
    #[serde(rename = "type")]
    kind: &'static str,
    time: String,
    subject: &'a str,
    data: &'a Data,
}

/// A command line as one string: a line as it is written, a list its items
/// with a space between.
fn written(line: &Line) -> String {
    match line {
        Line::String(line) => line.clone(),
        Line::List(list) => list.join(" "),
    }
}

/// `ms`, Unix milliseconds, as an RFC 3339 time in UTC with milliseconds:
/// `2026-12-10T09:00:05.501Z`.
#[must_use]
pub fn rfc3339(ms: u64) -> String {
    let days = ms / 86_400_000;
    let of_day = ms % 86_400_000;
    let (year, month, day) = civil(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        of_day / 3_600_000,
        of_day / 60_000 % 60,
        of_day / 1_000 % 60,
        of_day % 1_000,
    )
}

/// The year, month and day `days` after 1970-01-01, in the proleptic
/// Gregorian calendar (Howard Hinnant's `civil_from_days`).
const fn civil(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let of_era = z % 146_097;
    let year_of_era = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + if month <= 2 { 1 } else { 0 };
    (year, month, day)
}
