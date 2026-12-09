//! Domain definitions — each is a record type and its transition table.
//!
//! The definitions here are the built-in ones: [`start_on`] starts one by
//! name, on the one generic host in [`crate::weave`]. A definition written
//! elsewhere is started the same way, by handing its parts to
//! [`crate::weave::start`]; nothing in the host or the engine knows these
//! names.
//!
//! A definition need not be written in Rust at all. [`start_on`] given the
//! path of a definition's JSON document starts that loom, and its record is
//! then no Rust type: it is the JSON that arrived, a `serde_json::Value`
//! whose `state` field is its state. Nothing checks such a record's shape.
//! A guard that reads a field the record does not have does not pass, and a
//! record's fields are whatever its sender wrote.

use std::io;
use std::path::Path;
use std::time::Duration;

use loom_core::Stateful;
use loom_engine::MemoryStore;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::net::{TcpListener, ToSocketAddrs};

use crate::journal::Journal;
use crate::weave::{self, HostConfig, RunningLoom};
use loom_engine::construct::{Binding, LoomParts};
use loom_engine::define::Definition;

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
/// Its records are JSON: a work item, a work-result, an admission and a
/// rejection are each held as a record of their own, and no one Rust type
/// is all four.
///
/// # Errors
///
/// An [`io::Error`] giving each reason the definition is not a loom.
pub fn dev_parts() -> io::Result<LoomParts<Value>> {
    dev_parts_with(dev::LEASE)
}

/// The dev loom's parts, as [`dev_parts`] gives them, with a lease of
/// `lease`: for a weave whose work is quicker, or slower, than
/// [`dev::LEASE`].
///
/// # Errors
///
/// As [`dev_parts`].
pub fn dev_parts_with(lease: Duration) -> io::Result<LoomParts<Value>> {
    dev::definition(lease)
        .parts()
        .map_err(|errors| weave::refused(&errors))
}

/// The runner loom's parts: its definition, giving the work `patience`
/// ([`runner::PATIENCE`] for the built-in loom).
///
/// It consumes the dev loom's `lease` envelopes and produces a `work-result`
/// for each result of the work command that finished. Its records are JSON. The parts declare no effect: the host
/// that is given a command for [`runner::WORK`] declares it, and a host
/// that is given none does not start this loom.
///
/// # Errors
///
/// An [`io::Error`] giving each reason the definition is not a loom.
pub fn runner_parts(patience: Duration) -> io::Result<LoomParts<Value>> {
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
fn start_with_store<R>(
    listener: TcpListener,
    parts: LoomParts<R>,
    journal: Option<&Path>,
    bindings: &[Binding],
    config: HostConfig,
) -> io::Result<RunningLoom>
where
    R: Stateful + Clone + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    match journal {
        Some(path) => weave::start(listener, parts, Journal::open(path)?, bindings, config),
        None => weave::start(listener, parts, MemoryStore::new(), bindings, config),
    }
}

/// The definition written in the JSON document at `path`.
///
/// # Errors
///
/// An [`io::Error`] that names the file: it could not be read, or it is not
/// a definition's document.
pub fn read_definition(path: &Path) -> io::Result<Definition> {
    let named = |error: &dyn std::fmt::Display| {
        io::Error::other(format!("definition {}: {error}", path.display()))
    };
    let json = std::fs::read_to_string(path).map_err(|error| named(&error))?;
    Definition::from_json(&json).map_err(|error| named(&error))
}

/// The parts of a definition that has no Rust type for its record: the
/// record is the JSON that arrived.
///
/// # Errors
///
/// An [`io::Error`] giving each reason the definition is not a loom.
pub fn parts_of(definition: Definition) -> io::Result<LoomParts<Value>> {
    definition.parts().map_err(|errors| weave::refused(&errors))
}

/// Start the definition `name` names on `listener`, which is already bound,
/// placing what arrives as `bindings` say and polling every upstream they
/// name.
///
/// `name` is one of [`BUILT_IN`], or the path of a definition's JSON
/// document, which is read and served with JSON records ([`parts_of`]). A
/// built-in name is tried first.
///
/// With a `journal` the loom keeps its records in that file and carries on
/// from it when it starts again ([`Journal`]); with none it keeps them in
/// memory.
///
/// A definition read from a file has its `leaves/` folder beside the file:
/// that is where the host looks for an effect's command when the host
/// document names none and the run carries none (decision 0017). A
/// built-in one has it where `config` says.
///
/// # Errors
///
/// An [`io::Error`] when `name` is neither one of [`BUILT_IN`] nor a
/// definition's document that can be read, when the journal cannot be
/// opened, and as [`weave::start`].
pub fn start_on(
    name: &str,
    listener: TcpListener,
    journal: Option<&Path>,
    bindings: &[Binding],
    mut config: HostConfig,
) -> io::Result<RunningLoom> {
    match name {
        "dev" => start_with_store(listener, dev_parts()?, journal, bindings, config),
        "ci" => start_with_store(listener, ci_parts()?, journal, bindings, config),
        "runner" => {
            let parts = runner_parts(runner::PATIENCE)?;
            start_with_store(listener, parts, journal, bindings, config)
        }
        path => {
            let definition = read_definition(Path::new(path)).map_err(|error| {
                io::Error::other(format!(
                    "no built-in loom is called {path:?}: there are {BUILT_IN:?}. As a file: {error}"
                ))
            })?;
            config.folder = Path::new(path).parent().map(Path::to_path_buf);
            start_with_store(listener, parts_of(definition)?, journal, bindings, config)
        }
    }
}

/// Bind `address` and start the definition `name` names on it, as
/// [`start_on`] does; port 0 picks a free port.
///
/// # Errors
///
/// As [`start_on`], and when the address cannot be bound.
pub async fn start_at(
    name: &str,
    address: impl ToSocketAddrs,
    journal: Option<&Path>,
    bindings: &[Binding],
    config: HostConfig,
) -> io::Result<RunningLoom> {
    start_on(
        name,
        TcpListener::bind(address).await?,
        journal,
        bindings,
        config,
    )
}
