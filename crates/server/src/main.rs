//! The `loom` binary: read the CLI, start one loom's table, and serve it.
//!
//! The binary holds no domain knowledge. It turns arguments into a running
//! loom from [`loom_server::weave`], which owns the listener, the router, and
//! the manifest this process serves at `/.well-known/loom.json`.

use std::error::Error;
use std::future::Future;
use std::process::ExitCode;

use clap::Parser;
use loom_server::weave;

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

    /// Transition table to run: `dev` or `ci`. `run` refuses a missing table.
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

/// Start the table's loom on `--port`, then serve until `shutdown` resolves.
///
/// The loom starts its own listener and router, so `run` binds nothing: it
/// starts the table, prints where the loom serves, and waits for `shutdown`.
/// `main` passes a future that never resolves, so the process serves until it
/// is stopped. A test passes a ready future: `run` starts the loom and returns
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
    for endpoint in &upstreams {
        println!("polling upstream {endpoint}");
    }

    // Port 0 lets the OS pick one; the manifest then carries the port actually
    // bound, so the endpoint it advertises is true (`LOOM-http-manifest`).
    let address = ("0.0.0.0", cli.port);
    let loom = match table {
        "dev" => weave::start_dev_at(address).await?,
        "ci" => weave::start_ci_at(address, None).await?,
        other => {
            return Err(format!("unknown table {other:?}: pass --table dev or --table ci").into());
        }
    };

    let manifest = loom.manifest();
    println!("{} listening on {}", cli.name, loom.base_url());
    println!(
        "manifest: {name} consumes {consumes:?}, produces {produces:?}, gate {gate:?}",
        name = manifest.name,
        consumes = manifest.consumes,
        produces = manifest.produces,
        gate = manifest.gate,
    );

    shutdown.await;
    Ok(())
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
    /// `--table` the binary refuses before it starts a loom. The ready
    /// shutdown future means a run that did proceed would return here, so
    /// `Err` is the flag being absent, not the server failing.
    #[test]
    fn run_refuses_without_a_table() {
        assert!(run(cli(None), async {}).is_err());
    }

    /// **`LOOM-construct`.** `run` starts and serves the dev loom without a
    /// process, given a table name. A ready shutdown future lets it return
    /// instead of serving forever, so the binary's whole body is reachable
    /// from a test.
    #[test]
    fn run_accepts_the_dev_table() {
        assert!(run(cli(Some("dev")), async {}).is_ok());
    }

    /// **`LOOM-construct`.** The ci table starts the ci loom the same way, on
    /// the same port-0 path, and returns without a process.
    #[test]
    fn run_accepts_the_ci_table() {
        assert!(run(cli(Some("ci")), async {}).is_ok());
    }

    /// **`LOOM-construct`.** `dev` and `ci` are the only tables the binary
    /// knows; any other name is rejected at parse time, before `run` exists.
    #[test]
    fn cli_rejects_an_unknown_table() {
        assert!(Cli::try_parse_from(["loom", "--table", "bogus"]).is_err());
        assert!(Cli::try_parse_from(["loom", "--table", "dev"]).is_ok());
    }

    /// **`LOOM-construct`.** Clap rejects an unknown table before `run`, but a
    /// [`Cli`] built directly (as a test does) reaches `run`, which refuses
    /// rather than starting a loom with no table behind it.
    #[test]
    fn run_refuses_an_unknown_table() {
        assert!(run(cli(Some("bogus")), async {}).is_err());
    }

    /// **`LOOM-weave-no-orchestrator`.** An upstream is a URL this loom can
    /// fetch a manifest from, so a non-http one is refused before a loom
    /// starts.
    #[test]
    fn run_refuses_a_non_http_upstream() {
        let mut cli = cli(Some("dev"));
        cli.upstream = vec!["ftp://example.invalid".to_string()];
        assert!(run(cli, async {}).is_err());
    }

    /// **`LOOM-weave-no-orchestrator`.** An http upstream is accepted; the
    /// endpoint is printed without a trailing slash. The run still returns on
    /// the ready shutdown future.
    #[test]
    fn run_accepts_an_http_upstream() {
        let mut cli = cli(Some("dev"));
        cli.upstream = vec!["http://127.0.0.1:1/".to_string()];
        assert!(run(cli, async {}).is_ok());
    }
}
