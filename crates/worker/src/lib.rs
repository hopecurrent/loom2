//! stol-worker — the place on Cloudflare: one Durable Object.
//!
//! A stol on a Worker is one Durable Object (decision 0002). The host is
//! `stol-host`'s, written once (decision 0035); this crate is the adapter
//! that carries out what it says, and decides nothing. It listens with the
//! object's fetch handler, keeps in the object's SQLite, runs each command
//! in a container, delivers each event as a post to an address, and wakes
//! with the object's alarm. A Worker has no shell, so a threading whose
//! adapter names a command stops its start (decision 0035, point 3).
//!
//! - [`host`]: the Worker's side of the host: what its variables say, and
//!   what the host of `stol-host`, which it runs, says turned into a
//!   Worker's: a container to tell, an address to post to, an alarm.
//! - [`http`]: `stol-host`'s request and response, named here again.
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
