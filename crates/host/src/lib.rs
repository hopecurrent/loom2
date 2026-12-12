//! stoe-host — the host, written once, and what every host is told and
//! says, whichever place it runs in.
//!
//! The host decides; a place carries out (decision 0035). The host has no
//! input or output and no clock, so it builds for WebAssembly: it is handed
//! a request, a timer that fired or how a command ended, with the time, and
//! says the reply, the commands to start, the events to deliver, the lines
//! to log and when to wake it. A place is an adapter: it listens, keeps,
//! runs, delivers and wakes. The laptop's is `stoe-server`'s `stoe`, the
//! Cloudflare one `stoe-worker`'s `host`; `design/hosts.md` says how a third
//! is added. What a host decides is written here and nowhere else, and every
//! place passes the one contract in `tests/support/contract.rs`.
//!
//! - [`host`]: the host: handed a request, a time to wake or how a command
//!   ended, with the time, it calls `step` and says what to carry out.
//! - [`threading`]: the threading as it is read, the leaves, the token and
//!   the adapters.
//! - [`request`]: what a request asks, and the status of each request
//!   refused, read once for every host (decision 0035, point 4).
//! - [`serve`]: what a host replies over HTTP, decided with no HTTP in it.
//! - [`keep`]: what a host asks of its store beyond `step`: the ID a
//!   post's key was held under, and a step with its key as one write.
//! - [`event`]: the six events a host says, as CloudEvents, and what both
//!   hosts do alike in saying them: the events a step makes
//!   ([`Event::stepped`](event::Event::stepped)), the event a command's
//!   ending is said as ([`Event::ending`](event::Event::ending)), the line
//!   a record let go is written as ([`gone_line`](event::gone_line)) and an
//!   adapter's name ([`label`](event::label)).

pub mod event;
pub mod host;
pub mod keep;
pub mod request;
pub mod serve;
pub mod threading;

pub use keep::Keep;
pub use serve::{AsItStands, Reply, Served, SubmitError};
