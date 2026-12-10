//! A loom is data (decision 0003): served from a definition file, with no
//! Rust type for its record.
//!
//! **`LOOM-host`** / **`LOOM-construct`.** The loom here exists only as a
//! JSON document in a file. No struct in this file or any other describes
//! its record, and nothing but the host document names it: the host is told
//! the file, a port, where to keep the records and the leaf for one effect,
//! and serves the loom. Its record is the JSON that arrived.
//!
//! **`LOOM-entry`.** The file names its entry states and no upstream. The
//! host document binds each source and record type to one, so the same file
//! runs under two host documents that differ in their addresses alone.

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use loom_core::{Envelope, LoomManifest};
use loom_server::host::{self, HostDocument};
use loom_server::http::{HELD_PATH, MANIFEST_PATH, RECORDS_PATH};
use loom_server::weave::RunningLoom;
use serde_json::{Value, json};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 2_000;
const PAUSE: Duration = Duration::from_millis(5);

/// A book club: a book proposed with enough votes is chosen, which has the
/// host announce it, and waits to hear. What the host replies is a record
/// of its own: an announcement is told, which produces the pick. The book
/// it names is then being read, when the announcement reached anyone. A
/// book that does not get the votes in time is dropped.
const CLUB: &str = r#"{
  "gate": "three votes, in time",
  "entries": ["proposed", "announced", "unannounced"],
  "state": {
    "proposed": { "move": [
      {
        "when": { "ge": ["votes", 3] },
        "go": "chosen",
        "run": [{ "effect": "announce", "results": ["announce-done"] }]
      },
      { "after": "60ms", "go": "dropped" }
    ] },
    "chosen": { "move": [
      {
        "when": {
          "all": [
            { "arrived": "announce-done" },
            { "ge": [{ "input": "announced_to" }, 1] }
          ]
        },
        "go": "reading"
      },
      { "when": { "failed": "announce" }, "go": "dropped" }
    ] },
    "announced": { "move": [{ "go": "told" }] },
    "unannounced": {}
  },
  "consumes": ["book", "announce-done"],
  "produces": [
    {
      "record": "pick",
      "on_entering": "told",
      "carries": {
        "fields": ["title", "announced_to"],
        "set": { "club": "tuesday" },
        "entered_at_plus": { "return_by": "7d" }
      }
    }
  ]
}"#;

/// A file in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let file = format!("loom-definition-file-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(file);
        let _ = std::fs::remove_file(&path);
        Self(path)
    }

    fn holding(name: &str, text: &str) -> std::io::Result<Self> {
        let scratch = Self::new(name);
        std::fs::write(&scratch.0, text)?;
        Ok(scratch)
    }

    fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Start what the host document `document` says, on localhost.
async fn start(document: &Value) -> Result<RunningLoom, Failure> {
    let host = host::settle(HostDocument::from_json(&document.to_string())?)?;
    Ok(host.start().await?)
}

fn envelope(id: &str, record_type: &str, produced_by: &str, record: Value) -> Envelope {
    Envelope {
        input: None,
        id: id.to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: produced_by.to_string(),
        produced_at: 1_000,
        depends_on: Vec::new(),
        record,
    }
}

async fn post(client: &reqwest::Client, base: &str, envelope: &Envelope) -> Result<u16, Failure> {
    let posted = client
        .post(format!("{base}{RECORDS_PATH}"))
        .json(envelope)
        .send()
        .await?;
    Ok(posted.status().as_u16())
}

async fn poll(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
) -> Result<Vec<Envelope>, Failure> {
    Ok(client
        .get(format!("{base}{RECORDS_PATH}/{record_type}?since=0"))
        .send()
        .await?
        .json()
        .await?)
}

/// The records of `record_type` the loom at the address holds, as they stand.
async fn holds(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
) -> Result<Vec<Envelope>, Failure> {
    Ok(client
        .get(format!("{base}{HELD_PATH}/{record_type}"))
        .send()
        .await?
        .json()
        .await?)
}

/// Poll `record_type` at `base` until the record under `id` is in `state`,
/// and reply with it: a bounded wait.
async fn wait_for(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
    id: &str,
    state: &str,
) -> Result<Value, Failure> {
    let mut last = Value::Null;
    for _ in 0..TRIES {
        let held = holds(client, base, record_type).await?;
        if let Some(found) = held.into_iter().find(|envelope| envelope.id == id) {
            if found.record["state"] == state {
                return Ok(found.record);
            }
            last = found.record;
        }
        tokio::time::sleep(PAUSE).await;
    }
    Err(format!("{id} never reached {state:?}; it stands as {last}").into())
}

