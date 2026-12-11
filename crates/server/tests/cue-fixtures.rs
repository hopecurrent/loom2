//! The fixtures the CUE schemas in `cue/` are checked against, read by the
//! loom itself.
//!
//! **`LOOM-construct`.** `cue/testdata/draft/ok` holds drafts a loom is
//! built from, and `cue/testdata/draft/bad` drafts it refuses, whether when
//! read or when built. `cue/testdata/threading` holds host documents the
//! same way (**`LOOM-host`**). `cue/check --test` holds the schemas to the
//! same files, so the schemas and the reader cannot drift apart unseen.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use stoe_engine::construct::Loom;
use stoe_engine::define::Definition;
use stoe_engine::host::HostDocument;

type TestResult = Result<(), Box<dyn Error>>;

/// Each JSON file in `cue/testdata/<kind>/<verdict>`, in name order.
fn fixtures(kind: &str, verdict: &str) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../cue/testdata")
        .join(kind)
        .join(verdict);
    let mut files: Vec<PathBuf> = fs::read_dir(&folder)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()?;
    files.retain(|file| file.extension().is_some_and(|ext| ext == "json"));
    files.sort();
    assert!(!files.is_empty(), "no fixtures in {}", folder.display());
    Ok(files)
}

/// Why the loom refuses the draft `json`, or `None` when it builds a loom
/// from it.
fn refused(json: &str) -> Option<String> {
    let definition = match Definition::from_json(json) {
        Ok(definition) => definition,
        Err(error) => return Some(error.to_string()),
    };
    let mut parts = match definition.parts::<Value, ()>("fixture") {
        Ok(parts) => parts,
        Err(errors) => return Some(format!("{errors:?}")),
    };
    "http://localhost:1".clone_into(&mut parts.manifest.endpoint);
    Loom::new(parts).err().map(|errors| format!("{errors:?}"))
}

/// **`LOOM-construct`.** Every draft the schema passes, the loom builds.
#[test]
fn looms_construct_every_cue_ok_draft() -> TestResult {
    for file in fixtures("draft", "ok")? {
        let refusal = refused(&fs::read_to_string(&file)?);
        assert!(refusal.is_none(), "{}: {refusal:?}", file.display());
    }
    Ok(())
}

/// **`LOOM-construct`.** Every draft the schema refuses, the loom refuses.
#[test]
fn looms_construct_refuses_every_cue_bad_draft() -> TestResult {
    for file in fixtures("draft", "bad")? {
        let refusal = refused(&fs::read_to_string(&file)?);
        assert!(refusal.is_some(), "{}: built", file.display());
    }
    Ok(())
}

/// **`LOOM-host`.** Every host document the schema passes, the host reads.
#[test]
fn looms_host_reads_every_cue_ok_threading() -> TestResult {
    for file in fixtures("threading", "ok")? {
        let read = HostDocument::from_json(&fs::read_to_string(&file)?);
        assert!(read.is_ok(), "{}: {read:?}", file.display());
    }
    Ok(())
}

/// **`LOOM-host`.** Every host document the schema refuses, the host
/// refuses.
#[test]
fn looms_host_refuses_every_cue_bad_threading() -> TestResult {
    for file in fixtures("threading", "bad")? {
        let read = HostDocument::from_json(&fs::read_to_string(&file)?);
        assert!(read.is_err(), "{}: read", file.display());
    }
    Ok(())
}
