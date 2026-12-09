//! `FileStore`: what was submitted before a restart is polled after it.
//!
//! **`LOOM-http-submit`** / **`LOOM-envelope-poll`** / **`LOOM-http-poll`.**
//! Every test drops the store and opens the same file again, which is all a
//! restart is to a store that has no shutdown step. The file is written to
//! directly where a test needs the state a killed process leaves behind.

use std::{
    error::Error,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use loom_core::{Envelope, Input, Times, Transition};
use loom_server::{
    http::{EnvelopeView, Records, SubmitError},
    store::FileStore,
};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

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

/// No IDs: what a poll with nothing to return comes back as.
const NONE: [&str; 0] = [];

/// A store file in the system's temporary directory, removed when dropped.
struct StoreFile(PathBuf);

impl StoreFile {
    /// A path no other test uses: the process ID and the test's own `name`.
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("loom-store-{}-{name}.jsonl", std::process::id()));
        let _ = fs::remove_file(&path);
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// Append raw bytes, as a process killed mid-write would have.
    fn append(&self, bytes: &[u8]) -> io::Result<()> {
        OpenOptions::new()
            .append(true)
            .open(&self.0)?
            .write_all(bytes)
    }

    /// How many lines the file holds.
    fn lines(&self) -> io::Result<usize> {
        Ok(fs::read_to_string(&self.0)?.lines().count())
    }
}

impl Drop for StoreFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// A well-formed envelope of `envelope_type`.
fn envelope(id: &str, envelope_type: &str, produced_at: u64) -> Envelope {
    Envelope {
        input: None,
        id: id.to_string(),
        envelope_type: envelope_type.to_string(),
        schema_version: 1,
        produced_by: "inbox".to_string(),
        produced_at,
        depends_on: vec!["dep-1".to_string()],
        record: serde_json::json!({ "title": format!("line one\nline two of {id}") }),
    }
}

/// The IDs of the `record_type` envelopes produced after `since`, in order.
fn polled(
    store: &FileStore,
    record_type: &str,
    since: u64,
) -> Result<Vec<String>, Box<dyn Error + Send + Sync>> {
    let envelopes = store
        .poll(record_type, since)
        .map_err(|error| format!("{error:?}"))?;
    Ok(envelopes.into_iter().map(|envelope| envelope.id).collect())
}

/// **`LOOM-http-submit`** / **`LOOM-envelope-poll`.** Three envelopes
/// submitted to a store are polled back, whole and in order, from a store
/// opened on the same file after the first is dropped.
#[test]
fn looms_store_three_submitted_are_polled_after_reopen() -> TestResult {
    let file = StoreFile::new("three");
    {
        let store = FileStore::open(file.path())?;
        for (id, at) in [("wi-1", 1_000), ("wi-2", 2_000), ("wi-3", 3_000)] {
            store.submit(&allow_all(), envelope(id, "work-item", at))?;
        }
    }

    let store = FileStore::open(file.path())?;
    let envelopes = store
        .poll("work-item", 0)
        .map_err(|error| format!("{error:?}"))?;

    let ids: Vec<&str> = envelopes.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["wi-1", "wi-2", "wi-3"]);
    let first = envelopes.first().ok_or("no envelope")?;
    assert_eq!(first.envelope_type, "work-item");
    assert_eq!(first.schema_version, 1);
    assert_eq!(first.produced_by, "inbox");
    assert_eq!(first.produced_at, 1_000);
    assert_eq!(first.depends_on, ["dep-1"]);
    assert_eq!(
        first.record,
        serde_json::json!({ "title": "line one\nline two of wi-1" })
    );
    assert_eq!(file.lines()?, 3);

    Ok(())
}

/// **`LOOM-http-submit`.** A duplicate ID is idempotent across a restart: the
/// ID submitted again to a reopened store is returned `Ok`, the first copy is
/// the one kept, and the file gains no line.
#[test]
fn looms_store_duplicate_id_after_reopen_is_not_stored_twice() -> TestResult {
    let file = StoreFile::new("duplicate");
    {
        let store = FileStore::open(file.path())?;
        store.submit(&allow_all(), envelope("wi-1", "work-item", 1_000))?;
        store.submit(&allow_all(), envelope("wi-1", "work-item", 1_500))?;
    }

    let store = FileStore::open(file.path())?;
    store.submit(&allow_all(), envelope("wi-1", "work-item", 9_000))?;

    assert_eq!(polled(&store, "work-item", 0)?, ["wi-1"]);
    assert_eq!(polled(&store, "work-item", 1_000)?, NONE);
    assert_eq!(file.lines()?, 1);

    drop(store);
    let store = FileStore::open(file.path())?;
    assert_eq!(polled(&store, "work-item", 0)?, ["wi-1"]);

    Ok(())
}

/// **`LOOM-http-submit`.** A file that holds a repeated ID, with a blank line
/// between, replays to one envelope: the first.
#[test]
fn looms_store_duplicate_line_in_file_replays_once() -> TestResult {
    let file = StoreFile::new("duplicate-line");
    drop(FileStore::open(file.path())?);
    let mut line = serde_json::to_vec(&envelope("wi-1", "work-item", 1_000))?;
    line.push(b'\n');
    file.append(&line)?;
    file.append(b"\n")?;
    let mut again = serde_json::to_vec(&envelope("wi-1", "work-item", 2_000))?;
    again.push(b'\n');
    file.append(&again)?;

    let store = FileStore::open(file.path())?;

    assert_eq!(polled(&store, "work-item", 0)?, ["wi-1"]);
    assert_eq!(polled(&store, "work-item", 1_000)?, NONE);

    Ok(())
}

