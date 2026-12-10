//! The `loom` binary: read what the host is told, start one loom, and serve
//! it.
//!
//! The binary holds no domain knowledge. What it is told is a host document
//! ([`loom_server::host`]): `--host <file>` reads one, and every other flag
//! says one thing a document says, so the flags build a document too, and a
//! flag given beside a file stands over the file. No flag binds a source to
//! an entry state (`LOOM-entry`): what is posted, each upstream and what a
//! leaf gives as its result are bound in a host document only, so `--upstream` is gone.
//! The downstreams to notify are said there too.
//!
//! A definition alone is enough to start a loom: `loom <definition.json>`.
//! Each effect's command is then the `sh` its run carries or the file
//! `leaves/<effect>` beside the definition, and a posted record enters the
//! definition's entry state when it names one; with several, a host
//! document says which.
//!
//! From there [`loom_server::host`] reads the definition from the file the
//! document names, and the host in [`loom_server::weave`] owns the listener, the router, the
//! manifest this process serves at `/.well-known/loom.json`, and every call
//! to the loom's `step`.

use std::error::Error;
use std::future::Future;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use loom_engine::construct::{bound_upstreams, register_upstreams};
use loom_engine::define::write_duration;
use loom_server::command;
use loom_server::host::{self, HostDocument, WrittenLeaf};
use loom_server::weave::Poll;
use tokio::signal::unix::{SignalKind, signal};

/// The command line.
#[derive(Debug, Parser)]
#[command(name = "loom", about = "Serve one loom's HTTP surface")]
struct Cli {
    /// A host document: one JSON file that says everything the flags below
    /// say, and what no flag says: the entry state of each record type that
    /// is posted, polled from each upstream or given by a leaf, and each
    /// leaf's time limit, and the downstreams to notify. A flag given too
    /// stands over it.
    #[arg(long = "host", value_name = "FILE")]
    host: Option<PathBuf>,

    /// Port to serve on. 3000 when neither this nor the host document says.
    #[arg(short = 'p', long = "port", value_name = "PORT")]
    port: Option<u16>,

    /// The address to listen on; the unspecified address is every interface.
    /// 127.0.0.1, loopback, when neither this nor the host document says.
    #[arg(long = "listen", value_name = "ADDRESS")]
    listen: Option<String>,

    /// The loom's name, which its manifest carries, e.g. dev-loom. The
    /// definition's file name without `.json` when it is not given.
    #[arg(long = "name", value_name = "NAME")]
    name: Option<String>,

    /// The definition to serve: the path of a definition's JSON document, as
    /// `examples/definitions/dev.json`.
    #[arg(long = "loom", value_name = "DEFINITION")]
    loom: Option<String>,

    /// The definition to serve, as `--loom` gives it: `loom looms/club.json`.
    #[arg(value_name = "DEFINITION", conflicts_with = "loom")]
    definition: Option<String>,

    /// Milliseconds between two polls of each upstream. It paces nothing
    /// else: a posted record, and a record whose time has come, moves then.
    /// 1000 when neither this nor the host document says. A host document
    /// may say `"off"`.
    #[arg(long = "poll-ms", value_name = "MS")]
    poll_ms: Option<u64>,

    /// File to keep the loom's records in, so a restart loses none. Without
    /// it they are kept in memory.
    #[arg(long = "data", value_name = "FILE")]
    data: Option<PathBuf>,

    /// A command that carries out one of the loom's effects, as
    /// `<effect>=<command>`. The command is run with `sh -c`, is handed the
    /// effect's envelope as JSON on stdin, and prints one JSON object.
    /// Repeatable. Its time limit, and the entry states of what it gives,
    /// are the host document's for that effect.
    #[arg(long = "run", value_name = "EFFECT=COMMAND", value_parser = command::parse)]
    run: Vec<(String, String)>,
}

