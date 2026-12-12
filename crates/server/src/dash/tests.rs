//! The dashboard's own tests: how a threading is read, reached in-process.
//! What `stol dash` serves is tested through the binary, in
//! `crates/server/tests/dash.rs`.

use super::*;

/// Decision 0026, point 5. A stol is asked where its threading says it
/// listens; one that listens on every interface is asked on loopback, and
/// an IPv6 address is written in brackets.
#[test]
fn a_stol_is_asked_where_it_listens() {
    assert_eq!(base_url("127.0.0.1", 3000), "http://127.0.0.1:3000");
    assert_eq!(base_url("0.0.0.0", 3000), "http://127.0.0.1:3000");
    assert_eq!(base_url("::", 80), "http://[::1]:80");
    assert_eq!(base_url("[::]", 80), "http://[::1]:80");
    assert_eq!(base_url("::1", 80), "http://[::1]:80");
    assert_eq!(base_url("[fe80::1]", 80), "http://[fe80::1]:80");
    assert_eq!(base_url("stol.local", 9), "http://stol.local:9");
}

/// Decision 0026, point 5. From a threading the dashboard learns the
/// stol's address, as a host settles it when the threading says none, the
/// variable its token is read from, and its weave, beside the threading. A variable that is not
/// set is said, not read as no token.
#[test]
fn a_threading_says_where_the_stol_is_and_its_token() -> Result<(), String> {
    let file = std::env::temp_dir().join(format!("stol-dash-unit-{}.json", std::process::id()));
    std::fs::write(
        &file,
        r#"{ "weave": "a/weave.json", "token": { "env": "DASH_UNIT_TOKEN" } }"#,
    )
    .map_err(|error| error.to_string())?;
    let set = watched(&file, |_| Some("s3cret".to_string()), None);
    let unset = watched(&file, |_| None, None);
    let _ = std::fs::remove_file(&file);
    let set = set?;
    assert_eq!(set.base, "http://127.0.0.1:3000");
    assert_eq!(set.named.as_deref(), Some("DASH_UNIT_TOKEN"));
    assert_eq!(set.token, Ok(Some("s3cret".to_string())));
    // Found beside the threading, as a host finds it (item 25.5a).
    assert_eq!(set.weave, std::env::temp_dir().join("a/weave.json"));
    let unset = unset?;
    assert!(
        unset
            .token
            .as_ref()
            .is_err_and(|reason| reason.contains("DASH_UNIT_TOKEN")),
        "{:?}",
        unset.token
    );
    Ok(())
}

/// Item 24.13. The time a stol writes `since` in is read back to the
/// millisecond, the same time `rfc3339` writes; any other form is not
/// read.
#[test]
fn since_is_read_as_a_stol_writes_it() {
    for ms in [0, 1_765_411_352_868, 951_782_400_000, 4_102_444_799_999] {
        assert_eq!(millis_of(&rfc3339(ms)), Some(ms), "{}", rfc3339(ms));
    }
    assert_eq!(
        millis_of("2026-12-10T23:22:32.868Z"),
        Some(1_796_944_952_868)
    );
    for not in [
        "",
        "2026-12-10T23:22:32Z",
        "2026-12-10 23:22:32.868Z",
        "2026-13-10T23:22:32.868Z",
        "2026-12-00T23:22:32.868Z",
        "1969-12-31T23:59:59.999Z",
        "2026-12-10T23:22:32.868+",
        "２026-12-10T23:22:32.86Z",
    ] {
        assert_eq!(millis_of(not), None, "{not}");
    }
}

/// Item 24.13. Of a weave, each state with an `after` way out and the
/// soonest it opens; a weave with faults has none.
#[test]
fn the_soonest_after_of_each_state() {
    let weave = r#"{
      "weavecode": 0.1,
      "start": "new",
      "state": {
        "new": { "move": [{ "after": "1h", "go": "done" }, { "after": "1m", "go": "done" }] },
        "done": { "move": [{ "after": "2s", "go": "new" }] },
        "kept": {}
      }
    }"#;
    let afters = afters(weave.as_bytes());
    assert_eq!(
        afters,
        BTreeMap::from([("new".to_string(), 60_000), ("done".to_string(), 2_000)])
    );
    assert!(super::afters(b"{ not a weave").is_empty());
}

