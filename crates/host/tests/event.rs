//! The events a host says, as CloudEvents, and the adapters a threading
//! lists to be told them.
//!
//! The spec has no requirement id for events yet: each test cites decision
//! 0025, points 1, 2 and 5, and its "Read without asking".

use std::error::Error;
use std::path::PathBuf;

use serde_json::{Value, json};
use stol_engine::step::{Ending, Said};
use stol_engine::{Carry, Gone, Line, Moved, Reason, Started, Stepped, Verb};
use stol_host::event::{
    CUT, Event, Kind, LOG_KEEP, RECORD_KEEP, gone_line, kept_end, label, rfc3339,
};
use stol_host::threading::{Adapter, AdapterTo, Heard, Threading};

type TestResult = Result<(), Box<dyn Error>>;

/// The example events in `adapters/examples.jsonl`: one of each of the six,
/// then six that carry fields of their record (decision 0039), two of
/// them said by a way out (decision 0046).
fn examples() -> Result<Vec<Value>, Box<dyn Error>> {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../adapters/examples.jsonl");
    let text = std::fs::read_to_string(file)?;
    Ok(text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?)
}

/// `event` as the JSON `to_json` writes, with the example's ID and source,
/// its `time` left out to be compared on its own.
fn written(event: &Event, example: &Value) -> Result<Value, Box<dyn Error>> {
    let id = example["id"].as_str().ok_or("no id")?;
    let mut json: Value = serde_json::from_str(&event.to_json("issues", id, 0))?;
    json["time"] = example["time"].clone();
    Ok(json)
}

/// The six examples that carry fields of their record (decision 0039): a
/// `posted`, two `moved` of a way out that says `answered`, each followed
/// by its `said` (decision 0046), and an `ended` whose named fields were
/// past 16 KiB.
fn carrying() -> Result<Vec<Event>, Box<dyn Error>> {
    let fields = |value: Value| match value {
        Value::Object(map) => Ok(map),
        _ => Err("not an object"),
    };
    let answered = |id: &str, trace: Value, said: Value| -> Result<[Event; 2], Box<dyn Error>> {
        let moved = Moved {
            id: id.to_string(),
            from: "asking".to_string(),
            to: "answered".to_string(),
            reason: Reason::Completed,
            record: fields(trace)?,
            said: Some(Said {
                name: "answered".to_string(),
                record: fields(said)?,
            }),
        };
        let said = Event::said(&moved).ok_or("the way out says nothing")?;
        Ok([Event::moved(&moved), said])
    };
    let mut ended = Event::ended("issue-5", "asking", &Line::from("./ask"), 2_100);
    ended.data.exit = Some(0);
    ended.data.stderr = Some(String::new());
    let long = fields(json!({ "text": "x".repeat(RECORD_KEEP) }))?;
    let mut carrying = vec![
        Event::posted("issue-3", "asking").carrying(fields(json!({ "repo": "a/b", "issue": 7 }))?),
    ];
    carrying.extend(answered(
        "issue-3",
        json!({ "repo": "a/b", "issue": 7 }),
        json!({ "model": "m", "usage": { "in": 4100, "out": 310 } }),
    )?);
    carrying.extend(answered(
        "issue-4",
        json!({ "repo": "a/b", "issue": 8 }),
        json!({ "model": "m", "usage": { "in": 900, "out": 120 } }),
    )?);
    carrying.push(ended.carrying(long));
    Ok(carrying)
}

