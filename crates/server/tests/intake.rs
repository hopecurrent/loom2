//! The intake example, `examples/intake`, taken through on the native host.
//!
//! **`LOOM-verb`** / **`LOOM-take`** / **`LOOM-query`** / **`LOOM-gone`** /
//! **`LOOM-side-channel`.** The loom is started from the example's
//! `intake.json` and a host document that binds each command name to a
//! stub: a small script that reads the record on its standard input and
//! prints what its verb needs, with no network and no model. Ideas and
//! rulings are posted over HTTP, and the test reads where each is held.
//!
//! One length is changed: `waiting` asks again after an hour in the file,
//! and after [`AGAIN`] here, so that an idea that waits is asked again
//! while the test runs. Nothing the test checks hangs on that length: an
//! idea asks until a ruling is kept, however often that is.

use std::error::Error;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

use loom_core::Envelope;
use loom_server::command::Leaves;
use loom_server::host;
use loom_server::http::{HELD_PATH, RECORDS_PATH};
use loom_server::weave::RunningLoom;
use serde_json::{Value, json};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// How long an idea in `waiting` waits before it asks again, here.
const AGAIN: &str = "10ms";

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 4_000;
const PAUSE: Duration = Duration::from_millis(5);

/// The example's folder.
fn example() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/intake")
}

/// A folder in the temporary directory, of its own in this process,
/// removed when dropped: the stubs, what they keep, the definition and the
/// host document.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self, Failure> {
        let folder = format!("loom-intake-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("stubs"))?;
        Ok(Self(path))
    }

    /// The path of `name` in the folder.
    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// The path of `name` in the folder, quoted for `sh`.
    fn quoted(&self, name: &str) -> String {
        format!("'{}'", self.at(name).display())
    }

    /// How many lines the file `name` in the folder has; none when there
    /// is no file.
    fn lines(&self, name: &str) -> usize {
        std::fs::read_to_string(self.at(name)).map_or(0, |said| said.lines().count())
    }

    /// The file `stubs/<name>`, a script that runs `body`.
    fn stub(&self, name: &str, body: &str) -> TestResult {
        let path = self.at("stubs").join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        Ok(())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The example's definition, with `waiting` asking again after [`AGAIN`]
/// where the file says an hour.
fn definition() -> Result<Value, Failure> {
    let json = std::fs::read_to_string(example().join("intake.json"))?;
    let mut document: Value = serde_json::from_str(&json)?;
    let again = &mut document["state"]["waiting"]["move"][0]["after"];
    assert_eq!(*again, json!("1h"), "waiting asks again after an hour");
    *again = json!(AGAIN);
    Ok(document)
}

/// Write the stubs for the five commands into `scratch`, keeping what
/// they say in it:
///
/// - `check` fails an idea whose text says `short`.
/// - `review` adds `verdict`: `clean` to an idea revised once, `comments`
///   to a `vague` one, `conflict` to one with a `secret`, else `clean`.
/// - `revise` marks that it ran, and prints the idea revised, `round` 1.
/// - `ruled` marks each ask; with no ruling kept it fails, else it prints
///   whether a ruling kept allows.
/// - `remember` keeps a ruling that names an angle, and fails one that
///   names none.
fn stubs(scratch: &Scratch) -> TestResult {
    scratch.stub("check", "case \"$(cat)\" in *short*) exit 1 ;; esac")?;
    scratch.stub(
        "review",
        "record=$(cat)
case \"$record\" in
  *'\"round\"'*) verdict=clean ;;
  *vague*) verdict=comments ;;
  *secret*) verdict=conflict ;;
  *) verdict=clean ;;
esac
printf '%s\\n' \"$record\" | sed \"s/}\\$/,\\\"verdict\\\":\\\"$verdict\\\"}/\"",
    )?;
    scratch.stub(
        "revise",
        &format!(
            "cat > /dev/null; echo >> {}
printf '%s\\n' '{{\"text\":\"a vague idea, done when a test shows it\",\"round\":1}}'",
            scratch.quoted("revised")
        ),
    )?;
    scratch.stub(
        "ruled",
        &format!(
            "cat > /dev/null; echo >> {asks}
[ -f {rulings} ] || exit 1
if grep -q '\"allow\":true' {rulings}; then echo '{{\"allow\": true}}'; else echo '{{\"allow\": false}}'; fi",
            asks = scratch.quoted("asks"),
            rulings = scratch.quoted("rulings"),
        ),
    )?;
    scratch.stub(
        "remember",
        &format!(
            "ruling=$(cat)
case \"$ruling\" in
  *'\"angle\"'*) printf '%s\\n' \"$ruling\" >> {} ;;
  *) exit 1 ;;
esac",
            scratch.quoted("rulings")
        ),
    )?;
    Ok(())
}

