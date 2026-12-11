//! The `loom` binary: read what the host is told, start one loom, and serve
//! it.
//!
//! The binary holds no domain knowledge. What it is told is a host document
//! ([`loom_server::host`]): `--host <file>` reads one, and every other flag
//! says one thing a document says, so the flags build a document too, and a
//! flag given beside a file stands over the file. Nothing is polled, so
//! `--upstream` and `--poll-ms` are gone.
//!
//! A definition alone is enough to start a loom: `loom <definition.json>`.
//! Each effect's command is then the `sh` its run carries or the file
//! `leaves/<effect>` beside the definition, and a posted record is placed
//! at the definition's start (`LOOM-start`).
//!
//! From there [`loom_server::host`] reads the definition from the file the
//! document names, and the host in [`loom_server::weave`] owns the listener, the router, the
//! manifest this process serves at `/.well-known/loom.json`, and every call
//! to the loom's `step`.
//!
//! `loom check <draft>` serves nothing: it prints every fault the host
//! would refuse the draft for (decision 0026, point 2). `loom check --host
//! <threading>` checks the draft a threading names, and each command the
//! host would not find. `loom graph <draft>` serves nothing either: it
//! prints the draft as Mermaid.

use std::error::Error;
use std::future::Future;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use loom_engine::Verb;
use loom_engine::define::{Definition, write_duration};
use loom_engine::graph;
use loom_server::command;
use loom_server::host::{self, HostDocument, WrittenLeaf};
use tokio::signal::unix::{SignalKind, signal};

/// The command line.
#[derive(Debug, Parser)]
#[command(
    name = "loom",
    about = "Serve one loom's HTTP surface, or check or draw a draft",
    args_conflicts_with_subcommands = true
)]
struct Cli {
    /// What to do in place of serving a loom.
    #[command(subcommand)]
    tool: Option<Tool>,

    /// A host document: one JSON file that says everything the flags below
    /// say, and what no flag says: each leaf's time limit. A flag given too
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
            data: self.data.clone(),
            leaves: self
                .run
                .iter()
                .map(|(effect, command)| {
                    let leaf = WrittenLeaf {
                        command: Some(command.clone()),
                        limit: None,
                    };
                    (effect.clone(), leaf)
                })
                .collect(),
            token: None,
            adapters: Vec::new(),
            log_keep: None,
            folder: None,
        }
    }
}

/// What `loom` does in place of serving a loom: each reads a file and
/// prints, and touches no clock and no network (decision 0026, point 4).
#[derive(Debug, Subcommand)]
enum Tool {
    /// Print every fault the host would refuse a draft for at its start,
    /// one a line, as `<file>:<line>:<column>: <message>`. Exits 0 when
    /// there is none, 1 when there is any, and 2 when the draft cannot be
    /// read. Given a threading in place of a draft, it checks the draft
    /// the threading names, and says each command the host would not find.
    Check {
        /// The draft's file, or `-` to read the draft from stdin.
        #[arg(value_name = "DRAFT", required_unless_present = "host")]
        draft: Option<String>,

        /// A threading: check the draft it names, and that each command
        /// is found.
        #[arg(long = "host", value_name = "FILE", conflicts_with = "draft")]
        host: Option<PathBuf>,
    },
    /// Print a draft as Mermaid's stateDiagram-v2 and exit 0. A draft with
    /// faults is not drawn: its faults are printed on stderr and it exits
    /// 1; one that cannot be read exits 2.
    Graph {
        /// The draft's file, or `-` to read the draft from stdin.
        #[arg(value_name = "DRAFT")]
        draft: String,
    },
}

/// Parse the CLI, then run the tool it names, or else the server. Nothing
/// else lives here, so [`check`] and [`run`] are the whole binary and can
/// be called in-process by a test.
fn main() -> ExitCode {
    let mut cli = Cli::parse();
    match cli.tool.take() {
        Some(Tool::Check { draft, host }) => {
            let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
            ExitCode::from(match (draft, host) {
                (_, Some(threading)) => check_threading(&threading, &mut out, &mut err),
                (draft, None) => check(
                    &draft.unwrap_or_default(),
                    std::io::stdin(),
                    &mut out,
                    &mut err,
                ),
            })
        }
        Some(Tool::Graph { draft }) => draw(&draft),
        None => match run(cli, |_| told_to_stop()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("loom: {error}");
                ExitCode::FAILURE
            }
        },
    }
}

/// `loom check <draft>`: read the draft, from `stdin` when it is `-`, and
/// print each fault [`loom_engine::check::check`] finds to `out`, the file
/// first. The status is 0 with no fault and 1 with any; a draft that
/// cannot be read is 2, with the reason on `err`: "has faults" and "could
/// not be checked" are not the same answer.
fn check(draft: &str, stdin: impl Read, out: &mut impl Write, err: &mut impl Write) -> u8 {
    let text = if draft == "-" {
        std::io::read_to_string(stdin)
    } else {
        std::fs::read_to_string(draft)
    };
    let text = match text {
        Ok(text) => text,
        Err(error) => {
            // Nowhere is left to say that stderr could not be written.
            let _ = writeln!(err, "loom: {draft}: {error}");
            return 2;
        }
    };
    let faults = loom_engine::check::check(&text);
    for fault in &faults {
        // A reader that has gone, as `head` goes, is not a fault of the draft.
        let _ = writeln!(out, "{draft}:{fault}");
    }
    u8::from(!faults.is_empty())
}

