//! What an adapter hears (decision 0046), said by the host every place
//! runs: the laptop's and the Worker's alike.
//!
//! Each adapter of a threading says what it hears, and is told only that:
//! `trace`, the six events the stol says of a record; one of the six, by
//! its type; or a name a way out of the weave says, told as
//! `stol.record.said`. A name an adapter hears that no way out says stops
//! the host's start.

use std::error::Error;

use serde_json::{Value, json};
use stol_engine::MemoryStore;
use stol_engine::construct::Stol;
use stol_engine::define::Weave;
use stol_host::event::{Kind, LOG_KEEP};
use stol_host::host::{End, Host, Ran, Told, heard, placed, reasons};
use stol_host::request::Request;
use stol_host::serve::WeaveId;
use stol_host::threading::{Adapter, Threading};

type TestResult = Result<(), Box<dyn Error>>;

/// The weave decision 0046, point 5, writes, with one name `says` defines
/// that no way out says.
const ASKING: &str = r#"{
  "weavecode": 0.1,
  "says": { "answered": ["model"], "refused": ["reason"], "kept": [] },
  "start": "asking",
  "state": {
    "asking": {
      "take": "ask",
      "move": [
        { "completed": "done",   "say": "answered" },
        { "failed":    "broken", "say": "refused" }
      ]
    },
    "done": {}, "broken": {}
  }
}"#;

/// The adapters `hears` lists, one an adapter, each at its own address.
fn adapters(hears: &[Value]) -> Result<Vec<Adapter>, Box<dyn Error>> {
    let adapters: Vec<Value> = hears
        .iter()
        .enumerate()
        .map(|(at, hears)| json!({ "url": format!("https://{at}.test"), "hears": hears }))
        .collect();
    Ok(Threading::from_json(&json!({ "adapters": adapters }).to_string())?.adapters)
}

/// The stol [`ASKING`] makes.
fn stol() -> Result<Stol<Value>, Box<dyn Error>> {
    let parts = Weave::from_json(ASKING)?
        .parts::<Value, ()>("asking")
        .map_err(reasons)?;
    Ok(placed(parts, "https://stol.test")?)
}

/// **`STOL-hears`.** Decision 0046, points 6 and 12. A record answered is
/// said `answered`, and that is told to the adapters that hear `answered`
/// and to no other: not to one that hears `refused`, nor to one that hears
/// the trace. The six go to the adapters that hear `trace`, or hear their
/// type, and never to one that hears only a name.
#[test]
fn stol_hears_answered_is_told_only_to_the_adapters_that_hear_it() -> TestResult {
    let adapters = adapters(&[
        json!(["answered"]),
        json!(["refused"]),
        json!(["trace"]),
        json!(["stol.record.moved", "answered"]),
    ])?;
    let told = Told {
        weave: WeaveId::of("asking", ASKING.as_bytes()),
        written: Some(ASKING.to_string()),
        token: None,
        adapters,
        log_keep: LOG_KEEP,
    };
    let mut host: Host<Value, MemoryStore<Value>> = Host::new(stol()?, MemoryStore::new(), told);
    let mut post = Request::post("/records", json!({ "q": "why?" }).to_string());
    post.idempotency_key = Some("\"a\"".to_string());
    host.fetch(&post, 1_000);
    let commands = host.commands();
    let [command] = commands.as_slice() else {
        return Err(format!("{commands:?}").into());
    };
    let ran = Ran {
        end: End::Status(0),
        stdout: json!({ "q": "why?", "model": "m" })
            .to_string()
            .into_bytes(),
        stderr: Vec::new(),
        timed_out: false,
    };
    let (kept, _) = host.command_ended(command.number, &ran, 2_000);
    assert_eq!(kept, Ok(()));

    let deliveries = host.deliveries();
    let told: Vec<(Kind, Vec<usize>)> = deliveries
        .iter()
        .map(|delivery| (delivery.event.kind, delivery.to.clone()))
        .collect();
    assert_eq!(
        told,
        [
            (Kind::Posted, vec![2]),
            (Kind::Started, vec![2]),
            (Kind::Ended, vec![2]),
            (Kind::Moved, vec![2, 3]),
            (Kind::Said, vec![0, 3]),
        ]
    );
    let said: Value = serde_json::from_str(&deliveries[4].body)?;
    assert_eq!(said["data"]["say"], "answered");
    Ok(())
}

/// **`STOL-hears`.** Decision 0046, point 12. A host does not start with
/// an adapter that hears a name no way out of its weave says, a name
/// `says` defines and none says among them; the words name the adapter
/// and the name. `trace`, the six types and the names said are all heard.
#[test]
fn stol_hears_a_name_no_way_out_says_stops_the_start() -> TestResult {
    let stol = stol()?;
    let good = adapters(&[
        json!(["trace"]),
        json!(["stol.record.gone", "refused"]),
        json!(["answered"]),
    ])?;
    assert_eq!(heard(&stol, &good), Ok(()));
    assert_eq!(heard(&stol, &[]), Ok(()));

    let bad = adapters(&[json!(["trace"]), json!(["answerd", "kept"])])?;
    assert_eq!(
        heard(&stol, &bad),
        Err(
            "adapter https://1.test: it hears \"answerd\", which no way out of the weave says; an adapter hears \"trace\", one of the six types, or a name a way out says; \
             adapter https://1.test: it hears \"kept\", which no way out of the weave says; an adapter hears \"trace\", one of the six types, or a name a way out says"
                .to_string()
        )
    );
    Ok(())
}
