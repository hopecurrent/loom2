//! The dashboard's own tests: how a threading is read, reached in-process.
//! What `loom dash` serves is tested through the binary, in
//! `crates/server/tests/dash.rs`.

use super::*;

/// Decision 0026, point 5. A loom is asked where its threading says it
/// listens; one that listens on every interface is asked on loopback, and
/// an IPv6 address is written in brackets.
#[test]
fn a_loom_is_asked_where_it_listens() {
    assert_eq!(base_url("127.0.0.1", 3000), "http://127.0.0.1:3000");
    assert_eq!(base_url("0.0.0.0", 3000), "http://127.0.0.1:3000");
    assert_eq!(base_url("::", 80), "http://[::1]:80");
    assert_eq!(base_url("[::]", 80), "http://[::1]:80");
    assert_eq!(base_url("::1", 80), "http://[::1]:80");
    assert_eq!(base_url("[fe80::1]", 80), "http://[fe80::1]:80");
    assert_eq!(base_url("loom.local", 9), "http://loom.local:9");
}

/// Decision 0026, point 5. From a threading the dashboard learns the
/// loom's address, as a host settles it when the threading says none, the
/// variable its token is read from, and its draft, beside the threading. A variable that is not
/// set is said, not read as no token.
#[test]
fn a_threading_says_where_the_loom_is_and_its_token() -> Result<(), String> {
    let file = std::env::temp_dir().join(format!("loom-dash-unit-{}.json", std::process::id()));
    std::fs::write(
        &file,
        r#"{ "loom": "a/draft.json", "token": { "env": "DASH_UNIT_TOKEN" } }"#,
    )
    .map_err(|error| error.to_string())?;
    let set = watched(&file, |_| Some("s3cret".to_string()));
    let unset = watched(&file, |_| None);
    let _ = std::fs::remove_file(&file);
    let set = set?;
    assert_eq!(set.base, "http://127.0.0.1:3000");
    assert_eq!(set.named.as_deref(), Some("DASH_UNIT_TOKEN"));
    assert_eq!(set.token, Ok(Some("s3cret".to_string())));
    // Found beside the threading, as a host finds it (item 25.5a).
    assert_eq!(set.draft, std::env::temp_dir().join("a/draft.json"));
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

/// Item 24.13. The time a loom writes `since` in is read back to the
/// millisecond, the same time `rfc3339` writes; any other form is not
/// read.
#[test]
fn since_is_read_as_a_loom_writes_it() {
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

/// Item 24.13. Of a draft, each state with an `after` way out and the
/// soonest it opens; a draft with faults has none.
#[test]
fn the_soonest_after_of_each_state() {
    let draft = r#"{
      "start": "new",
      "state": {
        "new": { "move": [{ "after": "1h", "go": "done" }, { "after": "1m", "go": "done" }] },
        "done": { "move": [{ "after": "2s", "go": "new" }] },
        "kept": {}
      }
    }"#;
    let afters = afters(draft.as_bytes());
    assert_eq!(
        afters,
        BTreeMap::from([("new".to_string(), 60_000), ("done".to_string(), 2_000)])
    );
    assert!(super::afters(b"{ not a draft").is_empty());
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
