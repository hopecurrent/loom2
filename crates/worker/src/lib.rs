//! stoe-worker — a host for a sto on Cloudflare: one Durable Object.
//!
//! A sto on a Worker is one Durable Object (decision 0002). Its fetch
//! handler is the sto's HTTP surface, its SQLite storage is the store, and
//! its alarm is what calls `step` when a record's wake time comes. The sto itself is the engine's, unchanged: this
//! crate is a host (decisions 0012 and 0013), and holds no sto logic. What
//! it is told and says (the threading, the replies, the events) is
//! `stoe-host`'s, as it is for the laptop's host.
//!
//! - [`host`]: the Worker's side of the host: what its variables say, and
//!   what the host of `stoe-host`, which it runs, says turned into a
//!   Worker's: a container to tell, an address to post to, an alarm.
//! - [`http`]: a request read and a response to send.
//! - [`store`]: the engine's store over SQLite, behind [`sql`], the one
//!   call it asks of a database.
//! - [`leaf`]: an effect carried out in a container that exists only while
//!   the work runs, with the container left to whoever has one.
//! - [`git`]: what such a container may ask of the git host.
//! - [`out`]: the other ways out of such a container, the ones the
//!   deployment names.
//! - `object`: the Durable Object and the Worker's fetch handler, which
//!   hand the Worker's request, storage, alarm and clock to the
//!   modules above. It is the only part built for WebAssembly alone, and
//!   the only part no native test reaches.

pub mod git;
pub mod host;
pub mod http;
pub mod leaf;
pub mod out;
pub mod sql;
pub mod store;

#[cfg(target_arch = "wasm32")]
mod object;
