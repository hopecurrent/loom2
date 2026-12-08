//! loom-server — main loop, HTTP adapter, and domain definitions.
//!
//! Depends on `loom-core` for types and `walk()`. Adds the IO layer:
//! the poll-tick-apply loop, the axum HTTP adapter (manifest, poll, submit),
//! loom domain definitions (dev, ci, etc.), and the failure vocabulary
//! policy branches on.

pub mod construct;
pub mod define;
pub mod domains;
pub mod effects;
pub mod engine;
pub mod failure;
pub mod http;
pub mod store;
pub mod upstream;
pub mod weave;
pub mod wiring;
