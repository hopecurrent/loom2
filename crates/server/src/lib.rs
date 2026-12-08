//! loom-server — main loop, HTTP adapter, and domain definitions.
//!
//! Depends on `loom-core` for types and `walk()`. Adds the IO layer:
//! the poll-tick-apply loop, the axum HTTP adapter (manifest, poll, submit),
//! and loom domain definitions (dev, ci, etc.).

pub mod domains;
pub mod engine;
pub mod http;
pub mod weave;
pub mod wiring;
