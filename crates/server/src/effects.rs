//! The effect adapters behind the tables.
//!
//! `LOOM-effects`: a definition says what a loom produces on entering which
//! state, and the pass asks its adapter to write that envelope when a record
//! enters the state. An [`EnvelopeWriter`] is the adapter that writes them:
//! it is told how to build the `record` of each type it writes, and writes
//! the envelope with the record's own envelope in `dependsOn` and a
//! `producedAt` that only goes up. No row names an effect for that.
//!
//! A row names an effect only when it does something else, and neither the
//! dev table nor the ci table names one.
//!
//! [`EffectAdapter::produce`] is handed the record as it stands in the state
//! it has entered, and the time it entered it, so an envelope is written
//! inside the pass and its record may say something that follows from that
//! time: a `lease` says when it runs out.
//! The host takes what was written with [`EnvelopeWriter::take`] and serves
//! it:
//!
//! ```text
//! run_once(&loom, &mut records, .., &mut writer, ..).await;
//! let produced = writer.take();
//! ```

use std::time::Duration;

use loom_core::Envelope;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::domains::ci::Candidate;
use crate::domains::dev::WorkItem;
use crate::engine::{EffectAdapter, EffectError};

/// The `schemaVersion` of every envelope written here.
const SCHEMA_VERSION: u32 = 1;

/// The record of a `lease` envelope: the work a claim hands out, and until
/// when it is handed out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    /// The ID of the work item leased.
    pub id: String,
    /// The repository the work is done in, when the work item says.
    pub repository: Option<String>,
    /// The commit the work starts from, when the work item says.
    pub base: Option<String>,
    /// Where in the repository the brief for the work is, when the work
    /// item says.
    pub brief_path: Option<String>,
    /// Path prefixes the work may modify.
    pub allowed_paths: Vec<String>,
    /// Tests that must go from red to green.
    pub red_tests: Vec<String>,
    /// When the lease runs out, in Unix milliseconds.
    pub lease_expiry: u64,
}

impl Lease {
    /// The lease on `item` that runs out at `lease_expiry`, in Unix
    /// milliseconds.
    #[must_use]
    pub fn of(item: &WorkItem, lease_expiry: u64) -> Self {
        Self {
            id: item.id.clone(),
            repository: item.repository.clone(),
            base: item.base.clone(),
            brief_path: item.brief_path.clone(),
            allowed_paths: item.allowed_paths.clone(),
            red_tests: item.red_tests.clone(),
            lease_expiry,
        }
    }
}

/// Builds the `record` of a produced envelope from the record that moved and
/// the time, in Unix milliseconds, it entered the state that produces one.
pub type Payload<R> = Box<dyn Fn(&R, u64) -> Result<Value, serde_json::Error> + Send + Sync>;

/// An [`EffectAdapter`] that writes the envelopes a loom produces.
pub struct EnvelopeWriter<R> {
    /// The producing loom's ID, as its manifest names it: `producedBy`.
    loom_id: String,
    /// How the `record` of each record type this writer writes is built.
    payloads: Vec<(String, Payload<R>)>,
    /// Envelopes written and not yet taken, in the order they were written.
    written: Vec<Envelope>,
    /// The `producedAt` of the last envelope written.
    produced_at: u64,
}

impl<R> EnvelopeWriter<R> {
    /// A writer for the loom `loom_id` that writes no record type yet.
    pub fn new(loom_id: impl Into<String>) -> Self {
        Self {
            loom_id: loom_id.into(),
            payloads: Vec::new(),
            written: Vec::new(),
            produced_at: 0,
        }
    }

    /// The same writer, writing envelopes of `record_type` whose `record` is
    /// `payload` of the record that produced them and the time it entered
    /// the state that does.
    ///
    /// When a record produces one is the definition's to say
    /// (`produces(type).on_entering(state)`), not the writer's.
    #[must_use]
    pub fn payload(
        mut self,
        record_type: impl Into<String>,
        payload: impl Fn(&R, u64) -> Result<Value, serde_json::Error> + Send + Sync + 'static,
    ) -> Self {
        self.payloads.push((record_type.into(), Box::new(payload)));
        self
    }

