//! stol-engine — a stol as one call, `step`, with no input or output inside.
//!
//! Depends on `stol-core`, serde, serde_json and nothing else, so it builds for
//! WebAssembly and runs unchanged in a process, in a Durable Object or in a
//! test. A host keeps the store, has the clock and the network, and calls
//! [`Engine::step`] (decisions 0012 and 0013).
//!
//! The engine is the stol and nothing else (decision 0034, point 1): what a
//! host is told, replies and says is `stol-host`'s, and the tools over a
//! weave, `check` and `graph`, are `stol-tools`'. What `step` itself
//! reads of it, the end of a stderr that is kept ([`step::kept_end`]), is
//! here.
//!
//! - [`define`] and [`construct`]: a stol's weave, and the checks that
//!   make it a [`Stol`](construct::Stol).
//! - [`carry`]: what a weave says its events carry of a record.
//! - [`record`]: the strictly pure function that steps one record.
//! - [`store`]: what the engine asks of the place records are kept, and the
//!   store kept in memory.
//! - [`step`]: the engine, a validated weave and a store.
//! - [`failure`]: the kinds of failure a stol can meet.

pub mod carry;
pub mod construct;
pub mod define;
pub mod failure;
pub mod record;
pub mod step;
pub mod store;

pub use carry::{Carried, Carry, WayEvent};
pub use construct::{Command, Line, Verb};
pub use record::{Arrival, Defined, Held, RecordStep, Started, Unreadable, Unwritable};
pub use record::{place, step_after, step_record};
pub use step::{Ended, Engine, Gone, Moved, Outcome, Reason, Shown, StepError, Stepped};
pub use store::{MemoryStore, Store};