/// **`LOOM-host`.** A loom is served from a definition file with no Rust
/// type for it. The host document names the file; the manifest is the
/// definition's. A book with the votes passes the guard, the host runs the
/// leaf for the effect the way out names, and what the command printed is
/// held as a record of its own (`LOOM-input`): it produces a pick that
/// carries what the definition says, and the book it names, which reads a
/// field of it as its input, is being read. A book without the votes, and
/// one that does not say, wait for the timeout and are dropped. Stopped and
/// started again from the same data file, the loom still holds all of them.
#[tokio::test]
async fn looms_host_serves_a_loom_from_a_definition_file_with_no_rust_type() -> TestResult {
    let definition = Scratch::holding("club.json", CLUB)?;
    let data = Scratch::new("club.journal");
    let document = json!({
        "loom": definition.path(),
        "port": 0,
        "data": data.path(),
        "posted": { "book": "proposed" },
        "leaves": {
            "announce": {
                "command": "cat >/dev/null; echo '{\"title\": \"Middlemarch\", \"announced_to\": 12}'",
                "limit": "20s",
                "results": {
                    "announce-done": "announced",
                    "announce-failed": "unannounced"
                }
            }
        }
    });
    let loom = start(&document).await?;
    let base = loom.base_url().to_string();
    let client = reqwest::Client::new();

    let manifest: LoomManifest = client
        .get(format!("{base}{MANIFEST_PATH}"))
        .send()
        .await?
        .json()
        .await?;
    // The loom is named after its definition's file, without `.json`.
    let file = format!("loom-definition-file-{}-club", std::process::id());
    assert_eq!(manifest.name, file);
    assert_eq!(manifest.gate, "three votes, in time");
    assert_eq!(manifest.consumes, ["book", "announce-done"]);
    assert_eq!(manifest.produces, ["pick"]);

    // The state a sender writes is not read: every book is proposed.
    let books = [
        (
            "b-1",
            json!({ "title": "Middlemarch", "votes": 5, "state": "reading" }),
        ),
        ("b-2", json!({ "title": "Ulysses", "votes": 1 })),
        ("b-3", json!({ "title": "Emma" })),
    ];
    for (id, record) in books {
        let status = post(&client, &base, &envelope(id, "book", "members", record)).await?;
        assert_eq!(status, 201, "{id}");
    }
    let unknown = envelope("p-1", "poem", "members", json!({ "title": "Ode" }));
    assert_eq!(post(&client, &base, &unknown).await?, 422);

    let read = wait_for(&client, &base, "book", "b-1", "reading").await?;
    assert_eq!(read["title"], "Middlemarch");
    assert_eq!(read["votes"], 5);
    // Nothing of the announcement was copied onto the book.
    assert_eq!(read.get("announced_to"), None);
    // The book is reading because the result arrived: it is held, under
    // the ID of the effect it replies to and `::result`.
    let results = holds(&client, &base, "announce-done").await?;
    assert_eq!(results.len(), 1);
    let result = results[0].id.clone();
    assert!(result.starts_with("b-1::announce::"), "{result}");
    assert!(result.ends_with("::result"), "{result}");
    let told = wait_for(&client, &base, "announce-done", &result, "told").await?;
    assert_eq!(told["announced_to"], 12);
    let entered_at = told["entered_at"].as_u64().ok_or("no time of entry")?;

    let picks = poll(&client, &base, "pick").await?;
    assert_eq!(picks.len(), 1);
    assert!(
        picks[0].id.starts_with(&format!("{result}::pick::")),
        "{}",
        picks[0].id
    );
    assert_eq!(picks[0].depends_on, [result.as_str(), "b-1"]);
    assert_eq!(
        picks[0].record,
        json!({
            "title": "Middlemarch",
            "announced_to": 12,
            "club": "tuesday",
            "return_by": entered_at + 7 * 86_400_000,
        })
    );
    // The effect is the host's instruction, not a record served.
    assert!(poll(&client, &base, "announce").await?.is_empty());

    for id in ["b-2", "b-3"] {
        wait_for(&client, &base, "book", id, "dropped").await?;
    }

    loom.shutdown().await;
    let again = start(&document).await?;
    let held = holds(&client, again.base_url(), "book").await?;
    let states: Vec<(&str, &Value)> = held
        .iter()
        .map(|envelope| (envelope.id.as_str(), &envelope.record["state"]))
        .collect();
    assert_eq!(
        states,
        [
            ("b-1", &json!("reading")),
            ("b-2", &json!("dropped")),
            ("b-3", &json!("dropped")),
        ]
    );
    assert_eq!(poll(&client, again.base_url(), "pick").await?.len(), 1);
    let told = holds(&client, again.base_url(), "announce-done").await?;
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].record["state"], "told");
    Ok(())
}

