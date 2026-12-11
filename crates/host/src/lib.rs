//! stoe-host — what every host is told and says, whichever host it is.
//!
//! It is not a host: a host keeps the store, has the clock and the network,
//! and calls the engine's `step`. This is what both hosts, the process and
//! the Worker, read alike, written once (decision 0034, point 3). Like the
//! engine it has no input or output inside, so it builds for WebAssembly.
//!
//! - [`threading`]: the threading as it is read, the leaves, the token and
//!   the adapters.

pub mod threading;