/// Start the intake loom in `scratch` on a random localhost port: its
/// definition as [`definition`] writes it, and a host document that binds
/// each command name to its stub.
async fn start(scratch: &Scratch) -> Result<RunningLoom, Failure> {
    stubs(scratch)?;
    let loom = scratch.at("intake.json");
    std::fs::write(&loom, serde_json::to_string(&definition()?)?)?;
    let leaves: serde_json::Map<String, Value> = ["check", "review", "revise", "ruled", "remember"]
        .into_iter()
        .map(|name| {
            let command = format!("'{}'", scratch.at("stubs").join(name).display());
            (name.to_string(), json!({ "command": command }))
        })
        .collect();
    let document = json!({
        "loom": loom.display().to_string(),
        "port": 0,
        "leaves": leaves,
    });
    let path = scratch.at("host.json");
    std::fs::write(&path, serde_json::to_string(&document)?)?;
    let settled = host::settle(host::read(&path)?)?;
    Ok(settled.start().await?)
}

/// An envelope of type `kind`, `id`, holding `record`.
fn envelope(kind: &str, id: &str, record: Value) -> Envelope {
    Envelope {
        id: id.to_string(),
        envelope_type: kind.to_string(),
        schema_version: 1,
        produced_by: "owner".to_string(),
        produced_at: 1_000,
        depends_on: Vec::new(),
        record,
    }
}

/// An idea, `id`, that says `text`.
fn idea(id: &str, text: &str) -> Envelope {
    envelope("idea", id, json!({ "text": text }))
}

/// A ruling, `id`, holding `record`.
fn ruling(id: &str, record: Value) -> Envelope {
    envelope("ruling", id, record)
}

/// The loom at `base`, and a client to ask it with.
struct Asking {
    client: reqwest::Client,
    base: String,
}

impl Asking {
    fn of(loom: &RunningLoom) -> Self {
        Self {
            client: reqwest::Client::new(),
            base: loom.base_url().to_string(),
        }
    }

    /// Post `envelope`, to the state `state` names, or to the start.
    async fn post(&self, envelope: &Envelope, state: Option<&str>) -> TestResult {
        let query = state.map(|state| format!("?state={state}"));
        let posted = self
            .client
            .post(format!(
                "{}{RECORDS_PATH}{}",
                self.base,
                query.unwrap_or_default()
            ))
            .json(envelope)
            .send()
            .await?;
        assert_eq!(posted.status().as_u16(), 201);
        Ok(())
    }

    /// Each record of type `kind` the loom holds, by its ID: of what
    /// `GET /held` serves, those that arrived as that type.
    async fn held(&self, kind: &str) -> Result<Vec<(String, Value)>, Failure> {
        let held: Vec<Envelope> = self
            .client
            .get(format!("{}{HELD_PATH}", self.base))
            .send()
            .await?
            .json()
            .await?;
        let mut held: Vec<(String, Value)> = held
            .into_iter()
            .filter(|envelope| envelope.envelope_type == kind)
            .map(|envelope| (envelope.id, envelope.record))
            .collect();
        held.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(held)
    }

    /// The state of each record of type `kind` the loom holds, by its ID.
    async fn states(&self, kind: &str) -> Result<Vec<(String, String)>, Failure> {
        Ok(self
            .held(kind)
            .await?
            .into_iter()
            .map(|(id, record)| {
                let state = record["state"].as_str().unwrap_or_default().to_string();
                (id, state)
            })
            .collect())
    }

    /// Wait until the records of type `kind` are held in `wanted`, by ID;
    /// what is held then.
    async fn settled(
        &self,
        kind: &str,
        wanted: &[(&str, &str)],
    ) -> Result<Vec<(String, Value)>, Failure> {
        let wanted: Vec<(String, String)> = wanted
            .iter()
            .map(|(id, state)| ((*id).to_string(), (*state).to_string()))
            .collect();
        for _ in 0..TRIES {
            if self.states(kind).await? == wanted {
                return self.held(kind).await;
            }
            tokio::time::sleep(PAUSE).await;
        }
        let held = self.states(kind).await?;
        Err(format!("never held as {wanted:?}: held as {held:?}").into())
    }
}

/// Wait until `done` holds.
async fn until(done: impl Fn() -> bool) -> TestResult {
    for _ in 0..TRIES {
        if done() {
            return Ok(());
        }
        tokio::time::sleep(PAUSE).await;
    }
    Err("it never came to pass".into())
}

