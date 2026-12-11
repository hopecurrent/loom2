//! stoe-engine — a sto as one call, `step`, with no input or output inside.
//!
//! Depends on `stoe-core`, serde and nothing else, so it builds for
//! WebAssembly and runs unchanged in a process, in a Durable Object or in a
//! test. A host keeps the store, has the clock and the network, and calls
//! [`Engine::step`] (decisions 0012 and 0013).
//!
//! The engine is the sto and nothing else (decision 0034, point 1): what a
//! host is told, replies and says is `stoe-host`'s. What `step` itself
//! reads of it, the end of a stderr that is kept ([`step::kept_end`]), is
//! here.
//!
//! - [`define`] and [`construct`]: a sto's weave, and the checks that
//!   make it a [`Sto`](construct::Sto).
//! - [`graph`]: a weave drawn, as Mermaid (decision 0026).
//! - [`record`]: the strictly pure function that steps one record.
//! - [`store`]: what the engine asks of the place records are kept, and the
//!   store kept in memory.
//! - [`step`]: the engine, a validated weave and a store.
//! - [`failure`]: the kinds of failure a sto can meet.
//! - [`check`]: every fault the host would refuse a weave for, placed in
//!   its text.

pub mod check;
pub mod construct;
pub mod define;
pub mod failure;
pub mod graph;
pub mod record;
pub mod step;
pub mod store;

pub use construct::{Command, Line, Verb};
pub use record::{Arrival, Defined, Held, RecordStep, Started, Unreadable, Unwritable};
pub use record::{place, step_after, step_record};
pub use step::{Ended, Engine, Gone, Moved, Outcome, Reason, StepError, Stepped};
pub use store::{MemoryStore, Store};