/// Item 24.13. The records that have waited longest are the earliest
/// `since`, the first first, at most [`LONGEST`]; each says how long by
/// now and, where its state has an `after`, when it opens. A `since` that
/// cannot be read is said as it is, with no time.
#[test]
fn the_longest_waiting_come_first() {
    let now = 1_000_000_000;
    let records: Vec<Value> = (0..7_u64)
        .rev()
        .map(|n| {
            serde_json::json!({
                "id": n.to_string(),
                "state": if n % 2 == 0 { "new" } else { "kept" },
                "since": rfc3339(now - 10_000 * (n + 1)),
                "record": {},
            })
        })
        .collect();
    let afters = BTreeMap::from([("new".to_string(), 60_000)]);
    let waiting = longest(&records, &afters, now);
    let ids: Vec<&str> = waiting.iter().map(|one| one.id.as_str()).collect();
    assert_eq!(ids, ["6", "5", "4", "3", "2"]);
    assert_eq!(waiting[0].waited_ms, Some(70_000));
    assert_eq!(waiting[0].due, Some(rfc3339(now - 70_000 + 60_000)));
    assert_eq!(waiting[1].due, None, "kept has no after");

    let odd = longest(
        &[serde_json::json!({ "id": "x", "state": "new", "since": "yesterday" })],
        &afters,
        now,
    );
    assert_eq!(
        odd,
        [Waiting {
            id: "x".to_string(),
            state: "new".to_string(),
            since: "yesterday".to_string(),
            waited_ms: None,
            due: None,
        }]
    );
}

/// Decision 0026, point 6, item 24.14. A command line runs the file
/// adapter when its program is `append-to-file`; the file is
/// `STOL_EVENTS_FILE` as the line sets it before the program, quoted or
/// not, else `events.jsonl`. Any other command keeps no file the
/// dashboard reads.
#[test]
fn the_file_adapter_is_known_by_its_command_line() {
    assert_eq!(
        file_of("adapters/append-to-file").as_deref(),
        Some("events.jsonl")
    );
    assert_eq!(
        file_of("STOL_EVENTS_FILE=/var/stol/e.jsonl adapters/append-to-file").as_deref(),
        Some("/var/stol/e.jsonl")
    );
    assert_eq!(
        file_of("env A=1 STOL_EVENTS_FILE='kept.jsonl' /opt/append-to-file").as_deref(),
        Some("kept.jsonl")
    );
    assert_eq!(
        file_of(r#"STOL_EVENTS_FILE="x.jsonl" "adapters/append-to-file""#).as_deref(),
        Some("x.jsonl")
    );
    assert_eq!(file_of("adapters/send-to-slack"), None);
    assert_eq!(file_of("STOL_EVENTS_FILE=x.jsonl"), None);
    assert_eq!(file_of(""), None);
}

/// Decision 0026, point 6, item 24.14. An address is ClickHouse's when it
/// inserts into `stol_events`; it is asked at its scheme, host and port,
/// with no path, query or user. Any other address keeps nothing the
/// dashboard reads.
#[test]
fn clickhouse_is_known_by_the_table_it_inserts_into() {
    let base = clickhouse_of(
        "https://u:p@abc.clickhouse.cloud:8443/x?query=INSERT%20INTO%20stol_events%20FORMAT%20JSONEachRow&async_insert=1#f",
    );
    assert_eq!(
        base.map(|base| base.to_string()).as_deref(),
        Some("https://abc.clickhouse.cloud:8443/")
    );
    assert_eq!(clickhouse_of("https://hooks.example/post"), None);
    assert_eq!(
        clickhouse_of("https://h/?query=INSERT%20INTO%20other"),
        None
    );
    assert_eq!(clickhouse_of("not an address"), None);
    assert!(NEWEST.contains(&format!("LIMIT {RECENT} ")), "{NEWEST}");
}

/// Decision 0026, point 6, item 24.14. Of a threading's adapters, those
/// the dashboard reads, each once: the file beside the threading, unless
/// `--events` names another, which is read even when no file adapter is
/// listed; ClickHouse, asked as the reader its two variables hold, never
/// with the adapter's own headers (finding 134), a variable not set said.
#[test]
fn a_threading_says_where_its_events_are() -> Result<(), String> {
    let document = stol_host::threading::Threading::from_json(
        r#"{ "adapters": [
            { "command": "adapters/append-to-file", "hears": ["trace"] },
            { "command": "STOL_EVENTS_FILE=events.jsonl adapters/append-to-file", "hears": ["trace"] },
            { "command": "STOL_EVENTS_FILE=/abs/e.jsonl adapters/append-to-file", "hears": ["trace"] },
            { "command": "notify", "hears": ["trace"] },
            { "url": "https://hook.example/", "hears": ["trace"] },
            { "url": "http://ch:8123/?query=INSERT%20INTO%20stol_events", "headers": {
                "X-ClickHouse-User": "reader", "X-ClickHouse-Key": { "env": "KEY" } }, "hears": ["trace"] }
        ] }"#,
    )
    .map_err(|error| error.to_string())?;
    let folder = Path::new("here");
    let base =
        clickhouse_of("http://ch:8123/?query=INSERT%20INTO%20stol_events").ok_or("no base")?;
    let lookup = |name: &str| match name {
        READER_USER => Some("stol_reader_a".to_string()),
        READER_KEY => Some("rk".to_string()),
        _ => Some("k".to_string()),
    };
    assert_eq!(
        kept(&document.adapters, folder, None, lookup),
        [
            Kept::File(PathBuf::from("here/events.jsonl")),
            Kept::File(PathBuf::from("/abs/e.jsonl")),
            Kept::ClickHouse {
                base: Ok(base.clone()),
                reader: Ok(Reader {
                    user: "stol_reader_a".to_string(),
                    key: "rk".to_string(),
                }),
            },
        ]
    );
    let over = Path::new("over.jsonl");
    let told = kept(&document.adapters, folder, Some(over), |_| None);
    assert_eq!(told.len(), 2);
    assert_eq!(told[0], Kept::File(over.to_path_buf()));
    assert!(
        matches!(&told[1], Kept::ClickHouse { reader: Err(error), .. }
            if error.starts_with("the environment variables CLICKHOUSE_READER_USER and CLICKHOUSE_READER_KEY are not set")),
        "{told:?}"
    );
    assert_eq!(
        kept(&[], folder, Some(over), |_| None),
        [Kept::File(over.to_path_buf())]
    );
    assert_eq!(kept(&[], folder, None, |_| None), []);
    Ok(())
}

