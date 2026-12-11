//! The ways out of a command's container that the deployment names, case by
//! case (decision 0031, point 3).
//!
//! The decision is a pure function of `WAYS_OUT`, one request's URL and a
//! lookup of secrets, so every case is here. The secrets are stand-ins, and
//! no message may hold one.

use stoe_worker::out::{Onward, WayOut, onward, ways_out};

const WAYS: &str = r#"[{ "at": "http://memory.stoe.internal",
    "to": "CLICKHOUSE_LOOM_URL", "bearer": "CLICKHOUSE_LOOM_TOKEN" }]"#;

const ADDRESS: &str = "https://memory.example.com/";
const KEY: &str = "stand-in-key";

/// A lookup of the Worker's secrets by name.
type Lookup = dyn Fn(&str) -> Option<String>;

/// Both secrets set.
fn both(name: &str) -> Option<String> {
    match name {
        "CLICKHOUSE_LOOM_URL" => Some(ADDRESS.to_string()),
        "CLICKHOUSE_LOOM_TOKEN" => Some(KEY.to_string()),
        _ => None,
    }
}

/// Nothing set.
fn none(_: &str) -> Option<String> {
    None
}

/// That `said` holds neither the address nor the key.
fn holds_no_secret(said: &str) {
    assert!(!said.contains("memory.example.com"), "{said}");
    assert!(!said.contains(KEY), "{said}");
}

/// Decision 0031, point 3: a request to `at` goes on to the address the
/// secret holds, its method's path and query kept, with the key as its
/// bearer in place of what it carried.
#[test]
fn a_request_to_at_goes_on_with_the_key() {
    let gone = onward(
        WAYS,
        "http://memory.stoe.internal/v1/health?deep=1&x=A",
        both,
    );
    assert_eq!(
        gone,
        Ok(Onward {
            url: "https://memory.example.com/v1/health?deep=1&x=A".to_string(),
            authorization: format!("Bearer {KEY}"),
        })
    );
    // The bare origin, a query alone, and an origin written in capitals.
    let url = |asked| onward(WAYS, asked, both).map(|onward| onward.url);
    assert_eq!(
        url("http://memory.stoe.internal"),
        Ok("https://memory.example.com/".to_string())
    );
    assert_eq!(
        url("http://memory.stoe.internal?q=1"),
        Ok("https://memory.example.com/?q=1".to_string())
    );
    assert_eq!(
        url("HTTP://Memory.Stoe.Internal/Path"),
        Ok("https://memory.example.com/Path".to_string())
    );
    // An address with a path of its own keeps it; spaces around a secret
    // are not part of it.
    let under = |name: &str| match name {
        "CLICKHOUSE_LOOM_URL" => Some(" https://example.com/memory \n".to_string()),
        other => both(other),
    };
    assert_eq!(
        onward(WAYS, "http://memory.stoe.internal/v1/m", under).map(|onward| onward.url),
        Ok("https://example.com/memory/v1/m".to_string())
    );
}

/// Decision 0031, point 3: a request to any other origin is not one of the
/// ways out, and is refused as before; so is every request when there are
/// none.
#[test]
fn another_origin_is_not_a_way_out() {
    for asked in [
        "http://other.stoe.internal/v1/health",
        "https://memory.stoe.internal/v1/health",
        "http://memory.stoe.internal.example.com/",
        "http://memory.stoe.internal:8123/",
        "https://memory.example.com/v1/health",
    ] {
        let refusal = onward(WAYS, asked, both).err();
        assert_eq!(
            refusal.as_ref().map(|refusal| refusal.status),
            Some(403),
            "{asked}"
        );
        assert_eq!(
            refusal.map(|refusal| refusal.reason),
            Some("not one of the ways out".to_string())
        );
    }
    for nothing in ["", "  ", "[]"] {
        assert_eq!(ways_out(nothing), Ok(Vec::new()));
        let refusal = onward(nothing, "http://memory.stoe.internal/", both).err();
        assert_eq!(refusal.map(|refusal| refusal.status), Some(403));
    }
}

