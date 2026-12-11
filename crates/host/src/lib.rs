//! stoe-host — what every host is told and says, whichever host it is.
//!
//! It is not a host: a host keeps the store, has the clock and the network,
//! and calls the engine's `step`. This is what both hosts, the process and
//! the Worker, read alike, written once (decision 0034, point 3). Like the
//! engine it has no input or output inside, so it builds for WebAssembly.
//!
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
pub mod keep;
pub mod request;
pub mod serve;
pub mod threading;

pub use keep::Keep;
pub use serve::{AsItStands, Reply, Served, SubmitError};