/// **`LOOM-construct`.** A definition file is validated as a definition
/// built in Rust is, and a host that is told one that is not a loom does
/// not start: a file that is not there, a document with a key it does not
/// know, a way out that can never be taken, and an effect the host has no
/// leaf for are each refused, in words that say which.
#[tokio::test]
async fn looms_construct_definition_file_that_is_not_a_loom_does_not_start() -> TestResult {
    let refused = |document: Value| async move {
        match start(&document).await {
            Ok(_) => "the loom started".to_string(),
            Err(error) => error.to_string(),
        }
    };

    let absent = refused(json!({ "loom": "no/such/club.json", "port": 0 })).await;
    assert!(
        absent.starts_with("definition no/such/club.json: "),
        "{absent}"
    );

    let misspelt = Scratch::holding("misspelt.json", &CLUB.replace("entries", "starts_at"))?;
    let error = refused(json!({ "loom": misspelt.path(), "port": 0 })).await;
    assert!(error.contains("unknown field `starts_at`"), "{error}");

    let dead = CLUB.replace(
        r#""announced": { "move": [{ "go": "told" }] }"#,
        r#""announced": { "move": [{ "go": "told" }, { "after": "1s", "go": "dropped" }] }"#,
    );
    let dead = Scratch::holding("dead.json", &dead)?;
    let error = refused(json!({
        "loom": dead.path(),
        "port": 0,
        "leaves": { "announce": { "command": "cat" } }
    }))
    .await;
    assert!(
        error.contains("the way out to \"dropped\" can never be taken"),
        "{error}"
    );

    let definition = Scratch::holding("no-leaf.json", CLUB)?;
    let error = refused(json!({ "loom": definition.path(), "port": 0 })).await;
    assert!(
        error.contains("effect \"announce\" has no command"),
        "{error}"
    );
    assert!(error.contains("leaves/announce"), "{error}");
    Ok(())
}

/// The path of the checked-in document of an example definition.
fn checked_in(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/definitions")
        .join(format!("{name}.json"))
        .to_string_lossy()
        .into_owned()
}

/// The host documents of a dev loom and a ci loom that are each other's
/// upstream, each served from its checked-in definition file, on two ports
/// that were free a moment ago. Each needs the other's address first.
///
/// **`LOOM-entry`.** All that binds the two looms is here: the definition
/// files name no upstream.
fn dev_and_ci() -> Result<(Value, Value), Failure> {
    let dev_listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let ci_listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let dev_address = format!("http://{}", dev_listener.local_addr()?);
    let ci_address = format!("http://{}", ci_listener.local_addr()?);
    let dev = json!({
        "loom": checked_in("dev"),
        "port": dev_listener.local_addr()?.port(),
        "poll": "5ms",
        "posted": { "work-item": "queued", "work-result": "returned" },
        "upstreams": {
            ci_address: { "admission": "admitted", "rejection": "rejected" }
        }
    });
    let ci = json!({
        "loom": checked_in("ci"),
        "port": ci_listener.local_addr()?.port(),
        "poll": "5ms",
        "upstreams": { dev_address: { "candidate": "queued" } }
    });
    Ok((dev, ci))
}

/// Post the work item `wi-1`, and the result of the work on it, which names
/// it, to the dev loom at `base`.
async fn post_work(client: &reqwest::Client, base: &str) -> TestResult {
    let item = json!({
        "id": "wi-1",
        "kind": "fix",
        "red_tests": ["login"],
        "allowed_paths": ["src/"]
    });
    let result = Envelope {
        input: None,
        depends_on: vec!["wi-1".to_string()],
        ..envelope(
            "wi-1::result",
            "work-result",
            "runner::test",
            json!({
                "id": "wi-1",
                "red_tests": ["login"],
                "allowed_paths": ["src/"],
                "green_tests": ["login"],
                "changed_files": ["src/login.rs"],
                "branch": "work/wi-1",
                "head": "abc1234"
            }),
        )
    };
    assert_eq!(
        post(client, base, &envelope("wi-1", "work-item", "inbox", item)).await?,
        201
    );
    assert_eq!(post(client, base, &result).await?, 201);
    Ok(())
}