/// Decision 0031, point 3: a way out whose secret is not set is refused
/// with 502, and says the secret by its name.
#[test]
fn a_secret_not_set_is_said_by_its_name() {
    let asked = "http://memory.stoe.internal/v1/health";
    let refusal = onward(WAYS, asked, none).err();
    assert_eq!(refusal.as_ref().map(|refusal| refusal.status), Some(502));
    let reason = refusal.map(|refusal| refusal.reason).unwrap_or_default();
    assert!(reason.contains("CLICKHOUSE_LOOM_URL"), "{reason}");
    assert!(reason.contains("not set"), "{reason}");

    // The address set and the key not, or set to nothing.
    let no_key = |name: &str| match name {
        "CLICKHOUSE_LOOM_URL" => Some(ADDRESS.to_string()),
        "CLICKHOUSE_LOOM_TOKEN" => Some("  ".to_string()),
        _ => None,
    };
    let refusal = onward(WAYS, asked, no_key).err();
    assert_eq!(refusal.as_ref().map(|refusal| refusal.status), Some(502));
    let reason = refusal.map(|refusal| refusal.reason).unwrap_or_default();
    assert!(reason.contains("CLICKHOUSE_LOOM_TOKEN"), "{reason}");
    holds_no_secret(&reason);

    // A secret that holds no address is said by its name, not its value.
    let not_an_address = |name: &str| match name {
        "CLICKHOUSE_LOOM_URL" => Some("memory.example.com".to_string()),
        other => both(other),
    };
    let refusal = onward(WAYS, asked, not_an_address).err();
    assert_eq!(refusal.as_ref().map(|refusal| refusal.status), Some(502));
    let reason = refusal.map(|refusal| refusal.reason).unwrap_or_default();
    assert_eq!(
        reason,
        "the secret CLICKHOUSE_LOOM_URL does not hold an http or https address"
    );
    let scheme_alone = |name: &str| match name {
        "CLICKHOUSE_LOOM_URL" => Some("https://".to_string()),
        other => both(other),
    };
    let refusal = onward(WAYS, asked, scheme_alone).err();
    assert_eq!(refusal.map(|refusal| refusal.status), Some(502));
}

/// Decision 0031, point 3: `WAYS_OUT` that is not a list of ways out is
/// said, with what was wrong.
#[test]
fn ways_out_that_cannot_be_read_says_what_is_wrong() {
    let wrong = |text: &str| ways_out(text).err().unwrap_or_default();
    assert!(wrong("{").starts_with("WAYS_OUT: is not JSON"));
    assert_eq!(wrong("{}"), "WAYS_OUT: is not a list");
    assert_eq!(wrong("[1]"), "WAYS_OUT: item 0: is not an object");
    assert_eq!(
        wrong(r#"[{ "at": "http://a.internal", "to": "A" }]"#),
        "WAYS_OUT: item 0: bearer is missing"
    );
    assert_eq!(
        wrong(r#"[{ "at": "http://a.internal", "to": 1, "bearer": "B" }]"#),
        "WAYS_OUT: item 0: to is not a string with something in it"
    );
    assert_eq!(
        wrong(r#"[{ "at": "http://a.internal", "to": "A", "bearer": "B", "via": "C" }]"#),
        "WAYS_OUT: item 0: via is not one of at, to and bearer"
    );
    for at in [
        "a.internal",
        "ftp://a.internal",
        "http://",
        "http://a.internal/path",
        "http://user@a.internal",
    ] {
        let text = format!(r#"[{{ "at": "{at}", "to": "A", "bearer": "B" }}]"#);
        assert!(
            wrong(&text).contains("is not an origin"),
            "{at}: {}",
            wrong(&text)
        );
    }
    let twice = r#"[{ "at": "http://a.internal", "to": "A", "bearer": "B" },
                    { "at": "HTTP://A.internal/", "to": "C", "bearer": "D" }]"#;
    assert_eq!(
        wrong(twice),
        "WAYS_OUT: item 1: a second way out at http://a.internal"
    );

    // A request is refused with 500 when the list cannot be read.
    let refusal = onward("{}", "http://a.internal/", both).err();
    assert_eq!(refusal.map(|refusal| refusal.status), Some(500));

    // Read, an origin is lower case with no trailing slash.
    let read =
        ways_out(r#"[{ "at": "https://Memory.Stoe.Internal/", "to": " A ", "bearer": "B" }]"#);
    assert_eq!(
        read,
        Ok(vec![WayOut {
            at: "https://memory.stoe.internal".to_string(),
            to: "A".to_string(),
            bearer: "B".to_string(),
        }])
    );
}

/// Decision 0031, point 3: no refusal holds an address or a key read from a
/// secret, whichever way the request is refused.
#[test]
fn no_message_holds_a_secret() {
    let asked = [
        "http://memory.stoe.internal/v1/health",
        "http://other.stoe.internal/",
    ];
    let lookups: [&Lookup; 3] = [
        &none,
        &|name: &str| (name == "CLICKHOUSE_LOOM_URL").then(|| ADDRESS.to_string()),
        &|name: &str| match name {
            "CLICKHOUSE_LOOM_URL" => Some("memory.example.com".to_string()),
            _ => Some(KEY.to_string()),
        },
    ];
    for url in asked {
        for lookup in lookups {
            if let Err(refusal) = onward(WAYS, url, lookup) {
                holds_no_secret(&refusal.reason);
            }
        }
    }
}