/// Decision 0025, points 1 and "Read without asking". Each of the six
/// events is built with the attributes and the `data` fields
/// `adapters/examples.jsonl` holds for its type, and no others: the file
/// `adapters/clickhouse/migrations` reads is the file a host writes.
#[test]
fn decision_0025_each_event_is_the_example_of_its_type() -> TestResult {
    let line = Line::from("work");
    let mut ended = Event::ended("issue-1", "open", &line, 3_500);
    ended.data.exit = Some(1);
    ended.data.stderr = Some("[cut]\nline one\nfailed: \"no\" tests".to_string());
    let built = [
        Event::posted("issue-1", "open"),
        Event::refused("issue-2", "the record names no title"),
        Event::started("issue-1", "open", &line),
        ended,
        Event::moved(&Moved {
            id: "issue-1".to_string(),
            from: "open".to_string(),
            to: "failed".to_string(),
            reason: Reason::Failed,
            record: Default::default(),
            said: None,
        }),
        Event::gone(&Gone {
            id: "issue-1".to_string(),
            from: "failed".to_string(),
            reason: Reason::Gone,
            record: Default::default(),
        }),
    ];
    let mut built = built.to_vec();
    built.extend(carrying()?);
    let examples = examples()?;
    assert_eq!(examples.len(), built.len());
    for (event, example) in built.iter().zip(&examples) {
        assert_eq!(&written(event, example)?, example);
    }
    let types: Vec<&str> = built[..6]
        .iter()
        .map(|event| event.kind.type_name())
        .collect();
    let all: Vec<&str> = Kind::ALL.iter().map(|kind| kind.type_name()).collect();
    assert_eq!(
        types,
        [all[0], all[1], all[4], all[5], all[2], all[3]],
        "one of each"
    );
    Ok(())
}

/// Decision 0025, "Read without asking". An event is written on one line,
/// its attributes in the order the decision names them, `time` RFC 3339 in
/// UTC to the millisecond.
#[test]
fn decision_0025_an_event_is_one_line_in_order() {
    let json = Event::posted("7", "new").to_json("desk", "a-1", 1_765_357_205_501);
    assert_eq!(
        json,
        r#"{"specversion":"1.0","id":"a-1","source":"desk","type":"stol.record.posted","time":"2025-12-10T09:00:05.501Z","subject":"7","data":{"to":"new","reason":"Posted"}}"#
    );
}

