//! loom-worker — a host for a loom on Cloudflare: one Durable Object.
//!
//! A loom on a Worker is one Durable Object (decision 0002). Its fetch
//! handler is the loom's HTTP surface, its SQLite storage is the store, and
//! its alarm is what calls `step` when a record's wake time comes or an
//! upstream is due a poll. The loom itself is the engine's, unchanged: this
//! crate is a host (decisions 0012 and 0013), and holds no loom logic.
//!
//! - [`host`]: the host, as plain Rust: what it is told, what it replies to a
//!   request, what it does when the alarm fires, and when it next needs
//!   the alarm.
//! - [`http`]: a request read and a response to send.
//! - [`store`]: the engine's store over SQLite, behind [`sql`], the one
//!   call it asks of a database.
//! - [`upstream`]: polling an upstream, with the fetch left to whoever has
//!   a network.
//! - [`leaf`]: an effect carried out in a container that exists only while
//!   the work runs, with the container left to whoever has one.
//! - [`git`]: what such a container may ask of the git host.
//! - `object`: the Durable Object and the Worker's fetch handler, which
//!   hand the Worker's request, storage, alarm, clock and `fetch` to the
//!   modules above. It is the only part built for WebAssembly alone, and
//!   the only part no native test reaches.

pub mod git;
pub mod host;
pub mod http;
pub mod leaf;
pub mod sql;
pub mod store;
pub mod upstream;

#[cfg(target_arch = "wasm32")]
mod object;
