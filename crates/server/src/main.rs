//! The `loom` binary: read the CLI, build this loom's manifest, and serve it.
//!
//! The binary holds no domain knowledge. It turns arguments into a
//! [`LoomManifest`] and an axum router from [`loom_server::http`], registers
//! the upstream endpoints it polls, and serves until the process is stopped.

use std::error::Error;
use std::future::Future;
use std::process::ExitCode;

use clap::Parser;
use loom_core::LoomManifest;
use loom_server::http;
use tokio::net::TcpListener;

/// The command line.
#[derive(Debug, Parser)]
#[command(name = "loom", about = "Serve one loom's HTTP surface")]
struct Cli {
    /// Port to serve on.
    #[arg(
        short = 'p',
        long = "port",
        value_name = "PORT",
        default_value_t = 3000
    )]
    port: u16,

    /// Upstream loom endpoint to poll, e.g. http://localhost:3001. Repeatable.
    #[arg(short = 'u', long = "upstream", value_name = "URL")]
    upstream: Vec<String>,

    /// Loom name, e.g. dev-loom.
    #[arg(long = "name", value_name = "NAME", default_value = "loom")]
    name: String,

    /// Transition table to run: `dev` or `ci`. `run` refuses a missing table;
    /// nothing is wired to it yet.
    #[arg(long = "table", value_name = "TABLE", value_parser = ["dev", "ci"])]
    table: Option<String>,
}

/// Parse the CLI, then run the server. Nothing else lives here, so [`run`] is
/// the whole binary and can be called in-process by a test.
fn main() -> ExitCode {
    match run(Cli::parse(), std::future::pending()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("loom: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Register upstreams, build the router, and serve until `shutdown` resolves.
///
/// `main` passes a future that never resolves, so the process serves until it
/// is stopped. A test passes a ready future: `run` binds, builds, and returns
/// `Ok(())` without starting a process or guessing a port.
#[tokio::main]
async fn run(
    cli: Cli,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let Some(table) = cli.table.as_deref() else {
        eprintln!("no table selected");
        return Err("no table selected: pass --table dev or --table ci".into());
    };
    println!("table: {table}");

    let upstreams = register_upstreams(&cli.upstream)?;
    let app = http::router(manifest(&cli.name, cli.port), http::store());
    let listener = TcpListener::bind(("0.0.0.0", cli.port)).await?;

    for endpoint in &upstreams {
        println!("polling upstream {endpoint}");
    }
    println!("listening on :{}", cli.port);

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await?;
    Ok(())
}

/// The manifest this loom serves at `/.well-known/loom.json` (`LOOM-manifest`).
///
/// Only what the CLI knows is declared: the record types stay empty until a
/// domain is wired, and the gate says so rather than claiming a check it does
/// not run (`LOOM-weave-reverify`).
fn manifest(name: &str, port: u16) -> LoomManifest {
    LoomManifest {
        name: name.to_string(),
        id: format!("{name}::{port}"),
        consumes: Vec::new(),
        produces: Vec::new(),
        gate: "none wired: this process serves the HTTP surface only".to_string(),
        endpoint: format!("http://127.0.0.1:{port}"),
    }
}

/// Register the endpoints this loom polls.
///
/// An upstream is an http(s) endpoint; its manifest is read from
/// `<endpoint>/.well-known/loom.json`, so discovery needs no central list
/// (`LOOM-weave-no-orchestrator`). Returns the endpoints in argument order,
/// without a trailing slash.
fn register_upstreams(urls: &[String]) -> Result<Vec<String>, String> {
    let mut endpoints = Vec::with_capacity(urls.len());

    for url in urls {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(format!("upstream {url:?} is not an http or https URL"));
        }
        endpoints.push(url.trim_end_matches('/').to_string());
    }

    Ok(endpoints)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cli(table: Option<&str>) -> Cli {
        Cli {
            port: 0,
            upstream: Vec::new(),
            name: "test".to_string(),
            table: table.map(str::to_string),
        }
    }

    /// **`LOOM-construct`.** A loom is not built without a table: with no
    /// `--table` the binary refuses before it binds a socket. The ready
    /// shutdown future means a run that did proceed would return here, so
    /// `Err` is the flag being absent, not the server failing.
    #[test]
    fn run_refuses_without_a_table() {
        assert!(run(cli(None), async {}).is_err());
    }

    /// **`LOOM-construct`.** `run` builds and binds the binary without a
    /// process, given a table name. A ready shutdown future lets it return
    /// instead of serving forever, so the binary's whole body is reachable
    /// from a test.
    #[test]
    fn run_accepts_the_dev_table() {
        assert!(run(cli(Some("dev")), async {}).is_ok());
    }

    /// **`LOOM-construct`.** `dev` and `ci` are the only tables the binary
    /// knows; any other name is rejected at parse time, before `run` exists.
    #[test]
    fn cli_rejects_an_unknown_table() {
        assert!(Cli::try_parse_from(["loom", "--table", "bogus"]).is_err());
        assert!(Cli::try_parse_from(["loom", "--table", "dev"]).is_ok());
    }
}
