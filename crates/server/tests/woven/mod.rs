//! A weave of three looms, `dev`, `ci` and `runner`, as the examples were
//! written before decision 0019: one loom produces a record and another
//! takes it in. The ways out of `dev` that read an arriving record went
//! with `arrived` and `input` (plan item 22.29). They are examples no
//! longer (plan item 22.19), and are kept
//! here, beside the tests, only as what the tests of those parts read:
//! producing and record types. Those parts,
//! and these files with them, go in later items of plan section 22.
//!
//! No host knows them by name: a test that wants one loads its file.
//!
//! Every error is an [`io::Error`], so that a test's `?` takes it whatever
//! box the test's own errors are in.

// Each test file uses its own part of this.
#![allow(dead_code)]

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use loom_core::Expr;
use loom_engine::define::{Definition, write_duration};
use serde_json::{Value, json};

/// How long a lease lasts in the dev loom, and how long the runner
/// waits for its work: thirty minutes, as their files write it.
pub const THIRTY_MINUTES: Duration = Duration::from_secs(30 * 60);

/// The path of the definition called `name` in the weave: `dev`, `ci` or
/// `runner`.
#[must_use]
pub fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/woven")
        .join(format!("{name}.json"))
}

/// The document of the definition called `name`, as its file holds
/// it.
///
/// # Errors
///
/// When the file cannot be read.
pub fn json(name: &str) -> io::Result<String> {
    std::fs::read_to_string(path(name))
}

/// The definition called `name` in the weave.
///
/// # Errors
///
/// When the file cannot be read or is not a definition.
pub fn definition(name: &str) -> io::Result<Definition> {
    Definition::from_json(&json(name)?).map_err(io::Error::other)
}

/// The condition of the `way`th way out of `state` in the definition called
/// `name`, as its file writes it under `when`.
///
/// # Errors
///
/// When the file cannot be read, or that way out has no condition that is
/// an expression.
pub fn condition(name: &str, state: &str, way: usize) -> io::Result<Expr> {
    let document: serde_json::Value = serde_json::from_str(&json(name)?)?;
    Ok(serde_json::from_value(
        document["state"][state]["move"][way]["when"].clone(),
    )?)
}

/// A queued work item, as a sender hands one to the dev loom: a task
/// with red tests, and the paths its work may change. The repository, base
/// commit and brief path are written, and say nothing.
#[must_use]
pub fn work_item(id: &str, kind: &str, red_tests: &[&str], allowed_paths: &[&str]) -> Value {
    json!({
        "id": id,
        "state": "queued",
        "kind": kind,
        "red_tests": red_tests,
        "allowed_paths": allowed_paths,
        "repository": null,
        "base": null,
        "brief_path": null,
    })
}

/// The definition called `name` in the weave, with each of its thirty-minute
/// times written as `time` instead: the dev loom's lease, or the runner's
/// patience.
///
/// # Errors
///
/// As [`definition`].
pub fn definition_with(name: &str, time: Duration) -> io::Result<Definition> {
    let time = format!("\"{}\"", write_duration(time));
    let json = json(name)?.replace("\"30m\"", &time);
    Definition::from_json(&json).map_err(io::Error::other)
}