/// Decision 0031, point 2. An adapter whose address is read from a
/// variable is read from where the variable says, as one written out is;
/// a variable not set is said by its name, and no address is.
#[tokio::test]
async fn decision_0031_point_2_the_dashboard_reads_an_address_from_its_variable()
-> Result<(), String> {
    let document = stol_host::threading::Threading::from_json(
        r#"{ "adapters": [
            { "url": { "env": "CH_URL" }, "headers": { "X-ClickHouse-Key": { "env": "KEY" } }, "hears": ["trace"] },
            { "url": { "env": "HOOK_URL" }, "hears": ["trace"] }
        ] }"#,
    )
    .map_err(|error| error.to_string())?;
    let address = "https://ch.example.com:8443/?query=INSERT%20INTO%20stol_events";
    let lookup = |name: &str| match name {
        "CH_URL" => Some(address.to_string()),
        "HOOK_URL" => Some("https://hook.example.com/".to_string()),
        _ => Some("k".to_string()),
    };
    assert_eq!(
        kept(&document.adapters, Path::new("."), None, lookup),
        [Kept::ClickHouse {
            base: Ok(clickhouse_of(address).ok_or("no base")?),
            reader: Ok(Reader {
                user: "k".to_string(),
                key: "k".to_string(),
            }),
        }]
    );
    let unset = kept(&document.adapters, Path::new("."), None, |_| None);
    let [
        Kept::ClickHouse { base: Err(why), .. },
        Kept::ClickHouse {
            base: Err(other), ..
        },
    ] = unset.as_slice()
    else {
        return Err(format!("{unset:?}"));
    };
    assert_eq!(
        why,
        "adapter $CH_URL: the environment variable CH_URL is not set, and the address is read from it"
    );
    assert!(other.contains("HOOK_URL"), "{other}");
    let asked = from_clickhouse(
        &reqwest::Client::new(),
        &Err(why.clone()),
        &reader(|_| None),
        "s",
    )
    .await;
    assert_eq!(asked, Err(why.clone()));
    Ok(())
}

/// Decision 0037, finding 134. ClickHouse is read as a reader, its user
/// and key each read from a variable of its own; one that is not set is
/// said by its name, and never a value; the key is not in what the reader
/// says of itself.
#[tokio::test]
async fn decision_0037_clickhouse_is_read_as_the_reader_two_variables_hold() {
    let only = |set: &'static str| {
        move |name: &str| (name == set).then(|| "s3cret-reader-key".to_string())
    };
    for (lookup_set, unset) in [(READER_KEY, READER_USER), (READER_USER, READER_KEY)] {
        let said = reader(only(lookup_set)).err().unwrap_or_default();
        assert!(
            said.starts_with(&format!("the environment variable {unset} is not set: ")),
            "{said}"
        );
        assert!(!said.contains("s3cret"), "{said}");
    }
    let both = reader(|name: &str| Some(format!("{name}-value")));
    assert_eq!(
        both,
        Ok(Reader {
            user: "CLICKHOUSE_READER_USER-value".to_string(),
            key: "CLICKHOUSE_READER_KEY-value".to_string(),
        })
    );
    let debug = format!("{both:?}");
    assert!(!debug.contains("CLICKHOUSE_READER_KEY-value"), "{debug}");
    let base = clickhouse_of("http://127.0.0.1:1/?query=INSERT%20INTO%20stol_events");
    let unset = from_clickhouse(
        &reqwest::Client::new(),
        &base.ok_or("no base".to_string()),
        &reader(|_| None),
        "s",
    )
    .await
    .err()
    .unwrap_or_default();
    assert!(
        unset.contains(READER_USER) && unset.contains(READER_KEY),
        "{unset}"
    );
    assert!(!unset.contains("127.0.0.1"), "{unset}");
}

