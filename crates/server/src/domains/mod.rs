//! Domain definitions — each is a record type and its transition table.
//!
//! The definitions here are the built-in ones: [`start_on`] starts one by
//! name, on the one generic host in [`crate::weave`]. A definition written
//! elsewhere is started the same way, by handing its parts to
//! [`crate::weave::start`]; nothing in the host or the engine knows these
//! names.

use std::io;
use std::path::Path;
use std::time::Duration;

use loom_core::Stateful;
use loom_engine::MemoryStore;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::net::{TcpListener, ToSocketAddrs};

use crate::construct::LoomParts;
use crate::journal::Journal;
use crate::weave::{self, HostConfig, RunningLoom};

pub mod ci;
pub mod dev;
pub mod runner;

/// The names of the built-in definitions.
pub const BUILT_IN: [&str; 3] = ["dev", "ci", "runner"];

/// The dev loom's parts: its definition with a lease of [`dev::LEASE`].
///
/// It consumes `work-item` envelopes, and produces a `lease` envelope for
/// each claim and a `candidate` envelope for work that passes its gate. How
/// long a lease lasts is the definition's to say, not the host's.
///
/// # Errors
///
/// An [`io::Error`] giving each reason the definition is not a loom.
pub fn dev_parts() -> io::Result<LoomParts<dev::WorkItem>> {
    dev_parts_with(dev::LEASE)
}

/// The dev loom's parts, as [`dev_parts`] gives them, with a lease of
/// `lease`: for a weave whose work is quicker, or slower, than
/// [`dev::LEASE`].
///
/// # Errors
///
/// As [`dev_parts`].
pub fn dev_parts_with(lease: Duration) -> io::Result<LoomParts<dev::WorkItem>> {
    dev::definition(lease)
        .parts()
        .map_err(|errors| weave::refused(&errors))
}

/// The runner loom's parts: its definition, giving the work `patience`
/// ([`runner::PATIENCE`] for the built-in loom).
///
/// It consumes the dev loom's `lease` envelopes and produces a `work-result`
/// for each lease whose work finished. The parts declare no effect: the host
/// that is given a command for [`runner::WORK`] declares it, and a host
/// that is given none does not start this loom.
///
/// # Errors
///
/// An [`io::Error`] giving each reason the definition is not a loom.
pub fn runner_parts(patience: Duration) -> io::Result<LoomParts<runner::LeasedWork>> {
    runner::definition(patience)
        .parts()
        .map_err(|errors| weave::refused(&errors))
}

/// The ci loom's parts: its definition.
///
/// It consumes `candidate` envelopes and produces an `admission` envelope
/// for a green candidate or a `rejection` envelope for a failed one, each
/// carrying the candidate as it stands. The merge, type and lint checks of a
/// candidate are whatever the candidate carries; real results are plan item
/// 15.12.
///
/// # Errors
///
/// An [`io::Error`] giving each reason the definition is not a loom.
pub fn ci_parts() -> io::Result<LoomParts<ci::Candidate>> {
    ci::definition()
        .parts()
        .map_err(|errors| weave::refused(&errors))
}

/// Start the loom `parts` make, keeping its records in the file at `journal`
/// or, with none, in memory.
fn kept<R>(
    listener: TcpListener,
    parts: LoomParts<R>,
    journal: Option<&Path>,
    upstreams: &[String],
    config: HostConfig,
) -> io::Result<RunningLoom>
where
    R: Stateful + Clone + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    match journal {
        Some(path) => weave::start(listener, parts, Journal::open(path)?, upstreams, config),
        None => weave::start(listener, parts, MemoryStore::new(), upstreams, config),
    }
}

/// Start the built-in definition called `name` on `listener`, which is
/// already bound, polling every loom in `upstreams`.
///
/// With a `journal` the loom keeps its records in that file and carries on
/// from it when it starts again ([`Journal`]); with none it keeps them in
/// memory.
///
/// # Errors
///
/// An [`io::Error`] when `name` is not one of [`BUILT_IN`], when the journal
/// cannot be opened, and as [`weave::start`].
pub fn start_on(
    name: &str,
    listener: TcpListener,
    journal: Option<&Path>,
    upstreams: &[String],
    config: HostConfig,
) -> io::Result<RunningLoom> {
    match name {
        "dev" => kept(listener, dev_parts()?, journal, upstreams, config),
        "ci" => kept(listener, ci_parts()?, journal, upstreams, config),
        "runner" => {
            let parts = runner_parts(runner::PATIENCE)?;
            kept(listener, parts, journal, upstreams, config)
        }
        other => Err(io::Error::other(format!(
            "no built-in loom is called {other:?}: there are {BUILT_IN:?}"
        ))),
    }
}

/// Bind `address` and start the built-in definition called `name` on it, as
/// [`start_on`] does; port 0 picks a free port.
///
/// # Errors
///
/// As [`start_on`], and when the address cannot be bound.
pub async fn start_at(
    name: &str,
    address: impl ToSocketAddrs,
    journal: Option<&Path>,
    upstreams: &[String],
    config: HostConfig,
) -> io::Result<RunningLoom> {
    start_on(
        name,
        TcpListener::bind(address).await?,
        journal,
        upstreams,
        config,
    )
}