/// **`LOOM-verb`** / **`LOOM-take`.** An idea that passes `check` is
/// reviewed, and one `review` finds clean is accepted, the verdict it
/// printed kept on it; an idea that fails `check` is returned, and never
/// reviewed.
#[tokio::test]
async fn looms_verb_intake_accepts_a_clean_idea_and_returns_a_short_one() -> TestResult {
    let scratch = Scratch::new("accepted")?;
    let loom = start(&scratch).await?;
    let asking = Asking::of(&loom);

    asking
        .post(&idea("i-clean", "a clean idea of some length"), None)
        .await?;
    asking.post(&idea("i-short", "short"), None).await?;
    let held = asking
        .settled("idea", &[("i-clean", "accepted"), ("i-short", "returned")])
        .await?;
    assert_eq!(held[0].1["verdict"], "clean");
    assert_eq!(held[1].1.get("verdict"), None, "{:?}", held[1]);
    loom.shutdown().await;
    Ok(())
}

/// **`LOOM-take`** / **`LOOM-verb`.** An idea `review` comments on is
/// revised: `revise` prints it again, and the loom keeps what it printed
/// in place of the idea, which goes back to the start under its own ID,
/// is reviewed again, and is accepted.
#[tokio::test]
async fn looms_take_intake_revises_an_idea_and_takes_it_back_to_the_start() -> TestResult {
    let scratch = Scratch::new("revised")?;
    let loom = start(&scratch).await?;
    let asking = Asking::of(&loom);

    asking.post(&idea("i-vague", "a vague idea"), None).await?;
    let mut held = asking.settled("idea", &[("i-vague", "accepted")]).await?;
    // The time it entered its state is the host's, and no part of this.
    if let Some(fields) = held[0].1.as_object_mut() {
        fields.remove("entered_at");
    }
    assert_eq!(
        held[0].1,
        json!({
            "text": "a vague idea, done when a test shows it",
            "round": 1,
            "verdict": "clean",
            "state": "accepted",
        })
    );
    assert_eq!(scratch.lines("revised"), 1);
    loom.shutdown().await;
    Ok(())
}

/// **`LOOM-query`** / **`LOOM-side-channel`** / **`LOOM-verb`.** An idea
/// in conflict is asked about: `ruled` has no ruling yet and fails, so the
/// idea waits, and asks again. A ruling sent to the state `ruling` is
/// placed there, not at the start, and `remember` keeps it; the idea's
/// next ask reads the ruling's `allow` from what `ruled` printed, and the
/// idea is accepted. What `ruled` printed is not kept on the idea.
#[tokio::test]
async fn looms_query_intake_asks_until_a_ruling_sent_to_ruling_allows_it() -> TestResult {
    let scratch = Scratch::new("ruled")?;
    let loom = start(&scratch).await?;
    let asking = Asking::of(&loom);

    asking
        .post(&idea("i-secret", "keep the secret in a file"), None)
        .await?;
    // Asked once, with no ruling: the idea waits.
    until(|| scratch.lines("asks") >= 1).await?;
    assert_eq!(asking.held("ruling").await?, []);

    let allows = json!({ "angle": "security", "word": "secret", "allow": true });
    asking
        .post(&ruling("r-allows", allows), Some("ruling"))
        .await?;
    asking
        .settled("ruling", &[("r-allows", "remembered")])
        .await?;
    let held = asking.settled("idea", &[("i-secret", "accepted")]).await?;
    assert_eq!(held[0].1["verdict"], "conflict");
    assert_eq!(held[0].1.get("allow"), None, "{:?}", held[0]);
    // It asked before the ruling, waited, and asked again after.
    assert!(scratch.lines("asks") >= 2);
    loom.shutdown().await;
    Ok(())
}

/// **`LOOM-gone`** / **`LOOM-side-channel`.** `ruling` has a passed way
/// out and no failed one: a ruling `remember` cannot keep is held no
/// longer, and a ruling it kept is remembered.
#[tokio::test]
async fn looms_gone_intake_lets_go_of_a_ruling_remember_cannot_keep() -> TestResult {
    let scratch = Scratch::new("gone")?;
    let loom = start(&scratch).await?;
    let asking = Asking::of(&loom);

    let kept = json!({ "angle": "security", "word": "secret", "allow": false });
    asking.post(&ruling("r-kept", kept), Some("ruling")).await?;
    let unkept = json!({ "word": "secret", "allow": true });
    asking
        .post(&ruling("r-unkept", unkept), Some("ruling"))
        .await?;
    asking
        .settled("ruling", &[("r-kept", "remembered")])
        .await?;
    assert_eq!(scratch.lines("rulings"), 1);
    loom.shutdown().await;
    Ok(())
}

/// **`LOOM-side-channel`.** The example's own host document lists nothing
/// for `ruling`: it names the definition, and each
/// command is the file of its name in `leaves/` beside it.
#[test]
fn looms_side_channel_intake_host_document_declares_nothing() -> TestResult {
    let settled = host::settle(host::read(&example().join("host.json"))?)?;
    assert_eq!(settled.loom, "intake.json");
    assert_eq!(settled.leaves, Leaves::none());
    for name in ["check", "review", "revise", "ruled", "remember"] {
        assert!(example().join("leaves").join(name).is_file(), "{name}");
    }
    Ok(())
}
