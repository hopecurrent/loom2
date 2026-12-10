//! loom-server — a host and the HTTP adapter.
//!
//! Depends on `loom-core` for its types, and on `loom-engine` for a loom
//! built from a definition and its one call, `step`. Adds the IO layer: the
//! host that keeps a loom's store, polls its upstreams and calls `step`
//! (`LOOM-host`), the axum HTTP adapter (manifest, poll, submit), the
//! command that carries out an effect, and the host document that tells a
//! host everything it needs as data. It knows no definition by name: a loom
//! is always started from a definition's file.

pub mod command;
pub mod host;
pub mod http;
pub mod journal;
pub mod upstream;
pub mod weave;