/// `loom check --host <threading>`: check the draft the threading names,
/// as [`check`] does, then each command the host's start would refuse it
/// for ([`command::unfound`]), each said at its state's command key. A
/// threading that does not parse, or names no draft, is a fault of the
/// threading's own file. A threading or a draft that cannot be read is
/// 2, as in [`check`].
fn check_threading(threading: &Path, out: &mut impl Write, err: &mut impl Write) -> u8 {
    let read = |path: &Path, err: &mut dyn Write| {
        std::fs::read_to_string(path).map_err(|error| {
            // Nowhere is left to say that stderr could not be written.
            let _ = writeln!(err, "loom: {}: {error}", path.display());
            2
        })
    };
    let said = threading.display();
    let document = match read(threading, err) {
        Ok(text) => HostDocument::from_json(&text),
        Err(status) => return status,
    };
    let loom = match document {
        Ok(HostDocument {
            loom: Some(loom),
            leaves,
            ..
        }) => (loom, leaves),
        Ok(_) => {
            let _ = writeln!(
                out,
                "{said}:1:1: the threading names no draft: say which with \"loom\""
            );
            return 1;
        }
        Err(error) => {
            let _ = writeln!(out, "{said}:{}", loom_engine::check::unread(&error));
            return 1;
        }
    };
    let (draft, leaves) = loom;
    let text = match read(Path::new(&draft), err) {
        Ok(text) => text,
        Err(status) => return status,
    };
    let mut faults = loom_engine::check::check(&text);
    // A draft that does not build says only why: the host stops there too.
    let parts = Definition::from_json(&text)
        .ok()
        .and_then(|definition| definition.parts::<serde_json::Value, ()>("draft").ok());
    if let Some(parts) = parts {
        let commands = parts.commands;
        let leaves = leaves
            .into_iter()
            .map(|(name, leaf)| (name, leaf.leaf()))
            .collect();
        let folder = Path::new(&draft).parent().unwrap_or(Path::new(""));
        faults.extend(
            command::unfound(&leaves, &commands, folder)
                .into_iter()
                .map(|missing| {
                    let key = match missing.verb {
                        Verb::Run => "run",
                        Verb::Take => "take",
                        Verb::Query => "query",
                    };
                    loom_engine::check::at(
                        &text,
                        &["state", &missing.state, key],
                        missing.to_string(),
                    )
                }),
        );
    }
    for fault in &faults {
        // A reader that has gone, as `head` goes, is not a fault of the draft.
        let _ = writeln!(out, "{draft}:{fault}");
    }
    u8::from(!faults.is_empty())
}

/// `loom graph <draft>`: print the draft as Mermaid and exit 0. A draft
/// with faults, or that is not one, prints each fault on stderr after the
/// draft's name and exits 1; one that cannot be read exits 2, for "has
/// faults" and "could not be read" are not the same answer.
fn draw(draft: &str) -> ExitCode {
    let (name, text) = if draft == "-" {
        let mut text = String::new();
        let read = std::io::stdin().read_to_string(&mut text);
        ("<stdin>", read.map(|_| text))
    } else {
        (draft, std::fs::read_to_string(draft))
    };
    let text = match text {
        Ok(text) => text,
        Err(error) => {
            eprintln!("loom: {name}: {error}");
            return ExitCode::from(2);
        }
    };
    let faults = match Definition::from_json(&text).map(|definition| graph::mermaid(&definition)) {
        Ok(Ok(drawing)) => {
            print!("{drawing}");
            return ExitCode::SUCCESS;
        }
        Ok(Err(faults)) => faults.iter().map(ToString::to_string).collect(),
        Err(error) => vec![error.to_string()],
    };
    for fault in faults {
        eprintln!("{name}: {fault}");
    }
    ExitCode::FAILURE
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

    // Port 0 lets the OS pick one; the manifest then carries the port actually
    // bound, so the endpoint it advertises is true (`LOOM-http-manifest`).
    let loom = host.start().await?;

    let leaves = loom.leaves();
    for name in leaves.names() {
        if let Some(leaf) = leaves.of(name) {
            let limit = write_duration(leaf.limit);
            let command = leaf.command.as_deref().unwrap_or_default();
            println!("leaf {name} runs, for {limit} at most: {command}");
        }
    }

    let manifest = loom.manifest();
    println!("bound to {}", loom.bound());
    println!("{} listening on {}", manifest.name, loom.base_url());

    let outcome = until(loom.base_url().to_string()).await;
    loom.shutdown().await;
    Ok(outcome)
}

#[cfg(test)]
#[path = "main/tests.rs"]
mod tests;
