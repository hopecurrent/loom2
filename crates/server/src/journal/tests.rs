//! What only the journal's private parts can show: a write that fails.

use std::error::Error;
use std::fs;

use serde_json::{Value, json};

use super::*;

/// **`LOOM-host`.** A record whose line cannot be written is not kept:
/// the step fails, so a sender is
/// never replied to for a record a restart would lose. The file handle
/// here is read-only, which makes every write fail.
#[test]
fn looms_host_journal_that_cannot_write_keeps_nothing() -> Result<(), Box<dyn Error>> {
    let path = std::env::temp_dir().join(format!(
        "loom-journal-{}-cannot-write.jsonl",
        std::process::id()
    ));
    fs::write(&path, b"")?;
    let mut journal: Journal<Value> = Journal {
        file: File::open(&path)?,
        len: 0,
        kept: MemoryStore::new(),
        sent: Vec::new(),
    };
    let saved = journal.save(Held::new("r1", json!({}), 0), Some(5));
    let on_disk = fs::read(&path);
    fs::remove_file(&path)?;

    assert!(saved.is_err());
    assert!(journal.held().is_empty());
    assert_eq!(journal.next_wake()?, None);
    assert!(journal.due(u64::MAX)?.is_empty());
    assert!(on_disk?.is_empty());
    Ok(())
}

/// **`LOOM-gone`.** A record whose letting go cannot be written is held as
/// it was: a restart would find it, so the store does not let it go.
#[test]
fn looms_gone_journal_that_cannot_write_keeps_the_record() -> Result<(), Box<dyn Error>> {
    let path = std::env::temp_dir().join(format!(
        "loom-journal-{}-cannot-forget.jsonl",
        std::process::id()
    ));
    fs::write(&path, b"")?;
    let mut kept = MemoryStore::new();
    let Ok(()) = kept.save(Held::new("r1", json!({}), 0), Some(5));
    let mut journal: Journal<Value> = Journal {
        file: File::open(&path)?,
        len: 0,
        kept,
        sent: Vec::new(),
    };

    let forgot = journal.forget("r1");
    fs::remove_file(&path)?;

    assert!(forgot.is_err());
    assert_eq!(journal.held().len(), 1);
    assert_eq!(journal.next_wake()?, Some(5));
    Ok(())
}
