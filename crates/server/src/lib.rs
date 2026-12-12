//! stol-server — the laptop's place and the `stol` binary.
//!
//! The host is `stol-host`'s, written once; here is the adapter that
//! carries out what it says with tokio, on a laptop or in a container on
//! Fly.io (decision 0035, point 2). It listens, keeps, runs, delivers and
//! wakes, and decides nothing. The tools its commands call are
//! `stol-tools`'. It knows no weave by name: a stol is always started from a
//! weave's file.
//!
//! - [`stol`]: the adapter: the host behind one lock, and the task that
//!   wakes it.
//! - [`threading`]: reads a threading and starts a stol.
//! - [`http`]: listen: each request handed to the host, its reply sent.
//! - [`journal`]: keep: the store that survives a restart.
//! - [`command`]: run: a command found, run as a process or in a container,
//!   and how it ended.
//! - [`events`]: deliver: each event the host says, handed to the
//!   threading's adapters it names.
//! - [`check`] and [`graph`]: the commands `stol check` and `stol graph`.
//! - [`mod@test`]: the command `stol test`: a weave's cases, run in process.
//!
//! `main.rs` reads the command line and calls one of these; `lsp.rs` and
//! `dash.rs`, `stol lsp` and `stol dash`, are modules of the binary.

pub mod check;
pub mod command;
pub mod events;
pub mod graph;
pub mod http;
pub mod journal;
pub mod stol;
pub mod test;
pub mod threading;