/// **`LOOM-entry`.** One definition file runs under two host documents with
/// different upstream addresses and no other change. Two dev looms are
/// served from the one checked-in dev file, each bound to a ci loom at an
/// address of its own; the two documents say the same but for the
/// addresses. Work posted to each reaches `done` by the admission of its
/// own ci loom and no other.
///
/// A binding is refused where it is wrong and nowhere else: the same file
/// under a document that binds a ci loom's `admission` to `leased`, which
/// the file does not name as an entry state, does not start, and the reason
/// names the upstream, the type and the state. Under a document that binds
/// nothing for what is posted, the loom starts and a posted work item is
/// refused, with the reason.
#[tokio::test]
async fn looms_entry_one_definition_file_runs_under_two_host_documents() -> TestResult {
    let (first, first_ci) = dev_and_ci()?;
    let (second, second_ci) = dev_and_ci()?;

    let said = |document: &Value| {
        let upstreams = document["upstreams"].as_object();
        let bound: Vec<Value> = upstreams
            .into_iter()
            .flatten()
            .map(|(_, bound)| bound.clone())
            .collect();
        (document["loom"].clone(), document["posted"].clone(), bound)
    };
    assert_eq!(said(&first), said(&second));
    assert_ne!(first["upstreams"], second["upstreams"]);

    let looms = [
        (start(&first).await?, start(&first_ci).await?),
        (start(&second).await?, start(&second_ci).await?),
    ];
    let client = reqwest::Client::new();
    for (dev, ci) in &looms {
        post_work(&client, dev.base_url()).await?;
        wait_for(&client, dev.base_url(), "work-item", "wi-1", "done").await?;
        let admissions = poll(&client, ci.base_url(), "admission").await?;
        assert_eq!(admissions.len(), 1);
        let held = holds(&client, dev.base_url(), "admission").await?;
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].produced_by, admissions[0].produced_by);
        assert_eq!(held[0].record["state"], "admitted");
    }

    let mut wrong = first.clone();
    wrong["port"] = json!(0);
    wrong["upstreams"] = json!({ "http://127.0.0.1:1/": { "admission": "leased" } });
    let error = match start(&wrong).await {
        Ok(_) => "the loom started".to_string(),
        Err(error) => error.to_string(),
    };
    assert_eq!(
        error,
        "upstream \"http://127.0.0.1:1\": \"admission\" records are bound to \"leased\", which the definition does not name as an entry state"
    );

    let unbound = start(&json!({ "loom": checked_in("dev"), "port": 0 })).await?;
    let item = envelope("wi-2", "work-item", "inbox", json!({ "id": "wi-2" }));
    let refused = client
        .post(format!("{}{RECORDS_PATH}", unbound.base_url()))
        .json(&item)
        .send()
        .await?;
    assert_eq!(refused.status().as_u16(), 422);
    let reason: Value = refused.json().await?;
    assert_eq!(
        reason["error"],
        "no entry state is bound for \"work-item\" records from posted"
    );
    assert!(
        holds(&client, unbound.base_url(), "work-item")
            .await?
            .is_empty()
    );
    Ok(())
}

/// **`LOOM-weave-cycle`** / **`LOOM-host`.** The dev and ci looms, each
/// served from its checked-in definition file and so with no Rust type
/// between them, are each other's upstream under host documents of their
/// own: a work item and the result of the work on it go in at the dev loom,
/// the ci loom admits the candidate that comes out, and the admission
/// brings the work item to `done`.
#[tokio::test]
async fn looms_weave_dev_and_ci_from_definition_files_bring_work_to_done() -> TestResult {
    let (dev, ci) = dev_and_ci()?;
    let dev = start(&dev).await?;
    let ci = start(&ci).await?;
    let client = reqwest::Client::new();
    let base = dev.base_url();
    post_work(&client, base).await?;

    let done = wait_for(&client, base, "work-item", "wi-1", "done").await?;
    assert_eq!(done.get("head"), None);
    assert_eq!(done["red_tests"], json!(["login"]));
    let returned = wait_for(&client, base, "work-result", "wi-1::result", "candidate").await?;
    assert_eq!(returned["head"], "abc1234");

    let leases = poll(&client, base, "lease").await?;
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0].record["id"], "wi-1");
    assert_eq!(leases[0].record["red_tests"], json!(["login"]));
    assert!(leases[0].record["lease_expiry"].is_u64());
    // The work item never said its repository, so the lease does not either.
    assert!(leases[0].record.get("repository").is_none());

    let candidates = poll(&client, base, "candidate").await?;
    assert_eq!(
        candidates[0].record,
        json!({
            "id": "wi-1",
            "state": "queued",
            "merge_ok": true,
            "type_ok": true,
            "lint_ok": true,
            "branch": "work/wi-1",
            "head": "abc1234",
        })
    );
    let admissions = poll(&client, ci.base_url(), "admission").await?;
    assert_eq!(admissions.len(), 1);
    assert!(
        candidates[0].id.starts_with("wi-1::result::candidate::"),
        "{}",
        candidates[0].id
    );
    assert_eq!(admissions[0].depends_on, [candidates[0].id.as_str()]);
    assert_eq!(admissions[0].record["state"], "admitted");
    Ok(())
}
