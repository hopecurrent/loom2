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
        holding: None,
    };
    let saved = journal.save(Held::new("r1", "s", json!({}), 0), Some(5));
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
    let Ok(()) = kept.save(Held::new("r1", "s", json!({}), 0), Some(5));
    let mut journal: Journal<Value> = Journal {
        file: File::open(&path)?,
        len: 0,
        kept,
        sent: Vec::new(),
        holding: None,
    };

    let forgot = journal.forget("r1");
    fs::remove_file(&path)?;

    assert!(forgot.is_err());
    assert_eq!(journal.held().len(), 1);
    assert_eq!(journal.next_wake()?, Some(5));
    Ok(())
}

/// **`LOOM-arrival`.** A step's writes held that cannot be written as one
/// line are not kept, nor is the envelope's ID: the store holds what it
/// held before the step, and the ID it handed out is handed out again.
#[test]
fn looms_arrival_journal_that_cannot_write_a_step_keeps_none_of_it() -> Result<(), Box<dyn Error>> {
    let path = std::env::temp_dir().join(format!(
        "loom-journal-{}-cannot-write-a-step.jsonl",
        std::process::id()
    ));
    fs::write(&path, b"")?;
    let mut journal: Journal<Value> = Journal {
        file: File::open(&path)?,
        len: 0,
        kept: MemoryStore::new(),
        sent: Vec::new(),
        holding: None,
    };

    journal.hold();
    journal.hold();
    let id = journal.id()?;
    journal.number()?;
    journal.save(Held::new(id.clone(), "s", json!({}), 0), Some(5))?;
    journal.forget("r0")?;
    assert_eq!(journal.held().len(), 1);
    let written = journal.write_held(Some(("e-1", &id)));
    let on_disk = fs::read(&path);
    fs::remove_file(&path)?;

    assert!(written.is_err());
    assert!(journal.held().is_empty());
    assert!(journal.sent().is_empty());
    assert_eq!(journal.next_wake()?, None);
    journal.hold();
    assert_eq!(journal.id()?, id);
    assert!(on_disk?.is_empty());
    Ok(())
}

/// **`LOOM-arrival`.** Nothing held, and no envelope, writes nothing; an
/// envelope alone is written on a line of its own.
#[test]
fn looms_arrival_journal_writes_nothing_for_nothing_held() -> Result<(), Box<dyn Error>> {
    let path = std::env::temp_dir().join(format!(
        "loom-journal-{}-nothing-held.jsonl",
        std::process::id()
    ));
    let _ = fs::remove_file(&path);
    let mut journal: Journal<Value> = Journal::open(&path)?;
    journal.hold();
    journal.write_held(None)?;
    let empty = fs::read(&path)?;
    journal.write_held(Some(("e-1", "1")))?;
    let one = fs::read_to_string(&path)?;
    let opened: Journal<Value> = Journal::open(&path)?;
    fs::remove_file(&path)?;

    assert!(empty.is_empty());
    assert_eq!(one, "{\"Step\":[{\"Sent\":[\"e-1\",\"1\"]}]}\n");
    assert_eq!(opened.sent(), [("e-1".to_string(), "1".to_string())]);
    Ok(())
}
