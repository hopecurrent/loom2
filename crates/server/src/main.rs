//! The `sto` binary: read what the host is told, start one loom, and serve
//! it.
//!
//! The binary holds no domain knowledge. What it is told is a threading
//! ([`stoe_server::host`]): `--host <file>` reads one, and every other flag
//! says one thing a document says, so the flags build a document too, and a
//! flag given beside a file stands over the file. Nothing is polled, so
//! `--upstream` and `--poll-ms` are gone.
//!
//! A weave alone is enough to start a loom: `sto <weave.json>`.
//! Each effect's command is then the `sh` its run carries or the file
//! `leaves/<effect>` beside the weave, and a posted record is placed
//! at the weave's start (`STOE-start`).
//!
//! From there [`stoe_server::host`] reads the weave from the file the
//! document names, and the host in [`stoe_server::loom`] owns the listener, the router, the
//! manifest this process serves at `/.well-known/stoe.json`, and every call
//! to the loom's `step`.
//!
//! `sto check <weave>` serves nothing: it prints every fault the host
//! would refuse the weave for (decision 0026, point 2), then each warning:
//! what the host starts but is likely a slip. `sto check --host
//! <threading>` checks the weave a threading names, and each command the
//! host would not find. `sto graph <weave>` serves nothing either: it
//! prints the weave as Mermaid, to be read by a person (item 24.17).

use std::error::Error;
use std::future::Future;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use stoe_engine::Verb;
use stoe_engine::check::Fault;
use stoe_engine::define::{Weave, write_duration};
use stoe_engine::graph::Drawing;
use stoe_server::command;
use stoe_server::host::{self, Threading, WrittenLeaf};
use tokio::signal::unix::{SignalKind, signal};

mod dash;
mod lsp;

/// The command line.
#[derive(Debug, Parser)]
#[command(
    name = "sto",
    about = "Serve one loom's HTTP surface, or check or draw a weave",
    args_conflicts_with_subcommands = true
)]
struct Cli {
    /// What to do in place of serving a loom.
    #[command(subcommand)]
    tool: Option<Tool>,

    /// A threading: one JSON file that says everything the flags below
    /// say, and what no flag says: each leaf's time limit. A flag given too
    /// stands over it.
    #[arg(long = "host", value_name = "FILE")]
    host: Option<PathBuf>,

    /// Port to serve on. 3000 when neither this nor the threading says.
    #[arg(short = 'p', long = "port", value_name = "PORT")]
    port: Option<u16>,

    /// The address to listen on; the unspecified address is every interface.
    /// 127.0.0.1, loopback, when neither this nor the threading says.
    #[arg(long = "listen", value_name = "ADDRESS")]
    listen: Option<String>,

    /// The loom's name, which its manifest carries, e.g. dev-loom. The
    /// weave's file name without `.sto.json` or `.json` when it is not
    /// given.
    #[arg(long = "name", value_name = "NAME")]
    name: Option<String>,

    /// The weave to serve: the path of a weave's JSON document, as
    /// `examples/weaves/dev.sto.json`.
    #[arg(long = "weave", value_name = "WEAVE")]
    weave: Option<String>,

    /// The weave to serve, as `--weave` gives it: `sto weaves/club.json`.
    #[arg(value_name = "WEAVE", conflicts_with = "weave")]
    weave_alone: Option<String>,

    /// The flag the weave was named with before the last sweep (decision
    /// 0030): known, so that it is refused in words.
    #[arg(long = "draft", value_name = "WEAVE", hide = true, value_parser = no_draft)]
    _old_draft: Option<String>,

    /// File to keep the loom's records in, so a restart loses none. Without
    /// it they are kept in memory.
    #[arg(long = "data", value_name = "FILE")]
    data: Option<PathBuf>,

    /// A command that carries out one of the loom's effects, as
    /// `<effect>=<command>`. The command is run with `sh -c`, is handed the
    /// effect's envelope as JSON on stdin, and prints one JSON object.
    /// Repeatable. Its time limit, and the entry states of what it gives,
    /// are the threading's for that effect.
    #[arg(long = "run", value_name = "EFFECT=COMMAND", value_parser = command::parse)]
    run: Vec<(String, String)>,
}