impl Cli {
    /// What the flags say, as the host document they spell: a flag that was
    /// not given says nothing.
    fn document(&self) -> HostDocument {
        HostDocument {
            loom: self.loom.clone().or_else(|| self.definition.clone()),
            port: self.port,
            listen: self.listen.clone(),
            posted: None,
            upstreams: None,
            notify: None,
            data: self.data.clone(),
            poll: self
                .poll_ms
                .map(|ms| Poll::Every(Duration::from_millis(ms))),
            leaves: self
                .run
                .iter()
                .map(|(effect, command)| {
                    let leaf = WrittenLeaf {
                        command: Some(command.clone()),
                        limit: None,
                        results: None,
                    };
                    (effect.clone(), leaf)
                })
                .collect(),
            folder: None,
        }
    }
}

/// Parse the CLI, then run the server. Nothing else lives here, so [`run`] is
/// the whole binary and can be called in-process by a test.
fn main() -> ExitCode {
    match run(Cli::parse(), |_| told_to_stop()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("loom: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Resolves when the process is told to stop: an interrupt, as Ctrl-C
/// sends, or a request to terminate.
///
/// A command the host runs is in a process group of its own, so neither
/// signal reaches it by itself. The host stops when this resolves, and a
/// host that stops kills what it was running.
async fn told_to_stop() {
    let terminated = async {
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => {
                terminate.recv().await;
            }
            // With no way to hear it, only the interrupt stops the host.
            Err(_) => std::future::pending().await,
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        () = terminated => {}
    }
}

/// Start the loom the host document names, as the document says: the
/// document is the file `--host` gives, with what the other flags say laid
/// over it, or the flags alone. Then serve until the future `until` makes
/// resolves, stop the loom, and return what the future resolved to.
///
/// The loom starts its own listener and router, so `run` binds nothing: it
/// starts the loom, prints where it serves, hands `until` the loom's base
/// URL, and waits. `main` passes a future that resolves when the process is
/// told to stop. A test passes one that is ready, or one that talks to the
/// loom at the URL it was handed: `run` starts the loom and returns without
/// starting a process or guessing a port.
#[tokio::main]
async fn run<F: Future>(
    cli: Cli,
    until: impl FnOnce(String) -> F,
) -> Result<F::Output, Box<dyn Error + Send + Sync>> {
    let flags = cli.document();
    let document = match &cli.host {
        Some(file) => flags.over(host::read(file)?),
        None => flags,
    };
    let mut host = host::settle(document)?;
    host.name.clone_from(&cli.name);
    println!("loom: {}", host.loom);

    for endpoint in register_upstreams(&bound_upstreams(&host.bindings))? {
        println!("polling upstream {endpoint}");
    }
    for binding in host.bindings.iter().chain(&host.leaves.bindings()) {
        println!(
            "{}: {:?} records enter at {:?}",
            binding.source, binding.record_type, binding.state
        );
    }
    for downstream in &host.notify {
        println!("notifying downstream {downstream}");
    }
    match host.poll {
        Poll::Every(period) => println!("polling every {}", write_duration(period)),
        Poll::Off => println!("polling only when notified"),
    }

    // Port 0 lets the OS pick one; the manifest then carries the port actually
    // bound, so the endpoint it advertises is true (`LOOM-http-manifest`).
    let loom = host.start().await?;

    let leaves = loom.leaves();
    for effect in leaves.effects() {
        if let Some(leaf) = leaves.of(effect) {
            let limit = write_duration(leaf.limit);
            let command = leaf.command.as_deref().unwrap_or_default();
            println!("effect {effect} runs, for {limit} at most: {command}");
        }
    }

    let manifest = loom.manifest();
    println!("bound to {}", loom.bound());
    println!("{} listening on {}", manifest.name, loom.base_url());
    println!(
        "manifest: {name} consumes {consumes:?}, produces {produces:?}, gate {gate:?}",
        name = manifest.name,
        consumes = manifest.consumes,
        produces = manifest.produces,
        gate = manifest.gate,
    );

    let outcome = until(loom.base_url().to_string()).await;
    loom.shutdown().await;
    Ok(outcome)
}

#[cfg(test)]
#[path = "main/tests.rs"]
mod tests;