/// **`LOOM-http-submit`.** A process killed mid-write leaves a last line with
/// no newline. The store opens anyway, holds every envelope whose submit was
/// replied, and the next submit lands on a line of its own, so the file
/// opens a third time too.
#[test]
fn looms_store_torn_last_line_is_skipped_not_fatal() -> TestResult {
    let file = StoreFile::new("torn");
    {
        let store = FileStore::open(file.path())?;
        store.submit(&allow_all(), envelope("wi-1", "work-item", 1_000))?;
        store.submit(&allow_all(), envelope("wi-2", "work-item", 2_000))?;
    }
    file.append(br#"{"id":"wi-3","type":"work-item","schemaVers"#)?;

    {
        let store = FileStore::open(file.path())?;
        assert_eq!(polled(&store, "work-item", 0)?, ["wi-1", "wi-2"]);
        store.submit(&allow_all(), envelope("wi-3", "work-item", 3_000))?;
    }

    let store = FileStore::open(file.path())?;
    assert_eq!(polled(&store, "work-item", 0)?, ["wi-1", "wi-2", "wi-3"]);
    assert_eq!(file.lines()?, 3);

    Ok(())
}

/// **`LOOM-http-submit`.** A file that is nothing but a torn line, the first
/// write killed, opens as an empty store.
#[test]
fn looms_store_file_of_one_torn_line_opens_empty() -> TestResult {
    let file = StoreFile::new("only-torn");
    drop(FileStore::open(file.path())?);
    file.append(br#"{"id":"wi-1","ty"#)?;

    let store = FileStore::open(file.path())?;

    assert_eq!(polled(&store, "work-item", 0)?, NONE);
    assert_eq!(fs::read(file.path())?.len(), 0);

    Ok(())
}

/// **`LOOM-http-submit`.** A whole line that is not an envelope is damage, not
/// a crash: the store refuses to open and names the line, instead of serving
/// fewer records than it accepted.
#[test]
fn looms_store_damaged_whole_line_refuses_to_open() -> TestResult {
    let file = StoreFile::new("damaged");
    {
        let store = FileStore::open(file.path())?;
        store.submit(&allow_all(), envelope("wi-1", "work-item", 1_000))?;
    }
    file.append(b"not an envelope\n")?;

    let Err(error) = FileStore::open(file.path()) else {
        return Err("a damaged file opened".into());
    };

    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().starts_with("line 2: "), "{error}");

    Ok(())
}

/// **`LOOM-http-submit`.** A path that cannot be opened as a file is an error
/// at open, not at the first submit.
#[test]
fn looms_store_open_on_a_directory_is_an_error() {
    assert!(FileStore::open(std::env::temp_dir()).is_err());
}

/// **`LOOM-http-submit`.** The table is walked before anything is written: an
/// envelope the gate errors on is replied to with the guard's message, is not
/// polled, and is not there after a restart.
#[test]
fn looms_store_gate_error_writes_nothing() -> TestResult {
    let gate = [Transition {
        from: "*".to_string(),
        event: "*".to_string(),
        guard: Some(Box::new(
            |_view: &EnvelopeView, _input: Option<Input<'_>>, _params: &(), _at: Times| {
                Some("tests still red".to_string())
            },
        )),
        to: Some("stored".to_string()),
        effects: Vec::new(),
    }];
    let file = StoreFile::new("gate");
    let store = FileStore::open(file.path())?;

    let result = store.submit(&gate, envelope("wi-1", "work-item", 1_000));

    assert!(
        matches!(&result, Err(SubmitError::Gate { message }) if message == "tests still red"),
        "{result:?}"
    );
    assert_eq!(polled(&store, "work-item", 0)?, NONE);
    drop(store);
    assert_eq!(file.lines()?, 0);
    let store = FileStore::open(file.path())?;
    assert_eq!(polled(&store, "work-item", 0)?, NONE);

    Ok(())
}

/// **`LOOM-envelope-poll`** / **`LOOM-http-poll`.** After a restart a poll
/// still replies with one type's envelopes produced strictly after `since`.
#[test]
fn looms_store_poll_after_reopen_filters_by_type_and_since() -> TestResult {
    let file = StoreFile::new("filter");
    {
        let store = FileStore::open(file.path())?;
        store.submit(&allow_all(), envelope("wi-1", "work-item", 1_000))?;
        store.submit(&allow_all(), envelope("c-1", "candidate", 1_500))?;
        store.submit(&allow_all(), envelope("wi-2", "work-item", 2_000))?;
    }

    let store = FileStore::open(file.path())?;

    assert_eq!(polled(&store, "work-item", 1_000)?, ["wi-2"]);
    assert_eq!(polled(&store, "candidate", 0)?, ["c-1"]);
    assert_eq!(polled(&store, "finding", 0)?, NONE);

    Ok(())
}