/// `--draft`, refused: the flag is `--weave` now (decision 0030).
fn no_draft(_: &str) -> Result<String, String> {
    Err("--draft is not read: name the weave with --weave".to_string())
}

impl Cli {
    /// What the flags say, as the threading they spell: a flag that was
    /// not given says nothing.
    fn document(&self) -> Threading {
        Threading {
            weave: self.weave.clone().or_else(|| self.weave_alone.clone()),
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
            image: None,
            variables: Vec::new(),
            old_loom: None,
            old_draft: None,
            schema: None,
            folder: None,
        }
    }
}

/// What `sto` does in place of serving a loom: each reads a file and
/// prints, and touches no clock and no network (decision 0026, point 4).
#[derive(Debug, Subcommand)]
enum Tool {
    /// Print every fault the host would refuse a weave for at its start,
    /// one a line, as `<file>:<line>:<column>: <message>`, then each
    /// warning, as `<file>:<line>:<column>: warning: <message>`: what the
    /// host starts the weave with but is likely a slip, as a way out to a
    /// state the weave does not write under `state`. Exits 0 when there is
    /// no fault, warnings or not, 1 when there is any, and 2 when the weave
    /// cannot be read. Given a threading in place of a weave, it checks the
    /// weave the threading names, and says each command the host would not
    /// find.
    Check {
        /// The weave's file, or `-` to read the weave from stdin.
        #[arg(value_name = "WEAVE", required_unless_present = "host")]
        weave: Option<String>,
        /// A threading: check the weave it names, and that each command
        /// is found.
        #[arg(long = "host", value_name = "FILE", conflicts_with = "weave")]
        host: Option<PathBuf>,
        /// Print one JSON object whatever is found: `{"weave": <file>,
        /// "faults": [...], "warnings": [...]}`, each fault `{"line",
        /// "column", "path", "code", "message"}`; `path` is a JSON Pointer
        /// (RFC 6901) to what the fault is about, `code` a stable kebab-case
        /// name of its kind (`dead-way-out`, `unknown-start`, ...). Each
        /// warning is written as a fault is (`unwritten-state`), `[]` when
        /// there is none; `faults` is only what the host refuses. A weave that cannot be
        /// read is `{"weave": <file>, "error": <reason>}`. With `--host`,
        /// the object also has `"threading": <file>`, and has no `weave`
        /// when the faults are the threading's. The exit statuses are the
        /// same.
        #[arg(long)]
        json: bool,
    },
    /// Print a weave as Mermaid's stateDiagram-v2, or as `--format` says,
    /// and exit 0: top to bottom, the main path first, short labels, and
    /// the dead ends reached only by `failed` listed in one box with no
    /// arrow, unless `--all`. A weave with faults is not drawn: its faults are printed
    /// on stderr as `check` prints them, `<weave>:<line>:<column>:
    /// <message>`, and it exits 1; one that cannot be read exits 2. Its
    /// warnings are not printed and do not stop the drawing.
    Graph {
        /// The weave's file, or `-` to read the weave from stdin.
        #[arg(value_name = "WEAVE")]
        weave: String,
        /// What the drawing is written in.
        #[arg(long, value_enum, default_value_t = Format::Mermaid)]
        format: Format,
        /// Draw every state with its arrows: no dead end reached only by
        /// `failed` is folded into one box.
        #[arg(long)]
        all: bool,
    },
    /// Serve the Language Server Protocol on stdin and stdout: each weave
    /// opened or changed in an editor gets every fault `check` finds, as
    /// diagnostics.
    Lsp,
    /// Serve one page on 127.0.0.1 that shows each loom the threadings
    /// name: its health, whether it runs the weave here, and its drawing
    /// with the records held in each state, asked again every few seconds.
    /// It asks each loom, with its token, and changes nothing on any.
    /// What happened it reads from where each loom's adapters wrote it.
    Dash {
        /// Each loom's threading: where it listens, its token's variable,
        /// its weave.
        #[arg(value_name = "THREADING", required = true)]
        threadings: Vec<PathBuf>,
        /// The port to serve the page on.
        #[arg(short = 'p', long = "port", default_value_t = dash::DASH_PORT)]
        port: u16,
        /// The file each loom's events are read from, over the one its
        /// file adapter writes.
        #[arg(long = "events", value_name = "FILE")]
        events: Option<PathBuf>,
    },
}

