//! What only the store's private parts can show: a write that fails.

use std::{
    collections::HashSet,
    error::Error,
    fs::{self, File},
    sync::Mutex,
};

use loom_core::{Envelope, Transition};

use super::{FileStore, Inner};
use crate::http::{EnvelopeView, Records, SubmitError};

/// A table that allows every envelope.
fn allow_all() -> [Transition<EnvelopeView>; 1] {
    [Transition {
        from: "*".to_string(),
        event: "*".to_string(),
        guard: None,
        to: Some("stored".to_string()),
        effects: Vec::new(),
    }]
}

/// **`LOOM-http-submit`.** A submit whose line cannot be written is not
/// returned `Ok` and stores nothing, so a caller is never told a record is
/// kept when a restart would lose it. The file handle here is read-only, which
/// makes every write fail.
#[test]
fn looms_store_submit_that_cannot_write_is_an_error_and_stores_nothing()
-> Result<(), Box<dyn Error>> {
    let path = std::env::temp_dir().join(format!(
        "loom-store-{}-cannot-write.jsonl",
        std::process::id()
    ));
    fs::write(&path, b"")?;
    let store = FileStore {
        inner: Mutex::new(Inner {
            file: File::open(&path)?,
            len: 0,
            records: Vec::new(),
            ids: HashSet::new(),
        }),
    };

    let result = store.submit(
        &allow_all(),
        Envelope {
            input: None,
            id: "wi-1".to_string(),
            envelope_type: "work-item".to_string(),
            schema_version: 1,
            produced_by: "inbox".to_string(),
            produced_at: 1_000,
            depends_on: Vec::new(),
            record: serde_json::Value::Null,
        },
    );
    let polled = store.poll("work-item", 0);
    let on_disk = fs::read(&path);
    fs::remove_file(&path)?;

    assert!(
        matches!(&result, Err(SubmitError::Gate { message }) if message.starts_with("record store: ")),
        "{result:?}"
    );
    assert!(matches!(polled.as_deref(), Ok([])), "{polled:?}");
    assert!(on_disk?.is_empty());

    Ok(())
}
