//! loom-server — a host, the HTTP adapter, and domain definitions.
//!
//! Depends on `loom-core` for types and `walk()`, and on `loom-engine` for
//! a loom built from a definition and its one call, `step`. Adds the IO
//! layer: the host that keeps a loom's store, polls its upstreams and calls
//! `step` (`LOOM-host`), the axum HTTP adapter (manifest, poll, submit), the
//! command that carries out an effect, the host document that tells a host
//! everything it needs as data, and the loom domain definitions (dev, ci,
//! runner).
//!
//! `construct`, `define` and `failure` are the engine's, named here as they
//! were before the engine was its own crate.

pub mod command;
pub mod domains;
pub mod effects;
pub mod host;
pub mod http;
pub mod journal;
pub mod store;
pub mod upstream;
pub mod weave;
pub mod wiring;

pub use loom_engine::{construct, define, failure};