/// What `sto graph` writes the drawing in (decision 0026).
#[derive(Debug, Clone, Copy, ValueEnum)]
enum Format {
    /// Mermaid's stateDiagram-v2.
    Mermaid,
    /// Graphviz DOT.
    Dot,
    /// SVG, laid out from the DOT inside the binary.
    Svg,
}

/// Parse the CLI, then run the tool it names, or else the server. Nothing
/// else lives here, so [`check`] and [`run`] are the whole binary and can
/// be called in-process by a test.
fn main() -> ExitCode {
    let mut cli = Cli::parse();
    match cli.tool.take() {
        Some(Tool::Check { weave, host, json }) => {
            let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
            let stdin = std::io::stdin();
            ExitCode::from(match host {
                Some(threading) => check_threading(&threading, json, &mut out, &mut err),
                None => check(&weave.unwrap_or_default(), json, stdin, &mut out, &mut err),
            })
        }
        Some(Tool::Graph { weave, format, all }) => draw(&weave, format, all),
        Some(Tool::Lsp) => lsp::run(),
        Some(Tool::Dash {
            threadings,
            port,
            events,
        }) => dash::serve(&threadings, port, events.as_deref()),
        None => match run(cli, |_| told_to_stop()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("sto: {error}");
                ExitCode::FAILURE
            }
        },
    }
}

/// `sto check <weave>`: read the weave, from `stdin` when it is `-`, and
/// print each fault [`stoe_engine::check::check`] finds to `out`, the file
/// first, then each of its [`stoe_engine::check::warnings`], after
/// `warning: `. The status is 0 with no fault and 1 with any, the warnings
/// aside; a weave that
/// cannot be read is 2, with the reason on `err`: "has faults" and "could
/// not be checked" are not the same answer. With `json`, one object is
/// printed to `out` whatever is found, the reason included.
fn check(
    weave: &str,
    json: bool,
    stdin: impl Read,
    out: &mut impl Write,
    err: &mut impl Write,
) -> u8 {
    let text = if weave == "-" {
        std::io::read_to_string(stdin)
    } else {
        std::fs::read_to_string(weave)
    };
    let text = match text {
        Ok(text) => text,
        Err(error) if json => {
            let unread = serde_json::json!({ "weave": weave, "error": error.to_string() });
            // A reader that has gone is not a fault of the weave.
            let _ = writeln!(out, "{unread}");
            return 2;
        }
        Err(error) => {
            // Nowhere is left to say that stderr could not be written.
            let _ = writeln!(err, "sto: {weave}: {error}");
            return 2;
        }
    };
    let faults = stoe_engine::check::check(&text);
    let warnings = stoe_engine::check::warnings(&text);
    if json {
        let checked = serde_json::json!({ "weave": weave, "faults": faults, "warnings": warnings });
        let _ = writeln!(out, "{checked}");
        return u8::from(!faults.is_empty());
    }
    print_said(out, weave, &faults, &warnings);
    u8::from(!faults.is_empty())
}

/// Each fault of the weave `shown`, one a line after the file, then each
/// warning after `warning: `.
fn print_said(out: &mut impl Write, shown: &str, faults: &[Fault], warnings: &[Fault]) {
    for fault in faults {
        // A reader that has gone, as `head` goes, is not a fault of the weave.
        let _ = writeln!(out, "{shown}:{fault}");
    }
    for warning in warnings {
        let (line, column, message) = (warning.line, warning.column, &warning.message);
        let _ = writeln!(out, "{shown}:{line}:{column}: warning: {message}");
    }
}

