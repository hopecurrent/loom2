//! `scripts/setup`, which sets up a machine to build, check and run stol.
//!
//! The spec has no requirement id for it: these tests cite plan item 23.20
//! ("everything stol needs is installed by a script and by its containers,
//! never by hand"). They run `scripts/setup --check`, which installs
//! nothing, so they run anywhere bash does, CI included, whatever is
//! installed there.

use std::error::Error;
use std::path::PathBuf;
use std::process::{Command, Output};

type TestResult = Result<(), Box<dyn Error>>;

fn setup(argument: &str) -> Result<Output, Box<dyn Error>> {
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/setup");
    Ok(Command::new("bash").arg(script).arg(argument).output()?)
}

/// Plan items 23.20 and 23.25. `scripts/setup --check` names every tool
/// `./check`, `cue/check`, `scripts/build-command-image`, `wrangler dev`
/// and `scripts/deploy` need, each with its version or `MISSING`, and exits
/// 0 when none is missing and 1 when one is.
#[test]
fn setup_check_names_each_tool_a_machine_needs() -> TestResult {
    let ran = setup("--check")?;
    let said = String::from_utf8(ran.stdout)?;
    for tool in [
        "rustup",
        "cargo",
        "rustc",
        "cargo-nextest",
        "cargo-llvm-cov",
        "cue",
        "jq",
        "node",
        "wrangler",
        "fly",
        "curl",
        "docker",
        "docker-buildx",
    ] {
        assert!(
            said.lines()
                .any(|line| line.trim_start().starts_with(&format!("{tool} "))),
            "--check does not name {tool}:\n{said}"
        );
    }
    let missing = said.contains("MISSING") || said.contains("\nMissing: ");
    assert_eq!(
        ran.status.code(),
        Some(if missing { 1 } else { 0 }),
        "exit code does not match what it reported:\n{said}"
    );
    assert!(
        !said.contains("setup: install") && !said.contains("setup: brew bundle install"),
        "--check installed something:\n{said}"
    );
    Ok(())
}

/// Plan item 23.20. An argument `scripts/setup` does not know is refused,
/// with exit 2 and its usage, before anything is installed.
#[test]
fn setup_refuses_an_unknown_argument() -> TestResult {
    let ran = setup("--everything")?;
    assert_eq!(ran.status.code(), Some(2));
    assert!(String::from_utf8(ran.stderr)?.contains("usage: scripts/setup [--check]"));
    assert!(ran.stdout.is_empty());
    Ok(())
}
