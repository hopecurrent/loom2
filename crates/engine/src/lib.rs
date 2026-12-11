//! loom-engine — a loom as one call, `step`, with no input or output inside.
//!
//! Depends on `loom-core`, serde and nothing else, so it builds for
//! WebAssembly and runs unchanged in a process, in a Durable Object or in a
//! test. A host keeps the store, has the clock and the network, and calls
//! [`Engine::step`] (decisions 0012 and 0013).
//!
//! - [`define`] and [`construct`]: a loom's definition, and the checks that
//!   make it a [`Loom`](construct::Loom).
//! - [`graph`]: a draft drawn, as Mermaid (decision 0026).
//! - [`record`]: the strictly pure function that steps one record.
//! - [`store`]: what the engine asks of the place records are kept, and the
//!   store kept in memory.
//! - [`step`]: the engine, a validated definition and a store.
//! - [`serve`]: what a host replies over HTTP, decided with no HTTP in it.
//! - [`failure`]: the kinds of failure a loom can meet.
//! - [`host`]: what every host is told, whichever host it is.
//! - [`event`]: the six events a host says, as CloudEvents.
//! - [`check`]: every fault the host would refuse a draft for, placed in
//!   its text.

pub mod check;
pub mod construct;
pub mod define;
pub mod event;
pub mod failure;
pub mod graph;
pub mod host;
pub mod record;
pub mod serve;
pub mod step;
pub mod store;

pub use construct::{Command, Line, Verb};
pub use record::{Arrival, Defined, Held, RecordStep, Started, Unreadable, Unwritable};
pub use record::{place, step_after, step_record};
pub use serve::{AsItStands, Reply, Served, SubmitError};
pub use step::{Ended, Engine, Gone, Moved, Outcome, Reason, StepError, Stepped};
pub use store::{MemoryStore, Store};