/// `sto check --host <threading>`: check the weave the threading names,
/// found beside the threading as a host finds it ([`host::beside`]), as
/// [`check`] does, then each command the host's start would refuse it
/// for ([`command::unfound`]), each said at its state's command key, code
/// `missing-command`. A threading that does not parse, or names no weave,
/// is a fault of the threading's own file. The weave's warnings follow,
/// as [`check`] says them; a threading's own file has none. A threading or
/// a weave that cannot be read is 2, as in [`check`]. With `json`, one
/// object is printed whatever is found, as [`check`] prints, with
/// `threading`.
fn check_threading(threading: &Path, json: bool, out: &mut impl Write, err: &mut impl Write) -> u8 {
    let threading_said = threading.display().to_string();
    let (file, said) = match faults_of_threading(threading) {
        Ok((file, faults, warnings)) => (file, Ok((faults, warnings))),
        Err((file, error)) => (file, Err(error)),
    };
    let mut object = serde_json::json!({ "threading": threading_said });
    if let Some(weave) = &file {
        object["weave"] = serde_json::json!(weave);
    }
    let shown = file.unwrap_or_else(|| threading_said.clone());
    match said {
        Ok((faults, warnings)) if json => {
            object["faults"] = serde_json::json!(faults);
            object["warnings"] = serde_json::json!(warnings);
            // A reader that has gone is not a fault of the weave.
            let _ = writeln!(out, "{object}");
            u8::from(!faults.is_empty())
        }
        Ok((faults, warnings)) => {
            print_said(out, &shown, &faults, &warnings);
            u8::from(!faults.is_empty())
        }
        Err(error) if json => {
            object["error"] = serde_json::json!(error);
            let _ = writeln!(out, "{object}");
            2
        }
        Err(error) => {
            // Nowhere is left to say that stderr could not be written.
            let _ = writeln!(err, "sto: {error}");
            2
        }
    }
}

/// The faults and the warnings [`check_threading`] says, and the weave
/// they are in: none when they are the threading's. A file that cannot be
/// read is why, and the weave, when it was the weave that could not be.
type Said = Result<(Option<String>, Vec<Fault>, Vec<Fault>), (Option<String>, String)>;

