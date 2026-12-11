//! stoe-server — a host and the HTTP adapter.
//!
//! Depends on `stoe-core` for its types, and on `stoe-engine` for a sto
//! built from a weave and its one call, `step`. Adds the IO layer: the
//! host that keeps a sto's store and calls `step`
//! (`STOE-host`), the axum HTTP adapter (manifest, poll, submit), the
//! command that carries out an effect, and the threading that tells a
//! host everything it needs as data. It knows no weave by name: a sto
//! is always started from a weave's file.

pub mod check;
pub mod command;
pub mod events;
pub mod graph;
pub mod http;
pub mod journal;
pub mod sto;
pub mod threading;
