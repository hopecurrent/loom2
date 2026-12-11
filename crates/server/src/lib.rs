//! stoe-server — the laptop's host and the `sto` binary.
//!
//! The host keeps a sto's store, has the clock and the network, and calls
//! the engine's `step` (`STOE-host`). What it is told and says is
//! `stoe-host`'s; the tools its commands call are `stoe-tools`'. It knows
//! no weave by name: a sto is always started from a weave's file.
//!
//! - [`sto`]: the host.
//! - [`threading`]: reads a threading and starts a sto.
//! - [`http`]: the HTTP surface (manifest, held records, submit).
//! - [`journal`]: the store that survives a restart.
//! - [`command`]: the commands that carry out effects.
//! - [`events`]: the events said to the threading's adapters.
//! - [`check`] and [`graph`]: the commands `sto check` and `sto graph`.
//!
//! `main.rs` reads the command line and calls one of these; `lsp.rs` and
//! `dash.rs`, `sto lsp` and `sto dash`, are modules of the binary.

pub mod check;
pub mod command;
pub mod events;
pub mod graph;
pub mod http;
pub mod journal;
pub mod sto;
pub mod threading;