/// What [`check_threading`] finds in `threading` and the weave it names.
fn faults_of_threading(threading: &Path) -> Said {
    let read = |path: &Path| {
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let text = read(threading).map_err(|error| (None, error))?;
    // The weave is found beside the threading, as the host finds it.
    let document = Threading::from_json(&text).map(|document| host::beside(document, threading));
    let (weave, leaves) = match document {
        Ok(Threading {
            weave: Some(weave),
            leaves,
            ..
        }) => (weave, leaves),
        Ok(_) => {
            let message = "the threading names no weave: say which with \"weave\"".to_string();
            let fault = stoe_engine::check::at(&text, &[], "no-weave", message);
            return Ok((None, vec![fault], Vec::new()));
        }
        Err(error) => {
            let mut fault = stoe_engine::check::unread(&error);
            if fault.code == "not-a-weave" {
                fault.code = "not-a-threading";
            }
            return Ok((None, vec![fault], Vec::new()));
        }
    };
    let text = read(Path::new(&weave)).map_err(|error| (Some(weave.clone()), error))?;
    let mut faults = stoe_engine::check::check(&text);
    // A weave that does not build says only why: the host stops there too.
    let parts = Weave::from_json(&text)
        .ok()
        .and_then(|weave| weave.parts::<serde_json::Value, ()>("weave").ok());
    if let Some(parts) = parts {
        let leaves = leaves
            .into_iter()
            .map(|(name, leaf)| (name, leaf.leaf()))
            .collect();
        let folder = Path::new(&weave).parent().unwrap_or(Path::new(""));
        let missing = command::unfound(&leaves, &parts.commands, folder);
        faults.extend(missing.into_iter().map(|missing| {
            let key = match missing.verb {
                Verb::Run => "run",
                Verb::Take => "take",
                Verb::Query => "query",
            };
            let path = ["state", &missing.state, key];
            stoe_engine::check::at(&text, &path, "missing-command", missing.to_string())
        }));
    }
    let warnings = stoe_engine::check::warnings(&text);
    Ok((Some(weave), faults, warnings))
}

/// `sto graph <weave>`: print the weave in `format` and exit 0, its dead
/// ends reached only by `failed` folded into one box unless `all`. A weave
/// with faults, or that is not one, prints each fault on stderr as
/// [`check`] prints it on stdout, `<weave>:<line>:<column>: <message>`, the
/// weave `-` when read from stdin, and exits 1; its warnings are not
/// printed and do not stop the drawing. One that cannot be read exits 2,
/// for "has faults" and "could not be read" are not the same answer.
fn draw(weave: &str, format: Format, all: bool) -> ExitCode {
    let text = if weave == "-" {
        std::io::read_to_string(std::io::stdin())
    } else {
        std::fs::read_to_string(weave)
    };
    let text = match text {
        Ok(text) => text,
        Err(error) => {
            eprintln!("sto: {weave}: {error}");
            return ExitCode::from(2);
        }
    };
    let faults = stoe_engine::check::check(&text);
    if !faults.is_empty() {
        print_said(&mut std::io::stderr(), weave, &faults, &[]);
        return ExitCode::FAILURE;
    }
    let drawn = Weave::from_json(&text)
        .ok()
        .and_then(|weave| Drawing::of(&weave).ok())
        .map(|drawing| {
            let drawing = if all { drawing.unfolded() } else { drawing };
            match format {
                Format::Mermaid => drawing.mermaid(),
                Format::Dot | Format::Svg => drawing.dot(),
            }
        });
    let drawing = match (drawn, format) {
        (Some(dot), Format::Svg) => svg(&dot),
        (Some(drawing), Format::Mermaid | Format::Dot) => Ok(drawing),
        // Uncovered: `check` read and built the weave as these do, and
        // found no fault.
        (None, _) => Err("the weave could not be drawn".to_string()),
    };
    match drawing {
        Ok(drawing) => {
            print!("{drawing}");
            ExitCode::SUCCESS
        }
        // Uncovered: neither `svg`'s fault nor the one above is reached
        // by a weave.
        Err(fault) => {
            eprintln!("{weave}: {fault}");
            ExitCode::FAILURE
        }
    }
}

/// The DOT `dot` laid out and drawn as SVG by `layout-rs`, inside the
/// binary: no program outside it and nothing from the network.
fn svg(dot: &str) -> Result<String, String> {
    let parsed = layout::gv::DotParser::new(dot)
        .process()
        // Uncovered: the engine writes only DOT that parses.
        .map_err(|error| format!("the drawing could not be laid out: {error}"))?;
    let mut builder = layout::gv::GraphBuilder::new();
    builder.visit_graph(&parsed);
    let mut graph = builder.get();
    let mut writer = layout::backends::svg::SVGWriter::new();
    graph.do_it(false, false, false, &mut writer);
    Ok(styles_sorted(&writer.finalize()))
}

/// `svg` with the lines of its `<style>` sorted. `layout-rs` writes its
/// font styles in a hash map's order, which changes from run to run;
/// sorted, a weave is drawn the same every time.
fn styles_sorted(svg: &str) -> String {
    let Some((head, rest)) = svg.split_once("<style>\n") else {
        // Uncovered: `layout-rs` always writes a `<style>`.
        return svg.to_string();
    };
    let Some((styles, tail)) = rest.split_once("</style>") else {
        // Uncovered: and always closes it.
        return svg.to_string();
    };
    let mut lines: Vec<&str> = styles.lines().collect();
    lines.sort_unstable();
    format!("{head}<style>\n{}\n</style>{tail}", lines.join("\n"))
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

/// Start the loom the threading names, as the document says: the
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
    println!("sto: {}", host.weave);

    // Port 0 lets the OS pick one; the manifest then carries the port actually
    // bound, so the endpoint it advertises is true (`STOE-http-manifest`).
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