    /// The envelopes written since the last take, in the order they were
    /// written. They are handed over once: a second take finds none.
    ///
    /// A record that enters the same state again writes an envelope with the
    /// same ID again, and a later `producedAt`.
    pub fn take(&mut self) -> Vec<Envelope> {
        std::mem::take(&mut self.written)
    }
}

impl EnvelopeWriter<WorkItem> {
    /// The dev loom's writer: it writes `lease` and `candidate` envelopes.
    ///
    /// A `lease` says what a runner needs to do the work and until when the
    /// work is its to do: see [`Lease`]. It runs out `lease` after the work
    /// item entered the state that produces it, which is the length the dev
    /// definition is given, so the two are handed the same one.
    ///
    /// A `candidate` envelope's record is a queued [`Candidate`] with the
    /// work item's ID. The finish gate has passed by then and nothing yet
    /// reports the ci checks one by one, so all three are set, as the dev
    /// loom has always sent them; real results are plan item 15.12.
    pub fn dev(loom_id: impl Into<String>, lease: Duration) -> Self {
        let lease_ms = u64::try_from(lease.as_millis()).unwrap_or(u64::MAX);
        Self::new(loom_id)
            .payload("lease", move |item, entered_at| {
                serde_json::to_value(Lease::of(item, entered_at.saturating_add(lease_ms)))
            })
            .payload("candidate", |item, _entered_at| {
                let mut candidate = Candidate::new(item.id.clone());
                candidate.merge_ok = true;
                candidate.type_ok = true;
                candidate.lint_ok = true;
                serde_json::to_value(candidate)
            })
    }
}

impl EnvelopeWriter<Candidate> {
    /// The ci loom's writer: it writes `admission` and `rejection`
    /// envelopes. Either carries the candidate as it then stands.
    pub fn ci(loom_id: impl Into<String>) -> Self {
        Self::new(loom_id)
            .payload("admission", |candidate, _entered_at| {
                serde_json::to_value(candidate)
            })
            .payload("rejection", |candidate, _entered_at| {
                serde_json::to_value(candidate)
            })
    }
}

impl<R, P> EffectAdapter<R, P> for EnvelopeWriter<R>
where
    R: Send + Sync,
    P: Sync,
{
    /// A writer declares no effect, so every effect named to it is an
    /// [`EffectError`]: a table naming an effect nothing implements must not
    /// look as though it ran.
    async fn apply(
        &mut self,
        effect: &str,
        record_id: &str,
        _record: &mut R,
        _entering: &str,
        _params: &P,
        _now: u64,
    ) -> Result<(), EffectError> {
        Err(EffectError::Failed {
            effect: effect.to_string(),
            record: record_id.to_string(),
            cause: "the adapter declares no such effect".to_string(),
        })
    }

    /// Write the `record_type` envelope `record` produces. The params are
    /// not read.
    ///
    /// The envelope has the ID `<record id>::<type>`, the record's own ID in
    /// `dependsOn`, and a `producedAt` that is `now` or, when `now` has not
    /// passed the last envelope written, one past that. Its `record` is the
    /// payload of the record as it stands and of `now`, the time the record
    /// entered the state.
    ///
    /// A record type this writer was given no payload for is an
    /// [`EffectError`]: a definition producing a type nothing writes must
    /// not look as though it was written. So is a payload that cannot be
    /// built; nothing is written for it.
    async fn produce(
        &mut self,
        record_type: &str,
        record_id: &str,
        record: &R,
        _params: &P,
        now: u64,
    ) -> Result<String, EffectError> {
        let not_produced = |cause: String| EffectError::NotProduced {
            record_type: record_type.to_string(),
            record: record_id.to_string(),
            cause,
        };

        let Some((_, payload)) = self.payloads.iter().find(|(name, _)| name == record_type) else {
            return Err(not_produced(
                "the adapter writes no such record type".to_string(),
            ));
        };
        let payload = payload(record, now).map_err(|error| not_produced(error.to_string()))?;

        let id = format!("{record_id}::{record_type}");
        self.produced_at = now.max(self.produced_at.saturating_add(1));
        self.written.push(Envelope {
            id: id.clone(),
            envelope_type: record_type.to_string(),
            schema_version: SCHEMA_VERSION,
            produced_by: self.loom_id.clone(),
            produced_at: self.produced_at,
            depends_on: vec![record_id.to_string()],
            record: payload,
        });
        Ok(id)
    }
}