/// Decision 0026, point 6, item 24.14. From the file, the newest events
/// of the stol's source first, at most [`RECENT`]; a line that is not an
/// event is passed over; a file longer than [`TAIL`] is read from its
/// end, the line cut there passed over; a file that is not there is said.
#[test]
fn the_newest_events_are_read_from_the_end_of_the_file() -> Result<(), String> {
    let path = std::env::temp_dir().join(format!("stol-dash-unit-events-{}", std::process::id()));
    let event = |n: usize, source: &str| {
        serde_json::json!({ "id": n.to_string(), "source": source, "type": "t",
            "time": format!("{n}"), "subject": "s", "data": { "to": "x", "exit": null } })
        .to_string()
    };
    let mut text = "a line that is no event\n".to_string();
    for n in 0..30 {
        text.push_str(&event(n, "mine"));
        text.push('\n');
        text.push_str(&event(n, "theirs"));
        text.push('\n');
    }
    std::fs::write(&path, &text).map_err(|error| error.to_string())?;
    let read = from_file(&path, "mine");
    let long = "x".repeat(usize::try_from(TAIL).map_err(|error| error.to_string())?);
    std::fs::write(
        &path,
        format!("{}\n{}\n", event(0, &long), event(1, "mine")),
    )
    .map_err(|error| error.to_string())?;
    let tail = from_file(&path, "mine");
    let _ = std::fs::remove_file(&path);
    let read = read?;
    assert_eq!(read.len(), RECENT);
    assert_eq!(read[0]["id"], "29");
    assert_eq!(read[RECENT - 1]["id"], "10");
    assert_eq!(read[0]["data"], serde_json::json!({ "to": "x" }));
    assert_eq!(tail?.len(), 1);
    let gone = from_file(&path, "mine").err().unwrap_or_default();
    assert!(gone.starts_with(&path.display().to_string()), "{gone}");
    Ok(())
}

/// Decision 0026, point 6, item 24.14. An event is told the page with its
/// ID, type, time, subject and `data`, no field of it `null`, and `data`
/// written as a string read as JSON.
#[test]
fn an_event_is_shaped_for_the_page() {
    let row = serde_json::json!({ "id": "1", "type": "t", "subject": "r", "ms": 5,
        "data": "{\"exit\":1,\"stderr\":null}" });
    assert_eq!(
        shaped(&row, serde_json::json!("then")),
        serde_json::json!({ "id": "1", "type": "t", "time": "then", "subject": "r",
            "data": { "exit": 1 } })
    );
}

/// Item 24.18. The dashboard draws every state, as `stol graph` does: a dead
/// end reached only by `failed` has its box and its arrow, and the number
/// held in it on a line of its own, as every other state has.
#[test]
fn a_dead_end_shows_its_count_as_any_state_does() {
    let weave = br#"{ "weavecode": 0.1, "start": "a", "state": {
        "a": { "run": "x", "move": [{ "completed": "done" }, { "failed": "broken" }] }
    } }"#;
    let drawn = drawn(weave, Some(&serde_json::json!({ "broken": 2, "a": 1 })));
    let svg = drawn["svg"].as_str().unwrap_or_default();
    for line in ["broken", "2 held", "1 held", "0 held", "done", "failed"] {
        assert!(svg.contains(line), "{line} is not drawn: {svg}");
    }
    assert!(!svg.contains("failed →"), "{svg}");
}

/// Item 24.12. A weave's file that is not weavecode is not drawn: the
/// dashboard says why it could not be read, where the drawing would be.
#[test]
fn a_file_that_is_no_weave_says_its_fault_and_is_not_drawn() {
    let drawn = drawn(b"not a weave", None);
    assert!(drawn.get("svg").is_none(), "{drawn}");
    let faults = drawn["faults"].as_array().map_or(0, Vec::len);
    assert_eq!(faults, 1, "{drawn}");
}