/// Decision 0025, "Read without asking": `time` is RFC 3339, from Unix
/// milliseconds, across the epoch, a leap day and a century.
#[test]
fn decision_0025_time_is_rfc3339_in_utc() {
    assert_eq!(rfc3339(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(rfc3339(951_782_400_000), "2000-02-29T00:00:00.000Z");
    assert_eq!(rfc3339(1_709_251_199_999), "2024-02-29T23:59:59.999Z");
    assert_eq!(rfc3339(4_102_444_800_000), "2100-01-01T00:00:00.000Z");
    assert_eq!(rfc3339(1_796_860_800_007), "2026-12-10T00:00:00.007Z");
}

/// Decision 0025, point 5. What is kept of a command's stderr is its end,
/// 8 KB when the threading says nothing; one that was cut says so, and a
/// character cut in two is dropped.
#[test]
fn decision_0025_stderr_keeps_its_end_and_says_it_was_cut() {
    assert_eq!(LOG_KEEP, 8_192);
    assert_eq!(kept_end(b"short\n", LOG_KEEP), "short");
    assert_eq!(kept_end(b"", LOG_KEEP), "");
    assert_eq!(kept_end(b"first\nlast", 4), format!("{CUT}last"));
    // "é" is two bytes: keeping three of "aéb" cuts nothing in two; two cut
    // the "é", which is dropped.
    assert_eq!(kept_end("aéb".as_bytes(), 3), format!("{CUT}éb"));
    assert_eq!(kept_end("aéb".as_bytes(), 2), format!("{CUT}b"));
}

/// Decision 0025, "A reason is one of". The host says `TimedOut` for a
/// command it killed at its limit: in its ending, and in a move the step
/// said `Failed`; any other move keeps its reason.
#[test]
fn decision_0025_timed_out_is_the_hosts_word() {
    let line = Line::List(vec!["./check".to_string(), "--all".to_string()]);
    let ended = Event::ended("1", "checking", &line, 1_000).timed_out();
    assert_eq!(ended.data.reason, Some(Reason::TimedOut));
    assert_eq!(ended.data.command.as_deref(), Some("./check --all"));
    let moved = |reason| {
        Event::moved(&Moved {
            id: "1".to_string(),
            from: "checking".to_string(),
            to: "parked".to_string(),
            reason,
            record: Default::default(),
            said: None,
        })
        .timed_out()
        .data
        .reason
    };
    assert_eq!(moved(Reason::Failed), Some(Reason::TimedOut));
    assert_eq!(moved(Reason::After), Some(Reason::After));
    let started = Event::started("1", "checking", &line).timed_out();
    assert_eq!(started.data.reason, None);
}

/// Decision 0034, point 6, with decision 0025, point 1, and **`STOL-say`**.
/// The events a step makes are said in one order on every host: each
/// move, each followed by what its way out said (decision 0046), then each
/// record gone, then each command started; what arrived is not among them.
#[test]
fn decision_0034_point_6_a_step_makes_its_events_in_one_order() {
    let line = Line::from("work");
    let stepped = Stepped {
        started: vec![Started {
            number: 7,
            id: "b".to_string(),
            state: "working".to_string(),
            verb: Verb::Run,
            line: line.clone(),
            record: Value::Null,
        }],
        outcomes: Vec::new(),
        moved: vec![Moved {
            id: "b".to_string(),
            from: "open".to_string(),
            to: "working".to_string(),
            reason: Reason::Failed,
            record: Default::default(),
            said: Some(Said {
                name: "taken".to_string(),
                record: Default::default(),
            }),
        }],
        gone: vec![Gone {
            id: "a".to_string(),
            from: "done".to_string(),
            reason: Reason::Gone,
            record: Default::default(),
        }],
        shown: Vec::new(),
        wake: None,
    };
    let said = Event::stepped(&stepped, &Carry::default());
    assert_eq!(
        said,
        vec![
            Event::moved(&stepped.moved[0]),
            Event::said(&stepped.moved[0]).unwrap_or_else(|| Event::moved(&stepped.moved[0])),
            Event::gone(&stepped.gone[0]),
            Event::started("b", "working", &line),
        ]
    );
    assert_eq!(said[1].kind, Kind::Said);
    assert_eq!(said[1].data.say.as_deref(), Some("taken"));
    assert_eq!(said[1].data.reason, None);
    // A move keeps the reason the step says.
    assert_eq!(said[0].data.reason, Some(Reason::Failed));
    let none = Stepped {
        started: Vec::new(),
        outcomes: Vec::new(),
        moved: Vec::new(),
        gone: Vec::new(),
        shown: Vec::new(),
        wake: Some(5),
    };
    assert!(Event::stepped(&none, &Carry::default()).is_empty());
}

/// Decision 0034, point 6, with decision 0025, points 1 and 5. A command's
/// ending is said as the record's log is told it: its exit and the kept end
/// of its stderr; with the host's words when it has no exit to tell; and
/// `TimedOut` when it ran past its limit.
#[test]
fn decision_0034_point_6_an_ending_is_said_as_the_log_is_told() {
    let line = Line::from("work");
    let ran = Ending {
        exit: Some(1),
        ..Ending::default()
    }
    .stderr(b"first\nlast", 4);
    let told = Event::ending("1", "working", &line, 250, &ran, None);
    let mut expected = Event::ended("1", "working", &line, 250);
    expected.data.exit = Some(1);
    expected.data.stderr = Some(format!("{CUT}last"));
    assert_eq!(told, expected);

    let killed = Ending {
        timed_out: true,
        ..Ending::default()
    };
    let words = Some("ran past its limit".to_string());
    let told = Event::ending("1", "working", &line, 600_000, &killed, words.clone());
    assert_eq!(told.data.reason, Some(Reason::TimedOut));
    assert_eq!(told.data.message, words);
    assert_eq!((told.data.exit, told.data.stderr), (None, None));

    let lost = Some("the container was lost".to_string());
    let told = Event::ending("1", "working", &line, 9, &Ending::default(), lost.clone());
    assert_eq!(told.data.reason, None);
    assert_eq!(told.data.message, lost);
    assert_eq!(told.data.duration_ms, Some(9));
}

/// `STOL-gone`. A record that is gone is one line, with the state it left,
/// the same on every host (decision 0034, point 6).
#[test]
fn stol_gone_is_one_line_with_the_state_it_left() {
    let gone = Gone {
        id: "a".to_string(),
        from: "done".to_string(),
        reason: Reason::Gone,
        record: Default::default(),
    };
    assert_eq!(
        gone_line(&gone),
        r#"stol: a record left "done" for nowhere and is gone"#
    );
}

/// Decision 0031, point 2. An address is called up to its query, which may
/// hold a key; one with none is called whole.
#[test]
fn decision_0031_point_2_an_address_is_called_up_to_its_query() {
    assert_eq!(
        label("https://example.com/in?key=q"),
        "https://example.com/in"
    );
    assert_eq!(label("https://example.com/in"), "https://example.com/in");
    assert_eq!(label("?only"), "");
}

/// Decision 0025, point 2. An event type is one of the six, by its name.
#[test]
fn decision_0025_kinds_are_named_by_their_type() {
    for kind in Kind::ALL {
        assert_eq!(Kind::of_type(kind.type_name()), Some(kind));
    }
    assert_eq!(Kind::of_type("stol.record.posted"), Some(Kind::Posted));
    assert_eq!(Kind::of_type("stol.record.lost"), None);
}

/// The document `adapters` writes, or the error reading it gives.
fn read(adapters: &str) -> Result<Threading, String> {
    Threading::from_json(&format!(
        r#"{{ "weave": "a.json", "adapters": {adapters} }}"#
    ))
    .map_err(|error| error.to_string())
}

/// Decision 0031, point 2. An adapter's `url` is a string, or
/// `{ "env": "NAME" }`, read as a header's value is read; one not set is
/// said by its name. An adapter is called by its variable, never by the
/// address it holds; one written out is called by its address up to its
/// query, as before: as `label` calls an address (finding 120).
#[test]
fn decision_0031_point_2_an_adapters_address_may_be_read_from_a_variable() -> TestResult {
    let document = read(
        r#"[
          { "url": { "env": "CLICKHOUSE_URL" }, "hears": ["trace"] },
          { "url": "https://example.com/in?key=q", "hears": ["trace"] },
          { "command": "adapters/append-to-file", "hears": ["trace"] }
        ]"#,
    )?;
    let [named, written, command] = document.adapters.as_slice() else {
        return Err(format!("{:?}", document.adapters).into());
    };
    let address = "https://ch.example.com:8443/?query=INSERT";
    let lookup = |name: &str| (name == "CLICKHOUSE_URL").then(|| address.to_string());
    assert_eq!(named.url(lookup)?, Some(address.to_string()));
    assert_eq!(named.label(), "$CLICKHOUSE_URL");
    assert!(named.hides_its_address());
    assert_eq!(
        named.url(|_| None),
        Err(
            "the environment variable CLICKHOUSE_URL is not set, and the address is read from it"
                .to_string()
        )
    );
    assert!(named.url(|_| Some(String::new())).is_err());
    assert_eq!(
        written.url(|_| None)?,
        Some("https://example.com/in?key=q".to_string())
    );
    assert_eq!(written.label(), "https://example.com/in");
    assert_eq!(written.label(), label("https://example.com/in?key=q"));
    assert!(!written.hides_its_address());
    assert_eq!(command.url(|_| None)?, None);
    assert_eq!(command.label(), "adapters/append-to-file");
    assert!(!command.hides_its_address());
    let refused = read(r#"[{ "url": 3, "hears": ["trace"] }]"#)
        .err()
        .unwrap_or_default();
    assert!(
        refused.contains(r#"an adapter's "url" is a string, or { "env": "NAME" }"#),
        "{refused}"
    );
    Ok(())
}

/// Decision 0025, point 2. A threading's `adapters` are commands and
/// addresses, each hearing what its `hears` names (decision 0046); an
/// address's headers are values or variables. A document laid over
/// another keeps the other's adapters when it lists none.
#[test]
fn decision_0025_adapters_are_read_from_the_threading() -> TestResult {
    let document = read(
        r#"[
          { "command": "adapters/append-to-file", "hears": ["trace"] },
          { "url": "https://example.test/in", "hears": ["stol.record.moved"],
            "headers": { "X-User": "writer", "X-Key": { "env": "KEY" } } }
        ]"#,
    )?;
    let [command, address] = document.adapters.as_slice() else {
        return Err(format!("{:?}", document.adapters).into());
    };
    assert_eq!(
        command.to,
        AdapterTo::Command("adapters/append-to-file".to_string())
    );
    assert_eq!(command.hears, [Heard::Trace]);
    assert_eq!(address.hears, [Heard::Kind(Kind::Moved)]);
    assert_eq!(command.headers(|_| None)?, Vec::new());
    assert_eq!(
        address.headers(|name| (name == "KEY").then(|| "k".to_string()))?,
        [
            ("X-Key".to_string(), "k".to_string()),
            ("X-User".to_string(), "writer".to_string())
        ]
    );
    assert_eq!(
        address.headers(|_| None),
        Err(
            "the environment variable KEY is not set, and the header X-Key is read from it"
                .to_string()
        )
    );

    let flags = Threading::default();
    assert_eq!(
        flags.clone().over(document.clone()).adapters,
        document.adapters
    );
    assert_eq!(document.clone().over(flags).adapters, document.adapters);
    assert_eq!(read("[]")?.adapters, Vec::<Adapter>::new());
    Ok(())
}

/// Decision 0025, point 2. An adapter that is neither a command nor an
/// address, or both, or hears a type that is not one of the six, or a
/// header that is neither a value nor a variable, is an error in words
/// when the threading is read.
#[test]
fn decision_0025_an_adapter_written_wrong_is_an_error_in_words() {
    // One that was read has no error, and so no words.
    let refused = |adapters: &str, words: &str| {
        let error = read(adapters).err().unwrap_or_default();
        assert!(error.contains(words), "{adapters}: {error:?}");
    };
    refused(
        r#"[{ "hears": ["trace"] }]"#,
        r#"an adapter names a "command" or a "url""#,
    );
    refused(
        r#"[{ "command": "a", "url": "https://b", "hears": ["trace"] }]"#,
        r#"an adapter is a "command" or a "url", not both"#,
    );
    refused(
        r#"[{ "command": "a", "headers": {}, "hears": ["trace"] }]"#,
        r#"only an adapter with a "url" has "headers""#,
    );
    refused(
        r#"[{ "url": "https://b", "hears": ["stol.record.lost"] }]"#,
        r#"an adapter hears "stol.record.lost", which is not one: it hears "trace", one of the types stol.record.posted, "#,
    );
    refused(
        r#"[{ "url": "https://b", "headers": { "X-Key": 1 }, "hears": ["trace"] }]"#,
        r#"the header X-Key is a string, or { "env": "NAME" } for a secret"#,
    );
    refused(
        r#"[{ "command": "a", "kind": "b", "hears": ["trace"] }]"#,
        "unknown field `kind`",
    );
}

/// **`STOL-hears`.** Each adapter says what it hears, and an adapter that
/// hears nothing is not read, so a threading that has one does not start:
/// `hears` left out, empty, or a name that cannot be heard. `events`, which
/// named types before decision 0046, is refused in words that give `hears`.
/// What may be heard is read: `trace`, a type of the six, or a name of the
/// weave's own.
#[test]
fn stol_hears_an_adapter_hears_something() -> TestResult {
    let refused = |adapters: &str, words: &str| {
        let error = read(adapters).err().unwrap_or_default();
        assert!(error.contains(words), "{adapters}: {error:?}");
    };
    let nothing = r#"an adapter says what it hears, and is told only that: write "hears", as in "hears": ["trace"]"#;
    refused(r#"[{ "command": "a" }]"#, nothing);
    refused(r#"[{ "url": "https://b", "hears": [] }]"#, nothing);
    refused(
        r#"[{ "url": "https://b", "hears": [""] }]"#,
        r#"an adapter hears "", which is not one"#,
    );
    refused(
        r#"[{ "url": "https://b", "events": ["stol.record.moved"] }]"#,
        r#""events" is not read: an adapter says what it hears, as in "hears": ["trace"]"#,
    );
    refused(
        r#"[{ "url": "https://b", "events": ["stol.record.moved"], "hears": ["trace"] }]"#,
        r#""events" is not read"#,
    );
    refused(
        r#"[{ "url": "https://b", "hears": "trace" }]"#,
        "expected a sequence",
    );

    let document =
        read(r#"[{ "url": "https://b", "hears": ["answered", "trace", "stol.record.gone"] }]"#)?;
    let [adapter] = document.adapters.as_slice() else {
        return Err(format!("{:?}", document.adapters).into());
    };
    assert_eq!(
        adapter.hears,
        [
            Heard::Say("answered".to_string()),
            Heard::Trace,
            Heard::Kind(Kind::Gone)
        ]
    );
    let names: Vec<&str> = adapter.hears.iter().map(Heard::name).collect();
    assert_eq!(names, ["answered", "trace", "stol.record.gone"]);
    Ok(())
}
